//! Atello-Pipe: a small, token-efficient pipe language for Muse.
//!
//! Syntax (one statement per line, `#` comments):
//! ```text
//! base = cyl(0.28, 0.06) | move(0, 0, 0.03) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)
//! posts = box(0.03, 0.03, 0.45) | move(0.24, 0, 0.285) |
//!           add(box(0.03, 0.03, 0.45), at=[(-0.24, 0, 0.285), (0, 0.24, 0.285)])
//! m = 2.0            # scalar (numbers + - * / and sqrt/sin/cos/tan/abs/pi)
//! ```
//! Names starting with `_` are locals: kept in the scene but excluded
//! from exports. Primitives are Z-up, metres, centred at the origin
//! unless placed with `at=(x,y,z)` or `z0=Z`.
//!
//! `mat` accepts `texture=`, `texture_scale=` and `seed=` for procedural
//! base colour, normal and metallic/roughness maps. The `emissive=` tuple
//! supplies an sRGB colour, exported in linear space as emissiveFactor.
//!
//! `radial(n, radius=, axis="z", start=0, face_out=true,
//! center=(x,y,z), colors=[...])` arranges `n` copies around the axis
//! line through `center` (default the origin): copy `i` sits at angle
//! `start + i*(360/n)` degrees, at distance `radius` from the axis
//! (default: the input mesh's current radial distance, so a mesh
//! already placed at its ring needs only `radial(n)`). `face_out=true`
//! (default) rotates each copy about the axis so it keeps its
//! orientation relative to the radial direction; `face_out=false`
//! translates copies with the input orientation unchanged. `colors=`
//! cycles a palette per copy, like `array colors=`.

use crate::geom;
use crate::mesh::{Material, Mesh, Part, Scene};
use std::collections::HashMap;

use std::sync::Arc;

pub(crate) mod analysis;
mod cache;
mod parser;
mod signatures;

pub use analysis::{check, check_lod, CheckReport, Diagnostic, Graph, Node, Severity};
pub use cache::{EvalStats, IncrementalEvaluator};
use parser::{Expr, Pos, Stmt, Value};

const MATH_CALLS: &[&str] = &[
    "sqrt", "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "abs",
];

fn binary(op: char, a: f64, b: f64) -> f64 {
    match op {
        '+' => a + b,
        '-' => a - b,
        '*' => a * b,
        '/' => a / b,
        _ => unreachable!(),
    }
}

fn math(name: &str, args: &[f64]) -> Option<f64> {
    Some(match (name, args) {
        ("sqrt", [a]) => a.sqrt(),
        ("sin", [a]) => a.sin(),
        ("cos", [a]) => a.cos(),
        ("tan", [a]) => a.tan(),
        ("asin", [a]) => a.asin(),
        ("acos", [a]) => a.acos(),
        ("atan", [a]) => a.atan(),
        ("abs", [a]) => a.abs(),
        ("atan2", [a, b]) => a.atan2(*b),
        _ => return None,
    })
}

#[derive(Clone)]
enum Binding {
    Scalar(f64),
    List(Arc<Value>),
    Mesh(Box<Part>),
}

struct Evaluator {
    scalars: HashMap<String, f64>,
    // Keep list literals as DAG nodes. Consumers resolve one level at a
    // time instead of eagerly expanding aliases into exponential trees.
    lists: HashMap<String, Arc<Value>>,
    parts: HashMap<String, usize>,
    scene: Scene,
    lod: f64,
}
impl Evaluator {
    fn new(lod: f64) -> Self {
        Self {
            scalars: HashMap::from([("pi".into(), std::f64::consts::PI)]),
            lists: HashMap::new(),
            parts: HashMap::new(),
            scene: Scene::new(),
            lod,
        }
    }
    fn bind(&mut self, name: &str, value: Binding) {
        self.scalars.remove(name);
        match value {
            Binding::Scalar(n) => {
                self.scalars.insert(name.into(), n);
            }
            Binding::List(list) => {
                self.lists.insert(name.into(), list);
            }
            Binding::Mesh(part) => {
                self.parts.insert(name.into(), self.scene.parts.len());
                self.scene.parts.push(*part);
            }
        }
    }
    fn part(&self, name: &str) -> Option<&Part> {
        self.parts.get(name).and_then(|i| self.scene.parts.get(*i))
    }
    fn eval_stmt(&mut self, stmt: &Stmt) -> Result<Binding, String> {
        let v = &stmt.rhs;
        let stages = match &v.kind {
            Expr::List(_) | Expr::Tuple(_) => return Ok(Binding::List(Arc::new(v.clone()))),
            Expr::Ident(id) if self.lists.contains_key(id) => {
                return Ok(Binding::List(self.lists[id].clone()))
            }
            Expr::Ident(id) if self.parts.contains_key(id) => std::slice::from_ref(v),
            Expr::Call { name, .. } if !MATH_CALLS.contains(&name.as_str()) => {
                std::slice::from_ref(v)
            }
            Expr::Pipeline(stages) => stages.as_slice(),
            _ => return self.eval_num(v).map(Binding::Scalar),
        };
        self.eval_pipeline(stages, &stmt.name)
            .map(Box::new)
            .map(Binding::Mesh)
    }
    fn resolve<'a>(&'a self, v: &'a Value) -> &'a Value {
        if let Expr::Ident(name) = &v.kind {
            if let Some(list) = self.lists.get(name) {
                return list;
            }
        }
        v
    }

    /// Evaluate a numeric expression.
    fn eval_num(&self, v: &Value) -> Result<f64, String> {
        match &self.resolve(v).kind {
            Expr::Num(n) => Ok(*n),
            Expr::Ident(name) => self
                .scalars
                .get(name)
                .copied()
                .ok_or_else(|| format!("unknown scalar '{name}'")),
            Expr::BinOp(op, l, r) => {
                let a = self.eval_num(l)?;
                let b = self.eval_num(r)?;
                Ok(binary(*op, a, b))
            }
            Expr::Neg(inner) => Ok(-self.eval_num(inner)?),
            Expr::Call { name, args, .. } if MATH_CALLS.contains(&name.as_str()) => {
                let nums: Vec<f64> = args
                    .iter()
                    .map(|a| self.eval_num(a))
                    .collect::<Result<_, _>>()?;
                math(name, &nums).ok_or_else(|| format!("bad math call '{name}'"))
            }
            _ => Err("expected a number".to_string()),
        }
    }

    fn eval_num_list(&self, v: &Value) -> Result<Vec<f64>, String> {
        match &self.resolve(v).kind {
            Expr::List(items) | Expr::Tuple(items) => {
                items.iter().map(|x| self.eval_num(x)).collect()
            }
            _ => Err("expected a list or tuple of numbers".to_string()),
        }
    }

