//! Common oracle. Always check operands before assigning a failure to CSG.
use atello::csg::{cut, intersect, union};
use atello::validate::{validate, ValidationReport};
use atello::Mesh;

// f32 position rounding and the 5e-7 seam radius affect each dimension.
// Allow 64 f32 epsilons for the independent integrals and their sums.
// No absolute floor that could mask a small solid. See SPEC.md.
pub const REL: f64 = 64. * f32::EPSILON as f64;

pub fn solid(label: &str, m: &Mesh) -> ValidationReport {
    let r = validate(m);
    assert!(
        r.valid
            && r.complete
            && r.watertight
            && r.manifold_edges
            && r.manifold_vertices
            && r.normals_valid
            && r.orientation_checked
            && r.self_intersections == 0
            && r.checked_triangles == m.face_count()
            && r.signed_volume > 0.
            && r.issues.is_empty(),
        "{label}: {} faces, V={}, {:?}",
        m.face_count(),
        r.signed_volume,
        r.issues
    );
    r
}

pub fn empty(label: &str, m: &Mesh) {
    assert!(
        m.indices.is_empty()
            && m.positions.is_empty()
            && m.normals.is_empty()
            && m.colors.is_empty()
            && m.uvs.is_empty()
            && m.instances.is_empty(),
        "{label}: expected a completely empty mesh, got {} faces, {} vertices",
        m.face_count(),
        m.vertex_count()
    );
}

#[allow(dead_code)] // Shared by the fuzz and regression targets.
pub fn check(a: &Mesh, b: &Mesh, expect_empty: [bool; 3]) -> [Mesh; 3] {
    let va = solid("input A", a).signed_volume;
    let vb = solid("input B", b).signed_volume;
    let results = [cut(a, b), union(a, b), intersect(a, b)];
    let mut v = [0.; 3];
    for (i, m) in results.iter().enumerate() {
        let label = ["cut", "union", "intersect"][i];
        assert!(
            m.face_count() <= 16384,
            "{label}: excessive output {}",
            m.face_count()
        );
        if expect_empty[i] {
            empty(label, m);
        } else {
            v[i] = solid(label, m).signed_volume;
        }
    }
    let [d, u, x] = v;
    assert!(
        d <= va * (1. + REL)
            && u >= va.max(vb) * (1. - REL)
            && u <= (va + vb) * (1. + REL)
            && x <= va.min(vb) * (1. + REL),
        "bounds: {va} {vb} => {v:?}"
    );
    assert!(
        (d + x - va).abs() <= REL * va && (u + x - va - vb).abs() <= REL * (va + vb),
        "partition: {va} {vb} => {v:?}"
    );
    results
}
