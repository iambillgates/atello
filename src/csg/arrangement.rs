//! Local planar arrangements. Each intersecting pair contributes the
//! same finite chord to both faces. Add non-crossing diagonals inside
//! each original triangle, including across disconnected inner loops.
use super::{keep, point_inside, tris_bbox, Op, Tri, PLANE_EPS as EPS};
use glam::{DVec2, DVec3};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
struct Face {
    p: [DVec3; 3],
    n: DVec3,
    lo: DVec3,
    hi: DVec3,
}

impl Face {
    fn new(t: &Tri) -> Self {
        let p = t.p.map(DVec3::from_array);
        let [a, b, c] = p;
        Self {
            p,
            n: (b - a).cross(c - a).normalize(),
            lo: a.min(b).min(c),
            hi: a.max(b).max(c),
        }
    }
    fn distance(&self, q: DVec3) -> f64 {
        (q - self.p[0]).dot(self.n)
    }

    fn side(&self, i: usize, q: DVec3) -> f64 {
        let a = self.p[i];
        (q - a).dot(self.n.cross(self.p[(i + 1) % 3] - a).normalize())
    }

    fn contains(&self, q: DVec3) -> bool {
        (0..3).all(|i| self.side(i, q) >= -EPS)
    }

    // Clip a coplanar edge to the three inward half spaces.
    fn clip(&self, a: DVec3, b: DVec3) -> Option<[DVec3; 2]> {
        let (mut s, mut e) = (0f64, 1f64);
        for i in 0..3 {
            let (x, y) = (self.side(i, a), self.side(i, b));
            if x < -EPS && y < -EPS {
                return None;
            }
            if x < -EPS {
                s = s.max(x / (x - y));
            }
            if y < -EPS {
                e = e.min(x / (x - y));
            }
        }
        (s <= e).then(|| [a.lerp(b, s), a.lerp(b, e)])
    }

    fn color(&self, t: &Tri, p: DVec3) -> [f32; 3] {
        let [a, b, c] = self.p;
        let total = (b - a).cross(c - a).dot(self.n);
        let x = (p - a).cross(c - a).dot(self.n) / total;
        let y = (b - a).cross(p - a).dot(self.n) / total;
        std::array::from_fn(|i| {
            ((1. - x - y) * t.c[0][i] as f64 + x * t.c[1][i] as f64 + y * t.c[2][i] as f64) as f32
        })
    }
}

#[derive(Default)]
struct Cuts {
    segments: Vec<[DVec3; 2]>,
    coplanar: Vec<usize>,
}

fn pair(a: &Face, b: &Face, ca: &mut Cuts, cb: &mut Cuts, i: usize, j: usize) {
    let da = a.p.map(|p| b.distance(p));
    let db = b.p.map(|p| a.distance(p));
    let outside = |d: [f64; 3]| d.iter().all(|x| *x > EPS) || d.iter().all(|x| *x < -EPS);
    if outside(da) || outside(db) {
        return;
    }
    let flat = da.iter().chain(&db).all(|x| x.abs() <= EPS);
    if flat {
        ca.coplanar.push(j);
        cb.coplanar.push(i);
    }
    let mut hits = Vec::new();
    for (src, dst, d) in [(a, b, da), (b, a, db)] {
        for k in 0..3 {
            let next = (k + 1) % 3;
            let (u, v) = (src.p[k], src.p[next]);
            if flat {
                if let Some(edge) = dst.clip(u, v) {
                    ca.segments.push(edge);
                    cb.segments.push(edge);
                }
            } else if d[k].abs() <= EPS {
                if dst.contains(u) {
                    hits.push(u);
                }
            } else if d[next].abs() > EPS && d[k].is_sign_positive() != d[next].is_sign_positive() {
                let p = u.lerp(v, d[k] / (d[k] - d[next]));
                if dst.contains(p) {
                    hits.push(p);
                }
            }
        }
    }
    if hits.is_empty() {
        return;
    }
    // For non-coplanar triangles all hits lie on one line. Keep both
    // extremes. A single contact also subdivides its incident edge.
    let mut chord = [hits[0]; 2];
    for &p in &hits {
        for &q in &hits {
            if p.distance_squared(q) > chord[0].distance_squared(chord[1]) {
                chord = [p, q];
            }
        }
    }
    ca.segments.push(chord);
    cb.segments.push(chord);
}

type Edge = (usize, usize);
fn edge(i: usize, j: usize) -> Edge {
    (i.min(j), i.max(j))
}

fn side(a: DVec2, b: DVec2, p: DVec2) -> f64 {
    (b - a).perp_dot(p - a)
}

fn between(a: DVec2, b: DVec2, p: DVec2) -> bool {
    (p - a).dot(p - b) < 0. && side(a, b, p).abs() <= EPS * (b - a).length()
}

fn crosses(pts: &[DVec2], (a, b): Edge, (c, d): Edge) -> bool {
    if a == c || a == d || b == c || b == d {
        return false;
    }
    let [a, b, c, d] = [a, b, c, d].map(|i| pts[i]);
    side(a, b, c) * side(a, b, d) < 0. && side(c, d, a) * side(c, d, b) < 0.
}

