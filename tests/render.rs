//! Render tests: validity, framing, colour, empty scene, performance.

use atello::geom;
use atello::mesh::{Material, Mesh, Part, Scene};
use atello::render::render_png;
use atello::script::eval_script;
use std::io::Cursor;
use std::path::PathBuf;
use std::time::Instant;

fn examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples")
}

fn load_example(name: &str) -> Scene {
    let src = std::fs::read_to_string(examples_dir().join(name))
        .unwrap_or_else(|_| panic!("{name} must exist"));
    eval_script(&src).unwrap_or_else(|e| panic!("{name} must evaluate: {e}"))
}

/// Decode PNG bytes back to (width, height, RGB pixels) with the `png` crate.
fn decode_png(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("PNG must decode");
    let mut buf = vec![0u8; reader.output_buffer_size().expect("PNG output size")];
    let info = reader.next_frame(&mut buf).expect("PNG must have a frame");
    assert_eq!(info.color_type, png::ColorType::Rgb);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    (info.width, info.height, buf)
}

/// Background colour used by the renderer (sRGB 0.96, 0.94, 0.90).
fn is_background(px: [u8; 3]) -> bool {
    // Allow ±2 for rounding; background is (245, 240, 230).
    (px[0] as i32 - 245).abs() <= 2
        && (px[1] as i32 - 240).abs() <= 2
        && (px[2] as i32 - 230).abs() <= 2
}

fn non_background_bbox(w: u32, h: u32, px: &[u8]) -> Option<(u32, u32, u32, u32)> {
    let (mut min_x, mut min_y) = (u32::MAX, u32::MAX);
    let (mut max_x, mut max_y) = (0u32, 0u32);
    let mut found = false;
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 3) as usize;
            if !is_background([px[o], px[o + 1], px[o + 2]]) {
                found = true;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if found {
        Some((min_x, min_y, max_x, max_y))
    } else {
        None
    }
}

#[test]
fn lantern_renders_valid_and_centred() {
    let scene = load_example("lantern.atello");
    let t0 = Instant::now();
    let png = render_png(&scene, 800, 800).expect("lantern must render");
    let elapsed = t0.elapsed();
    println!("lantern render: {:?}, {} bytes", elapsed, png.len());
    assert!(elapsed.as_secs() < 2, "lantern must render in < 2 s");

    // Valid PNG: signature + IHDR + decodable RGB 800x800.
    assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    let (w, h, px) = decode_png(&png);
    assert_eq!((w, h), (800, 800));

    // Non-blank: a good fraction of pixels differ from the background.
    let (bx0, by0, bx1, by1) =
        non_background_bbox(w, h, &px).expect("render must not be blank");
    let covered = ((bx1 - bx0 + 1) * (by1 - by0 + 1)) as f32 / (800.0 * 800.0);
    println!("lantern bbox: ({bx0},{by0})-({bx1},{by1}), coverage {covered:.3}");
    assert!(
        covered > 0.02,
        "object must cover a visible fraction of the frame"
    );

    // Roughly centred: the object bbox must sit inside the central 80%.
    // (10% margin on each side.)
    assert!(bx0 >= 80, "object must not touch the left edge (bx0={bx0})");
    assert!(by0 >= 80, "object must not touch the top edge (by0={by0})");
    assert!(bx1 < 720, "object must not touch the right edge (bx1={bx1})");
    assert!(by1 < 720, "object must not touch the bottom edge (by1={by1})");
}

