//! Material system tests: procedural textures (`mat(..., texture=...)`)
//! and emissive materials (`mat(..., emissive=...)`) in the GLB export,
//! plus the software renderer's emissive support.

use atello::export::write_glb;
use atello::render::render_png;
use atello::script::eval_script;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("atello-materials").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Parse the JSON chunk out of a GLB file.
fn glb_json(path: &Path) -> Value {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[0..4], b"glTF", "not a GLB file");
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 2);
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    assert_eq!(&bytes[16..20], b"JSON");
    serde_json::from_slice(&bytes[20..20 + json_len]).unwrap()
}

/// Decode an embedded PNG image from the GLB BIN chunk (via its
/// bufferView) into raw RGB bytes.
fn glb_image_rgb(path: &Path, doc: &Value, image_index: usize) -> (Vec<u8>, u32, u32) {
    let bytes = std::fs::read(path).unwrap();
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    // BIN chunk starts after the JSON chunk (12 header + 8 JSON header +
    // json_len padded to 4 + 8 BIN header).
    let json_pad = (4 - (json_len % 4)) % 4;
    let bin_start = 20 + json_len + json_pad + 8;
    let image = &doc["images"][image_index];
    assert_eq!(image["mimeType"], "image/png");
    let view = &doc["bufferViews"][image["bufferView"].as_u64().unwrap() as usize];
    let off = view["byteOffset"].as_u64().unwrap() as usize;
    let len = view["byteLength"].as_u64().unwrap() as usize;
    let png_bytes = &bytes[bin_start + off..bin_start + off + len];
    let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgb);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    (buf, info.width, info.height)
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[test]
fn mat_texture_exports_base_color_and_normal_texture() {
    let src = r#"
        wall = box(2, 0.2, 2) | move(0, 0, 1) | mat("plaster", texture="plaster", color=(0.85, 0.78, 0.55), metallic=0.0, roughness=0.9)
        beam = box(0.2, 0.2, 2) | move(1.5, 0, 1) | mat("timber", texture="wood", color=(0.35, 0.25, 0.15), metallic=0.0, roughness=0.8)
        plain = box(1, 1, 1) | move(-1.5, 0, 0.5) | mat("stone", color=(0.5, 0.5, 0.5), metallic=0.0, roughness=0.95)
    "#;
    let scene = eval_script(src).expect("textured script must evaluate");
    let wall = scene.get("wall").unwrap();
    assert_eq!(
        wall.material.texture,
        Some(atello::texture::TextureKind::Plaster)
    );

    let dir = tmp_dir("texture");
    let glb = dir.join("textured.glb");
    write_glb(&scene, &glb).expect("GLB export must succeed");

    // The independent `gltf` crate must parse it, and the materials
    // must carry base-colour + normal textures.
    let doc = gltf::Gltf::open(&glb).expect("GLB must parse as glTF 2.0");
    let mats: Vec<_> = doc.materials().collect();
    assert_eq!(mats.len(), 3);
    let plaster = &mats[0];
    assert!(plaster.pbr_metallic_roughness().base_color_texture().is_some());
    assert!(plaster.normal_texture().is_some());
    let timber = &mats[1];
    assert!(timber.pbr_metallic_roughness().base_color_texture().is_some());
    assert!(timber.normal_texture().is_some());
    let stone = &mats[2];
    assert!(stone.pbr_metallic_roughness().base_color_texture().is_none());
    assert!(stone.normal_texture().is_none());

    // JSON-level checks: images/textures/samplers exist, two textures
    // per kind used (colour + normal), shared across materials.
    let json = glb_json(&glb);
    let images = json["images"].as_array().unwrap();
    assert_eq!(images.len(), 4, "plaster + wood, colour + normal each");
    assert!(images.iter().all(|i| i["mimeType"] == "image/png"));
    let textures = json["textures"].as_array().unwrap();
    assert_eq!(textures.len(), 4);
    assert_eq!(json["samplers"].as_array().unwrap().len(), 1);
    // Materials reference the right texture indices (plaster first).
    let mats_json = json["materials"].as_array().unwrap();
    assert_eq!(mats_json[0]["pbrMetallicRoughness"]["baseColorTexture"]["index"], 0);
    assert_eq!(mats_json[0]["normalTexture"]["index"], 1);
    assert_eq!(mats_json[1]["pbrMetallicRoughness"]["baseColorTexture"]["index"], 2);
    assert_eq!(mats_json[1]["normalTexture"]["index"], 3);
    assert!(mats_json[2]["pbrMetallicRoughness"].get("baseColorTexture").is_none());

    // The embedded plaster image really varies (not a flat colour).
    let (rgb, w, h) = glb_image_rgb(&glb, &json, 0);
    assert_eq!((w, h), (256, 256));
    let min = *rgb.iter().min().unwrap();
    let max = *rgb.iter().max().unwrap();
    assert!(max - min >= 20, "plaster image must vary (range {}..{})", min, max);
    // ... and the normal map is not flat either.
    let (nrgb, _, _) = glb_image_rgb(&glb, &json, 1);
    let nmin = *nrgb.iter().min().unwrap();
    let nmax = *nrgb.iter().max().unwrap();
    assert!(nmax > nmin, "normal image must not be flat");
}

