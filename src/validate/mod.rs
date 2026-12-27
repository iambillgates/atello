//! Read-only checks for a closed, oriented triangle solid. Shading seams
//! are joined by position. Measurements use the resulting f64 surface.
//! See [validate] and [validate_scene] for scope and failure semantics.
mod intersection;
mod topology;

use crate::surface::{weld, Triangle};
use crate::{Mesh, Part, Scene};
use glam::DVec3;
use serde::Serialize;

pub const MAX_EXAMPLES: usize = 3;

/// Limits automatic expansion of GPU instances, not ordinary meshes.
pub const MAX_EXPANDED_VERTICES_OR_FACES: usize = 1_000_000;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Tolerances {
    /// Longest axis of the finite referenced bounding box, in metres.
    pub scale: f64,
    pub weld: f64,
    pub twice_area: f64,
    pub intersection: f64,
    pub volume: f64,
    pub normal_length: f64,
    pub min_normal_dot: f64,
}

impl Tolerances {
    fn new(scale: f64) -> Self {
        Self {
            scale,
            weld: scale * 5e-7,
            twice_area: scale.powi(2) * 1e-12,
            intersection: scale * 1e-10,
            volume: scale.powi(3) * 1e-15,
            normal_length: 1e-4,
            min_normal_dot: 1e-6,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    EmptyMesh,
    TrailingIndices,
    IndexOutOfRange,
    NonFinitePosition,
    NormalCountMismatch,
    NonFiniteNormal,
    NonUnitNormal,
    NormalAgainstWinding,
    DegenerateTriangle,
    BoundaryEdge,
    NonManifoldEdge,
    NonManifoldVertex,
    InconsistentWinding,
    SelfIntersection,
    NegativeVolume,
    ZeroVolume,
    InvertedCavity,
    InvalidInstance,
    InstanceLimit,
}

/// Original zero-based indices (expanded order for baked instances).
/// Edge endpoints and link failures use representative vertex indices.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    Mesh,
    Index { offset: usize, value: u32 },
    Vertex(usize),
    Triangle(usize),
    Corner { triangle: usize, vertex: usize },
    Edge([usize; 2]),
    Pair([usize; 2]),
    Instance(usize),
}

#[derive(Clone, Debug, Serialize)]
pub struct Issue {
    pub kind: IssueKind,
    pub count: usize,
    pub examples: Vec<Location>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ValidationReport {
    pub valid: bool,
    /// False for missing faces, unusable triangles or unexpanded instances.
    pub complete: bool,
    /// Exactly two opposite uses of every geometric edge, on complete input.
    pub watertight: bool,
    pub manifold_edges: bool,
    pub manifold_vertices: bool,
    pub indices_valid: bool,
    pub positions_finite: bool,
    pub normals_valid: bool,
    pub triangles: usize,
    pub checked_triangles: usize,
    pub welded_vertices: usize,
    pub edges: usize,
    pub shells: usize,
    pub euler_characteristic: i64,
    pub surface_area: f64,
    /// Algebraic sum only for invalid meshes. Never take its absolute
    /// value to infer that an open or intersecting surface is a solid.
    pub signed_volume: f64,
    /// Shell orientation is classified only for closed, non-intersecting manifolds.
    pub orientation_checked: bool,
    pub candidate_pairs: usize,
    pub self_intersections: usize,
    pub tolerances: Tolerances,
    pub issues: Vec<Issue>,
}

impl ValidationReport {
    fn new(triangles: usize) -> Self {
        Self {
            valid: true,
            complete: true,
            watertight: false,
            manifold_edges: false,
            manifold_vertices: false,
            indices_valid: true,
            positions_finite: true,
            normals_valid: true,
            triangles,
            checked_triangles: 0,
            welded_vertices: 0,
            edges: 0,
            shells: 0,
            euler_characteristic: 0,
            surface_area: 0.,
            signed_volume: 0.,
            orientation_checked: false,
            candidate_pairs: 0,
            self_intersections: 0,
            tolerances: Tolerances::new(0.),
            issues: Vec::new(),
        }
    }

