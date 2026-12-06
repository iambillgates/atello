//! Tests for the `radial(n, radius=, axis=, start=, face_out=,
//! center=, colors=)` op (see src/script.rs): copies arranged on a
//! circle around an axis, evenly spaced, optionally rotated to face
//! outward.

use atello::script::eval_script;

fn approx(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

/// Angle equality modulo 360 (atan2 returns -180 for 180, etc.).
fn approx_angle(a: f32, b: f32, eps: f32) -> bool {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    }
    if d < -180.0 {
        d += 360.0;
    }
    d.abs() <= eps
}

/// Bbox centre of the `copy`-th contiguous block of `copy_verts`
/// vertices in `mesh` (radial appends one copy after another).
fn copy_centre(mesh: &atello::Mesh, copy: usize, copy_verts: usize) -> [f32; 3] {
    let start = copy * copy_verts;
    let end = ((copy + 1) * copy_verts).min(mesh.positions.len());
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for p in &mesh.positions[start..end] {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    [
        (lo[0] + hi[0]) / 2.0,
        (lo[1] + hi[1]) / 2.0,
        (lo[2] + hi[2]) / 2.0,
    ]
}

/// Bbox extents (hi - lo) of one copy block.
fn copy_size(mesh: &atello::Mesh, copy: usize, copy_verts: usize) -> [f32; 3] {
    let start = copy * copy_verts;
    let end = ((copy + 1) * copy_verts).min(mesh.positions.len());
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for p in &mesh.positions[start..end] {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]]
}

#[test]
fn radial_places_copies_on_a_circle_evenly_spaced() {
    // 12 tiles around a tower cone at radius 1.2, angles 0, 30, ..., 330.
    let base = eval_script("t = box(0.5, 0.3, 0.04) | move(1.2, 0, 0.02)")
        .expect("base script must evaluate");
    let base_verts = base.get("t").unwrap().mesh.vertex_count();
    let scene = eval_script(
        "tiles = box(0.5, 0.3, 0.04) | move(1.2, 0, 0.02) | radial(12, radius=1.2)",
    )
    .expect("radial script must evaluate");
    let tiles = scene.get("tiles").unwrap();
    assert_eq!(
        tiles.mesh.vertex_count(),
        12 * base_verts,
        "12 copies of the base mesh"
    );
    for i in 0..12 {
        let c = copy_centre(&tiles.mesh, i, base_verts);
        let r = (c[0] * c[0] + c[1] * c[1]).sqrt();
        assert!(approx(r, 1.2, 1e-4), "copy {i} radius must be 1.2, got {r:.5}");
        assert!(approx(c[2], 0.02, 1e-5), "copy {i} keeps axial height z=0.02");
        let angle = c[1].atan2(c[0]).to_degrees();
        let want = i as f32 * 30.0;
        assert!(
            approx_angle(angle, want, 1e-3),
            "copy {i} angle must be {want} deg, got {angle:.4}"
        );
    }
}

#[test]
fn radial_infers_radius_from_mesh_offset() {
    // The tube-demo form: no radius= — the mesh is already at its ring.
    // A groove at x ~0.35 needs only radial(12).
    let scene = eval_script(
        "grooves = box(0.05, 0.05, 0.76) | move(0.9, 0, 0.4) | radial(12)",
    )
    .expect("bare radial(12) must evaluate");
    let g = scene.get("grooves").unwrap();
    let base = eval_script("b = box(0.05, 0.05, 0.76) | move(0.9, 0, 0.4)").unwrap();
    let bv = base.get("b").unwrap().mesh.vertex_count();
    assert_eq!(g.mesh.vertex_count(), 12 * bv);
    for i in 0..12 {
        let c = copy_centre(&g.mesh, i, bv);
        let r = (c[0] * c[0] + c[1] * c[1]).sqrt();
        assert!(approx(r, 0.9, 1e-4), "copy {i} radius must be 0.9, got {r:.5}");
        let angle = c[1].atan2(c[0]).to_degrees();
        assert!(
            approx_angle(angle, i as f32 * 30.0, 1e-3),
            "copy {i} angle must be {} deg, got {angle:.4}",
            i * 30
        );
    }
}

