//! End-to-end checks on actual exported GLB accessors and PNGs. The gltf
//! crate validates the container and decodes the images independently.
use atello::export::write_glb;
use atello::render::render_png;
use atello::texture::{generate, TextureKind, TEXTURE_SIZE};
use atello::{eval_script, Scene};
use gltf::image::Format;
use std::fs;

const PATTERNS: [&str; 5] = ["brick", "roof_tile", "stone", "metal_plate", "fabric"];

fn glb(scene: &Scene, case: &str) -> Vec<u8> {
    let path = std::env::temp_dir().join(format!("atello-{}-{case}.glb", std::process::id()));
    write_glb(scene, &path).unwrap();
    let bytes = fs::read(&path).unwrap();
    fs::remove_file(path).unwrap();
    bytes
}

#[test]
fn seed_repeats_all_channels_and_changes_the_pattern() {
    for name in PATTERNS {
        let kind = TextureKind::from_name(name).unwrap();
        assert_eq!(kind.name(), name);
        let a = generate(kind, u32::MAX);
        let b = generate(kind, u32::MAX);
        let c = generate(kind, 42);
        assert!(
            a.rgba == b.rgba
                && a.normal == b.normal
                && a.metallic_roughness == b.metallic_roughness,
            "{name}"
        );
        assert!(
            a.rgba != c.rgba
                && a.normal != c.normal
                && a.metallic_roughness != c.metallic_roughness,
            "{name}"
        );
        assert!(a.rgba.chunks(4).all(|p| p[3] == 255));
        assert!(a.rgba.chunks(4).any(|p| p[0] != p[1]));
        // A fine weave can be almost flat in Z while both tangent
        // components still vary. Check direction and unit length.
        for axis in [0, 1] {
            let channel = a.normal.chunks(3).map(|p| p[axis]);
            assert!(
                channel.clone().min().unwrap() < 120 && channel.max().unwrap() > 136,
                "{name}"
            );
        }
        for pixel in a.normal.chunks(3) {
            let length = pixel
                .iter()
                .map(|&b| (b as f32 / 127.5 - 1.).powi(2))
                .sum::<f32>()
                .sqrt();
            assert!(
                pixel[2] >= 128 && (length - 1.).abs() < 0.007,
                "{name} {pixel:?}"
            );
        }
    }
}

#[test]
fn packed_images_in_glb_match_each_surface() {
    let mut src = String::new();
    for name in PATTERNS {
        src.push_str(&format!("{name} = box(1,1,1) | mat(\"{name}\", texture=\"{name}\", seed=37, roughness=0.8, metallic=0.6)\n"));
    }
    let bytes = glb(&eval_script(&src).unwrap(), "channels");
    let (doc, _, images) = gltf::import_slice(&bytes).unwrap();
    assert_eq!(doc.materials().count(), 5);
    for (mat, name) in doc.materials().zip(PATTERNS) {
        let kind = TextureKind::from_name(name).unwrap();
        let maps = generate(kind, 37);
        let pbr = mat.pbr_metallic_roughness();
        assert_eq!(pbr.metallic_factor(), 0.6);
        assert_eq!(pbr.roughness_factor(), 0.8);
        assert_eq!(mat.alpha_mode(), gltf::material::AlphaMode::Opaque);
        let base = pbr.base_color_texture().unwrap().texture().source().index();
        let normal = mat.normal_texture().unwrap().texture().source().index();
        assert!(images[base].pixels == maps.rgba);
        assert!(images[normal].pixels == maps.normal);
        let packed = pbr.metallic_roughness_texture().unwrap();
        assert_eq!(packed.tex_coord(), 0);
        let sampler = packed.texture().sampler();
        assert_eq!(sampler.wrap_s(), gltf::texture::WrappingMode::Repeat);
        assert_eq!(sampler.wrap_t(), gltf::texture::WrappingMode::Repeat);
        let image = &images[packed.texture().source().index()];
        assert_eq!(
            (image.width as usize, image.height as usize),
            (TEXTURE_SIZE, TEXTURE_SIZE)
        );
        assert_eq!(image.format, Format::R8G8B8);
        assert!(image.pixels == maps.metallic_roughness.unwrap());
        let data = image.pixels.chunks(3);
        assert!(data.clone().all(|p| p[0] == 255));
        let g = data.clone().map(|p| p[1]);
        assert!(
            g.clone().max().unwrap() - g.min().unwrap() > 20,
            "{name} needs varying roughness"
        );
        // Nonmetal patterns leave metallicFactor untouched. Rust on steel
        // attenuates the blue channel without changing the scalar factor.
        assert_eq!(data.clone().any(|p| p[2] < 255), name == "metal_plate");
        assert!(data.clone().any(|p| p[2] == 255));
    }
}

