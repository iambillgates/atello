//! Mesh CSG (boolean cut / intersect / union) — Atello v2.
//!
//! Original implementation, written for Atello. No external CSG code.
//!
//! # Algorithm
//!
//! Polygon-split + probe classification (a Goldfeather-style BSP CSG
//! without an explicit BSP tree):
//!
//! 1. Merge each input mesh's coplanar triangles into polygons (box
//!    faces become quads, cylinder caps become ngons). This step is
//!    what makes the output watertight: if splitting worked on
//!    triangles, the two sides of a shared edge would be subdivided by
//!    *different* triangulation diagonals (the wall face's diagonal
//!    crosses the door-jamb edge at a different point than the jamb
//!    face's diagonal does), so the edge would never match up. With
//!    polygons, every shared-edge endpoint is a triple-plane
//!    intersection, computed the same way on both sides.
//! 2. Split every polygon of `a` by every (deduplicated) plane of `a`
//!    and `b` combined, and vice versa, with Sutherland–Hodgman
//!    half-space clipping. Splitting by the union of both plane sets
//!    (not just the other mesh's) is what keeps chained booleans
//!    watertight: a fragment's extent along a shared edge can be
//!    bounded by a plane of its own mesh, and both sides need that
//!    vertex. After this, no fragment straddles the other solid's
//!    surface, so a single probe point classifies the whole fragment.
//! 3. Triangulate each fragment (ear clipping, so concave polygons
//!    from extrude caps work) and classify each triangle by a probe
//!    point just inside (or, for the cutter faces of a subtraction,
//!    just outside) its own solid, tested against the other solid
//!    with ray-casting parity. Probing from the fragment's own surface
//!    — rather than classifying the centroid directly — is what makes
//!    coplanar faces behave: a fragment lying in the other solid's
//!    surface plane is classified by which side its own solid sits on.
//! 4. Keep the fragments belonging to the result, flipping the
//!    cutter's faces for a subtraction, and rebuild an indexed mesh
//!    with flat normals (each output triangle's stored normal is its
//!    exact geometric normal, so renders never show black backfaces).
//!
//! All internal math is f64; inputs/outputs are f32 `Mesh` values.
//! A vertex-welding pass merges split points that agree to 0.1 mm so
//! shared edges are shared vertices, keeping the output watertight.
//!
//! The output is deterministic: merge order, triangulation diagonals
//! and fragment classification are pure functions of the input meshes
//! (sorted edge map, canonical triangulation, no hash iteration).
//! Per-vertex colours (`COLOR_0`) are preserved: split points
//! interpolate colours with the same factor as positions, and merges
//! never cross a colour boundary.
//!
//! # Scope / limits (honest)
//!
//! * Inputs must be closed, watertight, outward-facing triangle meshes
//!   (everything `geom.rs` produces qualifies). Open or self-intersecting
//!   input gives undefined output.
//! * Output normals are flat (faceted). A smooth cylinder/sphere that
//!   goes through CSG comes out flat-shaded — that is what guarantees
//!   stored normals match geometric normals exactly.
//! * Coplanar overlapping faces are handled for all three ops: the
//!   shared patch is triangulated identically on both sides (canonical
//!   triangulation — the same polygon up to rotation / winding gives
//!   the same diagonals), so coincident duplicates are exact and are
//!   removed by the output dedup; for `union`, a second probe just
//!   outside the fragment's own solid drops interior faces lying in
//!   the other solid's surface plane. A cutter face exactly flush
//!   with (touching, not overlapping) a target face is the same
//!   coplanar case.
//! * Very thin features (< ~0.2 mm) are below the probe/weld epsilons
//!   and are not supported.

use crate::mesh::Mesh;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Distance (metres) below which a vertex counts as lying in a plane.
const PLANE_EPS: f64 = 1e-7;
/// Probe offset (metres) from a fragment's surface when classifying it.
/// Must be >> PLANE_EPS and << the smallest real feature.
const PROBE_EPS: f64 = 1e-4;
/// Weld tolerance (metres): split points closer than this are one vertex.
const WELD_TOL: f64 = 1e-4;
/// |Newell vector| (= 2 * area) below which a polygon/triangle is
/// degenerate and dropped.
const MIN_AREA2: f64 = 1e-12;

// ---------------------------------------------------------------------------
// Small f64 vector helpers
// ---------------------------------------------------------------------------

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn normalize(a: V3) -> V3 {
    let l = len(a);
    if l > 1e-18 {
        scale(a, 1.0 / l)
    } else {
        [0.0, 0.0, 0.0]
    }
}

/// Newell normal of a polygon (magnitude = 2 * area, direction = the
/// polygon's geometric normal). Zero for a degenerate polygon.
fn newell(poly: &[Vert]) -> V3 {
    let mut n = [0.0; 3];
    for i in 0..poly.len() {
        let a = poly[i].p;
        let b = poly[(i + 1) % poly.len()].p;
        let c = cross(a, b);
        n[0] += c[0];
        n[1] += c[1];
        n[2] += c[2];
    }
    n
}

// ---------------------------------------------------------------------------
// Triangles in f64 working space (positions in f64; per-vertex colours
// ride along in f32 sRGB so CSG preserves COLOR_0 — see `Vert` below)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Tri {
    p: [V3; 3],
    c: [[f32; 3]; 3],
}

impl Tri {
    fn centroid(&self) -> V3 {
        scale(add(add(self.p[0], self.p[1]), self.p[2]), 1.0 / 3.0)
    }

    /// Geometric (unit) normal from the winding. Zero vector if degenerate.
    fn normal(&self) -> V3 {
        normalize(cross(sub(self.p[1], self.p[0]), sub(self.p[2], self.p[0])))
    }

    /// Twice the area magnitude (|cross|) — 0 for degenerate.
    fn area2(&self) -> f64 {
        len(cross(sub(self.p[1], self.p[0]), sub(self.p[2], self.p[0])))
    }

    fn flipped(&self) -> Tri {
        Tri {
            p: [self.p[0], self.p[2], self.p[1]],
            c: [self.c[0], self.c[2], self.c[1]],
        }
    }
}

