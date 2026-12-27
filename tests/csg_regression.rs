//! Reduced boolean counterexamples and analytically known limits.
mod csg_cases;
use atello::bevel::{bevel, feature_edges};
use atello::geom::{box_mesh, cone_mesh, cyl_mesh, extrude_mesh, sphere_mesh};
use atello::Mesh;
use csg_cases::{check, solid, REL};

fn cube() -> Mesh {
    box_mesh(2., 2., 2.)
}

fn volumes(ms: &[Mesh; 3], expected: [f64; 3]) {
    for (m, v) in ms.iter().zip(expected) {
        if v > 0. {
            let got = solid("expected solid", m).signed_volume;
            assert!((got - v).abs() <= REL * v, "volume {got} vs {v}");
        }
    }
}

#[test]
fn cone_apex_has_one_triangle_per_sector() {
    for (a, b) in [(0., 1.), (1., 0.)] {
        let c = cone_mesh(a, b, 2., 3);
        solid("cone", &c);
        assert_eq!(c.face_count(), 6);
    }
}

#[test]
fn submicron_cut_keeps_faces() {
    let a = box_mesh(2e-8, 2e-8, 2e-8);
    let b = a.translated(1e-8, 0., 0.);
    volumes(&check(&a, &b, [false; 3]), [4e-24, 12e-24, 4e-24]);
}

#[test]
fn huge_scaled_box_has_no_grid_index_overflow() {
    let a = box_mesh(2e16, 2e16, 2e16);
    let b = a.translated(1e16, 0., 0.);
    volumes(&check(&a, &b, [false; 3]), [4e48, 12e48, 4e48]);
}

#[test]
fn paper_thin_wall_does_not_merge_parallel_planes() {
    // Thickness is exactly representable and about 30 validator weld radii.
    let w = 1. / 32768.;
    let a = cube();
    let b = a.translated(w, 0., 0.);
    let v = 4. * f64::from(w);
    volumes(&check(&a, &b, [false; 3]), [v, 8. + v, 8. - v]);
}

#[test]
fn coincident_operands_with_different_colours() {
    let mut a = cube();
    let mut b = cube();
    a.colors = vec![[1., 0., 0.]; a.vertex_count()];
    b.colors = vec![[0., 0., 1.]; b.vertex_count()];
    let result = check(&a, &b, [true, false, false]);
    volumes(&result, [0., 8., 8.]);
    for m in &result[1..] {
        assert_eq!(m.colors.len(), m.vertex_count());
    }
}

#[test]
fn flush_face_is_owned_once() {
    let a = cube();
    for (x, y, z, overlap) in [
        (2., 0., 0., 0.),
        (2., 0.5, 1., 0.),
        (1., 0., 0., 4.),
        (1., 0., 0.5, 3.),
    ] {
        let b = a.translated(x, y, z);
        let out = check(&a, &b, [false, false, overlap == 0.]);
        volumes(&out, [8. - overlap, 16. - overlap, overlap]);
    }
}

#[test]
fn contained_external_and_split_shells() {
    let a = cube();
    let inner = box_mesh(1., 1., 1.);
    let out = check(&a, &inner, [false; 3]);
    volumes(&out, [7., 8., 1.]);
    assert_eq!(solid("cavity", &out[0]).shells, 2);
    volumes(&check(&inner, &a, [true, false, false]), [0., 8., 1.]);
    let out = check(&a, &a.translated(3., 0., 0.), [false, false, true]);
    volumes(&out, [8., 16., 0.]);
    assert_eq!(solid("two components", &out[1]).shells, 2);
    let out = check(&a, &box_mesh(1., 4., 4.), [false; 3]);
    volumes(&out, [4., 20., 4.]);
    assert_eq!(solid("split", &out[0]).shells, 2);
}

#[test]
fn cylinder_seam_and_through_hole() {
    let out = check(&cube(), &cyl_mesh(0.5, 3., 6), [false; 3]);
    assert_eq!(solid("through hole", &out[0]).euler_characteristic, 0);
}

