//! Local edge bevels on closed, outward-wound triangle meshes.
//!
//! Work on planar regions so a diagonal never sets the available width.
//! Each selected edge replaces a pair of face boundaries with two parallel
//! offsets and a strip between them. Build the ends once per corner so the
//! adjoining faces, strips and caps all consume identical samples.

mod corner;
mod intersection;
mod topology;

use crate::Mesh;
use glam::DVec3;
use std::collections::{BTreeMap, BTreeSet};
use topology::{Solid, Triangles};

pub(crate) const MAX_SEGMENTS: usize = 128;

type Edge = (usize, usize);
fn edge(a: usize, b: usize) -> Edge {
    (a.min(b), a.max(b))
}

/// List maximal straight creases as pairs of indices into `mesh.positions`.
/// Each endpoint uses the first index at that position, including across
/// shading seams. Indices refer to this mesh only, before further edits.
pub fn feature_edges(mesh: &Mesh) -> Result<Vec<(u32, u32)>, String> {
    let solid = Solid::read(mesh).map_err(|e| format!("bevel: {e}"))?;
    Ok(solid
        .sides
        .keys()
        .filter(|(a, b)| a < b)
        .map(|&(a, b)| (a as u32, b as u32))
        .collect())
}

/// Chamfer (`segments = 1`) or round selected geometric edges. Width is
/// the perpendicular setback in metres on each incident face. Pass
/// unordered pairs of zero-based position indices, e.g. from [feature_edges].
/// A constituent CSG edge selects its whole straight crease.
///
/// Requires a closed, consistently outward-wound solid. Selected endpoints
/// must have three incident creases. Widths that collapse or
/// cross faces and incompatible corner joins return an error.
/// Like CSG, output has geometric flat normals and planar UVs. New samples
/// inherit the original corner colour (first index at a seam).
///
/// ```
/// let cube = atello::geom::box_mesh(1., 1., 1.);
/// let rounded = atello::bevel::bevel(&cube, &[(0, 1)], 0.1, 4)?;
/// assert!(rounded.face_count() > cube.face_count());
/// # Ok::<(), String>(())
/// ```
pub fn bevel(
    mesh: &Mesh,
    edges: &[(u32, u32)],
    width: f32,
    segments: usize,
) -> Result<Mesh, String> {
    if !width.is_finite() || width <= 0.0 {
        return Err("bevel: width must be finite and positive".into());
    }
    if !(1..=MAX_SEGMENTS).contains(&segments) {
        return Err(format!(
            "bevel: segments must be an integer in 1..={MAX_SEGMENTS}"
        ));
    }
    if edges.is_empty() {
        return Err("bevel: select at least one edge".into());
    }
    let solid = Solid::read(mesh).map_err(|e| format!("bevel: {e}"))?;
    if f64::from(width) <= solid.eps {
        return Err("bevel: width is below mesh precision".into());
    }
    let mut selected = BTreeSet::new();
    for &(a, b) in edges {
        let key = solid.resolve(a, b).map_err(|e| format!("bevel: {e}"))?;
        if !selected.insert(key) {
            return Err(format!("bevel: duplicate edge ({a},{b})"));
        }
    }
    let mut job = Bevel {
        solid,
        selected,
        width: width.into(),
        segments,
        colors: &mesh.colors,
        paths: BTreeMap::new(),
        profiles: BTreeMap::new(),
        out: Mesh::new(),
    };
    job.build().map_err(|e| format!("bevel: {e}"))?;
    let surface = Triangles::read(&job.out, false)
        .map_err(|e| format!("bevel: invalid width or precision: {e}"))?;
    intersection::check(&surface).map_err(|e| format!("bevel: {e}"))?;
    Ok(job.out)
}

struct Bevel<'a> {
    solid: Solid,
    selected: BTreeSet<Edge>,
    width: f64,
    segments: usize,
    colors: &'a [[f32; 3]],
    // (vertex, face) -> from incoming to outgoing side in face order.
    paths: BTreeMap<(usize, usize), Vec<DVec3>>,
    // (vertex, neighbour) -> samples from left face to right looking
    // out along the edge. At the other end this order is reversed.
    profiles: BTreeMap<Edge, Vec<DVec3>>,
    out: Mesh,
}

