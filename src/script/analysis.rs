//! Static analysis runs without allocating a scene or calling geometry code.
use super::signatures::{self, Rule, PLACEMENT, PRIMITIVES, STAGES};
use super::*;
use serde::Serialize;
use std::collections::HashSet;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// Locations count Unicode scalar values from one, including tabs.
#[derive(Debug, Clone, Serialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub line: usize,
    pub column: usize,
    pub name: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}
impl Diagnostic {
    pub(super) fn error(
        at: Pos,
        code: &'static str,
        name: &str,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity: Severity::Error,
            code,
            line: at.line,
            column: at.column,
            name: name.into(),
            message: message.into(),
            suggestion: None,
        }
    }
    pub(super) fn suggest(mut self, tip: &str) -> Self {
        self.suggestion = Some(tip.into());
        self
    }
    fn similar<'a>(mut self, candidates: impl Iterator<Item = &'a str>) -> Self {
        // Bound suggestion work on malformed input. Identifiers are ASCII.
        if self.name.len() <= 64 {
            let limit = if self.name.len() < 3 { 1 } else { 2 };
            if let Some((_, s)) = candidates
                .take(512)
                .filter(|s| s.len() <= 64 && s.len().abs_diff(self.name.len()) <= limit)
                .map(|s| (distance(self.name.as_bytes(), s.as_bytes()), s))
                .filter(|(d, _)| *d <= limit)
                .min()
            {
                self.suggestion = Some(format!("did you mean '{s}'?"));
            }
        }
        self
    }
}

fn distance(a: &[u8], b: &[u8]) -> usize {
    let mut row: Vec<_> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let old = row[j + 1];
            row[j + 1] = (row[j].min(old) + 1).min(prev + usize::from(x != y));
            prev = old;
        }
    }
    row[b.len()]
}

#[derive(Debug, Serialize)]
pub struct Node {
    pub name: String,
    pub line: usize,
    pub column: usize,
    pub kind: &'static str,
    pub dependencies: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct Graph {
    pub assignments: usize,
    pub edges: usize,
    pub nodes: Vec<Node>,
}
#[derive(Debug, Serialize)]
pub struct CheckReport {
    pub valid: bool,
    pub diagnostics: Vec<Diagnostic>,
    pub graph: Graph,
}
impl fmt::Display for CheckReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for d in &self.diagnostics {
            let level = if d.severity == Severity::Error {
                "error"
            } else {
                "warning"
            };
            write!(
                f,
                "line {}:{}: {level}[{}] '{}': {}",
                d.line, d.column, d.code, d.name, d.message
            )?;
            if let Some(hint) = &d.suggestion {
                write!(f, " ({hint})")?;
            }
            writeln!(f)?;
        }
        write!(
            f,
            "{}: {} assignments, {} dependencies",
            if self.valid { "OK" } else { "FAILED" },
            self.graph.assignments,
            self.graph.edges
        )
    }
}

/// Analyze all recoverable statements without building geometry.
pub fn check(src: &str) -> CheckReport {
    check_lod(src, 1.)
}
/// Like [check], including effective radial segment counts at this LOD.
pub fn check_lod(src: &str, lod: f64) -> CheckReport {
    prepare(src, lod).report
}

pub(crate) struct Program<'s> {
    pub(super) source: &'s str,
    pub(super) stmts: Vec<Stmt>,
    pub report: CheckReport,
    pub(super) deps: Vec<Vec<(usize, Pos)>>,
    pub(super) lod: f64,
}

#[derive(Clone, Copy)]
enum Ty<'a> {
    Num(f64),
    Str(&'a str),
    Mesh,
    Seq(&'a Value),
    Bool,
    Unknown,
}
impl Ty<'_> {
    fn name(self) -> &'static str {
        match self {
            Self::Num(_) => "scalar",
            Self::Str(_) => "string",
            Self::Mesh => "mesh",
            Self::Seq(_) => "list",
            Self::Bool => "boolean",
            Self::Unknown => "unknown",
        }
    }
    fn number(self) -> Option<f64> {
        if let Self::Num(n) = self {
            Some(n)
        } else {
            None
        }
    }
}

