//! Tests for the `text("...", size=, depth=)` primitive (built-in 5x7
//! bitmap font, extruded as real geometry — see src/text.rs).

use atello::export::write_glb;
use atello::script::eval_script;
use atello::text::{text_mesh, text_width};

fn approx(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

#[test]
fn text_produces_expected_width_and_height() {
    // "SAYUR" at size 0.35: width = (6*5 - 1) * 0.35/7 = 1.45, height 0.35.
    let scene = eval_script(
        r#"sign_text = text("SAYUR", size=0.35) | mat("cream", color=(0.95, 0.9, 0.75), metallic=0.0, roughness=0.7)"#,
    )
    .expect("text script must evaluate");
    let part = scene.get("sign_text").unwrap();
    assert!(part.mesh.face_count() > 0, "text must be non-empty geometry");
    // Every box is 12 faces, so the face count is a multiple of 12.
    assert_eq!(part.mesh.face_count() % 12, 0);
    let (lo, hi) = part.mesh.bbox().unwrap();
    assert!(approx(hi[2] - lo[2], 0.35, 1e-4), "height must be size");
    assert!(approx(hi[0] - lo[0], 1.45, 1e-3), "width must match the layout formula");
    assert!(approx(hi[1] - lo[1], 0.02, 1e-4), "default depth is 0.02");
    assert!(approx(lo[0], 0.0, 1e-6), "origin is the left edge");
    assert!(approx(lo[2], 0.0, 1e-6), "origin is the baseline");
    // Same numbers straight from the font module.
    assert!(approx(text_width("SAYUR", 0.35).unwrap(), 1.45, 1e-4));
    assert!(approx(text_width("I", 0.7).unwrap(), 5.0 * 0.7 / 7.0, 1e-4));
}

#[test]
fn text_digits_punctuation_and_lowercase() {
    // Digits, punctuation and spaces all lay out; lowercase is uppercased.
    let scene = eval_script(
        r#"label = text("No. 12 - A/B", size=0.2, depth=0.05) | mat("white", color=(1.0, 1.0, 1.0), metallic=0.0, roughness=0.7)"#,
    )
    .expect("digits/punctuation script must evaluate");
    let part = scene.get("label").unwrap();
    assert!(part.mesh.face_count() > 0);
    let (lo, hi) = part.mesh.bbox().unwrap();
    // 12 chars: (6*12 - 1) * 0.2/7 = 71 * 0.2/7.
    assert!(approx(hi[0] - lo[0], 71.0 * 0.2 / 7.0, 1e-3));
    assert!(approx(hi[2] - lo[2], 0.2, 1e-4));
    assert!(approx(hi[1] - lo[1], 0.05, 1e-4), "depth kwarg is honoured");

    let lower = text_mesh("sayur", 0.2, 0.02).unwrap();
    let upper = text_mesh("SAYUR", 0.2, 0.02).unwrap();
    assert_eq!(lower.face_count(), upper.face_count());
    assert_eq!(lower.positions, upper.positions);
}

#[test]
fn text_every_supported_glyph_renders() {
    // Every glyph in the table produces geometry (catches a mistyped row
    // that would silently render a blank or broken glyph). Not every
    // glyph spans the full cell (e.g. F has no bottom row, 1 is narrow),
    // so only bounds are asserted here; exact layout is covered by the
    // SAYUR / H checks elsewhere.
    for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-.,/'!?():;+=".chars() {
        let m = text_mesh(&c.to_string(), 0.2, 0.02).unwrap();
        assert!(m.face_count() > 0, "glyph '{c}' must produce geometry");
        let (lo, hi) = m.bbox().unwrap();
        assert!(hi[2] - lo[2] > 0.0 && hi[2] - lo[2] <= 0.2 + 1e-4);
        assert!(hi[0] - lo[0] > 0.0 && hi[0] - lo[0] <= 5.0 * 0.2 / 7.0 + 1e-4);
    }
    // H spans the whole cell exactly.
    let h = text_mesh("H", 0.7, 0.02).unwrap();
    let (lo, hi) = h.bbox().unwrap();
    assert!(approx(hi[2] - lo[2], 0.7, 1e-4));
    assert!(approx(hi[0] - lo[0], 5.0 * 0.7 / 7.0, 1e-4));
    // A space advances the cursor but adds no geometry.
    let sp = text_mesh(" ", 0.2, 0.02).unwrap();
    assert_eq!(sp.face_count(), 0);
    assert!(approx(text_width("A B", 0.7).unwrap(), 17.0 * 0.7 / 7.0, 1e-4));
}

