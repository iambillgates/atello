//! One surface sample drives sRGB, relief, and linear glTF material factors.
//! Cell IDs wrap independently of the noise lattices. In particular the
//! staggered courses and the twill both have an even repeat count.
use super::{fbm, fbm_aniso, hash2, smooth, TextureKind, TEXTURE_SIZE};
use glam::Vec3;
use std::f32::consts::{PI, TAU};

#[derive(Debug, Clone, Copy)]
pub(super) struct Sample {
    pub rgb: Vec3, // sRGB, in byte units
    pub height: f32,
    pub roughness: f32,
    pub metal: f32,
}

fn ramp(lo: f32, hi: f32, x: f32) -> f32 {
    smooth(((x - lo) / (hi - lo)).clamp(0., 1.))
}

fn cell(x: i32, y: i32, cols: i32, rows: i32, seed: u32) -> f32 {
    hash2(x.rem_euclid(cols), y.rem_euclid(rows), seed)
}

pub(super) fn sample(kind: TextureKind, u: f32, v: f32, seed: u32) -> Sample {
    let size = TEXTURE_SIZE as f32;
    let grain = cell(
        (u * size).floor() as i32,
        (v * size).floor() as i32,
        TEXTURE_SIZE as i32,
        TEXTURE_SIZE as i32,
        seed ^ 989,
    ) - 0.5;
    let grit = fbm(u, v, 32, 3, seed ^ 711) - 0.5;
    let wash = fbm(u, v, 5, 3, seed ^ 197) - 0.5;
    match kind {
        TextureKind::Brick => {
            // Running bond. Use distances in texels for equal mortar
            // thickness along both the short and long sides.
            let y = v * 8. + 0.20 * grit + 0.06 * wash;
            let row = y.floor() as i32;
            let x = u * 4. + (row & 1) as f32 * 0.5 + 0.09 * grit;
            let col = x.floor() as i32;
            let dx = (0.5 - (x.rem_euclid(1.) - 0.5).abs()) * size / 4.;
            let dy = (0.5 - (y.rem_euclid(1.) - 0.5).abs()) * size / 8.;
            let d = dx.min(dy) - 0.85 * (1. - ramp(0., 5., dx.max(dy))) + grain * 0.8;
            let fired = cell(col, row, 4, 8, seed ^ 17);
            let face = ramp(1.0, 2.4, d);
            let bevel = ramp(0.9, 4.5, d);
            let clay = Vec3::new(143., 55., 37.).lerp(Vec3::new(222., 127., 77.), fired)
                + Vec3::new(15., -6., 3.) * (cell(col, row, 4, 8, seed ^ 88) - 0.5);
            let mortar = Vec3::new(202., 191., 168.) + Vec3::splat(20. * wash);
            let shade = 0.76 + 0.24 * bevel + 0.28 * wash + 0.36 * grit + 0.14 * grain;
            Sample {
                rgb: mortar.lerp(clay * shade, face) + Vec3::splat(17. * grain + 26. * grit),
                height: 0.40 * bevel + 0.12 * grit + 0.08 * wash + 0.06 * fired * bevel,
                roughness: 0.99 - face * (0.14 + 0.14 * fired) + 0.21 * grit,
                metal: 1.,
            }
        }
        TextureKind::RoofTile => {
            // Scalloped lower lip, staggered by half a tile. In the
            // spaces below a lip, show the previous course through it.
            let y = v * 4.;
            let mut row = y.floor() as i32;
            let course = |r: i32| {
                let u5 = u * 5. + (r & 1) as f32 * 0.5;
                let x = u5.rem_euclid(1.) * 2. - 1.;
                let lip = 0.055 + 0.29 * x * x;
                (u5.floor() as i32, x, y - r as f32 - lip)
            };
            let (_, _, gap) = course(row);
            if gap < 0. {
                row -= 1;
            }
            let (col, x, t) = course(row);
            let shade = cell(col, row, 5, 4, seed ^ 116);
            let side = ramp(0.0, 0.10, 1. - x.abs());
            let lip = ramp(0.0, 0.055, t);
            let ridge = 1. - x * x;
            let shadow = ramp(0., 0.14, -course(row + 1).2);
            let glaze = Vec3::new(154., 58., 32.).lerp(Vec3::new(235., 137., 73.), shade);
            let light = (0.54 + 0.46 * side)
                * (0.68 + 0.32 * lip)
                * (0.55 + 0.45 * shadow)
                * (0.87 + 0.17 * ridge + 0.24 * wash + 0.14 * grit);
            Sample {
                rgb: glaze * light
                    + Vec3::splat(14. * grain + 26. * lip * (1. - ramp(0.05, 0.10, t))),
                height: 0.28 * ridge + 0.18 * side + 0.34 * (1. - t) + 0.15 * lip + 0.055 * grit,
                roughness: 0.95 - 0.34 * side * lip + 0.15 * wash + 0.12 * grit + 0.13 * shade,
                metal: 1.,
            }
        }
        TextureKind::Stone => {
            // Periodic Worley cells. Warp the domain before measuring
            // the gap between the nearest two stones.
            let x = u * 5. + 0.40 * wash + 0.18 * grit;
            let y = v * 5. + 0.37 * (fbm(u, v, 7, 3, seed ^ 77) - 0.5) + 0.12 * grit;
            let (mut near, mut next, mut id) = (f32::MAX, f32::MAX, (0, 0));
            for j in y.floor() as i32 - 2..=y.floor() as i32 + 2 {
                for i in x.floor() as i32 - 2..=x.floor() as i32 + 2 {
                    let dx = x - i as f32 - 0.1 - 0.8 * cell(i, j, 5, 5, seed ^ 134);
                    let dy = y - j as f32 - 0.1 - 0.8 * cell(i, j, 5, 5, seed ^ 764);
                    let d = dx * dx + dy * dy;
                    if d < near {
                        next = near;
                        near = d;
                        id = (i, j);
                    } else {
                        next = next.min(d);
                    }
                }
            }
            let gap = next.sqrt() - near.sqrt();
            let crown = ramp(0.018, 0.20, gap);
            let face = ramp(0.012, 0.069, gap);
            let type_id = cell(id.0, id.1, 5, 5, seed ^ 309);
            let value = cell(id.0, id.1, 5, 5, seed ^ 612);
            let rock = Vec3::new(111., 125., 137.).lerp(Vec3::new(193., 172., 142.), type_id);
            let tone = 0.68 + 0.37 * value + 0.18 * crown + 0.25 * wash + 0.34 * grit;
            Sample {
                rgb: Vec3::new(59., 55., 51.).lerp(rock * tone, face)
                    + Vec3::splat(21. * grain + 24. * grit),
                height: crown * (0.36 + 0.18 * value) + 0.11 * wash + 0.14 * grit,
                roughness: 0.98 - crown * (0.13 + 0.21 * value) + 0.18 * grit,
                metal: 1.,
            }
        }
        TextureKind::MetalPlate => {
            // Brushed panels, recessed borders, slotted fasteners and
            // oxidised patches. Oxide attenuates the metallic channel.
            let (x, y) = (2. * u, 2. * v);
            let (i, j) = (x.floor() as i32, y.floor() as i32);
            let (x, y) = (
                (x.rem_euclid(1.) - 0.5).abs() * 128.,
                (y.rem_euclid(1.) - 0.5).abs() * 128.,
            );
            let edge = 64. - x.max(y);
            let plate = ramp(0.7, 2.8, edge);
            let groove = 1. - ramp(0., 1.4, (edge - 6.).abs());
            let (dx, dy) = (x - 50., y - 50.);
            let d = dx.hypot(dy);
            let head = 1. - ramp(4., 5., d);
            let socket = 1. - ramp(5.0, 6.7, d);
            let theta = TAU * cell(i, j, 2, 2, seed ^ 887);
            let slot = head * (1. - ramp(0.4, 1.1, (dx * theta.sin() + dy * theta.cos()).abs()));
            let brush = fbm_aniso(u, v, 7, 128, 2, seed ^ 192) - 0.5;
            let rust = ramp(
                0.14,
                0.39,
                wash + 0.23 * grit + 0.11 * (1. - ramp(0., 12., edge)),
            ) * (1. - head);
            let alloy = Vec3::new(142., 163., 181.)
                * (0.88
                    + 0.24 * cell(i, j, 2, 2, seed ^ 634)
                    + 0.24 * brush
                    + 0.07 * grain
                    + 0.16 * wash);
            let steel = alloy.lerp(Vec3::new(148., 79., 39.), rust);
            Sample {
                rgb: steel * (0.26 + 0.74 * plate - 0.37 * groove - 0.68 * socket)
                    + Vec3::splat(head * 153. - slot * 146. + 12. * grit),
                height: 0.31 * plate - 0.1 * groove - 0.16 * socket + 0.4 * head - 0.12 * slot
                    + 0.045 * brush
                    + 0.06 * grit,
                roughness: 0.42
                    + 0.24 * brush
                    + 0.32 * wash
                    + 0.28 * grit
                    + 0.42 * rust
                    + 0.28 * groove
                    + 0.29 * (1. - plate),
                metal: 1. - 0.93 * rust,
            }
        }
        TextureKind::Fabric => {
            // Two-over/two-under herringbone twill, alternate handedness
            // every eight warp yarns. Fibre streaks follow the top yarn.
            let (x, y) = (u * 32. + grit * 0.12, v * 32. + wash * 0.16);
            let (i, j) = (x.floor() as i32, y.floor() as i32);
            let phase = if i.rem_euclid(16) < 8 { i } else { 15 - i };
            let warp = (phase + j).rem_euclid(4) < 2;
            let (across, along, thread, base) = if warp {
                (x, y, i, Vec3::new(51., 95., 124.))
            } else {
                (y, x, j, Vec3::new(194., 197., 176.))
            };
            let round = (PI * across.rem_euclid(1.)).sin().max(0.).sqrt();
            let twist = (TAU * (3. * across + 0.5 * along + grit)).sin();
            let dye = cell(thread, warp as i32, 32, 2, seed ^ 710);
            let shade = 0.56 + 0.35 * round + 0.18 * dye + 0.1 * twist + 0.23 * wash + 0.12 * grain;
            Sample {
                rgb: base * shade,
                height: 0.24 * round + 0.025 * twist + 0.05 * grit,
                roughness: 0.98 - 0.18 * round + 0.10 * grain + 0.10 * grit,
                metal: 1.,
            }
        }
        _ => unreachable!("legacy textures have their own generators"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_tiles_agree_on_both_axes() {
        use TextureKind::*;
        // Evaluate the generators in neighbouring domains, not the
        // renderer's repeat sampler. Also test the samples just outside
        // the border that feed the central differences for normals.
        for kind in [Brick, RoofTile, Stone, MetalPlate, Fabric] {
            for seed in [0, 99, u32::MAX] {
                for i in 0..TEXTURE_SIZE {
                    let t = (i as f32 + 0.5) / TEXTURE_SIZE as f32;
                    for edge in [-0.5, 0., 0.5] {
                        let x = edge / TEXTURE_SIZE as f32;
                        for (u, v, du, dv) in [(x, t, 1., 0.), (t, x, 0., 1.)] {
                            let a = sample(kind, u, v, seed);
                            let b = sample(kind, u + du, v + dv, seed);
                            // Floating-point roundoff must stay well below
                            // a byte in colour and half a byte in data.
                            assert!(
                                (a.rgb - b.rgb).abs().max_element() < 0.2
                                    && (a.height - b.height).abs() < 0.001
                                    && (a.roughness - b.roughness).abs() < 0.001
                                    && (a.metal - b.metal).abs() < 0.001,
                                "{kind:?} seed={seed} at {u},{v}: {a:?} vs {b:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}