    pub fn issue_count(&self, kind: IssueKind) -> usize {
        self.issues
            .iter()
            .find(|i| i.kind == kind)
            .map_or(0, |i| i.count)
    }

    fn record(&mut self, kind: IssueKind, location: Location) {
        self.valid = false;
        let issue = match self.issues.iter_mut().find(|i| i.kind == kind) {
            Some(i) => i,
            None => {
                self.issues.push(Issue {
                    kind,
                    count: 0,
                    examples: Vec::new(),
                });
                self.issues.last_mut().unwrap()
            }
        };
        issue.count += 1;
        if issue.examples.len() < MAX_EXAMPLES {
            issue.examples.push(location);
        }
    }
}

struct Face {
    source: usize,
    tri: Triangle,
}

/// Check a mesh without modifying it. Invalid faces are diagnosed before
/// dereferencing any indices and omitted from topology and measurements.
/// Instances are checked together in baked order if safe to expand.
/// A bad instance buffer or an expansion over budget yields an incomplete
/// report for the base mesh instead of silently accepting it.
///
/// ```
/// let report = atello::validate::validate(&atello::geom::box_mesh(1., 2., 3.));
/// assert!(report.valid && report.watertight);
/// assert_eq!(report.signed_volume, 6.);
/// ```
pub fn validate(mesh: &Mesh) -> ValidationReport {
    use IssueKind::*;
    let mut r = ValidationReport::new(mesh.face_count());
    let n = mesh.vertex_count();
    if mesh.face_count() == 0 {
        r.record(EmptyMesh, Location::Mesh);
        r.complete = false;
    }
    if mesh.indices.len() % 3 != 0 {
        let offset = mesh.face_count() * 3;
        r.record(
            TrailingIndices,
            Location::Index {
                offset,
                value: mesh.indices[offset],
            },
        );
        r.indices_valid = false;
    }
    let mut used = vec![false; n];
    for (offset, &value) in mesh.indices.iter().enumerate() {
        if let Some(v) = used.get_mut(value as usize) {
            *v = true;
        } else {
            r.record(IndexOutOfRange, Location::Index { offset, value });
            r.indices_valid = false;
        }
    }
    r.complete &= r.indices_valid;
    if mesh.normals.len() != n {
        r.record(NormalCountMismatch, Location::Mesh);
        r.normals_valid = false;
    }
    let normals: Vec<_> = mesh
        .normals
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let v = DVec3::from_array(p.map(f64::from));
            if !v.is_finite() {
                r.record(NonFiniteNormal, Location::Vertex(i));
                r.normals_valid = false;
            } else if (v.length() - 1.).abs() > r.tolerances.normal_length {
                r.record(NonUnitNormal, Location::Vertex(i));
                r.normals_valid = false;
            }
            v.try_normalize()
        })
        .collect();
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = -lo;
    let points: Vec<_> = mesh
        .positions
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let v = DVec3::from_array(p.map(f64::from));
            if !v.is_finite() {
                r.record(NonFinitePosition, Location::Vertex(i));
                r.positions_finite = false;
            } else if used[i] {
                lo = lo.min(v);
                hi = hi.max(v);
                return v;
            }
            // Exclude unused vertices from the scale and seam representatives.
            DVec3::NAN
        })
        .collect();

    if !mesh.instances.is_empty() {
        for (i, m) in mesh.instances.iter().enumerate() {
            let det = glam::Mat3::from_mat4(*m).determinant();
            if !m.is_finite() || !det.is_finite() || det == 0. || m.row(3) != glam::Vec4::W {
                r.record(InvalidInstance, Location::Instance(i));
            }
        }
        if n.max(mesh.face_count())
            .saturating_mul(mesh.instances.len())
            > MAX_EXPANDED_VERTICES_OR_FACES
        {
            r.record(InstanceLimit, Location::Mesh);
        }
        // bake() offsets u32 indices and normalizes normals. Check both
        // first, so it cannot overflow or hide a malformed source buffer.
        if r.valid {
            return validate(&mesh.bake());
        }
        r.complete = false;
    }

    r.tolerances = Tolerances::new((hi - lo).max_element().max(0.));
    let faces = read_faces(mesh, &points, &normals, lo, &mut r);
    r.checked_triangles = faces.len();
    r.complete &= r.checked_triangles == r.triangles;
    if !faces.is_empty() {
        let components = topology::check(&faces, n, &mut r);
        intersection::check(&faces, &components, &mut r);
    }
    r
}

