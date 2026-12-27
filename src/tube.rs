//! Tube / arc sweep.
//!
//! Original implementation: sweep a circle of constant radius along a
//! polyline path (`tube_mesh`) or along a circular arc (`arc_mesh`).
//! All geometry is Z-up, metres, matching the rest of Atello.
//!
//! # Frame method — parallel transport (rotation-minimising frames)
//!
//! A naive sweep that builds each ring from a fixed "up" vector twists
//! whenever the path turns, and breaks entirely when the path runs
//! parallel to that up vector. Instead, each ring's frame is built by
//! *parallel transport*:
//!
//! 1. Tangents: at interior points the tangent is the normalised average
//!    of the incoming and outgoing segment directions (a miter tangent, so
//!    the ring at a corner sits in the bisector plane and the two tube
//!    legs meet cleanly); at the ends it is the single adjacent segment.
//! 2. Initial normal: any unit vector perpendicular to the first tangent
//!    (chosen from the least-aligned world axis, so it never degenerates).
//! 3. Propagation: the normal is carried from one ring to the next by the
//!    smallest rotation that takes tangent `t[i]` to `t[i+1]` (Rodrigues
//!    rotation about `t[i] x t[i+1]`). This is the rotation-minimising
//!    frame: the tube does not twist around its own centreline, it only
//!    follows the path's curvature.
//! 4. Closed loops: parallel transport around a closed loop generally
//!    returns the normal rotated by a residual (holonomy) angle. The
//!    residual is measured after one full transport and distributed
//!    evenly over all rings, so the seam closes with no visible twist
//!    step. (For a planar loop the residual is exactly zero.)
//!
//! Ring vertices are `p + r * (cos a * N + sin a * B)` with `B = T x N`,
//! and the stored normal is the same radial direction, giving smooth
//! shading. Winding follows the `cone_mesh` convention (outward = CCW
//! viewed from outside): for consecutive rings `k`, `k+1` and radial
//! indices `j`, `j+1`, the triangles are `(k,j) (k,j+1) (k+1,j+1)` and
//! `(k,j) (k+1,j+1) (k+1,j)`.
//!
//! # Limits (documented)
//!
//! * Sharp corners pinch: the ring at a corner sits in the bisector
//!   (miter) plane, so the cross-section perpendicular to the path at a
//!   corner is an ellipse of area `pi r^2 cos(theta/2)` for a corner
//!   angle `theta` — a single 90° corner therefore has a 0.707 area
//!   factor at the joint, and the volume of a segment between two
//!   miter rings is `pi r^2 L cos(theta/2)` (a segment between a
//!   perpendicular end ring and a miter ring is the average,
//!   `pi r^2 L (1 + cos(theta/2)) / 2`). This is the standard
//!   parallel-transport sweep behaviour (same as three.js
//!   TubeGeometry): subdivide a sharp corner into two or more smaller
//!   corners to recover a near-circular section (two 45° corners give
//!   ~0.95 of `pi r^2 L`). For a corner angle near 180° (path doubling
//!   back) the miter plane is nearly parallel to both legs, so the
//!   ring stretches and the two legs overlap/self-intersect near the
//!   joint. Corners up to ~90° are clean; beyond ~120° the joint
//!   degrades gracefully but visibly, and a 180° reversal is
//!   degenerate.
//! * The tube radius must be small compared to the local radius of
//!   curvature of the path and to the shortest segment length, or
//!   neighbouring rings intersect (same as any sweep; no self-
//!   intersection test is performed).
//! * Closed loops are detected by first point == last point (within
//!   1e-6 m). A loop whose endpoints merely almost coincide is treated
//!   as open and capped.

use glam::Vec3;

use crate::mesh::Mesh;

/// Points closer together than this are treated as duplicates.
const DUP_EPS: f32 = 1e-9;
/// Endpoints closer than this count as a closed loop.
const CLOSE_EPS: f32 = 1e-6;

