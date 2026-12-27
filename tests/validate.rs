use atello::bevel::{bevel, feature_edges};
use atello::csg::{cut, intersect, union};
use atello::geom::{box_mesh, cyl_mesh, sphere_mesh};
use atello::validate::{validate, IssueKind::*, Location, ValidationReport, MAX_EXAMPLES};
use atello::Mesh;
use glam::{Mat4, Vec3};
use proptest::prelude::*;
use std::time::{Duration, Instant};

fn cube() -> Mesh {
    box_mesh(2., 2., 2.)
}

fn healthy(m: &Mesh) -> ValidationReport {
    let r = validate(m);
    assert!(
        r.valid && r.complete && r.watertight && r.manifold_edges && r.manifold_vertices,
        "{r:#?}"
    );
    assert!(r.normals_valid && r.indices_valid && r.positions_finite && r.orientation_checked);
    assert_eq!(
        r.checked_triangles,
        m.face_count() * m.instances.len().max(1)
    );
    assert!(r.issues.is_empty());
    assert_eq!(r.self_intersections, 0);
    r
}

fn inverted(mut m: Mesh) -> Mesh {
    for tri in m.indices.as_chunks_mut::<3>().0 {
        tri.swap(1, 2);
    }
    for n in &mut m.normals {
        *n = n.map(|x| -x);
    }
    m
}

#[test]
fn seam_vertices_and_scale_invariant_metrics() {
    for scale in [1e-8_f32, 1., 1e8] {
        let mut m = box_mesh(scale, 2. * scale, 3. * scale);
        for (i, uv) in m.uvs.iter_mut().enumerate() {
            *uv = [i as f32, 0.];
        }
        let r = healthy(&m);
        assert_eq!(
            (r.welded_vertices, r.edges, r.euler_characteristic, r.shells),
            (8, 18, 2, 1)
        );
        assert!((r.surface_area / f64::from(scale).powi(2) - 22.).abs() < 1e-5);
        assert!((r.signed_volume / f64::from(scale).powi(3) - 6.).abs() < 1e-5);
        assert!((r.tolerances.weld / r.tolerances.scale - 5e-7).abs() < 1e-18);
        healthy(&cyl_mesh(scale, 2. * scale, 48));
    }
    healthy(&cube().translated(1e5, -1e5, 5e5));
}

#[test]
fn bevel_and_csg_solids_including_through_hole() {
    let m = cube();
    for steps in [1, 4] {
        healthy(&bevel(&m, &feature_edges(&m).unwrap(), 0.1, steps).unwrap());
    }
    let b = m.translated(1., 0.25, 0.5);
    healthy(&union(&m, &b));
    healthy(&intersect(&m, &b));
    let bored = cut(&m, &cyl_mesh(0.5, 3., 12));
    assert_eq!(healthy(&bored).euler_characteristic, 0);
    let frame = cut(&box_mesh(4., 4., 2.), &box_mesh(2., 2., 4.));
    let r = healthy(&frame);
    assert_eq!((r.shells, r.euler_characteristic), (1, 0));
    assert!((r.signed_volume - 24.).abs() < 1e-5);
    assert!((r.surface_area - 72.).abs() < 1e-5);
}

#[test]
fn cavity_and_inverted_shells_are_distinguished() {
    let outer = box_mesh(4., 4., 4.);
    let r = healthy(&cut(&outer, &cube()));
    assert_eq!((r.shells, r.euler_characteristic), (2, 4));
    assert!((r.signed_volume - 56.).abs() < 1e-5);
    let mut wrong = outer.clone();
    wrong.append(&cube());
    assert_eq!(validate(&wrong).issue_count(InvertedCavity), 1);
    let mut mixed = outer;
    mixed.append(&inverted(cube()).translated(5., 0., 0.));
    let r = validate(&mixed);
    assert!(r.signed_volume > 0. && !r.valid);
    assert_eq!(r.issue_count(NegativeVolume), 1);
}

#[test]
fn open_boundary() {
    let mut m = cube();
    m.indices.truncate(m.indices.len() - 3);
    let r = validate(&m);
    assert!(!r.valid && !r.watertight && !r.manifold_edges && !r.manifold_vertices);
    assert!(!r.orientation_checked);
    assert_eq!(r.issue_count(BoundaryEdge), 3);
    assert_eq!(r.issue_count(NonManifoldVertex), 3);
}