fn read_faces(
    mesh: &Mesh,
    points: &[DVec3],
    normals: &[Option<DVec3>],
    lo: DVec3,
    r: &mut ValidationReport,
) -> Vec<Face> {
    use IssueKind::*;
    let tol = r.tolerances;
    let ids = if tol.scale > 0. {
        weld(points, lo, tol.weld)
    } else {
        (0..points.len()).collect()
    };
    let mut faces = Vec::with_capacity(r.triangles);
    for (source, t) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let raw = t.map(|v| v as usize);
        if raw
            .iter()
            .any(|&v| v >= points.len() || !points[v].is_finite())
        {
            continue;
        }
        let vs = raw.map(|v| ids[v]);
        let [a, b, c] = vs.map(|i| points[i]);
        let cross = (b - a).cross(c - a);
        // Do not let welding conceal a collinear input face or a
        // disagreement between the stored normal and the original face.
        let [x, y, z] = raw.map(|i| points[i]);
        let original = (y - x).cross(z - x);
        if cross.length() <= tol.twice_area || original.length() <= tol.twice_area {
            r.record(DegenerateTriangle, Location::Triangle(source));
            continue;
        }
        let tri = Triangle::new(vs, points);
        let original_normal = original.normalize();
        // Smooth normals can differ from the face normal. Every corner
        // must still point into the positive geometric hemisphere.
        for vertex in raw {
            if let Some(Some(v)) = normals.get(vertex) {
                if v.dot(tri.normal).min(v.dot(original_normal)) <= tol.min_normal_dot {
                    r.record(
                        NormalAgainstWinding,
                        Location::Corner {
                            triangle: source,
                            vertex,
                        },
                    );
                    r.normals_valid = false;
                }
            }
        }
        r.surface_area += cross.length() * 0.5;
        r.signed_volume += (a - lo).dot(cross) / 6.;
        faces.push(Face { source, tri });
    }
    faces
}

#[derive(Clone, Debug, Serialize)]
pub struct PartReport {
    pub name: String,
    pub report: ValidationReport,
}

#[derive(Clone, Debug, Serialize)]
pub struct SceneReport {
    pub valid: bool,
    pub complete: bool,
    pub parts: Vec<PartReport>,
    pub invalid_parts: usize,
    pub issues: usize,
    pub shells: usize,
    pub signed_volume: f64,
    pub surface_area: f64,
    pub euler_characteristic: i64,
    pub self_intersections: usize,
}

/// Independent checks on exported parts. Totals are sums, with no
/// cross-part intersection check or Boolean union.
pub fn validate_scene(scene: &Scene) -> SceneReport {
    SceneReport::from_parts(scene.exported())
}

impl SceneReport {
    /// Also supports inspecting a named local part.
    pub fn from_parts<'a>(parts: impl IntoIterator<Item = &'a Part>) -> Self {
        let mut total = Self {
            valid: true,
            complete: true,
            parts: Vec::new(),
            invalid_parts: 0,
            issues: 0,
            shells: 0,
            signed_volume: 0.,
            surface_area: 0.,
            euler_characteristic: 0,
            self_intersections: 0,
        };
        for part in parts {
            let report = validate(&part.mesh);
            total.invalid_parts += usize::from(!report.valid);
            total.complete &= report.complete;
            total.issues += report.issues.iter().map(|i| i.count).sum::<usize>();
            total.shells += report.shells;
            total.signed_volume += report.signed_volume;
            total.surface_area += report.surface_area;
            total.euler_characteristic += report.euler_characteristic;
            total.self_intersections += report.self_intersections;
            total.parts.push(PartReport {
                name: part.name.clone(),
                report,
            });
        }
        total.complete &= !total.parts.is_empty();
        total.valid = total.complete && total.invalid_parts == 0;
        total
    }
}