/// Sweep a circle of radius `r` along a polyline path.
///
/// `segs` is the radial segment count around the tube (>= 3; smaller
/// values are clamped to 3). The path is closed (no end caps) when the
/// first and last points coincide; otherwise both ends get flat caps
/// with outward normals. Degenerate input (< 2 distinct points, or
/// `r <= 0`) yields an empty mesh; duplicate consecutive points are
/// skipped.
pub fn tube_mesh(points: &[[f32; 3]], r: f32, segs: usize) -> Mesh {
    tube_mesh_radii(points, &[], r, r, segs)
}

/// Tapered tube (experiment): radius lerps r0->r1 along path length,
/// or per-point `radii` when non-empty (len must match points; values
/// <= 0 clamp to a near-point so branch tips can close).
pub fn tube_mesh_radii(points: &[[f32; 3]], radii: &[f32], r0: f32, r1: f32, segs: usize) -> Mesh {
    let segs = segs.max(3);
    let mut m = Mesh::new();
    let r = r0.max(r1);
    if !r.is_finite() || r <= 0.0 {
        return m;
    }

    // Deduplicate consecutive points.
    let mut pts: Vec<Vec3> = Vec::with_capacity(points.len());
    let mut kept_radii: Vec<f32> = Vec::new();
    for (idx, p) in points.iter().enumerate() {
        let v = Vec3::from_array(*p);
        if !v.is_finite() {
            return Mesh::new();
        }
        if let Some(last) = pts.last() {
            if (*last - v).length_squared() < DUP_EPS * DUP_EPS {
                continue;
            }
        }
        pts.push(v);
        if !radii.is_empty() {
            kept_radii.push(radii.get(idx).copied().unwrap_or(r1).max(0.0001));
        }
    }
    if pts.len() < 2 {
        return m;
    }

    // Closed loop? Drop the duplicated endpoint and join last->first.
    let closed = (pts[0] - pts[pts.len() - 1]).length() < CLOSE_EPS;
    if closed {
        pts.pop();
        kept_radii.pop();
        if pts.len() < 2 {
            return Mesh::new();
        }
    }
    let n = pts.len();

    // Tangents (miter-averaged at interior points / corners).
    let mut tangents: Vec<Vec3> = Vec::with_capacity(n);
    for i in 0..n {
        let t = if closed {
            let prev = pts[(i + n - 1) % n];
            let next = pts[(i + 1) % n];
            (next - prev).normalize_or_zero()
        } else if i == 0 {
            (pts[1] - pts[0]).normalize_or_zero()
        } else if i + 1 == n {
            (pts[n - 1] - pts[n - 2]).normalize_or_zero()
        } else {
            (pts[i + 1] - pts[i - 1]).normalize_or_zero()
        };
        tangents.push(t);
    }

    // Parallel-transport frames (N, B) per ring.
    let mut normals: Vec<Vec3> = Vec::with_capacity(n);
    let mut binormals: Vec<Vec3> = Vec::with_capacity(n);
    let n0 = initial_normal(tangents[0]);
    normals.push(n0);
    binormals.push(tangents[0].cross(n0).normalize_or_zero());
    for i in 1..n {
        let (nn, bb) = transport(
            normals[i - 1],
            tangents[i - 1],
            tangents[i],
        );
        normals.push(nn);
        binormals.push(bb);
    }
    if closed {
        // Measure the holonomy: transport the last frame back to the
        // first tangent and compare with the initial normal.
        let (n_close, _) = transport(normals[n - 1], tangents[n - 1], tangents[0]);
        let angle = signed_angle_around(n_close, normals[0], tangents[0]);
        if angle.abs() > 1e-6 {
            // Distribute the corrective twist evenly over the rings.
            for i in 1..n {
                let a = -angle * (i as f32) / (n as f32);
                let (nn, bb) = rotate_around_axis(normals[i], tangents[i], a);
                normals[i] = nn;
                binormals[i] = bb;
            }
        }
    }

    // Cumulative path length for the v coordinate (0..1 along the tube).
    let total_len = path_length(&pts, closed);
    let mut v_of: Vec<f32> = Vec::with_capacity(n);
    let mut len_of: Vec<f32> = Vec::with_capacity(n);
    let mut acc = 0.0f32;
    for i in 0..n {
        if i > 0 {
            acc += (pts[i] - pts[i - 1]).length();
        }
        v_of.push(if total_len > 0.0 { acc / total_len } else { 0.0 });
        len_of.push(acc);
    }

    // Rings: segs+1 vertices each (last duplicates the first, for a clean
    // UV seam — same convention as cone_mesh; the seam vertices coincide
    // geometrically, so the mesh is watertight in the geometric sense).
    let mut rings: Vec<Vec<u32>> = Vec::with_capacity(n);
    for i in 0..n {
        let mut ring: Vec<u32> = Vec::with_capacity(segs + 1);
        for j in 0..=segs {
            let a = 2.0 * std::f32::consts::PI * (j as f32) / (segs as f32);
            let (ca, sa) = (a.cos(), a.sin());
            let dir = normals[i] * ca + binormals[i] * sa;
            let ri = if !kept_radii.is_empty() {
                kept_radii[i.min(kept_radii.len() - 1)]
            } else {
                r0 + (r1 - r0) * v_of[i]
            }
            .max(0.0001);
            // Taper slope dr/ds tilts the true surface normal back
            // along the tangent: n = normalize(dir - tangent * dr/ds).
            let drds = if total_len > 0.0 { (r1 - r0) / total_len } else { 0.0 };
            let nrm = if kept_radii.is_empty() && drds != 0.0 {
                (dir - tangents[i] * drds).normalize_or_zero()
            } else {
                dir.normalize_or_zero()
            };
            let p = pts[i] + dir * ri;
            ring.push(m.push_vert(
                p.to_array(),
                nrm.to_array(),
                // Metre UVs (round-4): bark texture tiles per metre
                // around and along the tube instead of stretching.
                [(j as f32) / (segs as f32) * 2.0 * std::f32::consts::PI * ri,
                 len_of[i]],
            ));
        }
        rings.push(ring);
    }

    // Side wall. For a closed loop the last ring joins back to ring 0.
    let ring_pairs = n - 1 + usize::from(closed);
    for k in 0..ring_pairs {
        let k2 = (k + 1) % n;
        for j in 0..segs {
            let a = rings[k][j];
            let b = rings[k][j + 1];
            let c = rings[k2][j + 1];
            let d = rings[k2][j];
            m.push_tri_idx(a, b, c);
            m.push_tri_idx(a, c, d);
        }
    }

    // Flat end caps for open paths (none for closed loops).
    if !closed {
        cap(&mut m, &rings[0], pts[0], -tangents[0], segs, true);
        cap(&mut m, &rings[n - 1], pts[n - 1], tangents[n - 1], segs, false);
    }
    m
}

