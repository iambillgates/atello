//! Round-3 experiment tests: scatter exclusion zones + GLB instancing
//! export correctness with MULTIPLE instanced parts (the round-2 file was
//! rejected by Three.js: accessor/bufferView indices shifted after the
//! first instanced part).
use atello::export::write_glb;
use atello::eval_script;

fn centres(script: &str) -> Vec<[f32; 3]> {
    let sc = eval_script(script).unwrap();
    sc.parts[1]
        .mesh
        .instances
        .iter()
        .map(|m| m.to_scale_rotation_translation().2.to_array())
        .collect()
}

#[test]
fn scatter_exclude_circle_and_rect() {
    let s = "r = sphere(0.2, segs=6) | move(0,0,0.2)\n\
             a = r | scatter(300, seed=7, area=(16,10), instances=true, \
                 exclude=[(0,-2.5,1.6),(4,2,1.2)], \
                 exclude_rect=[(-3.4,-2.9,3.4,-2.1)]) | mat(\"m\")\n";
    let cs = centres(s);
    assert_eq!(cs.len(), 300);
    for c in &cs {
        for (ex, ey, r) in [(0.0f32, -2.5f32, 1.6f32), (4.0, 2.0, 1.2)] {
            assert!(
                (c[0] - ex).powi(2) + (c[1] - ey).powi(2) >= r * r - 1e-6,
                "centre {c:?} inside exclude circle ({ex},{ey},{r})"
            );
        }
        assert!(
            !(c[0] >= -3.4 && c[0] <= 3.4 && c[1] >= -2.9 && c[1] <= -2.1),
            "centre {c:?} inside exclude_rect"
        );
    }
    // deterministic with exclusion on
    assert_eq!(cs, centres(s));
}

#[test]
fn scatter_exclude_covering_everything_errors() {
    let s = "r = sphere(0.2, segs=6)\n\
             a = r | scatter(5, seed=1, area=(4,4), exclude=[(0,0,10)]) | mat(\"m\")\n";
    assert!(eval_script(s).is_err());
}

#[test]
fn scatter_without_exclude_unchanged() {
    // Backward compat: no exclude kwarg -> same placement as round 2.
    let s = "r = sphere(0.3, segs=8) | move(0,0,0.3)\n\
             a = r | scatter(10, seed=99, area=(8,8), min_dist=1.0, scale=(0.6,1.4)) | mat(\"m\")\n";
    let a = eval_script(s).unwrap();
    let b = eval_script(&s.replace("scatter(10", "scatter(20")).unwrap();
    let per = a.parts[1].mesh.vertex_count() / 10;
    assert_eq!(a.parts[1].mesh.positions, b.parts[1].mesh.positions[..per * 10].to_vec());
}

#[test]
fn glb_multiple_instanced_parts_accessor_sanity() {
    // 3 instanced parts + 1 plain part AFTER them: every mesh primitive's
    // POSITION accessor count must equal that part's stored vertex count,
    // and its bufferView must be large enough. This is exactly what broke
    // in round 2 (Three.js: "Invalid typed array length").
    let s = "g = box(20,20,0.1) | move(0,0,-0.05) | mat(\"g\")\n\
             _a = sphere(0.5, segs=8) | move(0,0,0.5)\n\
             a = _a | scatter(14, seed=1, area=(16,16), instances=true) | mat(\"a\")\n\
             _b = cone(0.4, 0.05, 1.6, segs=7) | move(0,0,0.8)\n\
             b = _b | scatter(12, seed=2, area=(16,16), instances=true) | mat(\"b\")\n\
             _c = box(0.6,0.6,1.2) | move(0,0,0.6)\n\
             c = _c | scatter(8, seed=3, area=(16,16), instances=true) | mat(\"c\")\n\
             d = box(1,1,1) | move(5,5,0.5) | mat(\"d\")\n";
    let sc = eval_script(s).unwrap();
    let dir = std::env::temp_dir().join("atello-round3");
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("multi_instanced.glb");
    write_glb(&sc, &glb).unwrap();

    // Independent parser must accept it and read sane positions per mesh.
    let doc = gltf::Gltf::open(&glb).expect("GLB must parse");
    let blob = doc.blob.as_ref().unwrap().as_slice();
    let exported = sc.exported();
    assert_eq!(doc.meshes().count(), exported.len());
    for (mesh, part) in doc.meshes().zip(exported.iter()) {
        let prim = mesh.primitives().next().unwrap();
        let reader = prim.reader(|_| Some(blob));
        let positions: Vec<[f32; 3]> = reader.read_positions().unwrap().collect();
        assert_eq!(
            positions.len(),
            part.mesh.vertex_count(),
            "part {} POSITION count mismatch",
            part.name
        );
        // POSITION min/max describe stored base geometry, not instances:
        // a unit-ish base mesh must not claim a 16-wide bbox.
        let bb = prim.bounding_box(); let (mn, mx) = (bb.min, bb.max);
        assert!(
            mx[0] - mn[0] < 21.0,
            "part {} bbox implausibly wide: {mn:?}..{mx:?}",
            part.name
        );
        if !part.mesh.instances.is_empty() {
            assert!(mx[0] - mn[0] < 2.0, "instanced part {} bbox must be base-only", part.name);
        }
        let idx: Vec<u32> = reader.read_indices().unwrap().into_u32().collect();
        assert_eq!(idx.len(), part.mesh.indices.len());
        assert!(idx.iter().all(|&i| (i as usize) < positions.len()));
    }
    // Raw JSON: accessor byte need <= its bufferView length, for ALL accessors.
    let raw = std::fs::read(&glb).unwrap();
    let jl = u32::from_le_bytes(raw[12..16].try_into().unwrap()) as usize;
    let doc_json: serde_json::Value =
        serde_json::from_slice(&raw[20..20 + jl]).unwrap();
    let views = doc_json["bufferViews"].as_array().unwrap();
    for (i, acc) in doc_json["accessors"].as_array().unwrap().iter().enumerate() {
        let ncomp = match acc["type"].as_str().unwrap() {
            "SCALAR" => 1, "VEC2" => 2, "VEC3" => 3, "VEC4" => 4, _ => panic!(),
        };
        let comp_bytes = match acc["componentType"].as_u64().unwrap() {
            5123 => 2, // uint16 indices
            5125 | 5126 => 4,
            other => panic!("unexpected componentType {other}"),
        };
        let need = acc["count"].as_u64().unwrap() * ncomp * comp_bytes;
        let vlen = views[acc["bufferView"].as_u64().unwrap() as usize]["byteLength"]
            .as_u64()
            .unwrap();
        assert!(need <= vlen, "accessor {i} needs {need} bytes, view has {vlen}");
    }
    assert_eq!(
        doc_json["extensionsUsed"][0].as_str().unwrap(),
        "EXT_mesh_gpu_instancing"
    );
}