// For a turn of theta, distance from the first tangent line is
// r*(1-cos(t*theta)). Divide by the full setback, using half-angles
// to avoid cancellation. These weights also project the arc onto an
// oblique end plane without changing its perpendicular cross-section.
fn arc(origin: DVec3, a: DVec3, b: DVec3, theta: f64, segments: usize) -> Vec<DVec3> {
    let weight = |t: f64| ((t * theta * 0.5).sin() / (theta * 0.5).sin()).powi(2);
    let mut result = vec![a];
    for i in 1..segments {
        let t = i as f64 / segments as f64;
        result.push(origin + (a - origin) * weight(1.0 - t) + (b - origin) * weight(t));
    }
    result.push(b);
    result
}

impl Bevel<'_> {
    fn build(&mut self) -> Result<(), String> {
        for v in 0..self.solid.neighbours.len() {
            self.corner(v)?;
        }
        for (f, face) in self.solid.faces.iter().enumerate() {
            let mut rings = Vec::new();
            for ring in &face.rings {
                let mut path = Vec::new();
                for (i, &v) in ring.iter().enumerate() {
                    let w = ring[(i + 1) % ring.len()];
                    let a = self.path(v, f);
                    let b = self.path(w, f);
                    let dir = (self.solid.points[w] - self.solid.points[v]).normalize();
                    if (b[0] - a[a.len() - 1]).dot(dir) <= self.solid.eps {
                        return Err(format!("width consumes edge ({v},{w})"));
                    }
                    path.extend(a.iter().map(|&p| (p, v)));
                }
                rings.push(path);
            }
            face_mesh(rings, face.normal, &mut self.out, self.colors)?;
        }
        for &(v, w) in &self.selected {
            let a = &self.profiles[&(v, w)];
            let b = &self.profiles[&(w, v)];
            let dir = (self.solid.points[w] - self.solid.points[v]).normalize();
            for i in 0..=self.segments {
                let j = self.segments - i;
                if (b[j] - a[i]).dot(dir) <= self.solid.eps {
                    return Err(format!("width folds the strip at edge ({v},{w})"));
                }
                if i > 0 {
                    emit(
                        &mut self.out,
                        self.colors,
                        [a[i - 1], a[i], b[j]],
                        [v, v, w],
                    )?;
                    emit(
                        &mut self.out,
                        self.colors,
                        [a[i - 1], b[j], b[j + 1]],
                        [v, w, w],
                    )?;
                }
            }
        }
        Ok(())
    }

    fn path(&self, v: usize, f: usize) -> &[DVec3] {
        self.paths
            .get(&(v, f))
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(&self.solid.points[v]))
    }
}

fn face_mesh(
    mut rings: Vec<Vec<(DVec3, usize)>>,
    n: DVec3,
    out: &mut Mesh,
    colors: &[[f32; 3]],
) -> Result<(), String> {
    // Project onto a local right-handed frame. A connected planar
    // region has one CCW outer ring, followed by any CW holes.
    let origin = rings
        .first()
        .and_then(|r| r.first())
        .ok_or("face has no boundary")?
        .0;
    let x = n.any_orthonormal_vector();
    let y = n.cross(x);
    let mut projected = vec![];
    let mut outer = None;
    for (i, ring) in rings.iter().enumerate() {
        let mut area = 0.0;
        let mut pts = vec![];
        for (j, &(p, _)) in ring.iter().enumerate() {
            let d = p - origin;
            let e = ring[(j + 1) % ring.len()].0 - origin;
            area += d.cross(e).dot(n);
            pts.push((d.dot(x) as f32, d.dot(y) as f32));
        }
        if area > 0.0 && outer.replace(i).is_some() {
            return Err("width inverts a hole".into());
        }
        projected.push(pts);
    }
    let i = outer.ok_or("width consumes a face")?;
    rings.swap(0, i);
    projected.swap(0, i);
    let vertices: Vec<_> = rings.into_iter().flatten().collect();
    let tris = crate::holes::triangulate_face(&projected)
        .ok_or("cannot triangulate face at this width or precision")?;
    for t in tris {
        let p = t.map(|i| vertices[i].0);
        if (p[1] - p[0]).cross(p[2] - p[0]).dot(n) <= 0.0 {
            return Err("width inverts a face triangle".into());
        }
        emit(out, colors, p, t.map(|i| vertices[i].1))?;
    }
    Ok(())
}

