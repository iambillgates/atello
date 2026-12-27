//! Extrude with holes — v2.
//!
//! [`extrude_mesh_holes`] extrudes a closed 2D profile (XY plane) from `z0`
//! to `z1`, cutting each hole polygon through the solid as a real opening:
//! the caps are triangulated around the voids, and every hole gets interior
//! side walls whose normals point into the opening (so a window/door reads
//! as a through-hole with interior faces, not as a covered-over patch).
//!
//! # Method
//!
//! 1. **Normalise.** The outer polygon is forced CCW; every hole is forced
//!    CW (holes may be given in either winding). Consecutive duplicate
//!    points are removed.
//! 2. **Validate.** A hole is dropped (never a panic) when it is degenerate
//!    (< 3 points or ~zero area), lies outside the outer polygon, or
//!    overlaps / touches another hole (the first hole wins).
//! 3. **Boundary-touching holes become notches.** A hole that shares one
//!    contiguous run of edges with the outer boundary — the door case, where
//!    the hole's bottom edge lies on the wall's bottom edge — is merged into
//!    the outer polygon as a notch: the shared run is replaced by the hole's
//!    remaining (interior) edges. The run may span several consecutive outer
//!    edges, wrapping around a corner (a door at the end of a wall) or even
//!    the whole width of the wall (a doorway as wide as the wall, leaving
//!    only the lintel). The result is a plain simple polygon, so its
//!    jamb/header edges are ordinary outer edges whose outward normal
//!    already points into the doorway. A hole that only touches the boundary
//!    at a single point, or touches it in two separate places, is dropped
//!    (see Limits).
//! 4. **Bridge.** Each strictly-inside hole is joined to the current
//!    boundary with a cut edge ("bridge"): the shortest segment from a hole
//!    vertex to a boundary vertex that does not cross any boundary edge,
//!    does not pass through any other vertex, and whose midpoint lies in the
//!    material region (inside the outer polygon, outside every hole). The
//!    hole's vertices are spliced into the boundary at the bridge, so the
//!    boundary becomes one weakly-simple polygon with the bridge appearing
//!    twice (once each way) as a zero-width slit. If no boundary vertex is
//!    directly visible, a ray-cast fallback bridges to the closest point
//!    where a +x ray from the hole's rightmost vertex hits the outer
//!    boundary, inserted as a Steiner vertex on that edge.
//! 5. **Ear-clip.** The merged polygon is triangulated by ear clipping
//!    (strict point-in-triangle test, so the duplicated bridge vertices do
//!    not block ears, and an ear is rejected when another vertex lies on
//!    one of its edges, so it cannot swallow part of a hole). The
//!    triangulation is verified by area (summed cap area must equal outer
//!    area minus hole areas) and by topology (every merged-polygon edge in
//!    exactly one triangle, every triangle CCW). If it fails either check,
//!    the last bridged hole is dropped and the merge is retried, so a bad
//!    bridge can only ever lose a hole, never corrupt the mesh.
//! 6. **Build.** Caps are emitted from the triangulation (top +Z, bottom
//!    −Z, same winding as `geom::extrude_mesh`). Side walls are emitted from
//!    the merged polygon's non-bridge edges: for every edge `a -> b` the
//!    normal is `(ey, -ex)` normalised, which points outward for CCW outer
//!    edges and into the void for CW hole edges, with matching winding, so
//!    no face renders as a black backface.
//!
//! # Degenerate input (documented policy — never panics)
//!
//! - No holes (or every hole dropped) → exactly `geom::extrude_mesh` on the
//!   outer profile (identical mesh, not just the same face count).
//! - Degenerate hole (< 3 distinct points, ~zero area) → dropped.
//! - Hole outside the outer polygon, or partly outside → dropped.
//! - Holes overlapping / touching each other → the later hole is dropped.
//! - Hole touching the outer boundary at a single point, or in two separate
//!   places → dropped (only the single-contiguous-run notch is supported).
//! - Self-intersecting hole (two non-adjacent edges cross or touch,
//!   including a pinch point or a zero-width spike) → dropped.
//! - Hole with no visible bridge (deeply concave outer polygon) → dropped.
//! - Outer polygon degenerate (< 3 points, ~zero area) → empty mesh.
//!
//! # Limits
//!
//! - Holes must be simple polygons (no self-intersections). A
//!   self-intersecting hole is detected by validation and dropped; the
//!   area/topology check remains as a second safety net for the caps.
//!   (A self-intersecting hole with non-zero signed area used to slip past
//!   the area check — its signed area, not its true void area, is what the
//!   triangulation reproduces — so validation, not the area check, is what
//!   guards it.)
//! - Holes must not overlap each other and must not touch the outer boundary
//!   except as a single notch run.
//! - The bridge search is O(H * V * E) and the ear clip O(V^2); both are
//!   trivial for wall-sized profiles (tens of vertices).

use crate::geom::extrude_mesh;
use crate::mesh::Mesh;

/// Tolerance for 2D geometric predicates (metres).
const EPS: f32 = 1e-6;
/// Dead band for cross-product sign tests.
const CROSS_EPS: f32 = 1e-9;

// ---------------------------------------------------------------------------
// 2D helpers (local copies of the small predicates from geom.rs, so that
// module stays untouched; conventions match: CCW is positive area).
// ---------------------------------------------------------------------------

