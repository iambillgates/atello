//! Median-split AABB tree shared by pair queries and shell containment.
use super::{Face, IssueKind::*, Location, Triangle, ValidationReport};
use glam::DVec3;

struct Bvh<'a> {
    lo: DVec3,
    hi: DVec3,
    node: Node<'a>,
}

enum Node<'a> {
    Leaf(&'a [usize]),
    Branch(Box<[Bvh<'a>; 2]>),
}

impl<'a> Bvh<'a> {
    fn build(faces: &[Face], order: &'a mut [usize]) -> Self {
        let mut lo = DVec3::splat(f64::INFINITY);
        let mut hi = -lo;
        for &i in order.iter() {
            lo = lo.min(faces[i].tri.lo);
            hi = hi.max(faces[i].tri.hi);
        }
        let node = if order.len() <= 6 {
            Node::Leaf(order)
        } else {
            let size = hi - lo;
            let axis = if size.x >= size.y && size.x >= size.z {
                0
            } else if size.y >= size.z {
                1
            } else {
                2
            };
            let center = |i: usize| faces[i].tri.lo[axis] + faces[i].tri.hi[axis];
            let mid = order.len() / 2;
            order.select_nth_unstable_by(mid, |&i, &j| {
                center(i).total_cmp(&center(j)).then(i.cmp(&j))
            });
            let (a, b) = order.split_at_mut(mid);
            Node::Branch(Box::new([Self::build(faces, a), Self::build(faces, b)]))
        };
        Self { lo, hi, node }
    }

    fn query(&self, lo: DVec3, hi: DVec3, visit: &mut impl FnMut(usize)) {
        if self.lo.cmpgt(hi).any() || self.hi.cmplt(lo).any() {
            return;
        }
        match &self.node {
            Node::Leaf(indices) => indices.iter().for_each(|&j| visit(j)),
            Node::Branch(children) => {
                for node in children.iter() {
                    node.query(lo, hi, visit);
                }
            }
        }
    }
}

fn overlaps(a: &Triangle, b: &Triangle, eps: f64) -> bool {
    let shared = a.ids.map(|v| b.ids.contains(&v));
    match shared.iter().filter(|&&s| s).count() {
        3 => true, // duplicate, even when wound backwards
        2 => {
            // Two different planes meet only on the common line.
            // In one plane the tips must lie on opposite sides of the
            // edge, irrespective of either triangle's winding.
            let i = shared.iter().position(|s| !s).unwrap();
            let j = b.ids.iter().position(|v| !a.ids.contains(v)).unwrap();
            let p = a.p[(i + 1) % 3];
            let e = a.p[(i + 2) % 3] - p;
            let u = a.p[i] - p;
            let v = b.p[j] - p;
            v.dot(a.normal).abs() <= eps
                && u.dot(b.normal).abs() <= eps
                && e.cross(u).dot(e.cross(v)) > 0.
        }
        // With one common corner, an overlap beyond that corner must
        // reach at least one opposite side. crosses skips only incident
        // sides. With none shared all six sides are tested.
        _ => a.crosses(b, eps) || b.crosses(a, eps),
    }
}

// Project onto YZ. A half-open edge rule counts a hit on a tessellation
// diagonal once, regardless of winding. The +X ray starts on a different
// non-touching component, so its origin cannot be on this triangle.
fn ray_hit(p: DVec3, t: &Triangle) -> bool {
    if t.normal.x == 0. {
        return false;
    }
    let [a, b, c] = t.p.map(|q| q - p);
    let (b, c) = if t.normal.x > 0. { (b, c) } else { (c, b) };
    for (u, v) in [(a, b), (b, c), (c, a)] {
        let det = u.y * v.z - u.z * v.y;
        if det < 0. || (det == 0. && !(u.z < v.z || (u.z == v.z && u.y > v.y))) {
            return false;
        }
    }
    a.dot(t.normal) / t.normal.x > 0.
}

pub(super) fn check(faces: &[Face], roots: &[usize], r: &mut ValidationReport) {
    let mut order: Vec<_> = (0..faces.len()).collect();
    let tree = Bvh::build(faces, &mut order);
    let eps = r.tolerances.intersection;
    let padding = DVec3::splat(eps);
    for (i, face) in faces.iter().enumerate() {
        let a = &face.tri;
        let (lo, hi) = (a.lo - padding, a.hi + padding);
        tree.query(lo, hi, &mut |j| {
            if j <= i {
                return;
            }
            let b = &faces[j].tri;
            if b.lo.cmpgt(hi).any() || b.hi.cmplt(lo).any() {
                return;
            }
            r.candidate_pairs += 1;
            if overlaps(a, b, eps) {
                r.self_intersections += 1;
                r.record(
                    SelfIntersection,
                    Location::Pair([face.source, faces[j].source]),
                );
            }
        });
    }
    if !r.watertight || !r.manifold_vertices || r.self_intersections > 0 {
        return;
    }

    r.orientation_checked = true;
    // Local reference per shell avoids cancellation for translated solids.
    // Check shells independently: a positive sum may hide an inverted box.
    let mut volumes = vec![0.; faces.len()];
    for (&root, face) in roots.iter().zip(faces) {
        let [a, b, c] = face.tri.p;
        let origin = faces[root].tri.p[0];
        volumes[root] += (a - origin).dot((b - a).cross(c - a)) / 6.;
    }
    r.signed_volume = volumes.iter().sum();
    for (i, &root) in roots.iter().enumerate() {
        if root != i {
            continue;
        }
        let p = faces[i].tri.p[0];
        let mut cavity = false;
        if r.shells > 1 {
            tree.query(p, p.with_x(f64::INFINITY), &mut |j| {
                if roots[j] != i && ray_hit(p, &faces[j].tri) {
                    cavity = !cavity;
                }
            });
        }
        let volume = volumes[i];
        let at = Location::Triangle(faces[i].source);
        if volume.abs() <= r.tolerances.volume {
            r.record(ZeroVolume, at);
        } else if volume < 0. && !cavity {
            r.record(NegativeVolume, at);
        } else if volume > 0. && cavity {
            r.record(InvertedCavity, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geom::box_mesh, validate::validate};

    #[test]
    fn bvh_matches_exhaustive_pairs_on_a_small_rotated_fixture() {
        let mut mesh = box_mesh(2., 2., 2.);
        for x in [0.7, 1.6, 4.5, 4.7, 9.0] {
            mesh.append(
                &box_mesh(1., 1., 1.)
                    .rotated(11., 29., 40.)
                    .translated(x, 0., 0.),
            );
        }
        let report = validate(&mesh);
        let eps = report.tolerances.intersection;
        let points: Vec<_> = mesh
            .positions
            .iter()
            .map(|p| DVec3::from_array(p.map(f64::from)))
            .collect();
        let ids = crate::surface::weld(&points, DVec3::splat(-1.), report.tolerances.weld);
        let tris: Vec<_> = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| Triangle::new(t.map(|v| ids[v as usize]), &points))
            .collect();
        let mut hits = 0;
        let mut candidates = 0;
        for (i, a) in tris.iter().enumerate() {
            for b in &tris[i + 1..] {
                if (a.lo - b.hi).max_element() <= eps && (b.lo - a.hi).max_element() <= eps {
                    candidates += 1;
                }
                hits += usize::from(overlaps(a, b, eps));
            }
        }
        assert!(hits > 0 && hits < candidates);
        assert_eq!(
            (report.candidate_pairs, report.self_intersections),
            (candidates, hits)
        );
    }
}