#[test]
fn scale_divides_both_uv_axes_once_and_shares_images_by_seed() {
    let scene = eval_script(
        r#"
        unit = 0.5
        a = box(2,3,4) | mat("a", texture="brick", seed=5)
        b = a | mat("b", texture_scale=4) | mat("again", texture_scale=unit)
        c = a | mat("c", texture_scale=2, texture_seed=6)
    "#,
    )
    .unwrap();
    let bytes = glb(&scene, "uv");
    let (doc, buffers, images) = gltf::import_slice(&bytes).unwrap();
    assert_eq!(images.len(), 6);
    let native = &scene.parts[0].mesh.uvs;
    for (i, mesh) in doc.meshes().enumerate() {
        let p = mesh.primitives().next().unwrap();
        let got: Vec<_> = p
            .reader(|buf| Some(&buffers[buf.index()].0))
            .read_tex_coords(0)
            .unwrap()
            .into_f32()
            .collect();
        let scale = [1., 0.5, 2.][i];
        let expected: Vec<_> = native
            .iter()
            .map(|p| [p[0] / scale, p[1] / scale])
            .collect();
        assert_eq!(got, expected);
        assert_eq!(scene.parts[i].mesh.uvs, *native);
        assert_eq!(scene.parts[i].material.texture_scale, scale);
    }
    let ids: Vec<_> = doc
        .materials()
        .map(|m| {
            let p = m.pbr_metallic_roughness();
            [
                p.base_color_texture().unwrap().texture().index(),
                m.normal_texture().unwrap().texture().index(),
                p.metallic_roughness_texture().unwrap().texture().index(),
            ]
        })
        .collect();
    assert_eq!(ids[0], ids[1]);
    for i in 0..3 {
        assert_ne!(ids[0][i], ids[2][i]);
    }
    assert!(bytes == glb(&scene, "uv_repeat"));
}

#[test]
fn renderer_matches_explicit_uvs_and_distinguishes_seeds_in_one_scene() {
    let scene = eval_script(
        r#"
        a = box(1,1,1) | mat("a", texture="roof_tile", seed=1, texture_scale=0.5)
        b = a | move(1.2,0,0) | mat("b", seed=2)
    "#,
    )
    .unwrap();
    let png = |s: &Scene| render_png(s, 200, 200).unwrap();
    let original = png(&scene);
    let mut manual = scene.clone();
    for part in &mut manual.parts {
        part.material.texture_scale = 1.;
        for coord in part.mesh.uvs.iter_mut().flatten() {
            *coord *= 2.;
        }
    }
    assert!(original == png(&manual));
    manual.parts[1].material.texture_seed = 1;
    assert!(original != png(&manual));
    let mut rescaled = scene.clone();
    rescaled.parts[0].material.texture_scale = 2.;
    assert!(original != png(&rescaled));
}

#[test]
fn cards_keep_mask_cutoff_double_sided_and_alpha() {
    let mut src = String::new();
    for name in ["leaf", "sakura", "needle", "grass"] {
        for seed in [0, 129] {
            src.push_str(&format!(
                "{name}{seed} = card(1) | mat(\"{name}\", texture=\"{name}\", seed={seed})\n"
            ));
        }
    }
    let bytes = glb(&eval_script(&src).unwrap(), "cards");
    let (doc, _, images) = gltf::import_slice(&bytes).unwrap();
    assert_eq!(doc.materials().count(), 8);
    for (i, mat) in doc.materials().enumerate() {
        assert_eq!(mat.alpha_mode(), gltf::material::AlphaMode::Mask);
        assert_eq!(mat.alpha_cutoff(), Some(0.45));
        assert!(mat.double_sided());
        let pbr = mat.pbr_metallic_roughness();
        assert_eq!(pbr.metallic_roughness_texture().is_some(), i % 2 == 1);
        let rgba = &images[pbr.base_color_texture().unwrap().texture().source().index()];
        assert_eq!(rgba.format, Format::R8G8B8A8);
        assert!(rgba.pixels.chunks(4).any(|p| p[3] == 0));
        assert!(rgba.pixels.chunks(4).any(|p| p[3] == 255));
    }
}

