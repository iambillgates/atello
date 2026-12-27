//! Fixed in-memory fixtures. No filesystem assets or script timings.
use atello::bevel::{bevel, feature_edges};
use atello::geom::{box_mesh, card_mesh, sphere_mesh};
use atello::texture::TextureKind;
use atello::{Material, Mesh, Part, Scene};
use glam::{Mat4, Vec3};

fn add(s: &mut Scene, m: Mesh, texture: Option<TextureKind>, color: [f32; 3]) {
    s.parts.push(Part {
        name: format!("part{}", s.parts.len()),
        mesh: m,
        material: Material {
            color,
            texture,
            ..Default::default()
        },
    });
}

fn foliage(count: usize) -> Scene {
    let mut s = Scene::new();
    add(
        &mut s,
        box_mesh(10., 8., 0.12).translated(0., 0., -0.08),
        Some(TextureKind::Ground),
        [0.7, 0.8, 0.6],
    );
    for (k, kind) in [TextureKind::Grass, TextureKind::Leaf]
        .into_iter()
        .enumerate()
    {
        let mut card = card_mesh(0.46, 0.65).rotated(-90., 0., 0.);
        for i in 0..count / 2 {
            let f = |j| atello::rng::hash01(173 + k as u64, i as u64, j);
            let x = (f(0) - 0.5) * 9.8;
            let y = (f(1) - 0.5) * 7.8;
            let z = if k == 0 { 0.31 } else { 0.45 + f(2) * 1.25 };
            card.instances.push(
                Mat4::from_translation(Vec3::new(x, y, z))
                    * Mat4::from_rotation_z(f(3) * std::f32::consts::TAU)
                    * Mat4::from_rotation_x(0.9 * (f(4) - 0.5)),
            );
        }
        add(&mut s, card, Some(kind), [0.55, 0.84, 0.38]);
    }
    s
}

fn house() -> Scene {
    use TextureKind::*;
    let mut s = Scene::new();
    let mut block = |size: [f32; 3], at: [f32; 3], rot: f32, kind, color| {
        let m = box_mesh(size[0], size[1], size[2])
            .rotated(rot, 0., 0.)
            .translated(at[0], at[1], at[2]);
        add(&mut s, m, Some(kind), color);
    };
    block([10., 8., 0.24], [0., 0., 0.], 0., Stone, [0.8; 3]);
    block([6., 4., 3.6], [0., 0., 1.92], 0., Brick, [1., 0.8, 0.7]);
    block([6.2, 4.2, 0.26], [0., 0., 0.25], 0., Concrete, [0.56; 3]);
    for side in [-1., 1.] {
        block(
            [6.8, 2.98, 0.18],
            [0., side * 1.22, 4.29],
            -side * 30.,
            RoofTile,
            [0.9, 0.62, 0.55],
        );
        for x in [-2.9, 0., 2.9] {
            block(
                [0.22, 0.22, 3.7],
                [x, side * 2., 1.95],
                0.,
                Wood,
                [0.43, 0.28, 0.14],
            );
        }
        for x in [-2., -0.92, 0.92, 2.] {
            block(
                [0.8, 0.2, 1.42],
                [x, side * 2.06, 2.12],
                0.,
                Wood,
                [0.58, 0.4, 0.25],
            );
            block(
                [0.64, 0.21, 1.25],
                [x, side * 2.1, 2.12],
                0.,
                MetalPlate,
                [0.32, 0.53, 0.62],
            );
            for dz in [-0.4, 0., 0.4] {
                block(
                    [0.72, 0.24, 0.04],
                    [x, side * 2.12, 2.12 + dz],
                    0.,
                    Wood,
                    [0.55, 0.36, 0.22],
                );
            }
        }
    }
    for i in 0..38 {
        block(
            [0.12, 0.12, 0.85],
            [i as f32 * 0.24 - 4.4, -3.5, 0.5],
            0.,
            Wood,
            [0.53, 0.32, 0.2],
        );
    }
    for z in [0.35, 0.78] {
        block(
            [9.25, 0.09, 0.09],
            [0., -3.49, z],
            0.,
            Wood,
            [0.63, 0.4, 0.23],
        );
    }
    s
}

fn parts() -> Scene {
    let mut s = Scene::new();
    let m = box_mesh(0.95, 0.95, 1.);
    for z in 0..4 {
        for y in 0..24 {
            for x in 0..32 {
                let v = atello::rng::hash01(195, x + y * 32, z);
                add(
                    &mut s,
                    m.translated(x as f32, y as f32, z as f32),
                    None,
                    [v, 0.65, 1. - v],
                );
            }
        }
    }
    s
}

fn dense() -> Scene {
    let mut s = Scene::new();
    add(&mut s, sphere_mesh(1., 320), None, [0.3, 0.51, 0.76]);
    let base = box_mesh(2.65, 2.65, 0.45);
    let b = bevel(&base, &feature_edges(&base).unwrap(), 0.18, 8).unwrap();
    add(&mut s, b.translated(0., 0., -1.18), None, [0.5, 0.44, 0.4]);
    s
}

pub fn scene(name: &str) -> Scene {
    let mut s = Scene::new();
    match name {
        "foliage" => return foliage(8192),
        "parts" => return parts(),
        "dense" => return dense(),
        "house" => return house(),
        "small" => add(&mut s, box_mesh(1., 1., 1.), None, [0.88, 0.25, 0.12]),
        "empty" => {}
        "mixed" => {
            s = foliage(130);
            add(
                &mut s,
                box_mesh(3., 3., 2.8).translated(0., 0., 1.4),
                Some(TextureKind::Brick),
                [0.95, 0.81, 0.75],
            );
            let m = &mut s.parts.last_mut().unwrap().material;
            m.texture_scale = 0.82;
            m.texture_seed = 71;
            add(
                &mut s,
                sphere_mesh(1.25, 16).translated(-2., 0., 1.5),
                Some(TextureKind::MetalPlate),
                [0.43, 0.71, 0.9],
            );
            s.parts.last_mut().unwrap().material.metallic = 0.82;
        }
        "triangle" => {
            let mut t = Mesh::new();
            t.push_tri([-1., -1., 0.], [1., -1., 0.], [0., 1., 0.], [0., 0., 1.]);
            t.colors = vec![[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
            add(&mut s, t, None, [1.; 3]);
        }
        "edge" | "clip" => {
            // Shrink the frame so wind can carry tips past its right edge.
            let (w, h) = if name == "clip" {
                (0.055, 0.06)
            } else {
                (0.12, 0.14)
            };
            add(
                &mut s,
                card_mesh(w, h).rotated(-90., 0., 0.),
                Some(TextureKind::Grass),
                [0.3, 0.8, 0.3],
            );
        }
        "ties" => {
            for color in [[1., 0., 0.], [0., 0., 1.]] {
                add(&mut s, box_mesh(1., 1., 1.), None, color);
            }
        }
        _ => panic!("unknown fixture {name}"),
    }
    s
}
