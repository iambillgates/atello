//! Tests for `atello::holes::extrude_mesh_holes`: extrude with holes.
//!
//! The wall used throughout is a 4 x 3 profile extruded 0.2 thick
//! (a 4 m wide, 3 m tall, 0.2 m thick wall slab).

use atello::export::write_glb;
use atello::geom::extrude_mesh;
use atello::holes::extrude_mesh_holes;
use atello::mesh::{Material, Mesh, Part, Scene};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn wall_outer() -> Vec<(f32, f32)> {
    vec![(0.0, 0.0), (4.0, 0.0), (4.0, 3.0), (0.0, 3.0)]
}

/// Door hole: 1 wide x 2.2 high, centred on the bottom edge (a real door:
/// its bottom edge lies on the wall's bottom edge).
fn door_hole() -> Vec<(f32, f32)> {
    vec![(1.5, 0.0), (2.5, 0.0), (2.5, 2.2), (1.5, 2.2)]
}

fn window_left() -> Vec<(f32, f32)> {
    vec![(0.6, 1.2), (1.1, 1.2), (1.1, 2.2), (0.6, 2.2)]
}

fn window_right() -> Vec<(f32, f32)> {
    vec![(2.9, 1.2), (3.4, 1.2), (3.4, 2.2), (2.9, 2.2)]
}

// ---------------------------------------------------------------------------
// Mesh helpers
// ---------------------------------------------------------------------------

/// Signed volume (divergence theorem). Positive for a closed mesh with
/// outward-facing triangles.
fn signed_volume(mesh: &Mesh) -> f64 {
    let mut v = 0.0f64;
    for tri in mesh.indices.chunks_exact(3) {
        let a = mesh.positions[tri[0] as usize];
        let b = mesh.positions[tri[1] as usize];
        let c = mesh.positions[tri[2] as usize];
        let cx = b[1] as f64 * c[2] as f64 - b[2] as f64 * c[1] as f64;
        let cy = b[2] as f64 * c[0] as f64 - b[0] as f64 * c[2] as f64;
        let cz = b[0] as f64 * c[1] as f64 - b[1] as f64 * c[0] as f64;
        v += (a[0] as f64 * cx + a[1] as f64 * cy + a[2] as f64 * cz) / 6.0;
    }
    v
}

/// Quantised position key (1e-4 m grid) for edge counting.
fn qkey(p: [f32; 3]) -> (i64, i64, i64) {
    (
        (p[0] * 1e4).round() as i64,
        (p[1] * 1e4).round() as i64,
        (p[2] * 1e4).round() as i64,
    )
}

/// Edges (as unordered quantised position pairs) that are NOT shared by
/// exactly two triangles. Empty == watertight.
fn non_manifold_edges(mesh: &Mesh) -> Vec<((i64, i64, i64), (i64, i64, i64))> {
    let mut counts: HashMap<((i64, i64, i64), (i64, i64, i64)), usize> = HashMap::new();
    for tri in mesh.indices.chunks_exact(3) {
        let vs = [
            mesh.positions[tri[0] as usize],
            mesh.positions[tri[1] as usize],
            mesh.positions[tri[2] as usize],
        ];
        for e in 0..3 {
            let a = qkey(vs[e]);
            let b = qkey(vs[(e + 1) % 3]);
            let edge = if a <= b { (a, b) } else { (b, a) };
            *counts.entry(edge).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(_, c)| *c != 2)
        .map(|(e, _)| e)
        .collect()
}

fn assert_watertight(mesh: &Mesh) {
    let bad = non_manifold_edges(mesh);
    assert!(
        bad.is_empty(),
        "mesh is not watertight: {} edges shared by != 2 triangles, e.g. {:?}",
        bad.len(),
        bad.iter().take(5).collect::<Vec<_>>()
    );
}

/// 2D point-in-triangle (inclusive of edges).
fn point_in_triangle_2d(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let d = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)| {
        (p0.0 - p2.0) * (p1.1 - p2.1) - (p1.0 - p2.0) * (p0.1 - p2.1)
    };
    let d0 = d(p, a, b);
    let d1 = d(p, b, c);
    let d2 = d(p, c, a);
    let has_neg = d0 < -1e-9 || d1 < -1e-9 || d2 < -1e-9;
    let has_pos = d0 > 1e-9 || d1 > 1e-9 || d2 > 1e-9;
    !(has_neg && has_pos)
}

/// Is the 2D point covered by any top/bottom cap triangle at z = `z`?
fn cap_covers(mesh: &Mesh, pt: (f32, f32), z: f32) -> bool {
    for tri in mesh.indices.chunks_exact(3) {
        let n = mesh.normals[tri[0] as usize];
        if (n[2].abs() - 1.0).abs() > 1e-6 {
            continue;
        }
        let a = mesh.positions[tri[0] as usize];
        let b = mesh.positions[tri[1] as usize];
        let c = mesh.positions[tri[2] as usize];
        if (a[2] - z).abs() > 1e-4 || (b[2] - z).abs() > 1e-4 || (c[2] - z).abs() > 1e-4 {
            continue;
        }
        if point_in_triangle_2d(pt, (a[0], a[1]), (b[0], b[1]), (c[0], c[1])) {
            return true;
        }
    }
    false
}

/// Normals of all triangles whose three vertices lie on the plane
/// `axis == value` (an axis-aligned wall plane).
fn wall_normals_on_plane(mesh: &Mesh, axis: usize, value: f32) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for tri in mesh.indices.chunks_exact(3) {
        let ps = [
            mesh.positions[tri[0] as usize],
            mesh.positions[tri[1] as usize],
            mesh.positions[tri[2] as usize],
        ];
        if ps.iter().all(|p| (p[axis] - value).abs() < 1e-4) {
            out.push(mesh.normals[tri[0] as usize]);
        }
    }
    out
}

