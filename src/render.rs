//! Software renderer — v3. Rasterizes a scene to a PNG (no GPU, no Blender).
//!
//! Fixed pipeline (no caller-supplied camera or lights):
//! * Camera: isometric, from direction (1, -1, 0.8), orthographic, framed
//!   from the scene bounding box so the object fills ~72% of the frame.
//! * Lighting: warm-white key light from upper front-right, a weak cool
//!   fill from the opposite side, plus flat ambient. Lambert diffuse on
//!   interpolated vertex normals.
//! * Colour: material colours are sRGB (as in scripts); shading happens in
//!   LINEAR space and the final pixel is converted back to sRGB, matching
//!   the glTF exporter's `srgb_to_linear` behaviour. Per-vertex colours
//!   (`COLOR_0`, set by `array(..., colors=[...])`) are interpolated across
//!   each triangle and multiply the material colour in linear space.
//! * Shadows: the key light casts shadows via a 1024x1024 orthographic
//!   shadow map with 3x3 PCF soft edges; shadowed pixels lose the key
//!   contribution (ambient + fill remain). Alpha-masked cards cast
//!   dappled shadows (the shadow pass alpha-tests too).
//! * Textures: procedural textures are sampled (bilinear, repeat wrap)
//!   exactly as exported to GLB — base colour multiplies the material
//!   colour, alpha kinds (leaf/sakura/needle/grass) are MASK-tested at
//!   the glTF alphaCutoff 0.45 and rendered double-sided, and the
//!   normal map perturbs shading via a per-triangle tangent frame.
//!   Packed metallic/roughness channels are sampled in linear space.
//! * Tonemapping: ACES filmic approximation with slight exposure, so
//!   emissive/specular highlights roll off instead of clipping.
//! * Antialiasing: 2x2 supersampling (rendered at 2x, box-downsampled)
//!   for frames up to 1600x1600 output pixels.
//! * Ambient occlusion approximation: hemisphere ambient (up-facing
//!   surfaces get more sky light) plus wrap diffuse + backlight
//!   translucency on alpha foliage cards.
//! * Foliage system (renderer-only, after evandro.miguel.jr's reel):
//!   grass samples the procedural ground colour at its world XY and
//!   builds a base->brighter-tip gradient along each blade, with
//!   per-instance colour/alpha-edge variation (hashed from the card
//!   centre, since baked instances lose identity) and a frozen wind
//!   wave bending blade tips (displacement grows with blade height,
//!   phase travels across world XY, so waves read across the field).
//!   Tree leaf/needle colour varies smoothly with world position, so
//!   gradients sweep across whole canopies instead of repeating per
//!   card. None of this is exported to GLB (consumer shader's job).
//! * Metallic: Blinn-Phong specular highlight whose strength scales with
//!   `metallic` (tinted by the albedo), and the diffuse contribution is
//!   scaled by (1 - metallic). Roughness controls the highlight width.
//! * Emissive: a material's `emissive` colour (linear) is added to the
//!   pixel regardless of light or shadow, so lit windows/lamps glow.
//!
//! Documented limits (v2):
//! * No ground plane, no environment map, no true transparency
//!   (alpha is MASK-tested, matching the GLB export).
//! * No mipmaps: distant texture detail can shimmer, mitigated by the
//!   2x2 supersampling.
//! * Rasterizer uses a `>= 0` edge rule with a `<=` depth test, so a shared
//!   edge pixel may be drawn by both adjacent triangles; the later triangle
//!   wins. No visible holes, at most a 1 px seam colour choice.

use crate::mesh::{Part, Scene};
use crate::texture::{generate, TextureKind, TEXTURE_SIZE};
use glam::Vec3;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::thread;

/// Background colour, sRGB (light cream, like the Blender reference renders).
const BG_SRGB: [f32; 3] = [0.96, 0.94, 0.90];

/// Fraction of the frame (along the object's larger projected axis) that
/// the object should occupy.
const FRAME_FILL: f32 = 0.72;

/// Key light: warm white, from upper front-right (camera-relative).
const KEY_INTENSITY: f32 = 1.05;
const KEY_COLOR: [f32; 3] = [1.0, 0.95, 0.86];
/// Fill light: weak, cool, from the opposite side so backs don't go black.
const FILL_INTENSITY: f32 = 0.30;
const FILL_COLOR: [f32; 3] = [0.85, 0.90, 1.0];
/// Flat ambient so dark materials still read.
const AMBIENT: f32 = 0.34;

/// Shadow-map resolution (square, texels). 512 keeps the depth pass cheap
/// while giving ~1 cm texels on a 6 m scene.
const SHADOW_RES: usize = 1024;
/// Depth bias against self-shadowing acne: a base term plus a slope-scaled
/// term that grows as the surface turns away from the key light (grazing
/// surfaces vary most across one shadow texel).
const SHADOW_BIAS_BASE: f32 = 0.01;
const SHADOW_BIAS_SLOPE: f32 = 0.05;

/// Deterministic hash of a quantized world position -> [0,1).
/// Per-instance variation for foliage cards: baked instances lose
/// their identity, but both triangles of a card share (nearly) the
/// same centre, so hashing the centre gives one value per card.
fn hash_world(p: Vec3) -> f32 {
    let q = |v: f32| (v * 64.0).round() as i32;
    let mut h = (q(p.x) as u32).wrapping_mul(0x9E3779B1)
        ^ (q(p.y) as u32).wrapping_mul(0x85EBCA6B)
        ^ (q(p.z) as u32).wrapping_mul(0xC2B2AE35);
    h ^= h >> 15;
    h = h.wrapping_mul(0x27D4EB2F);
    h ^= h >> 15;
    (h % 10000) as f32 / 10000.0
}

/// Frozen wind-wave bend for a grass vertex. `t` is blade height
/// fraction (0 base, 1 tip: card UV v=1 is the ground edge after
/// rot(-90,0,0), so t = 1-v). Bend grows with t^2 (base stays
/// planted), direction is a fixed wind vector, and the wave phase
/// travels across world XY so gusts read as bands across the field
/// in a still render. Tips also drop slightly as they bend.
fn wind_offset(wp: Vec3, t: f32) -> Vec3 {
    let wave = 0.5 + 0.5 * (wp.x * 1.35 + wp.y * 0.85).sin();
    let bend = t.clamp(0.0, 1.0).powi(2) * 0.12 * (0.30 + 0.70 * wave);
    Vec3::new(0.86, 0.38, -0.35) * bend
}

/// Grass albedo (linear): ground colour sampled at world XY forms
/// the blade base, grading to a brighter sunlit tip; `vary` is the
/// per-instance hash shifting brightness/hue blade to blade.
/// The blade texture still supplies alpha shape + fine detail via
/// `detail` (its green channel, normalised around 1).
fn grass_albedo(ground_lin: [f32; 3], t: f32, vary: f32, detail: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0).powf(1.35);
    // Ground sample is dark (it is shaded ground); lift it to blade
    // base, then grade to a warm sunlit tip.
    let base = [
        ground_lin[0] * 1.15,
        ground_lin[1] * 1.25,
        ground_lin[2] * 1.05,
    ];
    let tip = [0.17, 0.36, 0.065];
    let bright = 0.82 + 0.38 * vary;
    let warm = 0.90 + 0.25 * vary;
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = (base[i] + (tip[i] - base[i]) * t) * bright * detail;
    }
    out[0] *= warm;
    out[2] *= 2.0 - warm;
    out
}

