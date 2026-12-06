//! Procedural textures for Atello materials.
//!
//! Three built-in kinds — `plaster`, `concrete`, `wood` — generated
//! purely in Rust from deterministic value noise (no external assets,
//! no downloaded images). Each kind produces two 256x256 PNGs:
//!
//! * a base-colour image (near-white grayscale variation, so the
//!   material's `baseColorFactor` tint still dominates), exported as
//!   the material's glTF `baseColorTexture`;
//! * a normal map derived from the same heightfield, exported as the
//!   material's glTF `normalTexture`, so the grain also catches light
//!   at macro distance.
//!
//! The noise lattice wraps (all grids divide the image size), so every
//! texture tiles seamlessly — mesh UVs are in metres (planar UVs from
//! the dominant normal axis), so one tile covers one metre of surface.
//! Generation is a pure function of the kind: same kind, same bytes,
//! every run.

/// Texture image size (square, px). All noise grids divide this, which
/// is what makes the textures tile seamlessly.
pub const TEXTURE_SIZE: usize = 256;

/// A built-in procedural texture kind, named in scripts as
/// `mat("...", texture="plaster")`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextureKind {
    Plaster,
    Concrete,
    Wood,
}

impl TextureKind {
    /// Parse a script texture name. `None` for an unknown name (the
    /// script evaluator turns this into an error).
    pub fn from_name(name: &str) -> Option<TextureKind> {
        match name {
            "plaster" => Some(TextureKind::Plaster),
            "concrete" => Some(TextureKind::Concrete),
            "wood" => Some(TextureKind::Wood),
            _ => None,
        }
    }

    /// The script name for this kind.
    pub fn name(self) -> &'static str {
        match self {
            TextureKind::Plaster => "plaster",
            TextureKind::Concrete => "concrete",
            TextureKind::Wood => "wood",
        }
    }

    /// Per-kind normal-map strength (scales the heightfield gradient
    /// before it is baked into the normal map).
    fn normal_strength(self) -> f32 {
        match self {
            TextureKind::Plaster => 2.0,
            TextureKind::Concrete => 3.0,
            TextureKind::Wood => 1.5,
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
        sum += amp * value_noise(u * grid as f32, v * grid as f32, grid, seed + o * 101);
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
        let s = seed + o * 101;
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
fn height(kind: TextureKind, u: f32, v: f32) -> f32 {
    match kind {
        TextureKind::Plaster => {
            // Broad soft mottling + fine grain.
            let blotch = fbm(u, v, 8, 3, 11);
            let grain = fbm(u, v, 48, 2, 23);
            0.62 * blotch + 0.38 * grain
        }
        TextureKind::Concrete => {
            // Large blotches + fine grain + faint vertical drip streaks
            // (features stretched along V: slow variation in V).
            let blotch = fbm(u, v, 4, 3, 31);
            let grain = fbm(u, v, 64, 2, 47);
            let streak = fbm_aniso(u, v, 48, 3, 2, 59);
            0.55 * blotch + 0.30 * grain + 0.15 * streak
        }
        TextureKind::Wood => {
            // Grain running along U: slow variation along U, fast along
            // V, plus thin warped growth-ring lines. The lines are
            // narrow (a low power keeps the dark line thin with a soft
            // edge) and low-weight, so the grain stays subtle rather
            // than reading as regular ripples.
            let warp = fbm(u, v, 4, 2, 71);
            let grain = fbm_aniso(u, v, 6, 48, 2, 83);
            let band = (v * 26.0 + 3.0 * warp).fract();
            let s = (band * std::f32::consts::PI).sin().abs();
            let thin = s.powf(0.35);
            0.78 * grain + 0.22 * thin
        }
    }
}

/// Base-colour brightness in [0, 1] for one pixel. Grayscale: the
/// material's `baseColorFactor` supplies the tint. Per-pixel grain and
/// speckles live here only (not in the heightfield, so the normal map
/// stays smooth).
fn color_brightness(kind: TextureKind, px: usize, py: usize, size: usize) -> f32 {
    let u = px as f32 / size as f32;
    let v = py as f32 / size as f32;
    let h = height(kind, u, v);
    // Fine per-pixel grain (deterministic hash, +-2%).
    let grain = (hash2(px as i32, py as i32, 911) - 0.5) * 0.04;
    let mut b = match kind {
        TextureKind::Plaster => 0.84 + 0.16 * h,
        TextureKind::Concrete => 0.72 + 0.28 * h,
        TextureKind::Wood => 0.74 + 0.26 * h,
    } + grain;
    if kind == TextureKind::Concrete {
        // Sparse dark speckles (aggregate pits) and rare light flecks.
        let s = hash2(px as i32, py as i32, 733);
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

/// RGB8 base-colour image for a kind (row-major, `TEXTURE_SIZE` square).
pub fn color_image(kind: TextureKind) -> Vec<u8> {
    let size = TEXTURE_SIZE;
    let mut out = Vec::with_capacity(size * size * 3);
    for py in 0..size {
        for px in 0..size {
            let b = (color_brightness(kind, px, py, size) * 255.0).round() as u8;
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
    let size = TEXTURE_SIZE;
    let s = size as f32;
    let strength = kind.normal_strength();
    // Sample the heightfield on a grid once, with wrap, then difference.
    let mut h = vec![0.0f32; size * size];
    for py in 0..size {
        for px in 0..size {
            h[py * size + px] = height(kind, px as f32 / s, py as f32 / s);
        }
    }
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

/// PNG bytes of the base-colour image for a kind.
pub fn color_png(kind: TextureKind) -> Result<Vec<u8>, String> {
    let img = color_image(kind);
    encode_png_rgb(&img, TEXTURE_SIZE as u32, TEXTURE_SIZE as u32)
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
                    (height(kind, 0.0, t) - height(kind, 1.0, t)).abs() < 1e-5,
                    "{:?} U seam at v={t}",
                    kind
                );
                assert!(
                    (height(kind, t, 0.0) - height(kind, t, 1.0)).abs() < 1e-5,
                    "{:?} V seam at u={t}",
                    kind
                );
            }
        }
    }

    #[test]
    fn texture_names_parse() {
        assert_eq!(TextureKind::from_name("plaster"), Some(TextureKind::Plaster));
        assert_eq!(TextureKind::from_name("concrete"), Some(TextureKind::Concrete));
        assert_eq!(TextureKind::from_name("wood"), Some(TextureKind::Wood));
        assert_eq!(TextureKind::from_name("marble"), None);
    }
}