    fn eval_vec3(&self, v: &Value) -> Result<[f32; 3], String> {
        let nums = self.eval_num_list(v)?;
        if nums.len() != 3 {
            return Err(format!("expected 3 numbers, got {}", nums.len()));
        }
        Ok([nums[0] as f32, nums[1] as f32, nums[2] as f32])
    }

    fn eval_vec2(&self, v: &Value) -> Result<[f32; 2], String> {
        let nums = self.eval_num_list(v)?;
        if nums.len() != 2 {
            return Err(format!("expected 2 numbers, got {}", nums.len()));
        }
        Ok([nums[0] as f32, nums[1] as f32])
    }

    /// Accept either three positional numbers or one (x, y, z) tuple/list.
    fn eval_vec3_args(&self, args: &[Value]) -> Result<[f32; 3], String> {
        if args.len() == 1 {
            return self.eval_vec3(&args[0]);
        }
        if args.len() == 3 {
            return Ok([
                self.eval_num(&args[0])? as f32,
                self.eval_num(&args[1])? as f32,
                self.eval_num(&args[2])? as f32,
            ]);
        }
        Err("expected (x, y, z) or x, y, z".to_string())
    }

    fn kwarg<'a>(kwargs: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
        kwargs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// A boolean kwarg: the language has no boolean literals, so accept
    /// the idents `true` / `false` or a number (non-zero = true).
    fn eval_bool(&self, v: &Value) -> Result<bool, String> {
        match &self.resolve(v).kind {
            Expr::Num(n) => Ok(*n != 0.0),
            Expr::Ident(s) if s == "true" => Ok(true),
            Expr::Ident(s) if s == "false" => Ok(false),
            _ => Err("expected true/false or 1/0".to_string()),
        }
    }

    fn num_arg(&self, args: &[Value], i: usize, what: &str) -> Result<f64, String> {
        args.get(i)
            .ok_or_else(|| format!("missing argument {i} for {what}"))
            .and_then(|v| self.eval_num(v))
    }

    fn f32_arg(&self, args: &[Value], i: usize, what: &str) -> Result<f32, String> {
        Ok(self.num_arg(args, i, what)? as f32)
    }

    /// Evaluate a value that must produce a mesh (primitive call, part ref,
    /// or a pipeline such as `box(1, 0.4, 2.2) | move(0, 0, 1.1)`).
    fn eval_mesh_value(&self, v: &Value) -> Result<Mesh, String> {
        match &self.resolve(v).kind {
            Expr::Ident(name) => self
                .part(name)
                .map(|p| p.mesh.clone())
                .ok_or_else(|| format!("unknown part '{name}'")),
            Expr::Call { name, args, kwargs } => self.eval_primitive(name, args, kwargs),
            Expr::Pipeline(stages) => {
                let (mesh, _material) = self.eval_pipeline_mesh(stages)?;
                Ok(mesh)
            }
            _ => Err("expected a mesh (primitive call or part name)".to_string()),
        }
    }

    /// Evaluate a primitive call into a mesh (with at=/z0=/segs=/axis= applied).
    fn eval_primitive(
        &self,
        name: &str,
        args: &[Value],
        kwargs: &[(String, Value)],
    ) -> Result<Mesh, String> {
        let segs_raw = match Self::kwarg(kwargs, "segs") {
            Some(v) => self.eval_num(v)? as usize,
            None => 32,
        };
        let segs = ((segs_raw as f64 * self.lod).round() as usize).max(3);
        let mut mesh = match name {
            "box" => {
                let sx = self.f32_arg(args, 0, "box")?;
                let sy = self.f32_arg(args, 1, "box")?;
                let sz = self.f32_arg(args, 2, "box")?;
                geom::box_mesh(sx, sy, sz)
            }
            "card" => {
                let w = self.f32_arg(args, 0, "card").unwrap_or(1.0);
                let h = self.f32_arg(args, 1, "card").unwrap_or(w);
                geom::card_mesh(w, h)
            }
            "cyl" => {
                let r = self.f32_arg(args, 0, "cyl")?;
                let h = self.f32_arg(args, 1, "cyl")?;
                let mut m = geom::cyl_mesh(r, h, segs);
                m = self.apply_axis(m, kwargs)?;
                m
            }
            "cone" => {
                let r0 = self.f32_arg(args, 0, "cone")?;
                let r1 = self.f32_arg(args, 1, "cone")?;
                let h = self.f32_arg(args, 2, "cone")?;
                let mut m = geom::cone_mesh(r0, r1, h, segs);
                m = self.apply_axis(m, kwargs)?;
                m
            }
            "sphere" => {
                let r = self.f32_arg(args, 0, "sphere")?;
                geom::sphere_mesh(r, segs)
            }
            "extrude2d" => {
                let profile_v = args
                    .first()
                    .ok_or_else(|| "extrude2d needs a profile list".to_string())?;
                let profile = self.eval_profile(profile_v)?;
                let z0 = self.f32_arg(args, 1, "extrude2d")?;
                let z1 = self.f32_arg(args, 2, "extrude2d")?;
                match Self::kwarg(kwargs, "holes") {
                    None => geom::extrude_mesh(&profile, z0, z1),
                    Some(holes_v) => {
                        let holes = self.eval_profile_list(holes_v)?;
                        crate::holes::extrude_mesh_holes(&profile, &holes, z0, z1)
                    }
                }
            }
            "revolve" => {
                let profile_v = args
                    .first()
                    .ok_or_else(|| "revolve needs a profile list".to_string())?;
                let profile = self.eval_profile(profile_v)?;
                geom::revolve_mesh(&profile, segs)
            }
            "tube" => {
                // tube(points=[(x,y,z), ...], r=..., segs=...)
                let points_v = args
                    .first()
                    .or_else(|| Self::kwarg(kwargs, "points"))
                    .ok_or_else(|| "tube needs points=[(x,y,z), ...]".to_string())?;
                let points = self.eval_vec3_list(points_v)?;
                // tube(..., r=) | r0=/r1= taper | radii=[...] per point
                let radii: Vec<f32> = match Self::kwarg(kwargs, "radii") {
                    Some(v) => self.eval_num_list(v)?.iter().map(|n| *n as f32).collect(),
                    None => Vec::new(),
                };
                let r_default = match Self::kwarg(kwargs, "r") {
                    Some(v) => self.eval_num(v)? as f32,
                    None => self.f32_arg(args, 1, "tube").unwrap_or(0.05),
                };
                let r0 = match Self::kwarg(kwargs, "r0") {
                    Some(v) => self.eval_num(v)? as f32,
                    None => r_default,
                };
                let r1 = match Self::kwarg(kwargs, "r1") {
                    Some(v) => self.eval_num(v)? as f32,
                    None => r_default,
                };
                // tube(..., smooth=N): Catmull-Rom spline through the
                // control points, N subdivisions per span (round-4:
                // no more kinked two-cylinder trunks).
                let smooth = match Self::kwarg(kwargs, "smooth") {
                    Some(v) => self.eval_num(v)? as usize,
                    None => 1,
                };
                if smooth > 1 && points.len() >= 3 {
                    let (pts, rads) = catmull_rom(&points, &radii, smooth);
                    crate::tube::tube_mesh_radii(&pts, &rads, r0, r1, segs)
                } else {
                    crate::tube::tube_mesh_radii(&points, &radii, r0, r1, segs)
                }
            }
            "text" => {
                // text("SAYUR", size=0.2, depth=0.02): built-in 5x7
                // bitmap font (see text.rs) as extruded geometry.
                // Origin at the baseline, left edge of the first glyph.
                let s = match args.first().map(|v| &v.kind) {
                    Some(Expr::Str(s)) => s.clone(),
                    _ => {
                        return Err(
                            "text needs a string, e.g. text(\"SAYUR\", size=0.2)".to_string()
                        )
                    }
                };
                let size = match Self::kwarg(kwargs, "size") {
                    Some(v) => self.eval_num(v)? as f32,
                    None => 0.2,
                };
                let depth = match Self::kwarg(kwargs, "depth") {
                    Some(v) => self.eval_num(v)? as f32,
                    None => 0.02,
                };
                crate::text::text_mesh(&s, size, depth)?
            }
            "arc" => {
                // arc(center=(x,y,z), radius=..., tube_r=..., a0=..., a1=..., segs=...)
                let center = match Self::kwarg(kwargs, "center") {
                    Some(v) => self.eval_vec3(v)?,
                    None => [0.0, 0.0, 0.0],
                };
                let radius = self.f32_arg(args, 0, "arc").or_else(|_| {
                    Self::kwarg(kwargs, "radius")
                        .ok_or_else(|| "arc needs radius".to_string())
                        .and_then(|v| self.eval_num(v).map(|n| n as f32))
                })?;
                let tube_r = match Self::kwarg(kwargs, "tube_r") {
                    Some(v) => self.eval_num(v)? as f32,
                    None => self.f32_arg(args, 1, "arc")?,
                };
                let a0 = match Self::kwarg(kwargs, "a0") {
                    Some(v) => self.eval_num(v)? as f32,
                    None => 0.0,
                };
                let a1 = match Self::kwarg(kwargs, "a1") {
                    Some(v) => self.eval_num(v)? as f32,
                    None => 360.0,
                };
                crate::tube::arc_mesh(center, radius, tube_r, a0, a1, segs)
            }
            _ => return Err(format!("'{name}' is not a primitive")),
        };
        // Placement kwargs: at=(x,y,z) then z0=Z (bottom at Z).
        if let Some(v) = Self::kwarg(kwargs, "at") {
            let p = self.eval_vec3(v)?;
            mesh = mesh.translated(p[0], p[1], p[2]);
        }
        if let Some(v) = Self::kwarg(kwargs, "z0") {
            let z0 = self.eval_num(v)? as f32;
            if let Some((lo, _)) = mesh.bbox() {
                mesh = mesh.translated(0.0, 0.0, z0 - lo[2]);
            }
        }
        Ok(mesh)
    }

