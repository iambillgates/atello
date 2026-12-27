//! Geometric primitives shared by bevel and validation.
use glam::DVec3;
use std::collections::HashMap;

/// Assign each finite point to its first representative within eps.
/// Call with a positive tolerance proportional to the bounding box.
pub(crate) fn weld(points: &[DVec3], lo: DVec3, eps: f64) -> Vec<usize> {
    // The last sample at 2*pi on an Atello cylinder can differ from
    // the first by several f32 ulps. Check neighbouring cells too.
    let mut grid = HashMap::<[i64; 3], Vec<usize>>::new();
    let mut ids = Vec::with_capacity(points.len());
    for (i, &p) in points.iter().enumerate() {
        if !p.is_finite() {
            ids.push(i);
            continue;
        }
        let [x, y, z] = ((p - lo) / eps).floor().as_i64vec3().to_array();
        let mut id = i;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(cell) = grid.get(&[x + dx, y + dy, z + dz]) {
                        for &j in cell {
                            if p.distance(points[j]) <= eps {
                                id = id.min(j);
                            }
                        }
                    }
                }
            }
        }
        if id == i {
            grid.entry([x, y, z]).or_default().push(i);
        }
        ids.push(id);
    }
    ids
}

pub(crate) struct Triangle {
    pub ids: [usize; 3],
    pub p: [DVec3; 3],
    pub lo: DVec3,
    pub hi: DVec3,
    pub normal: DVec3,
}

impl Triangle {
    pub fn new(ids: [usize; 3], points: &[DVec3]) -> Self {
        let p = ids.map(|i| points[i]);
        let [a, b, c] = p;
        Self {
            ids,
            p,
            lo: a.min(b).min(c),
            hi: a.max(b).max(c),
            normal: (b - a).cross(c - a).normalize(),
        }
    }

    // Clip a segment to the plane and the three inward half-planes of
    // the triangle. Parallel segments include the coplanar overlap case.
    fn hits(&self, a: DVec3, b: DVec3, tol: f64) -> bool {
        let mut start = 0.0_f64;
        let mut end = 1.0_f64;
        for k in 0..5 {
            let (origin, n) = if k < 3 {
                (
                    self.p[k],
                    self.normal
                        .cross(self.p[(k + 1) % 3] - self.p[k])
                        .normalize(),
                )
            } else if k == 3 {
                (self.p[0], self.normal)
            } else {
                (self.p[0], -self.normal)
            };
            let x = (a - origin).dot(n) + tol;
            let y = (b - origin).dot(n) + tol;
            if x < 0.0 && y < 0.0 {
                return false;
            }
            if x < 0.0 {
                start = start.max(x / (x - y));
            }
            if y < 0.0 {
                end = end.min(x / (x - y));
            }
            if start > end {
                return false;
            }
        }
        true
    }

    pub fn crosses(&self, other: &Self, tol: f64) -> bool {
        // If there is a shared vertex, an intersection beyond it must
        // reach an opposite side of at least one of the triangles.
        (0..3).any(|k| {
            let j = (k + 1) % 3;
            !other.ids.contains(&self.ids[k])
                && !other.ids.contains(&self.ids[j])
                && other.hits(self.p[k], self.p[j], tol)
        })
    }
}
