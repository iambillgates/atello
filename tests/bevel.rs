//! Independent checks on the f32 result. No tolerance weld: seam copies
//! must agree exactly, including at strip ends and corner caps.
use atello::bevel::{bevel, feature_edges};
use atello::csg::{cut, intersect, union};
use atello::geom::{box_mesh, cyl_mesh};
use atello::{eval_script, Mesh};
use glam::DVec3;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

fn point(m: &Mesh, i: u32) -> DVec3 {
    DVec3::from_array(m.positions[i as usize].map(f64::from))
}

fn check(m: &Mesh, euler: i64) -> f64 {
    assert_eq!(m.indices.len() % 3, 0);
    assert_eq!(m.uvs.len(), m.vertex_count());
    assert_eq!(m.normals.len(), m.vertex_count());
    assert!(m.uvs.iter().flatten().all(|x| x.is_finite()));
    assert!(m.colors.is_empty() || m.colors.len() == m.vertex_count());
    let mut ids = BTreeMap::new();
    let mut directed = BTreeSet::new();
    let mut links = BTreeMap::new();
    let mut volume = 0.0;
    for &corners in m.indices.as_chunks::<3>().0 {
        let [a, b, c] = corners.map(|i| point(m, i));
        let cross = (b - a).cross(c - a);
        assert!(cross.length() > 1e-9, "degenerate {a:?} {b:?} {c:?}");
        volume += a.dot(cross) / 6.;
        let tri = corners.map(|i| {
            let n = DVec3::from_array(m.normals[i as usize].map(f64::from));
            assert!(n.distance(cross.normalize()) < 1e-6);
            let key = m.positions[i as usize].map(|x| if x == 0.0 { 0 } else { x.to_bits() });
            let id = ids.len();
            *ids.entry(key).or_insert(id)
        });
        for k in 0..3 {
            let (v, u, w) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
            assert!(directed.insert((v, u)), "duplicate half-edge");
            let link = links.entry(v).or_insert_with(BTreeMap::new);
            link.entry(u).or_insert_with(Vec::new).push(w);
            link.entry(w).or_insert_with(Vec::new).push(u);
        }
    }
    assert!(volume > 0.);
    for &(a, b) in &directed {
        assert!(directed.contains(&(b, a)), "open edge");
    }
    for mut link in links.into_values() {
        let mut stack = vec![*link.keys().next().unwrap()];
        while let Some(i) = stack.pop() {
            if let Some(neighbours) = link.remove(&i) {
                assert_eq!(neighbours.len(), 2);
                stack.extend(neighbours);
            }
        }
        assert!(link.is_empty(), "pinched vertex");
    }
    assert_eq!(
        ids.len() as i64 - directed.len() as i64 / 2 + m.face_count() as i64,
        euler
    );
    volume
}

#[test]
fn single_box_edge_has_exact_setback_and_leaves_other_corners_alone() {
    let m = box_mesh(2., 4., 6.);
    let out = bevel(&m, &[(0, 1)], 0.25, 1).unwrap();
    let v = check(&out, 2);
    assert!((v - (48. - 4. * 0.25 * 0.25 / 2.)).abs() < 1e-8);
    for y in [-2., 2.] {
        assert!(!out.positions.contains(&[1., y, -3.]));
        assert!(out.positions.contains(&[0.75, y, -3.]));
        assert!(out.positions.contains(&[1., y, -2.75]));
    }
    for &p in &m.positions {
        if p[0] != 1. || p[2] != -3. {
            assert!(out.positions.contains(&p));
        }
    }
}

#[test]
fn multiple_edges_are_order_independent_and_preserve_colours() {
    let mut m = box_mesh(2., 2., 2.)
        .rotated(15., 31., 44.)
        .translated(1., 0., 2.);
    m.colors = vec![[0.2, 0.3, 0.4]; m.vertex_count()];
    let mut edges = feature_edges(&m).unwrap();
    assert_eq!(edges.len(), 12);
    let a = bevel(&m, &edges, 0.2, 4).unwrap();
    assert!(check(&a, 2) < 8.);
    assert_eq!(a.colors, vec![m.colors[0]; a.vertex_count()]);
    edges.reverse();
    let b = bevel(&m, &edges, 0.2, 4).unwrap();
    assert_eq!(a.positions, b.positions);
    assert_eq!(a.indices, b.indices);
}

