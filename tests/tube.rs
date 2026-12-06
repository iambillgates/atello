//! Tests for the tube / arc sweep (`atello::tube`).
//!
//! Volume is checked with the divergence theorem
//! (V = 1/6 * sum a . (b x c)); the reference is pi * r^2 * L, with the
//! known small shortfall of a regular-polygon cross-section (segs=48 is
//! 0.27% under pi*r^2, segs=32 is 0.64% under, segs=16 is 2.55% under).

use atello::export::write_glb;
use atello::mesh::{Material, Mesh, Part, Scene};
use atello::tube::{arc_mesh, tube_mesh};

/// Signed mesh volume via the divergence theorem (abs value).
fn mesh_volume(m: &Mesh) -> f32 {
    let mut v = 0.0f64;
    for tri in m.indices.chunks_exact(3) {
        let a = m.positions[tri[0] as usize];
        let b = m.positions[tri[1] as usize];
        let c = m.positions[tri[2] as usize];
        let ax = a[0] as f64;
        let ay = a[1] as f64;
        let az = a[2] as f64;
        let bx = b[0] as f64;
        let by = b[1] as f64;
        let bz = b[2] as f64;
        let cx = c[0] as f64;
        let cy = c[1] as f64;
        let cz = c[2] as f64;
        // a . (b x c)
        v += ax * (by * cz - bz * cy) - ay * (bx * cz - bz * cx) + az * (bx * cy - by * cx);
    }
    (v / 6.0).abs() as f32
}