/// Sweep a circle of radius `tube_r` along a circular arc of radius
/// `radius` in the XY plane centred at `center`, from `a0_deg` to
/// `a1_deg` (degrees, either direction). A full 360° sweep closes into
/// a torus (no caps). For a lantern handle the arc is in a vertical
/// plane — rotate the result into place (e.g. `rot(90, 0, 0)`).
///
/// The arc is sampled every ~10° of sweep (finer for short arcs), so
/// the centreline follows the true circle to within
/// `radius * (1 - cos(5°))` ≈ 0.4% of `radius`.
pub fn arc_mesh(
    center: [f32; 3],
    radius: f32,
    tube_r: f32,
    a0_deg: f32,
    a1_deg: f32,
    segs: usize,
) -> Mesh {
    let sweep = a1_deg - a0_deg;
    if !radius.is_finite() || radius <= 0.0 || sweep.abs() < 1e-6 {
        return Mesh::new();
    }
    let steps = ((sweep.abs() / 10.0).ceil() as usize).max(2);
    let c = Vec3::from_array(center);
    let mut points: Vec<[f32; 3]> = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let a = (a0_deg + sweep * (i as f32) / (steps as f32)).to_radians();
        points.push((c + Vec3::new(radius * a.cos(), radius * a.sin(), 0.0)).to_array());
    }
    tube_mesh(&points, tube_r, segs)
}

