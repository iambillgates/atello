//! Merge-round additions: list/tuple variables, uint16 GLB indices and
//! exporter image dedupe by content.

use atello::export::write_glb;
use atello::script::eval_script;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn tmp_glb(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("atello-list-vars");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

fn glb_json(path: &Path) -> Value {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[0..4], b"glTF");
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[20..20 + json_len]).unwrap()
}

#[test]
fn list_variable_reused_for_centers_and_colors() {
    let src = r#"
        centers = [(0, 0, 2), (1.5, 0, 2.5), (-1.5, 0.5, 2.2)]
        palette = [(0.8, 0.2, 0.2), (0.2, 0.7, 0.3)]
        inner = card(0.5) | scatter3d(30, seed=7, centers=centers, radii=(0.8, 0.8, 0.6), instances=true) | mat("leaf_in", texture="leaf")
        outer = card(0.5) | scatter3d(30, seed=8, centers=centers, radii=(0.9, 0.9, 0.7), instances=true) | mat("leaf_out", texture="leaf")
        bricks = box(0.4, 0.2, 0.2) | array(4, step=(0.45, 0, 0), colors=palette) | mat("brick")
    "#;
    let scene = eval_script(src).expect("list variables must evaluate");
    assert_eq!(scene.get("inner").unwrap().mesh.instances.len(), 90);
    assert_eq!(scene.get("outer").unwrap().mesh.instances.len(), 90);
    // Same centres list, different seed -> different placements.
    assert_ne!(
        scene.get("inner").unwrap().mesh.instances,
        scene.get("outer").unwrap().mesh.instances
    );
}

#[test]
fn tuple_variable_and_alias() {
    let src = r#"
        at = (1, 2, 3)
        spots = [(0, 0, 0.5), (2, 0, 0.5)]
        again = spots
        a = box(1, 1, 1) | move(at) | mat("m")
        b = sphere(0.3, segs=8) | add(sphere(0.3, segs=8), at=again) | mat("n")
    "#;
    let scene = eval_script(src).expect("tuple variable + alias must evaluate");
    let (lo, hi) = scene.get("a").unwrap().mesh.bbox().unwrap();
    assert!((lo[0] - 0.5).abs() < 1e-6 && (hi[2] - 3.5).abs() < 1e-6);
}

#[test]
fn glb_uint16_indices_and_image_dedupe() {
    // leaf + grass + needle share a byte-identical generic alpha normal
    // map; the exporter must embed it once, not three times.
    let src = r#"
        a = card(1) | mat("leaf", texture="leaf")
        b = card(1) | move(2, 0, 0) | mat("grass", texture="grass")
        c = card(1) | move(4, 0, 0) | mat("needle", texture="needle")
    "#;
    let scene = eval_script(src).unwrap();
    let glb = tmp_glb("dedupe.glb");
    write_glb(&scene, &glb).unwrap();
    let doc = glb_json(&glb);
    // 3 colour images + 1 shared normal = 4 unique images/textures.
    assert_eq!(doc["images"].as_array().unwrap().len(), 4);
    assert_eq!(doc["textures"].as_array().unwrap().len(), 4);
    // All three materials point at the same normal texture.
    let normals: Vec<_> = doc["materials"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["normalTexture"]["index"].as_u64().unwrap())
        .collect();
    assert!(normals.iter().all(|n| *n == normals[0]));
    // Small meshes export uint16 indices (componentType 5123).
    let idx_acc = doc["meshes"][0]["primitives"][0]["indices"].as_u64().unwrap() as usize;
    assert_eq!(doc["accessors"][idx_acc]["componentType"], 5123);
    // Independent parser still accepts the file.
    gltf::Gltf::open(&glb).expect("GLB must parse as glTF 2.0");
}