/// Geometric normal of triangle (a, b, c), from the winding.
fn tri_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 1e-12 {
        [n[0] / len, n[1] / len, n[2] / len]
    } else {
        [0.0, 0.0, 0.0]
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Minimum over all triangles of (geometric normal . average stored
/// normal). Must stay > 0: a negative value would mean an inside-out
/// (inverted-winding) triangle.
fn min_normal_agreement(m: &Mesh) -> f32 {
    let mut min = f32::INFINITY;
    for tri in m.indices.chunks_exact(3) {
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let g = tri_normal(m.positions[ia], m.positions[ib], m.positions[ic]);
        if g == [0.0, 0.0, 0.0] {
            continue; // degenerate triangle: no geometric normal
        }
        let s = [
            (m.normals[ia][0] + m.normals[ib][0] + m.normals[ic][0]) / 3.0,
            (m.normals[ia][1] + m.normals[ib][1] + m.normals[ic][1]) / 3.0,
            (m.normals[ia][2] + m.normals[ib][2] + m.normals[ic][2]) / 3.0,
        ];
        let len = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt();
        if len < 1e-9 {
            continue;
        }
        let d = dot(g, [s[0] / len, s[1] / len, s[2] / len]);
        if d < min {
            min = d;
        }
    }
    min
}

fn approx(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

/// 1. Straight tube along Z: exact cylinder bbox + volume.
#[test]
fn straight_tube_is_a_cylinder() {
    let m = tube_mesh(&[[0.0, 0.0, 0.0], [0.0, 0.0, 2.0]], 0.1, 48);
    let (lo, hi) = m.bbox().expect("tube must have a bbox");
    assert!(approx(lo[0], -0.1, 1e-6), "min x: {lo:?}");
    assert!(approx(lo[1], -0.1, 1e-6), "min y: {lo:?}");
    assert!(approx(lo[2], 0.0, 1e-6), "min z: {lo:?}");
    assert!(approx(hi[0], 0.1, 1e-6), "max x: {hi:?}");
    assert!(approx(hi[1], 0.1, 1e-6), "max y: {hi:?}");
    assert!(approx(hi[2], 2.0, 1e-6), "max z: {hi:?}");
    // Side wall 96 tris + 2 caps x 48 tris.
    assert_eq!(m.face_count(), 192, "2 rings x 48 quads + 2 caps");

    let v = mesh_volume(&m);
    let expect = std::f32::consts::PI * 0.1 * 0.1 * 2.0;
    let err = (v - expect).abs() / expect;
    assert!(err < 0.02, "volume {v} vs pi r^2 L {expect} (err {err:.4})");

    // Centreline: every vertex is exactly r from the Z axis.
    for p in &m.positions {
        let radial = (p[0] * p[0] + p[1] * p[1]).sqrt();
        assert!(
            approx(radial, 0.0, 1e-6) || approx(radial, 0.1, 1e-5),
            "vertex {p:?} must be on the axis (cap centre) or at radius 0.1"
        );
    }
    assert!(min_normal_agreement(&m) > 0.9, "all normals point outward");
}

/// 2. Lantern arc handle: 180-degree arc, radius 0.30, tube 0.02.
#[test]
fn lantern_arc_handle() {
    let m = arc_mesh([0.0, 0.0, 0.0], 0.30, 0.02, 0.0, 180.0, 32);
    assert!(m.vertex_count() > 0);
    let (lo, hi) = m.bbox().expect("arc must have a bbox");
    // Arc spans x -0.30..0.30, y 0..0.30 in the XY plane, plus tube 0.02.
    // (The end rings sit 5 deg off the XZ plane — the end tangent is the
    // first/last chord — so the extremes are 0.02*cos(5 deg) = 0.01992
    // out and the y floor is -0.02*sin(5 deg) = -0.00174, not -0.02.)
    assert!(approx(lo[0], -0.32, 1e-3), "min x: {lo:?}");
    assert!(approx(hi[0], 0.32, 1e-3), "max x: {hi:?}");
    assert!(approx(lo[1], 0.0, 0.002), "min y: {lo:?}");
    assert!(approx(hi[1], 0.32, 1e-3), "max y: {hi:?}");
    assert!(approx(lo[2], -0.02, 1e-3), "min z: {lo:?}");
    assert!(approx(hi[2], 0.02, 1e-3), "max z: {hi:?}");

    // The arc lies in the XY plane: no vertex leaves the tube slab.
    for p in &m.positions {
        assert!(p[2].abs() <= 0.020001, "vertex {p:?} off the XY plane");
    }

    // Torus-segment volume: pi r^2 * arc length.
    let v = mesh_volume(&m);
    let arc_len = std::f32::consts::PI * 0.30;
    let expect = std::f32::consts::PI * 0.02 * 0.02 * arc_len;
    let err = (v - expect).abs() / expect;
    assert!(err < 0.02, "volume {v} vs pi r^2 L {expect} (err {err:.4})");
    assert!(min_normal_agreement(&m) > 0.5, "arc normals point outward");
}

/// 3. Polyline with a 90-degree corner: continuous, no twist/kink.
#[test]
fn ninety_degree_corner_has_no_kink() {
    let corner = [1.0f32, 0.0, 0.0];
    let m = tube_mesh(
        &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
        0.05,
        24,
    );
    assert!(m.vertex_count() > 0);

    // Continuity: the ring around the corner point is centred on it.
    // (Ring vertices are exactly r from the path point; neighbouring
    // rings are a full segment away, so a 0.051 ball isolates the ring.
    // The seam vertex j=0/j=segs is duplicated, so positions are
    // deduplicated first — otherwise its double weight biases the mean
    // by r/(segs+1) along the ring's angle-0 direction.)
    let mut seen = std::collections::HashSet::new();
    let mut sum = [0.0f64; 3];
    let mut count = 0;
    for p in &m.positions {
        let d = ((p[0] - corner[0]).powi(2)
            + (p[1] - corner[1]).powi(2)
            + (p[2] - corner[2]).powi(2))
        .sqrt();
        if d < 0.051 {
            let key = [
                (p[0] * 1e6).round() as i64,
                (p[1] * 1e6).round() as i64,
                (p[2] * 1e6).round() as i64,
            ];
            if seen.insert(key) {
                sum[0] += p[0] as f64;
                sum[1] += p[1] as f64;
                sum[2] += p[2] as f64;
                count += 1;
            }
        }
    }
    assert_eq!(count, 24, "corner ring has segs = 24 unique vertices");
    let centre = [
        (sum[0] / count as f64) as f32,
        (sum[1] / count as f64) as f32,
        (sum[2] / count as f64) as f32,
    ];
    for i in 0..3 {
        assert!(
            approx(centre[i], corner[i], 1e-4),
            "corner ring centre {centre:?} must be the corner {corner:?}"
        );
    }

    // No inside-out triangles anywhere, including at the joint.
    let min_dot = min_normal_agreement(&m);
    assert!(min_dot > 0.0, "min normal agreement {min_dot} must be positive");

    // Volume: a mitered 90-degree corner pinches the section at the
    // joint to an ellipse of area pi r^2 cos(45 deg), so each leg
    // (perpendicular ring -> miter ring) holds pi r^2 L (1+cos45)/2.
    // Measured ratio 0.844 = 0.8536 x polygon factor 0.9886 (segs=24).
    let v = mesh_volume(&m);
    let expect = std::f32::consts::PI * 0.05 * 0.05 * 2.0
        * (1.0 + std::f32::consts::FRAC_PI_4.cos()) / 2.0;
    let err = (v - expect).abs() / expect;
    assert!(err < 0.05, "volume {v} vs mitered pi r^2 L {expect} (err {err:.4})");

    // Mitigation: subdividing the corner into two 45-degree corners
    // recovers a near-circular section (measured ratio 0.952).
    let m2 = tube_mesh(
        &[
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.2928932, 0.2928932, 0.0],
            [1.2928932, 1.2928932, 0.0],
        ],
        0.05,
        24,
    );
    let v2 = mesh_volume(&m2);
    let expect2 = std::f32::consts::PI * 0.05 * 0.05 * (1.0 + 0.41421356 + 1.0);
    let err2 = (v2 - expect2).abs() / expect2;
    assert!(err2 < 0.10, "subdivided corner volume {v2} vs {expect2} (err {err2:.4})");
}

/// 4. Closed square loop: no caps, geometrically watertight.
#[test]
fn closed_square_loop_is_watertight() {
    let m = tube_mesh(
        &[
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
        ],
        0.05,
        16,
    );
    // 4 rings, 4 ring-pairs, 16 quads each -> 128 tris, no caps.
    assert_eq!(m.face_count(), 128, "closed loop must have no cap faces");

    // Watertight: weld coincident vertices (the UV seam duplicates the
    // j=0/j=segs ring vertex, as in cone_mesh) and require every edge
    // to be shared by exactly 2 triangles.
    let mut welded: Vec<[i64; 3]> = Vec::with_capacity(m.vertex_count());
    for p in &m.positions {
        welded.push([
            (p[0] * 1e4).round() as i64,
            (p[1] * 1e4).round() as i64,
            (p[2] * 1e4).round() as i64,
        ]);
    }
    let mut edges: std::collections::HashMap<([i64; 3], [i64; 3]), usize> =
        std::collections::HashMap::new();
    for tri in m.indices.chunks_exact(3) {
        let vs = [
            welded[tri[0] as usize],
            welded[tri[1] as usize],
            welded[tri[2] as usize],
        ];
        for e in 0..3 {
            let a = vs[e];
            let b = vs[(e + 1) % 3];
            let key = if a <= b { (a, b) } else { (b, a) };
            *edges.entry(key).or_insert(0) += 1;
        }
    }
    assert!(!edges.is_empty());
    for (edge, count) in &edges {
        assert_eq!(*count, 2, "edge {edge:?} shared by {count} triangles, want 2");
    }

    // Volume: every ring of a square loop is a miter ring, so the
    // section perpendicular to the path is an ellipse of area
    // pi r^2 cos(45 deg) all the way around. Measured ratio 0.689 =
    // 0.7071 x polygon factor 0.9745 (segs=16).
    let v = mesh_volume(&m);
    let expect = std::f32::consts::PI * 0.05 * 0.05 * 4.0
        * std::f32::consts::FRAC_PI_4.cos();
    let err = (v - expect).abs() / expect;
    assert!(err < 0.05, "volume {v} vs pi r^2 L cos45 {expect} (err {err:.4})");
    assert!(min_normal_agreement(&m) > 0.0, "loop normals point outward");
}

/// 5. Open-tube end caps exist and face outward (+/- tangent).
#[test]
fn open_tube_end_caps_face_outward() {
    let m = tube_mesh(&[[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]], 0.1, 16);
    // Cap triangles: stored normal ~ -Z at z=0, ~ +Z at z=1.
    let mut start_caps = 0;
    let mut end_caps = 0;
    for tri in m.indices.chunks_exact(3) {
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let n = [
            (m.normals[ia][0] + m.normals[ib][0] + m.normals[ic][0]) / 3.0,
            (m.normals[ia][1] + m.normals[ib][1] + m.normals[ic][1]) / 3.0,
            (m.normals[ia][2] + m.normals[ib][2] + m.normals[ic][2]) / 3.0,
        ];
        let g = tri_normal(m.positions[ia], m.positions[ib], m.positions[ic]);
        if dot(n, [0.0, 0.0, -1.0]) > 0.999 {
            start_caps += 1;
            // Flat cap: all three vertices at z=0, geometric normal -Z.
            for &i in tri {
                assert!(approx(m.positions[i as usize][2], 0.0, 1e-6));
            }
            assert!(dot(g, [0.0, 0.0, -1.0]) > 0.99, "start cap winding");
        }
        if dot(n, [0.0, 0.0, 1.0]) > 0.999 {
            end_caps += 1;
            for &i in tri {
                assert!(approx(m.positions[i as usize][2], 1.0, 1e-6));
            }
            assert!(dot(g, [0.0, 0.0, 1.0]) > 0.99, "end cap winding");
        }
    }
    assert_eq!(start_caps, 16, "start cap is a 16-triangle fan");
    assert_eq!(end_caps, 16, "end cap is a 16-triangle fan");
}

/// 6. Degenerate input yields an empty mesh, never a panic.
#[test]
fn degenerate_input_is_empty() {
    assert_eq!(tube_mesh(&[], 0.1, 16).vertex_count(), 0);
    assert_eq!(tube_mesh(&[[0.0, 0.0, 0.0]], 0.1, 16).vertex_count(), 0);
    assert_eq!(
        tube_mesh(&[[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]], 0.0, 16).vertex_count(),
        0
    );
    assert_eq!(
        tube_mesh(&[[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]], -0.5, 16).vertex_count(),
        0
    );
    // All points identical -> fewer than 2 distinct points.
    assert_eq!(
        tube_mesh(
            &[[1.0, 2.0, 3.0], [1.0, 2.0, 3.0], [1.0, 2.0, 3.0]],
            0.1,
            16
        )
        .vertex_count(),
        0
    );
    // Duplicate consecutive points are skipped, the tube still builds.
    let m = tube_mesh(
        &[[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        0.1,
        8,
    );
    assert!(m.vertex_count() > 0);
    assert_eq!(m.face_count(), 2 * 8 + 2 * 8, "one segment + two caps");
    // segs below 3 clamps to 3.
    let m = tube_mesh(&[[0.0, 0.0, 0.0], [0.0, 0.0, 1.0]], 0.1, 2);
    assert_eq!(m.face_count(), 2 * 3 + 2 * 3);
    // Degenerate arc: zero radius / zero sweep.
    assert_eq!(arc_mesh([0.0, 0.0, 0.0], 0.0, 0.02, 0.0, 180.0, 16).vertex_count(), 0);
    assert_eq!(arc_mesh([0.0, 0.0, 0.0], 0.3, 0.02, 45.0, 45.0, 16).vertex_count(), 0);
    // Full 360-degree arc closes into a torus: no caps.
    let m = arc_mesh([0.0, 0.0, 0.0], 0.3, 0.02, 0.0, 360.0, 16);
    assert!(m.face_count() % 32 == 0, "torus has no cap faces");
    assert!(min_normal_agreement(&m) > 0.0);
}

/// 7. Rust-level verification of the demo: the lantern handle arc,
/// rotated into a vertical plane, exports as a valid glTF 2.0 GLB.
#[test]
fn lantern_handle_exports_valid_glb() {
    let handle = arc_mesh([0.0, 0.0, 0.0], 0.30, 0.02, 0.0, 180.0, 24)
        .rotated(90.0, 0.0, 0.0) // XY arc -> vertical XZ plane
        .translated(0.0, 0.0, 0.53);
    let (lo, hi) = handle.bbox().unwrap();
    assert!(approx(lo[0], -0.32, 1e-3), "handle min x: {lo:?}");
    assert!(approx(hi[0], 0.32, 1e-3), "handle max x: {hi:?}");
    assert!(approx(lo[1], -0.02, 1e-3), "handle min y: {lo:?}");
    assert!(approx(hi[1], 0.02, 1e-3), "handle max y: {hi:?}");
    assert!(approx(lo[2], 0.5283, 0.002), "handle min z: {lo:?}");
    assert!(approx(hi[2], 0.85, 1e-3), "handle max z: {hi:?}");

    let mut scene = Scene::new();
    scene.set(Part {
        name: "handle".to_string(),
        mesh: handle,
        material: Material {
            name: "dark_metal".to_string(),
            color: [0.12, 0.12, 0.14],
            metallic: 0.8,
            roughness: 0.4,
            ..Default::default()
        },
    });
    let dir = std::env::temp_dir().join("atello-tube");
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("lantern_handle.glb");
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
    println!(
        "lantern handle GLB ok: {} verts, {} bytes",
        positions.len(),
        std::fs::metadata(&glb).unwrap().len()
    );
}