#[test]
fn red_box_centre_is_reddish_and_corners_are_background() {
    // One red box, 1x1x1 m, centred at the origin, sitting on z=0.
    let mut mesh = Mesh::new();
    // Box from (-0.5,-0.5,0) to (0.5,0.5,1): 6 quads, outward normals.
    let v = |x: f32, y: f32, z: f32| [x, y, z];
    let corners = [
        v(-0.5, -0.5, 0.0),
        v(0.5, -0.5, 0.0),
        v(0.5, 0.5, 0.0),
        v(-0.5, 0.5, 0.0),
        v(-0.5, -0.5, 1.0),
        v(0.5, -0.5, 1.0),
        v(0.5, 0.5, 1.0),
        v(-0.5, 0.5, 1.0),
    ];
    // bottom, top, -y, +y, -x, +x (winding chosen so geometric normals point out)
    mesh.push_quad(corners[0], corners[3], corners[2], corners[1], [0.0, 0.0, -1.0]);
    mesh.push_quad(corners[4], corners[5], corners[6], corners[7], [0.0, 0.0, 1.0]);
    mesh.push_quad(corners[0], corners[1], corners[5], corners[4], [0.0, -1.0, 0.0]);
    mesh.push_quad(corners[2], corners[3], corners[7], corners[6], [0.0, 1.0, 0.0]);
    mesh.push_quad(corners[0], corners[4], corners[7], corners[3], [-1.0, 0.0, 0.0]);
    mesh.push_quad(corners[1], corners[2], corners[6], corners[5], [1.0, 0.0, 0.0]);

    let mut scene = Scene::new();
    scene.set(Part {
        name: "box".to_string(),
        mesh,
        material: Material {
            name: "red".to_string(),
            color: [0.9, 0.1, 0.1],
            metallic: 0.0,
            roughness: 0.8,
            ..Default::default()
        },
    });

    let png = render_png(&scene, 400, 400).expect("box must render");
    let (w, h, px) = decode_png(&png);
    assert_eq!((w, h), (400, 400));

    let at = |x: u32, y: u32| -> [u8; 3] {
        let o = ((y * w + x) * 3) as usize;
        [px[o], px[o + 1], px[o + 2]]
    };
    // Centre pixel: reddish — clearly red-dominant, not background, not black.
    let centre = at(200, 200);
    println!("centre pixel: {:?}", centre);
    assert!(centre[0] > 100, "centre must be red-ish (r={})", centre[0]);
    assert!(
        centre[0] > centre[1] + 40 && centre[0] > centre[2] + 40,
        "centre must be red-dominant, got {:?}",
        centre
    );
    // Corners: background.
    for (x, y) in [(0, 0), (399, 0), (0, 399), (399, 399)] {
        assert!(
            is_background(at(x, y)),
            "corner ({x},{y}) must be background, got {:?}",
            at(x, y)
        );
    }
}

#[test]
fn empty_scene_renders_blank_background() {
    let scene = Scene::new();
    let png = render_png(&scene, 200, 200).expect("empty scene must render");
    let (w, h, px) = decode_png(&png);
    assert_eq!((w, h), (200, 200));
    assert!(
        non_background_bbox(w, h, &px).is_none(),
        "empty scene must be all background"
    );
}

#[test]
fn house_renders_fast_and_non_blank() {
    let scene = load_example("house.atello");
    println!("house faces: {}", scene.total_faces());
    let t0 = Instant::now();
    let png = render_png(&scene, 800, 800).expect("house must render");
    let elapsed = t0.elapsed();
    println!("house render: {:?}, {} bytes", elapsed, png.len());
    assert!(
        elapsed.as_secs_f64() < 2.0,
        "house must render in < 2 s, took {:?}",
        elapsed
    );
    let (w, h, px) = decode_png(&png);
    assert_eq!((w, h), (800, 800));
    assert!(
        non_background_bbox(w, h, &px).is_some(),
        "house render must not be blank"
    );
}

#[test]
fn zero_size_is_an_error() {
    let scene = Scene::new();
    assert!(render_png(&scene, 0, 800).is_err());
    assert!(render_png(&scene, 800, 0).is_err());
}