#[test]
fn radial_n1_is_one_copy_at_the_start_angle() {
    // n=1: a single copy, placed at the start angle at the given radius.
    let base = eval_script("b = box(0.2, 0.2, 0.2) | move(1.0, 0, 0)").unwrap();
    let bv = base.get("b").unwrap().mesh.vertex_count();
    let scene = eval_script(
        "one = box(0.2, 0.2, 0.2) | move(1.0, 0, 0) | radial(1, radius=1.0, start=45)",
    )
    .expect("radial(1) must evaluate");
    let one = scene.get("one").unwrap();
    assert_eq!(one.mesh.vertex_count(), bv, "n=1 keeps one copy");
    let c = copy_centre(&one.mesh, 0, bv);
    let r = (c[0] * c[0] + c[1] * c[1]).sqrt();
    assert!(approx(r, 1.0, 1e-4), "radius must be 1.0, got {r:.5}");
    let angle = c[1].atan2(c[0]).to_degrees();
    assert!(approx_angle(angle, 45.0, 1e-3), "angle must be 45 deg, got {angle:.4}");
    // And n=1 with the mesh already at the start angle is the identity.
    let same = eval_script(
        "same = box(0.2, 0.2, 0.2) | move(1.0, 0, 0) | radial(1, start=0)",
    )
    .unwrap();
    let (lo, hi) = same.get("same").unwrap().mesh.bbox().unwrap();
    assert!(approx(lo[0], 0.9, 1e-5) && approx(hi[0], 1.1, 1e-5));
    assert!(approx(lo[1], -0.1, 1e-5) && approx(hi[1], 0.1, 1e-5));
}

#[test]
fn radial_face_out_rotates_copies_to_face_outward() {
    // Long-in-Y box at (1, 0, 0): at angle 0 its long axis is tangential.
    // face_out=true: the copy at 90 deg has its long axis along X
    // (still tangential after rotating with the circle). face_out=false:
    // every copy keeps the input orientation (long axis stays along Y).
    let base = eval_script("b = box(0.2, 0.6, 0.1) | move(1.0, 0, 0)").unwrap();
    let bv = base.get("b").unwrap().mesh.vertex_count();
    let out = eval_script(
        "o = box(0.2, 0.6, 0.1) | move(1.0, 0, 0) | radial(4, radius=1.0, face_out=true)",
    )
    .unwrap();
    let flat = eval_script(
        "f = box(0.2, 0.6, 0.1) | move(1.0, 0, 0) | radial(4, radius=1.0, face_out=false)",
    )
    .unwrap();
    let o = out.get("o").unwrap();
    let f = flat.get("f").unwrap();
    // Centres agree in both modes (same circle, same angles).
    for i in 0..4 {
        let co = copy_centre(&o.mesh, i, bv);
        let cf = copy_centre(&f.mesh, i, bv);
        for k in 0..3 {
            assert!(approx(co[k], cf[k], 1e-4), "copy {i} centre agrees");
        }
    }
    // Copy 1 (90 deg): face_out rotates it 90 deg about Z, so its long
    // axis is now along X; face_out=false leaves it long along Y.
    let so = copy_size(&o.mesh, 1, bv);
    assert!(
        approx(so[0], 0.6, 1e-4) && approx(so[1], 0.2, 1e-4),
        "face_out=true copy at 90 deg must be long in X, got {so:?}"
    );
    let sf = copy_size(&f.mesh, 1, bv);
    assert!(
        approx(sf[0], 0.2, 1e-4) && approx(sf[1], 0.6, 1e-4),
        "face_out=false copy at 90 deg must stay long in Y, got {sf:?}"
    );
    // Copy 0 (0 deg) is identical in both modes.
    let s0o = copy_size(&o.mesh, 0, bv);
    let s0f = copy_size(&f.mesh, 0, bv);
    for k in 0..3 {
        assert!(approx(s0o[k], s0f[k], 1e-5));
    }
}