fn mesh_tris(m: &Mesh) -> Vec<Tri> {
    let mut out = Vec::with_capacity(m.face_count());
    let has_colors = !m.colors.is_empty();
    for t in m.indices.chunks_exact(3) {
        let p = [
            f32_to_v3(m.positions[t[0] as usize]),
            f32_to_v3(m.positions[t[1] as usize]),
            f32_to_v3(m.positions[t[2] as usize]),
        ];
        let c = if has_colors {
            [
                m.colors[t[0] as usize],
                m.colors[t[1] as usize],
                m.colors[t[2] as usize],
            ]
        } else {
            [[1.0, 1.0, 1.0]; 3]
        };
        let tri = Tri { p, c };
        if tri.area2() > MIN_AREA2 {
            out.push(tri);
        }
    }
    out
}

fn f32_to_v3(p: [f32; 3]) -> V3 {
    [p[0] as f64, p[1] as f64, p[2] as f64]
}

fn v3_to_f32(p: V3) -> [f32; 3] {
    [p[0] as f32, p[1] as f32, p[2] as f32]
}

fn tris_bbox(tris: &[Tri]) -> Option<(V3, V3)> {
    if tris.is_empty() {
        return None;
    }
    let mut lo = tris[0].p[0];
    let mut hi = tris[0].p[0];
    for t in tris {
        for p in t.p {
            for i in 0..3 {
                if p[i] < lo[i] {
                    lo[i] = p[i];
                }
                if p[i] > hi[i] {
                    hi[i] = p[i];
                }
            }
        }
    }
    Some((lo, hi))
}

fn bboxes_disjoint(a: (V3, V3), b: (V3, V3)) -> bool {
    a.0[0] > b.1[0] || b.0[0] > a.1[0] || a.0[1] > b.1[1] || b.0[1] > a.1[1] || a.0[2] > b.1[2]
        || b.0[2] > a.1[2]
}

// ---------------------------------------------------------------------------
// Polygons: merge coplanar triangles, split, triangulate
// ---------------------------------------------------------------------------

/// One polygon vertex: a position plus its per-vertex colour (f32 sRGB).
/// Colours ride along through merging, splitting (linearly interpolated
/// at split points, same factor as the position) and triangulation, so
/// CSG preserves the input's COLOR_0. A vertex with no input colour
/// carries white [1,1,1] (no change — it multiplies the material colour).
#[derive(Clone, Copy, Debug)]
struct Vert {
    p: V3,
    c: [f32; 3],
}

/// A polygon is an ordered vertex loop (no duplicate consecutive
/// vertices). Triangles are polygons of 3 vertices.
type Poly = Vec<Vert>;

fn vertex_key(p: V3) -> (u64, u64, u64) {
    (p[0].to_bits(), p[1].to_bits(), p[2].to_bits())
}