/// 1x1x1 m box from (-0.5,-0.5,0) to (0.5,0.5,1), outward normals.
/// Same geometry as `red_box_centre_is_reddish_and_corners_are_background`.
fn unit_box_mesh() -> Mesh {
    let mut mesh = Mesh::new();
    let v = |x: f32, y: f32, z: f32| [x, y, z];
    let corners = [
        v(-0.5, -0.5, 0.0),
        v(0.5, -0.5, 0.0),
        v(0.5, 0.5, 0.0),
        v(-0.5, 0.5, 0.0),
        v(-0.5, -0.5, 1.0),
        v(0.5, -0.5, 1.0),
        v(0.5, 0.5, 1.0),
        v(-0.5, 0.5, 1.0),
    ];
    mesh.push_quad(corners[0], corners[3], corners[2], corners[1], [0.0, 0.0, -1.0]);
    mesh.push_quad(corners[4], corners[5], corners[6], corners[7], [0.0, 0.0, 1.0]);
    mesh.push_quad(corners[0], corners[1], corners[5], corners[4], [0.0, -1.0, 0.0]);
    mesh.push_quad(corners[2], corners[3], corners[7], corners[6], [0.0, 1.0, 0.0]);
    mesh.push_quad(corners[0], corners[4], corners[7], corners[3], [-1.0, 0.0, 0.0]);
    mesh.push_quad(corners[1], corners[2], corners[6], corners[5], [1.0, 0.0, 0.0]);
    mesh
}

fn luminance(px: [u8; 3]) -> i32 {
    (px[0] as i32 + px[1] as i32 + px[2] as i32) / 3
}

/// P0-2: `array(..., colors=[...])` (glTF COLOR_0) must show in the render.
/// Before the fix the bricks/tiles of `array_colors.atello` rendered white
/// (31,240 near-white pixels, 0 warm-toned pixels); after the fix the
/// palette shades show and no near-white object pixels remain.
#[test]
fn array_colors_render_shows_palette_shades() {
    let scene = load_example("array_colors.atello");
    let t0 = Instant::now();
    let png = render_png(&scene, 800, 800).expect("array_colors must render");
    println!("array_colors render: {:?}", t0.elapsed());
    let (w, h, px) = decode_png(&png);
    assert_eq!((w, h), (800, 800));

    let at = |x: u32, y: u32| -> [u8; 3] {
        let o = ((y * w + x) * 3) as usize;
        [px[o], px[o + 1], px[o + 2]]
    };
    let mut near_white = 0;
    let mut warm = 0; // brick/terracotta tones: red clearly above green/blue
    for y in 0..h {
        for x in 0..w {
            let p = at(x, y);
            if is_background(p) {
                continue;
            }
            if p[0] > 235 && p[1] > 235 && p[2] > 235 {
                near_white += 1;
            }
            if p[0] as i32 > p[1] as i32 + 20 && p[0] as i32 > p[2] as i32 + 20 {
                warm += 1;
            }
        }
    }
    println!("array_colors: near_white={near_white}, warm={warm}");
    assert_eq!(
        near_white, 0,
        "no object pixel may render near-white (palette ignored)"
    );
    assert!(
        warm >= 10_000,
        "palette browns/reds must cover the bricks/tiles, got {warm} warm pixels"
    );
}

/// P0-2, end to end on a real asset: the cottage roof is 24 shingle rows
/// in 3 dark-grey shades via `array colors=` with a white material, so
/// before the fix it rendered white (33,350 near-white pixels). After the
/// fix the roof is dark grey (88,901 dark-grey pixels, 0 near-white).
#[test]
fn cottage_roof_renders_dark_grey_shingles() {
    // Hero recipe is not published; skip on a public clone.
    if !examples_dir().join("cottage_yellow.atello").exists() { return; }
    let scene = load_example("cottage_yellow.atello");
    let t0 = Instant::now();
    let png = render_png(&scene, 800, 800).expect("cottage must render");
    println!("cottage render: {:?}", t0.elapsed());
    let (w, h, px) = decode_png(&png);
    assert_eq!((w, h), (800, 800));

    let at = |x: u32, y: u32| -> [u8; 3] {
        let o = ((y * w + x) * 3) as usize;
        [px[o], px[o + 1], px[o + 2]]
    };
    let mut near_white = 0;
    let mut dark_grey = 0; // all channels < 130, low saturation: shingle shades
    for y in 0..h {
        for x in 0..w {
            let p = at(x, y);
            if is_background(p) {
                continue;
            }
            if p[0] > 235 && p[1] > 235 && p[2] > 235 {
                near_white += 1;
            }
            let mx = *p.iter().max().unwrap();
            let mn = *p.iter().min().unwrap();
            if mx < 130 && (mx - mn) < 25 {
                dark_grey += 1;
            }
        }
    }
    println!("cottage: near_white={near_white}, dark_grey={dark_grey}");
    assert_eq!(
        near_white, 0,
        "shingle roof must not render white (COLOR_0 ignored)"
    );
    assert!(
        dark_grey >= 70_000,
        "dark-grey shingles must dominate the roof, got {dark_grey} dark-grey pixels"
    );
}