    /// `axis="x"|"y"|"z"` rotates a Z-axis primitive onto the given axis.
    fn apply_axis(&self, mesh: Mesh, kwargs: &[(String, Value)]) -> Result<Mesh, String> {
        match Self::kwarg(kwargs, "axis").map(|v| &self.resolve(v).kind) {
            None => Ok(mesh),
            Some(Expr::Str(a)) => match a.as_str() {
                "z" => Ok(mesh),
                "x" => Ok(mesh.rotated(0.0, 90.0, 0.0)),
                "y" => Ok(mesh.rotated(90.0, 0.0, 0.0)),
                _ => Err(format!("bad axis '{a}' (want x, y or z)")),
            },
            Some(_) => Err("axis must be a string".to_string()),
        }
    }

    fn eval_profile(&self, v: &Value) -> Result<Vec<(f32, f32)>, String> {
        match &self.resolve(v).kind {
            Expr::List(items) => items
                .iter()
                .map(|x| self.eval_vec2(x).map(|p| (p[0], p[1])))
                .collect(),
            _ => Err("profile must be a list of (x, y) points".to_string()),
        }
    }

    /// A list of (x, y) profiles (for `extrude2d(..., holes=[...])`).
    fn eval_profile_list(&self, v: &Value) -> Result<Vec<Vec<(f32, f32)>>, String> {
        match &self.resolve(v).kind {
            Expr::List(items) => items.iter().map(|x| self.eval_profile(x)).collect(),
            _ => Err("holes must be a list of profiles".to_string()),
        }
    }

    /// A list of (x, y, z) points (for `tube(points=[...])`).
    fn eval_vec3_list(&self, v: &Value) -> Result<Vec<[f32; 3]>, String> {
        match &self.resolve(v).kind {
            Expr::List(items) => items.iter().map(|x| self.eval_vec3(x)).collect(),
            _ => Err("expected a list of (x, y, z) points".to_string()),
        }
    }

    /// Evaluate a pipeline into a finished part.
    fn eval_pipeline(&mut self, stages: &[Value], name: &str) -> Result<Part, String> {
        let (mesh, material) = self.eval_pipeline_mesh(stages)?;
        Ok(Part {
            name: name.to_string(),
            mesh,
            material,
        })
    }