/// Canopy tint (linear multiplier) varying smoothly with world
/// position: deep shade green on one side grading to warm lit
/// green across/up the canopy, plus a low-frequency ripple so the
/// gradient is not a flat ramp. Same world point -> same tint on
/// every card, so the gradient sweeps the whole tree.
fn canopy_tint(wp: Vec3) -> [f32; 3] {
    let f = (0.5
        + wp.x * 0.16
        + wp.y * 0.10
        + wp.z * 0.13
        + 0.14 * (wp.x * 0.9 - wp.y * 0.7 + wp.z * 0.5).sin())
    .clamp(0.0, 1.0);
    let deep = [0.55, 0.72, 0.52];
    let lit = [1.22, 1.16, 0.74];
    [
        deep[0] + (lit[0] - deep[0]) * f,
        deep[1] + (lit[1] - deep[1]) * f,
        deep[2] + (lit[2] - deep[2]) * f,
    ]
}

/// One procedural texture kind, generated once per render and sampled
/// bilinearly with repeat wrap (matching the GLB sampler).
struct TexData {
    rgba: Vec<u8>,                       // sRGB base colour + alpha, TEXTURE_SIZE^2 * 4
    linear: Vec<f32>,                    // same image, RGB decoded to linear (alpha raw)
    metallic_roughness: Option<Vec<u8>>, // linear RGB, no sRGB decode
    normal: Vec<u8>,                     // tangent-space normal map, TEXTURE_SIZE^2 * 3
}

impl TexData {
    fn new(kind: TextureKind, seed: u32) -> TexData {
        let maps = generate(kind, seed);
        let rgba = maps.rgba;
        let decode = srgb_bytes();
        let linear = rgba
            .chunks_exact(4)
            .flat_map(|px| {
                [
                    decode[px[0] as usize],
                    decode[px[1] as usize],
                    decode[px[2] as usize],
                    px[3] as f32 / 255.0,
                ]
            })
            .collect();
        TexData {
            rgba,
            linear,
            normal: maps.normal,
            metallic_roughness: maps.metallic_roughness,
        }
    }

    /// glTF uses the linear B and G channels as multipliers.
    fn factors(&self, uv: [f32; 2], metallic: f32, roughness: f32) -> (f32, f32) {
        let Some(map) = &self.metallic_roughness else {
            return (metallic, roughness);
        };
        let rgb = sample_bilinear(map, 3, uv[0], uv[1]);
        (metallic * rgb[2], roughness * rgb[1])
    }
    /// Bilinear sample with RGB already in linear space.
    fn sample_linear(&self, u: f32, v: f32) -> [f32; 4] {
        sample_bilinear_f32(&self.linear, u, v)
    }
    /// Nearest alpha, for a cheap MASK pre-test before bilinear colour.
    fn alpha_nearest(&self, u: f32, v: f32) -> f32 {
        let px = (texel_coord(u).floor() as i32 & 255) as usize;
        let py = (texel_coord(v).floor() as i32 & 255) as usize;
        self.rgba[(py * TEXTURE_SIZE + px) * 4 + 3] as f32 / 255.0
    }
}

impl TexData {
    /// Tangent-space normal in [-1, 1]^3 (OpenGL convention, +Y up in
    /// texture space; glTF UV v grows downward, so flip Y here).
    fn sample_normal(&self, u: f32, v: f32) -> Vec3 {
        let c = sample_bilinear(&self.normal, 3, u, v);
        Vec3::new(c[0] * 2.0 - 1.0, -(c[1] * 2.0 - 1.0), c[2] * 2.0 - 1.0)
    }
}

// Above 2^23, f32 has no fractional UV bits. Reduce before multiplying
// by the tile size so the bilinear neighbour index cannot overflow i32.
fn texel_coord(t: f32) -> f32 {
    let t = if t.abs() >= (1 << 23) as f32 {
        t.fract()
    } else {
        t
    };
    t * TEXTURE_SIZE as f32
}

fn sample_bilinear(img: &[u8], channels: usize, u: f32, v: f32) -> [f32; 4] {
    // Texel centres at (i + 0.5) / size; wrap repeat on both axes
    // (TEXTURE_SIZE is 256, so & 255 is the wrap).
    let x = texel_coord(u) - 0.5;
    let y = texel_coord(v) - 0.5;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let mut out = [0.0f32; 4];
    out[3] = 1.0;
    for (dx, dy, wgt) in [
        (0, 0, (1.0 - fx) * (1.0 - fy)),
        (1, 0, fx * (1.0 - fy)),
        (0, 1, (1.0 - fx) * fy),
        (1, 1, fx * fy),
    ] {
        let px = ((x0 + dx) & 255) as usize;
        let py = ((y0 + dy) & 255) as usize;
        let base = (py * TEXTURE_SIZE + px) * channels;
        for c in 0..channels {
            out[c] += img[base + c] as f32 / 255.0 * wgt;
        }
    }
    out
}

fn sample_bilinear_f32(img: &[f32], u: f32, v: f32) -> [f32; 4] {
    let x = texel_coord(u) - 0.5;
    let y = texel_coord(v) - 0.5;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let mut out = [0.0f32; 4];
    for (dx, dy, wgt) in [
        (0, 0, (1.0 - fx) * (1.0 - fy)),
        (1, 0, fx * (1.0 - fy)),
        (0, 1, (1.0 - fx) * fy),
        (1, 1, fx * fy),
    ] {
        let px = ((x0 + dx) & 255) as usize;
        let py = ((y0 + dy) & 255) as usize;
        let base = (py * TEXTURE_SIZE + px) * 4;
        for c in 0..4 {
            out[c] += img[base + c] * wgt;
        }
    }
    out
}

// Limit seeded variants to the lifetime of a render. Scale is a UV
// transform and must not generate another copy of the same three maps.
type TexCache = HashMap<(TextureKind, u32), TexData>;

