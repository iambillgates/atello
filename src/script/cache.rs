//! Session-scoped cache of the most recent successful revision.
use super::*;
use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::mem::size_of;

#[derive(Debug, Default, Serialize)]
pub struct EvalStats {
    /// Assignment names in source order, including scalars and locals.
    pub evaluated: Vec<String>,
    pub reused: Vec<String>,
    pub cached_bytes: usize,
    pub byte_limit: usize,
}

struct Entry {
    hash: u64,
    lod: u64,
    source: String,
    dependencies: Vec<String>,
    value: Binding,
    bytes: usize,
}

/// A session retains at most 64 MiB of accounted payload by default.
/// The returned scene is independent of the cache and may be mutated.
/// Failed analyses and evaluations leave the previous revision intact.
pub struct IncrementalEvaluator {
    entries: HashMap<String, Arc<Entry>>,
    limit: usize,
}
impl Default for IncrementalEvaluator {
    fn default() -> Self {
        Self::new()
    }
}
impl IncrementalEvaluator {
    pub fn new() -> Self {
        Self::with_byte_limit(64 * 1024 * 1024)
    }
    /// Limit retained payload, excluding the working scene, allocator overhead,
    /// hash table buckets and a pending revision during evaluation.
    pub fn with_byte_limit(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            limit,
        }
    }
    pub fn clear(&mut self) {
        self.entries = HashMap::new();
    }
    pub fn eval(&mut self, src: &str) -> Result<(Scene, EvalStats), String> {
        self.eval_lod(src, 1.0)
    }
    pub fn eval_lod(&mut self, src: &str, lod: f64) -> Result<(Scene, EvalStats), String> {
        let program = analysis::prepare(src, lod);
        if !program.report.valid {
            return Err(program.report.to_string());
        }
        self.run(&program)
    }

    pub(crate) fn run(
        &mut self,
        program: &analysis::Program<'_>,
    ) -> Result<(Scene, EvalStats), String> {
        let mut stats = EvalStats {
            byte_limit: self.limit,
            ..Default::default()
        };
        let mut next = HashMap::new();
        let mut ev = Evaluator::new(program.lod);
        let lod = program.lod.to_bits();
        let mut hashes = Vec::<u64>::with_capacity(program.stmts.len());
        let mut hit = Vec::<bool>::with_capacity(program.stmts.len());
        for (i, stmt) in program.stmts.iter().enumerate() {
            let name = &stmt.name;
            let source = &program.source[stmt.source.clone()];
            let deps = &program.report.graph.nodes[i].dependencies;
            let mut h = DefaultHasher::new();
            source.hash(&mut h);
            lod.hash(&mut h);
            for &(j, _) in &program.deps[i] {
                hashes[j].hash(&mut h);
            }
            let hash = h.finish();
            hashes.push(hash);
            // A hash alone cannot prove equality. Compare exact statements, resolved
            // inputs, LOD and established parent hits. A miss dirties all descendants.
            let cached = self.entries.get(name).filter(|e| {
                e.hash == hash
                    && e.lod == lod
                    && e.source == source
                    && &e.dependencies == deps
                    && program.deps[i].iter().all(|&(j, _)| hit[j])
            });
            hit.push(cached.is_some());
            let value = if let Some(entry) = cached {
                stats.reused.push(name.clone());
                entry.value.clone()
            } else {
                stats.evaluated.push(name.clone());
                ev.eval_stmt(stmt).map_err(|e| runtime_error(stmt, e))?
            };
            let bytes = cached.map_or_else(
                || {
                    size_of::<Entry>()
                        + size_of::<(String, Arc<Entry>)>()
                        + 2 * size_of::<usize>()
                        + name.len()
                        + source.len()
                        + deps
                            .iter()
                            .map(|s| size_of::<String>() + s.len())
                            .sum::<usize>()
                        + value.payload()
                },
                |entry| entry.bytes,
            );
            if bytes <= self.limit - stats.cached_bytes {
                stats.cached_bytes += bytes;
                let entry = cached.cloned().unwrap_or_else(|| {
                    Arc::new(Entry {
                        hash,
                        lod,
                        source: source.into(),
                        dependencies: deps.clone(),
                        value: value.clone(),
                        bytes,
                    })
                });
                next.insert(name.clone(), entry);
            }
            ev.bind(name, value);
        }
        self.entries = next;
        Ok((ev.scene, stats))
    }
}

fn buffer<T>(v: &Vec<T>) -> usize {
    v.capacity() * size_of::<T>()
}
impl Binding {
    fn payload(&self) -> usize {
        match self {
            Self::Scalar(_) => 0,
            Self::List(v) => size_of::<Value>() + 2 * size_of::<usize>() + v.payload(),
            Self::Mesh(p) => {
                let m = &p.mesh;
                size_of::<Part>()
                    + p.name.capacity()
                    + p.material.name.capacity()
                    + buffer(&m.positions)
                    + buffer(&m.normals)
                    + buffer(&m.uvs)
                    + buffer(&m.colors)
                    + buffer(&m.indices)
                    + buffer(&m.instances)
            }
        }
    }
}
impl Value {
    fn payload(&self) -> usize {
        match &self.kind {
            Expr::Num(_) => 0,
            Expr::Ident(s) | Expr::Str(s) => s.capacity(),
            Expr::List(v) | Expr::Tuple(v) | Expr::Pipeline(v) => {
                buffer(v) + v.iter().map(Self::payload).sum::<usize>()
            }
            Expr::BinOp(_, l, r) => 2 * size_of::<Self>() + l.payload() + r.payload(),
            Expr::Neg(v) => size_of::<Self>() + v.payload(),
            Expr::Call { name, args, kwargs } => {
                name.capacity()
                    + buffer(args)
                    + buffer(kwargs)
                    + args.iter().map(Self::payload).sum::<usize>()
                    + kwargs
                        .iter()
                        .map(|(k, v)| k.capacity() + v.payload())
                        .sum::<usize>()
            }
        }
    }
}
