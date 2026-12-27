//! Recover the solid's edges from triangle soup. Neither render indices
//! (normal/UV splits) nor individual triangle sides are modelling edges.
use super::{edge, Edge};
use crate::surface::weld;
use crate::Mesh;
use glam::DVec3;
use std::collections::{BTreeMap, HashMap};

pub(super) struct Triangles {
    pub points: Vec<DVec3>,
    ids: Vec<usize>,
    pub tris: Vec<[usize; 3]>,
    sides: BTreeMap<Edge, usize>,
    pub eps: f64,
}

impl Triangles {
    pub fn read(mesh: &Mesh, weld_seams: bool) -> Result<Self, String> {
        let n = mesh.vertex_count();
        if n == 0
            || mesh.indices.is_empty()
            || mesh.indices.len() % 3 != 0
            || mesh.indices.iter().any(|&i| i as usize >= n)
        {
            return Err("expected nonempty triangles with valid vertex indices".into());
        }
        if !mesh.colors.is_empty() && mesh.colors.len() != n
            || mesh.colors.iter().flatten().any(|x| !x.is_finite())
        {
            return Err("invalid vertex colours".into());
        }
        let points: Vec<_> = mesh
            .positions
            .iter()
            .map(|p| DVec3::from_array(p.map(f64::from)))
            .collect();
        if points.iter().any(|p| !p.is_finite()) {
            return Err("non-finite mesh position".into());
        }
        let lo = points.iter().copied().fold(points[0], DVec3::min);
        let hi = points.iter().copied().fold(points[0], DVec3::max);
        let scale = (hi - lo).max_element();
        if scale == 0.0 {
            return Err("zero extent mesh".into());
        }
        let eps = scale * 5e-7;
        let ids = if weld_seams {
            weld(&points, lo, eps)
        } else {
            // No tolerance on output: a small crack must fail validation.
            let mut exact = HashMap::new();
            points
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let key = p.to_array().map(|x| if x == 0.0 { 0 } else { x.to_bits() });
                    *exact.entry(key).or_insert(i)
                })
                .collect()
        };
        let mut tris = Vec::with_capacity(mesh.face_count());
        let mut sides = BTreeMap::new();
        let mut links = vec![BTreeMap::new(); n];
        let mut volume6 = 0.0;
        for t in mesh.indices.as_chunks::<3>().0 {
            let tri = t.map(|i| ids[i as usize]);
            let [a, b, c] = tri.map(|i| points[i]);
            let cross = (b - a).cross(c - a);
            if cross.length() <= eps * eps {
                return Err(format!("degenerate triangle {}", tris.len()));
            }
            volume6 += (a - lo).dot(cross);
            for k in 0..3 {
                let (u, v, w) = (tri[k], tri[(k + 1) % 3], tri[(k + 2) % 3]);
                if sides.insert((u, v), tris.len()).is_some() {
                    return Err(format!(
                        "non-manifold or inconsistently wound edge ({u},{v})"
                    ));
                }
                links[u].insert(v, w);
            }
            tris.push(tri);
        }
        for &(u, v) in sides.keys() {
            if !sides.contains_key(&(v, u)) {
                return Err(format!("open boundary at edge ({u},{v})"));
            }
        }
        // Two shells touching at one point pass edge counts. A manifold
        // vertex also has exactly one cycle in its link.
        for (v, mut link) in links.into_iter().enumerate() {
            if let Some(&first) = link.keys().next() {
                let mut next = first;
                while let Some(j) = link.remove(&next) {
                    next = j;
                }
                if next != first || !link.is_empty() {
                    return Err(format!("non-manifold vertex {v}"));
                }
            }
        }
        if volume6 <= 0.0 {
            return Err("expected a solid with outward winding and positive volume".into());
        }
        Ok(Self {
            points,
            ids,
            tris,
            sides,
            eps,
        })
    }
}

pub(super) struct Face {
    pub normal: DVec3,
    pub rings: Vec<Vec<usize>>,
}

pub(super) struct Solid {
    pub points: Vec<DVec3>,
    pub faces: Vec<Face>,
    pub sides: BTreeMap<Edge, usize>,
    pub neighbours: Vec<Vec<usize>>,
    pub eps: f64,
    ids: Vec<usize>,
    aliases: BTreeMap<Edge, Edge>,
}