// Each task owns a disjoint output slice. The lock only hands out work,
// never samples. Dynamic assignment balances dense and empty strips. The
// caller also does work, so failure to spawn an extra worker is harmless.
fn parallel_chunks<T: Send, S: Default>(
    data: &mut [T],
    chunk: usize,
    f: impl Fn(&mut S, usize, &mut [T]) + Sync,
) {
    let workers = std::env::var("ATELLO_RENDER_THREADS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or_else(|| thread::available_parallelism().map_or(1, |n| n.get().min(8)))
        .clamp(1, 32)
        .min(data.len().div_ceil(chunk));
    let chunks = data.chunks_mut(chunk).enumerate();
    if workers <= 1 {
        let mut scratch = S::default();
        for (i, slice) in chunks {
            f(&mut scratch, i, slice);
        }
        return;
    }
    let queue = Mutex::new(chunks);
    let run = || {
        let mut scratch = S::default();
        loop {
            let task = queue.lock().unwrap().next();
            let Some((i, slice)) = task else { break };
            f(&mut scratch, i, slice);
        }
    };
    thread::scope(|scope| {
        for _ in 1..workers {
            if thread::Builder::new().spawn_scoped(scope, &run).is_err() {
                break;
            }
        }
        run();
    });
}

fn build_tex_cache(scene: &Scene) -> TexCache {
    let mut seen = std::collections::HashSet::new();
    let mut jobs = Vec::new();
    for part in scene.exported() {
        if let Some(kind) = part.material.texture {
            let key = (kind, part.material.texture_seed);
            if seen.insert(key) {
                jobs.push((key, None));
            }
        }
    }
    parallel_chunks(&mut jobs, 1, |_: &mut (), _, job| {
        let ((kind, seed), data) = &mut job[0];
        *data = Some(TexData::new(*kind, *seed));
    });
    jobs.into_iter()
        .map(|(k, data)| (k, data.unwrap()))
        .collect()
}

// Unlike the tone mapping LUT, this table enumerates *every* possible
// input. Keep the original sum order and inverse transfer for mixed bytes.
fn srgb_bytes() -> &'static [f32; 256] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0)))
}

fn resolve(samples: [u8; 4], decode: &[f32; 256]) -> u8 {
    let [a, b, c, d] = samples;
    if a == b && a == c && a == d {
        return a; // exhaustive round-trip test for all 256 values
    }
    let sum = decode[a as usize] + decode[b as usize] + decode[c as usize] + decode[d as usize];
    (linear_to_srgb(sum * 0.25) * 255.0).round() as u8
}

/// Render `scene` to PNG bytes (RGB, 8 bit).
///
/// Fixed isometric camera, orthographic projection, Lambert shading.
/// Returns a valid PNG even for an empty scene (plain background).
/// Each pass uses up to 8 available threads by default. Set
/// `ATELLO_RENDER_THREADS` (1..=32) to override this per-render limit.
pub fn render_png(scene: &Scene, width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("render_png: width and height must be non-zero".to_string());
    }
    if width > i32::MAX as u32 || height > i32::MAX as u32 {
        return Err("render_png: dimensions exceed PNG limits".into());
    }
    for part in scene.exported() {
        part.material.validate_scale(&part.mesh)?;
    }
    let textures = build_tex_cache(scene);
    // 2x2 supersampling for typical preview sizes; huge frames render
    // 1:1 to bound memory/time.
    if width <= 1600 && height <= 1600 {
        let (big, bw, _) = render_rgb(scene, width * 2, height * 2, &textures)?;
        let (w, h) = (width as usize, height as usize);
        let mut out = vec![0u8; w * h * 3];
        let decode = srgb_bytes();
        let rows = if w * h < 65536 { h } else { 32 };
        parallel_chunks(&mut out, rows * w * 3, |_: &mut (), band, dst| {
            let src = &big[band * rows * bw * 6..];
            for (row, pair) in dst.chunks_exact_mut(w * 3).zip(src.chunks_exact(bw * 6)) {
                let (top, bottom) = pair.split_at(bw * 3);
                for (x, px) in row.chunks_exact_mut(3).enumerate() {
                    for (c, channel) in px.iter_mut().enumerate() {
                        let i = 6 * x + c;
                        *channel = resolve([top[i], top[i + 3], bottom[i], bottom[i + 3]], decode);
                    }
                }
            }
        });
        return encode_png(&out, width, height);
    }
    let (pixels, _, _) = render_rgb(scene, width, height, &textures)?;
    encode_png(&pixels, width, height)
}

fn render_rgb(
    scene_in: &Scene,
    width: u32,
    height: u32,
    textures: &TexCache,
) -> Result<(Vec<u8>, usize, usize), String> {
    // Retain the original instance expansion and ordering.
    let baked;
    let scene = if scene_in.parts.iter().any(|p| !p.mesh.instances.is_empty()) {
        baked = {
            let mut s = scene_in.clone();
            for p in &mut s.parts {
                p.mesh = p.mesh.bake();
            }
            s
        };
        &baked
    } else {
        scene_in
    };
    let w = width as usize;
    let h = height as usize;

    // Framebuffer: RGB bytes, pre-filled with the background colour.
    let bg = srgb_to_u8(BG_SRGB);
    let bytes = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(3))
        .ok_or("render_png: RGB buffer size overflow")?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(bytes)
        .map_err(|_| "render_png: RGB buffer too large")?;
    pixels.resize(bytes, 0u8);
    for px in pixels.chunks_exact_mut(3) {
        px[0] = bg[0];
        px[1] = bg[1];
        px[2] = bg[2];
    }

    // Camera basis (world space, Z-up). Eye sits along (1, -1, 0.8).
    let view_dir = Vec3::new(-1.0, 1.0, -0.8).normalize(); // eye -> scene
    let to_camera = -view_dir;
    let up_world = Vec3::Z;
    let right = view_dir.cross(up_world).normalize(); // screen +x
    let cam_up = right.cross(view_dir).normalize(); // screen +y (world +Z mostly)

    // Lights, defined camera-relative so they track the fixed view.
    let key_dir = (0.45 * right + 0.30 * cam_up + 0.85 * to_camera).normalize();
    let fill_dir = (-0.55 * right + 0.20 * cam_up + 0.45 * to_camera).normalize();

    if let Some((lo, hi)) = scene.bbox() {
        let centre = Vec3::from_array([
            (lo[0] + hi[0]) * 0.5,
            (lo[1] + hi[1]) * 0.5,
            (lo[2] + hi[2]) * 0.5,
        ]);

        // Shadow map from the key light's direction, built once per render.
        let shadow = ShadowMap::build(scene, centre, key_dir, textures);

        // Project every exported vertex to camera space to get the frame
        // scale. Vertex extents (not bbox corners) frame the actual
        // silhouette, so the object really fills ~72% of the frame.
        let mut min_c = [f32::INFINITY; 2];
        let mut max_c = [f32::NEG_INFINITY; 2];
        for part in scene.exported() {
            for p in &part.mesh.positions {
                let rel = Vec3::from_array(*p) - centre;
                let cx = rel.dot(right);
                let cy = rel.dot(cam_up);
                min_c[0] = min_c[0].min(cx);
                max_c[0] = max_c[0].max(cx);
                min_c[1] = min_c[1].min(cy);
                max_c[1] = max_c[1].max(cy);
            }
        }
        let ext_x = (max_c[0] - min_c[0]).max(1e-6);
        let ext_y = (max_c[1] - min_c[1]).max(1e-6);
        let scale = FRAME_FILL * (width as f32).min(height as f32) / ext_x.max(ext_y);
        // Projected bbox centre -> frame centre.
        let mid_c = [(min_c[0] + max_c[0]) * 0.5, (min_c[1] + max_c[1]) * 0.5];
        let origin_x = width as f32 * 0.5 - mid_c[0] * scale;
        let origin_y = height as f32 * 0.5 + mid_c[1] * scale; // y down

        let mut bands = Bands::new(h, if w * h < 65536 { h } else { 32 });
        let mut verts = Vec::new();
        for part in scene.exported() {
            project_part(
                part, centre, right, cam_up, view_dir, scale, origin_x, origin_y, &shadow,
                textures, &mut verts, &mut bands,
            );
        }
        parallel_chunks(
            &mut pixels,
            bands.rows * w * 3,
            |scratch: &mut Scratch, band, rgb| {
                let list = &bands.lists[band];
                if list.is_empty() {
                    return;
                }
                let y0 = band * bands.rows;
                let len = rgb.len() / 3;
                scratch.depth.clear();
                scratch.depth.resize(len, f32::INFINITY);
                scratch.hits.clear();
                scratch.hits.resize(len, Hit::EMPTY);
                // Preserve submission order, including equal-depth ties. A
                // rejected alpha sample never becomes an occluder.
                for &id in list {
                    let tri = &bands.triangles[id];
                    tri.coverage(&verts)
                        .draw(w, y0, &mut scratch.depth, |idx, weights| {
                            scratch.hits[idx] = Hit { id, weights };
                        });
                }
                // Only the final visible fragment needs textures, PCF and lighting.
                for (hit, pixel) in scratch.hits.iter().zip(rgb.chunks_exact_mut(3)) {
                    if hit.id != usize::MAX {
                        let tri = &bands.triangles[hit.id];
                        pixel.copy_from_slice(&tri.shade(
                            &verts,
                            hit.weights,
                            key_dir,
                            fill_dir,
                            view_dir,
                            &shadow,
                        ));
                    }
                }
            },
        );
    }

    Ok((pixels, w, h))
}