/// Normals of all triangles whose three vertices lie on the segment a -> b.
fn wall_normals_on_segment(mesh: &Mesh, a: (f32, f32), b: (f32, f32)) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    let ab = (b.0 - a.0, b.1 - a.1);
    let len = (ab.0 * ab.0 + ab.1 * ab.1).sqrt();
    for tri in mesh.indices.chunks_exact(3) {
        let ps = [
            mesh.positions[tri[0] as usize],
            mesh.positions[tri[1] as usize],
            mesh.positions[tri[2] as usize],
        ];
        let on = ps.iter().all(|p| {
            let cross = (ab.0 * (p[1] - a.1) - ab.1 * (p[0] - a.0)).abs() / len;
            cross < 1e-4
                && p[0] >= a.0.min(b.0) - 1e-4
                && p[0] <= a.0.max(b.0) + 1e-4
                && p[1] >= a.1.min(b.1) - 1e-4
                && p[1] <= a.1.max(b.1) + 1e-4
        });
        if on {
            out.push(mesh.normals[tri[0] as usize]);
        }
    }
    out
}

/// Total area of triangles whose three vertices lie on the plane
/// `axis == value`.
fn plane_area(mesh: &Mesh, axis: usize, value: f32) -> f64 {
    let mut area = 0.0f64;
    for tri in mesh.indices.chunks_exact(3) {
        let ps = [
            mesh.positions[tri[0] as usize],
            mesh.positions[tri[1] as usize],
            mesh.positions[tri[2] as usize],
        ];
        if !ps.iter().all(|p| (p[axis] - value).abs() < 1e-4) {
            continue;
        }
        let (a, b, c) = (ps[0], ps[1], ps[2]);
        let ux = b[0] - a[0];
        let uy = b[1] - a[1];
        let uz = b[2] - a[2];
        let vx = c[0] - a[0];
        let vy = c[1] - a[1];
        let vz = c[2] - a[2];
        let cx = uy * vz - uz * vy;
        let cy = uz * vx - ux * vz;
        let cz = ux * vy - uy * vx;
        area += ((cx * cx + cy * cy + cz * cz) as f64).sqrt() / 2.0;
    }
    area
}

// ---------------------------------------------------------------------------
// Required test cases
// ---------------------------------------------------------------------------

/// 1. Wall with one rectangular door hole (bottom edge on the wall's bottom
/// edge): the hole stays open on both caps, jambs + header are walled with
/// inward normals, no wall under the door, and the mesh is watertight.
#[test]
fn door_hole_is_open_walled_and_watertight() {
    let mesh = extrude_mesh_holes(&wall_outer(), &[door_hole()], 0.0, 0.2);
    assert!(mesh.face_count() > 0, "door wall must have faces");
    // The hole is open on both caps: its centre is not covered.
    assert!(
        !cap_covers(&mesh, (2.0, 1.1), 0.2),
        "door centre must not be covered by the top cap"
    );
    assert!(
        !cap_covers(&mesh, (2.0, 1.1), 0.0),
        "door centre must not be covered by the bottom cap"
    );
    // The wall itself is still covered.
    assert!(cap_covers(&mesh, (0.5, 1.5), 0.2));
    assert!(cap_covers(&mesh, (3.5, 2.5), 0.2));
    // Door jambs + header exist, with normals pointing INTO the doorway.
    let jamb_l = wall_normals_on_plane(&mesh, 0, 1.5);
    assert!(!jamb_l.is_empty(), "left door jamb wall must exist");
    assert!(
        jamb_l
            .iter()
            .all(|n| (n[0] - 1.0).abs() < 1e-6 && n[1].abs() < 1e-6),
        "left jamb normals must point +x (into the doorway), got {jamb_l:?}"
    );
    let jamb_r = wall_normals_on_plane(&mesh, 0, 2.5);
    assert!(!jamb_r.is_empty(), "right door jamb wall must exist");
    assert!(
        jamb_r.iter().all(|n| (n[0] + 1.0).abs() < 1e-6),
        "right jamb normals must point -x (into the doorway), got {jamb_r:?}"
    );
    let header = wall_normals_on_plane(&mesh, 1, 2.2);
    assert!(!header.is_empty(), "door header wall must exist");
    assert!(
        header.iter().all(|n| (n[1] + 1.0).abs() < 1e-6),
        "header normals must point -y (into the doorway), got {header:?}"
    );
    // No wall under the door: the bottom face is only the two 1.5 m runs
    // either side of the doorway (area 2 * 1.5 * 0.2 = 0.6).
    let bottom = plane_area(&mesh, 1, 0.0);
    assert!(
        (bottom - 0.6).abs() < 1e-4,
        "bottom face area {bottom} != 0.6 (a wall under the door would add 0.2)"
    );
    assert_watertight(&mesh);
    // Volume: (12 - 2.2) * 0.2 = 1.96.
    let v = signed_volume(&mesh);
    assert!(
        (v - 1.96).abs() < 0.02 * 1.96,
        "door wall volume {v} != 1.96"
    );
    println!(
        "door wall: {} faces, volume {:.4}, watertight",
        mesh.face_count(),
        v
    );
}