#[test]
fn legacy_images_match_original_uncompressed_pixels() {
    // FNV-1a fixtures from the embedded RGB PNGs in a GLB generated by
    // the unmodified input archive. Independent of PNG compression.
    fn fingerprint(pixels: &[u8]) -> u64 {
        pixels.iter().fold(0xcbf29ce484222325, |h, &b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        })
    }
    let scene = eval_script(
        r#"
        p = box(1,1,1) | mat("p",texture="plaster")
        c = box(1,1,1) | mat("c",texture="concrete")
        w = box(1,1,1) | mat("w",texture="wood")
    "#,
    )
    .unwrap();
    let bytes = glb(&scene, "legacy");
    let (doc, _, images) = gltf::import_slice(&bytes).unwrap();
    assert_eq!(images.len(), 6);
    for mat in doc.materials() {
        assert!(mat
            .pbr_metallic_roughness()
            .metallic_roughness_texture()
            .is_none());
    }
    let fingerprints: Vec<_> = images.iter().map(|img| fingerprint(&img.pixels)).collect();
    assert_eq!(
        fingerprints,
        [
            0x25a60091d043913d,
            0xac8b3d16d78427b6,
            0xfd4ee0ec38653241,
            0x1b651b1bdbdeaf9c,
            0x55743963bb347d8c,
            0x47bf3102da93ff56,
        ]
    );
}

#[test]
fn seeded_legacy_surfaces_get_roughness() {
    for name in ["plaster", "concrete", "wood", "bark", "ground"] {
        let kind = TextureKind::from_name(name).unwrap();
        let a = generate(kind, 0);
        let b = generate(kind, u32::MAX);
        assert!(a.metallic_roughness.is_none());
        assert!(a.rgba != b.rgba && a.normal != b.normal);
        let packed = b.metallic_roughness.unwrap();
        assert!(packed.chunks(3).any(|p| p[1] != packed[1]));
        assert!(packed.chunks(3).all(|p| p[2] == 255));
    }
}

#[test]
fn invalid_patterns_scale_or_seed_are_script_errors() {
    for (arg, reason) in [
        ("texture=\"unknown_kind\"", "unknown_kind"),
        ("texture_scale=0", "texture_scale"),
        ("texture_scale=-1", "texture_scale"),
        ("texture_scale=1/0", "texture_scale"),
        ("texture_scale=0/0", "texture_scale"),
        ("texture_scale=\"wide\"", "texture_scale"),
        ("seed=-1", "seed"),
        ("seed=0.5", "seed"),
        ("seed=4294967296", "seed"),
        ("seed=0/0", "seed"),
        ("seed=2, texture_seed=3", "seed"),
    ] {
        let err = eval_script(&format!("a = box(1,1,1) | mat(\"x\", {arg})")).unwrap_err();
        assert!(
            err.contains(reason) && err.contains("line 1"),
            "{arg}: {err}"
        );
    }
}

#[test]
fn examples_use_real_patterns() {
    // The pattern gallery scripts are local-only (.atello files are never
    // published), so on a clean public clone there is nothing to check.
    if !std::path::Path::new("examples/patterns").is_dir() {
        return;
    }
    for name in PATTERNS {
        let file = format!("examples/patterns/{name}.atello");
        let scene = eval_script(&fs::read_to_string(&file).unwrap()).unwrap();
        let part = scene.get("sample").unwrap();
        assert_eq!(part.material.texture.unwrap().name(), name);
    }
}

#[test]
fn invalid_rust_material_is_rejected_by_both_consumers() {
    let mut scene = eval_script(r#"a = box(1,1,1) | mat("a", texture="brick")"#).unwrap();
    let path = std::env::temp_dir().join(format!("atello-{}-invalid.glb", std::process::id()));
    for scale in [0., -0.5, f32::NAN, f32::INFINITY, f32::from_bits(1)] {
        scene.parts[0].material.texture_scale = scale;
        assert!(write_glb(&scene, &path)
            .unwrap_err()
            .contains("texture_scale"));
        assert!(render_png(&scene, 64, 64)
            .unwrap_err()
            .contains("texture_scale"));
    }
    assert!(!path.exists());
}