#[test]
fn local_flip_is_not_spurious_coplanar_overlap() {
    let mut m = cube();
    m.indices.swap(0, 1);
    let r = validate(&m);
    assert!(!r.valid && !r.watertight && !r.normals_valid);
    assert!(r.manifold_edges && r.manifold_vertices);
    assert_eq!(r.issue_count(InconsistentWinding), 3);
    assert_eq!(r.issue_count(NormalAgainstWinding), 3);
    assert_eq!(r.self_intersections, 0);
}

#[test]
fn negative_volume_despite_consistent_normals() {
    let r = validate(&inverted(cube()));
    assert!(!r.valid && r.watertight && r.normals_valid);
    assert!((r.signed_volume + 8.).abs() < 1e-10);
    assert_eq!(r.issue_count(NegativeVolume), 1);
}

#[test]
fn degenerate_repeated_and_collinear() {
    let mut m = cube();
    m.indices.extend([0, 1, 0]);
    m.push_tri([0., 0., 0.], [1., 0., 0.], [2., 0., 0.], [0., 1., 0.]);
    let r = validate(&m);
    assert!(!r.valid && !r.complete);
    assert_eq!(r.issue_count(DegenerateTriangle), 2);
    assert_eq!(r.checked_triangles, 12);
}

#[test]
fn corner_normals_length_direction_and_buffer() {
    let mut m = cube();
    m.normals[0] = [-1., 0., 0.];
    let r = validate(&m);
    assert!(!r.valid && !r.normals_valid && r.watertight);
    assert!(r.issue_count(NormalAgainstWinding) > 0);
    m.normals[0] = [2., 0., 0.];
    assert_eq!(validate(&m).issue_count(NonUnitNormal), 1);
    m.normals[0] = [f32::INFINITY, 0., 0.];
    assert_eq!(validate(&m).issue_count(NonFiniteNormal), 1);
    m.normals.clear();
    assert_eq!(validate(&m).issue_count(NormalCountMismatch), 1);
}

#[test]
fn invalid_indices_positions_and_truncated_buffers_are_safe() {
    assert_eq!(validate(&Mesh::new()).issue_count(EmptyMesh), 1);
    let mut m = cube();
    m.indices[0] = u32::MAX;
    m.indices.push(1);
    let r = validate(&m);
    assert!(!r.valid && !r.complete && !r.indices_valid);
    assert_eq!(r.issue_count(IndexOutOfRange), 1);
    assert_eq!(r.issue_count(TrailingIndices), 1);
    assert_eq!(r.checked_triangles, 11);
    let mut m = cube();
    m.positions[1][0] = f32::NAN;
    let r = validate(&m);
    assert!(!r.positions_finite && !r.complete && !r.valid);
    assert_eq!(r.issue_count(NonFinitePosition), 1);
    assert!(r.surface_area.is_finite() && r.signed_volume.is_finite());
    let json = serde_json::to_string(&r).unwrap();
    assert!(json.contains("non_finite_position") && !json.contains("null"));
    m.positions.clear();
    let r = validate(&m);
    assert_eq!(r.issue_count(IndexOutOfRange), m.indices.len());
    assert!(r.issues.iter().all(|i| i.examples.len() <= MAX_EXAMPLES));
}

fn pair(x: f32, y: f32, z: f32) -> Mesh {
    let mut m = cube();
    m.append(&cube().translated(x, y, z));
    m
}

#[test]
fn disjoint_shells_and_point_or_edge_contacts() {
    let r = healthy(&pair(3., 0., 0.));
    assert_eq!((r.shells, r.euler_characteristic), (2, 4));
    assert!((r.signed_volume - 16.).abs() < 1e-10);
    let r = validate(&pair(2., 2., 2.));
    assert!(r.watertight && r.manifold_edges && !r.manifold_vertices && !r.valid);
    assert_eq!(r.issue_count(NonManifoldVertex), 1);
    assert_eq!(r.shells, 2);
    let r = validate(&pair(2., 2., 0.));
    assert!(!r.valid && !r.manifold_edges && !r.manifold_vertices);
    assert_eq!(r.issue_count(NonManifoldEdge), 1);
}

#[test]
fn two_interpenetrating_boxes_and_face_contacts() {
    for m in [pair(1., 0.3, 0.25), pair(1., 0., 0.), pair(2., 0., 0.)] {
        let r = validate(&m);
        assert!(!r.valid && r.self_intersections > 0);
        let issue = r
            .issues
            .iter()
            .find(|i| i.kind == SelfIntersection)
            .unwrap();
        assert_eq!(issue.count, r.self_intersections);
        assert!(issue.examples.len() <= MAX_EXAMPLES);
        assert!(matches!(issue.examples[0], Location::Pair([a,b]) if a < 12 && b>=12));
    }
}