/// P0-2, precise centre-pixel check: a box whose vertices are all coloured
/// dark grey (0.25, 0.25, 0.27) with a white material must render dark
/// grey at its centre (~(67, 66, 70) for the top face under the fixed
/// lights), not white. And a mesh with no colours must render exactly as
/// before: all-white per-vertex colours give (within 1 LSB) the same
/// pixels as no colours at all.
#[test]
fn per_vertex_colour_multiplies_material() {
    let material = Material {
        name: "white".to_string(),
        color: [1.0, 1.0, 1.0],
        metallic: 0.0,
        roughness: 0.8,
        ..Default::default()
    };
    // Box with every vertex coloured dark grey.
    let mut coloured = unit_box_mesh();
    coloured.colors = vec![[0.25, 0.25, 0.27]; coloured.positions.len()];
    let mut scene_coloured = Scene::new();
    scene_coloured.set(Part {
        name: "box".to_string(),
        mesh: coloured,
        material: material.clone(),
    });
    let png = render_png(&scene_coloured, 400, 400).expect("coloured box must render");
    let (w, _h, px) = decode_png(&png);
    let at = |x: u32, y: u32| -> [u8; 3] {
        let o = ((y * w + x) * 3) as usize;
        [px[o], px[o + 1], px[o + 2]]
    };
    let centre = at(200, 200);
    println!("coloured-box centre pixel: {:?}", centre);
    assert!(
        centre.iter().all(|&c| (20..=100).contains(&c)),
        "centre must be dark grey, got {:?}",
        centre
    );
    let mx = *centre.iter().max().unwrap();
    let mn = *centre.iter().min().unwrap();
    assert!(
        mx - mn <= 15,
        "centre must be grey (low saturation), got {:?}",
        centre
    );

    // No colours vs all-white colours: identical pixels (within 1 LSB for
    // float rounding in the barycentric interpolation).
    let grey_material = Material {
        name: "grey".to_string(),
        color: [0.5, 0.5, 0.5],
        metallic: 0.0,
        roughness: 0.8,
        ..Default::default()
    };
    let mut scene_plain = Scene::new();
    scene_plain.set(Part {
        name: "box".to_string(),
        mesh: unit_box_mesh(),
        material: grey_material.clone(),
    });
    let mut white_coloured = unit_box_mesh();
    white_coloured.colors = vec![[1.0, 1.0, 1.0]; white_coloured.positions.len()];
    let mut scene_white = Scene::new();
    scene_white.set(Part {
        name: "box".to_string(),
        mesh: white_coloured,
        material: grey_material,
    });
    let (_, _, px_plain) =
        decode_png(&render_png(&scene_plain, 400, 400).expect("plain box must render"));
    let (_, _, px_white) =
        decode_png(&render_png(&scene_white, 400, 400).expect("white box must render"));
    assert_eq!(px_plain.len(), px_white.len());
    let max_diff = px_plain
        .iter()
        .zip(px_white.iter())
        .map(|(a, b)| (*a as i32 - *b as i32).abs())
        .max()
        .unwrap_or(0);
    println!("no-colours vs all-white-colours max channel diff: {max_diff}");
    assert!(
        max_diff <= 1,
        "white COLOR_0 must not change the render (max diff {max_diff})"
    );
}