/// Orthographic depth map as seen from the key light, used for shadows.
/// Depth is distance along `view_dir` (the light's travel direction);
/// smaller = nearer the light, same convention as the main depth buffer.
struct ShadowMap {
    res: usize,
    scale: f32,
    origin_x: f32,
    origin_y: f32,
    right: Vec3,
    up: Vec3,
    view_dir: Vec3,
    centre: Vec3,
    depth: Vec<f32>,
}

impl ShadowMap {
    /// Render depth from the key light's direction into a square buffer.
    /// A map with no casters (empty scene) has all-infinite depth, so
    /// `is_shadowed` always returns false.
    fn build(scene: &Scene, centre: Vec3, key_dir: Vec3, textures: &TexCache) -> ShadowMap {
        let view_dir = -key_dir; // light travel direction
        let right = {
            let r = view_dir.cross(Vec3::Z);
            if r.length_squared() > 1e-12 {
                r.normalize()
            } else {
                Vec3::X
            }
        };
        let up = right.cross(view_dir).normalize();

        // Frame the scene in light space (vertex extents, plus a margin so
        // silhouettes at the frustum edge still cast/receive shadows).
        let mut min_c = [f32::INFINITY; 2];
        let mut max_c = [f32::NEG_INFINITY; 2];
        for part in scene.exported() {
            for p in &part.mesh.positions {
                let rel = Vec3::from_array(*p) - centre;
                min_c[0] = min_c[0].min(rel.dot(right));
                max_c[0] = max_c[0].max(rel.dot(right));
                min_c[1] = min_c[1].min(rel.dot(up));
                max_c[1] = max_c[1].max(rel.dot(up));
            }
        }
        let mut map = ShadowMap {
            res: SHADOW_RES,
            scale: 1.0,
            origin_x: 0.0,
            origin_y: 0.0,
            right,
            up,
            view_dir,
            centre,
            depth: vec![f32::INFINITY; SHADOW_RES * SHADOW_RES],
        };
        if !min_c[0].is_finite() {
            return map; // no exported vertices: nothing can cast a shadow
        }
        let margin = 0.02 * (max_c[0] - min_c[0]).max(max_c[1] - min_c[1]) + 0.02;
        let ext_x = (max_c[0] - min_c[0] + 2.0 * margin).max(1e-6);
        let ext_y = (max_c[1] - min_c[1] + 2.0 * margin).max(1e-6);
        map.scale = SHADOW_RES as f32 / ext_x.max(ext_y);
        let mid_c = [(min_c[0] + max_c[0]) * 0.5, (min_c[1] + max_c[1]) * 0.5];
        map.origin_x = SHADOW_RES as f32 * 0.5 - mid_c[0] * map.scale;
        map.origin_y = SHADOW_RES as f32 * 0.5 + mid_c[1] * map.scale;

        let mut bands = Bands::new(map.res, 32);
        for part in scene.exported() {
            project_shadow_part(part, &map, textures, &mut bands);
        }
        let w = map.res;
        parallel_chunks(&mut map.depth, bands.rows * w, |_: &mut (), band, depth| {
            for &id in &bands.lists[band] {
                bands.triangles[id].draw(w, band * bands.rows, depth, |_, _| {});
            }
        });
        map
    }

    /// Test one pixel (light-space screen coords + light depth, all
    /// barycentrically interpolated) against the map. `n_dot_l` is the
    /// clamped cosine between the surface normal and the key direction,
    /// used for the slope-scaled depth bias.
    /// Visibility of the key light in [0, 1] with 3x3 PCF soft edges.
    fn visibility(&self, lx: f32, ly: f32, ld: f32, n_dot_l: f32) -> f32 {
        let bias = SHADOW_BIAS_BASE + SHADOW_BIAS_SLOPE * (1.0 - n_dot_l.clamp(0.0, 1.0));
        let mut lit = 0.0f32;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let sx = lx.floor() as i32 + dx;
                let sy = ly.floor() as i32 + dy;
                if sx < 0 || sy < 0 || sx >= self.res as i32 || sy >= self.res as i32 {
                    lit += 1.0; // outside the light frustum: lit
                    continue;
                }
                let stored = self.depth[sy as usize * self.res + sx as usize];
                if !stored.is_finite() || ld <= stored + bias {
                    lit += 1.0;
                }
            }
        }
        lit / 9.0
    }
}

/// One projected vertex for the shadow pass: screen position + depth.
#[derive(Clone, Copy)]
struct DepthVert {
    x: f32,
    y: f32,
    d: f32, // along the light's view direction; smaller = nearer the light
    uv: [f32; 2],
}