fn triangulate(face: &Face, cuts: &Cuts) -> Vec<[DVec3; 3]> {
    if cuts.segments.is_empty() {
        return vec![face.p];
    }
    let mut points = face.p.to_vec();
    let mut lines = vec![(0, 1), (1, 2), (0, 2)];
    for segment in &cuts.segments {
        let [i, j] = segment.map(|p| {
            if let Some(i) = points
                .iter()
                .position(|q| p.distance_squared(*q) <= EPS * EPS)
            {
                i
            } else {
                points.push(p);
                points.len() - 1
            }
        });
        if i != j {
            lines.push(edge(i, j));
        }
    }
    let n = points.len();
    if n == 3 {
        return vec![face.p];
    }
    let u = (points[1] - points[0]).normalize();
    let v = face.n.cross(u);
    let xy: Vec<_> = points
        .iter()
        .map(|p| {
            let q = *p - points[0];
            DVec2::new(q.dot(u), q.dot(v))
        })
        .collect();
    // Split constraints at all incident points before inserting any
    // diagonals. In particular, two triangles sharing an edge must both
    // see every point on that edge, even for a zero-length intersection.
    let mut edges = BTreeSet::new();
    lines.sort_unstable();
    lines.dedup();
    for (i, j) in lines {
        let (a, b) = (xy[i], xy[j]);
        let mut path: Vec<_> = (0..n)
            .filter(|&k| k == i || k == j || between(a, b, xy[k]))
            .collect();
        path.sort_by(|&x, &y| {
            a.distance_squared(xy[x])
                .total_cmp(&a.distance_squared(xy[y]))
        });
        for w in path.windows(2) {
            edges.insert(edge(w[0], w[1]));
        }
    }
    // A maximal straight-line graph in this convex domain triangulates
    // every bounded cell. Prefer shorter diagonals. Batch large faces to
    // avoid quadratic scratch storage.
    let mut candidates = Vec::new();
    for i in 0..n {
        for j in i + 1..n {
            if !edges.contains(&(i, j)) {
                let a = xy[i];
                let b = xy[j];
                // A diagonal skimming a third vertex can make an ear
                // whose orientation reverses on f32 rounding. Try all
                // well-resolved diagonals first, without moving any point.
                let near = xy.iter().any(|&p| {
                    (p - a).dot(p - b) < 0. && side(a, b, p).abs() <= 5e-7 * a.distance(b)
                });
                candidates.push((near, a.distance_squared(b), (i, j)));
            }
        }
        if i + 1 == n || candidates.len() >= 8192 {
            candidates.sort_unstable_by(|a, b| {
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2))
            });
            for (_, _, e) in candidates.drain(..) {
                if !edges.iter().any(|&f| crosses(&xy, e, f))
                    && !xy.iter().any(|&p| between(xy[e.0], xy[e.1], p))
                {
                    edges.insert(e);
                }
            }
        }
    }
    // Walk one step clockwise from the reverse edge, i.e. keep the
    // incident bounded face on the left. Emit each triangular cycle once.
    let mut adj = vec![Vec::new(); n];
    for &(i, j) in &edges {
        adj[i].push(j);
        adj[j].push(i);
    }
    for (i, list) in adj.iter_mut().enumerate() {
        let angle = |k: usize| {
            let p = xy[k] - xy[i];
            p.y.atan2(p.x)
        };
        list.sort_by(|&a, &b| angle(a).total_cmp(&angle(b)));
    }
    let mut out = Vec::new();
    for (j, list) in adj.iter().enumerate() {
        for (h, &i) in list.iter().enumerate() {
            let k = list[(h + list.len() - 1) % list.len()];
            if i < j && i < k && side(xy[i], xy[j], xy[k]) > 0. && edges.contains(&edge(i, k)) {
                out.push([points[i], points[j], points[k]]);
            }
        }
    }
    out
}

pub(super) fn split(a: &[Tri], b: &[Tri], op: Op) -> Vec<Tri> {
    let fa: Vec<_> = a.iter().map(Face::new).collect();
    let fb: Vec<_> = b.iter().map(Face::new).collect();
    let mut ca: Vec<_> = fa.iter().map(|_| Cuts::default()).collect();
    let mut cb: Vec<_> = fb.iter().map(|_| Cuts::default()).collect();
    let mut order: Vec<_> = (0..b.len()).collect();
    order.sort_by(|&i, &j| fb[i].lo.x.total_cmp(&fb[j].lo.x));
    for (i, x) in fa.iter().enumerate() {
        for &j in &order {
            let y = &fb[j];
            if y.lo.x > x.hi.x + EPS {
                break;
            }
            if (x.lo - y.hi).max_element() > EPS || (y.lo - x.hi).max_element() > EPS {
                continue;
            }
            pair(x, y, &mut ca[i], &mut cb[j], i, j);
        }
    }
    let mut out = Vec::new();
    for (src, dst, faces, others, cuts, from_a) in
        [(a, b, &fa, &fb, &ca, true), (b, a, &fb, &fa, &cb, false)]
    {
        let bbox = tris_bbox(dst);
        for (i, f) in faces.iter().enumerate() {
            for p in triangulate(f, &cuts[i]) {
                let center = (p[0] + p[1] + p[2]) / 3.;
                let same = cuts[i]
                    .coplanar
                    .iter()
                    .map(|&j| &others[j])
                    .find(|other| other.contains(center))
                    .map(|other| other.n.dot(f.n) > 0.);
                let inside = same.is_none() && point_inside(dst, bbox, center.to_array());
                if keep(op, from_a, inside, same) {
                    let tri = Tri {
                        p: p.map(|q| q.to_array()),
                        c: p.map(|q| f.color(&src[i], q)),
                    };
                    out.push(if !from_a && op == Op::Cut {
                        tri.flipped()
                    } else {
                        tri
                    });
                }
            }
        }
    }
    out
}
