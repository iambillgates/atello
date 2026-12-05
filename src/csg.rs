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
//! 2. Split every polygon of `a` by every (deduplicated) plane of `b`,
//!    and vice versa, with Sutherland–Hodgman half-space clipping.
//!    After this, no fragment straddles the other solid's surface, so
//!    a single probe point classifies the whole fragment.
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
//! # Scope / limits (honest)
//!
//! * Inputs must be closed, watertight, outward-facing triangle meshes
//!   (everything `geom.rs` produces qualifies). Open or self-intersecting
//!   input gives undefined output.
//! * Output normals are flat (faceted). A smooth cylinder/sphere that
//!   goes through CSG comes out flat-shaded — that is what guarantees
//!   stored normals match geometric normals exactly.
//! * Coplanar overlapping faces are handled correctly for `cut` (the
//!   cutter's face is dropped, the target's is kept flipped, or both are
//!   dropped when the patch is not part of the result boundary) but
//!   `intersect` / `union` of two solids that share a coplanar face
//!   region can leave a duplicate coincident triangle if the two sides
//!   triangulate the shared patch along different diagonals. Exact
//!   duplicates are removed; different-diagonal duplicates are not.
//!   In practice: make cutters protrude past the target face (the usual
//!   modelling habit — e.g. a 0.4 m cutter through a 0.3 m wall) and
//!   this never arises.
//! * A cutter face exactly flush with (touching, not overlapping) a
//!   target face is the same coplanar case as above.
//! * Very thin features (< ~0.2 mm) are below the probe/weld epsilons
//!   and are not supported.

use crate::mesh::Mesh;
use std::collections::{HashMap, HashSet};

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
fn newell(poly: &[V3]) -> V3 {
    let mut n = [0.0; 3];
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let c = cross(a, b);
        n[0] += c[0];
        n[1] += c[1];
        n[2] += c[2];
    }
    n
}

// ---------------------------------------------------------------------------
// Triangles in f64 working space (positions only — output is flat-shaded,
// so per-vertex normals are not carried through the boolean)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Tri {
    p: [V3; 3],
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
        }
    }
}

fn mesh_tris(m: &Mesh) -> Vec<Tri> {
    let mut out = Vec::with_capacity(m.face_count());
    for t in m.indices.chunks_exact(3) {
        let p = [
            f32_to_v3(m.positions[t[0] as usize]),
            f32_to_v3(m.positions[t[1] as usize]),
            f32_to_v3(m.positions[t[2] as usize]),
        ];
        let tri = Tri { p };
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

/// A polygon is an ordered vertex loop (no duplicate consecutive
/// vertices). Triangles are polygons of 3 vertices.
type Poly = Vec<V3>;

fn vertex_key(p: V3) -> (u64, u64, u64) {
    (p[0].to_bits(), p[1].to_bits(), p[2].to_bits())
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
    Some(plane_key(n, dot(n, poly[0])))
}

fn rotate_to(poly: &Poly, start: usize) -> Poly {
    let n = poly.len();
    (0..n).map(|k| poly[(start + k) % n]).collect()
}

/// Merge coplanar triangles that share an edge into polygons, greedily.
/// Only merges pairs whose shared edge is traversed in opposite
/// directions (a real manifold adjacency) and whose planes agree.
fn merge_polys(tris: &[Tri]) -> Vec<Poly> {
    let mut polys: Vec<Option<Poly>> = tris
        .iter()
        .map(|t| Some(t.p.to_vec()))
        .collect();
    loop {
        // Edge map: sorted vertex-key pair -> (poly, edge start, forward?)
        // "forward" means the poly traverses the edge from the smaller
        // key to the larger key.
        let mut map: HashMap<((u64, u64, u64), (u64, u64, u64)), Vec<(usize, usize, bool)>> =
            HashMap::new();
        for (pi, poly) in polys.iter().enumerate() {
            let Some(poly) = poly else { continue };
            for i in 0..poly.len() {
                let a = vertex_key(poly[i]);
                let b = vertex_key(poly[(i + 1) % poly.len()]);
                if a == b {
                    continue;
                }
                let (key, fwd) = if a < b { ((a, b), true) } else { ((b, a), false) };
                map.entry(key).or_default().push((pi, i, fwd));
            }
        }
        // Find one mergeable pair.
        let mut merge: Option<(usize, usize, usize, usize)> = None; // (pa, ia, pb, ib)
        for entries in map.values() {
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
                        (Some(ka), Some(kb)) if ka == kb => {
                            merge = Some((pa, ia, pb, ib));
                        }
                        _ => continue,
                    }
                    if merge.is_some() {
                        break;
                    }
                }
                if merge.is_some() {
                    break;
                }
            }
            if merge.is_some() {
                break;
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
        debug_assert_eq!(vertex_key(a[ia]), vertex_key(b[(ib + 1) % nb]));
        debug_assert_eq!(vertex_key(a[(ia + 1) % na]), vertex_key(b[ib]));
        let a2 = rotate_to(&a, (ia + 1) % na); // starts at v, ends at u
        let b2 = rotate_to(&b, (ib + 1) % nb); // starts at u, ends at v
        let mut m = a2;
        m.extend_from_slice(&b2[1..b2.len() - 1]);
        // Drop consecutive duplicates (defensive; should not occur).
        m.dedup_by(|x, y| vertex_key(*x) == vertex_key(*y));
        polys[pa] = Some(m);
        // polys[pb] stays None.
    }
    polys.into_iter().flatten().collect()
}

// ---------------------------------------------------------------------------
// Planes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Plane {
    n: V3, // unit normal
    d: f64, // n.p = d
}