fn project_shadow_part<'a>(
    part: &Part,
    map: &ShadowMap,
    textures: &'a TexCache,
    bands: &mut Bands<Coverage<'a>>,
) {
    let mesh = &part.mesh;
    if mesh.indices.len() < 3 {
        return;
    }
    let tex = part
        .material
        .texture
        .and_then(|k| textures.get(&(k, part.material.texture_seed)));
    let alpha_mask = part.material.texture.map(|k| k.is_alpha()).unwrap_or(false);
    let mut verts: Vec<DepthVert> = Vec::with_capacity(mesh.positions.len());
    let is_grass = part.material.texture == Some(TextureKind::Grass);
    for (i, p) in mesh.positions.iter().enumerate() {
        let mut wp = Vec3::from_array(*p);
        let uv = mesh.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
        if is_grass {
            wp += wind_offset(wp, 1.0 - uv[1]);
        }
        let rel = wp - map.centre;
        verts.push(DepthVert {
            x: map.origin_x + rel.dot(map.right) * map.scale,
            y: map.origin_y - rel.dot(map.up) * map.scale,
            d: rel.dot(map.view_dir),
            uv: part.material.texture_uv(uv),
        });
    }
    for tri in mesh.indices.chunks_exact(3) {
        let ia = tri[0] as usize;
        let ib = tri[1] as usize;
        let ic = tri[2] as usize;
        if ia >= verts.len() || ib >= verts.len() || ic >= verts.len() {
            continue; // corrupt index — skip rather than panic
        }
        // Backface culling on the geometric normal: skip triangles whose
        // outward normal points away from the light.
        let pa = Vec3::from_array(mesh.positions[ia]);
        let pb = Vec3::from_array(mesh.positions[ib]);
        let pc = Vec3::from_array(mesh.positions[ic]);
        let geo_n = (pb - pa).cross(pc - pa);
        if geo_n.length_squared() < 1e-14 {
            continue; // degenerate
        }
        if geo_n.dot(map.view_dir) > 0.0 && !alpha_mask {
            continue; // facing away from the light (alpha cards are double-sided)
        }
        let mut v = [verts[ia], verts[ib], verts[ic]];
        let area = edge(v[0].x, v[0].y, v[1].x, v[1].y, v[2].x, v[2].y);
        if area.abs() < 1e-9 {
            continue;
        }
        if area < 0.0 {
            v.swap(1, 2);
        }
        let alpha = tex.filter(|_| alpha_mask).map(|t| (t, 0.45));
        bands.push(
            v.map(|p| p.y),
            Coverage {
                v,
                inv_area: 1.0 / area.abs(),
                alpha,
            },
        );
    }
}

// Screen-space bins shared by the light and camera passes. Only indices are
// replicated, and a triangle visits at most 128 strips even on tall frames.
struct Bands<T> {
    rows: usize,
    height: usize,
    triangles: Vec<T>,
    lists: Vec<Vec<usize>>,
}

impl<T> Bands<T> {
    fn new(height: usize, rows: usize) -> Self {
        let rows = rows.max(height.div_ceil(128)).min(height);
        Self {
            rows,
            height,
            triangles: Vec::new(),
            lists: vec![Vec::new(); height.div_ceil(rows)],
        }
    }

    fn push(&mut self, [a, b, c]: [f32; 3], triangle: T) {
        let (lo, hi) = bounds(a, b, c, self.height);
        if lo >= hi {
            return;
        }
        let id = self.triangles.len();
        self.triangles.push(triangle);
        for list in &mut self.lists[lo / self.rows..=(hi - 1) / self.rows] {
            list.push(id);
        }
    }
}

fn bounds(a: f32, b: f32, c: f32, limit: usize) -> (usize, usize) {
    let lo = a.min(b).min(c).floor().max(0.0) as usize;
    let hi = (a.max(b).max(c).ceil().min(limit as f32) as usize).min(limit);
    (lo, hi)
}

struct Coverage<'a> {
    v: [DepthVert; 3],
    inv_area: f32,
    alpha: Option<(&'a TexData, f32)>,
}

impl Coverage<'_> {
    // All edge functions use absolute screen coordinates. Only the address
    // of the depth/visibility sample is local to this strip.
    fn draw(&self, w: usize, y0: usize, depth: &mut [f32], mut win: impl FnMut(usize, [f32; 3])) {
        let [a, b, c] = self.v;
        let inv_area = self.inv_area;
        let (min_x, max_x) = bounds(a.x, b.x, c.x, w);
        let (min_y, max_y) = bounds(a.y, b.y, c.y, y0 + depth.len() / w);
        if min_x >= max_x {
            return;
        }
        for py in min_y.max(y0)..max_y {
            let fy = py as f32 + 0.5;
            for px in min_x..max_x {
                let fx = px as f32 + 0.5;
                let w0 = edge(b.x, b.y, c.x, c.y, fx, fy);
                let w1 = edge(c.x, c.y, a.x, a.y, fx, fy);
                let w2 = edge(a.x, a.y, b.x, b.y, fx, fy);
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let l0 = w0 * inv_area;
                let l1 = w1 * inv_area;
                let l2 = w2 * inv_area;
                let d = l0 * a.d + l1 * b.d + l2 * c.d;
                let idx = (py - y0) * w + px;
                if d > depth[idx] {
                    continue;
                }
                if let Some((tex, cutoff)) = self.alpha {
                    let u = l0 * a.uv[0] + l1 * b.uv[0] + l2 * c.uv[0];
                    let v = l0 * a.uv[1] + l1 * b.uv[1] + l2 * c.uv[1];
                    if tex.alpha_nearest(u, v) < cutoff {
                        continue;
                    }
                }
                depth[idx] = d;
                win(idx, [l0, l1, l2]);
            }
        }
    }
}

/// One projected vertex: screen position, depth, world-space normal,
/// per-vertex colour (linear), and light-space position/depth for the
/// shadow test.
#[derive(Clone, Copy)]
struct Vert {
    x: f32,
    y: f32,
    d: f32, // along view_dir; smaller = nearer the camera
    n: Vec3,
    c: [f32; 3], // per-vertex colour in LINEAR space (white = no change)
    uv: [f32; 2],
    native_v: f32, // card height is independent of pattern scale
    wp: Vec3,      // world position (foliage gradients / ground sample)
    lx: f32,       // light-space screen x
    ly: f32,       // light-space screen y
    ld: f32,       // depth along the light's view direction
}