/// Two colours agree when every channel is within weld tolerance.
/// (Split-point colours computed by different clip paths can differ in
/// the last bits; palette colours differ by far more than this.)
fn color_close(a: [f32; 3], b: [f32; 3]) -> bool {
    (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3 && (a[2] - b[2]).abs() < 1e-3
}

fn lerp_color(a: [f32; 3], b: [f32; 3], t: f64) -> [f32; 3] {
    let t = t as f32;
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Quantised plane key: (normal * 1000, d * 1000). Two triangles of one
/// flat face agree far tighter than 1 mm; distinct faces do not.
fn plane_key(n: V3, d: f64) -> (i64, i64, i64, i64) {
    (
        (n[0] * 1000.0).round() as i64,
        (n[1] * 1000.0).round() as i64,
        (n[2] * 1000.0).round() as i64,
        (d * 1000.0).round() as i64,
    )
}

fn poly_plane_key(poly: &Poly) -> Option<(i64, i64, i64, i64)> {
    let n = normalize(newell(poly));
    if len(n) < 0.5 {
        return None;
    }
    Some(plane_key(n, dot(n, poly[0].p)))
}

fn rotate_to(poly: &Poly, start: usize) -> Poly {
    let n = poly.len();
    (0..n).map(|k| poly[(start + k) % n]).collect()
}

/// Do polygons `a` and `b` share a vertex other than the two endpoints
/// of `a`'s edge at `ia`? Such a shared vertex would be repeated in the
/// merged boundary, pinching the polygon (non-simple), which ear
/// clipping cannot triangulate reliably — it stalls and silently drops
/// the remainder, leaving holes. Only merge pairs that share exactly
/// the one edge.
fn shares_extra_vertex(a: &Poly, ia: usize, b: &Poly) -> bool {
    let ua = vertex_key(a[ia].p);
    let va = vertex_key(a[(ia + 1) % a.len()].p);
    for p in a.iter() {
        let k = vertex_key(p.p);
        if k == ua || k == va {
            continue;
        }
        if b.iter().any(|q| vertex_key(q.p) == k) {
            return true;
        }
    }
    false
}
/// Merge coplanar triangles that share an edge into polygons, greedily.
/// Only merges pairs whose shared edge is traversed in opposite
/// directions (a real manifold adjacency) and whose planes agree.
///
/// Determinism: the edge map is a `BTreeMap`, so the merge order is a
/// pure function of the input triangles. (A `HashMap` here made the
/// output vary run to run — Rust's `HashMap` seeds per instance — and
/// different merge orders triangulated differently.) Pairs that would
/// pinch the polygon (sharing a vertex beyond the shared edge) are
/// skipped: merging them produces a non-simple polygon that ear
/// clipping cannot finish, silently dropping triangles (holes).
fn merge_polys(tris: &[Tri]) -> Vec<Poly> {
    let mut polys: Vec<Option<Poly>> = tris
        .iter()
        .map(|t| {
            Some(
                t.p.iter()
                    .zip(t.c.iter())
                    .map(|(&p, &c)| Vert { p, c })
                    .collect(),
            )
        })
        .collect();
    loop {
        // Edge map: sorted vertex-key pair -> (poly, edge start, forward?)
        // "forward" means the poly traverses the edge from the smaller
        // key to the larger key. A BTreeMap (not HashMap) keeps the
        // iteration order — and therefore the merge order — deterministic.
        let mut map: BTreeMap<((u64, u64, u64), (u64, u64, u64)), Vec<(usize, usize, bool)>> =
            BTreeMap::new();
        for (pi, poly) in polys.iter().enumerate() {
            let Some(poly) = poly else { continue };
            for i in 0..poly.len() {
                let a = vertex_key(poly[i].p);
                let b = vertex_key(poly[(i + 1) % poly.len()].p);
                if a == b {
                    continue;
                }
                let (key, fwd) = if a < b { ((a, b), true) } else { ((b, a), false) };
                map.entry(key).or_default().push((pi, i, fwd));
            }
        }
        // Find one mergeable pair (first in deterministic edge order).
        let mut merge: Option<(usize, usize, usize, usize)> = None; // (pa, ia, pb, ib)
        'search: for entries in map.values() {
            if entries.len() < 2 {
                continue;
            }
            for x in 0..entries.len() {
                for y in x + 1..entries.len() {
                    let (pa, ia, fa) = entries[x];
                    let (pb, ib, fb) = entries[y];
                    if pa == pb || fa == fb {
                        continue; // same polygon, or same direction
                    }
                    let (Some(a), Some(b)) = (&polys[pa], &polys[pb]) else {
                        continue;
                    };
                    // Coplanar?
                    match (poly_plane_key(a), poly_plane_key(b)) {
                        (Some(ka), Some(kb)) if ka == kb => {}
                        _ => continue,
                    }
                    // Pinched? Sharing a vertex beyond the shared edge
                    // would repeat it in the merged boundary.
                    if shares_extra_vertex(a, ia, b) {
                        continue;
                    }
                    // Colour break? The shared edge's endpoints must
                    // carry the same colour on both sides, or merging
                    // would smear a colour boundary across the new
                    // triangulation (e.g. two array copies touching).
                    // Mismatched colours stay as separate polygons.
                    if !color_close(a[ia].c, b[(ib + 1) % b.len()].c)
                        || !color_close(a[(ia + 1) % a.len()].c, b[ib].c)
                    {
                        continue;
                    }
                    merge = Some((pa, ia, pb, ib));
                    break 'search;
                }
            }
        }
        let Some((pa, ia, pb, ib)) = merge else {
            break;
        };
        // Poly A has edge u -> v at ia (u = A[ia], v = A[ia+1]).
        // Poly B has edge v -> u at ib. Merged boundary: A from v around
        // to u, then B from u around to v.
        let a = polys[pa].take().unwrap();
        let b = polys[pb].take().unwrap();
        let na = a.len();
        let nb = b.len();
        debug_assert_eq!(vertex_key(a[ia].p), vertex_key(b[(ib + 1) % nb].p));
        debug_assert_eq!(vertex_key(a[(ia + 1) % na].p), vertex_key(b[ib].p));
        let a2 = rotate_to(&a, (ia + 1) % na); // starts at v, ends at u
        let b2 = rotate_to(&b, (ib + 1) % nb); // starts at u, ends at v
        let mut m = a2;
        m.extend_from_slice(&b2[1..b2.len() - 1]);
        // Drop consecutive duplicates (defensive; should not occur).
        m.dedup_by(|x, y| vertex_key(x.p) == vertex_key(y.p));
        polys[pa] = Some(m);
        // polys[pb] stays None.
    }
    polys.into_iter().flatten().collect()
}

/// A plane `n·p = d` (unit normal).
#[derive(Clone, Copy, Debug)]
struct Plane {
    n: V3,
    d: f64,
}

/// The planes of a set of polygons (one per non-degenerate polygon;
/// duplicates are possible — the caller dedups by plane key).
fn planes_of(polys: &[Poly]) -> Vec<Plane> {
    let mut out = Vec::new();
    for poly in polys {
        let n = normalize(newell(poly));
        if len(n) < 0.5 {
            continue;
        }
        out.push(Plane {
            n,
            d: dot(n, poly[0].p),
        });
    }
    out
}

/// Split a polygon by a plane into its front (`n·p > d`) and back
/// (`n·p < d`) halves (Sutherland–Hodgman). Vertices on the plane go
/// into both halves, so the shared edge is computed identically on
/// both sides. Split-point colours are interpolated with the same
/// factor as the position. A polygon lying entirely in the plane is
/// returned as the front half only.
fn clip_poly(poly: &Poly, plane: &Plane) -> (Poly, Poly) {
    let dist = |p: V3| -> f64 { dot(plane.n, p) - plane.d };
    let mut front: Poly = Vec::new();
    let mut back: Poly = Vec::new();
    if poly.is_empty() {
        return (front, back);
    }
    let mut all_on = true;
    for v in poly {
        if dist(v.p).abs() > PLANE_EPS {
            all_on = false;
            break;
        }
    }
    if all_on {
        return (poly.clone(), back);
    }
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let da = dist(a.p);
        let db = dist(b.p);
        let a_front = da > PLANE_EPS;
        let a_back = da < -PLANE_EPS;
        let b_front = db > PLANE_EPS;
        let b_back = db < -PLANE_EPS;
        // Emit `a` into the halves it belongs to (an on-plane vertex
        // belongs to both).
        if !a_back {
            front.push(a);
        }
        if !a_front {
            back.push(a);
        }
        // Crossing? Emit the intersection into both halves.
        if (a_front && b_back) || (a_back && b_front) {
            let t = da / (da - db);
            let v = Vert {
                p: add(a.p, scale(sub(b.p, a.p), t)),
                c: lerp_color(a.c, b.c, t),
            };
            front.push(v);
            back.push(v);
        }
    }
    (front, back)
}

/// Split every polygon by every plane, dropping zero-area slivers
/// (|Newell| ≤ MIN_AREA2, i.e. area ≤ 5e-13 m²) as they arise. The
/// resulting fragments never straddle any of the given planes.
fn split_all(polys: &[Poly], planes: &[Plane]) -> Vec<Poly> {
    let mut frags: Vec<Poly> = polys.to_vec();
    for plane in planes {
        let mut next: Vec<Poly> = Vec::new();
        for poly in frags {
            let (front, back) = clip_poly(&poly, plane);
            if front.len() >= 3 && len(newell(&front)) > MIN_AREA2 {
                next.push(front);
            }
            if back.len() >= 3 && len(newell(&back)) > MIN_AREA2 {
                next.push(back);
            }
        }
        frags = next;
    }
    frags
}

