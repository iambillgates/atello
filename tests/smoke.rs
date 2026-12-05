//! Smoke test: build the lantern, export GLB, load it back with the
//! `gltf` crate and verify it is a valid glTF 2.0 asset.

use atello::export::write_glb;
use atello::script::eval_script;
use std::path::PathBuf;

fn lantern_src() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join("lantern.atello");
    std::fs::read_to_string(path).expect("lantern.atello must exist")
}

#[test]
fn lantern_builds_and_exports_valid_glb() {
    let scene = eval_script(&lantern_src()).expect("lantern script must evaluate");
    assert_eq!(scene.exported().len(), 7, "lantern has 7 exported parts");
    assert!(scene.total_vertices() > 0);
    assert!(scene.total_faces() > 0);

    let dir = std::env::temp_dir().join("atello-smoke");
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("lantern.glb");
    write_glb(&scene, &glb).expect("GLB export must succeed");

    // Load it back with the independent `gltf` crate: this is the validity check.
    let doc = gltf::Gltf::open(&glb).expect("exported GLB must parse as glTF 2.0");
    let meshes: Vec<_> = doc.meshes().collect();
    assert_eq!(meshes.len(), 7, "GLB must contain 7 meshes");
    let nodes: Vec<_> = doc.nodes().collect();
    assert_eq!(nodes.len(), 7, "GLB must contain 7 nodes");
    for mesh in &meshes {
        assert_eq!(mesh.primitives().len(), 1);
        let prim = mesh.primitives().next().unwrap();
        let reader = prim.reader(|_| Some(&doc.blob.as_ref().unwrap().as_slice()));
        let positions: Vec<[f32; 3]> = reader.read_positions().unwrap().collect();
        assert!(!positions.is_empty(), "mesh must have positions");
        assert!(reader.read_normals().is_some(), "mesh must have normals");
        assert!(reader.read_indices().is_some(), "mesh must have indices");
    }
    println!(
        "lantern GLB ok: {} verts, {} faces, {} bytes",
        scene.total_vertices(),
        scene.total_faces(),
        std::fs::metadata(&glb).unwrap().len()
    );
}

#[test]
fn extrude_and_revolve_work() {
    let src = r#"
        # gable house body: extrude a pentagon profile
        body = extrude2d([(-1, 0), (1, 0), (1, 1), (0, 1.6), (-1, 1)], 0, 2) | mat("cream", color=(0.93, 0.88, 0.78), metallic=0.0, roughness=0.9)
        # a turned finial: revolve a profile
        finial = revolve([(0, 0), (0.08, 0), (0.08, 0.1), (0.03, 0.16), (0, 0.2)], segs=16) | move(0, 0, 2) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)
        # parametric: a row of fence posts via array
        fence = box(0.1, 0.1, 0.8) | move(0, 0, 0.4) | array(5, step=(0.4, 0, 0)) | mat("wood", color=(0.5, 0.35, 0.2), metallic=0.0, roughness=0.8)
    "#;
    let scene = eval_script(src).expect("extrude/revolve/array script must evaluate");
    assert_eq!(scene.exported().len(), 3);
    let body = scene.get("body").unwrap();
    assert!(body.mesh.vertex_count() > 0);
    assert!(body.mesh.face_count() > 0);
    // Gable profile: 5-gon -> 3 cap tris + 5 side quads per cap set.
    let finial = scene.get("finial").unwrap();
    assert!(finial.mesh.vertex_count() > 0);
    let fence = scene.get("fence").unwrap();
    // box = 12 faces; 5 copies = 60 faces.
    assert_eq!(fence.mesh.face_count(), 60);
}