struct Checker<'a> {
    stmts: &'a [Stmt],
    ids: HashMap<&'a str, usize>,
    deps: Vec<Vec<(usize, Pos)>>,
    used: Vec<bool>,
    // The original evaluator resolves numeric names in a list at use time.
    // pi is the only scalar that can be shadowed without a duplicate binding.
    late_pi: Vec<bool>,
    seen: Vec<usize>,
    current: usize,
    results: Vec<Ty<'a>>,
    // Infer each expression once. Aliases point to the original literal and
    // shape checks follow only as many levels as the signature requires.
    values: HashMap<Pos, Ty<'a>>,
    errors: Vec<Diagnostic>,
    lod: f64,
}
pub(crate) fn prepare(src: &str, lod: f64) -> Program<'_> {
    let lod = if lod > 0.0 { lod } else { 1.0 };
    let mut errors = vec![];
    let stmts = parser::parse(src, &mut errors);
    let n = stmts.len();
    let mut ids = HashMap::new();
    for (i, s) in stmts.iter().enumerate() {
        let first = *ids.entry(s.name.as_str()).or_insert(i);
        if first != i {
            errors.push(
                Diagnostic::error(
                    s.at,
                    "duplicate_assignment",
                    &s.name,
                    format!("already assigned on line {}", stmts[first].at.line),
                )
                .suggest("choose a new name"),
            );
        }
    }
    let mut c = Checker {
        stmts: &stmts,
        ids,
        deps: vec![vec![]; n],
        used: vec![false; n],
        late_pi: vec![false; n],
        seen: vec![usize::MAX; n],
        current: 0,
        results: vec![],
        values: HashMap::new(),
        errors,
        lod,
    };
    for (i, s) in stmts.iter().enumerate() {
        c.current = i;
        let ty = c.infer(&s.rhs, &s.name, false);
        if matches!(ty, Ty::Str(_) | Ty::Bool) {
            c.errors.push(Diagnostic::error(
                s.rhs.at,
                "type_mismatch",
                &s.name,
                format!(
                    "cannot assign a {} directly, expected scalar, mesh or list",
                    ty.name()
                ),
            ));
        }
        c.results.push(ty);
    }
    c.cycles();
    let mut nodes = Vec::with_capacity(n);
    for (i, s) in stmts.iter().enumerate() {
        if !c.used[i] && s.name.starts_with('_') {
            let mut d =
                Diagnostic::error(s.at, "unused_local", &s.name, "local is never referenced");
            d.severity = Severity::Warning;
            c.errors.push(d);
        }
        nodes.push(Node {
            name: s.name.clone(),
            line: s.at.line,
            column: s.at.column,
            kind: c.results[i].name(),
            dependencies: c.deps[i]
                .iter()
                .map(|&(j, _)| stmts[j].name.clone())
                .collect(),
        });
    }
    c.errors.sort_by_key(|d| (d.line, d.column));
    let report = CheckReport {
        valid: !c.errors.iter().any(|d| d.severity == Severity::Error),
        diagnostics: c.errors,
        graph: Graph {
            assignments: n,
            edges: c.deps.iter().map(Vec::len).sum(),
            nodes,
        },
    };
    let deps = c.deps;
    Program {
        source: src,
        stmts,
        report,
        deps,
        lod,
    }
}

