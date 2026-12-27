//! Check the actual f32 surface, including nonlocal collisions (e.g. a
//! bevel reaching a hole). Only the shared edge or vertex may be in common.
use super::topology::Triangles;
use crate::surface::Triangle;

pub(super) fn check(surface: &Triangles) -> Result<(), String> {
    let mut tris: Vec<_> = surface
        .tris
        .iter()
        .map(|&t| Triangle::new(t, &surface.points))
        .collect();
    tris.sort_by(|a, b| a.lo.x.total_cmp(&b.lo.x));
    let tol = surface.eps * 1e-5;
    for (i, a) in tris.iter().enumerate() {
        for b in &tris[i + 1..] {
            if b.lo.x > a.hi.x + tol {
                break;
            }
            if (a.lo - b.hi).max_element() > tol || (b.lo - a.hi).max_element() > tol {
                continue;
            }
            let shared = a.ids.iter().filter(|v| b.ids.contains(v)).count();
            let overlap = if shared >= 2 {
                // Across a shared side, coplanar faces that double back
                // have opposite normals. Noncoplanar faces meet only there.
                shared == 3 || (a.normal + b.normal).length() < 1e-9
            } else {
                a.crosses(b, tol) || b.crosses(a, tol)
            };
            if overlap {
                return Err("width causes intersecting or overlapping faces".into());
            }
        }
    }
    Ok(())
}