#[test]
fn cylinder_single_rim_and_side_are_local() {
    let m = cyl_mesh(1., 2., 32);
    for e in [(1, 3), (0, 1)] {
        let out = bevel(&m, &[e], 0.08, 5).unwrap();
        assert!(check(&out, 2) < 32. * (std::f64::consts::TAU / 32.).sin());
        for &i in &[e.0, e.1] {
            assert!(!out.positions.contains(&m.positions[i as usize]));
        }
        assert!(out.positions.contains(&m.positions[33]));
    }
}

fn index(m: &Mesh, p: [f32; 3]) -> u32 {
    m.positions.iter().position(|&q| q == p).unwrap() as u32
}

#[test]
fn cylinder_mixed_rim_and_vertical_edge_meet_without_a_t_junction() {
    let m = cyl_mesh(1., 2., 32);
    for segments in [1, 5] {
        for side in [(0, 1), (2, 3)] {
            let out = bevel(&m, &[(1, 3), side], 0.08, segments).unwrap();
            check(&out, 2);
        }
    }
}

#[test]
fn cut_preserves_hole_and_supports_concave_and_split_edges() {
    let m = cut(&box_mesh(4., 4., 2.), &box_mesh(2., 2., 4.));
    assert_eq!(feature_edges(&m).unwrap().len(), 24);
    let inner = (index(&m, [1., 1., 1.]), index(&m, [1., 1., -1.]));
    let filled = bevel(&m, &[inner], 0.25, 1).unwrap();
    assert!((check(&filled, 0) - 24.0625).abs() < 1e-6);
    let outer = (index(&m, [2., -2., 1.]), index(&m, [2., 2., 1.]));
    let split = (outer.0, index(&m, [2., -1., 1.]));
    let rounded = bevel(&m, &[outer], 0.2, 4).unwrap();
    assert_eq!(
        rounded.positions,
        bevel(&m, &[split], 0.2, 4).unwrap().positions
    );
    assert!(check(&rounded, 0) < 24.);
    // The edge itself is long enough, but the offset would reach the hole.
    assert!(bevel(&m, &[outer], 1.2, 1).unwrap_err().contains("width"));
}

#[test]
fn csg_union_intersection_and_cylindrical_bore() {
    let a = box_mesh(2., 2., 2.);
    let b = a.translated(1., 0.25, 0.5);
    for m in [union(&a, &b), intersect(&a, &b)] {
        let edges = feature_edges(&m).unwrap();
        let out = bevel(&m, &[edges[0]], 0.05, 3).unwrap();
        check(&out, 2);
    }
    let bored = cut(&a, &cyl_mesh(0.5, 3., 12));
    let inner: Vec<_> = feature_edges(&bored)
        .unwrap()
        .into_iter()
        .filter(|&(u, v)| {
            let (p, q) = (point(&bored, u), point(&bored, v));
            p.z == 1. && q.z == 1. && p.x.abs() < 0.6 && p.y.abs() < 0.6
        })
        .collect();
    assert_eq!(inner.len(), 12);
    check(&bevel(&bored, &inner, 0.08, 4).unwrap(), 0);
}