impl Plane {
    fn dist(&self, p: V3) -> f64 {
        dot(self.n, p) - self.d
    }
}

/// Deduplicated planes of a polygon soup (one per distinct face plane).
fn planes_of(polys: &[Poly]) -> Vec<Plane> {
    let mut seen: HashSet<(i64, i64, i64, i64)> = HashSet::new();
    let mut out = Vec::new();
    for poly in polys {
        let n = normalize(newell(poly));
        if len(n) < 0.5 {
            continue;
        }
        let d = dot(n, poly[0]);
        if seen.insert(plane_key(n, d)) {
            out.push(Plane { n, d });
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Polygon splitting (Sutherland–Hodgman half-space clip)
// ---------------------------------------------------------------------------

/// Clip a convex polygon to one side of a plane. `front == true` keeps
/// the n-side (dist >= -EPS), else the opposite side. Vertices on the
/// plane are kept on both sides; strict crossings add an intersection
/// point. Returns the clipped polygon (possibly empty / degenerate).
fn clip_poly(poly: &[V3], plane: &Plane, front: bool) -> Poly {
    if poly.is_empty() {
        return Vec::new();
    }
    let inside = |d: f64| -> bool {
        if front {
            d >= -PLANE_EPS
        } else {
            d <= PLANE_EPS
        }
    };
    let mut out: Poly = Vec::with_capacity(poly.len() + 1);
    let n = poly.len();
    for i in 0..n {
        let cur = poly[i];
        let prev = poly[(i + n - 1) % n];
        let dc = plane.dist(cur);
        let dp = plane.dist(prev);
        let cur_in = inside(dc);
        let prev_in = inside(dp);
        if cur_in {
            if !prev_in && dp.abs() > PLANE_EPS && dc.abs() > PLANE_EPS {
                // Strict crossing prev -> cur: add the intersection.
                let t = dp / (dp - dc);
                out.push(add(prev, scale(sub(cur, prev), t)));
            }
            out.push(cur);
        } else if prev_in && dp.abs() > PLANE_EPS && dc.abs() > PLANE_EPS {
            // Strict crossing prev -> cur, leaving the half-space.
            let t = dp / (dp - dc);
            out.push(add(prev, scale(sub(cur, prev), t)));
        }
        // If prev is on the plane it is already in the polygon, so no
        // intersection point is needed on that edge.
    }
    // Drop consecutive duplicates (an intersection landing exactly on a
    // vertex can duplicate it).
    out.dedup_by(|x, y| vertex_key(*x) == vertex_key(*y));
    out
}

fn poly_area2(poly: &[V3]) -> f64 {
    len(newell(poly))
}

/// Split one polygon by a plane into (front, back). A polygon wholly on
/// one side (or in the plane) is returned unsplit on the front side.
fn split_poly(poly: &Poly, plane: &Plane) -> (Option<Poly>, Option<Poly>) {
    let all_front = poly.iter().all(|&p| plane.dist(p) >= -PLANE_EPS);
    let all_back = poly.iter().all(|&p| plane.dist(p) <= PLANE_EPS);
    if all_front {
        return (Some(poly.clone()), None);
    }
    if all_back {
        return (None, Some(poly.clone()));
    }
    let front = clip_poly(poly, plane, true);
    let back = clip_poly(poly, plane, false);
    let front = if front.len() >= 3 && poly_area2(&front) > MIN_AREA2 {
        Some(front)
    } else {
        None
    };
    let back = if back.len() >= 3 && poly_area2(&back) > MIN_AREA2 {
        Some(back)
    } else {
        None
    };
    (front, back)
}

/// Split every polygon by every plane, keeping both sides.
fn split_all(polys: &[Poly], planes: &[Plane]) -> Vec<Poly> {
    let mut frags: Vec<Poly> = polys.to_vec();
    for plane in planes {
        if frags.is_empty() {
            break;
        }
        let mut next: Vec<Poly> = Vec::with_capacity(frags.len());
        for f in &frags {
            let (front, back) = split_poly(f, plane);
            if let Some(p) = front {
                next.push(p);
            }
            if let Some(p) = back {
                next.push(p);
            }
        }
        frags = next;
    }
    frags
}

// ---------------------------------------------------------------------------
// Ear-clipping triangulation of a (possibly concave) simple polygon
// ---------------------------------------------------------------------------

fn signed_area_2d(poly: &[[f64; 2]]) -> f64 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let [x0, y0] = poly[i];
        let [x1, y1] = poly[(i + 1) % poly.len()];
        a += x0 * y1 - x1 * y0;
    }
    a / 2.0
}

fn point_in_triangle_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    let d = |p0: [f64; 2], p1: [f64; 2], p2: [f64; 2]| {
        (p0[0] - p2[0]) * (p1[1] - p2[1]) - (p1[0] - p2[0]) * (p0[1] - p2[1])
    };
    let d0 = d(p, a, b);
    let d1 = d(p, b, c);
    let d2 = d(p, c, a);
    let has_neg = d0 < -1e-9 || d1 < -1e-9 || d2 < -1e-9;
    let has_pos = d0 > 1e-9 || d1 > 1e-9 || d2 > 1e-9;
    !(has_neg && has_pos)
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
    // Work on a CCW copy.
    let mut idx: Vec<usize> = (0..n).collect();
    if signed_area_2d(poly) < 0.0 {
        idx.reverse();
    }
    let mut tris: Vec<[usize; 3]> = Vec::new();
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let len = idx.len();
        let mut clipped = false;
        for k in 0..len {
            let i0 = idx[(k + len - 1) % len];
            let i1 = idx[k];
            let i2 = idx[(k + 1) % len];
            let a = poly[i0];
            let b = poly[i1];
            let c = poly[i2];
            // Convex? (CCW turn)
            let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if cross <= 1e-12 {
                continue;
            }
            // Any other vertex inside triangle abc?
            let mut inside = false;
            for &j in &idx {
                if j == i0 || j == i1 || j == i2 {
                    continue;
                }
                if point_in_triangle_2d(poly[j], a, b, c) {
                    inside = true;
                    break;
                }
            }
            if inside {
                continue;
            }
            tris.push([i0, i1, i2]);
            idx.remove(k);
            clipped = true;
            break;
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        tris.push([idx[0], idx[1], idx[2]]);
    } else if tris.is_empty() {
        // Degenerate fallback: fan from vertex 0.
        for i in 1..n - 1 {
            tris.push([0, i, i + 1]);
        }
    }
    tris
}