/// 2. Wall with two window holes: both open, both walled, watertight.
#[test]
fn two_window_holes_are_open_walled_and_watertight() {
    let mesh = extrude_mesh_holes(&wall_outer(), &[window_left(), window_right()], 0.0, 0.2);
    assert!(!cap_covers(&mesh, (0.85, 1.7), 0.2), "left window must be open");
    assert!(!cap_covers(&mesh, (3.15, 1.7), 0.2), "right window must be open");
    assert!(
        cap_covers(&mesh, (2.0, 1.5), 0.2),
        "solid wall between the windows must be covered"
    );
    // Window jambs, normals pointing INTO each opening.
    for (x, want) in [(0.6, 1.0f32), (1.1, -1.0), (2.9, 1.0), (3.4, -1.0)] {
        let ns = wall_normals_on_plane(&mesh, 0, x);
        assert!(!ns.is_empty(), "window jamb at x={x} must exist");
        assert!(
            ns.iter().all(|n| (n[0] - want).abs() < 1e-6),
            "jamb at x={x} normals must point {want}x, got {ns:?}"
        );
    }
    assert_watertight(&mesh);
    // Volume: (12 - 2 * 0.5) * 0.2 = 2.2.
    let v = signed_volume(&mesh);
    assert!((v - 2.2).abs() < 0.02 * 2.2, "two-window volume {v} != 2.2");
    println!(
        "two-window wall: {} faces, volume {:.4}, watertight",
        mesh.face_count(),
        v
    );
}

/// 3. No holes: output is identical to `geom::extrude_mesh`.
#[test]
fn no_holes_matches_plain_extrude() {
    let outer = wall_outer();
    let plain = extrude_mesh(&outer, 0.0, 0.2);
    let holed = extrude_mesh_holes(&outer, &[], 0.0, 0.2);
    assert_eq!(holed.face_count(), plain.face_count());
    assert_eq!(holed.vertex_count(), plain.vertex_count());
    assert_eq!(holed.positions, plain.positions);
    assert_eq!(holed.normals, plain.normals);
    assert_eq!(holed.indices, plain.indices);
}

/// 4. A triangular hole: works, correct walls, watertight.
#[test]
fn triangular_hole_works() {
    let tri = vec![(1.5, 1.0), (2.5, 1.0), (2.0, 2.0)];
    let mesh = extrude_mesh_holes(&wall_outer(), &[tri], 0.0, 0.2);
    assert!(!cap_covers(&mesh, (2.0, 1.33), 0.2), "triangle centre must be open");
    assert!(cap_covers(&mesh, (0.5, 1.5), 0.2));
    // Slanted wall: edge (2.0, 2.0) -> (2.5, 1.0), normal into the triangle
    // is (-0.894, -0.447, 0).
    let ns = wall_normals_on_segment(&mesh, (2.0, 2.0), (2.5, 1.0));
    assert!(!ns.is_empty(), "slanted triangle wall must exist");
    assert!(
        ns.iter()
            .all(|n| (n[0] + 0.8944).abs() < 1e-3 && (n[1] + 0.4472).abs() < 1e-3),
        "slanted wall normals must point into the triangle, got {ns:?}"
    );
    assert_watertight(&mesh);
    // Volume: (12 - 0.5) * 0.2 = 2.3 (triangle area 1*1/2).
    let v = signed_volume(&mesh);
    assert!((v - 2.3).abs() < 0.02 * 2.3, "triangular-hole volume {v} != 2.3");
    println!(
        "triangular-hole wall: {} faces, volume {:.4}, watertight",
        mesh.face_count(),
        v
    );
}

/// 5. Volume sanity: demo wall (door + two windows) == solid wall minus
/// the hole prisms, within 2%.
#[test]
fn volume_matches_solid_minus_hole_prisms() {
    let mesh = extrude_mesh_holes(
        &wall_outer(),
        &[door_hole(), window_left(), window_right()],
        0.0,
        0.2,
    );
    // Solid 4*3*0.2 = 2.4; door 1*2.2*0.2 = 0.44; windows 2*(0.5*1.0*0.2) = 0.2.
    let expected = 2.4 - 0.44 - 0.2; // 1.76
    let v = signed_volume(&mesh);
    assert!(
        (v - expected).abs() < 0.02 * expected,
        "demo wall volume {v} != {expected} (within 2%)"
    );
    assert_watertight(&mesh);
    assert!(!cap_covers(&mesh, (2.0, 1.1), 0.2));
    assert!(!cap_covers(&mesh, (0.85, 1.7), 0.2));
    assert!(!cap_covers(&mesh, (3.15, 1.7), 0.2));
    println!(
        "demo wall: {} faces, volume {:.4} (expected {:.4}), watertight",
        mesh.face_count(),
        v,
        expected
    );
}

// ---------------------------------------------------------------------------
// Extra coverage: winding, degenerate input, GLB export of the demo wall.
// ---------------------------------------------------------------------------

/// Hole winding must not matter: the same hole given CW and CCW produces
/// the same face count and the same volume.
#[test]
fn hole_winding_does_not_matter() {
    let ccw = vec![(0.6, 1.2), (1.1, 1.2), (1.1, 2.2), (0.6, 2.2)];
    let mut cw = ccw.clone();
    cw.reverse();
    let a = extrude_mesh_holes(&wall_outer(), &[ccw], 0.0, 0.2);
    let b = extrude_mesh_holes(&wall_outer(), &[cw], 0.0, 0.2);
    assert_eq!(a.face_count(), b.face_count());
    assert!((signed_volume(&a) - signed_volume(&b)).abs() < 1e-4);
    assert_watertight(&a);
    assert_watertight(&b);
}