    fn eval_bevel(
        &self,
        mesh: &Mesh,
        args: &[Value],
        kwargs: &[(String, Value)],
    ) -> Result<Mesh, String> {
        use crate::bevel::MAX_SEGMENTS;
        let mut params = [None; 3];
        if args.len() > params.len() {
            return Err("bevel expects edges, width and optional segments".into());
        }
        for (slot, arg) in params.iter_mut().zip(args) {
            *slot = Some(arg);
        }
        for (name, value) in kwargs {
            let slot = match name.as_str() {
                "edges" => 0,
                "width" => 1,
                "segments" => 2,
                _ => return Err(format!("bevel: unknown parameter '{name}'")),
            };
            if params[slot].replace(value).is_some() {
                return Err(format!("bevel: duplicate parameter '{name}'"));
            }
        }
        let width = self
            .eval_num(params[1].ok_or("bevel requires width")?)
            .map_err(|e| format!("bevel: invalid width: {e}"))? as f32;
        let segments = params[2]
            .map(|v| self.eval_num(v))
            .transpose()
            .map_err(|e| format!("bevel: invalid segments: {e}"))?
            .unwrap_or(1.0);
        if segments.fract() != 0.0 || !(1.0..=MAX_SEGMENTS as f64).contains(&segments) {
            return Err(format!(
                "bevel: segments must be an integer in 1..={MAX_SEGMENTS}"
            ));
        }
        let edges = match params[0].map(|v| &self.resolve(v).kind) {
            Some(Expr::Str(s)) if s == "all" => crate::bevel::feature_edges(mesh)?,
            Some(Expr::List(items)) => {
                let mut edges = Vec::new();
                for item in items {
                    let pair = self
                        .eval_num_list(item)
                        .map_err(|e| format!("bevel: invalid edge: {e}"))?;
                    if pair.len() != 2
                        || pair
                            .iter()
                            .any(|&i| i.fract() != 0.0 || !(0.0..=u32::MAX as f64).contains(&i))
                    {
                        return Err("bevel: each edge needs two nonnegative integer indices".into());
                    }
                    edges.push((pair[0] as u32, pair[1] as u32));
                }
                edges
            }
            _ => return Err("bevel requires edges=[(i,j), ...] or edges=\"all\"".into()),
        };
        crate::bevel::bevel(mesh, &edges, width, segments as usize)
    }

    /// Evaluate a CSG operand: a mesh value (primitive, part, or pipeline
    /// such as `box(1, 0.4, 2.2) | move(0, 0, 1.1)`), optionally translated
    /// by an `at=(x,y,z)` or `at=[...]` kwarg (one operand per position,
    /// like `add`).
    fn eval_csg_operand(
        &self,
        args: &[Value],
        kwargs: &[(String, Value)],
    ) -> Result<Vec<Mesh>, String> {
        let other_v = args
            .first()
            .ok_or_else(|| "boolean op needs a mesh".to_string())?;
        let other = self.eval_mesh_value(other_v)?;
        match Self::kwarg(kwargs, "at") {
            None => Ok(vec![other]),
            Some(at_v) => {
                let spots: Vec<[f32; 3]> = match &self.resolve(at_v).kind {
                    Expr::List(items) => items
                        .iter()
                        .map(|x| self.eval_vec3(x))
                        .collect::<Result<_, _>>()?,
                    _ => vec![self.eval_vec3(at_v)?],
                };
                Ok(spots
                    .into_iter()
                    .map(|p| other.translated(p[0], p[1], p[2]))
                    .collect())
            }
        }
    }

