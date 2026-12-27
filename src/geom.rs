//! Procedural geometry: primitives, extrude and revolve.
//!
//! All builders are original implementations producing `Mesh` values.
//! Coordinates are Z-up, metres. Primitives are centred at the origin
//! unless noted; use `at=` / `z0=` (or `move`) to place them.

use crate::mesh::Mesh;

/// Axis-aligned box centred at the origin, size (sx, sy, sz).
pub fn box_mesh(sx: f32, sy: f32, sz: f32) -> Mesh {
    let hx = sx / 2.0;
    let hy = sy / 2.0;
    let hz = sz / 2.0;
    let mut m = Mesh::new();
    // +X / -X
    m.push_quad(
        [hx, -hy, -hz],
        [hx, hy, -hz],
        [hx, hy, hz],
        [hx, -hy, hz],
        [1.0, 0.0, 0.0],
    );
    m.push_quad(
        [-hx, hy, -hz],
        [-hx, -hy, -hz],
        [-hx, -hy, hz],
        [-hx, hy, hz],
        [-1.0, 0.0, 0.0],
    );
    // +Y / -Y
    // NOTE: these two quads were wound inward in v1 (geometric normal
    // opposite the declared normal), so the +/-Y faces of every box
    // rendered as black backfaces. Fixed: vertex order swapped so the
    // geometric normal matches the declared normal.
    m.push_quad(
        [hx, hy, -hz],
        [-hx, hy, -hz],
        [-hx, hy, hz],
        [hx, hy, hz],
        [0.0, 1.0, 0.0],
    );
    m.push_quad(
        [-hx, -hy, -hz],
        [hx, -hy, -hz],
        [hx, -hy, hz],
        [-hx, -hy, hz],
        [0.0, -1.0, 0.0],
    );
    // +Z / -Z
    m.push_quad(
        [-hx, -hy, hz],
        [hx, -hy, hz],
        [hx, hy, hz],
        [-hx, hy, hz],
        [0.0, 0.0, 1.0],
    );
    m.push_quad(
        [hx, -hy, -hz],
        [-hx, -hy, -hz],
        [-hx, hy, -hz],
        [hx, hy, -hz],
        [0.0, 0.0, -1.0],
    );
    m
}

/// Flat card in XY plane, centred, UV 0..1 (alpha leaf cards).
/// Two triangles; pair with an alpha texture kind (double-sided).
pub fn card_mesh(w: f32, h: f32) -> Mesh {
    let (hx, hy) = (w / 2.0, h / 2.0);
    let mut m = Mesh::new();
    let a = m.push_vert([-hx, -hy, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0]);
    let b = m.push_vert([hx, -hy, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0]);
    let c = m.push_vert([hx, hy, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0]);
    let d = m.push_vert([-hx, hy, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0]);
    m.push_tri_idx(a, b, c);
    m.push_tri_idx(a, c, d);
    m
}

/// Cylinder along Z, centred at the origin, height `h`, radius `r`.
/// `segs` is the radial segment count (>= 3).
pub fn cyl_mesh(r: f32, h: f32, segs: usize) -> Mesh {
    cone_mesh(r, r, h, segs)
}

/// Cone / frustum along Z, centred at the origin.
/// `r0` = radius at the bottom (z = -h/2), `r1` = radius at the top.
pub fn cone_mesh(r0: f32, r1: f32, h: f32, segs: usize) -> Mesh {
    let segs = segs.max(3);
    let z0 = -h / 2.0;
    let z1 = h / 2.0;
    let mut m = Mesh::new();

    // Side wall (smooth normals, interpolated between bottom/top radius).
    // Normal of a frustum side at angle a: (cos a, sin a, slope) normalised,
    // where slope = (r0 - r1) / h.
    let slope = (r0 - r1) / h;
    let mut ring0: Vec<u32> = Vec::with_capacity(segs + 1);
    let mut ring1: Vec<u32> = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let a = 2.0 * std::f32::consts::PI * (i as f32) / (segs as f32);
        let (ca, sa) = (a.cos(), a.sin());
        let n = {
            let mut v = [ca, sa, slope];
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if len > 1e-9 {
                v = [v[0] / len, v[1] / len, v[2] / len];
            }
            v
        };
        let u = (i as f32) / (segs as f32);
        ring0.push(m.push_vert([r0 * ca, r0 * sa, z0], n, [u, 0.0]));
        ring1.push(m.push_vert([r1 * ca, r1 * sa, z1], n, [u, 1.0]));
    }
    for i in 0..segs {
        // Outward winding: viewed from outside, triangles are CCW.
        // At a cone apex one edge of each quad collapses to a point.
        // Keep the per-sector normals, but emit only the real triangle.
        if r0 > 0. {
            m.push_tri_idx(ring0[i], ring0[i + 1], ring1[i + 1]);
        }
        if r1 > 0. {
            m.push_tri_idx(ring0[i], ring1[i + 1], ring1[i]);
        }
    }

    // Bottom cap (normal -Z) and top cap (normal +Z), as triangle fans.
    if r0 > 0.0 {
        for i in 0..segs {
            let a0 = 2.0 * std::f32::consts::PI * (i as f32) / (segs as f32);
            let a1 = 2.0 * std::f32::consts::PI * ((i + 1) as f32) / (segs as f32);
            let p0 = [r0 * a0.cos(), r0 * a0.sin(), z0];
            let p1 = [r0 * a1.cos(), r0 * a1.sin(), z0];
            m.push_tri([0.0, 0.0, z0], p1, p0, [0.0, 0.0, -1.0]);
        }
    }
    if r1 > 0.0 {
        for i in 0..segs {
            let a0 = 2.0 * std::f32::consts::PI * (i as f32) / (segs as f32);
            let a1 = 2.0 * std::f32::consts::PI * ((i + 1) as f32) / (segs as f32);
            let p0 = [r1 * a0.cos(), r1 * a0.sin(), z1];
            let p1 = [r1 * a1.cos(), r1 * a1.sin(), z1];
            m.push_tri([0.0, 0.0, z1], p0, p1, [0.0, 0.0, 1.0]);
        }
    }
    m
}