impl<'a> Checker<'a> {
    // Iterative three-colour DFS bounds stack use even for long cycles.
    fn cycles(&mut self) {
        let mut color = vec![0u8; self.stmts.len()];
        let mut depth = vec![0; self.stmts.len()];
        for start in 0..color.len() {
            if color[start] != 0 {
                continue;
            }
            let mut stack = vec![(start, 0usize)];
            color[start] = 1;
            while let Some((node, k)) = stack.last_mut() {
                let Some(&(to, pos)) = self.deps[*node].get(*k) else {
                    color[*node] = 2;
                    stack.pop();
                    continue;
                };
                *k += 1;
                match color[to] {
                    0 => {
                        color[to] = 1;
                        depth[to] = stack.len();
                        stack.push((to, 0));
                    }
                    1 => {
                        let path = &stack[depth[to]..];
                        let mut names: Vec<_> = path
                            .iter()
                            .take(12)
                            .map(|&(i, _)| self.stmts[i].name.as_str())
                            .collect();
                        if path.len() > 12 {
                            names.push("...");
                        }
                        names.push(&self.stmts[to].name);
                        self.errors.push(
                            Diagnostic::error(
                                pos,
                                "cycle",
                                &self.stmts[to].name,
                                format!("dependency cycle: {}", names.join(" -> ")),
                            )
                            .suggest("break the circular reference"),
                        );
                    }
                    _ => {}
                }
            }
        }
    }