    /// Evaluate a pipeline into (mesh, material). Shared by `eval_pipeline`
    /// and by `eval_mesh_value` for pipeline arguments (e.g. a cutter).
    fn eval_pipeline_mesh(&self, stages: &[Value]) -> Result<(Mesh, Material), String> {
        if stages.is_empty() {
            return Err("empty pipeline".to_string());
        }
        let mut mesh: Mesh;
        let mut material = Material::default();
        // First stage: a primitive call or a part reference.
        match &stages[0].kind {
            Expr::Call {
                name,
                args,
                kwargs,
            } => {
                mesh = self.eval_primitive(name, args, kwargs)?;
            }
            Expr::Ident(ref_name) => {
                let part = self
                    .part(ref_name)
                    .ok_or_else(|| format!("unknown part '{ref_name}'"))?;
                mesh = part.mesh.clone();
                material = part.material.clone();
            }
            _ => return Err("pipeline must start with a primitive or a part name".to_string()),
        }
        // Remaining stages: operations.
        for stage in &stages[1..] {
            match &stage.kind {
                Expr::Call {
                    name,
                    args,
                    kwargs,
                } => match name.as_str() {
                    "move" => {
                        let p = self.eval_vec3_args(args)?;
                        mesh = mesh.translated(p[0], p[1], p[2]);
                    }
                    "rot" => {
                        let p = self.eval_vec3_args(args)?;
                        mesh = mesh.rotated(p[0], p[1], p[2]);
                    }
                    "scale" => {
                        let s = if args.len() == 1 {
                            match &self.resolve(&args[0]).kind {
                                Expr::Tuple(_) | Expr::List(_) => self.eval_vec3(&args[0])?,
                                _ => {
                                    let v = self.eval_num(&args[0])? as f32;
                                    [v, v, v]
                                }
                            }
                        } else {
                            self.eval_vec3_args(args)?
                        };
                        mesh = mesh.scaled(s[0], s[1], s[2]);
                    }
                    "add" => {
                        let other_v = args
                            .first()
                            .ok_or_else(|| "add needs a mesh".to_string())?;
                        let other = self.eval_mesh_value(other_v)?;
                        match Self::kwarg(kwargs, "at") {
                            None => mesh.append(&other),
                            Some(at_v) => {
                                // One tuple = one copy; a list = one copy each.
                                let spots: Vec<[f32; 3]> = match &self.resolve(at_v).kind {
                                    Expr::List(items) => items
                                        .iter()
                                        .map(|x| self.eval_vec3(x))
                                        .collect::<Result<_, _>>()?,
                                    _ => vec![self.eval_vec3(at_v)?],
                                };
                                for p in spots {
                                    mesh.append(&other.translated(p[0], p[1], p[2]));
                                }
                            }
                        }
                    }
                    "bevel" => mesh = self.eval_bevel(&mesh, args, kwargs)?,
                    "cut" => {
                        // CSG works on baked geometry: expand instances
                        // first or copies would silently vanish.
                        mesh = mesh.bake();
                        for cutter in self.eval_csg_operand(args, kwargs)? {
                            mesh = crate::csg::cut(&mesh, &cutter.bake());
                        }
                    }
                    "intersect" => {
                        // CSG works on baked geometry: expand instances
                        // first or copies would silently vanish.
                        mesh = mesh.bake();
                        for cutter in self.eval_csg_operand(args, kwargs)? {
                            mesh = crate::csg::intersect(&mesh, &cutter.bake());
                        }
                    }
                    "union" => {
                        // CSG works on baked geometry: expand instances
                        // first or copies would silently vanish.
                        mesh = mesh.bake();
                        for cutter in self.eval_csg_operand(args, kwargs)? {
                            mesh = crate::csg::union(&mesh, &cutter.bake());
                        }
                    }
                    "array" => {
                        let n = self.num_arg(args, 0, "array")? as usize;
                        let step = match Self::kwarg(kwargs, "step") {
                            Some(v) => self.eval_vec3(v)?,
                            None => [1.0, 0.0, 0.0],
                        };
                        if n == 0 {
                            return Err("array needs n >= 1".to_string());
                        }
                        let copy_verts = mesh.vertex_count();
                        let base = mesh.clone();
                        // array(..., seed=, jitter_pos=, jitter_rot=,
                        //       jitter_scale=(a,b)) seeded per-copy variation
                        let jseed = kw_seed(self, kwargs)?;
                        let jpos = kw_num(self, kwargs, "jitter_pos", 0.0)?;
                        let jrot = kw_num(self, kwargs, "jitter_rot", 0.0)?;
                        let (jslo, jshi) = kw_range(self, kwargs, "jitter_scale", (1.0, 1.0))?;
                        let jitter_on = jpos != 0.0 || jrot != 0.0 || jslo != 1.0 || jshi != 1.0;
                        if jitter_on {
                            mesh = jittered(&base, jseed, 0, jpos, jrot, jslo, jshi);
                        }
                        for i in 1..n {
                            let f = i as f32;
                            let placed = base.translated(step[0] * f, step[1] * f, step[2] * f);
                            if jitter_on {
                                // jitter around the copy's own centre
                                let c = placed.bbox().map(|(lo, hi)|
                                    [(lo[0]+hi[0])/2.0, (lo[1]+hi[1])/2.0, lo[2]]);
                                let local = match c {
                                    Some(c) => placed.translated(-c[0], -c[1], -c[2]),
                                    None => placed.clone(),
                                };
                                let j = jittered(&local, jseed, i as u64, jpos, jrot, jslo, jshi);
                                mesh.append(&match c {
                                    Some(c) => j.translated(c[0], c[1], c[2]),
                                    None => j,
                                });
                            } else {
                                mesh.append(&placed);
                            }
                        }
                        // Per-instance colour variation (v2): colors=[c1, c2, ...]
                        // cycles the palette over the copies (copy i gets
                        // palette[i % len]), stored as per-vertex colours.
                        if let Some(colors_v) = Self::kwarg(kwargs, "colors") {
                            let palette = match &self.resolve(colors_v).kind {
                                Expr::List(items) => items
                                    .iter()
                                    .map(|x| self.eval_vec3(x))
                                    .collect::<Result<Vec<_>, _>>()?,
                                _ => vec![self.eval_vec3(colors_v)?],
                            };
                            mesh.set_copy_colors(copy_verts, n, &palette);
                        }
                    }
                    "radial" => {
                        // radial(n, radius=, axis="z", start=0, face_out=true,
                        //        center=(x,y,z), colors=[...]): n copies
                        // arranged around the axis line through `center`.
                        // Copy i sits at angle start + i*(360/n) degrees
                        // in the plane perpendicular to the axis, at
                        // distance `radius` from the axis, at the input
                        // mesh's axial height. Angles are right-handed
                        // per axis (z: from +X toward +Y; x: from +Y
                        // toward +Z; y: from +Z toward +X), matching rot().
                        // `radius` defaults to the input mesh's current
                        // radial distance (its bbox centre), so a mesh
                        // already placed at its ring — e.g. a barrel
                        // groove — needs only radial(12).
                        // face_out=true (default) rotates each copy about
                        // the axis by its angle offset, so it keeps its
                        // orientation relative to the radial direction;
                        // face_out=false translates copies to their circle
                        // positions with the input orientation unchanged.
                        let n = self.num_arg(args, 0, "radial")? as usize;
                        if n == 0 {
                            return Err("radial needs n >= 1".to_string());
                        }
                        let axis = match Self::kwarg(kwargs, "axis").map(|v| &self.resolve(v).kind) {
                            None => 'z',
                            Some(Expr::Str(a)) => match a.as_str() {
                                "x" | "y" | "z" => a.chars().next().unwrap(),
                                _ => {
                                    return Err(format!(
                                        "bad axis '{a}' (want x, y or z)"
                                    ))
                                }
                            },
                            Some(_) => return Err("axis must be a string".to_string()),
                        };
                        let start = match Self::kwarg(kwargs, "start") {
                            Some(v) => self.eval_num(v)? as f32,
                            None => 0.0,
                        };
                        let face_out = match Self::kwarg(kwargs, "face_out") {
                            Some(v) => self.eval_bool(v)?,
                            None => true,
                        };
                        let center = match Self::kwarg(kwargs, "center") {
                            Some(v) => self.eval_vec3(v)?,
                            None => [0.0, 0.0, 0.0],
                        };
                        // (ai, pi, qi): axis index and the two in-plane
                        // indices; the angle is atan2(q, p).
                        let (ai, pi, qi) = match axis {
                            'x' => (0usize, 1usize, 2usize),
                            'y' => (1usize, 2usize, 0usize),
                            _ => (2usize, 0usize, 1usize),
                        };
                        let mut base = mesh.clone();
                        let centre_of = |m: &Mesh| -> Result<[f32; 3], String> {
                            m.bbox()
                                .map(|(lo, hi)| {
                                    [
                                        (lo[0] + hi[0]) / 2.0,
                                        (lo[1] + hi[1]) / 2.0,
                                        (lo[2] + hi[2]) / 2.0,
                                    ]
                                })
                                .ok_or_else(|| {
                                    "radial needs a non-empty mesh".to_string()
                                })
                        };
                        // Optional radius: shift the mesh radially so its
                        // centre sits exactly that far from the axis. A
                        // mesh centred on the axis has no radial
                        // direction, so it is placed at the start angle.
                        if let Some(v) = Self::kwarg(kwargs, "radius") {
                            let radius = self.eval_num(v)? as f32;
                            if radius < 0.0 {
                                return Err("radial radius must be >= 0".to_string());
                            }
                            let c = centre_of(&base)?;
                            let rel = [
                                c[0] - center[0],
                                c[1] - center[1],
                                c[2] - center[2],
                            ];
                            let r0 = (rel[pi] * rel[pi] + rel[qi] * rel[qi]).sqrt();
                            if r0 > 1e-6 {
                                let s = (radius - r0) / r0;
                                let mut shift = [0.0f32; 3];
                                shift[pi] = rel[pi] * s;
                                shift[qi] = rel[qi] * s;
                                base = base.translated(shift[0], shift[1], shift[2]);
                            } else if radius > 0.0 {
                                let a = start.to_radians();
                                let mut shift = [0.0f32; 3];
                                shift[pi] = radius * a.cos();
                                shift[qi] = radius * a.sin();
                                base = base.translated(shift[0], shift[1], shift[2]);
                            }
                        }
                        let c = centre_of(&base)?;
                        let rel = [
                            c[0] - center[0],
                            c[1] - center[1],
                            c[2] - center[2],
                        ];
                        let radius =
                            (rel[pi] * rel[pi] + rel[qi] * rel[qi]).sqrt();
                        let phi0 = rel[qi].atan2(rel[pi]).to_degrees();
                        let copy_verts = base.vertex_count();
                        let mut out = Mesh::new();
                        for i in 0..n {
                            let theta = start + i as f32 * 360.0 / n as f32;
                            let delta = theta - phi0;
                            let copy = if face_out {
                                // Rotate about the axis line through
                                // `center` (a single-axis rot, matching
                                // rot()'s right-handed angles).
                                let spun = base
                                    .translated(-center[0], -center[1], -center[2]);
                                let spun = match axis {
                                    'x' => spun.rotated(delta, 0.0, 0.0),
                                    'y' => spun.rotated(0.0, delta, 0.0),
                                    _ => spun.rotated(0.0, 0.0, delta),
                                };
                                spun.translated(center[0], center[1], center[2])
                            } else {
                                // Keep the input orientation: move the
                                // copy's centre onto the circle.
                                let a = theta.to_radians();
                                let mut target = center;
                                target[pi] += radius * a.cos();
                                target[qi] += radius * a.sin();
                                target[ai] = c[ai];
                                base.translated(
                                    target[0] - c[0],
                                    target[1] - c[1],
                                    target[2] - c[2],
                                )
                            };
                            out.append(&copy);
                        }
                        mesh = out;
                        // Per-copy colour variation, like array colors=.
                        if let Some(colors_v) = Self::kwarg(kwargs, "colors") {
                            let palette = match &self.resolve(colors_v).kind {
                                Expr::List(items) => items
                                    .iter()
                                    .map(|x| self.eval_vec3(x))
                                    .collect::<Result<Vec<_>, _>>()?,
                                _ => vec![self.eval_vec3(colors_v)?],
                            };
                            mesh.set_copy_colors(copy_verts, n, &palette);
                        }
                    }

                    "jitter" => {
                        // jitter(seed=, pos=, rot=, scale=(a,b)): seeded
                        // random transform of this mesh (deterministic).
                        let seed = kw_seed(self, kwargs)?;
                        let pos = kw_num(self, kwargs, "pos", 0.0)?;
                        let rot = kw_num(self, kwargs, "rot", 0.0)?;
                        let (slo, shi) = kw_range(self, kwargs, "scale", (1.0, 1.0))?;
                        mesh = jittered(&mesh, seed, 0, pos, rot, slo, shi);
                    }
                    "scatter" => {
                        // scatter(n, seed=, area=(w,d) | radius=, min_dist=,
                        //   scale=(a,b), rot_y=deg, tilt=deg, colors=[...],
                        //   instances=true,
                        //   exclude=[(x,y,r),...],          // ground-plane circles
                        //   exclude_rect=[(x0,y0,x1,y1),...]) // ground-plane rects
                        // Exclusion zones are in Atello ground-plane (x,y)
                        // coordinates, same frame scatter places copies in;
                        // a candidate centre inside any zone is rejected
                        // (attempt counter still advances, so placement stays
                        // deterministic and prefix-stable).
                        // Seeded copies on the ground plane (z of input kept).
                        // Copy transforms are hash(seed, attempt): raising n
                        // keeps earlier copies identical (prefix-stable).
                        let n = self.num_arg(args, 0, "scatter")? as usize;
                        if n == 0 { return Err("scatter needs n >= 1".to_string()); }
                        let seed = kw_seed(self, kwargs)?;
                        let min_dist = kw_num(self, kwargs, "min_dist", 0.0)?;
                        let (slo, shi) = kw_range(self, kwargs, "scale", (1.0, 1.0))?;
                        let rot_y = kw_num(self, kwargs, "rot_y", 360.0)?;
                        let tilt = kw_num(self, kwargs, "tilt", 0.0)?;
                        let use_instances = match Self::kwarg(kwargs, "instances") {
                            Some(v) => self.eval_bool(v)?,
                            None => false,
                        };
                        let area = match Self::kwarg(kwargs, "area") {
                            Some(v) => Some(self.eval_vec2(v)?),
                            None => None,
                        };
                        let radius = kw_num(self, kwargs, "radius", 0.0)?;
                        let exclude: Vec<[f32; 3]> = match Self::kwarg(kwargs, "exclude") {
                            Some(v) => self.eval_vec3_list(v)?,
                            None => Vec::new(),
                        };
                        if exclude.iter().any(|c| c[2] < 0.0) {
                            return Err("scatter exclude radius must be >= 0".to_string());
                        }
                        let exclude_rect: Vec<[f32; 4]> = match Self::kwarg(kwargs, "exclude_rect").map(|v| &self.resolve(v).kind) {
                            Some(Expr::List(items)) => items.iter().map(|it| {
                                let nums = self.eval_num_list(it)?;
                                if nums.len() != 4 {
                                    return Err("exclude_rect entries are (x0,y0,x1,y1)".to_string());
                                }
                                Ok([nums[0] as f32, nums[1] as f32, nums[2] as f32, nums[3] as f32])
                            }).collect::<Result<Vec<_>, _>>()?,
                            Some(_) => return Err("exclude_rect must be a list of (x0,y0,x1,y1)".to_string()),
                            None => Vec::new(),
                        };
                        if area.is_none() && radius <= 0.0 {
                            return Err("scatter needs area=(w,d) or radius=".to_string());
                        }
                        let base = mesh.bake();
                        let copy_verts = base.vertex_count();
                        let mut placed: Vec<[f32; 2]> = Vec::new();
                        let mut mats: Vec<glam::Mat4> = Vec::new();
                        let mut attempt: u64 = 0;
                        let max_attempts = (n as u64) * 200 + 1000;
                        while mats.len() < n && attempt < max_attempts {
                            let a = attempt;
                            attempt += 1;
                            let (x, y) = if let Some([w, d]) = area {
                                (crate::rng::range(seed, a, 1, -w / 2.0, w / 2.0),
                                 crate::rng::range(seed, a, 2, -d / 2.0, d / 2.0))
                            } else {
                                let ang = crate::rng::range(seed, a, 1, 0.0, std::f32::consts::TAU);
                                let rr = radius * crate::rng::hash01(seed, a, 2).sqrt();
                                (rr * ang.cos(), rr * ang.sin())
                            };
                            if min_dist > 0.0 && placed.iter().any(|p| {
                                (p[0]-x).powi(2) + (p[1]-y).powi(2) < min_dist * min_dist
                            }) { continue; }
                            if exclude.iter().any(|c| {
                                (x - c[0]).powi(2) + (y - c[1]).powi(2) < c[2] * c[2]
                            }) { continue; }
                            if exclude_rect.iter().any(|r| {
                                x >= r[0].min(r[2]) && x <= r[0].max(r[2])
                                    && y >= r[1].min(r[3]) && y <= r[1].max(r[3])
                            }) { continue; }
                            placed.push([x, y]);
                            let s = crate::rng::range(seed, a, 3, slo, shi);
                            let rz = crate::rng::range(seed, a, 4, -rot_y / 2.0, rot_y / 2.0);
                            let rx = crate::rng::range(seed, a, 5, -tilt, tilt);
                            let ry = crate::rng::range(seed, a, 6, -tilt, tilt);
                            let m = glam::Mat4::from_translation(glam::Vec3::new(x, y, 0.0))
                                * glam::Mat4::from_euler(glam::EulerRot::XYZ,
                                    rx.to_radians(), ry.to_radians(), rz.to_radians())
                                * glam::Mat4::from_scale(glam::Vec3::splat(s));
                            mats.push(m);
                        }
                        if mats.len() < n {
                            return Err(format!(
                                "scatter placed only {}/{n} (min_dist/exclude too large for area)",
                                mats.len()));
                        }
                        if use_instances && Self::kwarg(kwargs, "colors").is_some() {
                            return Err("scatter colors= cannot combine with instances=true yet (per-instance colour not exported)".to_string());
                        }
                        if use_instances {
                            let mut out = base;
                            out.instances = mats;
                            mesh = out;
                        } else {
                            let mut out = Mesh::new();
                            for m in &mats { out.append(&base.transformed(m)); }
                            mesh = out;
                            if let Some(colors_v) = Self::kwarg(kwargs, "colors") {
                                let palette = match &self.resolve(colors_v).kind {
                                    Expr::List(items) => items.iter()
                                        .map(|x| self.eval_vec3(x))
                                        .collect::<Result<Vec<_>, _>>()?,
                                    _ => vec![self.eval_vec3(colors_v)?],
                                };
                                // seeded palette pick, not cycling
                                if mesh.colors.len() != mesh.positions.len() {
                                    mesh.colors = vec![[1.0,1.0,1.0]; mesh.positions.len()];
                                }
                                for i in 0..n {
                                    let pick = (crate::rng::hash01(seed, i as u64, 7)
                                        * palette.len() as f32) as usize;
                                    let c = palette[pick.min(palette.len()-1)];
                                    let st = i * copy_verts;
                                    let en = ((i+1)*copy_verts).min(mesh.colors.len());
                                    for v in &mut mesh.colors[st..en] { *v = c; }
                                }
                            }
                        }
                    }
                    "mirror" => {
                        let axis = match args.first().map(|v| &v.kind) {
                            Some(Expr::Str(a)) => a.chars().next().unwrap_or('x'),
                            _ => 'x',
                        };
                        mesh = mesh.mirrored(axis);
                    }
                    "scatter3d" => {
                        // scatter3d(n, seed=, center=(x,y,z),
                        //   radii=(rx,ry,rz), shell=(lo,hi),
                        //   scale=(a,b), instances=true)
                        // Seeded copies in an ellipsoid volume (canopy
                        // leaf cards). shell = radial fraction band;
                        // full random rotation per copy. Deterministic
                        // and prefix-stable like scatter.
                        let n = self.num_arg(args, 0, "scatter3d")? as usize;
                        if n == 0 { return Err("scatter3d needs n >= 1".to_string()); }
                        let seed = kw_seed(self, kwargs)?;
                        let center = match Self::kwarg(kwargs, "center") {
                            Some(v) => self.eval_vec3(v)?,
                            None => [0.0, 0.0, 0.0],
                        };
                        // centers=[...]: n copies per centre, one part
                        // (canopy clusters without 100+ draw calls).
                        let centers: Vec<[f32; 3]> = match Self::kwarg(kwargs, "centers").map(|v| &self.resolve(v).kind) {
                            Some(Expr::List(items)) => items.iter()
                                .map(|x| self.eval_vec3(x)).collect::<Result<_, _>>()?,
                            _ => vec![center],
                        };
                        let radii = match Self::kwarg(kwargs, "radii") {
                            Some(v) => self.eval_vec3(v)?,
                            None => [1.0, 1.0, 1.0],
                        };
                        let (shlo, shhi) = kw_range(self, kwargs, "shell", (0.0, 1.0))?;
                        let (slo, shi) = kw_range(self, kwargs, "scale", (1.0, 1.0))?;
                        let use_instances = match Self::kwarg(kwargs, "instances") {
                            Some(v) => self.eval_bool(v)?,
                            None => true,
                        };
                        let base = mesh.bake();
                        let mut mats: Vec<glam::Mat4> = Vec::with_capacity(n * centers.len());
                        for (ci, center) in centers.iter().enumerate() {
                        for i in 0..n {
                            let a = (ci as u64) * 100_003 + i as u64;
                            // uniform direction on sphere
                            let z = crate::rng::range(seed, a, 21, -1.0, 1.0);
                            let th = crate::rng::range(seed, a, 22, 0.0, std::f32::consts::TAU);
                            let rr = (1.0 - z * z).max(0.0).sqrt();
                            let dir = [rr * th.cos(), rr * th.sin(), z];
                            let f = shlo + (shhi - shlo)
                                * crate::rng::hash01(seed, a, 23).cbrt();
                            let pos = glam::Vec3::new(
                                center[0] + dir[0] * radii[0] * f,
                                center[1] + dir[1] * radii[1] * f,
                                center[2] + dir[2] * radii[2] * f,
                            );
                            let s = crate::rng::range(seed, a, 24, slo, shi);
                            let q = glam::Quat::from_euler(
                                glam::EulerRot::XYZ,
                                crate::rng::range(seed, a, 25, 0.0, std::f32::consts::TAU),
                                crate::rng::range(seed, a, 26, 0.0, std::f32::consts::TAU),
                                crate::rng::range(seed, a, 27, 0.0, std::f32::consts::TAU),
                            );
                            mats.push(glam::Mat4::from_scale_rotation_translation(
                                glam::Vec3::splat(s), q, pos));
                        }
                        }
                        if use_instances {
                            let mut out = base;
                            out.instances = mats;
                            mesh = out;
                        } else {
                            let mut out = Mesh::new();
                            for m in &mats { out.append(&base.transformed(m)); }
                            mesh = out;
                        }
                    }
                    "mat" => {
                        let mat_name = match args.first().map(|v| &v.kind) {
                            Some(Expr::Str(s)) => s.clone(),
                            _ => "default".to_string(),
                        };
                        let mut mat = Material {
                            name: mat_name,
                            ..material.clone()
                        };
                        if let Some(v) = Self::kwarg(kwargs, "color") {
                            mat.color = self.eval_vec3(v)?;
                        }
                        if let Some(v) = Self::kwarg(kwargs, "metallic") {
                            mat.metallic = self.eval_num(v)? as f32;
                        }
                        if let Some(v) = Self::kwarg(kwargs, "roughness") {
                            mat.roughness = self.eval_num(v)? as f32;
                        }
                        if let Some(v) = Self::kwarg(kwargs, "texture") {
                            let Expr::Str(name) = &v.kind else {
                                return Err("texture must be a string".into());
                            };
                            mat.texture = Some(
                                crate::texture::TextureKind::from_name(name)
                                    .ok_or_else(|| format!("unknown texture '{name}'"))?,
                            );
                        }
                        if let Some(v) = Self::kwarg(kwargs, "texture_scale") {
                            mat.texture_scale = self
                                .eval_num(v)
                                .map_err(|e| format!("texture_scale: {e}"))?
                                as f32;
                            mat.validate_scale(&mesh)?;
                        }
                        let seed = Self::kwarg(kwargs, "seed");
                        let alias = Self::kwarg(kwargs, "texture_seed");
                        if seed.is_some() && alias.is_some() {
                            return Err("mat: specify only one of seed and texture_seed".into());
                        }
                        if let Some(v) = seed.or(alias) {
                            let n = self.eval_num(v).map_err(|e| format!("mat seed: {e}"))?;
                            if !(0.0..=u32::MAX as f64).contains(&n) || n.fract() != 0.0 {
                                return Err("mat seed must be an integer in 0..=4294967295".into());
                            }
                            mat.texture_seed = n as u32;
                        }
                        // emissive=(r,g,b): sRGB colour of light the
                        // material emits (glTF emissiveFactor, linear).
                        if let Some(v) = Self::kwarg(kwargs, "emissive") {
                            mat.emissive = self.eval_vec3(v)?;
                        }
                        material = mat;
                    }
                    other => return Err(format!("unknown operation '{other}'")),
                },
                Expr::Ident(_) => {
                    return Err("a part name can only start a pipeline".to_string())
                }
                _ => return Err("bad pipeline stage".to_string()),
            }
        }
        Ok((mesh, material))
    }
}