fn signed_area_2d(poly: &[(f32, f32)]) -> f32 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (x0, y0) = poly[i];
        let (x1, y1) = poly[(i + 1) % poly.len()];
        a += x0 * y1 - x1 * y0;
    }
    a / 2.0
}

fn dist2(a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    dx * dx + dy * dy
}

fn same_point(a: (f32, f32), b: (f32, f32)) -> bool {
    dist2(a, b) < EPS * EPS
}

/// Cross product (b - a) x (c - a) (z-component).
fn cross(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

/// Is `p` on the segment `a -> b` (within tolerance)?
fn point_on_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> bool {
    let ab = (b.0 - a.0, b.1 - a.1);
    let len2 = ab.0 * ab.0 + ab.1 * ab.1;
    if len2 < EPS * EPS {
        return same_point(p, a);
    }
    // Distance from p to the infinite line through a, b.
    let d = cross(a, b, p).abs() / len2.sqrt();
    if d > EPS {
        return false;
    }
    let minx = a.0.min(b.0) - EPS;
    let maxx = a.0.max(b.0) + EPS;
    let miny = a.1.min(b.1) - EPS;
    let maxy = a.1.max(b.1) + EPS;
    p.0 >= minx && p.0 <= maxx && p.1 >= miny && p.1 <= maxy
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PointClass {
    Inside,
    Outside,
    OnBoundary,
}

/// Classify a point against a simple polygon (even-odd ray cast).
fn classify_point(p: (f32, f32), poly: &[(f32, f32)]) -> PointClass {
    let n = poly.len();
    if n < 3 {
        return PointClass::Outside;
    }
    for i in 0..n {
        if point_on_segment(p, poly[i], poly[(i + 1) % n]) {
            return PointClass::OnBoundary;
        }
    }
    let mut inside = false;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if (a.1 > p.1) != (b.1 > p.1) {
            let x_int = a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1);
            if x_int > p.0 {
                inside = !inside;
            }
        }
    }
    if inside {
        PointClass::Inside
    } else {
        PointClass::Outside
    }
}

/// True when segments ab and cd cross at a single interior point of both
/// (endpoints touching does NOT count).
fn segments_properly_cross(
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
    d: (f32, f32),
) -> bool {
    let c1 = cross(a, b, c);
    let c2 = cross(a, b, d);
    let c3 = cross(c, d, a);
    let c4 = cross(c, d, b);
    ((c1 > CROSS_EPS && c2 < -CROSS_EPS) || (c1 < -CROSS_EPS && c2 > CROSS_EPS))
        && ((c3 > CROSS_EPS && c4 < -CROSS_EPS) || (c3 < -CROSS_EPS && c4 > CROSS_EPS))
}

/// True when segments ab and cd touch or cross at all, including shared
/// endpoints and collinear overlap.
fn segments_touch(a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)) -> bool {
    if segments_properly_cross(a, b, c, d) {
        return true;
    }
    point_on_segment(c, a, b)
        || point_on_segment(d, a, b)
        || point_on_segment(a, c, d)
        || point_on_segment(b, c, d)
}

/// True when a polygon self-intersects: two non-adjacent edges cross or
/// touch (including a vertex lying on a non-adjacent edge, i.e. a pinch
/// point, and a zero-width spike, whose tip vertex lies on the edge it
/// doubles back along). Adjacent edges share a vertex by construction and
/// are excluded, so ordinary collinear vertices on a straight run are not
/// flagged. A self-intersecting polygon is not simple, so it can never be
/// a valid hole — and its signed area is not its void area (a bowtie's
/// signed area is one lobe minus the other), so the cap area check cannot
/// be relied on to catch it.
fn is_self_intersecting(poly: &[(f32, f32)]) -> bool {
    let m = poly.len();
    for i in 0..m {
        let a = poly[i];
        let b = poly[(i + 1) % m];
        for j in i + 1..m {
            // Adjacent edges share a vertex; the first/last pair too.
            if j == i + 1 || (i == 0 && j == m - 1) {
                continue;
            }
            let c = poly[j];
            let d = poly[(j + 1) % m];
            if segments_touch(a, b, c, d) {
                return true;
            }
        }
    }
    false
}

