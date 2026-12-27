//! Procedural tiles shared by the software renderer and GLB exporter.
//! Seed zero retains the original images for all legacy materials.
//! Pattern colour, normal and packed material channels use one surface
//! sample per texel. Only base colour is sRGB.

mod pattern;

/// Texture image size (square, px). Each noise lattice wraps at its own period.
pub const TEXTURE_SIZE: usize = 256;

/// A built-in procedural texture kind, named in scripts as
/// `mat("...", texture="plaster")`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextureKind {
    Plaster,
    Concrete,
    Wood,
    Bark,
    Leaf,
    Sakura,
    Needle,
    Grass,
    Ground,
    Brick,
    RoofTile,
    Stone,
    MetalPlate,
    Fabric,
}

impl TextureKind {
    /// Parse a script texture name. `None` for an unknown name (the
    /// script evaluator turns this into an error).
    pub fn from_name(name: &str) -> Option<TextureKind> {
        match name {
            "plaster" => Some(TextureKind::Plaster),
            "concrete" => Some(TextureKind::Concrete),
            "wood" => Some(TextureKind::Wood),
            "bark" => Some(TextureKind::Bark),
            "leaf" => Some(TextureKind::Leaf),
            "sakura" => Some(TextureKind::Sakura),
            "needle" => Some(TextureKind::Needle),
            "grass" => Some(TextureKind::Grass),
            "ground" => Some(TextureKind::Ground),
            "brick" => Some(TextureKind::Brick),
            "roof_tile" => Some(TextureKind::RoofTile),
            "stone" => Some(TextureKind::Stone),
            "metal_plate" => Some(TextureKind::MetalPlate),
            "fabric" => Some(TextureKind::Fabric),
            _ => None,
        }
    }

    /// The script name for this kind.
    pub fn name(self) -> &'static str {
        match self {
            TextureKind::Plaster => "plaster",
            TextureKind::Concrete => "concrete",
            TextureKind::Wood => "wood",
            TextureKind::Bark => "bark",
            TextureKind::Leaf => "leaf",
            TextureKind::Sakura => "sakura",
            TextureKind::Needle => "needle",
            TextureKind::Grass => "grass",
            TextureKind::Ground => "ground",
            TextureKind::Brick => "brick",
            TextureKind::RoofTile => "roof_tile",
            TextureKind::Stone => "stone",
            TextureKind::MetalPlate => "metal_plate",
            TextureKind::Fabric => "fabric",
        }
    }

    /// Alpha-masked card textures (leaf-cluster cards etc.): exported
    /// with glTF alphaMode=MASK + doubleSided.
    pub fn is_alpha(self) -> bool {
        matches!(self, TextureKind::Leaf | TextureKind::Sakura
            | TextureKind::Needle | TextureKind::Grass)
    }

    fn is_pattern(self) -> bool {
        matches!(
            self,
            Self::Brick | Self::RoofTile | Self::Stone | Self::MetalPlate | Self::Fabric
        )
    }

    /// Per-kind normal-map strength (scales the heightfield gradient
    /// before it is baked into the normal map).
    fn normal_strength(self) -> f32 {
        match self {
            TextureKind::Plaster => 2.0,
            TextureKind::Concrete => 3.0,
            TextureKind::Wood => 1.5,
            TextureKind::Bark => 4.0,
            TextureKind::Ground => 2.5,
            TextureKind::Brick => 1.65,
            TextureKind::RoofTile => 1.9,
            TextureKind::Stone => 1.85,
            TextureKind::MetalPlate => 1.65,
            TextureKind::Fabric => 1.1,
            _ => 0.8,
        }
    }
}

// ---------------------------------------------------------------------------
// Deterministic value noise (wrapping lattice -> seamless tiling)
// ---------------------------------------------------------------------------