/// UV sphere centred at the origin, radius `r`.
/// `segs` = longitudinal segments; latitude uses segs/2 rings.
pub fn sphere_mesh(r: f32, segs: usize) -> Mesh {
    let segs = segs.max(4);
    let rings = (segs / 2).max(2);
    let mut m = Mesh::new();
    // Grid of vertices: ring j (0..=rings) at latitude, column i (0..=segs).
    let mut grid: Vec<Vec<u32>> = Vec::new();
    for j in 0..=rings {
        let phi = std::f32::consts::PI * (j as f32) / (rings as f32); // 0..pi
        let (sp, cp) = (phi.sin(), phi.cos());
        let mut row: Vec<u32> = Vec::with_capacity(segs + 1);
        for i in 0..=segs {
            let theta = 2.0 * std::f32::consts::PI * (i as f32) / (segs as f32);
            let (st, ct) = (theta.sin(), theta.cos());
            let n = [sp * ct, sp * st, cp];
            let p = [r * n[0], r * n[1], r * n[2]];
            row.push(m.push_vert(p, n, [(i as f32) / (segs as f32), (j as f32) / (rings as f32)]));
        }
        grid.push(row);
    }
    for j in 0..rings {
        for i in 0..segs {
            let a = grid[j][i];
            let b = grid[j][i + 1];
            let c = grid[j + 1][i + 1];
            let d = grid[j + 1][i];
            // Skip degenerate triangles at the poles (a==b or c==d).
            // NOTE: the two conditions were inverted in v1 (each pole emitted
            // the degenerate triangle and skipped the real cap), so every
            // sphere had a hole at both poles. Fixed in v2: (a,d,c) is
            // degenerate only when c==d (bottom pole, j+1 == rings), and
            // (a,c,b) is degenerate only when a==b (top pole, j == 0).
            if j + 1 < rings {
                m.push_tri_idx(a, d, c);
            }
            if j > 0 {
                m.push_tri_idx(a, c, b);
            }
        }
    }
    m
}

// ---------------------------------------------------------------------------
// 2D polygon helpers (for extrude)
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

fn point_in_triangle_2d(
    p: (f32, f32),
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
) -> bool {
    // Barycentric sign test (inclusive of edges).
    let d = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)| {
        (p0.0 - p2.0) * (p1.1 - p2.1) - (p1.0 - p2.0) * (p0.1 - p2.1)
    };
    let d0 = d(p, a, b);
    let d1 = d(p, b, c);
    let d2 = d(p, c, a);
    let has_neg = d0 < -1e-9 || d1 < -1e-9 || d2 < -1e-9;
    let has_pos = d0 > 1e-9 || d1 > 1e-9 || d2 > 1e-9;
    !(has_neg && has_pos)
}