#[test]
fn text_empty_string_is_an_empty_mesh_not_a_panic() {
    let scene = eval_script(r#"empty = text("", size=0.2) | mat("white", color=(1.0, 1.0, 1.0), metallic=0.0, roughness=0.7)"#)
        .expect("empty text must evaluate");
    let part = scene.get("empty").unwrap();
    assert_eq!(part.mesh.face_count(), 0);
    assert_eq!(part.mesh.vertex_count(), 0);
    assert!(part.mesh.bbox().is_none());
    assert_eq!(text_width("", 0.2).unwrap(), 0.0);
}

#[test]
fn text_unsupported_character_is_a_clean_error() {
    for bad in ["SAYUR@", "TOKO\u{20ac}", "caf\u{00e9}"] {
        let err = eval_script(&format!(
            "bad = text(\"{bad}\", size=0.2) | mat(\"w\", color=(1.0, 1.0, 1.0), metallic=0.0, roughness=0.7)"
        ));
        assert!(err.is_err(), "text {bad:?} must fail, not panic");
        let msg = err.unwrap_err();
        assert!(msg.contains("unsupported character"), "error names the problem: {msg}");
    }
    // Bad size/depth are errors too, not panics.
    assert!(text_mesh("A", 0.0, 0.02).is_err());
    assert!(text_mesh("A", -0.2, 0.02).is_err());
    assert!(text_mesh("A", 0.2, 0.0).is_err());
}

#[test]
fn text_sign_exports_valid_glb() {
    let src = r#"
        board = box(3.2, 0.08, 0.7) | move(0, 0, 3.05) | mat("sign_red", color=(0.72, 0.15, 0.12), metallic=0.0, roughness=0.7)
        sign_text = text("SAYUR", size=0.42, depth=0.03) | move(-0.87, -0.06, 2.80) | mat("sign_cream", color=(0.95, 0.90, 0.75), metallic=0.0, roughness=0.7)
    "#;
    let scene = eval_script(src).expect("sign script must evaluate");
    assert_eq!(scene.exported().len(), 2);

    let dir = std::env::temp_dir().join("atello-text");
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("sign.glb");
    write_glb(&scene, &glb).expect("GLB export must succeed");

    let doc = gltf::Gltf::open(&glb).expect("exported GLB must parse as glTF 2.0");
    let meshes: Vec<_> = doc.meshes().collect();
    assert_eq!(meshes.len(), 2, "GLB must contain board + text meshes");
    // The text mesh is real geometry: positions spanning the laid-out word.
    // (GLB is Y-up: atello Z becomes glTF Y, so the glyph height is on Y.)
    let text_prim = meshes[1].primitives().next().unwrap();
    let reader = text_prim.reader(|_| Some(&doc.blob.as_ref().unwrap().as_slice()));
    let positions: Vec<[f32; 3]> = reader.read_positions().unwrap().collect();
    assert!(!positions.is_empty());
    let min_x = positions.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
    let max_x = positions.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
    let min_y = positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let max_y = positions.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
    assert!(approx(max_x - min_x, 29.0 * 0.42 / 7.0, 1e-3), "GLB text width");
    assert!(approx(max_y - min_y, 0.42, 1e-4), "GLB text height");
    println!(
        "text sign GLB ok: {} verts, {} faces, {} bytes",
        scene.total_vertices(),
        scene.total_faces(),
        std::fs::metadata(&glb).unwrap().len()
    );
}

#[test]
fn text_works_with_at_and_z0_and_in_add() {
    let scene = eval_script(
        r#"
        t1 = text("A", size=0.2, at=(1, 2, 3)) | mat("w", color=(1.0, 1.0, 1.0), metallic=0.0, roughness=0.7)
        t2 = text("B", size=0.2, z0=1.5) | mat("w", color=(1.0, 1.0, 1.0), metallic=0.0, roughness=0.7)
        both = text("C", size=0.2) | add(text("D", size=0.2), at=[(1, 0, 0)]) | mat("w", color=(1.0, 1.0, 1.0), metallic=0.0, roughness=0.7)
    "#,
    )
    .expect("placement script must evaluate");
    let (lo, _) = scene.get("t1").unwrap().mesh.bbox().unwrap();
    // at= centres the text on the point in Y (depth is centred on y=0),
    // so lo[1] is 2 - depth/2.
    assert!(approx(lo[0], 1.0, 1e-6) && approx(lo[1], 1.99, 1e-6) && approx(lo[2], 3.0, 1e-6));
    let (lo2, _) = scene.get("t2").unwrap().mesh.bbox().unwrap();
    assert!(approx(lo2[2], 1.5, 1e-6), "z0 rests the baseline at Z");
    assert_eq!(
        scene.get("both").unwrap().mesh.face_count(),
        text_mesh("C", 0.2, 0.02).unwrap().face_count()
            + text_mesh("D", 0.2, 0.02).unwrap().face_count()
    );
}