/// Signed area of a 2D polygon (shoelace). Positive when the vertices
/// run counter-clockwise.
fn signed_area_2d(poly: &[[f64; 2]]) -> f64 {
    let mut s = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        s += a[0] * b[1] - b[0] * a[1];
    }
    s / 2.0
}

/// Is `p` inside triangle `abc` (CCW)? A point exactly on an edge
/// counts as inside — it must block the ear, or a vertex lying on an
/// ear's edge would be cut across and the remaining polygon would no
/// longer cover the ear's area.
fn point_in_triangle_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let d1 = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let d2 = (c[0] - b[0]) * (p[1] - b[1]) - (c[1] - b[1]) * (p[0] - b[0]);
    let d3 = (a[0] - c[0]) * (p[1] - c[1]) - (a[1] - c[1]) * (p[0] - c[0]);
    d1 >= -1e-12 && d2 >= -1e-12 && d3 >= -1e-12
}

fn seg_intersects_2d(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let orient = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| -> f64 {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let on_seg = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| -> bool {
        orient(p, q, r).abs() <= 1e-12
            && q[0] >= p[0].min(r[0]) - 1e-9
            && q[0] <= p[0].max(r[0]) + 1e-9
            && q[1] >= p[1].min(r[1]) - 1e-9
            && q[1] <= p[1].max(r[1]) + 1e-9
    };
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    if ((o1 > 1e-12 && o2 < -1e-12) || (o1 < -1e-12 && o2 > 1e-12))
        && ((o3 > 1e-12 && o4 < -1e-12) || (o3 < -1e-12 && o4 > 1e-12))
    {
        return true; // proper crossing
    }
    if o1.abs() <= 1e-12 && on_seg(a, c, b) {
        return true;
    }
    if o2.abs() <= 1e-12 && on_seg(a, d, b) {
        return true;
    }
    if o3.abs() <= 1e-12 && on_seg(c, a, d) {
        return true;
    }
    if o4.abs() <= 1e-12 && on_seg(c, b, d) {
        return true;
    }
    false
}

/// Ray-casting point-in-polygon test (2D). `p` must not lie on an edge.
fn point_in_poly_2d(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if x > p[0] {
                inside = !inside;
            }
        }
    }
    inside
}

/// Find a valid interior diagonal of the simple polygon `w` (positions
/// into `pts`): a pair of non-adjacent vertices whose open segment
/// contains no other vertex, touches no polygon edge except at its
/// endpoints, and whose midpoint lies inside the polygon. Returns the
/// positions `(p, q)` into `w`, or `None`. Deterministic scan order.
fn find_diagonal(pts: &[[f64; 2]], w: &[usize]) -> Option<(usize, usize)> {
    let len = w.len();
    if len < 4 {
        return None;
    }
    let wpts: Vec<[f64; 2]> = w.iter().map(|&i| pts[i]).collect();
    for p in 0..len {
        for q in p + 2..len {
            if p == 0 && q == len - 1 {
                continue; // adjacent (closing edge), not a diagonal
            }
            let a = wpts[p];
            let b = wpts[q];
            // (1) No other vertex on the open segment.
            let mut blocked = false;
            for (r, &v) in wpts.iter().enumerate() {
                if r == p || r == q {
                    continue;
                }
                let orient = (b[0] - a[0]) * (v[1] - a[1]) - (b[1] - a[1]) * (v[0] - a[0]);
                if orient.abs() <= 1e-9
                    && v[0] >= a[0].min(b[0]) - 1e-9
                    && v[0] <= a[0].max(b[0]) + 1e-9
                    && v[1] >= a[1].min(b[1]) - 1e-9
                    && v[1] <= a[1].max(b[1]) + 1e-9
                {
                    blocked = true;
                    break;
                }
            }
            if blocked {
                continue;
            }
            // (2) The segment must not touch any polygon edge except
            // the four edges incident to its endpoints.
            for e in 0..len {
                let e0 = e;
                let e1 = (e + 1) % len;
                if e0 == p || e1 == p || e0 == q || e1 == q {
                    continue;
                }
                if seg_intersects_2d(a, b, wpts[e0], wpts[e1]) {
                    blocked = true;
                    break;
                }
            }
            if blocked {
                continue;
            }
            // (3) Midpoint strictly inside the polygon.
            let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            if point_in_poly_2d(mid, &wpts) {
                return Some((p, q));
            }
        }
    }
    None
}

/// Triangulate a simple polygon by ear clipping. Returns triangle index
/// triples into `poly`. Falls back to a fan if the polygon is degenerate.
fn triangulate_2d(poly: &[[f64; 2]]) -> Vec<[usize; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[0, 1, 2]];
    }
    let orig: Vec<usize> = (0..n).collect();
    triangulate_mapped(poly, &orig)
}