/// Integer hash -> [0, 1). Pure function of its inputs.
fn hash2(ix: i32, iy: i32, seed: u32) -> f32 {
    let mut h = (ix as u32)
        .wrapping_mul(0x8da6_b343)
        ^ (iy as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 16;
    h = h.wrapping_mul(0x21f0_aaad);
    h ^= h >> 15;
    h = h.wrapping_mul(0x735a_2d97);
    h ^= h >> 15;
    (h as f32) / (u32::MAX as f32)
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Value noise at (x, y), with a wrapping lattice of `grid` cells per
/// tile. `x` and `y` are in lattice units, in [0, grid).
fn value_noise(x: f32, y: f32, grid: i32, seed: u32) -> f32 {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let x1 = (x0 + 1).rem_euclid(grid);
    let y1 = (y0 + 1).rem_euclid(grid);
    let x0 = x0.rem_euclid(grid);
    let y0 = y0.rem_euclid(grid);
    let fx = smooth(x - x.floor());
    let fy = smooth(y - y.floor());
    let v00 = hash2(x0, y0, seed);
    let v10 = hash2(x1, y0, seed);
    let v01 = hash2(x0, y1, seed);
    let v11 = hash2(x1, y1, seed);
    let a = v00 + (v10 - v00) * fx;
    let b = v01 + (v11 - v01) * fx;
    a + (b - a) * fy
}

/// Fractal Brownian motion over `octaves` of value noise. `u`/`v` are
/// in [0, 1) tile space; `base_grid` is the coarsest lattice size and
/// doubles each octave (so every octave still wraps the tile).
fn fbm(u: f32, v: f32, base_grid: i32, octaves: u32, seed: u32) -> f32 {
    let mut amp = 0.5f32;
    let mut sum = 0.0f32;
    let mut norm = 0.0f32;
    let mut grid = base_grid;
    for o in 0..octaves {
        sum += amp * value_noise(u * grid as f32, v * grid as f32, grid, seed.wrapping_add(o * 101));
        norm += amp;
        amp *= 0.5;
        grid *= 2;
    }
    sum / norm
}

/// Anisotropic fBm: the lattice is `grid_u` cells across U and `grid_v`
/// across V, so features stretch along one axis (used for concrete
/// drip streaks and wood grain).
fn fbm_aniso(u: f32, v: f32, grid_u: i32, grid_v: i32, octaves: u32, seed: u32) -> f32 {
    let mut amp = 0.5f32;
    let mut sum = 0.0f32;
    let mut norm = 0.0f32;
    let mut gu = grid_u;
    let mut gv = grid_v;
    for o in 0..octaves {
        // One noise call with independent U/V lattices: sample the
        // wrapping lattice on a (gu x gv) grid by scaling each axis.
        let x = u * gu as f32;
        let y = v * gv as f32;
        // value_noise wraps a square grid; emulate a rectangular grid
        // by hashing lattice points directly here.
        let x0 = x.floor() as i32;
        let y0 = y.floor() as i32;
        let x1 = (x0 + 1).rem_euclid(gu);
        let y1 = (y0 + 1).rem_euclid(gv);
        let x0 = x0.rem_euclid(gu);
        let y0 = y0.rem_euclid(gv);
        let fx = smooth(x - x.floor());
        let fy = smooth(y - y.floor());
        let s = seed.wrapping_add(o * 101);
        let a = hash2(x0, y0, s) + (hash2(x1, y0, s) - hash2(x0, y0, s)) * fx;
        let b = hash2(x0, y1, s) + (hash2(x1, y1, s) - hash2(x0, y1, s)) * fx;
        sum += amp * (a + (b - a) * fy);
        norm += amp;
        amp *= 0.5;
        gu *= 2;
        gv *= 2;
    }
    sum / norm
}

// ---------------------------------------------------------------------------
// Heightfields (smooth — no per-pixel grain, so the normal map stays clean)
// ---------------------------------------------------------------------------

/// Smooth height in [0, 1] for one tile position. The same field drives
/// both the colour image and the normal map, so bumps line up with the
/// visible variation.
fn legacy_height(kind: TextureKind, u: f32, v: f32, seed: u32) -> f32 {
    match kind {
        TextureKind::Plaster => {
            // Broad soft mottling + fine grain.
            let blotch = fbm(u, v, 8, 3, 11 ^ seed);
            let grain = fbm(u, v, 48, 2, 23 ^ seed);
            0.62 * blotch + 0.38 * grain
        }
        TextureKind::Concrete => {
            // Large blotches + fine grain + faint vertical drip streaks
            // (features stretched along V: slow variation in V).
            let blotch = fbm(u, v, 4, 3, 31 ^ seed);
            let grain = fbm(u, v, 64, 2, 47 ^ seed);
            let streak = fbm_aniso(u, v, 48, 3, 2, 59 ^ seed);
            0.55 * blotch + 0.30 * grain + 0.15 * streak
        }
        TextureKind::Wood => {
            // Grain running along U: slow variation along U, fast along
            // V, plus thin warped growth-ring lines. The lines are
            // narrow (a low power keeps the dark line thin with a soft
            // edge) and low-weight, so the grain stays subtle rather
            // than reading as regular ripples.
            let warp = fbm(u, v, 4, 2, 71 ^ seed);
            let grain = fbm_aniso(u, v, 6, 48, 2, 83 ^ seed);
            let band = (v * 26.0 + 3.0 * warp).fract();
            let s = (band * std::f32::consts::PI).sin().abs();
            let thin = s.powf(0.35);
            0.78 * grain + 0.22 * thin
        }
        TextureKind::Bark => {
            // Vertical fissure ridges: fast variation around the trunk
            // (U), slow along it (V), warped so ridges wander.
            let warp = fbm(u, v, 4, 2, 131 ^ seed);
            let ridge = fbm_aniso(u, v, 42, 3, 3, 137 ^ seed);
            let crack = ((u * 13.0 + 2.5 * warp).fract() - 0.5).abs() * 2.0;
            0.68 * ridge + 0.32 * crack.powf(0.6)
        }
        TextureKind::Ground => {
            0.6 * fbm(u, v, 6, 3, 149 ^ seed) + 0.4 * fbm(u, v, 48, 2, 151 ^ seed)
        }
        _ => 0.5 + 0.5 * fbm(u, v, 16, 2, 157 ^ seed),
    }
}

/// Legacy base-colour brightness in [0, 1] for one pixel. Grayscale: the
/// material's `baseColorFactor` supplies the tint. Per-pixel grain and
/// speckles live here only (not in the heightfield, so the normal map
/// stays smooth).
fn color_brightness(kind: TextureKind, px: usize, py: usize, size: usize, seed: u32) -> f32 {
    let u = px as f32 / size as f32;
    let v = py as f32 / size as f32;
    let h = legacy_height(kind, u, v, seed);
    // Fine per-pixel grain (deterministic hash, +-2%).
    let grain = (hash2(px as i32, py as i32, 911 ^ seed) - 0.5) * 0.04;
    let mut b = match kind {
        TextureKind::Plaster => 0.84 + 0.16 * h,
        TextureKind::Concrete => 0.72 + 0.28 * h,
        TextureKind::Wood => 0.74 + 0.26 * h,
        _ => 0.7 + 0.3 * h,
    } + grain;
    if kind == TextureKind::Concrete {
        // Sparse dark speckles (aggregate pits) and rare light flecks.
        let s = hash2(px as i32, py as i32, 733 ^ seed);
        if s > 0.996 {
            b *= 0.78;
        } else if s < 0.004 {
            b = (b * 1.08).min(1.0);
        }
    }
    b.clamp(0.0, 1.0)
}

// ---------------------------------------------------------------------------
// Image generation + PNG encoding
// ---------------------------------------------------------------------------

/// Seed-zero RGB8 image (row-major, `TEXTURE_SIZE` square).
/// For cards, bark and ground use [color_rgba] to get their actual colours.
pub fn color_image(kind: TextureKind) -> Vec<u8> {
    if kind.is_pattern() {
        return rgb(&generate(kind, 0).rgba);
    }
    legacy_rgb(kind, 0)
}

fn legacy_rgb(kind: TextureKind, seed: u32) -> Vec<u8> {
    let size = TEXTURE_SIZE;
    let mut out = Vec::with_capacity(size * size * 3);
    for py in 0..size {
        for px in 0..size {
            let b = (color_brightness(kind, px, py, size, seed) * 255.0).round() as u8;
            out.push(b);
            out.push(b);
            out.push(b);
        }
    }
    out
}

/// RGB8 normal map for a kind, from the heightfield gradient
/// (OpenGL convention: +Y up). Row-major, `TEXTURE_SIZE` square.
pub fn normal_image(kind: TextureKind) -> Vec<u8> {
    if kind.is_pattern() {
        return generate(kind, 0).normal;
    }
    normal_from_heights(kind, &legacy_heights(kind, 0))
}

fn legacy_heights(kind: TextureKind, seed: u32) -> Vec<f32> {
    let s = TEXTURE_SIZE as f32;
    (0..TEXTURE_SIZE * TEXTURE_SIZE)
        .map(|i| {
            legacy_height(
                kind,
                (i % TEXTURE_SIZE) as f32 / s,
                (i / TEXTURE_SIZE) as f32 / s,
                seed,
            )
        })
        .collect()
}

fn normal_from_heights(kind: TextureKind, h: &[f32]) -> Vec<u8> {
    let size = TEXTURE_SIZE;
    let strength = kind.normal_strength();
    let at = |px: usize, py: usize| -> f32 { h[(py % size) * size + (px % size)] };
    let mut out = Vec::with_capacity(size * size * 3);
    for py in 0..size {
        for px in 0..size {
            let dx = (at(px + 1, py) - at(px + size - 1, py)) * strength;
            let dy = (at(px, py + 1) - at(px, py + size - 1)) * strength;
            let inv = 1.0 / (dx * dx + dy * dy + 1.0).sqrt();
            let nx = -dx * inv;
            let ny = -dy * inv;
            let nz = inv;
            out.push(((nx * 0.5 + 0.5) * 255.0).round() as u8);
            out.push(((ny * 0.5 + 0.5) * 255.0).round() as u8);
            out.push(((nz * 0.5 + 0.5) * 255.0).round() as u8);
        }
    }
    out
}

/// Encode an RGB8 image as PNG bytes (via the `png` crate).
pub fn encode_png_rgb(rgb: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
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

// ---- Round-4 experiment: RGBA card/bark textures (procedural) ----
fn set_px(buf: &mut [u8], x: i32, y: i32, c: [u8; 4]) {
    let s = TEXTURE_SIZE as i32;
    if x < 0 || y < 0 || x >= s || y >= s { return; }
    let i = ((y * s + x) * 4) as usize;
    buf[i..i + 4].copy_from_slice(&c);
}
fn ellipse(buf: &mut [u8], cx: f32, cy: f32, rx: f32, ry: f32, ang: f32, c: [u8; 4]) {
    let (ca, sa) = (ang.cos(), ang.sin());
    let ext = rx.max(ry) + 1.0;
    for y in (cy - ext) as i32..=(cy + ext) as i32 {
        for x in (cx - ext) as i32..=(cx + ext) as i32 {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            let lx = dx * ca + dy * sa;
            let ly = -dx * sa + dy * ca;
            // pointed leaf tip: taper width toward +x end
            let taper = 1.0 - 0.55 * (lx / rx).clamp(0.0, 1.0);
            if (lx / rx).powi(2) + (ly / (ry * taper.max(0.2))).powi(2) <= 1.0 {
                set_px(buf, x, y, c);
            }
        }
    }
}
fn line(buf: &mut [u8], x0: f32, y0: f32, x1: f32, y1: f32, w: f32, c: [u8; 4]) {
    let steps = ((x1 - x0).hypot(y1 - y0) * 2.0).ceil() as i32 + 1;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
        let r = (w * (1.0 - 0.6 * t)).max(0.6);
        for yy in (y - r) as i32..=(y + r) as i32 {
            for xx in (x - r) as i32..=(x + r) as i32 {
                if (xx as f32 - x).hypot(yy as f32 - y) <= r { set_px(buf, xx, yy, c); }
            }
        }
    }
}
/// Seed-zero sRGB base colour plus alpha, in row-major RGBA8 order.
pub fn color_rgba(kind: TextureKind) -> Vec<u8> {
    if kind.is_pattern() {
        return generate(kind, 0).rgba;
    }
    legacy_rgba(kind, 0)
}

fn legacy_rgba(kind: TextureKind, seed: u32) -> Vec<u8> {
    let rnd = |i: i32, channel: i32| hash2(i, channel, 4242 ^ seed);
    let size = TEXTURE_SIZE;
    let mut buf = vec![0u8; size * size * 4];
    match kind {
        TextureKind::Bark | TextureKind::Ground => {
            for py in 0..size { for px in 0..size {
                let (u, v) = (px as f32 / size as f32, py as f32 / size as f32);
                let h = legacy_height(kind, u, v, seed);
                let grain = (hash2(px as i32, py as i32, 911 ^ seed) - 0.5) * 0.08;
                let c = if kind == TextureKind::Bark {
                    let t = (h + grain).clamp(0.0, 1.0);
                    // deep fissure brown -> grey-brown ridge -> moss tint
                    let moss = fbm(u, v, 5, 2, 163 ^ seed);
                    let mut r = 62.0 + 96.0 * t;
                    let mut g = 48.0 + 76.0 * t;
                    let b = 36.0 + 54.0 * t;
                    if moss > 0.62 && t > 0.45 { g += 26.0; r -= 12.0; }
                    [r as u8, g as u8, b as u8, 255]
                } else {
                    let t = (h + grain).clamp(0.0, 1.0);
                    let dry = fbm(u, v, 4, 2, 167 ^ seed);
                    [(52.0 + 58.0 * t + 30.0 * dry) as u8,
                     (62.0 + 66.0 * t) as u8, (30.0 + 34.0 * t) as u8, 255]
                };
                set_px(&mut buf, px as i32, py as i32, c);
            } }
        }
        TextureKind::Leaf => {
            for i in 0..200 {
                let cx = rnd(i, 1) * 256.0; let cy = rnd(i, 2) * 256.0;
                let ang = rnd(i, 3) * std::f32::consts::TAU;
                let len = 12.0 + rnd(i, 4) * 16.0;
                let wid = len * (0.32 + rnd(i, 5) * 0.14);
                let t = rnd(i, 6);
                let c = [(48.0 + 52.0 * t) as u8, (92.0 + 74.0 * t) as u8,
                         (40.0 + 34.0 * t) as u8, 255];
                ellipse(&mut buf, cx, cy, len, wid, ang, c);
                let (dx, dy) = (ang.cos(), ang.sin());
                line(&mut buf, cx - dx * len * 0.85, cy - dy * len * 0.85,
                     cx + dx * len * 0.95, cy + dy * len * 0.95, 1.1,
                     [c[0] / 2, c[1] / 2 + 18, c[2] / 2, 255]);
            }
        }
        TextureKind::Sakura => {
            for i in 0..26 { // sparse young leaves behind blossoms
                let cx = rnd(i, 11) * 256.0; let cy = rnd(i, 12) * 256.0;
                ellipse(&mut buf, cx, cy, 15.0 + rnd(i, 13) * 10.0, 6.0,
                        rnd(i, 14) * std::f32::consts::TAU, [86, 128, 62, 255]);
            }
            for i in 0..85 {
                let cx = rnd(i, 21) * 256.0; let cy = rnd(i, 22) * 256.0;
                let r = 7.0 + rnd(i, 23) * 8.0;
                let t = rnd(i, 24);
                let petal = [(238.0 + 17.0 * t) as u8, (150.0 + 62.0 * t) as u8,
                             (178.0 + 52.0 * t) as u8, 255];
                for k in 0..5 {
                    let a = k as f32 * std::f32::consts::TAU / 5.0 + rnd(i, 25);
                    ellipse(&mut buf, cx + a.cos() * r * 0.72, cy + a.sin() * r * 0.72,
                            r * 0.78, r * 0.55, a, petal);
                }
                ellipse(&mut buf, cx, cy, r * 0.34, r * 0.34, 0.0, [252, 226, 196, 255]);
                ellipse(&mut buf, cx, cy, r * 0.16, r * 0.16, 0.0, [214, 96, 128, 255]);
            }
            for i in 0..30 { // deep-pink buds
                ellipse(&mut buf, rnd(i, 31) * 256.0, rnd(i, 32) * 256.0,
                        4.5, 3.2, rnd(i, 33) * 3.0, [222, 104, 142, 255]);
            }
        }
        TextureKind::Needle => {
            for i in 0..34 {
                let x0 = rnd(i, 41) * 256.0; let y0 = rnd(i, 42) * 256.0;
                let ang = rnd(i, 43) * std::f32::consts::TAU;
                let len = 62.0 + rnd(i, 44) * 58.0;
                let (dx, dy) = (ang.cos(), ang.sin());
                line(&mut buf, x0, y0, x0 + dx * len, y0 + dy * len, 2.2, [74, 52, 34, 255]);
                for j in 0..26 {
                    let t = j as f32 / 26.0;
                    let (bx, by) = (x0 + dx * len * t, y0 + dy * len * t);
                    for side in [-1.0f32, 1.0] {
                        let na = ang + side * (0.65 + rnd(i * 31 + j, 45) * 0.35);
                        let nl = (15.0 + rnd(i * 31 + j, 46) * 17.0) * (1.0 - 0.35 * t);
                        let g = 74.0 + rnd(i * 31 + j, 47) * 62.0;
                        line(&mut buf, bx, by, bx + na.cos() * nl, by + na.sin() * nl,
                             1.5, [(g * 0.42) as u8, g as u8, (g * 0.55) as u8, 255]);
                    }
                }
            }
        }
        TextureKind::Grass => {
            // Dense, short, thin, near-vertical blades in tufts.
            // (The old 150 tall, thick, heavily-leaning blades read as
            // seaweed ribbons once stretched over a grass card.)
            for tuft in 0..58 {
                let tx = rnd(tuft, 51) * 256.0;
                let tuft_h = 0.65 + rnd(tuft, 55) * 0.55;
                for b in 0..11 {
                    let i = tuft * 11 + b;
                    let x0 = tx + (rnd(i, 56) - 0.5) * 22.0;
                    // Short blades: most of the card stays open at the
                    // top, heights vary so the silhouette is uneven.
                    let h = (46.0 + rnd(i, 52).powi(2) * 105.0) * tuft_h;
                    // Slight lean only, fanning out from the tuft centre.
                    let lean = (x0 - tx) * 0.55 + (rnd(i, 53) - 0.5) * 13.0;
                    let t = rnd(i, 54);
                    // Dark base -> sunlit tip, drawn in 3 tapered
                    // segments so blades narrow to a point.
                    let base = [(30.0 + 30.0 * t) as u8, (66.0 + 44.0 * t) as u8,
                                (24.0 + 20.0 * t) as u8, 255];
                    let mid = [(46.0 + 42.0 * t) as u8, (98.0 + 58.0 * t) as u8,
                               (32.0 + 24.0 * t) as u8, 255];
                    let tip = [(78.0 + 56.0 * t) as u8, (138.0 + 66.0 * t) as u8,
                               (44.0 + 28.0 * t) as u8, 255];
                    let (x1, y1) = (x0 + lean * 0.3, 256.0 - h * 0.45);
                    let (x2, y2) = (x0 + lean * 0.75, 256.0 - h * 0.8);
                    line(&mut buf, x0, 256.0, x1, y1, 1.35, base);
                    line(&mut buf, x1, y1, x2, y2, 1.0, mid);
                    line(&mut buf, x2, y2, x0 + lean, 256.0 - h, 0.65, tip);
                }
            }
        }
        _ => {
            let img = legacy_rgb(kind, seed);
            for i in 0..size * size {
                buf[i * 4] = img[i * 3]; buf[i * 4 + 1] = img[i * 3 + 1];
                buf[i * 4 + 2] = img[i * 3 + 2]; buf[i * 4 + 3] = 255;
            }
        }
    }
    buf
}
pub fn encode_png_rgba(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| format!("PNG header: {e}"))?;
        writer.write_image_data(rgba).map_err(|e| format!("PNG write: {e}"))?;
        writer.finish().map_err(|e| format!("PNG finish: {e}"))?;
    }
    Ok(out)
}