/// Degenerate input is dropped, never a panic, and a valid hole still works
/// alongside an invalid one.
#[test]
fn invalid_holes_are_dropped_without_panicking() {
    let outer = wall_outer();
    let plain = extrude_mesh(&outer, 0.0, 0.2);
    let one = extrude_mesh_holes(&outer, &[window_left()], 0.0, 0.2);
    // Hole completely outside.
    let outside = vec![(5.0, 5.0), (6.0, 5.0), (6.0, 6.0), (5.0, 6.0)];
    let m = extrude_mesh_holes(&outer, &[outside.clone()], 0.0, 0.2);
    assert_eq!(m.face_count(), plain.face_count(), "outside hole must be dropped");
    // Hole partly outside (crosses the boundary).
    let partly = vec![(3.5, 2.5), (4.5, 2.5), (4.5, 3.5), (3.5, 3.5)];
    let m = extrude_mesh_holes(&outer, &[partly], 0.0, 0.2);
    assert_eq!(
        m.face_count(),
        plain.face_count(),
        "partly-outside hole must be dropped"
    );
    // Degenerate holes: 2 points, and 3 collinear points (zero area).
    let two_points = vec![(1.0, 1.0), (2.0, 1.0)];
    let m = extrude_mesh_holes(&outer, &[two_points], 0.0, 0.2);
    assert_eq!(m.face_count(), plain.face_count(), "2-point hole must be dropped");
    let collinear = vec![(1.0, 1.0), (2.0, 1.0), (3.0, 1.0)];
    let m = extrude_mesh_holes(&outer, &[collinear], 0.0, 0.2);
    assert_eq!(
        m.face_count(),
        plain.face_count(),
        "zero-area hole must be dropped"
    );
    // Overlapping holes: the second is dropped, the first is kept.
    let m = extrude_mesh_holes(&outer, &[window_left(), window_left()], 0.0, 0.2);
    assert_eq!(
        m.face_count(),
        one.face_count(),
        "overlapping hole must be dropped"
    );
    assert_watertight(&m);
    // Single-point touch with the boundary (not a notch run) is dropped.
    let touch = vec![(2.0, 3.0), (2.5, 2.5), (1.5, 2.5)];
    let m = extrude_mesh_holes(&outer, &[touch], 0.0, 0.2);
    assert_eq!(
        m.face_count(),
        plain.face_count(),
        "single-point touch must be dropped"
    );
    assert_watertight(&m);
    // A valid hole plus an invalid one: the valid one still works.
    let m = extrude_mesh_holes(&outer, &[window_left(), outside], 0.0, 0.2);
    assert_eq!(m.face_count(), one.face_count());
    assert!(!cap_covers(&m, (0.85, 1.7), 0.2));
    assert_watertight(&m);
}

/// The demo wall from examples/extrude_holes.atello, built at the Rust
/// level, exports as a valid glTF 2.0 GLB.
#[test]
fn demo_wall_exports_valid_glb() {
    let mesh = extrude_mesh_holes(
        &wall_outer(),
        &[door_hole(), window_left(), window_right()],
        0.0,
        0.2,
    );
    assert_watertight(&mesh);
    let mut scene = Scene::new();
    scene.set(Part {
        name: "wall".to_string(),
        mesh,
        material: Material {
            name: "wall_plaster".to_string(),
            color: [0.93, 0.88, 0.78],
            metallic: 0.0,
            roughness: 0.9,
            ..Default::default()
        },
    });
    let dir = std::env::temp_dir().join("atello-holes");
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("extrude_holes_wall.glb");
    write_glb(&scene, &glb).expect("GLB export must succeed");
    let doc = gltf::Gltf::open(&glb).expect("exported GLB must parse as glTF 2.0");
    assert_eq!(doc.as_json().asset.version, "2.0");
    let meshes: Vec<_> = doc.meshes().collect();
    assert_eq!(meshes.len(), 1, "GLB must contain 1 mesh");
    let prim = meshes[0].primitives().next().unwrap();
    let reader = prim.reader(|_| Some(&doc.blob.as_ref().unwrap().as_slice()));
    let positions: Vec<[f32; 3]> = reader.read_positions().unwrap().collect();
    assert!(!positions.is_empty(), "mesh must have positions");
    assert!(reader.read_normals().is_some(), "mesh must have normals");
    assert!(reader.read_indices().is_some(), "mesh must have indices");
    println!(
        "demo wall GLB ok: {} verts, {} faces, {} bytes",
        scene.total_vertices(),
        scene.total_faces(),
        std::fs::metadata(&glb).unwrap().len()
    );
}

// ---------------------------------------------------------------------------
// P1-3 regression tests (2026-12-06): extrude2d holes= tested in anger.
// Two cases were broken and are fixed in src/holes.rs (each test says
// what it used to do):
//  - a self-intersecting hole with non-zero signed area was silently kept
//    (its signed area, not its true void area, is what the triangulation
//    reproduces); such holes are now detected by validation and dropped.
//  - a notch run spanning more than one outer edge (corner door,
//    full-width door) was dropped; the run may now wrap around corners.
// ---------------------------------------------------------------------------

/// Shoelace area of a 2D polygon (f64).
fn poly_area(poly: &[(f32, f32)]) -> f64 {
    let mut a = 0.0f64;
    for i in 0..poly.len() {
        let (x0, y0) = poly[i];
        let (x1, y1) = poly[(i + 1) % poly.len()];
        a += x0 as f64 * y1 as f64 - x1 as f64 * y0 as f64;
    }
    a.abs() / 2.0
}

/// The 4x3 wall with no holes (the "dropped" comparison mesh).
fn plain_wall() -> Mesh {
    extrude_mesh(&wall_outer(), 0.0, 0.2)
}