#[allow(clippy::too_many_arguments)]
fn project_part<'a>(
    part: &Part,
    centre: Vec3,
    right: Vec3,
    cam_up: Vec3,
    view_dir: Vec3,
    scale: f32,
    origin_x: f32,
    origin_y: f32,
    shadow: &ShadowMap,
    textures: &'a TexCache,
    verts: &mut Vec<Vert>,
    bands: &mut Bands<Surface<'a>>,
) {
    let mesh = &part.mesh;
    let tex = part
        .material
        .texture
        .and_then(|k| textures.get(&(k, part.material.texture_seed)));
    let alpha_mask = part.material.texture.map(|k| k.is_alpha()).unwrap_or(false);
    if mesh.indices.len() < 3 {
        return;
    }
    // Project all vertices once.
    let base = verts.len();
    verts.reserve(mesh.positions.len());
    let is_grass = part.material.texture == Some(TextureKind::Grass);
    for (i, p) in mesh.positions.iter().enumerate() {
        let mut wp = Vec3::from_array(*p);
        let uv = mesh.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
        if is_grass {
            // Wind wave: bend by blade-height fraction (1-v).
            wp += wind_offset(wp, 1.0 - uv[1]);
        }
        let rel = wp - centre;
        let n = mesh
            .normals
            .get(i)
            .map(|a| Vec3::from_array(*a))
            .unwrap_or(Vec3::Z);
        let n = if n.length_squared() > 1e-12 {
            n.normalize()
        } else {
            Vec3::Z
        };
        // Per-vertex colour (COLOR_0), converted to linear space. Meshes
        // without colours have an empty `colors` vec, so every vertex
        // defaults to white and the material colour is used unchanged.
        let vc = mesh.colors.get(i).copied().unwrap_or([1.0, 1.0, 1.0]);
        let c = [
            srgb_to_linear(vc[0]),
            srgb_to_linear(vc[1]),
            srgb_to_linear(vc[2]),
        ];
        verts.push(Vert {
            x: origin_x + rel.dot(right) * scale,
            y: origin_y - rel.dot(cam_up) * scale,
            d: rel.dot(view_dir),
            n,
            c,
            uv: part.material.texture_uv(uv),
            native_v: uv[1],
            wp,
            lx: shadow.origin_x + rel.dot(shadow.right) * shadow.scale,
            ly: shadow.origin_y - rel.dot(shadow.up) * shadow.scale,
            ld: rel.dot(shadow.view_dir),
        });
    }

    let verts = &verts[base..];
    // Material colour in linear space, computed once per part.
    let albedo = [
        srgb_to_linear(part.material.color[0]),
        srgb_to_linear(part.material.color[1]),
        srgb_to_linear(part.material.color[2]),
    ];
    // Emissive colour in linear space (black = no emission).
    let emissive = [
        srgb_to_linear(part.material.emissive[0]),
        srgb_to_linear(part.material.emissive[1]),
        srgb_to_linear(part.material.emissive[2]),
    ];

    for tri in mesh.indices.chunks_exact(3) {
        let ia = tri[0] as usize;
        let ib = tri[1] as usize;
        let ic = tri[2] as usize;
        if ia >= verts.len() || ib >= verts.len() || ic >= verts.len() {
            continue; // corrupt index — skip rather than panic
        }
        // Backface culling on the geometric normal (world space): skip
        // triangles whose outward normal points away from the camera.
        let pa = Vec3::from_array(mesh.positions[ia]);
        let pb = Vec3::from_array(mesh.positions[ib]);
        let pc = Vec3::from_array(mesh.positions[ic]);
        let geo_n = (pb - pa).cross(pc - pa);
        if geo_n.length_squared() < 1e-14 {
            continue; // degenerate
        }
        let back_facing = geo_n.dot(view_dir) > 0.0;
        if back_facing && !alpha_mask {
            continue; // facing away from the camera
        }
        // Per-triangle tangent frame from positions + UVs, for normal
        // mapping. Falls back to an arbitrary tangent when UVs are
        // degenerate (normal perturbation then has no direction).
        let (tangent, bitangent) = if tex.is_none() || alpha_mask {
            (Vec3::ZERO, Vec3::ZERO)
        } else {
            let e1 = pb - pa;
            let e2 = pc - pa;
            let (uv_a, uv_b, uv_c) = (verts[ia].uv, verts[ib].uv, verts[ic].uv);
            let duv1 = [uv_b[0] - uv_a[0], uv_b[1] - uv_a[1]];
            let duv2 = [uv_c[0] - uv_a[0], uv_c[1] - uv_a[1]];
            let det = duv1[0] * duv2[1] - duv2[0] * duv1[1];
            if det.abs() > 1e-12 {
                let r = 1.0 / det;
                let t = (e1 * duv2[1] - e2 * duv1[1]) * r;
                let b = (e2 * duv1[0] - e1 * duv2[0]) * r;
                (t.normalize_or_zero(), b.normalize_or_zero())
            } else {
                (Vec3::X, Vec3::Y)
            }
        };

        // Screen-space signed area (y down). Normalise winding so the
        // area is positive; this makes the edge tests uniform.
        let (a, b, c) = (verts[ia], verts[ib], verts[ic]);
        let area = edge(a.x, a.y, b.x, b.y, c.x, c.y);
        if area.abs() < 1e-9 {
            continue;
        }
        let mut indices = [base + ia, base + ib, base + ic];
        if area < 0.0 {
            indices.swap(1, 2);
        }
        let vary = if is_grass {
            hash_world((a.wp + b.wp + c.wp) / 3.0)
        } else {
            0.0
        };
        bands.push(
            [a.y, b.y, c.y],
            Surface {
                indices,
                inv_area: 1.0 / area.abs(),
                back_facing,
                kind: part.material.texture,
                vary,
                albedo,
                metallic: part.material.metallic,
                roughness: part.material.roughness,
                emissive,
                tex,
                alpha_mask,
                tangent,
                bitangent,
            },
        );
    }
}

/// Edge function: twice the signed area of triangle (ax,ay),(bx,by),(px,py).
#[inline]
fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

#[derive(Default)]
struct Scratch {
    depth: Vec<f32>,
    hits: Vec<Hit>,
}

#[derive(Clone, Copy)]
struct Hit {
    id: usize,
    weights: [f32; 3],
}

impl Hit {
    const EMPTY: Self = Self {
        id: usize::MAX,
        weights: [0.0; 3],
    };
}

struct Surface<'a> {
    indices: [usize; 3],
    inv_area: f32,
    back_facing: bool,
    kind: Option<TextureKind>,
    vary: f32,
    albedo: [f32; 3],
    metallic: f32,
    roughness: f32,
    emissive: [f32; 3],
    tex: Option<&'a TexData>,
    alpha_mask: bool,
    tangent: Vec3,
    bitangent: Vec3,
}

