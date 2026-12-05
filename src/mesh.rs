//! Core mesh type for Atello.
//!
//! A `Mesh` is an indexed triangle mesh with positions, normals and UVs.
//! All geometry in Atello is mesh-based (no B-rep CAD kernel): primitives,
//! extrudes and revolves all produce `Mesh` values, and operations combine
//! meshes by concatenation.

use glam::{Mat3, Mat4, Vec3};

/// An indexed triangle mesh (Z-up, metres).
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    pub fn face_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Axis-aligned bounding box as (min, max). None when empty.
    pub fn bbox(&self) -> Option<([f32; 3], [f32; 3])> {
        if self.positions.is_empty() {
            return None;
        }
        let mut min = self.positions[0];
        let mut max = self.positions[0];
        for p in &self.positions[1..] {
            for i in 0..3 {
                if p[i] < min[i] {
                    min[i] = p[i];
                }
                if p[i] > max[i] {
                    max[i] = p[i];
                }
            }
        }
        Some((min, max))
    }

    /// Push one triangle with an explicit (flat) normal.
    pub fn push_tri(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3], n: [f32; 3]) {
        let base = self.positions.len() as u32;
        self.positions.push(a);
        self.positions.push(b);
        self.positions.push(c);
        self.normals.push(n);
        self.normals.push(n);
        self.normals.push(n);
        // Simple planar UVs from the two dominant axes of the normal.
        let uv = |p: [f32; 3]| -> [f32; 2] {
            let ax = n[0].abs();
            let ay = n[1].abs();
            if ax >= ay && ax >= n[2].abs() {
                [p[1], p[2]]
            } else if ay >= n[2].abs() {
                [p[0], p[2]]
            } else {
                [p[0], p[1]]
            }
        };
        self.uvs.push(uv(a));
        self.uvs.push(uv(b));
        self.uvs.push(uv(c));
        self.indices.push(base);
        self.indices.push(base + 1);
        self.indices.push(base + 2);
    }

    /// Push one quad (two triangles) with an explicit (flat) normal.
    pub fn push_quad(&mut self, a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3], n: [f32; 3]) {
        self.push_tri(a, b, c, n);
        self.push_tri(a, c, d, n);
    }

    /// Push one vertex with an explicit normal + uv (for smooth surfaces).
    pub fn push_vert(&mut self, p: [f32; 3], n: [f32; 3], uv: [f32; 2]) -> u32 {
        let idx = self.positions.len() as u32;
        self.positions.push(p);
        self.normals.push(n);
        self.uvs.push(uv);
        idx
    }

    /// Push one triangle by vertex indices.
    pub fn push_tri_idx(&mut self, a: u32, b: u32, c: u32) {
        self.indices.push(a);
        self.indices.push(b);
        self.indices.push(c);
    }

    /// Append another mesh (indices re-based). Used by `add` / `array`.
    pub fn append(&mut self, other: &Mesh) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        self.uvs.extend_from_slice(&other.uvs);
        self.indices
            .extend(other.indices.iter().map(|i| i + base));
    }

    /// Return a copy transformed by a 4x4 matrix.
    /// Normals use the inverse-transpose of the 3x3 part (correct for
    /// rotation + uniform/non-uniform scale).
    pub fn transformed(&self, m: &Mat4) -> Mesh {
        let mut out = Mesh::new();
        out.positions = self
            .positions
            .iter()
            .map(|p| {
                let v = m.transform_point3(Vec3::from_array(*p));
                v.to_array()
            })
            .collect();
        let m3 = Mat3::from_mat4(*m);
        let nmat = m3.inverse().transpose();
        out.normals = self
            .normals
            .iter()
            .map(|n| {
                let v = nmat * Vec3::from_array(*n);
                let v = if v.length_squared() > 1e-12 {
                    v.normalize()
                } else {
                    v
                };
                v.to_array()
            })
            .collect();
        out.uvs = self.uvs.clone();
        out.indices = self.indices.clone();
        out
    }

    pub fn translated(&self, x: f32, y: f32, z: f32) -> Mesh {
        self.transformed(&Mat4::from_translation(Vec3::new(x, y, z)))
    }

    /// Rotate by degrees around X, then Y, then Z (extrinsic XYZ euler).
    pub fn rotated(&self, rx_deg: f32, ry_deg: f32, rz_deg: f32) -> Mesh {
        let m = Mat4::from_euler(
            glam::EulerRot::XYZ,
            rx_deg.to_radians(),
            ry_deg.to_radians(),
            rz_deg.to_radians(),
        );
        self.transformed(&m)
    }

    pub fn scaled(&self, sx: f32, sy: f32, sz: f32) -> Mesh {
        self.transformed(&Mat4::from_scale(Vec3::new(sx, sy, sz)))
    }

    /// Mirror across the given axis ("x" | "y" | "z").
    /// A mirror flips winding, so triangle order is reversed to keep
    /// outward-facing normals.
    pub fn mirrored(&self, axis: char) -> Mesh {
        let (sx, sy, sz) = match axis {
            'x' => (-1.0, 1.0, 1.0),
            'y' => (1.0, -1.0, 1.0),
            _ => (1.0, 1.0, -1.0),
        };
        let mut m = self.scaled(sx, sy, sz);
        // Reverse winding on every triangle.
        for tri in m.indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
        m
    }
}

/// A named part: one mesh + one material.
#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
    pub mesh: Mesh,
    pub material: Material,
}

/// A simple PBR material (colour + metalness + roughness).
#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    pub color: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
}

impl Default for Material {
    fn default() -> Self {
        Material {
            name: "default".to_string(),
            color: [0.8, 0.8, 0.8],
            metallic: 0.0,
            roughness: 0.8,
        }
    }
}

/// A scene: an ordered set of named parts.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub parts: Vec<Part>,
}

impl Scene {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Part> {
        self.parts.iter_mut().find(|p| p.name == name)
    }

    /// Insert or replace a part by name.
    pub fn set(&mut self, part: Part) {
        if let Some(slot) = self.parts.iter_mut().find(|p| p.name == part.name) {
            *slot = part;
        } else {
            self.parts.push(part);
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.parts.retain(|p| p.name != name);
    }

    /// Parts that are exported (names not starting with `_`).
    pub fn exported(&self) -> Vec<&Part> {
        self.parts
            .iter()
            .filter(|p| !p.name.starts_with('_'))
            .collect()
    }

    pub fn total_vertices(&self) -> usize {
        self.parts.iter().map(|p| p.mesh.vertex_count()).sum()
    }

    pub fn total_faces(&self) -> usize {
        self.parts.iter().map(|p| p.mesh.face_count()).sum()
    }

    /// Overall bounding box across all parts.
    pub fn bbox(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut min: Option<[f32; 3]> = None;
        let mut max: Option<[f32; 3]> = None;
        for part in &self.parts {
            if let Some((lo, hi)) = part.mesh.bbox() {
                min = Some(match min {
                    None => lo,
                    Some(m) => [m[0].min(lo[0]), m[1].min(lo[1]), m[2].min(lo[2])],
                });
                max = Some(match max {
                    None => hi,
                    Some(m) => [m[0].max(hi[0]), m[1].max(hi[1]), m[2].max(hi[2])],
                });
            }
        }
        match (min, max) {
            (Some(lo), Some(hi)) => Some((lo, hi)),
            _ => None,
        }
    }
}
