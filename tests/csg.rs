//! CSG tests: cut / intersect / union on `geom` primitives.
//!
//! Every non-empty result is checked for: valid indices, no degenerate
//! triangles, stored normals matching geometric normals, watertightness
//! (every undirected edge shared by exactly 2 triangles, opposite
//! directions), and volume against an analytic expectation.

use atello::csg::{cut, intersect, union};
use atello::export::write_glb;
use atello::geom::{box_mesh, cyl_mesh, sphere_mesh};
use atello::mesh::{Material, Mesh, Part, Scene};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Independent check helpers (written for the tests, not shared with src)
// ---------------------------------------------------------------------------

type V3 = [f64; 3];

fn v(p: [f32; 3]) -> V3 {
    [p[0] as f64, p[1] as f64, p[2] as f64]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Signed volume via the divergence theorem (positive for outward
/// winding). Returns the absolute value.
fn volume(m: &Mesh) -> f64 {
    let mut vol = 0.0;
    for t in m.indices.chunks_exact(3) {
        let a = v(m.positions[t[0] as usize]);
        let b = v(m.positions[t[1] as usize]);
        let c = v(m.positions[t[2] as usize]);
        vol += dot(a, cross(b, c)) / 6.0;
    }
    vol.abs()
}

/// Relative error helper: |got - want| / |want|.
fn rel_err(got: f64, want: f64) -> f64 {
    (got - want).abs() / want.abs()
}

fn assert_valid(m: &Mesh) {
    for &i in &m.indices {
        assert!(
            (i as usize) < m.positions.len(),
            "index {i} out of range ({} verts)",
            m.positions.len()
        );
    }
    assert_eq!(m.indices.len() % 3, 0);
    assert_eq!(m.positions.len(), m.normals.len());
    assert_eq!(m.positions.len(), m.uvs.len());
    for t in m.indices.chunks_exact(3) {
        let a = v(m.positions[t[0] as usize]);
        let b = v(m.positions[t[1] as usize]);
        let c = v(m.positions[t[2] as usize]);
        let area2 = dot(cross(sub(b, a), sub(c, a)), cross(sub(b, a), sub(c, a))).sqrt();
        assert!(
            area2 > 1e-9,
            "degenerate triangle (2*area = {area2:.3e}) in output"
        );
    }
}

/// Stored normal must agree with the geometric normal to within ~2.5
/// degrees (dot > 0.999). With flat CSG output this is ~1.0.
fn assert_normals_match(m: &Mesh) {
    for t in m.indices.chunks_exact(3) {
        let a = v(m.positions[t[0] as usize]);
        let b = v(m.positions[t[1] as usize]);
        let c = v(m.positions[t[2] as usize]);
        let g = cross(sub(b, a), sub(c, a));
        let gl = dot(g, g).sqrt();
        assert!(gl > 1e-12, "degenerate triangle in normal check");
        let g = [g[0] / gl, g[1] / gl, g[2] / gl];
        for &i in t {
            let n = m.normals[i as usize];
            let d = g[0] * n[0] as f64 + g[1] * n[1] as f64 + g[2] * n[2] as f64;
            assert!(
                d > 0.999,
                "stored normal disagrees with geometric normal (dot = {d:.4})"
            );
        }
    }
}

/// Watertightness by position: quantise vertices to a 0.1 mm grid and
/// require every undirected edge to occur exactly twice, once in each
/// direction.
fn assert_watertight(m: &Mesh) {
    assert!(m.face_count() > 0, "watertight check needs a non-empty mesh");
    let key = |p: [f32; 3]| -> (i64, i64, i64) {
        (
            (p[0] as f64 * 1e4).round() as i64,
            (p[1] as f64 * 1e4).round() as i64,
            (p[2] as f64 * 1e4).round() as i64,
        )
    };
    // directed edge -> count
    let mut edges: HashMap<((i64, i64, i64), (i64, i64, i64)), usize> = HashMap::new();
    for t in m.indices.chunks_exact(3) {
        let ks = [
            key(m.positions[t[0] as usize]),
            key(m.positions[t[1] as usize]),
            key(m.positions[t[2] as usize]),
        ];
        for e in 0..3 {
            let a = ks[e];
            let b = ks[(e + 1) % 3];
            assert_ne!(a, b, "zero-length edge in output");
            *edges.entry((a, b)).or_insert(0) += 1;
        }
    }
    for ((a, b), &count) in &edges {
        assert_eq!(
            count, 1,
            "directed edge {a:?}->{b:?} appears {count} times (want exactly 1)"
        );
        assert!(
            edges.contains_key(&(*b, *a)),
            "edge {a:?}->{b:?} has no reverse partner (hole in mesh)"
        );
    }
}

/// Full check-suite for a non-empty CSG result.
fn assert_good_result(m: &Mesh) {
    assert_valid(m);
    assert_normals_match(m);
    assert_watertight(m);
}

/// Independent point-in-mesh (ray casting, +X-ish generic direction)
/// for probing whether a point is inside a result mesh.
fn point_inside(m: &Mesh, p: V3) -> bool {
    let dir: V3 = [1.0, 0.317_31, 0.173_205];
    let dl = dot(dir, dir).sqrt();
    let dir = [dir[0] / dl, dir[1] / dl, dir[2] / dl];
    let mut count = 0usize;
    for t in m.indices.chunks_exact(3) {
        let a = v(m.positions[t[0] as usize]);
        let b = v(m.positions[t[1] as usize]);
        let c = v(m.positions[t[2] as usize]);
        let e1 = sub(b, a);
        let e2 = sub(c, a);
        let pv = cross(dir, e2);
        let det = dot(e1, pv);
        if det.abs() < 1e-12 {
            continue;
        }
        let inv = 1.0 / det;
        let tv = sub(p, a);
        let u = dot(tv, pv) * inv;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let qv = cross(tv, e1);
        let w = dot(dir, qv) * inv;
        if w < 0.0 || u + w > 1.0 {
            continue;
        }
        let tt = dot(e2, qv) * inv;
        if tt > 1e-9 {
            count += 1;
        }
    }
    count % 2 == 1
}

// ---------------------------------------------------------------------------
// 1. Doorway through a wall slab (the house door/window case)
// ---------------------------------------------------------------------------

#[test]
fn cut_doorway_through_wall() {
    let wall = box_mesh(4.0, 0.3, 3.0);
    let door = box_mesh(1.0, 0.4, 2.2);
    let result = cut(&wall, &door);

    // Wall 3.6 m³ minus the 1 x 0.3 x 2.2 overlap = 2.94 m³.
    let vol = volume(&result);
    println!("doorway cut: {} faces, volume {vol:.4} (want 2.94)", result.face_count());
    assert!(rel_err(vol, 2.94) < 0.02, "volume {vol} vs want 2.94");
    assert_good_result(&result);

    // The hole is really through: centre of the doorway is empty, the
    // wall beside it and above the door is solid.
    assert!(!point_inside(&result, [0.0, 0.0, 0.0]), "doorway centre must be empty");
    assert!(point_inside(&result, [1.5, 0.0, 0.0]), "wall beside door must be solid");
    assert!(point_inside(&result, [0.0, 0.0, 1.4]), "wall above door must be solid");
    // Bounding box unchanged (the cut is interior).
    let (lo, hi) = result.bbox().unwrap();
    assert!((lo[0] + 2.0).abs() < 1e-3 && (hi[0] - 2.0).abs() < 1e-3);
    assert!((lo[1] + 0.15).abs() < 1e-3 && (hi[1] - 0.15).abs() < 1e-3);
    assert!((lo[2] + 1.5).abs() < 1e-3 && (hi[2] - 1.5).abs() < 1e-3);
}

// ---------------------------------------------------------------------------
// 2. Round hole: cylinder through a box
// ---------------------------------------------------------------------------

#[test]
fn cut_cylinder_through_box() {
    let slab = box_mesh(3.0, 3.0, 1.0);
    let drill = cyl_mesh(0.5, 2.0, 48);
    let result = cut(&slab, &drill);

    // Slab 9 m³ minus pi r² * 1 m of hole = 8.2146 m³ (48-gon is within
    // 0.3% of the true circle, so the analytic value is the reference).
    let want = 9.0 - std::f64::consts::PI * 0.25;
    let vol = volume(&result);
    println!("cylinder cut: {} faces, volume {vol:.4} (want {want:.4})", result.face_count());
    assert!(rel_err(vol, want) < 0.015, "volume {vol} vs want {want}");
    assert_good_result(&result);
    assert!(!point_inside(&result, [0.0, 0.0, 0.0]), "hole centre must be empty");
    assert!(point_inside(&result, [1.2, 0.0, 0.0]), "slab beside hole must be solid");

    // The complementary intersect is the hole plug itself.
    let plug = intersect(&slab, &drill);
    let plug_vol = volume(&plug);
    println!("cylinder plug: {} faces, volume {plug_vol:.4}", plug.face_count());
    assert!(rel_err(plug_vol, std::f64::consts::PI * 0.25) < 0.015);
    assert_good_result(&plug);
    // Cut + intersect must reconstruct the original volume.
    assert!(rel_err(vol + plug_vol, 9.0) < 0.005);
}

// ---------------------------------------------------------------------------
// 3. Intersect two overlapping boxes (no coplanar faces by construction)
// ---------------------------------------------------------------------------

#[test]
fn intersect_overlapping_boxes() {
    let a = box_mesh(2.0, 2.0, 2.0);
    let b = box_mesh(1.5, 1.5, 1.5).translated(0.8, 0.4, 0.3);
    let result = intersect(&a, &b);

    // Overlap: x [0.05, 1] x y [-0.35, 1] x z [-0.45, 1]
    //   = 0.95 * 1.35 * 1.45 = 1.859625 m³.
    let want = 0.95 * 1.35 * 1.45;
    let vol = volume(&result);
    println!("box intersect: {} faces, volume {vol:.4} (want {want:.4})", result.face_count());
    assert!(rel_err(vol, want) < 0.02, "volume {vol} vs want {want}");
    assert_good_result(&result);
    let (lo, hi) = result.bbox().unwrap();
    assert!((lo[0] - 0.05).abs() < 1e-3, "overlap lo.x = {}", lo[0]);
    assert!((hi[0] - 1.0).abs() < 1e-3, "overlap hi.x = {}", hi[0]);
    assert!((lo[1] + 0.35).abs() < 1e-3, "overlap lo.y = {}", lo[1]);
    assert!((hi[2] - 1.0).abs() < 1e-3, "overlap hi.z = {}", hi[2]);

    // Union of the same pair: 8 + 3.375 - 1.859625 = 9.515375 m³.
    let u = union(&a, &b);
    let uvol = volume(&u);
    let uwant = 8.0 + 3.375 - want;
    println!("box union: {} faces, volume {uvol:.4} (want {uwant:.4})", u.face_count());
    assert!(rel_err(uvol, uwant) < 0.02, "union volume {uvol} vs want {uwant}");
    assert_good_result(&u);
}

// ---------------------------------------------------------------------------
// 4. Disjoint cutter: result equals the original
// ---------------------------------------------------------------------------

#[test]
fn cut_disjoint_is_identity() {
    let wall = box_mesh(4.0, 0.3, 3.0);
    let far = box_mesh(1.0, 1.0, 1.0).translated(10.0, 0.0, 0.0);
    let result = cut(&wall, &far);
    assert_eq!(result.face_count(), wall.face_count(), "disjoint cut must not split faces");
    assert!(rel_err(volume(&result), 3.6) < 1e-6);
    assert_good_result(&result);

    let none = intersect(&wall, &far);
    assert_eq!(none.face_count(), 0, "disjoint intersect must be empty");
    assert_eq!(none.vertex_count(), 0);
}

// ---------------------------------------------------------------------------
// 5. Cutter fully contains the target: cut is empty, intersect is target
// ---------------------------------------------------------------------------

#[test]
fn cut_fully_contained_is_empty() {
    let small = box_mesh(1.0, 1.0, 1.0);
    let big = box_mesh(3.0, 3.0, 3.0);
    let result = cut(&small, &big);
    assert_eq!(result.face_count(), 0, "contained cut must be empty");
    assert_eq!(result.vertex_count(), 0);
    assert_eq!(volume(&result), 0.0);

    let kept = intersect(&small, &big);
    assert!(rel_err(volume(&kept), 1.0) < 1e-6, "contained intersect keeps the target");
    assert_eq!(kept.face_count(), 12);
    assert_good_result(&kept);
}

// ---------------------------------------------------------------------------
// 6. Non-axis-aligned case: rotated cutter
// ---------------------------------------------------------------------------

#[test]
fn cut_rotated_cutter() {
    let wall = box_mesh(4.0, 0.3, 3.0);
    let cutter = box_mesh(1.0, 0.4, 2.2).rotated(0.0, 0.0, 30.0);
    let result = cut(&wall, &cutter);
    let plug = intersect(&wall, &cutter);

    // No analytic overlap volume for a rotated box: check the partition
    // identity cut + intersect = original, and that the plug is real.
    let vol = volume(&result);
    let plug_vol = volume(&plug);
    println!(
        "rotated cut: {} faces, cut vol {vol:.4}, plug vol {plug_vol:.4}, sum {:.4}",
        result.face_count(),
        vol + plug_vol
    );
    assert!(plug_vol > 0.2, "rotated cutter must actually overlap the wall");
    assert!(plug_vol < 0.66 + 0.05, "rotated overlap cannot exceed the axis-aligned one by much");
    assert!(rel_err(vol + plug_vol, 3.6) < 0.01, "cut + intersect must equal the wall");
    assert_good_result(&result);
    assert_good_result(&plug);
    assert!(!point_inside(&result, [0.0, 0.0, 0.0]), "rotated doorway centre must be empty");
}

// ---------------------------------------------------------------------------
// 7. Demo: wall with a real door + window opening, exported as GLB
// ---------------------------------------------------------------------------

#[test]
fn demo_wall_door_and_window_exports_valid_glb() {
    // Same geometry as examples/bool_opening.atello (Rust-level proof;
    // the .atello file itself is wired in by the coordinator later).
    let wall = box_mesh(4.0, 0.3, 3.0).translated(0.0, 0.0, 1.5);
    let door = box_mesh(1.0, 0.4, 2.2).translated(0.0, 0.0, 1.1);
    let window = box_mesh(1.2, 0.4, 1.0).translated(-1.3, 0.0, 1.9);
    let result = cut(&cut(&wall, &door), &window);

    // 3.6 - door 0.66 - window 0.36 = 2.58 m³. The door cutter's bottom
    // face is exactly flush with the wall's bottom (z = 0): the coplanar
    // case, which must not leave a spurious face or a hole.
    let vol = volume(&result);
    println!("demo wall: {} faces, volume {vol:.4} (want 2.58)", result.face_count());
    assert!(rel_err(vol, 2.58) < 0.02, "volume {vol} vs want 2.58");
    assert_good_result(&result);
    assert!(!point_inside(&result, [0.0, 0.0, 1.1]), "doorway must be open");
    assert!(!point_inside(&result, [-1.3, 0.0, 1.9]), "window must be open");
    assert!(point_inside(&result, [1.5, 0.0, 1.5]), "wall beside openings must be solid");
    assert!(point_inside(&result, [0.0, 0.0, 2.6]), "wall above door must be solid");

    let mut scene = Scene::new();
    scene.set(Part {
        name: "wall".to_string(),
        mesh: result,
        material: Material {
            name: "brick".to_string(),
            color: [0.6, 0.36, 0.25],
            metallic: 0.0,
            roughness: 0.95,
            ..Default::default()
        },
    });
    let dir = std::env::temp_dir().join("atello-csg");
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("bool_opening.glb");
    write_glb(&scene, &glb).expect("GLB export must succeed");
    let doc = gltf::Gltf::open(&glb).expect("exported GLB must parse as glTF 2.0");
    let meshes: Vec<_> = doc.meshes().collect();
    assert_eq!(meshes.len(), 1);
    let prim = meshes[0].primitives().next().unwrap();
    let reader = prim.reader(|_| Some(&doc.blob.as_ref().unwrap().as_slice()));
    let positions: Vec<[f32; 3]> = reader.read_positions().unwrap().collect();
    assert!(!positions.is_empty());
    assert!(reader.read_normals().is_some());
    assert!(reader.read_indices().is_some());
    println!("demo GLB ok: {} verts, {} bytes", positions.len(), std::fs::metadata(&glb).unwrap().len());
}

// ---------------------------------------------------------------------------
// 9. Regression: the v2 CSG `cut` non-determinism bug (Asset 2 shophouse).
// A 9x0.3x2.9 wall with 3 window cuts gave face counts 130-137 across
// runs (HashMap merge order) with holes in most runs. The same geometry
// must now give identical counts every time.
// ---------------------------------------------------------------------------

fn repro_wall_3_windows() -> Mesh {
    let wall = box_mesh(9.0, 0.3, 2.9).translated(0.0, -3.35, 13.75);
    let c1 = box_mesh(1.1, 0.4, 1.5).translated(-3.0, -3.35, 13.95);
    let c2 = box_mesh(1.1, 0.4, 1.5).translated(0.0, -3.35, 13.95);
    let c3 = box_mesh(1.1, 0.4, 1.5).translated(3.0, -3.35, 13.95);
    cut(&cut(&cut(&wall, &c1), &c2), &c3)
}

#[test]
fn cut_three_windows_deterministic() {
    // Analytic: 9*0.3*2.9 - 3*(1.1*0.3*1.5) = 6.345 m^3; the correct
    // triangulation is 136 faces / 160 verts (see the module docs).
    let mut counts = Vec::new();
    for i in 0..12 {
        let m = repro_wall_3_windows();
        let vol = volume(&m);
        println!("determinism run {i}: faces={} verts={} vol={vol:.4}", m.face_count(), m.vertex_count());
        assert_eq!(m.face_count(), 136, "run {i}: face count must be exactly 136");
        assert_eq!(m.vertex_count(), 160, "run {i}: vertex count must be exactly 160");
        assert!(rel_err(vol, 6.345) < 1e-6, "run {i}: volume {vol} vs want 6.345");
        counts.push((m.face_count(), m.vertex_count()));
    }
    assert!(counts.windows(2).all(|w| w[0] == w[1]), "face/vert counts varied across runs: {counts:?}");
}

/// Rasterized coverage check for one planar face of a CSG result: every
/// 0.05 m cell centre on the plane (excluding `openings`) must lie
/// inside some output triangle on that plane. A dropped triangle shows
/// up here as uncovered cells.
fn assert_face_covered(
    m: &Mesh,
    axis: usize,
    at: f32,
    lo: [f32; 2],
    hi: [f32; 2],
    openings: &[(f32, f32, f32, f32)],
) {
    // Output triangles lying in the plane, projected to 2D.
    let mut tris2: Vec<[[f64; 2]; 3]> = Vec::new();
    for t in m.indices.chunks_exact(3) {
        let ps = [
            m.positions[t[0] as usize],
            m.positions[t[1] as usize],
            m.positions[t[2] as usize],
        ];
        if ps.iter().all(|p| (p[axis] - at).abs() < 1e-3) {
            let proj = |p: [f32; 3]| -> [f64; 2] {
                let mut c = [0f64; 2];
                let mut k = 0;
                for i in 0..3 {
                    if i != axis {
                        c[k] = p[i] as f64;
                        k += 1;
                    }
                }
                c
            };
            tris2.push([proj(ps[0]), proj(ps[1]), proj(ps[2])]);
        }
    }
    assert!(!tris2.is_empty(), "no triangles on the checked plane");
    let inside_tri = |p: [f64; 2], t: &[[f64; 2]; 3]| -> bool {
        let d = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
            (a[0] - c[0]) * (b[1] - c[1]) - (b[0] - c[0]) * (a[1] - c[1])
        };
        let d0 = d(p, t[0], t[1]);
        let d1 = d(p, t[1], t[2]);
        let d2 = d(p, t[2], t[0]);
        let neg = d0 < -1e-9 || d1 < -1e-9 || d2 < -1e-9;
        let pos = d0 > 1e-9 || d1 > 1e-9 || d2 > 1e-9;
        !(neg && pos)
    };
    let step = 0.05f32;
    let mut uncovered = 0usize;
    let mut checked = 0usize;
    let mut x = lo[0] + step / 2.0;
    while x < hi[0] {
        let mut y = lo[1] + step / 2.0;
        while y < hi[1] {
            let in_opening =
                openings.iter().any(|&(x0, x1, y0, y1)| x > x0 && x < x1 && y > y0 && y < y1);
            if !in_opening {
                checked += 1;
                let p = [x as f64, y as f64];
                if !tris2.iter().any(|t| inside_tri(p, t)) {
                    uncovered += 1;
                }
            }
            y += step;
        }
        x += step;
    }
    println!("face coverage: checked={checked} uncovered={uncovered}");
    assert_eq!(uncovered, 0, "{uncovered} uncovered cells on the checked face");
}

#[test]
fn cut_three_windows_no_holes() {
    let m = repro_wall_3_windows();
    assert_good_result(&m);
    assert!(rel_err(volume(&m), 6.345) < 1e-6, "volume must be exactly 6.345");
    // The 3 window openings (x0, x1, z0, z1) on both wall faces.
    let openings = [
        (-3.55, -2.45, 13.2, 14.7),
        (-0.55, 0.55, 13.2, 14.7),
        (2.45, 3.55, 13.2, 14.7),
    ];
    // Front face (y = -3.5) and back face (y = -3.2), x in [-4.5, 4.5],
    // z in [12.3, 15.2]. Zero uncovered cells allowed.
    assert_face_covered(&m, 1, -3.5, [-4.5, 12.3], [4.5, 15.2], &openings);
    assert_face_covered(&m, 1, -3.2, [-4.5, 12.3], [4.5, 15.2], &openings);
    // The openings themselves are really open, and the wall between
    // them is really solid.
    assert!(!point_inside(&m, [-3.0, -3.35, 13.95]), "window 1 must be open");
    assert!(!point_inside(&m, [0.0, -3.35, 13.95]), "window 2 must be open");
    assert!(!point_inside(&m, [3.0, -3.35, 13.95]), "window 3 must be open");
    assert!(point_inside(&m, [-1.5, -3.35, 13.95]), "wall between windows must be solid");
    assert!(point_inside(&m, [0.0, -3.35, 15.0]), "wall above windows must be solid");
}

// ---------------------------------------------------------------------------
// 10. Chained cuts on a different wall (door + 2 windows, 3 chained cuts)
// ---------------------------------------------------------------------------

#[test]
fn cut_chained_door_and_windows() {
    // Wall 6x0.3x3 = 5.4 m^3; door 1x0.3x2.2 = 0.66; windows
    // 1.2x0.3x1.0 = 0.36 each. Want 5.4 - 0.66 - 0.36 - 0.36 = 4.02.
    let wall = box_mesh(6.0, 0.3, 3.0).translated(0.0, 0.0, 1.5);
    let door = box_mesh(1.0, 0.4, 2.2).translated(-2.0, 0.0, 1.1);
    let win1 = box_mesh(1.2, 0.4, 1.0).translated(0.0, 0.0, 1.9);
    let win2 = box_mesh(1.2, 0.4, 1.0).translated(2.0, 0.0, 1.9);
    let mut counts = Vec::new();
    for i in 0..10 {
        let m = cut(&cut(&cut(&wall, &door), &win1), &win2);
        let vol = volume(&m);
        println!("chained run {i}: faces={} vol={vol:.4} (want 4.02)", m.face_count());
        assert!(rel_err(vol, 4.02) < 1e-6, "run {i}: volume {vol} vs want 4.02");
        assert_good_result(&m);
        counts.push(m.face_count());
    }
    assert!(counts.windows(2).all(|w| w[0] == w[1]), "chained face counts varied: {counts:?}");
}

// ---------------------------------------------------------------------------
// 11. Coplanar shared face: union of two stacked boxes (v2 limit, fixed)
// ---------------------------------------------------------------------------

#[test]
fn union_stacked_boxes_coplanar() {
    // Two 2x2x1 boxes sharing the whole z=1 face. The shared patch is
    // interior to the union and must not appear in the output. The side
    // faces are split at z=1 by the plane set, so the correct output is
    // 20 faces (16 side + top 2 + bottom 2), volume 8, watertight.
    for i in 0..10 {
        let a = box_mesh(2.0, 2.0, 1.0).translated(0.0, 0.0, 0.5);
        let b = box_mesh(2.0, 2.0, 1.0).translated(0.0, 0.0, 1.5);
        let u = union(&a, &b);
        println!("stacked union run {i}: faces={} vol={:.4}", u.face_count(), volume(&u));
        assert_eq!(u.face_count(), 20, "run {i}: stacked union must be 20 faces");
        assert!(rel_err(volume(&u), 8.0) < 1e-6, "run {i}: volume must be 8");
        assert_good_result(&u);
    }
}

// ---------------------------------------------------------------------------
// 12. Coplanar shared face: intersect of two boxes sharing a top patch
// ---------------------------------------------------------------------------

#[test]
fn intersect_coplanar_top_patch() {
    // A = [-1,1]x[-1,1]x[0,1], B = [0,2]x[-1,1]x[0,1]: the overlap is
    // [0,1]x[-1,1]x[0,1] (vol 2, 12 faces). The top patch z=1 over the
    // overlap is a face of BOTH solids; both sides keep it, so it must
    // be triangulated along the same diagonal and deduplicated to one
    // copy — otherwise the output has a coincident duplicate and fails
    // the watertightness check.
    for i in 0..10 {
        let a = box_mesh(2.0, 2.0, 1.0).translated(0.0, 0.0, 0.5);
        let b = box_mesh(2.0, 2.0, 1.0).translated(1.0, 0.0, 0.5);
        let m = intersect(&a, &b);
        println!("coplanar intersect run {i}: faces={} vol={:.4}", m.face_count(), volume(&m));
        assert_eq!(m.face_count(), 12, "run {i}: coplanar intersect must be 12 faces");
        assert!(rel_err(volume(&m), 2.0) < 1e-6, "run {i}: volume must be 2");
        assert_good_result(&m);
    }
}

// ---------------------------------------------------------------------------
// 13. CSG preserves per-vertex colours (COLOR_0), incl. GLB round-trip
// ---------------------------------------------------------------------------

fn colored(mut m: Mesh, c: [f32; 3]) -> Mesh {
    let n = m.vertex_count();
    m.set_copy_colors(n, 1, &[c]);
    m
}

fn color_close(a: [f32; 3], b: [f32; 3]) -> bool {
    (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3 && (a[2] - b[2]).abs() < 1e-3
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[test]
fn cut_preserves_vertex_colours() {
    let red = [0.8, 0.2, 0.2];
    let blue = [0.2, 0.2, 0.8];
    let wall = colored(box_mesh(4.0, 0.3, 3.0), red);
    let door = colored(box_mesh(1.0, 0.4, 2.2), blue);
    let m = cut(&wall, &door);
    assert_eq!(m.colors.len(), m.vertex_count(), "one colour per vertex");
    // Only the two input colours may appear (no white leaks, no blends).
    let mut n_red = 0;
    let mut n_blue = 0;
    for &c in &m.colors {
        if color_close(c, red) {
            n_red += 1;
        } else if color_close(c, blue) {
            n_blue += 1;
        } else {
            panic!("unexpected colour {c:?} in CSG output");
        }
    }
    println!("cut colours: red={n_red} blue={n_blue}");
    assert!(n_red > 0 && n_blue > 0, "both colours must survive the cut");
    // Jamb faces come from the cutter (flipped for a cut, so their
    // outward normals point into the doorway void): they must be blue;
    // every other face must be red.
    let mut jamb_blue = 0;
    let mut jamb_total = 0;
    let mut wall_red = 0;
    let mut wall_total = 0;
    for (i, n) in m.normals.iter().enumerate() {
        let p = m.positions[i];
        let is_jamb = ((n[0] - 1.0).abs() < 1e-3 && (p[0] + 0.5).abs() < 1e-3)
            || ((n[0] + 1.0).abs() < 1e-3 && (p[0] - 0.5).abs() < 1e-3)
            || ((n[2] + 1.0).abs() < 1e-3 && (p[2] - 1.1).abs() < 1e-3)
            || ((n[2] - 1.0).abs() < 1e-3 && (p[2] + 1.1).abs() < 1e-3);
        if is_jamb {
            jamb_total += 1;
            if color_close(m.colors[i], blue) {
                jamb_blue += 1;
            }
        } else {
            wall_total += 1;
            if color_close(m.colors[i], red) {
                wall_red += 1;
            }
        }
    }
    println!("jamb verts: {jamb_blue}/{jamb_total} blue; wall verts: {wall_red}/{wall_total} red");
    assert!(jamb_total > 0 && jamb_blue == jamb_total, "jamb faces must keep the cutter colour");
    assert!(wall_total > 0 && wall_red == wall_total, "wall faces must keep the wall colour");

    // Two-colour wall: both colours survive a cut through it.
    let mut two = colored(box_mesh(2.0, 0.3, 3.0).translated(-1.0, 0.0, 0.0), red);
    two.append(&colored(box_mesh(2.0, 0.3, 3.0).translated(1.0, 0.0, 0.0), blue));
    let m2 = cut(&two, &door);
    assert_eq!(m2.colors.len(), m2.vertex_count());
    assert!(m2.colors.iter().any(|&c| color_close(c, red)), "red must survive");
    assert!(m2.colors.iter().any(|&c| color_close(c, blue)), "blue must survive");
    assert!(m2.colors.iter().all(|&c| color_close(c, red) || color_close(c, blue)));

    // Colourless input stays colourless.
    let plain = cut(&box_mesh(4.0, 0.3, 3.0), &box_mesh(1.0, 0.4, 2.2));
    assert!(plain.colors.is_empty(), "colourless input must stay colourless");

    // GLB round-trip: COLOR_0 is written (linear) and reads back with
    // the same per-vertex values as the mesh colours.
    let mesh_colors = m.colors.clone();
    let mut scene = Scene::new();
    scene.set(Part {
        name: "wall".to_string(),
        mesh: m,
        material: Material {
            name: "wall".to_string(),
            color: [1.0, 1.0, 1.0],
            metallic: 0.0,
            roughness: 0.95,
            ..Default::default()
        },
    });
    let dir = std::env::temp_dir().join("atello-csg");
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("cut_colours.glb");
    write_glb(&scene, &glb).expect("GLB export must succeed");
    let doc = gltf::Gltf::open(&glb).expect("exported GLB must parse as glTF 2.0");
    let prim = doc.meshes().next().unwrap().primitives().next().unwrap();
    let reader = prim.reader(|_| Some(&doc.blob.as_ref().unwrap().as_slice()));
    let colors: Vec<[f32; 3]> = reader.read_colors(0).unwrap().into_rgb_f32().collect();
    assert_eq!(colors.len(), mesh_colors.len(), "COLOR_0 must have one entry per vertex");
    for (i, (got, want)) in colors.iter().zip(mesh_colors.iter()).enumerate() {
        for ch in 0..3 {
            let want_lin = srgb_to_linear(want[ch]);
            assert!(
                (got[ch] - want_lin).abs() < 0.005,
                "COLOR_0[{i}][{ch}] = {} vs want linear {want_lin}",
                got[ch]
            );
        }
    }
    println!("GLB COLOR_0 round-trip ok: {} verts", colors.len());
}

#[test]
fn intersect_sphere_box() {
    let ball = sphere_mesh(1.0, 24);
    let boxm = box_mesh(1.5, 1.5, 1.5).translated(0.5, 0.0, 0.0);
    let result = intersect(&ball, &boxm);
    let vol = volume(&result);
    println!("sphere-box intersect: {} faces, volume {vol:.4}", result.face_count());
    // The overlap is a spherical cap region: smaller than both the box
    // (3.375) and the ball (4.189), and clearly non-empty.
    assert!(vol > 0.5 && vol < 3.375, "volume {vol} out of bounds");
    assert_good_result(&result);
}