/// Catmull-Rom subdivision of control points (+ per-point radii).
fn catmull_rom(points: &[[f32; 3]], radii: &[f32], sub: usize)
    -> (Vec<[f32; 3]>, Vec<f32>) {
    let n = points.len();
    let get = |i: i32| points[i.clamp(0, n as i32 - 1) as usize];
    let getr = |i: i32| -> f32 {
        if radii.is_empty() { 0.0 }
        else { radii[i.clamp(0, radii.len() as i32 - 1) as usize] }
    };
    let mut pts = Vec::new();
    let mut rads = Vec::new();
    for i in 0..n - 1 {
        let (p0, p1, p2, p3) = (get(i as i32 - 1), get(i as i32),
                                get(i as i32 + 1), get(i as i32 + 2));
        for j in 0..sub {
            let t = j as f32 / sub as f32;
            let (t2, t3) = (t * t, t * t * t);
            let mut p = [0.0f32; 3];
            for k in 0..3 {
                p[k] = 0.5 * ((2.0 * p1[k])
                    + (-p0[k] + p2[k]) * t
                    + (2.0 * p0[k] - 5.0 * p1[k] + 4.0 * p2[k] - p3[k]) * t2
                    + (-p0[k] + 3.0 * p1[k] - 3.0 * p2[k] + p3[k]) * t3);
            }
            pts.push(p);
            if !radii.is_empty() {
                rads.push(getr(i as i32) * (1.0 - t) + getr(i as i32 + 1) * t);
            }
        }
    }
    pts.push(points[n - 1]);
    if !radii.is_empty() { rads.push(getr(n as i32 - 1)); }
    (pts, rads)
}