impl Surface<'_> {
    fn coverage(&self, verts: &[Vert]) -> Coverage<'_> {
        let v = self.indices.map(|i| {
            let Vert { x, y, d, uv, .. } = verts[i];
            DepthVert { x, y, d, uv }
        });
        let cutoff = if self.kind == Some(TextureKind::Grass) {
            0.36 + 0.20 * self.vary
        } else {
            0.45
        };
        let alpha = self.tex.filter(|_| self.alpha_mask).map(|t| (t, cutoff));
        Coverage {
            v,
            inv_area: self.inv_area,
            alpha,
        }
    }

    fn shade(
        &self,
        verts: &[Vert],
        [l0, l1, l2]: [f32; 3],
        key_dir: Vec3,
        fill_dir: Vec3,
        view_dir: Vec3,
        shadow: &ShadowMap,
    ) -> [u8; 3] {
        let Self {
            kind,
            vary,
            albedo,
            metallic,
            roughness,
            emissive,
            tex,
            alpha_mask,
            tangent,
            bitangent,
            ..
        } = *self;
        let [a, b, c] = self.indices.map(|i| {
            let mut v = verts[i];
            // Alpha cards seen from behind shade like the front.
            if self.back_facing {
                v.n = -v.n;
            }
            v
        });
        let uv = [
            l0 * a.uv[0] + l1 * b.uv[0] + l2 * c.uv[0],
            l0 * a.uv[1] + l1 * b.uv[1] + l2 * c.uv[1],
        ];
        let texel = tex.map(|t| t.sample_linear(uv[0], uv[1]));
        // Interpolated normal (smooth shading where the mesh has
        // smooth normals; flat where it has flat normals).
        let mut n = (a.n * l0 + b.n * l1 + c.n * l2).normalize_or_zero();
        if let Some(t) = tex.filter(|_| !alpha_mask) {
            // Normal-map perturbation in the triangle tangent frame.
            // Alpha cards skip it: their normal map is generic
            // grain, not leaf shape, and cards are the overdraw
            // hotspot.
            let nt = t.sample_normal(uv[0], uv[1]);
            let strength = 1.0;
            let perturbed =
                tangent * (nt.x * strength) + bitangent * (nt.y * strength) + n * nt.z.max(0.15);
            if perturbed.length_squared() > 1e-12 {
                n = perturbed.normalize();
            }
        }
        // Interpolated per-vertex colour (linear) multiplies the
        // material albedo in linear space — white when the mesh has
        // no colours, so the old behaviour is unchanged.
        let wp = a.wp * l0 + b.wp * l1 + c.wp * l2;
        let mut tex_lin = texel.map(|t| [t[0], t[1], t[2]]);
        match kind {
            Some(TextureKind::Grass) => {
                // Sample ground colour at world XY, grade base->tip.
                static GROUND: OnceLock<TexData> = OnceLock::new();
                let g = GROUND
                    .get_or_init(|| TexData::new(TextureKind::Ground, 0))
                    .sample_linear(wp.x * 0.16 + 0.37, wp.y * 0.16 + 0.61);
                let detail = tex_lin
                    .map(|t| (t[1] * 2.3).clamp(0.50, 1.15))
                    .unwrap_or(1.0);
                // Divide out material albedo below by pre-dividing:
                // grass_albedo is absolute, albedo multiplies later.
                let card_v = l0 * a.native_v + l1 * b.native_v + l2 * c.native_v;
                let ga = grass_albedo([g[0], g[1], g[2]], 1.0 - card_v, vary, detail);
                tex_lin = Some([
                    ga[0] / albedo[0].max(1e-4),
                    ga[1] / albedo[1].max(1e-4),
                    ga[2] / albedo[2].max(1e-4),
                ]);
            }
            Some(TextureKind::Leaf) | Some(TextureKind::Needle) => {
                let tint = canopy_tint(wp);
                if let Some(t) = tex_lin.as_mut() {
                    t[0] *= tint[0];
                    t[1] *= tint[1];
                    t[2] *= tint[2];
                }
            }
            _ => {}
        }
        let albedo = [
            albedo[0]
                * (a.c[0] * l0 + b.c[0] * l1 + c.c[0] * l2)
                * tex_lin.map(|t| t[0]).unwrap_or(1.0),
            albedo[1]
                * (a.c[1] * l0 + b.c[1] * l1 + c.c[1] * l2)
                * tex_lin.map(|t| t[1]).unwrap_or(1.0),
            albedo[2]
                * (a.c[2] * l0 + b.c[2] * l1 + c.c[2] * l2)
                * tex_lin.map(|t| t[2]).unwrap_or(1.0),
        ];
        // Shadow test in light space (interpolated the same way).
        let lx = a.lx * l0 + b.lx * l1 + c.lx * l2;
        let ly = a.ly * l0 + b.ly * l1 + c.ly * l2;
        let ld = a.ld * l0 + b.ld * l1 + c.ld * l2;
        let n_dot_l = n.dot(key_dir).max(0.0);
        let key_factor = shadow.visibility(lx, ly, ld, n_dot_l);
        let (metallic, roughness) = tex.map_or((metallic, roughness), |t| {
            t.factors(uv, metallic, roughness)
        });
        shade_pixel(
            &albedo, n, key_dir, fill_dir, -view_dir, metallic, roughness, key_factor, &emissive,
            alpha_mask,
        )
    }
}

/// Lambert shading for one pixel, plus a Blinn-Phong specular term for
/// metals. `albedo` is linear (material colour x per-vertex colour); the
/// result is sRGB u8. `key_factor` is 0 in shadow (key light blocked) and
/// 1 otherwise. `emissive` is linear light the material emits on its
/// own: it is added to the pixel regardless of light or shadow, so an
/// emissive surface still glows in shadow. For `metallic == 0` and
/// `key_factor == 1` with no emissive this is exactly the old
/// Lambert-only shading.
#[allow(clippy::too_many_arguments)]
fn shade_pixel(
    albedo: &[f32; 3],
    n: Vec3,
    key_dir: Vec3,
    fill_dir: Vec3,
    to_camera: Vec3,
    metallic: f32,
    roughness: f32,
    key_factor: f32,
    emissive: &[f32; 3],
    foliage: bool,
) -> [u8; 3] {
    let n = if n.length_squared() > 1e-12 {
        n.normalize()
    } else {
        Vec3::Z
    };
    let metallic = metallic.clamp(0.0, 1.0);
    let roughness = roughness.clamp(0.0, 1.0);
    // Metals have no diffuse response: scale all diffuse light by
    // (1 - metallic).
    let diffuse = 1.0 - metallic;
    // Foliage cards wrap light around the leaf (thin-surface diffuse)
    // instead of going black at grazing angles.
    let n_dot_key = if foliage {
        ((n.dot(key_dir) + 0.55) / 1.55).clamp(0.0, 1.0)
    } else {
        n.dot(key_dir).max(0.0)
    };
    let key = n_dot_key * KEY_INTENSITY * key_factor;
    let fill = n.dot(fill_dir).max(0.0) * FILL_INTENSITY;
    // Hemisphere ambient / AO approximation: up-facing surfaces see
    // more sky, down-facing and crevice normals less.
    let sky = 0.55 + 0.45 * (n.z * 0.5 + 0.5);
    // Backlight translucency for foliage: sun shining through leaves
    // toward the camera adds a warm glow.
    let translucency = if foliage {
        let through = (-key_dir).dot(to_camera).max(0.0).powf(3.0);
        through * 0.35 * key_factor
    } else {
        0.0
    };
    // Specular highlight: Blinn-Phong, strength scales with metallic,
    // tinted by the albedo (the metal's reflectance colour). Roughness
    // controls the highlight width: shininess 4 (rough) to 256 (mirror).
    let shininess = 4.0 + (1.0 - roughness).powi(2) * 252.0;
    // Specular: metals reflect tinted by albedo at full strength;
    // dielectrics get a faint white F0 highlight so smooth surfaces
    // (baubles, roofs, ceramic) read as glossy, not matte plastic.
    let spec_strength = metallic + (1.0 - metallic) * 0.05 * (1.0 - roughness);
    let spec = if spec_strength > 0.01 && key_factor > 0.0 {
        let h = (to_camera + key_dir).normalize_or_zero();
        n.dot(h).max(0.0).powf(shininess) * spec_strength * key_factor
    } else {
        0.0
    };
    let mut out = [0u8; 3];
    for i in 0..3 {
        // Ambient is white; key/fill are tinted. Emissive light is
        // added on top, unlit and unshadowed.
        let light = (AMBIENT * sky + key * KEY_COLOR[i] + fill * FILL_COLOR[i]) * diffuse;
        let spec_tint = if metallic > 0.0 { albedo[i] } else { 1.0 };
        let linear = albedo[i] * light
            + spec_tint * spec * KEY_COLOR[i] * KEY_INTENSITY
            + albedo[i] * translucency * KEY_COLOR[i]
            + emissive[i];
        out[i] = linear_to_srgb_u8(aces_tonemap(linear * 1.15));
    }
    out
}

