//! Software renderer — v2. Rasterizes a scene to a PNG (no GPU, no Blender).
//!
//! Fixed pipeline (no caller-supplied camera or lights):
//! * Camera: isometric, from direction (1, -1, 0.8), orthographic, framed
//!   from the scene bounding box so the object fills ~72% of the frame.
//! * Lighting: warm-white key light from upper front-right, a weak cool
//!   fill from the opposite side, plus flat ambient. Lambert diffuse on
//!   interpolated vertex normals.
//! * Colour: material colours are sRGB (as in scripts); shading happens in
//!   LINEAR space and the final pixel is converted back to sRGB, matching
//!   the glTF exporter's `srgb_to_linear` behaviour.
//!
//! Documented limits (v1):
//! * No shadows, no ground plane, no transparency, no environment map.
//! * `metallic` is ignored — metals render as diffuse (they will look
//!   darker/flatter than in Cycles, but keep their colour).
//! * No texture maps (materials are flat colours).
//! * Rasterizer uses a `>= 0` edge rule with a `<=` depth test, so a shared
//!   edge pixel may be drawn by both adjacent triangles; the later triangle
//!   wins. No visible holes, at most a 1 px seam colour choice.

use crate::mesh::{Part, Scene};
use glam::Vec3;

/// Background colour, sRGB (light cream, like the Blender reference renders).
const BG_SRGB: [f32; 3] = [0.96, 0.94, 0.90];

/// Fraction of the frame (along the object's larger projected axis) that
/// the object should occupy.
const FRAME_FILL: f32 = 0.72;

/// Key light: warm white, from upper front-right (camera-relative).
const KEY_INTENSITY: f32 = 1.0;
const KEY_COLOR: [f32; 3] = [1.0, 0.95, 0.86];
/// Fill light: weak, cool, from the opposite side so backs don't go black.
const FILL_INTENSITY: f32 = 0.30;
const FILL_COLOR: [f32; 3] = [0.85, 0.90, 1.0];
/// Flat ambient so dark materials still read.
const AMBIENT: f32 = 0.30;

/// Render `scene` to PNG bytes (RGB, 8 bit).
///
/// Fixed isometric camera, orthographic projection, Lambert shading.
/// Returns a valid PNG even for an empty scene (plain background).
pub fn render_png(scene: &Scene, width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("render_png: width and height must be non-zero".to_string());
    }
    let w = width as usize;
    let h = height as usize;

    // Framebuffer: RGB bytes, pre-filled with the background colour.
    let bg = srgb_to_u8(BG_SRGB);
    let mut pixels = vec![0u8; w * h * 3];
    for px in pixels.chunks_exact_mut(3) {
        px[0] = bg[0];
        px[1] = bg[1];
        px[2] = bg[2];
    }
    // Depth buffer: distance along the view direction; smaller = nearer.
    let mut depth = vec![f32::INFINITY; w * h];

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

        for part in scene.exported() {
            rasterize_part(
                part,
                centre,
                right,
                cam_up,
                view_dir,
                scale,
                origin_x,
                origin_y,
                key_dir,
                fill_dir,
                w,
                h,
                &mut pixels,
                &mut depth,
            );
        }
    }

    encode_png(&pixels, width, height)
}

/// One projected vertex: screen position, depth, world-space normal.
#[derive(Clone, Copy)]
struct Vert {
    x: f32,
    y: f32,
    d: f32, // along view_dir; smaller = nearer the camera
    n: Vec3,
}