#[test]
fn mat_emissive_exports_emissive_factor() {
    let src = r#"
        lamp = sphere(0.1) | move(0, 0, 1) | mat("glow", color=(1.0, 0.8, 0.35), emissive=(1.0, 0.62, 0.25), metallic=0.0, roughness=0.2)
        plain = box(1, 1, 1) | move(2, 0, 0.5) | mat("stone", color=(0.5, 0.5, 0.5), metallic=0.0, roughness=0.95)
    "#;
    let scene = eval_script(src).expect("emissive script must evaluate");
    let lamp = scene.get("lamp").unwrap();
    assert_eq!(lamp.material.emissive, [1.0, 0.62, 0.25]);

    let dir = tmp_dir("emissive");
    let glb = dir.join("emissive.glb");
    write_glb(&scene, &glb).expect("GLB export must succeed");

    let doc = gltf::Gltf::open(&glb).expect("GLB must parse as glTF 2.0");
    let mats: Vec<_> = doc.materials().collect();
    let ef = mats[0].emissive_factor();
    for (got, want) in ef.iter().zip([1.0f64, 0.62, 0.25]) {
        assert!(
            (*got as f64 - srgb_to_linear(want)).abs() < 1e-5,
            "emissive_factor {got} != linear({want})"
        );
    }
    assert_eq!(mats[1].emissive_factor(), [0.0, 0.0, 0.0]);

    // JSON level: emissiveFactor present on the lamp, absent on plain.
    let json = glb_json(&glb);
    let mats_json = json["materials"].as_array().unwrap();
    let ef = mats_json[0]["emissiveFactor"].as_array().unwrap();
    assert_eq!(ef.len(), 3);
    for (got, want) in ef.iter().zip([1.0, 0.62, 0.25]) {
        let got = got.as_f64().unwrap();
        assert!(
            (got - srgb_to_linear(want)).abs() < 1e-6,
            "emissiveFactor {got} != linear({want})"
        );
    }
    assert!(mats_json[1].get("emissiveFactor").is_none());
    // No textures were used, so no images/textures keys at all.
    assert!(json.get("images").is_none());
    assert!(json.get("textures").is_none());
}

#[test]
fn mat_texture_and_emissive_combine() {
    let src = r#"
        w = box(1, 1, 1) | mat("warm_plaster", texture="plaster", color=(0.9, 0.8, 0.6), emissive=(0.4, 0.2, 0.05), metallic=0.0, roughness=0.9)
    "#;
    let scene = eval_script(src).expect("combined script must evaluate");
    let dir = tmp_dir("combined");
    let glb = dir.join("combined.glb");
    write_glb(&scene, &glb).expect("GLB export must succeed");
    let json = glb_json(&glb);
    let m = &json["materials"][0];
    assert!(m["pbrMetallicRoughness"].get("baseColorTexture").is_some());
    assert!(m.get("normalTexture").is_some());
    assert!(m.get("emissiveFactor").is_some());
}