/// P2-5, shadows: a 6x6 ground slab plus a tall red caster (scene A) vs
/// the ground alone (scene B). The ground dominates the projected extents
/// in both scenes, so the framing is identical and the renders differ
/// only by the caster and its shadow. The shadow is the grey region that
/// is darker in A than in B (the red caster pixels are excluded).
#[test]
fn key_light_shadow_is_visible() {
    fn ground_and_caster(with_caster: bool) -> Scene {
        let mut scene = Scene::new();
        let ground = unit_box_mesh().scaled(6.0, 6.0, 0.1);
        scene.set(Part {
            name: "ground".to_string(),
            mesh: ground,
            material: Material {
                name: "ground".to_string(),
                color: [0.8, 0.8, 0.8],
                metallic: 0.0,
                roughness: 0.9,
                ..Default::default()
            },
        });
        if with_caster {
            let caster = unit_box_mesh()
                .scaled(0.6, 0.6, 1.6)
                .translated(0.0, 0.0, 0.1);
            scene.set(Part {
                name: "caster".to_string(),
                mesh: caster,
                material: Material {
                    name: "caster".to_string(),
                    color: [0.7, 0.2, 0.15],
                    metallic: 0.0,
                    roughness: 0.8,
                    ..Default::default()
                },
            });
        }
        scene
    }

    let t0 = Instant::now();
    let png_a = render_png(&ground_and_caster(true), 400, 400).expect("scene A must render");
    let png_b = render_png(&ground_and_caster(false), 400, 400).expect("scene B must render");
    println!("shadow scenes render: {:?}", t0.elapsed());
    let (w, h, px_a) = decode_png(&png_a);
    let (_, _, px_b) = decode_png(&png_b);
    assert_eq!((w, h), (400, 400));

    let at = |px: &[u8], x: u32, y: u32| -> [u8; 3] {
        let o = ((y * w + x) * 3) as usize;
        [px[o], px[o + 1], px[o + 2]]
    };
    let mut grey_shadow = 0;
    let mut brighter = 0;
    for y in 0..h {
        for x in 0..w {
            let a = at(&px_a, x, y);
            let b = at(&px_b, x, y);
            let diff = luminance(b) - luminance(a);
            if diff >= 20 {
                // Red-dominant in A = the caster itself, not its shadow.
                if (a[0] as i32) > (a[1] as i32) + 30 {
                    continue;
                }
                grey_shadow += 1;
            } else if -diff >= 20 {
                brighter += 1;
            }
        }
    }
    println!("shadow: grey shadow pixels={grey_shadow}, brighter pixels={brighter}");
    assert!(
        grey_shadow >= 200,
        "caster must cast a visible shadow on the ground, got {grey_shadow} shadow pixels"
    );
    assert_eq!(
        brighter, 0,
        "no pixel may get brighter when the caster is added (framing must match)"
    );
}