#[test]
fn radial_axis_x_places_copies_in_the_yz_plane() {
    // axis="x": the circle lies in the YZ plane, angles from +Y toward +Z.
    let base = eval_script("b = box(0.1, 0.2, 0.2) | move(0, 1.0, 0)").unwrap();
    let bv = base.get("b").unwrap().mesh.vertex_count();
    let scene = eval_script(
        "ring = box(0.1, 0.2, 0.2) | move(0, 1.0, 0) | radial(4, radius=1.0, axis=\"x\")",
    )
    .expect("radial axis=x must evaluate");
    let ring = scene.get("ring").unwrap();
    assert_eq!(ring.mesh.vertex_count(), 4 * bv);
    let want = [
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, -1.0],
    ];
    for i in 0..4 {
        let c = copy_centre(&ring.mesh, i, bv);
        for k in 0..3 {
            assert!(
                approx(c[k], want[i][k], 1e-4),
                "copy {i} centre must be {:?}, got {c:?}",
                want[i]
            );
        }
        assert!(approx(c[0], 0.0, 1e-5), "copy {i} stays at x=0 (axial)");
    }
}

#[test]
fn radial_axis_y_places_copies_in_the_zx_plane() {
    // axis="y": the circle lies in the ZX plane, angles from +Z toward +X.
    let base = eval_script("b = box(0.2, 0.1, 0.2) | move(0, 0, 1.0)").unwrap();
    let bv = base.get("b").unwrap().mesh.vertex_count();
    let scene = eval_script(
        "ring = box(0.2, 0.1, 0.2) | move(0, 0, 1.0) | radial(4, radius=1.0, axis=\"y\")",
    )
    .expect("radial axis=y must evaluate");
    let ring = scene.get("ring").unwrap();
    let want = [
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, -1.0],
        [-1.0, 0.0, 0.0],
    ];
    for i in 0..4 {
        let c = copy_centre(&ring.mesh, i, bv);
        for k in 0..3 {
            assert!(
                approx(c[k], want[i][k], 1e-4),
                "copy {i} centre must be {:?}, got {c:?}",
                want[i]
            );
        }
    }
}

#[test]
fn radial_center_shifts_the_axis_line() {
    // center=(4, 0, 0): the ring is around the line x=4, not the origin.
    let scene = eval_script(
        "posts = box(0.12, 0.12, 1.0) | move(5.0, 0, 0.5) | radial(4, radius=1.0, center=(4, 0, 0))",
    )
    .expect("radial center= must evaluate");
    let posts = scene.get("posts").unwrap();
    let base = eval_script("b = box(0.12, 0.12, 1.0) | move(5.0, 0, 0.5)").unwrap();
    let bv = base.get("b").unwrap().mesh.vertex_count();
    let want = [
        [5.0, 0.0, 0.5],
        [4.0, 1.0, 0.5],
        [3.0, 0.0, 0.5],
        [4.0, -1.0, 0.5],
    ];
    for i in 0..4 {
        let c = copy_centre(&posts.mesh, i, bv);
        for k in 0..3 {
            assert!(
                approx(c[k], want[i][k], 1e-4),
                "copy {i} centre must be {:?}, got {c:?}",
                want[i]
            );
        }
    }
}