#[test]
fn illegal_overlap_even_with_shared_vertices() {
    let o = [0., 0., 0.];
    let x = [2., 0., 0.];
    let y = [0., 2., 0.];
    let n = [0., 0., 1.];
    for (a, b, c) in [
        (o, x, y),                                  // coincident
        (o, x, [0.1, 0.1, 0.]),                     // folded flat about the shared edge
        (o, [0.1, 0.1, 0.], [0.2, 0.1, 0.]),        // shared vertex and containment
        (o, [0.1, 0.1, -1.], [0.1, 0.1, 1.]),       // shared vertex and crossing
        ([1., 0., 0.], [1., 0., 1.], [2., 1., 1.]), // T junction
    ] {
        let mut m = Mesh::new();
        m.push_tri(o, x, y, n);
        m.push_tri(a, b, c, n);
        assert_eq!(validate(&m).self_intersections, 1);
    }
}

#[test]
fn instances_are_checked_together_and_guarded_before_baking() {
    let mut m = cube();
    m.instances = vec![Mat4::IDENTITY, Mat4::from_translation(Vec3::X * 3.)];
    assert_eq!(healthy(&m).shells, 2);
    m.instances[1] = Mat4::IDENTITY;
    assert!(validate(&m).self_intersections > 0);
    m.indices[0] = u32::MAX;
    assert!(!validate(&m).indices_valid);
    m.instances[1] = Mat4::ZERO;
    assert_eq!(validate(&m).issue_count(InvalidInstance), 1);
}

#[test]
fn over_budget_instances_are_explicitly_incomplete() {
    let mut m = cube();
    let copies = atello::validate::MAX_EXPANDED_VERTICES_OR_FACES / m.vertex_count() + 1;
    m.instances = vec![Mat4::IDENTITY; copies];
    let r = validate(&m);
    assert!(!r.complete && !r.valid && !r.orientation_checked);
    assert_eq!(r.issue_count(InstanceLimit), 1);
    assert_eq!(r.checked_triangles, m.face_count());
}

#[test]
fn seam_tolerance_has_a_boundary_and_ignores_unused_vertices() {
    let mut m = cube();
    let eps = healthy(&m).tolerances.weld as f32;
    m.positions[0][0] += eps * 0.4;
    healthy(&m);
    m.positions[0][0] += eps * 2.;
    m.push_vert([f32::MAX, 0., 0.], [1., 0., 0.], [0., 0.]);
    let r = validate(&m);
    assert!(!r.valid && !r.watertight);
    assert!(r.issue_count(BoundaryEdge) > 0);
}

#[test]
fn large_sphere_bvh_budget() {
    let m = sphere_mesh(1., 192);
    let start = Instant::now();
    let r = healthy(&m);
    let elapsed = start.elapsed();
    let limit = Duration::from_secs(if cfg!(debug_assertions) { 15 } else { 5 });
    let all = r.triangles * (r.triangles - 1) / 2;
    eprintln!(
        "sphere: {} faces, {} of {} pairs, {:?} (limit {:?})",
        r.triangles, r.candidate_pairs, all, elapsed, limit
    );
    assert!(r.triangles >= 35_000 && r.candidate_pairs < all / 100);
    assert!(elapsed < limit);
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(proptest::test_runner::FileFailurePersistence::Direct("tests/validate.proptest-regressions"))),
        ..ProptestConfig::default()
    })]
    #[test]
    fn random_mutations_return_bounded_reports(
        actions in prop::collection::vec((0..3u8, any::<u16>(), -3f32..3., 0..3usize), 1..20)
    ) {
        let mut m = cube();
        for (op, index, delta, axis) in actions {
            let i = index as usize;
            let start = i % m.face_count().max(1) * 3;
            match op {
                0 if !m.indices.is_empty() => {m.indices.drain(start..start+3);}
                1 if !m.indices.is_empty() => m.indices.swap(start,start+1),
                _ => { let v = i % m.vertex_count(); m.positions[v][axis] += delta; }
            }
            let r = validate(&m);
            prop_assert_eq!(r.valid, r.issues.is_empty());
            prop_assert_eq!(r.triangles, m.face_count());
            prop_assert!(r.checked_triangles<=r.triangles);
            prop_assert!(r.issues.iter().all(|issue| issue.count>0 && !issue.examples.is_empty() && issue.examples.len()<=MAX_EXAMPLES));
        }
    }
}