/// Remove consecutive duplicate points (and a closing duplicate).
fn dedupe_poly(poly: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(poly.len());
    for &p in poly {
        if let Some(&last) = out.last() {
            if same_point(p, last) {
                continue;
            }
        }
        out.push(p);
    }
    if out.len() > 1 {
        if let (Some(&first), Some(&last)) = (out.first(), out.last()) {
            if same_point(first, last) {
                out.pop();
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Ear clipping on the merged (weakly-simple) polygon.
// ---------------------------------------------------------------------------

/// Strict point-in-triangle test: `p` must be strictly inside the CCW
/// triangle (a, b, c). Points on the boundary do NOT count — that is what
/// lets the duplicated bridge vertices sit on an ear's edge without
/// blocking the clip.
fn point_in_triangle_strict(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    cross(a, b, p) > CROSS_EPS && cross(b, c, p) > CROSS_EPS && cross(c, a, p) > CROSS_EPS
}

/// Triangulate a simple (or weakly-simple, bridged) polygon by ear
/// clipping. Returns CCW triangle index triples into `pts`.
fn triangulate_merged(pts: &[(f32, f32)]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        if signed_area_2d(pts) < 0.0 {
            return vec![[0, 2, 1]];
        }
        return vec![[0, 1, 2]];
    }
    // Work on a CCW copy.
    let mut idx: Vec<usize> = (0..n).collect();
    if signed_area_2d(pts) < 0.0 {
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
            let a = pts[i0];
            let b = pts[i1];
            let c = pts[i2];
            // Convex? (CCW turn, strict — collinear vertices are never
            // ear tips; they become convex once neighbours are clipped.)
            if cross(a, b, c) <= CROSS_EPS {
                continue;
            }
            // Any other vertex strictly inside triangle abc, or lying on
            // one of its edges? Vertices coincident with a/b/c (bridge
            // duplicates) are skipped. A vertex on an ear's edge must also
            // reject the ear: for a bridged (weakly-simple) polygon such
            // an ear can swallow part of a hole — the ear triangle then
            // covers void while the hole's own vertices are left to form
            // a (CW, negative-area) triangle of their own, and the two
            // cancel in the signed area. Rejecting the ear lets another
            // one clip first, which resolves the configuration.
            let mut bad = false;
            for &j in &idx {
                if j == i0 || j == i1 || j == i2 {
                    continue;
                }
                let p = pts[j];
                if same_point(p, a) || same_point(p, b) || same_point(p, c) {
                    continue;
                }
                if point_in_triangle_strict(p, a, b, c)
                    || point_on_segment(p, a, b)
                    || point_on_segment(p, b, c)
                    || point_on_segment(p, c, a)
                {
                    bad = true;
                    break;
                }
            }
            if bad {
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
        // Only emit the final triangle if it is a proper CCW triangle. A
        // CW or degenerate remainder means the clip went wrong; the
        // area/topology check in the caller then rejects the triangulation.
        if signed_area_2d(&[pts[idx[0]], pts[idx[1]], pts[idx[2]]]) > CROSS_EPS {
            tris.push([idx[0], idx[1], idx[2]]);
        }
    } else if idx.len() > 3 {
        // Stalled (should not happen for the bridged polygons we build):
        // fan the remainder so we still return a complete set. The
        // area check in the caller rejects a bad triangulation.
        for i in 1..idx.len() - 1 {
            tris.push([idx[0], idx[i], idx[i + 1]]);
        }
    }
    tris
}

/// Summed signed area of the triangulation (each triangle CCW, so the sum
/// is the covered area).
fn tri_area_sum(tris: &[[usize; 3]], pts: &[(f32, f32)]) -> f32 {
    let mut s = 0.0;
    for [a, b, c] in tris {
        s += signed_area_2d(&[pts[*a], pts[*b], pts[*c]]);
    }
    s
}

/// Is the triangulation a proper triangulation of the merged polygon?
/// Every triangle must have positive (CCW) area, and every edge of the
/// merged polygon — bridge slits included — must appear in exactly one
/// triangle (as an index pair). A T-junction, where a cut edge spans
/// across a boundary vertex, shows up here as a boundary edge appearing
/// zero times, and an overlapping pair of triangles (one CW, one CCW,
/// cancelling in the signed area) shows up as a boundary edge appearing
/// twice.
fn triangulation_ok(tris: &[[usize; 3]], merged: &[MVert]) -> bool {
    use std::collections::HashMap;
    let pts: Vec<(f32, f32)> = merged.iter().map(|w| w.p).collect();
    for [a, b, c] in tris {
        if signed_area_2d(&[pts[*a], pts[*b], pts[*c]]) <= CROSS_EPS {
            return false;
        }
    }
    let mut counts: HashMap<(usize, usize), usize> = HashMap::new();
    for [a, b, c] in tris {
        for (u, v) in [(*a, *b), (*b, *c), (*c, *a)] {
            let e = if u < v { (u, v) } else { (v, u) };
            *counts.entry(e).or_insert(0) += 1;
        }
    }
    let n = merged.len();
    for k in 0..n {
        let u = k;
        let v = (k + 1) % n;
        let e = if u < v { (u, v) } else { (v, u) };
        if counts.get(&e).copied().unwrap_or(0) != 1 {
            return false;
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Merged polygon: the outer boundary + spliced-in holes.
// ---------------------------------------------------------------------------

/// Kind of the edge starting at a merged vertex.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EdgeKind {
    /// Edge of the (possibly notched) outer boundary: the wall normal
    /// points away from the solid.
    Outer,
    /// Edge of a bridged hole: the wall normal points into the void.
    Hole,
    /// Bridge slit (outer <-> hole link): interior to the cap region, so
    /// no wall is generated for it.
    Bridge,
}

#[derive(Clone, Copy, Debug)]
struct MVert {
    p: (f32, f32),
    /// Kind of the edge from this vertex to the next one.
    kind: EdgeKind,
}

/// Is the segment `m -> o` a valid bridge into the current merged polygon?
/// The bridge must not cross any merged edge, must not pass through any
/// other vertex, and its midpoint must lie in the material region (inside
/// `outer`, outside every hole in `holes`). `host_edge`, when given, is a
/// merged edge the bridge legitimately ends on (Steiner point) and is
/// exempted from the crossing test.
fn bridge_valid(
    m: (f32, f32),
    o: (f32, f32),
    merged: &[MVert],
    outer: &[(f32, f32)],
    holes: &[Vec<(f32, f32)>],
    host_edge: Option<usize>,
) -> bool {
    if same_point(m, o) {
        return false;
    }
    for (k, w) in merged.iter().enumerate() {
        if Some(k) == host_edge {
            continue;
        }
        let p = w.p;
        let q = merged[(k + 1) % merged.len()].p;
        let shares_m = same_point(p, m) || same_point(q, m);
        let shares_o = same_point(p, o) || same_point(q, o);
        if shares_m && shares_o {
            return false; // edge coincides with the bridge
        }
        if shares_m || shares_o {
            // The bridge leaves/enters at a shared endpoint: reject only if
            // it passes through the edge's other endpoint (overlap / graze).
            let other = if same_point(p, m) || same_point(p, o) {
                q
            } else {
                p
            };
            if point_on_segment(other, m, o) {
                return false;
            }
            continue;
        }
        if segments_touch(m, o, p, q) {
            return false;
        }
    }
    let mid = ((m.0 + o.0) / 2.0, (m.1 + o.1) / 2.0);
    if classify_point(mid, outer) != PointClass::Inside {
        return false;
    }
    for h in holes {
        if classify_point(mid, h) != PointClass::Outside {
            return false;
        }
    }
    true
}

/// Find the shortest valid bridge from `hole` into `merged`.
/// Returns (hole vertex index, merged vertex index).
fn find_bridge(
    hole: &[(f32, f32)],
    merged: &[MVert],
    outer: &[(f32, f32)],
    holes: &[Vec<(f32, f32)>],
) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, f32)> = None;
    for (hi, &hv) in hole.iter().enumerate() {
        for (mi, mv) in merged.iter().enumerate() {
            // Never bridge to a vertex of the same hole.
            if hole.iter().any(|&hp| same_point(hp, mv.p)) {
                continue;
            }
            if !bridge_valid(hv, mv.p, merged, outer, holes, None) {
                continue;
            }
            let d = dist2(hv, mv.p);
            if best.map_or(true, |(_, _, bd)| d < bd) {
                best = Some((hi, mi, d));
            }
        }
    }
    best.map(|(hi, mi, _)| (hi, mi))
}

/// Ray-cast fallback: from the hole's rightmost vertex, cast a ray in +x
/// and bridge to the closest hit point on the outer boundary, inserted as a
/// Steiner vertex. Returns (hole vertex index, Steiner point, merged edge
/// index hosting the point).
fn find_steiner_bridge(
    hole: &[(f32, f32)],
    merged: &[MVert],
    outer: &[(f32, f32)],
    holes: &[Vec<(f32, f32)>],
) -> Option<(usize, (f32, f32), usize)> {
    // Rightmost hole vertex (tie: highest y).
    let (mut hi, mut hv) = (0, hole[0]);
    for (i, &p) in hole.iter().enumerate() {
        if p.0 > hv.0 + EPS || ((p.0 - hv.0).abs() <= EPS && p.1 > hv.1) {
            hi = i;
            hv = p;
        }
    }
    // Closest outer edge hit by the +x ray from hv.
    let mut best: Option<f32> = None;
    for e in 0..outer.len() {
        let a = outer[e];
        let b = outer[(e + 1) % outer.len()];
        if (a.1 > hv.1) != (b.1 > hv.1) {
            let x = a.0 + (hv.1 - a.1) * (b.0 - a.0) / (b.1 - a.1);
            if x > hv.0 + EPS && best.map_or(true, |bx| x < bx) {
                best = Some(x);
            }
        }
    }
    let x_hit = best?;
    let pt = (x_hit, hv.1);
    // If the hit point is an existing merged vertex, the brute-force search
    // already tried it (and rejected it), so there is nothing to do.
    if merged.iter().any(|w| same_point(w.p, pt)) {
        return None;
    }
    // Find the merged (outer) edge hosting pt.
    let mut host: Option<usize> = None;
    for (k, w) in merged.iter().enumerate() {
        let p = w.p;
        let q = merged[(k + 1) % merged.len()].p;
        if w.kind == EdgeKind::Outer && point_on_segment(pt, p, q) {
            host = Some(k);
            break;
        }
    }
    let host = host?;
    if !bridge_valid(hv, pt, merged, outer, holes, Some(host)) {
        return None;
    }
    Some((hi, pt, host))
}

/// Splice `hole` (CW) into `merged` with a bridge from hole vertex `hi` to
/// merged vertex `mi`. The bridge appears twice (once each way) as a
/// zero-width slit; both bridge edges are marked `Bridge` so no wall is
/// generated for them.
fn splice_hole(merged: &[MVert], hole: &[(f32, f32)], hi: usize, mi: usize) -> Vec<MVert> {
    let m = hole.len();
    let mut out: Vec<MVert> = Vec::with_capacity(merged.len() + m + 2);
    // Outer vertices up to the bridge endpoint; the edge out of merged[mi]
    // becomes the bridge.
    for k in 0..=mi {
        let mut v = merged[k];
        if k == mi {
            v.kind = EdgeKind::Bridge;
        }
        out.push(v);
    }
    // The hole, traversed in its (CW) order starting at hi.
    for t in 0..m {
        out.push(MVert {
            p: hole[(hi + t) % m],
            kind: EdgeKind::Hole,
        });
    }
    // Back along the bridge: the duplicate hole vertex, then the duplicate
    // outer vertex (whose outgoing edge is the original outer edge).
    out.push(MVert {
        p: hole[hi],
        kind: EdgeKind::Bridge,
    });
    out.push(MVert {
        p: merged[mi].p,
        kind: merged[mi].kind,
    });
    // The rest of the outer polygon.
    for k in mi + 1..merged.len() {
        out.push(merged[k]);
    }
    out
}

/// Insert a Steiner point on a merged edge, then splice the hole onto it.
fn splice_steiner(
    merged: &[MVert],
    hole: &[(f32, f32)],
    hi: usize,
    pt: (f32, f32),
    host: usize,
) -> Vec<MVert> {
    let mut m2: Vec<MVert> = Vec::with_capacity(merged.len() + 1);
    for (k, w) in merged.iter().enumerate() {
        m2.push(*w);
        if k == host {
            // Split the host edge at pt; both halves keep its kind.
            m2.push(MVert { p: pt, kind: w.kind });
        }
    }
    // The Steiner vertex is now at index host + 1.
    splice_hole(&m2, hole, hi, host + 1)
}

/// Triangulate an existing face without changing its boundary. Bevel must
/// keep every hole and cannot insert a Steiner point on a neighbouring
/// face's edge. Return indices into the concatenation of the input rings.
pub(crate) fn triangulate_face(rings: &[Vec<(f32, f32)>]) -> Option<Vec<[usize; 3]>> {
    let (outer, holes) = rings.split_first()?;
    let mut merged: Vec<_> = outer
        .iter()
        .map(|&p| MVert {
            p,
            kind: EdgeKind::Outer,
        })
        .collect();
    let mut ids: Vec<_> = (0..outer.len()).collect();
    let mut base = outer.len();
    for hole in holes {
        let (hi, mi) = find_bridge(hole, &merged, outer, holes)?;
        merged = splice_hole(&merged, hole, hi, mi);
        let back = ids[mi];
        let path = (0..=hole.len()).map(|i| base + (hi + i) % hole.len());
        ids.splice(mi + 1..mi + 1, path.chain(std::iter::once(back)));
        base += hole.len();
    }
    let pts: Vec<_> = merged.iter().map(|v| v.p).collect();
    let tris = triangulate_merged(&pts);
    if tris.len() + 2 != pts.len() || !triangulation_ok(&tris, &merged) {
        return None;
    }
    Some(tris.into_iter().map(|t| t.map(|i| ids[i])).collect())
}

/// Bridge every hole in `holes` into the merged polygon, in order.
/// Returns the merged polygon and the holes that were actually spliced
/// (a hole with no valid bridge is silently dropped).
fn build_merged(
    outer: &[(f32, f32)],
    holes: &[Vec<(f32, f32)>],
) -> (Vec<MVert>, Vec<Vec<(f32, f32)>>) {
    let mut merged: Vec<MVert> = outer
        .iter()
        .map(|&p| MVert {
            p,
            kind: EdgeKind::Outer,
        })
        .collect();
    let mut bridged: Vec<Vec<(f32, f32)>> = Vec::new();
    for h in holes {
        if let Some((hi, mi)) = find_bridge(h, &merged, outer, holes) {
            merged = splice_hole(&merged, h, hi, mi);
            bridged.push(h.clone());
        } else if let Some((hi, pt, host)) = find_steiner_bridge(h, &merged, outer, holes) {
            merged = splice_steiner(&merged, h, hi, pt, host);
            bridged.push(h.clone());
        }
        // else: no visible bridge — the hole is dropped.
    }
    (merged, bridged)
}

// ---------------------------------------------------------------------------
// Hole validation + notch merge (door case).
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HoleClass {
    /// Strictly inside the outer polygon: bridged in.
    Inside,
    /// Touches the outer boundary: try the notch merge.
    Notch,
    /// Invalid: dropped.
    Drop,
}

fn classify_hole(hole: &[(f32, f32)], outer: &[(f32, f32)]) -> HoleClass {
    let mut on_boundary = false;
    for &p in hole {
        match classify_point(p, outer) {
            PointClass::Outside => return HoleClass::Drop,
            PointClass::OnBoundary => on_boundary = true,
            PointClass::Inside => {}
        }
    }
    // No hole edge may cross the outer boundary.
    for i in 0..hole.len() {
        let a = hole[i];
        let b = hole[(i + 1) % hole.len()];
        for e in 0..outer.len() {
            if segments_properly_cross(a, b, outer[e], outer[(e + 1) % outer.len()]) {
                return HoleClass::Drop;
            }
        }
    }
    // A hole edge grazing the outer boundary (touching without crossing)
    // is also a boundary-touching hole, not a strictly-inside one.
    let mut grazes = false;
    for i in 0..hole.len() {
        let a = hole[i];
        let b = hole[(i + 1) % hole.len()];
        for e in 0..outer.len() {
            if segments_touch(a, b, outer[e], outer[(e + 1) % outer.len()]) {
                grazes = true;
            }
        }
    }
    if on_boundary || grazes {
        HoleClass::Notch
    } else {
        HoleClass::Inside
    }
}

/// True when two holes overlap, touch, or one contains the other.
fn holes_overlap(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
    for &p in a {
        if classify_point(p, b) != PointClass::Outside {
            return true;
        }
    }
    for &p in b {
        if classify_point(p, a) != PointClass::Outside {
            return true;
        }
    }
    for i in 0..a.len() {
        for j in 0..b.len() {
            if segments_touch(a[i], a[(i + 1) % a.len()], b[j], b[(j + 1) % b.len()]) {
                return true;
            }
        }
    }
    false
}

/// Drop `Drop`-classified holes and later holes overlapping an earlier one.
fn prune(hs: &mut Vec<Vec<(f32, f32)>>, class: &mut Vec<HoleClass>) {
    let mut k = 0;
    while k < hs.len() {
        if class[k] == HoleClass::Drop {
            hs.remove(k);
            class.remove(k);
        } else {
            k += 1;
        }
    }
    let mut i = 0;
    while i < hs.len() {
        let mut j = i + 1;
        while j < hs.len() {
            if holes_overlap(&hs[i], &hs[j]) {
                hs.remove(j);
                class.remove(j);
            } else {
                j += 1;
            }
        }
        i += 1;
    }
}

/// Try to absorb a hole that touches the outer boundary into the outer
/// polygon as a notch (the door case: the hole's bottom edge lies on the
/// outer boundary, so the opening is a notch in the profile, not a void).
/// Returns the new outer polygon, or `None` when the hole does not touch
/// the boundary in exactly one contiguous run of edges on consecutive
/// outer edges. The run may wrap around a corner — a door at the end of a
/// wall shares its bottom run and its side run — or even run the whole
/// width of the wall (a doorway as wide as the wall, leaving only the
/// lintel); in every case the shared run is one contiguous chain in the
/// hole, on outer edges that follow each other with no gaps and no repeats.
fn try_notch_merge(outer: &[(f32, f32)], hole: &[(f32, f32)]) -> Option<Vec<(f32, f32)>> {
    let m = hole.len();
    let n = outer.len();
    // Which outer edge (if any) does each hole edge lie on?
    let mut edge_on: Vec<Option<usize>> = Vec::with_capacity(m);
    for i in 0..m {
        let a = hole[i];
        let b = hole[(i + 1) % m];
        let mut found = None;
        for e in 0..n {
            if point_on_segment(a, outer[e], outer[(e + 1) % n])
                && point_on_segment(b, outer[e], outer[(e + 1) % n])
            {
                found = Some(e);
                break;
            }
        }
        edge_on.push(found);
    }
    // The shared edges must form exactly one contiguous cyclic run, on a
    // run of consecutive outer edges (the run may wrap around a corner: a
    // door at the end of a wall shares its bottom run and its side run).
    // A hole lying entirely on the boundary is not a notch at all.
    let shared_count = edge_on.iter().filter(|e| e.is_some()).count();
    if shared_count == 0 || shared_count == m {
        return None;
    }
    let mut run_starts = 0;
    let mut run_start = 0;
    for i in 0..m {
        if edge_on[i].is_some() && edge_on[(i + m - 1) % m].is_none() {
            run_starts += 1;
            run_start = i;
        }
    }
    if run_starts != 1 {
        return None;
    }
    let run_end_edge = (run_start + shared_count - 1) % m;
    let run_end = (run_end_edge + 1) % m;
    // The outer edges along the run, in hole order. They must step by at
    // most one outer edge at a time, always in the same cyclic direction,
    // with no outer edge visited twice — otherwise the run jumps between
    // non-adjacent edges or doubles back, and it is not a single notch.
    let seq: Vec<usize> = (0..shared_count)
        .map(|j| edge_on[(run_start + j) % m].unwrap())
        .collect();
    let mut step: Option<i32> = None; // +1 or -1 along the outer edges
    for j in 0..shared_count - 1 {
        let d = (seq[j + 1] as i32 - seq[j] as i32).rem_euclid(n as i32);
        if d == 0 {
            continue;
        }
        if d != 1 && d != n as i32 - 1 {
            return None; // jump to a non-adjacent outer edge
        }
        let s = if d == 1 { 1 } else { -1 };
        match step {
            None => step = Some(s),
            Some(prev) if prev != s => return None, // direction reversal
            _ => {}
        }
    }
    {
        let mut seen: Vec<usize> = Vec::new();
        for &e in &seq {
            if seen.contains(&e) {
                return None; // an outer edge visited twice
            }
            seen.push(e);
        }
    }
    // First / last outer edge of the replaced chain, in outer order.
    let (e_first, e_last) = match step {
        None => (seq[0], seq[0]),
        Some(-1) => (*seq.last().unwrap(), seq[0]),
        Some(1) => (seq[0], *seq.last().unwrap()),
        _ => unreachable!(),
    };
    // Every non-run hole vertex must lie strictly inside the outer polygon.
    let mut is_run_vertex = vec![false; m];
    let mut v = run_start;
    loop {
        is_run_vertex[v] = true;
        if v == run_end {
            break;
        }
        v = (v + 1) % m;
    }
    for (i, &p) in hole.iter().enumerate() {
        if !is_run_vertex[i] && classify_point(p, outer) != PointClass::Inside {
            return None;
        }
    }
    // The detour arc: from run_end back to run_start (cyclic, hole order).
    // Its edges (excluding the closing edge, which is the shared run) must
    // stay strictly inside and must not cross the outer boundary.
    let mut detour: Vec<(f32, f32)> = Vec::new();
    let mut v = run_end;
    loop {
        detour.push(hole[v]);
        if v == run_start {
            break;
        }
        v = (v + 1) % m;
    }
    if detour.len() < 2 {
        return None;
    }
    for i in 0..detour.len() - 1 {
        let a = detour[i];
        let b = detour[i + 1];
        let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        if classify_point(mid, outer) != PointClass::Inside {
            return None;
        }
        for e in 0..n {
            if segments_properly_cross(a, b, outer[e], outer[(e + 1) % n]) {
                return None;
            }
        }
    }
    // Order the detour from the e_first endpoint to the e_last endpoint.
    // On a single shared edge that means from the point nearer
    // outer[e_first] to the point nearer outer[e_first + 1]; across a
    // corner it means from the point on the first outer edge to the point
    // on the last one.
    if e_first == e_last {
        let oa = outer[e_first];
        let ob = outer[(e_first + 1) % n];
        let ab = (ob.0 - oa.0, ob.1 - oa.1);
        let l2 = ab.0 * ab.0 + ab.1 * ab.1;
        let t_of = |p: (f32, f32)| -> f32 {
            ((p.0 - oa.0) * ab.0 + (p.1 - oa.1) * ab.1) / l2
        };
        if t_of(hole[run_end]) > t_of(hole[run_start]) {
            detour.reverse();
        }
    } else {
        let on_first = |p: (f32, f32)| {
            point_on_segment(p, outer[e_first], outer[(e_first + 1) % n])
        };
        let on_last = |p: (f32, f32)| {
            point_on_segment(p, outer[e_last], outer[(e_last + 1) % n])
        };
        if on_last(detour[0]) && !on_first(detour[0]) {
            detour.reverse();
        }
    }
    // Build the new outer polygon: the kept outer arc, then the detour.
    // When the replaced chain wraps around outer vertex 0, the kept arc is
    // outer[e_last+1 ..= e_first]; otherwise it is outer[0..=e_first]
    // followed by outer[e_last+1..]. Consecutive duplicates are dropped.
    let mut new_outer: Vec<(f32, f32)> = Vec::with_capacity(n + detour.len());
    let push = |v: &mut Vec<(f32, f32)>, p: (f32, f32)| {
        if !v.last().map_or(false, |&last| same_point(last, p)) {
            v.push(p);
        }
    };
    if e_first <= e_last {
        for k in 0..=e_first {
            push(&mut new_outer, outer[k]);
        }
        for &p in &detour {
            push(&mut new_outer, p);
        }
        for k in e_last + 1..n {
            push(&mut new_outer, outer[k]);
        }
    } else {
        for k in e_last + 1..=e_first {
            push(&mut new_outer, outer[k]);
        }
        for &p in &detour {
            push(&mut new_outer, p);
        }
    }
    if new_outer.len() > 1 {
        if let (Some(&first), Some(&last)) = (new_outer.first(), new_outer.last()) {
            if same_point(first, last) {
                new_outer.pop();
            }
        }
    }
    if new_outer.len() < 3 {
        return None;
    }
    // Area check: the notch removes exactly the hole's area.
    let expected = signed_area_2d(outer).abs() - signed_area_2d(hole).abs();
    if (signed_area_2d(&new_outer).abs() - expected).abs() > 1e-3 * expected.max(1e-6) + 1e-6 {
        return None;
    }
    Some(new_outer)
}

// ---------------------------------------------------------------------------
// Public API.
// ---------------------------------------------------------------------------

/// Extrude an outer polygon (XY plane) from `z0` to `z1`, with hole
/// polygons cut through it.
///
/// Each hole is a closed polygon (list of `(x, y)` points). Holes must lie
/// strictly inside the outer polygon and must not overlap each other. The
/// hole walls are generated as side walls (so a window/door opening reads
/// as a real through-hole with interior faces).
///
/// Holes may be given CW or CCW; they are normalised internally. A hole
/// that shares one contiguous run of edges with the outer boundary — the
/// door case, where the hole's bottom edge lies on the wall's bottom edge —
/// is merged into the outer polygon as a notch instead of a void. The run
/// may span several consecutive outer edges (a door at the end of a wall,
/// or a doorway as wide as the wall).
///
/// Degenerate input never panics: an invalid hole is dropped (see the
/// module docs for the exact policy). With no holes, or when every hole is
/// dropped, the result is exactly [`extrude_mesh`] on the outer profile.
pub fn extrude_mesh_holes(
    outer: &[(f32, f32)],
    holes: &[Vec<(f32, f32)>],
    z0: f32,
    z1: f32,
) -> Mesh {
    // Fast path: no holes -> exactly the v1 extrude.
    if holes.is_empty() {
        return extrude_mesh(outer, z0, z1);
    }
    // Normalise the outer polygon (CCW, deduped).
    let mut outer_n = dedupe_poly(outer);
    if outer_n.len() < 3 || signed_area_2d(&outer_n).abs() < 1e-9 {
        return Mesh::new();
    }
    if signed_area_2d(&outer_n) < 0.0 {
        outer_n.reverse();
    }
    // Normalise holes (CW, deduped); drop degenerate ones.
    let mut hs: Vec<Vec<(f32, f32)>> = Vec::new();
    for h in holes {
        let mut p = dedupe_poly(h);
        if p.len() < 3 || signed_area_2d(&p).abs() < 1e-9 {
            continue;
        }
        // A self-intersecting hole is dropped here, not left to the cap
        // area check: a bowtie's signed area is one lobe minus the other,
        // so a triangulation reproducing the signed area still covers part
        // of the true void with cap.
        if is_self_intersecting(&p) {
            continue;
        }
        if signed_area_2d(&p) > 0.0 {
            p.reverse();
        }
        hs.push(p);
    }
    if hs.is_empty() {
        return extrude_mesh(outer, z0, z1);
    }
    // Classify + prune invalid / overlapping holes.
    let mut class: Vec<HoleClass> = hs.iter().map(|h| classify_hole(h, &outer_n)).collect();
    prune(&mut hs, &mut class);
    if hs.is_empty() {
        return extrude_mesh(outer, z0, z1);
    }
    // Notch merges (door case): absorb boundary-touching holes into the
    // outer polygon, re-validating the rest after each merge.
    let mut notched = false;
    let mut i = 0;
    while i < hs.len() {
        if class[i] == HoleClass::Notch {
            match try_notch_merge(&outer_n, &hs[i]) {
                Some(new_outer) => {
                    outer_n = new_outer;
                    notched = true;
                    hs.remove(i);
                    class.remove(i);
                    class = hs.iter().map(|h| classify_hole(h, &outer_n)).collect();
                    prune(&mut hs, &mut class);
                    i = 0;
                    continue;
                }
                None => {
                    hs.remove(i);
                    class.remove(i);
                    continue;
                }
            }
        }
        i += 1;
    }
    if hs.is_empty() {
        return if notched {
            extrude_mesh(&outer_n, z0, z1)
        } else {
            extrude_mesh(outer, z0, z1)
        };
    }
    // Bridge the remaining (strictly-inside) holes; verify the cap
    // triangulation by area and by topology, dropping the last bridged
    // hole and retrying on failure, so a bad bridge can only ever lose
    // a hole.
    let mut kept = hs.clone();
    let mut result: Option<(Vec<MVert>, Vec<[usize; 3]>)> = None;
    while !kept.is_empty() {
        let (merged, bridged) = build_merged(&outer_n, &kept);
        if bridged.is_empty() {
            break;
        }
        let pts: Vec<(f32, f32)> = merged.iter().map(|w| w.p).collect();
        let tris = triangulate_merged(&pts);
        let expected = signed_area_2d(&outer_n).abs()
            - bridged
                .iter()
                .map(|h| signed_area_2d(h).abs())
                .sum::<f32>();
        let got = tri_area_sum(&tris, &pts);
        if (got - expected).abs() <= 1e-3 * expected.max(1e-6) + 1e-6
            && triangulation_ok(&tris, &merged)
        {
            result = Some((merged, tris));
            break;
        }
        // Drop the last bridged hole from `kept` and retry.
        if let Some(last) = bridged.last() {
            if let Some(pos) = kept.iter().position(|h| h == last) {
                kept.remove(pos);
            } else {
                kept.pop();
            }
        } else {
            break;
        }
    }
    let (merged, tris) = match result {
        Some(r) => r,
        None => {
            return if notched {
                extrude_mesh(&outer_n, z0, z1)
            } else {
                extrude_mesh(outer, z0, z1)
            };
        }
    };
    // Build the mesh: caps from the triangulation, walls from the merged
    // polygon's non-bridge edges.
    let mut m = Mesh::new();
    let pts: Vec<(f32, f32)> = merged.iter().map(|w| w.p).collect();
    for [i0, i1, i2] in &tris {
        let (x0, y0) = pts[*i0];
        let (x1, y1) = pts[*i1];
        let (x2, y2) = pts[*i2];
        m.push_tri(
            [x0, y0, z1],
            [x1, y1, z1],
            [x2, y2, z1],
            [0.0, 0.0, 1.0],
        );
        m.push_tri(
            [x0, y0, z0],
            [x2, y2, z0],
            [x1, y1, z0],
            [0.0, 0.0, -1.0],
        );
    }
    let n = merged.len();
    for k in 0..n {
        if merged[k].kind == EdgeKind::Bridge {
            continue;
        }
        let (ax, ay) = merged[k].p;
        let (bx, by) = merged[(k + 1) % n].p;
        let (ex, ey) = (bx - ax, by - ay);
        // Outward normal for a CCW outer edge, into-the-void normal for a
        // CW hole edge: both are (ey, -ex).
        let nx = ey;
        let ny = -ex;
        let len = (nx * nx + ny * ny).sqrt();
        if len < 1e-9 {
            continue;
        }
        let normal = [nx / len, ny / len, 0.0];
        let a0 = [ax, ay, z0];
        let b0 = [bx, by, z0];
        let b1 = [bx, by, z1];
        let a1 = [ax, ay, z1];
        m.push_quad(a0, b0, b1, a1, normal);
    }
    m
}
