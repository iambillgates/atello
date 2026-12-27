//! Exact singularities. Run the strict, currently failing solid checks
//! with cargo test --test csg_contacts -- --ignored. The ordinary tests
//! exercise the same inputs and document which operations are regular.
mod csg_cases;
use atello::csg::{cut, intersect, union};
use atello::geom::{box_mesh, sphere_mesh};
use atello::validate::{validate, IssueKind::*};
use atello::Mesh;
use csg_cases::{empty, solid, REL};

fn cube() -> Mesh {
    box_mesh(2., 2., 2.)
}

fn point() -> Mesh {
    cube().translated(2., 2., 2.)
}
fn edge() -> Mesh {
    cube().translated(2., 2., 0.)
}
fn tangent() -> Mesh {
    sphere_mesh(1., 8).translated(0., 0., 2.)
}
fn pinch() -> Mesh {
    let b = box_mesh(2., 2., 4.).rotated(0., 0., 45.);
    b.translated(1. - b.bbox().unwrap().1[0], 0., 0.)
}

#[test]
fn exterior_contacts_preserve_cut_and_have_empty_intersection() {
    let a = cube();
    for b in [point(), edge(), tangent()] {
        solid("contact input", &b);
        let d = solid("contact cut", &cut(&a, &b));
        assert!((d.signed_volume - 8.).abs() < 8. * REL);
        empty("contact intersection", &intersect(&a, &b));
    }
}

#[test]
fn exact_contacts_are_diagnosed_not_reported_as_manifold() {
    let a = cube();
    for (m, kind) in [
        (union(&a, &point()), NonManifoldVertex),
        (union(&a, &edge()), NonManifoldEdge),
        (union(&a, &tangent()), NonManifoldVertex),
        (cut(&a, &pinch()), NonManifoldEdge),
    ] {
        let report = validate(&m);
        assert!(!report.valid && report.issue_count(kind) > 0, "{report:?}");
    }
    let b = pinch();
    solid("pinch input", &b);
    solid("pinch union", &union(&a, &b));
    solid("pinch intersection", &intersect(&a, &b));
}

#[test]
#[ignore = "exact union at a point has a disconnected vertex link"]
fn point_union_strict() {
    solid("point union", &union(&cube(), &point()));
}
#[test]
#[ignore = "exact edge-only union has four incident faces"]
fn edge_union_strict() {
    solid("edge union", &union(&cube(), &edge()));
}
#[test]
#[ignore = "sphere pole touching a box face has a disconnected vertex link"]
fn tangent_union_strict() {
    solid("tangent union", &union(&cube(), &tangent()));
}
#[test]
#[ignore = "internal tangent cutter leaves two wedges sharing an edge"]
fn pinch_cut_strict() {
    solid("pinch cut", &cut(&cube(), &pinch()));
}

fn octahedron_and_box() -> (Mesh, Mesh) {
    (
        sphere_mesh(1., 4),
        box_mesh(1.5, 1.5, 1.5).translated(0.5, 0., 0.),
    )
}

#[test]
fn welded_opposite_slivers_cancel_at_octahedron_edges() {
    let (a, b) = octahedron_and_box();
    solid("octahedron", &a);
    solid("octahedron union", &union(&a, &b));
    solid("octahedron intersection", &intersect(&a, &b));
    let d = validate(&cut(&a, &b));
    assert_eq!(d.issue_count(NonManifoldVertex), 4);
    assert_eq!(d.self_intersections, 0);
    assert!(d.watertight);
}

#[test]
#[ignore = "the five remnants touch at four points within seam tolerance"]
fn octahedron_cut_strict() {
    let (a, b) = octahedron_and_box();
    solid("octahedron cut", &cut(&a, &b));
}