#[test]
fn pipe_evaluates_scalars_and_reports_bad_parameters() {
    let scene = eval_script(
        r#"
        w = 0.05
        a = box(2,2,2) | bevel(edges=[(0,1)], width=2*w, segments=3)
        b = box(1,1,1) | bevel("all", w)
    "#,
    )
    .unwrap();
    check(&scene.get("a").unwrap().mesh, 2);
    check(&scene.get("b").unwrap().mesh, 2);
    for args in [
        "[(0,1)],0.1,1.5",
        "[(0,1)],0.1,0",
        "[(0,-1)],0.1",
        "[(0,1.2)],0.1",
        "[(0,99)],0.1",
        "[(0,1)],0/0",
        "[],0.1",
        "width=0.1",
        "[(0,1)],0.1,segment=3",
    ] {
        let e = eval_script(&format!("part = box(1,1,1) | bevel({args})")).unwrap_err();
        assert!(e.contains("line 1") && e.contains("bevel"), "{e}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn invalid_edge_and_overlapping_offsets_are_errors(
        side in 0.1f32..10., i in 36u32..u32::MAX, factor in 0.5f32..2.
    ) {
        let m = box_mesh(side, side, side);
        let edges = feature_edges(&m).unwrap();
        let bad = bevel(&m, &[(0, i)], 0.05 * side, 2).unwrap_err();
        prop_assert!(bad.contains("edge"));
        let too_wide = bevel(&m, &edges, factor * side, 2).unwrap_err();
        prop_assert!(too_wide.contains("width"));
    }

    #[test]
    fn box_single_edge_volume_matches_inscribed_arc(
        sx in 0.5f32..4., sy in 0.5f32..4., sz in 0.5f32..4.,
        fraction in 0.03f32..0.4, edge_idx in 0usize..12, segments in 1usize..12
    ) {
        let m = box_mesh(sx, sy, sz);
        let width = fraction * sx.min(sy).min(sz);
        let (a, b) = feature_edges(&m).unwrap()[edge_idx];
        let result = bevel(&m, &[(a, b)], width, segments).unwrap();
        let length = point(&m, a).distance(point(&m, b));
        let n = segments as f64;
        let loss = 1. - n * 0.5 * (std::f64::consts::FRAC_PI_2 / n).sin();
        let removed = length * (width as f64).powi(2) * loss;
        let original = sx as f64 * sy as f64 * sz as f64;
        prop_assert!((check(&result, 2) - (original - removed)).abs() < 1e-6 * original);
    }

    #[test]
    fn arbitrary_box_selection_is_closed(
        mask in 1u16..4096, segments in 1usize..7, w in 0.05f32..0.4
    ) {
        let m = box_mesh(1., 1.5, 2.);
        let edges: Vec<_> = feature_edges(&m).unwrap().into_iter().enumerate()
            .filter_map(|(i, e)| (mask & (1 << i) != 0).then_some(e)).collect();
        let result = bevel(&m, &edges, w, segments).unwrap();
        prop_assert!(check(&result, 2) < 3.);
    }

    #[test]
    fn bevel_inside_a_through_cut_adds_the_expected_volume(
        sx in 0.5f32..2., sy in 0.5f32..2., w in 0.03f32..0.2
    ) {
        let m = cut(&box_mesh(4., 4., 2.), &box_mesh(sx, sy, 3.));
        let a = index(&m, [sx / 2., sy / 2., 1.]);
        let b = index(&m, [sx / 2., sy / 2., -1.]);
        let result = bevel(&m, &[(a, b)], w, 1).unwrap();
        let expected = 32. - 2. * sx as f64 * sy as f64 + (w as f64).powi(2);
        prop_assert!((check(&result, 0) - expected).abs() < 1e-6);
    }

    #[test]
    fn polygonal_cylinder_top_ring_matches_a_stack_of_frustums(
        sides in 5usize..36, r in 0.5f32..2., h in 0.5f32..3., segments in 1usize..7,
        fraction in 0.03f32..0.3
    ) {
        let m = cyl_mesh(r, h, sides);
        let edges: Vec<_> = feature_edges(&m).unwrap().into_iter()
            .filter(|&(i, j)| point(&m, i).z > 0. && point(&m, j).z > 0.).collect();
        prop_assert_eq!(edges.len(), sides);
        let width = fraction * h.min(r);
        let out = bevel(&m, &edges, width, segments).unwrap();

        // Polygon area = n * apothem^2 * tan(pi/n). Integrate the
        // square of the linearly varying apothem on each strip.
        let angle = std::f64::consts::PI / sides as f64;
        let apothem = r as f64 * angle.cos();
        let w = width as f64;
        let mut integral = apothem.powi(2) * (h as f64 - w);
        let (mut z, mut a) = (0., apothem);
        for i in 1..=segments {
            let t = std::f64::consts::FRAC_PI_2 * i as f64 / segments as f64;
            let next_z = w * t.sin();
            let b = apothem - w * (1. - t.cos());
            integral += (next_z - z) * (a*a + a*b + b*b) / 3.;
            (z, a) = (next_z, b);
        }
        let expected = integral * sides as f64 * angle.tan();
        prop_assert!((check(&out, 2) - expected).abs() < 1e-6 * expected);
    }
}