fn rasterize_part(
    part: &Part,
    centre: Vec3,
    right: Vec3,
    cam_up: Vec3,
    view_dir: Vec3,
    scale: f32,
    origin_x: f32,
    origin_y: f32,
    key_dir: Vec3,
    fill_dir: Vec3,
    w: usize,
    h: usize,
    pixels: &mut [u8],
    depth: &mut [f32],
) {
    let mesh = &part.mesh;
    if mesh.indices.len() < 3 {
        return;
    }
    // Project all vertices once.
    let mut verts: Vec<Vert> = Vec::with_capacity(mesh.positions.len());
    for (i, p) in mesh.positions.iter().enumerate() {
        let wp = Vec3::from_array(*p);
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
        verts.push(Vert {
            x: origin_x + rel.dot(right) * scale,
            y: origin_y - rel.dot(cam_up) * scale,
            d: rel.dot(view_dir),
            n,
        });
    }

    // Material colour in linear space, computed once per part.
    let albedo = [
        srgb_to_linear(part.material.color[0]),
        srgb_to_linear(part.material.color[1]),
        srgb_to_linear(part.material.color[2]),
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
        if geo_n.dot(view_dir) > 0.0 {
            continue; // facing away from the camera
        }

        // Screen-space signed area (y down). Normalise winding so the
        // area is positive; this makes the edge tests uniform.
        let mut v = [verts[ia], verts[ib], verts[ic]];
        let area = edge(v[0].x, v[0].y, v[1].x, v[1].y, v[2].x, v[2].y);
        if area.abs() < 1e-9 {
            continue;
        }
        if area < 0.0 {
            v.swap(1, 2);
        }
        rasterize_triangle(
            v[0], v[1], v[2], area.abs(), albedo, key_dir, fill_dir, w, h, pixels, depth,
        );
    }
}

/// Edge function: twice the signed area of triangle (ax,ay),(bx,by),(px,py).
#[inline]
fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

#[allow(clippy::too_many_arguments)]
fn rasterize_triangle(
    a: Vert,
    b: Vert,
    c: Vert,
    area: f32,
    albedo: [f32; 3],
    key_dir: Vec3,
    fill_dir: Vec3,
    w: usize,
    h: usize,
    pixels: &mut [u8],
    depth: &mut [f32],
) {
    // Pixel bounding box, clamped to the frame (handles triangles that
    // stick out of the frame).
    let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
    let max_x = a.x.max(b.x).max(c.x).ceil().min(w as f32) as usize;
    let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
    let max_y = a.y.max(b.y).max(c.y).ceil().min(h as f32) as usize;
    if min_x >= max_x || min_y >= max_y {
        return;
    }
    let inv_area = 1.0 / area;

    for py in min_y..max_y {
        let fy = py as f32 + 0.5;
        for px in min_x..max_x {
            let fx = px as f32 + 0.5;
            let w0 = edge(b.x, b.y, c.x, c.y, fx, fy);
            let w1 = edge(c.x, c.y, a.x, a.y, fx, fy);
            let w2 = edge(a.x, a.y, b.x, b.y, fx, fy);
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            // Barycentric weights.
            let l0 = w0 * inv_area;
            let l1 = w1 * inv_area;
            let l2 = w2 * inv_area;
            let d = l0 * a.d + l1 * b.d + l2 * c.d;
            let idx = py * w + px;
            if d > depth[idx] {
                continue; // behind what is already drawn
            }
            depth[idx] = d;
            // Interpolated normal (smooth shading where the mesh has
            // smooth normals; flat where it has flat normals).
            let n = (a.n * l0 + b.n * l1 + c.n * l2).normalize_or_zero();
            let rgb = shade_pixel(&albedo, n, key_dir, fill_dir);
            let o = idx * 3;
            pixels[o] = rgb[0];
            pixels[o + 1] = rgb[1];
            pixels[o + 2] = rgb[2];
        }
    }
}

/// Lambert shading for one pixel. `albedo` is linear; the result is sRGB u8.
fn shade_pixel(albedo: &[f32; 3], n: Vec3, key_dir: Vec3, fill_dir: Vec3) -> [u8; 3] {
    let n = if n.length_squared() > 1e-12 {
        n.normalize()
    } else {
        Vec3::Z
    };
    let key = n.dot(key_dir).max(0.0) * KEY_INTENSITY;
    let fill = n.dot(fill_dir).max(0.0) * FILL_INTENSITY;
    let mut out = [0u8; 3];
    for i in 0..3 {
        // Ambient is white; key/fill are tinted.
        let light = AMBIENT + key * KEY_COLOR[i] + fill * FILL_COLOR[i];
        out[i] = (linear_to_srgb(albedo[i] * light) * 255.0).round() as u8;
    }
    out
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