/// Triangulate one fragment polygon into triangles with the polygon's
/// winding (geometric normal preserved).
fn triangulate_poly(poly: &Poly) -> Vec<Tri> {
    // Clean: drop consecutive duplicates and collinear vertices.
    let mut clean: Poly = Vec::with_capacity(poly.len());
    for &p in poly {
        if let Some(&last) = clean.last() {
            if len(sub(p, last)) < 1e-9 {
                continue;
            }
        }
        clean.push(p);
    }
    if clean.len() > 1 && len(sub(clean[0], clean[clean.len() - 1])) < 1e-9 {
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
        let cr = cross(sub(b, a), sub(c, b));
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
    let pts: Vec<[f64; 2]> = simp.iter().map(|&p| proj(p)).collect();
    let mut out = Vec::new();
    for [i0, i1, i2] in triangulate_2d(&pts) {
        let t = Tri {
            p: [simp[i0], simp[i1], simp[i2]],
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
}

impl Builder {
    fn new() -> Self {
        Builder {
            mesh: Mesh::new(),
            grid: HashMap::new(),
            seen_tris: HashSet::new(),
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
    /// normal and UV, or create a new one.
    fn vertex(&mut self, p: V3, n: [f32; 3], uv: [f32; 2]) -> u32 {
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
                            if dp[0] <= WELD_TOL && dp[1] <= WELD_TOL && dp[2] <= WELD_TOL
                                && (qn[0] - n[0]).abs() < 1e-3
                                && (qn[1] - n[1]).abs() < 1e-3
                                && (qn[2] - n[2]).abs() < 1e-3
                                && (quv[0] - uv[0]).abs() < 1e-3
                                && (quv[1] - uv[1]).abs() < 1e-3
                            {
                                return idx;
                            }
                        }
                    }
                }
            }
        }
        let idx = self.mesh.push_vert(v3_to_f32(p), n, uv);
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
            idx[i] = self.vertex(p, n, planar_uv(p, n));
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

#[derive(Clone, Copy, PartialEq, Eq)]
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
    // the other's planes.
    let polys_a = merge_polys(&tris_a);
    let polys_b = merge_polys(&tris_b);
    let planes_a = planes_of(&polys_a);
    let planes_b = planes_of(&polys_b);
    let frags_a = split_all(&polys_a, &planes_b);
    let frags_b = split_all(&polys_b, &planes_a);

    let mut out = Builder::new();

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
                Op::Union => !inside_b,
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
                    let probe = add(g.centroid(), scale(n, -PROBE_EPS));
                    !point_inside(&tris_a, bbox_a, probe)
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
/// Note the coplanar-face limit in the module docs: solids sharing a
/// coplanar face region may leave a duplicate triangle there if the two
/// sides triangulate the shared patch differently.
pub fn union(a: &Mesh, b: &Mesh) -> Mesh {
    boolean(a, b, Op::Union)
}