/// Row-major 256-square images for one (kind, seed). The packed RGB
/// texture is linear data: R reserved, G roughness, B metallic. Channels
/// multiply the corresponding scalar factors in the material.
pub struct TextureMaps {
    pub rgba: Vec<u8>,
    pub normal: Vec<u8>,
    pub metallic_roughness: Option<Vec<u8>>,
}

fn rgb(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect()
}

pub(crate) fn encode_base_color(kind: TextureKind, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let n = TEXTURE_SIZE as u32;
    if matches!(
        kind,
        TextureKind::Plaster | TextureKind::Concrete | TextureKind::Wood
    ) {
        encode_png_rgb(&rgb(rgba), n, n)
    } else {
        encode_png_rgba(rgba, n, n)
    }
}

fn byte(f: f32) -> u8 {
    (f.clamp(0., 1.) * 255.).round() as u8
}

/// Generate all images without baking in tint, scalar factors or UV scale.
/// Legacy kinds keep the two-map layout at seed zero for compatibility.
pub fn generate(kind: TextureKind, seed: u32) -> TextureMaps {
    use TextureKind::*;
    if !kind.is_pattern() {
        let heights = legacy_heights(kind, seed);
        let metallic_roughness = (seed != 0).then(|| {
            let (base, variation) = match kind {
                Plaster => (0.96, 0.22),
                Concrete => (0.96, 0.36),
                Wood => (0.93, 0.44),
                Bark => (0.98, 0.33),
                Ground => (0.98, 0.24),
                _ => (0.95, 0.27), // cutout cards share the fine grain normal
            };
            heights
                .iter()
                .flat_map(|&h| [255, byte(base - variation * h), 255])
                .collect()
        });
        return TextureMaps {
            rgba: legacy_rgba(kind, seed),
            normal: normal_from_heights(kind, &heights),
            metallic_roughness,
        };
    }

    let n = TEXTURE_SIZE;
    let mut rgba = Vec::with_capacity(n * n * 4);
    let mut heights = Vec::with_capacity(n * n);
    let mut mr = Vec::with_capacity(n * n * 3);
    for y in 0..n {
        for x in 0..n {
            let u = (x as f32 + 0.5) / n as f32;
            let v = (y as f32 + 0.5) / n as f32;
            let s = pattern::sample(kind, u, v, seed);
            rgba.extend(s.rgb.to_array().map(|c| c.round() as u8));
            rgba.push(255);
            heights.push(s.height);
            mr.extend([255, byte(s.roughness), byte(s.metal)]);
        }
    }
    TextureMaps {
        rgba,
        normal: normal_from_heights(kind, &heights),
        metallic_roughness: Some(mr),
    }
}