/// Total path length (including the closing segment for a loop).
fn path_length(pts: &[Vec3], closed: bool) -> f32 {
    let mut len = 0.0f32;
    for i in 1..pts.len() {
        len += (pts[i] - pts[i - 1]).length();
    }
    if closed && pts.len() > 1 {
        len += (pts[0] - pts[pts.len() - 1]).length();
    }
    len
}

/// Any unit vector perpendicular to `t`: pick the least-aligned world
/// axis and orthogonalise against `t`.
fn initial_normal(t: Vec3) -> Vec3 {
    let axes = [Vec3::X, Vec3::Y, Vec3::Z];
    let mut best = axes[0];
    let mut best_abs = t.dot(axes[0]).abs();
    for &a in &axes[1..] {
        let d = t.dot(a).abs();
        if d < best_abs {
            best_abs = d;
            best = a;
        }
    }
    (best - t * t.dot(best)).normalize_or_zero()
}

/// Parallel-transport normal `n` (perpendicular to `t0`) to the frame
/// of tangent `t1`: rotate by the smallest rotation taking `t0` to
/// `t1`. Returns the transported normal and the matching binormal
/// (`t1 x n'`).
fn transport(n: Vec3, t0: Vec3, t1: Vec3) -> (Vec3, Vec3) {
    let axis = t0.cross(t1);
    let s = axis.length();
    let c = t0.dot(t1).clamp(-1.0, 1.0);
    let n2 = if s < 1e-12 {
        if c > 0.0 {
            n // (near-)parallel tangents: frame unchanged
        } else {
            -n // 180° reversal: rotate the normal half a turn
        }
    } else {
        rotate_around_axis(n, axis / s, s.atan2(c)).0
    };
    let b2 = t1.cross(n2).normalize_or_zero();
    (n2, b2)
}

/// Rotate vector `v` about unit axis `k` by `angle` radians
/// (Rodrigues). Returns the rotated vector and `k x v'` (unused here,
/// kept for symmetry with `transport`).
fn rotate_around_axis(v: Vec3, k: Vec3, angle: f32) -> (Vec3, Vec3) {
    let (s, c) = angle.sin_cos();
    let r = v * c + k.cross(v) * s + k * k.dot(v) * (1.0 - c);
    let r = r.normalize_or_zero();
    (r, k.cross(r).normalize_or_zero())
}

/// Signed angle from `a` to `b` around unit axis `k` (right-hand rule).
fn signed_angle_around(a: Vec3, b: Vec3, k: Vec3) -> f32 {
    (a.cross(b).dot(k)).atan2(a.dot(b).clamp(-1.0, 1.0))
}

/// Flat end cap: a triangle fan from a centre vertex. `start` selects
/// the winding for a start cap (normal `-tangent`) vs an end cap
/// (normal `+tangent`).
fn cap(m: &mut Mesh, ring: &[u32], centre: Vec3, n: Vec3, segs: usize, start: bool) {
    let nrm = n.normalize_or_zero().to_array();
    let cpos = centre.to_array();
    for j in 0..segs {
        let p0 = m.positions[ring[j] as usize];
        let p1 = m.positions[ring[j + 1] as usize];
        if start {
            // (centre, p1, p0): geometric normal is -tangent.
            m.push_tri(cpos, p1, p0, nrm);
        } else {
            // (centre, p0, p1): geometric normal is +tangent.
            m.push_tri(cpos, p0, p1, nrm);
        }
    }
}