#[test]
fn mat_unknown_texture_is_an_error() {
    let scene = eval_script(
        r#"w = box(1, 1, 1) | mat("x", texture="marble", color=(0.5, 0.5, 0.5))"#,
    );
    assert!(scene.is_err(), "unknown texture name must fail");
    assert!(scene.unwrap_err().contains("marble"));
}

#[test]
fn mat_texture_must_be_a_string() {
    let scene = eval_script(
        r#"w = box(1, 1, 1) | mat("x", texture=1, color=(0.5, 0.5, 0.5))"#,
    );
    assert!(scene.is_err());
}

fn decode_png_rgb(bytes: &[u8]) -> (Vec<u8>, u32, u32) {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    (buf, info.width, info.height)
}

#[test]
fn software_renderer_shows_emissive() {
    // Same box, same colour, with and without emissive: the emissive
    // render's centre pixel must be clearly brighter/warmer.
    let plain = eval_script(
        r#"b = box(1, 1, 1) | mat("glass", color=(0.62, 0.52, 0.30), metallic=0.0, roughness=0.25)"#,
    )
    .unwrap();
    let lit = eval_script(
        r#"b = box(1, 1, 1) | mat("glass", color=(0.62, 0.52, 0.30), emissive=(1.0, 0.62, 0.25), metallic=0.0, roughness=0.25)"#,
    )
    .unwrap();
    let (plain_px, w, h) = decode_png_rgb(&render_png(&plain, 400, 400).unwrap());
    let (lit_px, _, _) = decode_png_rgb(&render_png(&lit, 400, 400).unwrap());
    // Centre pixel (the box fills ~72% of the frame).
    let c = ((h as usize / 2) * w as usize + (w as usize / 2)) * 3;
    let (pr, pg, pb) = (plain_px[c], plain_px[c + 1], plain_px[c + 2]);
    let (lr, lg, lb) = (lit_px[c], lit_px[c + 1], lit_px[c + 2]);
    assert!(
        lr as i32 - pr as i32 > 30,
        "emissive centre pixel must be brighter: plain ({pr},{pg},{pb}) vs lit ({lr},{lg},{lb})"
    );
    assert!(lr > lg && lg > lb, "lit pixel must read warm: ({lr},{lg},{lb})");
}

// ---------------------------------------------------------------------------
// The three hero assets still eval + export with the new features.
// ---------------------------------------------------------------------------

fn asset_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join(name)
}

#[test]
fn hero_assets_eval_and_export_with_materials() {
    for (file, want_textures, want_emissive) in [
        ("cottage_yellow.atello", true, false),
        ("shophouse_urban.atello", true, false),
        ("tudor_dark.atello", true, true),
    ] {
        // Hero recipes are not published; skip on a public clone.
        let Ok(src) = std::fs::read_to_string(asset_path(file)) else { continue };
        let scene = eval_script(&src).unwrap_or_else(|e| panic!("{file} must evaluate: {e}"));
        let dir = tmp_dir("heroes");
        let glb = dir.join(format!("{file}.glb"));
        write_glb(&scene, &glb).unwrap_or_else(|e| panic!("{file} must export: {e}"));
        let doc = gltf::Gltf::open(&glb).expect("GLB must parse");
        let json = glb_json(&glb);
        if want_textures {
            assert!(
                !json["images"].as_array().unwrap().is_empty(),
                "{file} must embed texture images"
            );
            assert!(
                doc.materials().any(|m| m
                    .pbr_metallic_roughness()
                    .base_color_texture()
                    .is_some()),
                "{file} must have a material with a baseColorTexture"
            );
        }
        if want_emissive {
            assert!(
                doc.materials().any(|m| m.emissive_factor() != [0.0, 0.0, 0.0]),
                "{file} must have an emissive material"
            );
        }
    }
}
