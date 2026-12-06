//! Atello-Pipe: a small, token-efficient pipe language for Muse.
//!
//! Syntax (one statement per line, `#` comments):
//! ```text
//! base = cyl(0.28, 0.06) | move(0, 0, 0.03) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)
//! posts = box(0.03, 0.03, 0.45) | move(0.24, 0, 0.285)
//!         | add(box(0.03, 0.03, 0.45), at=[(-0.24, 0, 0.285), (0, 0.24, 0.285)])
//! m = 2.0            # scalar (numbers + - * / and sqrt/sin/cos/tan/abs/pi)
//! ```
//! Names starting with `_` are locals: kept in the scene but excluded
//! from exports. Primitives are Z-up, metres, centred at the origin
//! unless placed with `at=(x,y,z)` or `z0=Z`.
//!
//! `mat` also takes `texture="plaster" | "concrete" | "wood"` (a
//! built-in procedural texture, exported as glTF `baseColorTexture` +
//! `normalTexture`) and `emissive=(r, g, b)` (sRGB light the material
//! emits, exported as glTF `emissiveFactor`).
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

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Str(String),
    Eq,
    Pipe,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Plus,
    Minus,
    Star,
    Slash,
    Newline,
    Eof,
}

#[derive(Debug, Clone)]
struct Lexed {
    tok: Tok,
    line: usize,
}

fn lex(src: &str) -> Result<Vec<Lexed>, String> {
    let mut out: Vec<Lexed> = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut line = 1usize;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\t' | '\r' => {
                i += 1;
            }
            '\n' => {
                out.push(Lexed {
                    tok: Tok::Newline,
                    line,
                });
                line += 1;
                i += 1;
            }
            '#' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '=' => {
                out.push(Lexed { tok: Tok::Eq, line });
                i += 1;
            }
            '|' => {
                out.push(Lexed { tok: Tok::Pipe, line });
                i += 1;
            }
            '(' => {
                out.push(Lexed { tok: Tok::LParen, line });
                i += 1;
            }
            ')' => {
                out.push(Lexed { tok: Tok::RParen, line });
                i += 1;
            }
            '[' => {
                out.push(Lexed { tok: Tok::LBracket, line });
                i += 1;
            }
            ']' => {
                out.push(Lexed { tok: Tok::RBracket, line });
                i += 1;
            }
            ',' => {
                out.push(Lexed { tok: Tok::Comma, line });
                i += 1;
            }
            '+' => {
                out.push(Lexed { tok: Tok::Plus, line });
                i += 1;
            }
            '-' => {
                out.push(Lexed { tok: Tok::Minus, line });
                i += 1;
            }
            '*' => {
                out.push(Lexed { tok: Tok::Star, line });
                i += 1;
            }
            '/' => {
                out.push(Lexed { tok: Tok::Slash, line });
                i += 1;
            }
            '"' => {
                let mut s = String::new();
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        let n = chars[i + 1];
                        match n {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            '"' => s.push('"'),
                            '\\' => s.push('\\'),
                            _ => {
                                s.push('\\');
                                s.push(n);
                            }
                        }
                        i += 2;
                    } else {
                        s.push(chars[i]);
                        i += 1;
                    }
                }
                if i >= chars.len() {
                    return Err(format!("line {line}: unterminated string"));
                }
                i += 1; // closing quote
                out.push(Lexed {
                    tok: Tok::Str(s),
                    line,
                });
            }
            _ if c.is_ascii_digit() || c == '.' => {
                let start = i;
                let mut seen_dot = c == '.';
                i += 1;
                while i < chars.len() {
                    let d = chars[i];
                    if d.is_ascii_digit() {
                        i += 1;
                    } else if d == '.' && !seen_dot {
                        seen_dot = true;
                        i += 1;
                    } else if (d == 'e' || d == 'E')
                        && i + 1 < chars.len()
                        && (chars[i + 1].is_ascii_digit()
                            || chars[i + 1] == '+'
                            || chars[i + 1] == '-')
                    {
                        i += 2;
                        while i < chars.len() && chars[i].is_ascii_digit() {
                            i += 1;
                        }
                    } else {
                        break;
                    }
                }
                let text: String = chars[start..i].iter().collect();
                match text.parse::<f64>() {
                    Ok(v) => out.push(Lexed {
                        tok: Tok::Num(v),
                        line,
                    }),
                    Err(_) => return Err(format!("line {line}: bad number '{text}'")),
                }
            }
            _ if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                i += 1;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric() || chars[i] == '_')
                {
                    i += 1;
                }
                let text: String = chars[start..i].iter().collect();
                out.push(Lexed {
                    tok: Tok::Ident(text),
                    line,
                });
            }
            _ => return Err(format!("line {line}: unexpected character '{c}'")),
        }
    }
    out.push(Lexed { tok: Tok::Eof, line });
    Ok(out)
}