/// Arch-top window: rectangle 1.0 x 1.0 (x 1.5..2.5, y 1.0..2.0) with a
/// semicircular top (r=0.5, 8 segments). Exact volume against the polygon's
/// own area, watertight, crown open.
#[test]
fn arch_top_window_volume_and_watertight() {
    let mut arch: Vec<(f32, f32)> = vec![(1.5, 1.0), (2.5, 1.0), (2.5, 2.0)];
    for i in 1..8 {
        let a = std::f32::consts::PI * (i as f32) / 8.0;
        arch.push((2.0 + 0.5 * a.cos(), 2.0 + 0.5 * a.sin()));
    }
    arch.push((1.5, 2.0));
    let mesh = extrude_mesh_holes(&wall_outer(), &[arch.clone()], 0.0, 0.2);
    assert!(!cap_covers(&mesh, (2.0, 1.5), 0.2), "arch centre must be open");
    assert!(!cap_covers(&mesh, (2.0, 2.3), 0.2), "arch crown must be open");
    assert!(cap_covers(&mesh, (0.5, 1.5), 0.2));
    assert_watertight(&mesh);
    let expected = (12.0 - poly_area(&arch)) * 0.2;
    let v = signed_volume(&mesh);
    assert!(
        (v - expected).abs() < 1e-3,
        "arch window volume {v:.4} != {expected:.4}"
    );
    println!(
        "arch window: {} faces, volume {:.4}, watertight",
        mesh.face_count(),
        v
    );
}

/// Circular hole, 32-gon, r=0.5, centre (2.0, 1.5). Exact volume against
/// the polygon's own area; the 32-gon is within 1% of the true circle.
#[test]
fn circular_hole_32_gon() {
    let mut circ = Vec::new();
    for i in 0..32 {
        let a = 2.0 * std::f32::consts::PI * (i as f32) / 32.0;
        circ.push((2.0 + 0.5 * a.cos(), 1.5 + 0.5 * a.sin()));
    }
    let mesh = extrude_mesh_holes(&wall_outer(), &[circ.clone()], 0.0, 0.2);
    assert!(!cap_covers(&mesh, (2.0, 1.5), 0.2), "circle centre must be open");
    assert_watertight(&mesh);
    let expected = (12.0 - poly_area(&circ)) * 0.2;
    let v = signed_volume(&mesh);
    assert!(
        (v - expected).abs() < 1e-3,
        "circular hole volume {v:.4} != {expected:.4}"
    );
    let true_circle = std::f64::consts::PI * 0.25;
    assert!(
        (poly_area(&circ) - true_circle).abs() < 0.01 * true_circle,
        "32-gon area {} must approximate the true circle {}",
        poly_area(&circ),
        true_circle
    );
    println!(
        "circular hole: {} faces, volume {:.4}, watertight",
        mesh.face_count(),
        v
    );
}

/// A hole touching the boundary in two separate places is dropped, cleanly:
/// the mesh is exactly the plain wall (same face count, solid volume,
/// watertight). Covers the full-height slot (two runs), the two-point
/// touch, and a notch run plus a separate touch elsewhere.
#[test]
fn hole_touching_boundary_twice_is_dropped_cleanly() {
    let plain = plain_wall();
    // Full-height slot: touches the bottom edge AND the top edge.
    let slot = vec![(1.5, 0.0), (2.0, 0.0), (2.0, 3.0), (1.5, 3.0)];
    let m = extrude_mesh_holes(&wall_outer(), &[slot], 0.0, 0.2);
    assert_eq!(
        m.face_count(),
        plain.face_count(),
        "full-height slot must be dropped"
    );
    assert!((signed_volume(&m) - 2.4).abs() < 1e-4);
    assert_watertight(&m);
    // Touches the bottom edge at two separate POINTS (interior V between).
    let two_pt = vec![
        (1.0, 0.0),
        (1.5, 0.5),
        (2.0, 0.0),
        (2.0, 1.0),
        (1.0, 1.0),
    ];
    let m = extrude_mesh_holes(&wall_outer(), &[two_pt], 0.0, 0.2);
    assert_eq!(
        m.face_count(),
        plain.face_count(),
        "two-point touch must be dropped"
    );
    assert!((signed_volume(&m) - 2.4).abs() < 1e-4);
    assert_watertight(&m);
    // A door run plus a vertex touching the TOP edge is also dropped.
    let door_peak = vec![
        (1.5, 0.0),
        (2.5, 0.0),
        (2.5, 2.2),
        (2.0, 3.0),
        (1.5, 2.2),
    ];
    let m = extrude_mesh_holes(&wall_outer(), &[door_peak], 0.0, 0.2);
    assert_eq!(
        m.face_count(),
        plain.face_count(),
        "door + top touch must be dropped"
    );
    assert!((signed_volume(&m) - 2.4).abs() < 1e-4);
    assert_watertight(&m);
    println!("boundary-touch drops: all clean, plain wall ({} faces)", plain.face_count());
}

