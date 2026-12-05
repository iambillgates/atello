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
    "box", "cyl", "cone", "sphere", "extrude2d", "revolve", "move", "rot", "scale",
    "add", "array", "mirror", "mat",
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
                    args.push(self.parse_value()?);
                }
            } else {
                args.push(self.parse_value()?);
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

    fn num_arg(&self, args: &[Value], i: usize, what: &str) -> Result<f64, String> {
        args.get(i)
            .ok_or_else(|| format!("missing argument {i} for {what}"))
            .and_then(|v| self.eval_num(v))
    }

    fn f32_arg(&self, args: &[Value], i: usize, what: &str) -> Result<f32, String> {
        Ok(self.num_arg(args, i, what)? as f32)
    }

    /// Evaluate a value that must produce a mesh (primitive call or part ref).
    fn eval_mesh_value(&self, v: &Value) -> Result<Mesh, String> {
        match v {
            Value::Ident(name) => self
                .scene
                .get(name)
                .map(|p| p.mesh.clone())
                .ok_or_else(|| format!("unknown part '{name}'")),
            Value::Call { name, args, kwargs } => self.eval_primitive(name, args, kwargs),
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
                geom::extrude_mesh(&profile, z0, z1)
            }
            "revolve" => {
                let profile_v = args
                    .first()
                    .ok_or_else(|| "revolve needs a profile list".to_string())?;
                let profile = self.eval_profile(profile_v)?;
                geom::revolve_mesh(&profile, segs)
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

    /// Evaluate a pipeline into a finished part.
    fn eval_pipeline(&mut self, stages: &[Value], name: &str) -> Result<Part, String> {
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
                    "array" => {
                        let n = self.num_arg(args, 0, "array")? as usize;
                        let step = match Self::kwarg(kwargs, "step") {
                            Some(v) => self.eval_vec3(v)?,
                            None => [1.0, 0.0, 0.0],
                        };
                        if n == 0 {
                            return Err("array needs n >= 1".to_string());
                        }
                        let base = mesh.clone();
                        for i in 1..n {
                            let f = i as f32;
                            mesh.append(
                                &base.translated(step[0] * f, step[1] * f, step[2] * f),
                            );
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
        Ok(Part {
            name: name.to_string(),
            mesh,
            material,
        })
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