// ---------------------------------------------------------------------------
// AST
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Value {
    Num(f64),
    Str(String),
    Ident(String),
    Tuple(Vec<Value>),
    List(Vec<Value>),
    Call {
        name: String,
        args: Vec<Value>,
        kwargs: Vec<(String, Value)>,
    },
    /// A pipeline used as a value (e.g. the cutter argument of `cut`):
    /// `cut(box(1, 0.4, 2.2) | move(0, 0, 1.1))`.
    Pipeline(Vec<Value>),
    BinOp(char, Box<Value>, Box<Value>),
    Neg(Box<Value>),
}

#[derive(Debug, Clone)]
enum Rhs {
    Scalar(Value),
    Pipeline(Vec<Value>),
    AmbiguousIdent(String),
}

#[derive(Debug, Clone)]
struct Stmt {
    name: String,
    rhs: Rhs,
    line: usize,
}

// ---------------------------------------------------------------------------
// Parser (recursive descent)
// ---------------------------------------------------------------------------

const MESH_CALLS: &[&str] = &[
    "box", "cyl", "cone", "sphere", "extrude2d", "revolve", "tube", "arc", "text", "move",
    "rot", "scale", "add", "array", "radial", "mirror", "mat", "cut", "intersect", "union",
];
const MATH_CALLS: &[&str] = &["sqrt", "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "abs"];

struct Parser {
    toks: Vec<Lexed>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)].tok
    }

    fn peek_line(&self) -> usize {
        self.toks[self.pos.min(self.toks.len() - 1)].line
    }

    fn next(&mut self) -> Lexed {
        let t = self.toks[self.pos.min(self.toks.len() - 1)].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn skip_newlines(&mut self) {
        while self.peek() == &Tok::Newline {
            self.next();
        }
    }

    fn expect(&mut self, tok: &Tok) -> Result<Lexed, String> {
        if self.peek() == tok {
            Ok(self.next())
        } else {
            Err(format!(
                "line {}: expected {:?}, found {:?}",
                self.peek_line(),
                tok,
                self.peek()
            ))
        }
    }

    fn parse_script(&mut self) -> Result<Vec<Stmt>, String> {
        let mut stmts = Vec::new();
        loop {
            self.skip_newlines();
            if self.peek() == &Tok::Eof {
                break;
            }
            stmts.push(self.parse_statement()?);
            // Statement ends at a newline or EOF.
            match self.peek() {
                Tok::Newline => {
                    self.next();
                }
                Tok::Eof => break,
                other => {
                    return Err(format!(
                        "line {}: expected end of statement, found {:?}",
                        self.peek_line(),
                        other
                    ))
                }
            }
        }
        Ok(stmts)
    }

    fn parse_statement(&mut self) -> Result<Stmt, String> {
        let line = self.peek_line();
        let name = match self.next().tok {
            Tok::Ident(s) => s,
            other => {
                return Err(format!(
                    "line {line}: statement must start with a name, found {other:?}"
                ))
            }
        };
        self.expect(&Tok::Eq)?;
        let rhs = self.parse_rhs()?;
        Ok(Stmt { name, rhs, line })
    }

    fn parse_rhs(&mut self) -> Result<Rhs, String> {
        // A pipeline starts with a mesh call or a bare identifier followed
        // by `|`. Anything else is a scalar expression (possibly a lone
        // mesh call, which is a one-stage pipeline).
        let first = self.parse_value()?;
        if self.peek() == &Tok::Pipe {
            // Pipeline: first stage must be a Call or Ident.
            match &first {
                Value::Call { .. } | Value::Ident(_) => {}
                _ => {
                    return Err(format!(
                        "line {}: a pipeline must start with a mesh, not a number",
                        self.peek_line()
                    ))
                }
            }
            let mut stages = vec![first];
            while self.peek() == &Tok::Pipe {
                self.next(); // consume '|'
                self.skip_newlines();
                let stage = self.parse_value()?;
                match &stage {
                    Value::Call { .. } | Value::Ident(_) => {}
                    _ => {
                        return Err(format!(
                            "line {}: a pipeline stage must be a call or a part name",
                            self.peek_line()
                        ))
                    }
                }
                stages.push(stage);
            }
            return Ok(Rhs::Pipeline(stages));
        }
        match &first {
            Value::Call { name, .. } if MESH_CALLS.contains(&name.as_str()) => {
                Ok(Rhs::Pipeline(vec![first]))
            }
            Value::Ident(name) => Ok(Rhs::AmbiguousIdent(name.clone())),
            _ => Ok(Rhs::Scalar(first)),
        }
    }

    /// Parse a full value expression (arithmetic + - * / with precedence).
    fn parse_value(&mut self) -> Result<Value, String> {
        self.parse_expr()
    }

    /// Parse a value that may be a pipeline (`mesh | op | op`), for use as
    /// a call argument (e.g. the cutter of `cut(box(...) | move(...))`).
    /// A single stage returns the value itself (no wrapper); multiple
    /// stages return `Value::Pipeline(stages)`.
    fn parse_pipeline_value(&mut self) -> Result<Value, String> {
        let first = self.parse_value()?;
        if self.peek() != &Tok::Pipe {
            return Ok(first);
        }
        match &first {
            Value::Call { .. } | Value::Ident(_) => {}
            _ => {
                return Err(format!(
                    "line {}: a pipeline must start with a mesh, not a number",
                    self.peek_line()
                ))
            }
        }
        let mut stages = vec![first];
        while self.peek() == &Tok::Pipe {
            self.next(); // consume '|'
            self.skip_newlines();
            let stage = self.parse_value()?;
            match &stage {
                Value::Call { .. } | Value::Ident(_) => {}
                _ => {
                    return Err(format!(
                        "line {}: a pipeline stage must be a call or a part name",
                        self.peek_line()
                    ))
                }
            }
            stages.push(stage);
        }
        Ok(Value::Pipeline(stages))
    }

    fn parse_expr(&mut self) -> Result<Value, String> {
        let mut lhs = self.parse_term()?;
        loop {
            match self.peek() {
                Tok::Plus => {
                    self.next();
                    let rhs = self.parse_term()?;
                    lhs = Value::BinOp('+', Box::new(lhs), Box::new(rhs));
                }
                Tok::Minus => {
                    self.next();
                    let rhs = self.parse_term()?;
                    lhs = Value::BinOp('-', Box::new(lhs), Box::new(rhs));
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_term(&mut self) -> Result<Value, String> {
        let mut lhs = self.parse_factor()?;
        loop {
            match self.peek() {
                Tok::Star => {
                    self.next();
                    let rhs = self.parse_factor()?;
                    lhs = Value::BinOp('*', Box::new(lhs), Box::new(rhs));
                }
                Tok::Slash => {
                    self.next();
                    let rhs = self.parse_factor()?;
                    lhs = Value::BinOp('/', Box::new(lhs), Box::new(rhs));
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_factor(&mut self) -> Result<Value, String> {
        match self.peek() {
            Tok::Minus => {
                self.next();
                let inner = self.parse_factor()?;
                Ok(Value::Neg(Box::new(inner)))
            }
            Tok::Plus => {
                self.next();
                self.parse_factor()
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<Value, String> {
        let line = self.peek_line();
        match self.next().tok {
            Tok::Num(v) => Ok(Value::Num(v)),
            Tok::Str(s) => Ok(Value::Str(s)),
            Tok::Ident(name) => {
                if self.peek() == &Tok::LParen {
                    self.parse_call(name)
                } else {
                    Ok(Value::Ident(name))
                }
            }
            Tok::LParen => {
                // Tuple or parenthesised expression.
                self.skip_newlines();
                if self.peek() == &Tok::RParen {
                    self.next();
                    return Ok(Value::Tuple(vec![]));
                }
                let first = self.parse_value()?;
                if self.peek() == &Tok::Comma {
                    let mut items = vec![first];
                    while self.peek() == &Tok::Comma {
                        self.next();
                        self.skip_newlines();
                        if self.peek() == &Tok::RParen {
                            break;
                        }
                        items.push(self.parse_value()?);
                    }
                    self.expect(&Tok::RParen)?;
                    Ok(Value::Tuple(items))
                } else {
                    self.expect(&Tok::RParen)?;
                    Ok(first)
                }
            }
            Tok::LBracket => {
                self.skip_newlines();
                let mut items = Vec::new();
                if self.peek() == &Tok::RBracket {
                    self.next();
                    return Ok(Value::List(items));
                }
                loop {
                    items.push(self.parse_value()?);
                    self.skip_newlines();
                    match self.peek() {
                        Tok::Comma => {
                            self.next();
                            self.skip_newlines();
                            if self.peek() == &Tok::RBracket {
                                self.next();
                                break;
                            }
                        }
                        Tok::RBracket => {
                            self.next();
                            break;
                        }
                        other => {
                            return Err(format!(
                                "line {line}: expected ',' or ']' in list, found {other:?}"
                            ))
                        }
                    }
                }
                Ok(Value::List(items))
            }
            other => Err(format!("line {line}: unexpected {other:?}")),
        }
    }

    fn parse_call(&mut self, name: String) -> Result<Value, String> {
        let line = self.peek_line();
        self.expect(&Tok::LParen)?;
        let mut args: Vec<Value> = Vec::new();
        let mut kwargs: Vec<(String, Value)> = Vec::new();
        self.skip_newlines();
        if self.peek() == &Tok::RParen {
            self.next();
            return Ok(Value::Call { name, args, kwargs });
        }
        loop {
            self.skip_newlines();
            // kwarg: ident '=' value
            if let Tok::Ident(k) = self.peek().clone() {
                // Look ahead one token for '='.
                let save = self.pos;
                self.next();
                if self.peek() == &Tok::Eq {
                    self.next();
                    let v = self.parse_value()?;
                    kwargs.push((k, v));
                } else {
                    self.pos = save;
                    args.push(self.parse_pipeline_value()?);
                }
            } else {
                args.push(self.parse_pipeline_value()?);
            }
            self.skip_newlines();
            match self.peek() {
                Tok::Comma => {
                    self.next();
                    self.skip_newlines();
                    if self.peek() == &Tok::RParen {
                        self.next();
                        break;
                    }
                }
                Tok::RParen => {
                    self.next();
                    break;
                }
                other => {
                    return Err(format!(
                        "line {line}: expected ',' or ')' in call '{name}', found {other:?}"
                    ))
                }
            }
        }
        Ok(Value::Call { name, args, kwargs })
    }
}

// ---------------------------------------------------------------------------
// Evaluator
// ---------------------------------------------------------------------------

struct Evaluator {
    scalars: HashMap<String, f64>,
    scene: Scene,
}

impl Evaluator {
    pub fn new() -> Self {
        let mut scalars = HashMap::new();
        scalars.insert("pi".to_string(), std::f64::consts::PI);
        Evaluator {
            scalars,
            scene: Scene::new(),
        }
    }

    fn eval_stmts(&mut self, stmts: &[Stmt]) -> Result<Scene, String> {
        for stmt in stmts {
            self.eval_stmt(stmt)?;
        }
        Ok(std::mem::take(&mut self.scene))
    }

    fn eval_stmt(&mut self, stmt: &Stmt) -> Result<(), String> {
        match &stmt.rhs {
            Rhs::Scalar(v) => {
                let n = self.eval_num(v).map_err(|e| self.err(stmt.line, e))?;
                self.scalars.insert(stmt.name.clone(), n);
                Ok(())
            }
            Rhs::AmbiguousIdent(name) => {
                if let Some(&n) = self.scalars.get(name) {
                    self.scalars.insert(stmt.name.clone(), n);
                    Ok(())
                } else if let Some(part) = self.scene.get(name) {
                    let mut clone = part.clone();
                    clone.name = stmt.name.clone();
                    self.scene.set(clone);
                    Ok(())
                } else {
                    Err(self.err(
                        stmt.line,
                        format!("unknown name '{name}' (not a scalar or a part)"),
                    ))
                }
            }
            Rhs::Pipeline(stages) => {
                let part = self
                    .eval_pipeline(stages, &stmt.name)
                    .map_err(|e| self.err(stmt.line, e))?;
                self.scene.set(part);
                Ok(())
            }
        }
    }

    fn err(&self, line: usize, msg: String) -> String {
        format!("line {line}: {msg}")
    }

    /// Evaluate a numeric expression.
    fn eval_num(&self, v: &Value) -> Result<f64, String> {
        match v {
            Value::Num(n) => Ok(*n),
            Value::Ident(name) => self
                .scalars
                .get(name)
                .copied()
                .ok_or_else(|| format!("unknown scalar '{name}'")),
            Value::BinOp(op, l, r) => {
                let a = self.eval_num(l)?;
                let b = self.eval_num(r)?;
                Ok(match op {
                    '+' => a + b,
                    '-' => a - b,
                    '*' => a * b,
                    '/' => a / b,
                    _ => return Err(format!("bad operator '{op}'")),
                })
            }
            Value::Neg(inner) => Ok(-self.eval_num(inner)?),
            Value::Call { name, args, .. } if MATH_CALLS.contains(&name.as_str()) => {
                let nums: Vec<f64> = args
                    .iter()
                    .map(|a| self.eval_num(a))
                    .collect::<Result<_, _>>()?;
                match (name.as_str(), nums.len()) {
                    ("sqrt", 1) => Ok(nums[0].sqrt()),
                    ("sin", 1) => Ok(nums[0].sin()),
                    ("cos", 1) => Ok(nums[0].cos()),
                    ("tan", 1) => Ok(nums[0].tan()),
                    ("asin", 1) => Ok(nums[0].asin()),
                    ("acos", 1) => Ok(nums[0].acos()),
                    ("atan", 1) => Ok(nums[0].atan()),
                    ("atan2", 2) => Ok(nums[0].atan2(nums[1])),
                    ("abs", 1) => Ok(nums[0].abs()),
                    _ => Err(format!("bad math call '{name}'")),
                }
            }
            _ => Err("expected a number".to_string()),
        }
    }

    fn eval_num_list(&self, v: &Value) -> Result<Vec<f64>, String> {
        match v {
            Value::List(items) | Value::Tuple(items) => {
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
        match v {
            Value::Num(n) => Ok(*n != 0.0),
            Value::Ident(s) if s == "true" => Ok(true),
            Value::Ident(s) if s == "false" => Ok(false),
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
        match v {
            Value::Ident(name) => self
                .scene
                .get(name)
                .map(|p| p.mesh.clone())
                .ok_or_else(|| format!("unknown part '{name}'")),
            Value::Call { name, args, kwargs } => self.eval_primitive(name, args, kwargs),
            Value::Pipeline(stages) => {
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
        let segs = match Self::kwarg(kwargs, "segs") {
            Some(v) => self.eval_num(v)? as usize,
            None => 32,
        };
        let mut mesh = match name {
            "box" => {
                let sx = self.f32_arg(args, 0, "box")?;
                let sy = self.f32_arg(args, 1, "box")?;
                let sz = self.f32_arg(args, 2, "box")?;
                geom::box_mesh(sx, sy, sz)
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
                let r = match Self::kwarg(kwargs, "r") {
                    Some(v) => self.eval_num(v)? as f32,
                    None => self.f32_arg(args, 1, "tube")?,
                };
                crate::tube::tube_mesh(&points, r, segs)
            }
            "text" => {
                // text("SAYUR", size=0.2, depth=0.02): built-in 5x7
                // bitmap font (see text.rs) as extruded geometry.
                // Origin at the baseline, left edge of the first glyph.
                let s = match args.first() {
                    Some(Value::Str(s)) => s.clone(),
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
        match Self::kwarg(kwargs, "axis") {
            None => Ok(mesh),
            Some(Value::Str(a)) => match a.as_str() {
                "z" => Ok(mesh),
                "x" => Ok(mesh.rotated(0.0, 90.0, 0.0)),
                "y" => Ok(mesh.rotated(90.0, 0.0, 0.0)),
                _ => Err(format!("bad axis '{a}' (want x, y or z)")),
            },
            Some(_) => Err("axis must be a string".to_string()),
        }
    }

    fn eval_profile(&self, v: &Value) -> Result<Vec<(f32, f32)>, String> {
        match v {
            Value::List(items) => items
                .iter()
                .map(|x| self.eval_vec2(x).map(|p| (p[0], p[1])))
                .collect(),
            _ => Err("profile must be a list of (x, y) points".to_string()),
        }
    }

    /// A list of (x, y) profiles (for `extrude2d(..., holes=[...])`).
    fn eval_profile_list(&self, v: &Value) -> Result<Vec<Vec<(f32, f32)>>, String> {
        match v {
            Value::List(items) => items.iter().map(|x| self.eval_profile(x)).collect(),
            _ => Err("holes must be a list of profiles".to_string()),
        }
    }

    /// A list of (x, y, z) points (for `tube(points=[...])`).
    fn eval_vec3_list(&self, v: &Value) -> Result<Vec<[f32; 3]>, String> {
        match v {
            Value::List(items) => items.iter().map(|x| self.eval_vec3(x)).collect(),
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
                let spots: Vec<[f32; 3]> = match at_v {
                    Value::List(items) => items
                        .iter()
                        .map(|x| self.eval_vec3(x))
                        .collect::<Result<_, _>>()?,
                    single => vec![self.eval_vec3(single)?],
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
        match &stages[0] {
            Value::Call {
                name,
                args,
                kwargs,
            } => {
                mesh = self.eval_primitive(name, args, kwargs)?;
            }
            Value::Ident(ref_name) => {
                let part = self
                    .scene
                    .get(ref_name)
                    .ok_or_else(|| format!("unknown part '{ref_name}'"))?;
                mesh = part.mesh.clone();
                material = part.material.clone();
            }
            _ => return Err("pipeline must start with a primitive or a part name".to_string()),
        }
        // Remaining stages: operations.
        for stage in &stages[1..] {
            match stage {
                Value::Call {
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
                            match &args[0] {
                                Value::Tuple(_) | Value::List(_) => self.eval_vec3(&args[0])?,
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
                                let spots: Vec<[f32; 3]> = match at_v {
                                    Value::List(items) => items
                                        .iter()
                                        .map(|x| self.eval_vec3(x))
                                        .collect::<Result<_, _>>()?,
                                    single => vec![self.eval_vec3(single)?],
                                };
                                for p in spots {
                                    mesh.append(&other.translated(p[0], p[1], p[2]));
                                }
                            }
                        }
                    }
                    "cut" => {
                        for cutter in self.eval_csg_operand(args, kwargs)? {
                            mesh = crate::csg::cut(&mesh, &cutter);
                        }
                    }
                    "intersect" => {
                        for cutter in self.eval_csg_operand(args, kwargs)? {
                            mesh = crate::csg::intersect(&mesh, &cutter);
                        }
                    }
                    "union" => {
                        for cutter in self.eval_csg_operand(args, kwargs)? {
                            mesh = crate::csg::union(&mesh, &cutter);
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
                        for i in 1..n {
                            let f = i as f32;
                            mesh.append(
                                &base.translated(step[0] * f, step[1] * f, step[2] * f),
                            );
                        }
                        // Per-instance colour variation (v2): colors=[c1, c2, ...]
                        // cycles the palette over the copies (copy i gets
                        // palette[i % len]), stored as per-vertex colours.
                        if let Some(colors_v) = Self::kwarg(kwargs, "colors") {
                            let palette = match colors_v {
                                Value::List(items) => items
                                    .iter()
                                    .map(|x| self.eval_vec3(x))
                                    .collect::<Result<Vec<_>, _>>()?,
                                single => vec![self.eval_vec3(single)?],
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
                        let axis = match Self::kwarg(kwargs, "axis") {
                            None => 'z',
                            Some(Value::Str(a)) => match a.as_str() {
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
                            let palette = match colors_v {
                                Value::List(items) => items
                                    .iter()
                                    .map(|x| self.eval_vec3(x))
                                    .collect::<Result<Vec<_>, _>>()?,
                                single => vec![self.eval_vec3(single)?],
                            };
                            mesh.set_copy_colors(copy_verts, n, &palette);
                        }
                    }
                    "mirror" => {
                        let axis = match args.first() {
                            Some(Value::Str(a)) => a.chars().next().unwrap_or('x'),
                            _ => 'x',
                        };
                        mesh = mesh.mirrored(axis);
                    }
                    "mat" => {
                        let mat_name = match args.first() {
                            Some(Value::Str(s)) => s.clone(),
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
                        // texture="plaster" | "concrete" | "wood": a
                        // built-in procedural texture (see texture.rs),
                        // exported as the material's baseColorTexture
                        // (+ normalTexture). Unknown names are an error.
                        if let Some(v) = Self::kwarg(kwargs, "texture") {
                            match v {
                                Value::Str(name) => {
                                    mat.texture = Some(
                                        crate::texture::TextureKind::from_name(name)
                                            .ok_or_else(|| {
                                                format!(
                                                    "unknown texture '{name}' (want plaster, concrete or wood)"
                                                )
                                            })?,
                                    );
                                }
                                _ => return Err("texture must be a string".to_string()),
                            }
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
                Value::Ident(_) => {
                    return Err("a part name can only start a pipeline".to_string())
                }
                _ => return Err("bad pipeline stage".to_string()),
            }
        }
        Ok((mesh, material))
    }
}

/// Parse + evaluate an Atello-Pipe script into a scene.
pub fn eval_script(src: &str) -> Result<Scene, String> {
    let toks = lex(src)?;
    let mut parser = Parser { toks, pos: 0 };
    let stmts = parser.parse_script()?;
    let mut ev = Evaluator::new();
    ev.eval_stmts(&stmts)
}