/// FIXED 2026-12-06 (was dropped): a door at the end of a wall shares its
/// bottom run (outer edge 0) and its side run (outer edge 3) — one
/// contiguous run in the hole, on two consecutive outer edges.
#[test]
fn corner_door_notch_is_merged() {
    let corner = vec![(0.0, 0.0), (1.0, 0.0), (1.0, 2.2), (0.0, 2.2)];
    let mesh = extrude_mesh_holes(&wall_outer(), &[corner], 0.0, 0.2);
    assert!(!cap_covers(&mesh, (0.5, 1.1), 0.2), "corner doorway must be open");
    assert!(cap_covers(&mesh, (2.0, 1.5), 0.2));
    // No wall under the door along the bottom edge: the y=0 wall runs only
    // x=1..4 (3 m x 0.2 thick = 0.6).
    let bottom = plane_area(&mesh, 1, 0.0);
    assert!(
        (bottom - 0.6).abs() < 1e-4,
        "bottom face area {bottom} != 0.6 (a wall under the door would add 0.2)"
    );
    assert_watertight(&mesh);
    let v = signed_volume(&mesh);
    assert!((v - 1.96).abs() < 1e-3, "corner door volume {v} != 1.96");
    println!(
        "corner door: {} faces, volume {:.4}, watertight",
        mesh.face_count(),
        v
    );
}