#[test]
fn radial_start_rotates_the_whole_ring() {
    // start=15: copies at 15, 105, 195, 285 degrees.
    let scene = eval_script(
        "ring = box(0.2, 0.2, 0.2) | move(1.0, 0, 0) | radial(4, radius=1.0, start=15)",
    )
    .expect("radial start= must evaluate");
    let ring = scene.get("ring").unwrap();
    let base = eval_script("b = box(0.2, 0.2, 0.2) | move(1.0, 0, 0)").unwrap();
    let bv = base.get("b").unwrap().mesh.vertex_count();
    for i in 0..4 {
        let c = copy_centre(&ring.mesh, i, bv);
        let angle = c[1].atan2(c[0]).to_degrees();
        assert!(
            approx_angle(angle, 15.0 + i as f32 * 90.0, 1e-3),
            "copy {i} angle must be {} deg, got {angle:.4}",
            15 + i * 90
        );
    }
}

#[test]
fn radial_colors_cycle_per_copy_like_array() {
    // colors=[red, blue] over 4 copies: red, blue, red, blue.
    let scene = eval_script(
        "ring = box(0.2, 0.2, 0.2) | move(1.0, 0, 0) | radial(4, radius=1.0, colors=[(1, 0, 0), (0, 0, 1)])",
    )
    .expect("radial colors= must evaluate");
    let ring = scene.get("ring").unwrap();
    let base = eval_script("b = box(0.2, 0.2, 0.2) | move(1.0, 0, 0)").unwrap();
    let bv = base.get("b").unwrap().mesh.vertex_count();
    assert_eq!(ring.mesh.colors.len(), ring.mesh.positions.len());
    let want = [
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    for i in 0..4 {
        let c = ring.mesh.colors[i * bv];
        for k in 0..3 {
            assert!(
                approx(c[k], want[i][k], 1e-5),
                "copy {i} colour must be {:?}, got {c:?}",
                want[i]
            );
        }
    }
}

#[test]
fn radial_composes_with_mat_and_array_colors() {
    // mat() after radial names the material of the whole ring; a mesh
    // that already carries array colors= keeps its per-vertex colours
    // through radial (append preserves them), and radial multiplies the
    // copy count.
    let scene = eval_script(
        "ring = box(0.2, 0.2, 0.2) | move(1.0, 0, 0) | array(2, step=(0, 0, 0.3), colors=[(1, 0, 0), (0, 1, 0)]) | radial(4, radius=1.0) | mat(\"wood\", color=(0.6, 0.45, 0.3), metallic=0.0, roughness=0.8)",
    )
    .expect("radial after array colors= must evaluate");
    let ring = scene.get("ring").unwrap();
    assert_eq!(ring.material.name, "wood");
    let base = eval_script("b = box(0.2, 0.2, 0.2)").unwrap();
    let bv = base.get("b").unwrap().mesh.vertex_count();
    // 2 array copies x 4 radial copies.
    assert_eq!(ring.mesh.vertex_count(), 8 * bv);
    assert_eq!(ring.mesh.colors.len(), ring.mesh.positions.len());
    // First radial copy keeps the array palette: red then green.
    assert!(approx(ring.mesh.colors[0][0], 1.0, 1e-5));
    assert!(approx(ring.mesh.colors[bv][1], 1.0, 1e-5));
    // A pipeline after radial still works (move shifts the whole ring).
    let moved = eval_script(
        "ring = box(0.2, 0.2, 0.2) | move(1.0, 0, 0) | radial(4, radius=1.0) | move(0, 0, 2.0)",
    )
    .unwrap();
    let (lo, hi) = moved.get("ring").unwrap().mesh.bbox().unwrap();
    assert!(approx(lo[2], 1.9, 1e-4) && approx(hi[2], 2.1, 1e-4));
}

#[test]
fn radial_rejects_bad_arguments() {
    assert!(eval_script("a = box(1, 1, 1) | radial(0)").is_err(), "n=0");
    assert!(
        eval_script("a = box(1, 1, 1) | radial(4, radius=-1)").is_err(),
        "negative radius"
    );
    assert!(
        eval_script("a = box(1, 1, 1) | radial(4, axis=\"w\")").is_err(),
        "bad axis"
    );
    assert!(
        eval_script("a = box(1, 1, 1) | radial(4, face_out=maybe)").is_err(),
        "bad face_out value"
    );
}