#[test]
fn sphere_crossing_rotated_box_does_not_extend_remote_planes() {
    let a = sphere_mesh(1., 8);
    let b = cube().rotated(0., 0., 15.).translated(0.5, 0., 0.);
    check(&a, &b, [false; 3]);
}

#[test]
fn rotated_cylinder_has_no_cracks_at_flat_seams() {
    check(
        &cube(),
        &cyl_mesh(0.75, 3., 6).rotated(15., 0., 0.),
        [false; 3],
    );
}

#[test]
fn bevel_crosses_concave_extrusion() {
    let b = cube();
    let a = bevel(&b, &feature_edges(&b).unwrap(), 0.2, 2).unwrap();
    let b = extrude_mesh(
        &[
            (-1., -1.),
            (1., -1.),
            (1., 0.),
            (0., 0.),
            (0., 1.),
            (-1., 1.),
        ],
        -1.5,
        1.5,
    );
    check(&a, &b.rotated(0., 0., 25.), [false; 3]);
}

#[test]
fn chained_cut_union_intersect_preserves_hole() {
    let slab = box_mesh(4., 4., 2.);
    let [frame, _, _] = check(&slab, &cyl_mesh(0.5, 4., 8), [false; 3]);
    let [_, joined, _] = check(&frame, &cube().translated(2., 0., 0.), [false; 3]);
    let [_, _, clipped] = check(&joined, &box_mesh(4.5, 3., 3.), [false; 3]);
    assert_eq!(solid("chain", &clipped).euler_characteristic, 0);
}

#[test]
fn oblique_identical_solids_have_no_duplicate_shells() {
    for a in [
        sphere_mesh(1., 8),
        cyl_mesh(1., 2., 6),
        cube().rotated(17., 23., 11.),
    ] {
        let v = solid("identity", &a).signed_volume;
        volumes(&check(&a, &a, [true, false, false]), [0., v, v]);
    }
}

#[test]
fn rotated_flush_caps_and_vertex_on_face() {
    // The top and bottom coincide, and the cylinder has two vertices
    // exactly on the x faces while the rest extends outside the box.
    let a = cube();
    let b = cyl_mesh(1.25, 2., 8).scaled(0.8, 1., 1.);
    check(&a, &b.translated(0.25, 0., 0.), [false; 3]);
    check(
        &a,
        &cube().rotated(0., 0., 30.).translated(0.5, 0., 0.),
        [false; 3],
    );
}

#[test]
fn transverse_cut_goes_through_existing_vertices() {
    let a = box_mesh(2., 4., 2.);
    let b = extrude_mesh(&[(0., 0.), (1., -1.), (2., 0.), (1., 1.)], -2., 2.);
    volumes(&check(&a, &b, [false; 3]), [14., 22., 2.]);
}

#[test]
fn box_through_offset_sphere_avoids_sliver_ears() {
    let ball = sphere_mesh(1., 24);
    let b = box_mesh(1.5, 1.5, 1.5).translated(0.5, 0., 0.);
    check(&ball, &b, [false; 3]);
}

#[test]
fn heptagonal_cylinder_union_seals_oblique_cap_seams() {
    check(
        &cube(),
        &cyl_mesh(0.75, 3., 7).rotated(30., 0., 0.),
        [false; 3],
    );
}

#[test]
fn tilted_frustum_intersection_sews_all_split_edges() {
    check(
        &cube(),
        &cone_mesh(1., 0.5, 3., 11).rotated(15., 0., 0.),
        [false; 3],
    );
}

#[test]
fn coplanar_chamfered_cube_is_subset_of_its_source() {
    let a = cube();
    let b = bevel(&a, &feature_edges(&a).unwrap(), 0.2, 1).unwrap();
    let v = solid("chamfer", &b).signed_volume;
    volumes(&check(&a, &b, [false; 3]), [8. - v, 8., v]);
}