fn emit(
    out: &mut Mesh,
    colors: &[[f32; 3]],
    points: [DVec3; 3],
    parents: [usize; 3],
) -> Result<(), String> {
    let [a, b, c] = points.map(|p| p.as_vec3().as_dvec3());
    let n = (b - a)
        .cross(c - a)
        .try_normalize()
        .ok_or("width or precision produces a degenerate triangle")?;
    if out.vertex_count() > u32::MAX as usize - 3 {
        return Err("too many bevel vertices".into());
    }
    out.push_tri(
        a.as_vec3().to_array(),
        b.as_vec3().to_array(),
        c.as_vec3().to_array(),
        n.as_vec3().to_array(),
    );
    if !colors.is_empty() {
        let i = out.vertex_count() - 3;
        out.colors.resize(i + 3, [1.0; 3]);
        out.colors[i..].copy_from_slice(&parents.map(|j| colors[j]));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{box_mesh, cyl_mesh};

    #[test]
    fn circular_samples_have_equal_angles_even_for_oblique_ends() {
        for degrees in [15.0_f64, 90.0, 120.0] {
            let theta = degrees.to_radians();
            let a = DVec3::new(1., 0., 0.3);
            let b = DVec3::new(-theta.cos(), theta.sin(), -0.2);
            let points = arc(DVec3::ZERO, a, b, theta, 7);
            assert_eq!((points[0], points[7]), (a, b));
            let r = 1.0 / (theta / 2.0).tan();
            for (i, p) in points.iter().enumerate() {
                let t = theta * i as f64 / 7.;
                assert!((p.x - (1. - r * t.sin())).abs() < 1e-12);
                assert!((p.y - r * (1. - t.cos())).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn seam_indices_and_reversed_edges_refer_to_one_crease() {
        let m = cyl_mesh(1., 2., 32);
        assert_eq!(feature_edges(&m).unwrap().len(), 96);
        let a = bevel(&m, &[(0, 1)], 0.05, 3).unwrap();
        let b = bevel(&m, &[(65, 64)], 0.05, 3).unwrap();
        assert_eq!(a.positions, b.positions);
        assert!(bevel(&m, &[(0, 1), (65, 64)], 0.05, 3)
            .unwrap_err()
            .contains("duplicate"));
    }

    #[test]
    fn invalid_requests_and_broken_meshes_return_errors() {
        let m = box_mesh(1., 1., 1.);
        for w in [0., -1., 1., 1e-10, 100., f32::MAX, f32::NAN, f32::INFINITY] {
            assert!(bevel(&m, &[(0, 1)], w, 1).unwrap_err().contains("width"));
        }
        for n in [0, 129, usize::MAX] {
            assert!(bevel(&m, &[(0, 1)], 0.1, n)
                .unwrap_err()
                .contains("segments"));
        }
        for edges in [
            vec![],
            vec![(1, 1)],
            vec![(0, 3)],
            vec![(0, 2)],
            vec![(0, 11)],
            vec![(0, u32::MAX)],
        ] {
            assert!(bevel(&m, &edges, 0.1, 1).unwrap_err().contains("edge"));
        }
        assert!(bevel(&m, &feature_edges(&m).unwrap(), 0.5, 3)
            .unwrap_err()
            .contains("width"));
        let mut broken = m.clone();
        broken.indices[0] = u32::MAX;
        assert!(bevel(&broken, &[(0, 1)], 0.1, 1).is_err());
        broken = m.clone();
        broken.indices.truncate(33);
        assert!(bevel(&broken, &[(0, 1)], 0.1, 1)
            .unwrap_err()
            .contains("boundary"));
        broken = m.clone();
        broken.positions[5][0] = f32::NAN;
        assert!(bevel(&broken, &[(0, 1)], 0.1, 1).is_err());
        broken = m.clone();
        broken.append(&m.translated(1., 1., 1.));
        assert!(bevel(&broken, &[(0, 1)], 0.1, 1)
            .unwrap_err()
            .contains("non-manifold vertex"));
    }
}