/// Triangulate a simple polygon (CCW or CW) by ear clipping.
/// Returns triangle index triples into `poly`. Falls back to a fan if the
/// polygon is degenerate.
pub fn triangulate_2d(poly: &[(f32, f32)]) -> Vec<[usize; 3]> {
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
            let cross = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
            if cross <= 1e-9 {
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

/// Extrude a closed 2D polygon (XY plane) from z0 to z1.
/// Produces caps + side walls. No holes in v1.
pub fn extrude_mesh(profile: &[(f32, f32)], z0: f32, z1: f32) -> Mesh {
    let mut m = Mesh::new();
    let n = profile.len();
    if n < 3 {
        return m;
    }
    let tris = triangulate_2d(profile);
    // Top cap (normal +Z), bottom cap (normal -Z).
    for [i0, i1, i2] in &tris {
        let (x0, y0) = profile[*i0];
        let (x1, y1) = profile[*i1];
        let (x2, y2) = profile[*i2];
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
    // Side walls: outward normal from each edge (assuming CCW profile).
    let ccw = signed_area_2d(profile) >= 0.0;
    for i in 0..n {
        let j = (i + 1) % n;
        let (ax, ay) = profile[i];
        let (bx, by) = profile[j];
        let (ex, ey) = (bx - ax, by - ay);
        // Outward normal for a CCW polygon: (ey, -ex) normalised.
        let mut nx = ey;
        let mut ny = -ex;
        if !ccw {
            nx = -nx;
            ny = -ny;
        }
        let len = (nx * nx + ny * ny).sqrt();
        let normal = if len > 1e-9 {
            [nx / len, ny / len, 0.0]
        } else {
            [0.0, 0.0, 0.0]
        };
        let a0 = [ax, ay, z0];
        let b0 = [bx, by, z0];
        let b1 = [bx, by, z1];
        let a1 = [ax, ay, z1];
        if ccw {
            m.push_quad(a0, b0, b1, a1, normal);
        } else {
            m.push_quad(b0, a0, a1, b1, normal);
        }
    }
    m
}

/// Revolve a profile of (radius, z) points around the Z axis.
/// Profile should run bottom-to-top; ends at r=0 auto-close.
/// `segs` is the radial segment count.
pub fn revolve_mesh(profile: &[(f32, f32)], segs: usize) -> Mesh {
    let segs = segs.max(3);
    let mut m = Mesh::new();
    if profile.len() < 2 {
        return m;
    }
    // Build rings; a profile point at r=0 becomes a single pole vertex.
    let mut rings: Vec<Vec<u32>> = Vec::new();
    let mut pole: Vec<Option<u32>> = Vec::new();
    for &(r, z) in profile {
        if r.abs() < 1e-9 {
            let idx = m.push_vert([0.0, 0.0, z], [0.0, 0.0, 1.0], [0.5, 0.5]);
            rings.push(vec![idx]);
            pole.push(Some(idx));
        } else {
            let mut ring: Vec<u32> = Vec::with_capacity(segs + 1);
            for i in 0..=segs {
                let a = 2.0 * std::f32::consts::PI * (i as f32) / (segs as f32);
                let (ca, sa) = (a.cos(), a.sin());
                // Smooth normal: approximate from profile tangent.
                ring.push(m.push_vert(
                    [r * ca, r * sa, z],
                    [ca, sa, 0.0],
                    [(i as f32) / (segs as f32), z],
                ));
            }
            rings.push(ring);
            pole.push(None);
        }
    }
    // Fix ring normals from the profile slope (dr/dz) for a smooth lathe.
    // Recompute per-vertex: normal = (cos a, sin a, -dr/dz) normalised.
    for (k, &(r, _)) in profile.iter().enumerate() {
        if r.abs() < 1e-9 {
            continue;
        }
        let drdz = if k == 0 {
            (profile[1].0 - profile[0].0) / (profile[1].1 - profile[0].1).max(1e-9)
        } else if k + 1 >= profile.len() {
            (profile[k].0 - profile[k - 1].0) / (profile[k].1 - profile[k - 1].1).max(1e-9)
        } else {
            (profile[k + 1].0 - profile[k - 1].0)
                / (profile[k + 1].1 - profile[k - 1].1).max(1e-9)
        };
        for (i, &vi) in rings[k].iter().enumerate() {
            let a = 2.0 * std::f32::consts::PI * (i as f32) / (segs as f32);
            let (ca, sa) = (a.cos(), a.sin());
            let mut n = [ca, sa, -drdz];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if len > 1e-9 {
                n = [n[0] / len, n[1] / len, n[2] / len];
            }
            m.normals[vi as usize] = n;
        }
    }
    // Connect consecutive rings.
    for k in 0..rings.len() - 1 {
        match (pole[k], pole[k + 1]) {
            (Some(p0), None) => {
                // Fan from bottom pole to next ring.
                for i in 0..segs {
                    m.push_tri_idx(p0, rings[k + 1][i + 1], rings[k + 1][i]);
                }
            }
            (None, Some(p1)) => {
                // Fan from ring to top pole.
                for i in 0..segs {
                    m.push_tri_idx(rings[k][i], rings[k][i + 1], p1);
                }
            }
            (None, None) => {
                // Outward winding: viewed from outside, triangles are CCW.
                for i in 0..segs {
                    let a = rings[k][i];
                    let b = rings[k][i + 1];
                    let c = rings[k + 1][i + 1];
                    let d = rings[k + 1][i];
                    m.push_tri_idx(a, c, d);
                    m.push_tri_idx(a, b, c);
                }
            }
            (Some(_), Some(_)) => {}
        }
    }
    m
}