fn kw_seed(ev: &Evaluator, kwargs: &[(String, Value)]) -> Result<u64, String> {
    match Evaluator::kwarg(kwargs, "seed") {
        Some(v) => Ok(ev.eval_num(v)? as i64 as u64),
        None => Ok(0),
    }
}
fn kw_num(ev: &Evaluator, kwargs: &[(String, Value)], key: &str, dflt: f32) -> Result<f32, String> {
    match Evaluator::kwarg(kwargs, key) {
        Some(v) => Ok(ev.eval_num(v)? as f32),
        None => Ok(dflt),
    }
}
fn kw_range(ev: &Evaluator, kwargs: &[(String, Value)], key: &str, dflt: (f32, f32))
    -> Result<(f32, f32), String> {
    match Evaluator::kwarg(kwargs, key) {
        Some(v) => {
            let nums = ev.eval_num_list(v)?;
            if nums.len() != 2 { return Err(format!("{key} needs (lo, hi)")); }
            Ok((nums[0] as f32, nums[1] as f32))
        }
        None => Ok(dflt),
    }
}
/// Seeded random transform: pos jitter +-pos on x/y, rot jitter +-rot
/// degrees on x/y and full spin on z when rot>=180, uniform scale range.
/// Rotates/scales about the mesh bbox centre-bottom.
fn jittered(mesh: &Mesh, seed: u64, index: u64, pos: f32, rot: f32, slo: f32, shi: f32) -> Mesh {
    let s = crate::rng::range(seed, index, 13, slo, shi);
    let dx = crate::rng::range(seed, index, 11, -pos, pos);
    let dy = crate::rng::range(seed, index, 12, -pos, pos);
    let rz = if rot >= 180.0 {
        crate::rng::range(seed, index, 14, -180.0, 180.0)
    } else {
        crate::rng::range(seed, index, 14, -rot, rot)
    };
    let rx = crate::rng::range(seed, index, 15, -rot.min(30.0), rot.min(30.0));
    let ry = crate::rng::range(seed, index, 16, -rot.min(30.0), rot.min(30.0));
    let m = glam::Mat4::from_translation(glam::Vec3::new(dx, dy, 0.0))
        * glam::Mat4::from_euler(glam::EulerRot::XYZ,
            rx.to_radians(), ry.to_radians(), rz.to_radians())
        * glam::Mat4::from_scale(glam::Vec3::splat(s));
    mesh.transformed(&m)
}

/// Parse, check the complete script and evaluate it once.
pub fn eval_script(src: &str) -> Result<Scene, String> {
    eval_script_lod(src, 1.0)
}

/// Evaluate with a level-of-detail factor applied to radial segments.
pub fn eval_script_lod(src: &str, lod: f64) -> Result<Scene, String> {
    let program = analysis::prepare(src, lod);
    if !program.report.valid {
        return Err(program.report.to_string());
    }
    let mut ev = Evaluator::new(program.lod);
    for stmt in &program.stmts {
        let value = ev.eval_stmt(stmt).map_err(|e| runtime_error(stmt, e))?;
        ev.bind(&stmt.name, value);
    }
    Ok(ev.scene)
}

fn runtime_error(stmt: &Stmt, e: String) -> String {
    format!(
        "line {}:{}: '{}': {e}",
        stmt.at.line, stmt.at.column, stmt.name
    )
}