impl Solid {
    pub fn read(mesh: &Mesh) -> Result<Self, String> {
        let Triangles {
            points,
            ids,
            tris,
            sides,
            eps,
        } = Triangles::read(mesh, true)?;
        let normals: Vec<_> = tris
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| points[i]);
                (b - a).cross(c - a).normalize()
            })
            .collect();
        // Flood fill coplanar triangles. Use the seed plane to avoid
        // drifting around a curved surface in very small steps.
        let mut faces = Vec::new();
        let mut owner = vec![usize::MAX; tris.len()];
        for seed in 0..tris.len() {
            if owner[seed] != usize::MAX {
                continue;
            }
            let normal = normals[seed];
            let origin = points[tris[seed][0]];
            let mut stack = vec![seed];
            owner[seed] = faces.len();
            while let Some(i) = stack.pop() {
                let t = tris[i];
                for k in 0..3 {
                    let j = sides[&(t[(k + 1) % 3], t[k])];
                    if owner[j] == usize::MAX
                        && normals[j].distance(normal) < 1e-4
                        && tris[j]
                            .iter()
                            .all(|&v| (points[v] - origin).dot(normal).abs() <= 4.0 * eps)
                    {
                        owner[j] = faces.len();
                        stack.push(j);
                    }
                }
            }
            faces.push(Face {
                normal,
                rings: Vec::new(),
            });
        }
        let mut next = BTreeMap::new();
        let mut degree = vec![0; points.len()];
        for (&(a, b), &i) in &sides {
            if owner[i] != owner[sides[&(b, a)]] {
                if next.insert((owner[i], a), b).is_some() {
                    return Err(format!("pinched planar face at vertex {a}"));
                }
                degree[a] += 1;
            }
        }
        // A CSG plane can split a straight edge many times. Track each
        // constituent side as an alias of the same maximal edge.
        let mut logical = BTreeMap::new();
        let mut aliases = BTreeMap::new();
        let mut neighbours = vec![vec![]; points.len()];
        while let Some(&(f, start)) = next.keys().next() {
            let mut ring = vec![];
            let mut a = start;
            loop {
                ring.push(a);
                a = next.remove(&(f, a)).ok_or("broken face boundary")?;
                if a == start {
                    break;
                }
            }
            let first = ring
                .iter()
                .position(|&v| degree[v] != 2)
                .ok_or("face has no corners")?;
            ring.rotate_left(first);
            let mut corners = vec![];
            let mut i = 0;
            ring.push(ring[0]);
            for j in 1..ring.len() {
                let (a, b) = (ring[i], ring[j]);
                if degree[b] == 2 {
                    continue;
                }
                let axis = (points[b] - points[a]).normalize_or_zero();
                for pair in ring[i..=j].windows(2) {
                    if (points[pair[0]] - points[a]).cross(axis).length() > 4.0 * eps
                        || (points[pair[1]] - points[pair[0]]).dot(axis) <= 0.0
                    {
                        return Err("nonlinear or folded edge subdivision".into());
                    }
                    aliases.insert(edge(pair[0], pair[1]), edge(a, b));
                }
                aliases.insert(edge(a, b), edge(a, b));
                if logical.insert((a, b), f).is_some() {
                    return Err("ambiguous feature edge".into());
                }
                neighbours[a].push(b);
                corners.push(a);
                i = j;
            }
            if corners.len() < 3 {
                return Err("invalid planar face".into());
            }
            faces[f].rings.push(corners);
        }
        if logical.is_empty() || logical.keys().any(|&(a, b)| !logical.contains_key(&(b, a))) {
            return Err("inconsistent feature edges".into());
        }
        Ok(Self {
            points,
            faces,
            sides: logical,
            neighbours,
            eps,
            ids,
            aliases,
        })
    }

    pub fn resolve(&self, a: u32, b: u32) -> Result<Edge, String> {
        let (Some(&u), Some(&v)) = (self.ids.get(a as usize), self.ids.get(b as usize)) else {
            return Err(format!("edge ({a},{b}) has a vertex index out of range"));
        };
        self.aliases.get(&edge(u, v)).copied().ok_or_else(|| {
            format!("edge ({a},{b}) is not a crease (coincident, coplanar or unconnected vertices)")
        })
    }
}