    fn reference(&mut self, name: &'a str, at: Pos) -> Ty<'a> {
        let i = self.current;
        let id = self.ids.get(name).copied();
        if name == "pi" && id.is_none_or(|j| j >= i) {
            self.late_pi[i] = true;
            return Ty::Num(std::f64::consts::PI);
        }
        let Some(j) = id else {
            let names = self.stmts[..i].iter().rev().map(|s| s.name.as_str());
            self.errors.push(
                Diagnostic::error(at, "undefined_variable", name, "undefined variable")
                    .similar(names),
            );
            return Ty::Unknown;
        };
        self.used[j] = true;
        if self.seen[j] != i {
            self.seen[j] = i;
            self.deps[i].push((j, at));
        }
        if j > i {
            self.errors.push(
                Diagnostic::error(
                    at,
                    "forward_reference",
                    name,
                    format!("declared later on line {}", self.stmts[j].at.line),
                )
                .suggest("move its assignment before this use"),
            );
        }
        let ty = self.results.get(j).copied().unwrap_or(Ty::Unknown);
        if name != "pi" && matches!(ty, Ty::Seq(_)) && self.late_pi[j] {
            self.reference("pi", at);
        }
        ty
    }

    fn infer(&mut self, v: &'a Value, label: &str, stage: bool) -> Ty<'a> {
        let ty = match &v.kind {
            Expr::Num(n) => Ty::Num(*n),
            Expr::Str(s) => Ty::Str(s),
            Expr::Ident(s) => self.reference(s, v.at),
            Expr::List(items) | Expr::Tuple(items) => {
                for item in items {
                    self.infer(item, label, false);
                }
                Ty::Seq(v)
            }
            Expr::Neg(a) => {
                let n = self.infer(a, label, false);
                self.require(a, Rule::Scalar, label);
                n.number().map_or(Ty::Unknown, |x| Ty::Num(-x))
            }
            Expr::BinOp(op, a, b) => {
                let x = self.infer(a, label, false);
                let y = self.infer(b, label, false);
                self.require(a, Rule::Scalar, label);
                self.require(b, Rule::Scalar, label);
                match (x, y) {
                    (Ty::Num(a), Ty::Num(b)) => Ty::Num(binary(*op, a, b)),
                    _ => Ty::Unknown,
                }
            }
            Expr::Pipeline(stages) => {
                for (i, s) in stages.iter().enumerate() {
                    self.infer(s, label, i > 0);
                    self.require(
                        s,
                        Rule::Mesh,
                        if i == 0 {
                            "pipeline input"
                        } else {
                            "pipeline stage"
                        },
                    );
                    if i > 0 && !matches!(s.kind, Expr::Call { .. }) {
                        self.errors.push(Diagnostic::error(
                            s.at,
                            "invalid_stage",
                            label,
                            "expected an operation after '|'",
                        ));
                    }
                }
                Ty::Mesh
            }
            Expr::Call { name, args, kwargs } => self.call(v.at, name, args, kwargs, stage),
        };
        let ty = if matches!(ty,Ty::Num(n) if !n.is_finite()) {
            self.errors.push(Diagnostic::error(
                v.at,
                "invalid_constant",
                label,
                "non-finite numeric result",
            ));
            Ty::Unknown
        } else {
            ty
        };
        self.values.insert(v.at, ty);
        ty
    }

    fn call(
        &mut self,
        at: Pos,
        name: &'a str,
        args: &'a [Value],
        kwargs: &'a [(String, Value)],
        stage: bool,
    ) -> Ty<'a> {
        let head = PRIMITIVES.contains(&name);
        let op = STAGES.contains(&name);
        let Some(mut sig) = signatures::signature(name) else {
            let base = if stage { STAGES } else { PRIMITIVES };
            let candidates = base.iter().chain(MATH_CALLS.iter().filter(|_| !stage));
            self.errors.push(
                Diagnostic::error(at, "unknown_operation", name, "unknown operation")
                    .similar(candidates.copied()),
            );
            for arg in args.iter().chain(kwargs.iter().map(|(_, v)| v)) {
                self.infer(arg, name, false);
            }
            return Ty::Unknown;
        };
        if stage != op {
            let msg = if stage {
                "expected a pipeline operation"
            } else {
                "operation needs a mesh before '|'"
            };
            self.errors
                .push(Diagnostic::error(at, "invalid_stage", name, msg));
        }
        if args.len() == 1 && matches!(name, "move" | "rot" | "scale") {
            sig.required = 1;
            sig.positional = if name == "scale" {
                &[("scale", Rule::UniformOrVec3)]
            } else {
                &[("vector", Rule::Vec3)]
            };
        }
        let named_slots = matches!(name, "tube" | "arc" | "bevel");
        let options = sig
            .keywords
            .iter()
            .chain(if head { PLACEMENT } else { &[] })
            .chain(if named_slots { sig.positional } else { &[] });
        let mut supplied = HashSet::new();
        for (idx, arg) in args.iter().enumerate() {
            let Some(&(key, rule)) = sig.positional.get(idx) else {
                self.errors.push(Diagnostic::error(
                    arg.at,
                    "extra_argument",
                    name,
                    format!("unexpected positional argument {}", idx + 1),
                ));
                self.infer(arg, name, false);
                continue;
            };
            supplied.insert(key);
            let label = format!("{name}.{key}");
            self.infer(arg, &label, false);
            self.require(arg, rule, &label);
        }
        for (key, val) in kwargs {
            let key_at = val.keyword.unwrap_or(val.at);
            let label = format!("{name}.{key}");
            let Some(&(_, rule)) = options.clone().find(|(k, _)| *k == key) else {
                self.errors.push(
                    Diagnostic::error(
                        key_at,
                        "unknown_argument",
                        key,
                        format!("unknown argument to '{name}'"),
                    )
                    .similar(options.clone().map(|(k, _)| *k)),
                );
                self.infer(val, &label, false);
                continue;
            };
            if !supplied.insert(key.as_str()) {
                self.errors.push(Diagnostic::error(
                    key_at,
                    "duplicate_argument",
                    key,
                    format!("argument supplied twice to '{name}'"),
                ));
            }
            if rule == Rule::Boolean
                && matches!(&val.kind,Expr::Ident(s) if s=="true" || s=="false")
            {
                self.values.insert(val.at, Ty::Bool);
            } else {
                self.infer(val, &label, false);
            }
            self.require(val, rule, &label);
        }
        for &(key, _) in &sig.positional[..sig.required] {
            if !supplied.contains(key) {
                self.errors.push(Diagnostic::error(
                    at,
                    "missing_argument",
                    name,
                    format!("missing argument '{key}'"),
                ));
            }
        }
        if name == "mat" && supplied.contains("seed") && supplied.contains("texture_seed") {
            self.errors.push(Diagnostic::error(
                at,
                "duplicate_argument",
                "mat.seed",
                "specify only one of seed and texture_seed",
            ));
        }
        if name == "scatter" {
            if !supplied.contains("area") && !supplied.contains("radius") {
                self.errors.push(Diagnostic::error(
                    at,
                    "missing_argument",
                    name,
                    "requires area=(w,d) or radius=",
                ));
            }
            if let Some(v) = Evaluator::kwarg(kwargs, "instances") {
                if supplied.contains("colors")
                    && (matches!(&v.kind,Expr::Ident(s) if s=="true")
                        || matches!(v.kind,Expr::Num(n) if n!=0.))
                {
                    self.errors.push(Diagnostic::error(
                        v.at,
                        "invalid_argument",
                        "scatter.instances",
                        "colors cannot be combined with instances=true",
                    ));
                }
            }
        }
        if head && !supplied.contains("segs") && sig.keywords.iter().any(|(k, _)| *k == "segs") {
            self.segments(at, name, 32.);
        }
        if head || op {
            Ty::Mesh
        } else {
            let nums: Option<Vec<_>> = args.iter().map(|v| self.values[&v.at].number()).collect();
            nums.and_then(|a| math(name, &a))
                .map_or(Ty::Unknown, Ty::Num)
        }
    }

    fn segments(&mut self, at: Pos, name: &str, n: f64) {
        // Spheres allocate a quadratic grid. Other radial primitives use one
        // ring per profile or path point. Check before float-to-index conversion.
        let max = if name == "sphere" { 4096.0 } else { 65536.0 };
        let effective = (n * self.lod).round().max(3.);
        if n.fract() != 0.0 || n < 3. || n > max || effective > max {
            self.errors.push(Diagnostic::error(
                at,
                "invalid_constant",
                &format!("{name}.segs"),
                format!(
                    "expected an integer in 3..={max}, effective count after LOD must also fit"
                ),
            ));
        }
    }

    fn require(&mut self, v: &'a Value, rule: Rule, label: &str) {
        use Rule::*;
        let ty = self.values[&v.at];
        if matches!(ty, Ty::Unknown) {
            return;
        }
        let invalid = |s: &str| Diagnostic::error(v.at, "invalid_constant", label, s);
        let mismatch = |want: &str| {
            Diagnostic::error(
                v.at,
                "type_mismatch",
                label,
                format!("expected {want}, got {}", ty.name()),
            )
        };
        match rule {
            Mesh => {
                if !matches!(ty, Ty::Mesh) {
                    self.errors.push(mismatch("mesh"));
                }
            }
            Boolean => {
                if !matches!(ty, Ty::Bool) && !matches!(v.kind, Expr::Num(_)) {
                    self.errors.push(mismatch("true, false or numeric literal"));
                }
            }
            String | Text | Texture | Axis => {
                let Ty::Str(s) = ty else {
                    self.errors.push(mismatch("string"));
                    return;
                };
                match rule {
                    Texture if crate::texture::TextureKind::from_name(s).is_none() => {
                        self.errors.push(invalid(&format!("unknown texture '{s}'")))
                    }
                    Axis if !matches!(s, "x" | "y" | "z") => {
                        self.errors.push(invalid("axis must be x, y or z"))
                    }
                    Text => {
                        if let Err(e) = crate::text::text_width(s, 1.0) {
                            self.errors.push(invalid(&e));
                        }
                    }
                    _ => {}
                }
            }
            Edges if matches!(ty, Ty::Str("all")) => {}
            UniformOrVec3 if matches!(ty, Ty::Num(_)) => self.require(v, Number, label),
            Vec2 | Vec3 | UniformOrVec3 | Profile | Holes | Points | Numbers | Positions
            | Palette | Circles | Rectangles | Edges => {
                let Ty::Seq(seq) = ty else {
                    let want = if rule == Edges {
                        "a list of edges or \"all\""
                    } else {
                        "list or tuple"
                    };
                    self.errors.push(mismatch(want));
                    return;
                };
                let (items, tuple) = match &seq.kind {
                    Expr::List(items) => (items, false),
                    Expr::Tuple(items) => (items, true),
                    _ => unreachable!(),
                };
                if tuple
                    && !matches!(
                        rule,
                        Vec2 | Vec3 | UniformOrVec3 | Numbers | Positions | Palette
                    )
                {
                    self.errors.push(mismatch("list in square brackets"));
                    return;
                }
                if matches!(rule, Edges | Palette) && items.is_empty() {
                    self.errors.push(invalid("list must not be empty"));
                    return;
                }
                match rule {
                    Vec2 => self.vector(items, 2, v.at, label, false),
                    Vec3 | UniformOrVec3 => self.vector(items, 3, v.at, label, false),
                    Positions | Palette if tuple => self.vector(items, 3, v.at, label, false),
                    _ => {
                        for item in items {
                            match rule {
                                Numbers => self.require(item, Number, label),
                                Profile => self.require(item, Vec2, label),
                                Holes => self.require(item, Profile, label),
                                Rectangles | Edges => match self.values[&item.at] {
                                    Ty::Seq(Value {
                                        kind: Expr::Tuple(xs) | Expr::List(xs),
                                        ..
                                    }) => self.vector(
                                        xs,
                                        if rule == Edges { 2 } else { 4 },
                                        item.at,
                                        label,
                                        rule == Edges,
                                    ),
                                    Ty::Unknown => {}
                                    _ => self.errors.push(Diagnostic::error(
                                        item.at,
                                        "type_mismatch",
                                        label,
                                        "expected a coordinate tuple",
                                    )),
                                },
                                _ => {
                                    self.require(item, Vec3, label);
                                    if rule == Circles {
                                        if let Ty::Seq(Value {
                                            kind: Expr::Tuple(xs) | Expr::List(xs),
                                            ..
                                        }) = self.values[&item.at]
                                        {
                                            if let Some(r) = xs.get(2) {
                                                self.require(r, Nonnegative, label);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Scalar | Number | Positive | Nonnegative | Segs | Count | Segments | Smooth | Seed => {
                let Ty::Num(n) = ty else {
                    self.errors.push(mismatch("scalar"));
                    return;
                };
                let f = n as f32;
                let msg = match rule {
                    Segs => {
                        self.segments(v.at, label.trim_end_matches(".segs"), n);
                        return;
                    }
                    Count if n.fract() != 0. || !(1.0..=1_000_000.).contains(&n) => {
                        "expected an integer in 1..=1000000"
                    }
                    Smooth if n.fract() != 0. || !(0.0..=65536.).contains(&n) => {
                        "expected an integer in 0..=65536"
                    }
                    Segments
                        if n.fract() != 0.
                            || !(1.0..=crate::bevel::MAX_SEGMENTS as f64).contains(&n) =>
                    {
                        "segments must be an integer in 1..=128"
                    }
                    Seed if n.fract() != 0. || !(0.0..=u32::MAX as f64).contains(&n) => {
                        "seed must be an integer in 0..=4294967295"
                    }
                    Positive if f <= 0.0 => "expected a positive value",
                    Nonnegative if f < 0.0 => "expected a nonnegative value",
                    Scalar => return,
                    _ if !f.is_finite() => "out of f32 range",
                    _ => return,
                };
                self.errors.push(invalid(msg));
            }
        }
    }

    fn vector(&mut self, items: &'a [Value], len: usize, at: Pos, label: &str, edge: bool) {
        if items.len() != len {
            self.errors.push(Diagnostic::error(
                at,
                "type_mismatch",
                label,
                format!("expected {len} components, got {}", items.len()),
            ));
            return;
        }
        for v in items {
            self.require(v, Rule::Number, label);
            if edge
                && self.values[&v.at]
                    .number()
                    .is_some_and(|n| n.fract() != 0. || !(0.0..=u32::MAX as f64).contains(&n))
            {
                self.errors.push(Diagnostic::error(
                    v.at,
                    "invalid_constant",
                    label,
                    "edge indices must be unsigned integers",
                ));
            }
        }
    }
}