/// P2-5, metallic: two gold spheres of the same colour, one metallic=1.0
/// roughness=0.25 (left), one metallic=0.0 roughness=0.8 (right). The
/// metallic sphere must read differently: a mostly black body (no diffuse)
/// with a bright specular highlight, vs the rough sphere's broadly lit
/// diffuse body with no black pixels.
#[test]
fn metallic_sphere_reads_differently_from_rough() {
    let gold = [0.85, 0.65, 0.25];
    let mut scene = Scene::new();
    scene.set(Part {
        name: "metal_ball".to_string(),
        mesh: geom::sphere_mesh(0.5, 32).translated(-1.0, 0.0, 0.5),
        material: Material {
            name: "gold_metal".to_string(),
            color: gold,
            metallic: 1.0,
            roughness: 0.25,
            ..Default::default()
        },
    });
    scene.set(Part {
        name: "rough_ball".to_string(),
        mesh: geom::sphere_mesh(0.5, 32).translated(1.0, 0.0, 0.5),
        material: Material {
            name: "gold_rough".to_string(),
            color: gold,
            metallic: 0.0,
            roughness: 0.8,
            ..Default::default()
        },
    });
    let t0 = Instant::now();
    let png = render_png(&scene, 400, 400).expect("spheres must render");
    println!("metallic spheres render: {:?}", t0.elapsed());
    let (w, h, px) = decode_png(&png);
    assert_eq!((w, h), (400, 400));

    // Per-half luminance stats over non-background pixels.
    let stats = |x0: u32, x1: u32| -> (usize, i32, i32, i32, f32) {
        let mut lums: Vec<i32> = Vec::new();
        for y in 0..h {
            for x in x0..x1 {
                let o = ((y * w + x) * 3) as usize;
                let p = [px[o], px[o + 1], px[o + 2]];
                if is_background(p) {
                    continue;
                }
                lums.push(luminance(p));
            }
        }
        let n = lums.len();
        let min = *lums.iter().min().unwrap_or(&0);
        let max = *lums.iter().max().unwrap_or(&0);
        let mean = if n > 0 {
            lums.iter().sum::<i32>() / n as i32
        } else {
            0
        };
        let dark = lums.iter().filter(|&&v| v < 30).count() as f32 / n.max(1) as f32;
        (n, min, max, mean, dark)
    };
    let (n_m, min_m, max_m, mean_m, dark_m) = stats(0, w / 2);
    let (n_r, min_r, max_r, mean_r, dark_r) = stats(w / 2, w);
    println!(
        "metallic half: n={n_m} min={min_m} max={max_m} mean={mean_m} dark_frac={dark_m:.2}"
    );
    println!("rough half:    n={n_r} min={min_r} max={max_r} mean={mean_r} dark_frac={dark_r:.2}");
    assert!(n_m > 1000 && n_r > 1000, "both spheres must be visible");
    // Metallic: dark body + a real highlight spot.
    assert!(
        max_m >= 120,
        "metallic sphere must show a specular highlight (max lum {max_m})"
    );
    assert!(
        dark_m > 0.5,
        "metallic sphere body must be mostly dark (no diffuse), dark fraction {dark_m:.2}"
    );
    assert!(
        mean_m < 60,
        "metallic sphere mean luminance must stay low, got {mean_m}"
    );
    // Rough: broadly lit, no black body.
    assert!(
        min_r >= 60,
        "rough sphere must have no black pixels (min lum {min_r})"
    );
    assert_eq!(
        dark_r, 0.0,
        "rough sphere must have no dark pixels, dark fraction {dark_r:.2}"
    );
    assert!(
        mean_r > 100,
        "rough sphere must be broadly lit, mean {mean_r}"
    );
    assert!(
        mean_m * 2 < mean_r,
        "metallic and rough spheres of the same colour must read differently (means {mean_m} vs {mean_r})"
    );
}

/// Renderer v3: alpha-masked leaf cards must show holes (background
/// through the card) and texture variation, not a solid flat quad.
#[test]
fn alpha_leaf_card_renders_with_holes_and_texture() {
    let scene = eval_script(
        "c = card(2.0) | mat(\"leaf\", color=(0.9, 0.95, 0.9), texture=\"leaf\", roughness=0.9)\n",
    )
    .expect("leaf card script must evaluate");
    let (w, h, px) = decode_png(&render_png(&scene, 400, 400).expect("card must render"));
    let mut greens = std::collections::HashSet::new();
    let mut non_bg = 0usize;
    for i in 0..(w * h) as usize {
        let p = [px[i * 3], px[i * 3 + 1], px[i * 3 + 2]];
        if !is_background(p) {
            non_bg += 1;
            if p[1] > p[0] && p[1] > p[2] {
                greens.insert(p);
            }
        }
    }
    let frac = non_bg as f32 / (w * h) as f32;
    assert!(frac > 0.05 && frac < 0.45, "alpha holes: coverage {frac:.2}");
    assert!(greens.len() > 40, "texture variation: {} greens", greens.len());
}

/// Renderer v3: a bark-textured tube must not render as one flat colour.
#[test]
fn bark_texture_renders_variation() {
    let scene = eval_script(
        "t = tube(points=[(0,0,0),(0,0,3)], r0=0.35, r1=0.2, segs=16) | mat(\"bark\", color=(0.9,0.85,0.8), texture=\"bark\", roughness=0.95)\n",
    )
    .expect("bark script must evaluate");
    let (w, h, px) = decode_png(&render_png(&scene, 400, 400).expect("tube must render"));
    let mut colours = std::collections::HashSet::new();
    for i in 0..(w * h) as usize {
        let p = [px[i * 3], px[i * 3 + 1], px[i * 3 + 2]];
        if !is_background(p) {
            colours.insert(p);
        }
    }
    assert!(colours.len() > 60, "bark variation: {} colours", colours.len());
}