/// ACES filmic tonemapping approximation (Narkowicz): highlights roll
/// off smoothly instead of clipping to white.
fn aces_tonemap(x: f32) -> f32 {
    let x = x.max(0.0);
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}

/// Convert one sRGB channel (0..1) to linear light.
fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear -> sRGB byte via a 4096-entry LUT (powf per pixel x3 was a
/// measurable slice of frame time).
fn linear_to_srgb_u8(c: f32) -> u8 {
    static LUT: OnceLock<[u8; 4096]> = OnceLock::new();
    let lut = LUT.get_or_init(|| {
        let mut t = [0u8; 4096];
        for (i, e) in t.iter_mut().enumerate() {
            *e = (linear_to_srgb(i as f32 / 4095.0) * 255.0).round() as u8;
        }
        t
    });
    lut[(c.clamp(0.0, 1.0) * 4095.0) as usize]
}

/// Convert one linear-light channel (0..1) to sRGB.
fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_to_u8(c: [f32; 3]) -> [u8; 3] {
    [
        (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn encode_png(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG header: {e}"))?;
        writer
            .write_image_data(rgb)
            .map_err(|e| format!("PNG write: {e}"))?;
        writer.finish().map_err(|e| format!("PNG finish: {e}"))?;
    }
    Ok(out)
}

#[cfg(test)]
mod material_tests {
    use super::*;

    #[test]
    fn resolve_matches_original_transfer_for_every_byte() {
        let decode = srgb_bytes();
        for v in 0..=u8::MAX {
            let linear = srgb_to_linear(v as f32 / 255.0);
            assert_eq!(decode[v as usize].to_bits(), linear.to_bits());
            let sum = linear + linear + linear + linear;
            assert_eq!(
                resolve([v; 4], decode),
                (linear_to_srgb(sum * 0.25) * 255.).round() as u8
            );
        }
    }

    #[test]
    fn packed_channels_are_linear_and_change_the_render() {
        let mut scene = crate::eval_script(
            r#"p = box(1, 0.1, 1) | rot(-34,0,0) | rot(0,57,0) | mat("plate", texture="metal_plate", seed=17, metallic=0.8, roughness=0.9)"#
        ).unwrap();
        let mut textures = build_tex_cache(&scene);
        let key = (TextureKind::MetalPlate, 17);
        let render =
            |scene: &Scene, cache: &TexCache| render_rgb(scene, 128, 128, cache).unwrap().0;
        let mapped = render(&scene, &textures);

        // Only change G. At G=0 the whole image must agree with setting
        // the material roughness factor to zero in the original scene.
        let data = textures.get_mut(&key).unwrap();
        let map = data.metallic_roughness.as_mut().unwrap();
        let original = map.clone();
        for texel in map.chunks_mut(3) {
            texel[1] = 0;
        }
        let glossy = render(&scene, &textures);
        assert!(
            mapped != glossy,
            "changing only roughness must affect shading"
        );
        textures.get_mut(&key).unwrap().metallic_roughness = Some(original);
        scene.parts[0].material.roughness = 0.;
        assert!(glossy == render(&scene, &textures));

        let tex = textures.get_mut(&key).unwrap();
        let map = tex.metallic_roughness.as_mut().unwrap();
        map[0..3].copy_from_slice(&[0, 128, 64]);
        let (m, r) = tex.factors([0.5 / TEXTURE_SIZE as f32; 2], 0.8, 0.9);
        assert!((m - 0.8 * 64. / 255.).abs() < 1e-6);
        assert!((r - 0.9 * 128. / 255.).abs() < 1e-6);
    }
}

#[cfg(test)]
mod foliage_tests {
    use super::*;

    #[test]
    fn grass_tip_brighter_than_ground_base() {
        let ground = [0.04, 0.07, 0.02];
        let base = grass_albedo(ground, 0.0, 0.5, 1.0);
        let tip = grass_albedo(ground, 1.0, 0.5, 1.0);
        assert!(tip[1] > base[1] * 2.0, "tip {tip:?} vs base {base:?}");
        // Base tracks the sampled ground colour.
        let dry = grass_albedo([0.12, 0.07, 0.02], 0.0, 0.5, 1.0);
        assert!(dry[0] > base[0], "dry ground -> warmer base");
    }

    #[test]
    fn per_instance_variation_and_edges() {
        let a = hash_world(Vec3::new(0.10, 0.20, 0.15));
        let b = hash_world(Vec3::new(1.10, 0.20, 0.15));
        assert_ne!(a, b);
        assert_eq!(a, hash_world(Vec3::new(0.10, 0.20, 0.15)), "deterministic");
        let dark = grass_albedo([0.04, 0.07, 0.02], 0.6, 0.0, 1.0);
        let bright = grass_albedo([0.04, 0.07, 0.02], 0.6, 1.0, 1.0);
        assert!(bright[1] > dark[1]);
    }

    #[test]
    fn wind_bends_tips_not_bases_and_waves() {
        let base = wind_offset(Vec3::new(0.0, 0.0, 0.0), 0.0);
        assert_eq!(base, Vec3::ZERO, "base planted");
        let tip = wind_offset(Vec3::new(0.0, 0.0, 0.3), 1.0);
        assert!(tip.x > 0.01 && tip.z < 0.0, "tip bends + drops: {tip:?}");
        // Wave: neighbouring field positions bend by different amounts.
        let t1 = wind_offset(Vec3::new(1.16, 0.0, 0.3), 1.0).length();
        let t2 = wind_offset(Vec3::new(-1.16, 0.0, 0.3), 1.0).length();
        assert!((t1 - t2).abs() > 0.01, "wave bands: {t1} vs {t2}");
    }

    #[test]
    fn canopy_gradient_varies_with_world_position() {
        let shade = canopy_tint(Vec3::new(-3.0, -2.0, 1.0));
        let lit = canopy_tint(Vec3::new(3.0, 2.0, 4.0));
        assert!(
            lit[0] > shade[0] && lit[1] > shade[1],
            "{shade:?} -> {lit:?}"
        );
        assert_eq!(
            lit,
            canopy_tint(Vec3::new(3.0, 2.0, 4.0)),
            "same point, same tint"
        );
    }
}