/// FIXED 2026-12-06 (was dropped): a doorway as wide as the wall shares
/// three outer edges (left, bottom, right) and its detour is a single
/// edge. The result is just the lintel strip: a plain 4x1 box.
#[test]
fn full_width_door_leaves_only_lintel() {
    let full = vec![(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (0.0, 2.0)];
    let mesh = extrude_mesh_holes(&wall_outer(), &[full], 0.0, 0.2);
    assert!(!cap_covers(&mesh, (2.0, 1.0), 0.2), "doorway must be open");
    assert!(cap_covers(&mesh, (2.0, 2.5), 0.2), "lintel must be covered");
    assert_watertight(&mesh);
    let v = signed_volume(&mesh);
    assert!((v - 0.8).abs() < 1e-3, "full-width door volume {v} != 0.8");
    assert_eq!(mesh.face_count(), 12, "lintel strip is a plain box");
    println!(
        "full-width door: {} faces, volume {:.4}, watertight",
        mesh.face_count(),
        v
    );
}

/// A notch at the TOP-left corner (shares the top edge and the left edge).
#[test]
fn top_corner_notch_is_merged() {
    let top_corner = vec![(0.0, 3.0), (1.0, 3.0), (1.0, 2.0), (0.0, 2.0)];
    let mesh = extrude_mesh_holes(&wall_outer(), &[top_corner], 0.0, 0.2);
    assert!(
        !cap_covers(&mesh, (0.5, 2.5), 0.2),
        "top corner notch must be open"
    );
    assert!(cap_covers(&mesh, (2.0, 1.5), 0.2));
    assert_watertight(&mesh);
    let v = signed_volume(&mesh);
    assert!((v - 2.2).abs() < 1e-3, "top corner notch volume {v} != 2.2");
    println!(
        "top corner notch: {} faces, volume {:.4}, watertight",
        mesh.face_count(),
        v
    );
}

/// Two corner doors plus a window between them (the window does not
/// overlap either door). All three openings are cut.
#[test]
fn two_corner_doors_and_window() {
    let corner_l = vec![(0.0, 0.0), (1.0, 0.0), (1.0, 2.2), (0.0, 2.2)];
    let corner_r = vec![(3.0, 0.0), (4.0, 0.0), (4.0, 2.2), (3.0, 2.2)];
    let win = vec![(1.8, 1.2), (2.4, 1.2), (2.4, 2.2), (1.8, 2.2)];
    let mesh = extrude_mesh_holes(&wall_outer(), &[corner_l, corner_r, win], 0.0, 0.2);
    assert!(!cap_covers(&mesh, (0.5, 1.1), 0.2), "left doorway must be open");
    assert!(!cap_covers(&mesh, (3.5, 1.1), 0.2), "right doorway must be open");
    assert!(!cap_covers(&mesh, (2.1, 1.7), 0.2), "window must be open");
    assert_watertight(&mesh);
    // (12 - 2.2 - 2.2 - 0.6) * 0.2 = 1.40.
    let v = signed_volume(&mesh);
    assert!((v - 1.40).abs() < 1e-3, "two corner doors + window volume {v} != 1.40");
    println!(
        "two corner doors + window: {} faces, volume {:.4}, watertight",
        mesh.face_count(),
        v
    );
}

/// FIXED 2026-12-06 (was silently KEPT with the wrong shape): a bowtie
/// with non-zero signed area (-0.9 = big lobe 3.375 minus small lobe
/// 0.375). The cap area check passed because the triangulation reproduces
/// the signed area, while the small lobe was covered with cap. Such holes
/// are now detected by validation and dropped.
#[test]
fn nonzero_area_bowtie_is_dropped_cleanly() {
    let bowtie = vec![(0.5, 0.5), (3.5, 2.8), (3.5, 0.5), (0.5, 2.2)];
    let plain = plain_wall();
    let m = extrude_mesh_holes(&wall_outer(), &[bowtie.clone()], 0.0, 0.2);
    assert_eq!(
        m.face_count(),
        plain.face_count(),
        "bowtie must be dropped"
    );
    assert!((signed_volume(&m) - 2.4).abs() < 1e-4);
    assert_watertight(&m);
    // Both lobes are solid wall again once the bowtie is dropped.
    assert!(cap_covers(&m, (3.0, 1.5), 0.2), "big lobe must be solid");
    assert!(cap_covers(&m, (0.7, 1.3), 0.2), "small lobe must be solid");
    // A valid hole alongside the bowtie still works.
    let one = extrude_mesh_holes(&wall_outer(), &[window_left()], 0.0, 0.2);
    let m = extrude_mesh_holes(&wall_outer(), &[bowtie, window_left()], 0.0, 0.2);
    assert_eq!(m.face_count(), one.face_count());
    assert!((signed_volume(&m) - 2.3).abs() < 1e-3);
    assert!(!cap_covers(&m, (0.85, 1.7), 0.2), "window must be open");
    assert_watertight(&m);
    println!("bowtie: dropped cleanly, valid window alongside still cut");
}

/// A bowtie whose lobes share a single pinch vertex (2, 1.5), with unequal
/// lobe areas (signed area 0.25), so the area check alone would not catch
/// it either. Dropped by the same validation.
#[test]
fn pinch_point_bowtie_is_dropped() {
    let pinch = vec![
        (1.0, 1.0),
        (3.0, 2.0),
        (3.0, 1.0),
        (2.0, 1.5),
        (1.0, 2.5),
    ];
    let plain = plain_wall();
    let m = extrude_mesh_holes(&wall_outer(), &[pinch], 0.0, 0.2);
    assert_eq!(
        m.face_count(),
        plain.face_count(),
        "pinch bowtie must be dropped"
    );
    assert!((signed_volume(&m) - 2.4).abs() < 1e-4);
    assert_watertight(&m);
    println!("pinch bowtie: dropped cleanly");
}

/// Behaviour change 2026-12-06: a zero-width spike (the boundary doubles
/// back along itself) used to be kept — the old code happened to
/// triangulate it with the exact volume. It is a self-touching polygon, so
/// it is now dropped like every other self-intersecting hole; the drop is
/// clean and the wall stays solid.
#[test]
fn spiked_hole_is_dropped() {
    let spike = vec![(1.0, 1.0), (3.0, 1.0), (2.0, 1.0), (2.0, 2.0), (1.0, 2.0)];
    let plain = plain_wall();
    let m = extrude_mesh_holes(&wall_outer(), &[spike], 0.0, 0.2);
    assert_eq!(
        m.face_count(),
        plain.face_count(),
        "spiked hole must be dropped"
    );
    assert!((signed_volume(&m) - 2.4).abs() < 1e-4);
    assert_watertight(&m);
    println!("spiked hole: dropped cleanly (was kept before 2026-12-06)");
}

/// Holes very close to each other (0.05 m, then 0.01 m apart) and a hole
/// 0.01 m from the boundary: all kept, exact volumes, watertight.
#[test]
fn holes_close_to_each_other_and_to_the_edge() {
    let w1 = vec![(0.6, 1.2), (1.1, 1.2), (1.1, 2.2), (0.6, 2.2)];
    let w2 = vec![(1.15, 1.2), (1.65, 1.2), (1.65, 2.2), (1.15, 2.2)];
    let m = extrude_mesh_holes(&wall_outer(), &[w1.clone(), w2], 0.0, 0.2);
    assert_watertight(&m);
    assert!(
        (signed_volume(&m) - 2.2).abs() < 1e-3,
        "holes 0.05 apart: volume {} != 2.2",
        signed_volume(&m)
    );
    let w3 = vec![(1.11, 1.2), (1.61, 1.2), (1.61, 2.2), (1.11, 2.2)];
    let m = extrude_mesh_holes(&wall_outer(), &[w1.clone(), w3], 0.0, 0.2);
    assert_watertight(&m);
    assert!(
        (signed_volume(&m) - 2.2).abs() < 1e-3,
        "holes 0.01 apart: volume {} != 2.2",
        signed_volume(&m)
    );
    let near = vec![(0.01, 1.2), (0.51, 1.2), (0.51, 2.2), (0.01, 2.2)];
    let m = extrude_mesh_holes(&wall_outer(), &[near.clone()], 0.0, 0.2);
    assert_watertight(&m);
    assert!(
        (signed_volume(&m) - 2.3).abs() < 1e-3,
        "hole 0.01 from edge: volume {} != 2.3",
        signed_volume(&m)
    );
    let w4 = vec![(1.15, 1.2), (1.65, 1.2), (1.65, 2.2), (1.15, 2.2)];
    let m = extrude_mesh_holes(&wall_outer(), &[near, w4], 0.0, 0.2);
    assert_watertight(&m);
    assert!(
        (signed_volume(&m) - 2.2).abs() < 1e-3,
        "hole 0.01 from edge + hole: volume {} != 2.2",
        signed_volume(&m)
    );
    println!("close holes / close to edge: all exact, watertight");
}

/// L-shaped outer, hole 0.2 m from the reflex vertex (2, 2).
#[test]
fn concave_outer_hole_near_reflex_vertex() {
    let l_outer = vec![(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (2.0, 2.0), (2.0, 4.0), (0.0, 4.0)];
    let near_reflex = vec![(1.2, 1.2), (1.8, 1.2), (1.8, 1.8), (1.2, 1.8)];
    let m = extrude_mesh_holes(&l_outer, &[near_reflex], 0.0, 0.2);
    assert!(!cap_covers(&m, (1.5, 1.5), 0.2), "hole near reflex must be open");
    assert_watertight(&m);
    let v = signed_volume(&m);
    assert!((v - 2.328).abs() < 1e-3, "L hole near reflex volume {v} != 2.328");
    println!(
        "L hole near reflex: {} faces, volume {:.4}, watertight",
        m.face_count(),
        v
    );
}

/// U-shaped outer with a hole in each arm and one in the base.
#[test]
fn u_shaped_outer_with_holes_in_each_part() {
    let u_outer = vec![
        (0.0, 0.0),
        (4.0, 0.0),
        (4.0, 4.0),
        (3.0, 4.0),
        (3.0, 1.0),
        (1.0, 1.0),
        (1.0, 4.0),
        (0.0, 4.0),
    ];
    let h_left = vec![(0.25, 2.0), (0.75, 2.0), (0.75, 3.0), (0.25, 3.0)];
    let h_right = vec![(3.25, 2.0), (3.75, 2.0), (3.75, 3.0), (3.25, 3.0)];
    let h_base = vec![(1.5, 0.25), (2.5, 0.25), (2.5, 0.75), (1.5, 0.75)];
    let m = extrude_mesh_holes(&u_outer, &[h_left, h_right, h_base], 0.0, 0.2);
    assert!(!cap_covers(&m, (0.5, 2.5), 0.2), "left arm hole must be open");
    assert!(!cap_covers(&m, (3.5, 2.5), 0.2), "right arm hole must be open");
    assert!(!cap_covers(&m, (2.0, 0.5), 0.2), "base hole must be open");
    assert_watertight(&m);
    // U area 10, holes 0.5 x 3 -> (10 - 1.5) * 0.2 = 1.7.
    let v = signed_volume(&m);
    assert!((v - 1.7).abs() < 1e-3, "U-shape volume {v} != 1.7");
    println!(
        "U-shape 3 holes: {} faces, volume {:.4}, watertight",
        m.face_count(),
        v
    );
}

/// Spiral corridor outer (14 vertices, 1 m wide corridor), hole in the
/// innermost strip — the deeply-concave bridge case.
#[test]
fn spiral_corridor_outer_hole() {
    let spiral = vec![
        (0.0, 0.0),
        (6.0, 0.0),
        (6.0, 6.0),
        (0.0, 6.0),
        (0.0, 5.0),
        (5.0, 5.0),
        (5.0, 4.0),
        (1.0, 4.0),
        (1.0, 3.0),
        (5.0, 3.0),
        (5.0, 2.0),
        (1.0, 2.0),
        (1.0, 1.0),
        (0.0, 1.0),
    ];
    let inner = vec![(2.5, 1.3), (3.5, 1.3), (3.5, 1.7), (2.5, 1.7)];
    let m = extrude_mesh_holes(&spiral, &[inner], 0.0, 0.2);
    assert!(!cap_covers(&m, (3.0, 1.5), 0.2), "spiral inner hole must be open");
    assert_watertight(&m);
    // Spiral area 24, hole 0.4 -> (24 - 0.4) * 0.2 = 4.72.
    assert!((poly_area(&spiral) - 24.0).abs() < 1e-3);
    let v = signed_volume(&m);
    assert!((v - 4.72).abs() < 1e-3, "spiral volume {v} != 4.72");
    println!(
        "spiral inner hole: {} faces, volume {:.4}, watertight",
        m.face_count(),
        v
    );
}

/// 5-pointed star outer, hole at the centre.
#[test]
fn star_shaped_outer_centre_hole() {
    let mut star = Vec::new();
    for i in 0..10 {
        let r = if i % 2 == 0 { 2.0 } else { 0.8 };
        let a = std::f32::consts::PI * (i as f32) / 5.0 - std::f32::consts::FRAC_PI_2;
        star.push((2.0 + r * a.cos(), 2.0 + r * a.sin()));
    }
    let centre = vec![(1.8, 1.8), (2.2, 1.8), (2.2, 2.2), (1.8, 2.2)];
    let m = extrude_mesh_holes(&star, &[centre], 0.0, 0.2);
    assert!(!cap_covers(&m, (2.0, 2.0), 0.2), "star centre hole must be open");
    assert_watertight(&m);
    let expected = (poly_area(&star) - 0.16) * 0.2;
    let v = signed_volume(&m);
    assert!(
        (v - expected).abs() < 1e-3,
        "star volume {v:.4} != {expected:.4}"
    );
    println!(
        "star centre hole: {} faces, volume {:.4}, watertight",
        m.face_count(),
        v
    );
}

/// Determinism: each case evaluated 5 times gives identical positions,
/// normals and indices (not just the same face count).
#[test]
fn determinism_five_runs_identical() {
    let cases: Vec<(&str, Vec<(f32, f32)>, Vec<Vec<(f32, f32)>>, f64)> = vec![
        (
            "demo",
            wall_outer(),
            vec![door_hole(), window_left(), window_right()],
            1.76,
        ),
        (
            "u-shape",
            vec![
                (0.0, 0.0),
                (4.0, 0.0),
                (4.0, 4.0),
                (3.0, 4.0),
                (3.0, 1.0),
                (1.0, 1.0),
                (1.0, 4.0),
                (0.0, 4.0),
            ],
            vec![
                vec![(0.25, 2.0), (0.75, 2.0), (0.75, 3.0), (0.25, 3.0)],
                vec![(3.25, 2.0), (3.75, 2.0), (3.75, 3.0), (3.25, 3.0)],
            ],
            1.8,
        ),
        (
            "corner door",
            wall_outer(),
            vec![vec![(0.0, 0.0), (1.0, 0.0), (1.0, 2.2), (0.0, 2.2)]],
            1.96,
        ),
    ];
    for (name, outer, holes, expected) in cases {
        let first = extrude_mesh_holes(&outer, &holes, 0.0, 0.2);
        let mut same = true;
        for _ in 0..4 {
            let m = extrude_mesh_holes(&outer, &holes, 0.0, 0.2);
            if m.positions != first.positions
                || m.normals != first.normals
                || m.indices != first.indices
            {
                same = false;
            }
        }
        let v = signed_volume(&first);
        println!(
            "determinism {name}: 5 runs identical={} faces={} vol={:.4} expected={:.4}",
            same,
            first.face_count(),
            v,
            expected
        );
        assert!(same, "{name} must be deterministic across 5 runs");
        assert!((v - expected).abs() < 1e-3, "{name} volume {v} != {expected}");
        assert_watertight(&first);
    }
}