/// Triangulate a simple polygon given by 2D points `pts` (cyclic order),
/// returning triangles as indices into `orig` (parallel to `pts`).
///
/// Canonical: the working order is CCW starting at the
/// lexicographically smallest point, so the same polygon (up to
/// rotation / winding) always triangulates along the same diagonals.
/// The two sides of a coplanar shared patch therefore agree, and the
/// output dedup removes the coincident duplicate.
///
/// If ear clipping stalls — a vertex lying exactly on an ear's edge
/// blocks every ear — the polygon is split along a valid interior
/// diagonal and each half is triangulated recursively, so no triangle
/// is ever silently dropped (a stall used to leave a hole).
fn triangulate_mapped(pts: &[[f64; 2]], orig: &[usize]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[orig[0], orig[1], orig[2]]];
    }
    // Work on a CCW copy, canonically rotated to the smallest point.
    let mut w: Vec<usize> = (0..n).collect();
    if signed_area_2d(pts) < 0.0 {
        w.reverse();
    }
    let start = w
        .iter()
        .enumerate()
        .min_by(|(_, &a), (_, &b)| {
            pts[a]
                .partial_cmp(&pts[b])
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        })
        .map(|(k, _)| k)
        .unwrap_or(0);
    w.rotate_left(start);
    let mut tris: Vec<[usize; 3]> = Vec::new();
    let mut guard = 0;
    while w.len() > 3 && guard < n * n {
        guard += 1;
        let len = w.len();
        let mut clipped = false;
        for k in 0..len {
            let i0 = w[(k + len - 1) % len];
            let i1 = w[k];
            let i2 = w[(k + 1) % len];
            let a = pts[i0];
            let b = pts[i1];
            let c = pts[i2];
            // Convex? (CCW turn)
            let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if cross <= 1e-12 {
                continue;
            }
            // Any other vertex inside triangle abc?
            let mut inside = false;
            for &j in &w {
                if j == i0 || j == i1 || j == i2 {
                    continue;
                }
                if point_in_triangle_2d(pts[j], a, b, c) {
                    inside = true;
                    break;
                }
            }
            if inside {
                continue;
            }
            tris.push([orig[i0], orig[i1], orig[i2]]);
            w.remove(k);
            clipped = true;
            break;
        }
        if clipped {
            continue;
        }
        // Stalled: no ear found in a full pass. Split along a valid
        // interior diagonal and triangulate each half recursively.
        if let Some((p, q)) = find_diagonal(pts, &w) {
            let w1: Vec<usize> = w[p..=q].to_vec();
            let mut w2: Vec<usize> = w[q..].to_vec();
            w2.extend_from_slice(&w[..=p]);
            let (pts1, orig1): (Vec<[f64; 2]>, Vec<usize>) =
                w1.iter().map(|&i| (pts[i], orig[i])).unzip();
            let (pts2, orig2): (Vec<[f64; 2]>, Vec<usize>) =
                w2.iter().map(|&i| (pts[i], orig[i])).unzip();
            tris.extend(triangulate_mapped(&pts1, &orig1));
            tris.extend(triangulate_mapped(&pts2, &orig2));
            return tris;
        }
        break; // no valid diagonal (degenerate input): fall through
    }
    if w.len() == 3 {
        tris.push([orig[w[0]], orig[w[1]], orig[w[2]]]);
    } else if tris.is_empty() {
        // Degenerate fallback: fan from vertex 0.
        for i in 1..n - 1 {
            tris.push([orig[0], orig[i], orig[i + 1]]);
        }
    }
    // Otherwise ear clipping got stuck with >3 vertices left and no
    // valid diagonal (degenerate input): the remainder is dropped.
    // This cannot happen for simple polygons from this pipeline
    // (a simple polygon always has a valid diagonal).
    tris
}