/// PNG bytes of the base-colour image for a kind.
pub fn color_png(kind: TextureKind) -> Result<Vec<u8>, String> {
    encode_base_color(kind, &color_rgba(kind))
}

/// PNG bytes of the normal map for a kind.
pub fn normal_png(kind: TextureKind) -> Result<Vec<u8>, String> {
    let img = normal_image(kind);
    encode_png_rgb(&img, TEXTURE_SIZE as u32, TEXTURE_SIZE as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(img: &[u8]) -> (u8, u8, f64) {
        let min = *img.iter().min().unwrap();
        let max = *img.iter().max().unwrap();
        let mean = img.iter().map(|&b| b as f64).sum::<f64>() / img.len() as f64;
        let var = img
            .iter()
            .map(|&b| (b as f64 - mean).powi(2))
            .sum::<f64>()
            / img.len() as f64;
        (min, max, var.sqrt())
    }

    #[test]
    fn textures_are_deterministic_and_vary() {
        for kind in [TextureKind::Plaster, TextureKind::Concrete, TextureKind::Wood] {
            let a = color_image(kind);
            let b = color_image(kind);
            assert_eq!(a, b, "{:?} colour image must be deterministic", kind);
            let (min, max, std) = stats(&a);
            assert!(max > min, "{:?} colour image must not be flat", kind);
            assert!(std > 5.0, "{:?} colour stddev {std:.1} too low", kind);
            assert!(min >= 150, "{:?} colour min {min} too dark", kind);
            let na = normal_image(kind);
            let nb = normal_image(kind);
            assert_eq!(na, nb, "{:?} normal image must be deterministic", kind);
            let (nmin, nmax, nstd) = stats(&na);
            assert!(nmax > nmin, "{:?} normal image must not be flat", kind);
            assert!(nstd > 2.0, "{:?} normal stddev {nstd:.1} too low", kind);
        }
    }

    #[test]
    fn textures_tile_seamlessly() {
        // The lattice wraps: sampling at u=1 must equal u=0 (same for
        // v), so the tile joins itself with no seam. Exact to float
        // error: the wood band term adds 26.0 before fract(), which
        // costs ~1 ulp, so compare within 1e-5.
        for kind in [TextureKind::Plaster, TextureKind::Concrete, TextureKind::Wood] {
            for t in [0.0f32, 0.13, 0.5, 0.77, 0.99] {
                assert!(
                    (legacy_height(kind, 0.0, t, 0) - legacy_height(kind, 1.0, t, 0)).abs() < 1e-5,
                    "{:?} U seam at v={t}",
                    kind
                );
                assert!(
                    (legacy_height(kind, t, 0.0, 0) - legacy_height(kind, t, 1.0, 0)).abs() < 1e-5,
                    "{:?} V seam at u={t}",
                    kind
                );
            }
        }
    }

    #[test]
    fn alpha_card_textures_have_holes_and_coverage() {
        for kind in [TextureKind::Leaf, TextureKind::Sakura,
                     TextureKind::Needle, TextureKind::Grass] {
            let img = color_rgba(kind);
            let opaque = img.chunks(4).filter(|p| p[3] > 200).count();
            let frac = opaque as f32 / (TEXTURE_SIZE * TEXTURE_SIZE) as f32;
            assert!(frac > 0.18 && frac < 0.92, "{kind:?} coverage {frac}");
            assert_eq!(img, color_rgba(kind), "{kind:?} deterministic");
        }
        let bark = color_rgba(TextureKind::Bark);
        assert!(bark.chunks(4).all(|p| p[3] == 255));
    }

    #[test]
    fn texture_names_parse() {
        assert_eq!(TextureKind::from_name("plaster"), Some(TextureKind::Plaster));
        assert_eq!(TextureKind::from_name("concrete"), Some(TextureKind::Concrete));
        assert_eq!(TextureKind::from_name("wood"), Some(TextureKind::Wood));
        assert_eq!(TextureKind::from_name("marble"), None);
    }
}