/// Triangulate one fragment polygon into triangles with the polygon's
/// winding (geometric normal preserved). Per-vertex colours ride along.
fn triangulate_poly(poly: &Poly) -> Vec<Tri> {
    // Clean: drop consecutive duplicates and collinear vertices.
    let mut clean: Poly = Vec::with_capacity(poly.len());
    for &p in poly {
        if let Some(&last) = clean.last() {
            if len(sub(p.p, last.p)) < 1e-9 {
                continue;
            }
        }
        clean.push(p);
    }
    if clean.len() > 1 && len(sub(clean[0].p, clean[clean.len() - 1].p)) < 1e-9 {
        clean.pop();
    }
    if clean.len() < 3 {
        return Vec::new();
    }
    // Drop collinear vertices (keep the polygon simple for ear clipping).
    let mut simp: Poly = Vec::with_capacity(clean.len());
    let n = clean.len();
    for i in 0..n {
        let a = clean[(i + n - 1) % n];
        let b = clean[i];
        let c = clean[(i + 1) % n];
        let cr = cross(sub(b.p, a.p), sub(c.p, b.p));
        if len(cr) > 1e-12 {
            simp.push(b);
        }
    }
    if simp.len() < 3 {
        return Vec::new();
    }
    let nrm = normalize(newell(&simp));
    if len(nrm) < 0.5 {
        return Vec::new();
    }
    // Project onto the dominant plane (drop the largest-|normal| axis).
    let ax = nrm[0].abs();
    let ay = nrm[1].abs();
    let az = nrm[2].abs();
    let proj = |p: V3| -> [f64; 2] {
        if ax >= ay && ax >= az {
            [p[1], p[2]]
        } else if ay >= az {
            [p[0], p[2]]
        } else {
            [p[0], p[1]]
        }
    };
    let pts: Vec<[f64; 2]> = simp.iter().map(|v| proj(v.p)).collect();
    let mut out = Vec::new();
    for [i0, i1, i2] in triangulate_2d(&pts) {
        let t = Tri {
            p: [simp[i0].p, simp[i1].p, simp[i2].p],
            c: [simp[i0].c, simp[i1].c, simp[i2].c],
        };
        if t.area2() <= MIN_AREA2 {
            continue;
        }
        // Ear clipping works in the projected CCW orientation, which may
        // be opposite to the 3D polygon's winding: flip if needed.
        if dot(t.normal(), nrm) < 0.0 {
            out.push(t.flipped());
        } else {
            out.push(t);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Point-in-solid (ray-casting parity, f64, generic ray directions)
// ---------------------------------------------------------------------------

/// Ray / triangle intersection (Möller–Trumbore). Returns the ray
/// parameter `t` on a hit, or `None`. `near_edge` is set when the hit
/// lands within `EDGE_TOL` of a triangle edge — such a hit is ambiguous
/// for parity counting (the ray may graze a shared edge).
fn ray_tri(origin: V3, dir: V3, tri: &Tri, near_edge: &mut bool) -> Option<f64> {
    const EDGE_TOL: f64 = 1e-7;
    let e1 = sub(tri.p[1], tri.p[0]);
    let e2 = sub(tri.p[2], tri.p[0]);
    let pv = cross(dir, e2);
    let det = dot(e1, pv);
    if det.abs() < 1e-14 {
        return None; // ray parallel to the triangle
    }
    let inv = 1.0 / det;
    let tv = sub(origin, tri.p[0]);
    let u = dot(tv, pv) * inv;
    if u < -1e-9 || u > 1.0 + 1e-9 {
        return None;
    }
    let qv = cross(tv, e1);
    let v = dot(dir, qv) * inv;
    if v < -1e-9 || u + v > 1.0 + 1e-9 {
        return None;
    }
    let t = dot(e2, qv) * inv;
    if t <= 1e-9 {
        return None; // behind the origin, or starting on the surface
    }
    if u < EDGE_TOL || v < EDGE_TOL || u + v > 1.0 - EDGE_TOL {
        *near_edge = true;
    }
    Some(t)
}

/// Count ray hits, or `None` if any hit is ambiguous (near an edge).
fn ray_hit_count(tris: &[Tri], origin: V3, dir: V3) -> Option<usize> {
    let mut count = 0usize;
    let mut ambiguous = false;
    for t in tris {
        if ray_tri(origin, dir, t, &mut ambiguous).is_some() {
            count += 1;
        }
    }
    if ambiguous {
        None
    } else {
        Some(count)
    }
}

fn point_inside(tris: &[Tri], bbox: Option<(V3, V3)>, p: V3) -> bool {
    // Outside the bounding box => definitely outside.
    if let Some((lo, hi)) = bbox {
        if p[0] < lo[0] || p[0] > hi[0] || p[1] < lo[1] || p[1] > hi[1] || p[2] < lo[2]
            || p[2] > hi[2]
        {
            return false;
        }
    }
    // Generic (irrational-ish) ray directions: an axis-aligned ray would
    // graze box edges; these do not line up with any primitive feature.
    const DIRS: [V3; 3] = [
        [1.0, 0.317_31, 0.173_205],
        [0.211_325, 1.0, 0.419_523],
        [0.173_205, 0.419_523, 1.0],
    ];
    for d in DIRS {
        let dir = normalize(d);
        if let Some(count) = ray_hit_count(tris, p, dir) {
            return count % 2 == 1;
        }
    }
    // All directions ambiguous (essentially impossible for real input):
    // fall back to the first direction's raw count.
    match ray_hit_count(tris, p, normalize(DIRS[0])) {
        Some(count) => count % 2 == 1,
        None => false,
    }
}

// ---------------------------------------------------------------------------
// Output assembly: flat normals + vertex welding + duplicate removal
// ---------------------------------------------------------------------------

/// Planar UVs from the dominant axis of the normal — the same convention
/// as `Mesh::push_tri`, so UVs are a deterministic function of position
/// and normal and agree across shared vertices.
fn planar_uv(p: V3, n: [f32; 3]) -> [f32; 2] {
    let ax = n[0].abs();
    let ay = n[1].abs();
    if ax >= ay && ax >= n[2].abs() {
        [p[1] as f32, p[2] as f32]
    } else if ay >= n[2].abs() {
        [p[0] as f32, p[2] as f32]
    } else {
        [p[0] as f32, p[1] as f32]
    }
}

struct Builder {
    mesh: Mesh,
    grid: HashMap<(i64, i64, i64), Vec<u32>>,
    seen_tris: HashSet<(u32, u32, u32)>,
    /// True when either input carried per-vertex colours: the output
    /// then carries one colour per vertex too (white where an input
    /// had none — same convention as `Mesh::append`).
    has_colors: bool,
}

impl Builder {
    fn new(has_colors: bool) -> Self {
        Builder {
            mesh: Mesh::new(),
            grid: HashMap::new(),
            seen_tris: HashSet::new(),
            has_colors,
        }
    }

    fn cell(p: V3) -> (i64, i64, i64) {
        (
            (p[0] / WELD_TOL).floor() as i64,
            (p[1] / WELD_TOL).floor() as i64,
            (p[2] / WELD_TOL).floor() as i64,
        )
    }

    /// Find an existing vertex within weld tolerance with a matching
    /// normal, UV and colour, or create a new one. (A colour break is
    /// like a normal break: the two sides need separate vertices, or
    /// the shared vertex could only carry one colour.)
    fn vertex(&mut self, p: V3, n: [f32; 3], uv: [f32; 2], c: [f32; 3]) -> u32 {
        let (cx, cy, cz) = Self::cell(p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let key = (cx + dx, cy + dy, cz + dz);
                    if let Some(cands) = self.grid.get(&key) {
                        for &idx in cands {
                            let q = self.mesh.positions[idx as usize];
                            let qn = self.mesh.normals[idx as usize];
                            let quv = self.mesh.uvs[idx as usize];
                            let dp = [
                                (q[0] as f64 - p[0]).abs(),
                                (q[1] as f64 - p[1]).abs(),
                                (q[2] as f64 - p[2]).abs(),
                            ];
                            let color_ok = if self.has_colors {
                                color_close(self.mesh.colors[idx as usize], c)
                            } else {
                                true
                            };
                            if dp[0] <= WELD_TOL && dp[1] <= WELD_TOL && dp[2] <= WELD_TOL
                                && (qn[0] - n[0]).abs() < 1e-3
                                && (qn[1] - n[1]).abs() < 1e-3
                                && (qn[2] - n[2]).abs() < 1e-3
                                && (quv[0] - uv[0]).abs() < 1e-3
                                && (quv[1] - uv[1]).abs() < 1e-3
                                && color_ok
                            {
                                return idx;
                            }
                        }
                    }
                }
            }
        }
        let idx = if self.has_colors {
            self.mesh.push_vert_c(v3_to_f32(p), n, uv, c)
        } else {
            self.mesh.push_vert(v3_to_f32(p), n, uv)
        };
        self.grid.entry((cx, cy, cz)).or_default().push(idx);
        idx
    }

    /// Push one triangle with its exact geometric normal. Drops
    /// degenerate triangles and exact duplicates (same vertices, same
    /// winding — the coplanar shared-face case in intersect/union).
    fn push(&mut self, tri: &Tri) {
        if tri.area2() <= MIN_AREA2 {
            return;
        }
        let n64 = tri.normal();
        if len(n64) < 0.5 {
            return;
        }
        let n = v3_to_f32(n64);
        let mut idx = [0u32; 3];
        for (i, &p) in tri.p.iter().enumerate() {
            idx[i] = self.vertex(p, n, planar_uv(p, n), tri.c[i]);
        }
        if idx[0] == idx[1] || idx[1] == idx[2] || idx[2] == idx[0] {
            return; // welding collapsed the triangle
        }
        // Canonical rotation: the lexicographically smallest rotation of
        // (a, b, c). Same winding + same vertices => same key.
        let rots = [
            (idx[0], idx[1], idx[2]),
            (idx[1], idx[2], idx[0]),
            (idx[2], idx[0], idx[1]),
        ];
        let key = *rots.iter().min().unwrap();
        if !self.seen_tris.insert(key) {
            return; // exact duplicate triangle
        }
        self.mesh.push_tri_idx(idx[0], idx[1], idx[2]);
    }

    fn finish(self) -> Mesh {
        self.mesh
    }
}

// ---------------------------------------------------------------------------
// Boolean core
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Op {
    Cut,
    Intersect,
    Union,
}

fn boolean(a: &Mesh, b: &Mesh, op: Op) -> Mesh {
    let tris_a = mesh_tris(a);
    let tris_b = mesh_tris(b);

    // Empty-input rules.
    match op {
        Op::Cut => {
            if tris_a.is_empty() {
                return Mesh::new();
            }
            if tris_b.is_empty() {
                return a.clone();
            }
        }
        Op::Intersect => {
            if tris_a.is_empty() || tris_b.is_empty() {
                return Mesh::new();
            }
        }
        Op::Union => {
            if tris_a.is_empty() {
                return b.clone();
            }
            if tris_b.is_empty() {
                return a.clone();
            }
        }
    }

    // Bounding-box fast path: disjoint solids.
    if let (Some(bba), Some(bbb)) = (tris_bbox(&tris_a), tris_bbox(&tris_b)) {
        if bboxes_disjoint(bba, bbb) {
            return match op {
                Op::Cut => a.clone(),
                Op::Intersect => Mesh::new(),
                Op::Union => {
                    let mut m = a.clone();
                    m.append(b);
                    m
                }
            };
        }
    }

    let bbox_a = tris_bbox(&tris_a);
    let bbox_b = tris_bbox(&tris_b);

    // Merge coplanar triangles into polygons, then split each side by
    // the UNION of both meshes' planes. The union matters: a fragment's
    // extent along a shared edge can be bounded by a plane of its OWN
    // mesh (e.g. in a chained cut, the door-top plane z=2.2 bounds the
    // window jamb's edge, while the wall face would only ever see the
    // window cutter's planes). Splitting both sides by every plane
    // makes every shared-edge endpoint a triple-plane intersection
    // computed the same way on both sides, which is what keeps chained
    // booleans watertight.
    let polys_a = merge_polys(&tris_a);
    let polys_b = merge_polys(&tris_b);
    let planes = {
        let mut seen: HashSet<(i64, i64, i64, i64)> = HashSet::new();
        let mut all = Vec::new();
        for p in planes_of(&polys_a).into_iter().chain(planes_of(&polys_b)) {
            if seen.insert(plane_key(p.n, p.d)) {
                all.push(p);
            }
        }
        all
    };
    let frags_a = split_all(&polys_a, &planes);
    let frags_b = split_all(&polys_b, &planes);

    // Per-vertex colours are preserved when either input carries them
    // (white where an input had none — same convention as Mesh::append).
    let has_colors = !a.colors.is_empty() || !b.colors.is_empty();
    let mut out = Builder::new(has_colors);

    // Fragments of a: probe just INSIDE a (centroid - n*eps), test vs b.
    // Each fragment is triangulated first so the probe point is a real
    // interior point of the fragment (safe for concave fragments).
    for frag in &frags_a {
        for f in triangulate_poly(frag) {
            let n = f.normal();
            if len(n) < 0.5 {
                continue;
            }
            let probe = add(f.centroid(), scale(n, -PROBE_EPS));
            let inside_b = point_inside(&tris_b, bbox_b, probe);
            let keep = match op {
                Op::Cut => !inside_b,
                Op::Intersect => inside_b,
                // Union needs a second probe just OUTSIDE a: a fragment
                // lying in b's surface plane with b on the outside is an
                // interior face of the union, not its boundary (the
                // coplanar shared-patch case). The inside probe alone
                // cannot tell it apart from a genuine boundary face.
                Op::Union => {
                    if inside_b {
                        false
                    } else {
                        let probe_out = add(f.centroid(), scale(n, PROBE_EPS));
                        !point_inside(&tris_b, bbox_b, probe_out)
                    }
                }
            };
            if keep {
                out.push(&f);
            }
        }
    }

    // Fragments of b. Cut probes just OUTSIDE b (the exposed cutter face
    // is the side of b's surface that faces away from b's interior, and
    // it belongs to a-b only where that outside is inside a). Intersect
    // and union probe just INSIDE b.
    for frag in &frags_b {
        for g in triangulate_poly(frag) {
            let n = g.normal();
            if len(n) < 0.5 {
                continue;
            }
            let keep = match op {
                Op::Cut => {
                    // Probe just OUTSIDE b (see the comment above).
                    let probe = add(g.centroid(), scale(n, PROBE_EPS));
                    point_inside(&tris_a, bbox_a, probe)
                }
                Op::Intersect => {
                    let probe = add(g.centroid(), scale(n, -PROBE_EPS));
                    point_inside(&tris_a, bbox_a, probe)
                }
                Op::Union => {
                    // Two probes (see the a-side comment): a fragment of
                    // b lying in a's surface plane with a on the outside
                    // is an interior face of the union.
                    let probe_in = add(g.centroid(), scale(n, -PROBE_EPS));
                    if point_inside(&tris_a, bbox_a, probe_in) {
                        false
                    } else {
                        let probe_out = add(g.centroid(), scale(n, PROBE_EPS));
                        !point_inside(&tris_a, bbox_a, probe_out)
                    }
                }
            };
            if keep {
                match op {
                    Op::Cut => out.push(&g.flipped()),
                    _ => out.push(&g),
                }
            }
        }
    }

    out.finish()
}

/// `a` minus `b`: the part of solid `a` outside solid `b`, closed by
/// the faces of `b` that lie inside `a` (with flipped winding).
///
/// Both inputs must be closed, watertight, outward-facing meshes.
/// Returns an empty mesh when `b` fully contains `a`, and a clone of
/// `a` when the two do not overlap at all.
pub fn cut(a: &Mesh, b: &Mesh) -> Mesh {
    boolean(a, b, Op::Cut)
}

/// `a` ∩ `b`: the volume common to both solids.
///
/// Both inputs must be closed, watertight, outward-facing meshes.
/// Returns an empty mesh when the two do not overlap at all.
pub fn intersect(a: &Mesh, b: &Mesh) -> Mesh {
    boolean(a, b, Op::Intersect)
}

/// `a` ∪ `b`: the combined volume of both solids.
///
/// Both inputs must be closed, watertight, outward-facing meshes.
/// Solids sharing a coplanar face region are handled: the shared
/// patch triangulates identically on both sides and interior faces
/// are dropped by the two-probe classification (see module docs).
pub fn union(a: &Mesh, b: &Mesh) -> Mesh {
    boolean(a, b, Op::Union)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn tri_set(poly: &[[f64; 2]]) -> BTreeSet<[usize; 3]> {
        triangulate_2d(poly)
            .into_iter()
            .map(|[a, b, c]| {
                let mut v = [a, b, c];
                v.sort_unstable();
                v
            })
            .collect()
    }

    /// The canonical triangulation: the same polygon rotated or
    /// reversed must triangulate along the same diagonals. This is what
    /// makes the two sides of a coplanar shared patch agree, so the
    /// output dedup removes the coincident duplicate.
    #[test]
    fn triangulation_rotation_and_winding_invariant() {
        // Concave comb-ish decagon.
        let poly: Vec<[f64; 2]> = vec![
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 1.0],
            [3.0, 1.0],
            [3.0, 2.0],
            [2.0, 2.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [1.0, 2.0],
            [0.0, 2.0],
        ];
        let base = tri_set(&poly);
        assert_eq!(base.len(), poly.len() - 2);
        for k in 1..poly.len() {
            let rot: Vec<[f64; 2]> =
                (0..poly.len()).map(|i| poly[(i + k) % poly.len()]).collect();
            let remapped: BTreeSet<[usize; 3]> = tri_set(&rot)
                .into_iter()
                .map(|[a, b, c]| {
                    let mut v = [
                        (a + k) % poly.len(),
                        (b + k) % poly.len(),
                        (c + k) % poly.len(),
                    ];
                    v.sort_unstable();
                    v
                })
                .collect();
            assert_eq!(remapped, base, "rotation by {k} changed the triangulation");
        }
        // Reversed (opposite winding).
        let rev: Vec<[f64; 2]> = poly.iter().rev().cloned().collect();
        let remapped: BTreeSet<[usize; 3]> = tri_set(&rev)
            .into_iter()
            .map(|[a, b, c]| {
                let n = poly.len();
                let mut v = [n - 1 - a, n - 1 - b, n - 1 - c];
                v.sort_unstable();
                v
            })
            .collect();
        assert_eq!(remapped, base, "reversal changed the triangulation");
    }

    /// Tricky simple polygons must triangulate completely: n-2
    /// triangles, areas summing to the polygon area, all CCW-positive.
    #[test]
    fn triangulation_covers_tricky_polygons() {
        let polys: Vec<Vec<[f64; 2]>> = vec![
            // Staircase.
            vec![[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.0], [1.0, 2.0], [0.0, 2.0]],
            // Plus / cross.
            vec![
                [1.0, 0.0],
                [2.0, 0.0],
                [2.0, 1.0],
                [3.0, 1.0],
                [3.0, 2.0],
                [2.0, 2.0],
                [2.0, 3.0],
                [1.0, 3.0],
                [1.0, 2.0],
                [0.0, 2.0],
                [0.0, 1.0],
                [1.0, 1.0],
            ],
            // U-shape.
            vec![
                [0.0, 0.0],
                [4.0, 0.0],
                [4.0, 3.0],
                [3.0, 3.0],
                [3.0, 1.0],
                [1.0, 1.0],
                [1.0, 3.0],
                [0.0, 3.0],
            ],
            // Comb.
            vec![
                [0.0, 0.0],
                [6.0, 0.0],
                [6.0, 1.0],
                [5.0, 1.0],
                [5.0, 2.0],
                [4.0, 2.0],
                [4.0, 1.0],
                [3.0, 1.0],
                [3.0, 2.0],
                [2.0, 2.0],
                [2.0, 1.0],
                [1.0, 1.0],
                [1.0, 2.0],
                [0.0, 2.0],
            ],
            // L-shape.
            vec![[0.0, 0.0], [3.0, 0.0], [3.0, 1.0], [1.0, 1.0], [1.0, 3.0], [0.0, 3.0]],
        ];
        for poly in &polys {
            let tris = triangulate_2d(poly);
            assert_eq!(tris.len(), poly.len() - 2, "triangle count for {poly:?}");
            let want = signed_area_2d(poly).abs();
            let got: f64 = tris
                .iter()
                .map(|&[a, b, c]| signed_area_2d(&[poly[a], poly[b], poly[c]]).abs())
                .sum();
            assert!((got - want).abs() < 1e-9, "area {got} vs {want} for {poly:?}");
            for &[a, b, c] in &tris {
                assert!(signed_area_2d(&[poly[a], poly[b], poly[c]]) > 0.0);
            }
        }
    }

    /// The diagonal-split fallback's core: a concave polygon has a
    /// valid interior diagonal whose midpoint is inside it.
    #[test]
    fn find_diagonal_returns_interior_diagonal() {
        let poly: Vec<[f64; 2]> = vec![
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 1.0],
            [2.0, 1.0],
            [2.0, 2.0],
            [0.0, 2.0],
        ];
        let w: Vec<usize> = (0..poly.len()).collect();
        let (p, q) = find_diagonal(&poly, &w).expect("a concave hexagon has a diagonal");
        let mid = [
            (poly[w[p]][0] + poly[w[q]][0]) / 2.0,
            (poly[w[p]][1] + poly[w[q]][1]) / 2.0,
        ];
        assert!(point_in_poly_2d(mid, &poly));
    }
}
