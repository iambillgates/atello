//! Recursive descent with one-based character locations. Byte ranges are
//! kept separately so the cache can compare the exact source of each statement.
use super::*;
use std::ops::Range;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) struct Pos {
    pub line: usize,
    pub column: usize,
}
#[derive(Clone, Debug)]
pub(super) struct Value {
    pub at: Pos,
    pub keyword: Option<Pos>,
    pub kind: Expr,
    depth: usize,
}
#[derive(Clone, Debug)]
pub(super) enum Expr {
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
    Pipeline(Vec<Value>),
    BinOp(char, Box<Value>, Box<Value>),
    Neg(Box<Value>),
}
pub(super) struct Stmt {
    pub name: String,
    pub at: Pos,
    pub rhs: Value,
    pub source: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Str(String),
    Symbol(char),
    Bad(String),
    Newline,
    Eof,
}
struct Token {
    tok: Tok,
    at: Pos,
    start: usize,
    end: usize,
}

fn lex(src: &str) -> Vec<Token> {
    let chars: Vec<char> = src.chars().collect();
    let mut tokens = vec![];
    let mut pos = Pos { line: 1, column: 1 };
    let (mut i, mut offset) = (0, 0);
    while i < chars.len() {
        let start = i;
        let at = pos;
        let c = chars[i];
        i += 1;
        let tok = match c {
            ' ' | '\t' | '\r' => None,
            '#' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
                None
            }
            '\n' => Some(Tok::Newline),
            '=' | '|' | '(' | ')' | '[' | ']' | ',' | '+' | '-' | '*' | '/' => Some(Tok::Symbol(c)),
            '"' => {
                let mut s = String::new();
                while i < chars.len() && chars[i] != '"' {
                    let ch = chars[i];
                    i += 1;
                    if ch == '\\' && i < chars.len() {
                        match chars[i] {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            '"' | '\\' => s.push(chars[i]),
                            other => {
                                s.push('\\');
                                s.push(other);
                            }
                        }
                        i += 1;
                    } else {
                        s.push(ch);
                    }
                }
                if i == chars.len() {
                    Some(Tok::Bad("unterminated string".into()))
                } else {
                    i += 1;
                    Some(Tok::Str(s))
                }
            }
            _ if c.is_ascii_digit() || c == '.' => {
                let mut dot = c == '.';
                while i < chars.len() {
                    match chars[i] {
                        '0'..='9' => i += 1,
                        '.' if !dot => {
                            dot = true;
                            i += 1;
                        }
                        'e' | 'E' if matches!(chars.get(i + 1), Some('0'..='9' | '+' | '-')) => {
                            i += 2;
                            while i < chars.len() && chars[i].is_ascii_digit() {
                                i += 1;
                            }
                            break;
                        }
                        _ => break,
                    }
                }
                let text: String = chars[start..i].iter().collect();
                Some(
                    text.parse()
                        .map(Tok::Num)
                        .unwrap_or_else(|_| Tok::Bad(format!("bad number '{text}'"))),
                )
            }
            _ if c.is_ascii_alphabetic() || c == '_' => {
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                Some(Tok::Ident(chars[start..i].iter().collect()))
            }
            _ => Some(Tok::Bad(format!("unexpected character '{c}'"))),
        };
        let begin = offset;
        for ch in &chars[start..i] {
            offset += ch.len_utf8();
            if *ch == '\n' {
                pos.line += 1;
                pos.column = 1;
            } else {
                pos.column += 1;
            }
        }
        if let Some(tok) = tok {
            tokens.push(Token {
                tok,
                at,
                start: begin,
                end: offset,
            });
        }
    }
    tokens.push(Token {
        tok: Tok::Eof,
        at: pos,
        start: offset,
        end: offset,
    });
    tokens
}

struct Parser {
    tokens: Vec<Token>,
    index: usize,
    nesting: usize,
}
type Parsed<T> = Result<T, Diagnostic>;
const MAX_DEPTH: usize = 64;
fn depth_error(at: Pos) -> Diagnostic {
    Diagnostic::error(
        at,
        "depth_limit",
        "expression",
        format!("expression exceeds {MAX_DEPTH} levels"),
    )
    .suggest("split the expression into assignments")
}
impl Value {
    fn new(at: Pos, kind: Expr) -> Parsed<Self> {
        // Bound the depth of left-associative chains as well as nested syntax.
        // This protects recursive visits, cloning and destruction on malformed input.
        let depth = 1 + match &kind {
            Expr::BinOp(_, a, b) => a.depth.max(b.depth),
            Expr::Neg(a) => a.depth,
            Expr::Call { args, kwargs, .. } => args
                .iter()
                .chain(kwargs.iter().map(|(_, v)| v))
                .map(|x| x.depth)
                .max()
                .unwrap_or(0),
            Expr::Tuple(items) | Expr::List(items) | Expr::Pipeline(items) => {
                items.iter().map(|x| x.depth).max().unwrap_or(0)
            }
            _ => 0,
        };
        if depth > MAX_DEPTH {
            return Err(depth_error(at));
        }
        Ok(Self {
            kind,
            depth,
            at,
            keyword: None,
        })
    }
}

pub(super) fn parse(src: &str, errors: &mut Vec<Diagnostic>) -> Vec<Stmt> {
    let mut p = Parser {
        tokens: lex(src),
        index: 0,
        nesting: 0,
    };
    let mut stmts = vec![];
    loop {
        p.lines();
        if p.peek() == &Tok::Eof {
            break;
        }
        let start = p.index;
        match p.statement() {
            Ok(stmt) => stmts.push(stmt),
            Err(e) => {
                errors.push(e);
                // Recover on the next physical line, including an assignment
                // accidentally consumed as a keyword of an unclosed call.
                let end = p.index;
                p.index = start + 1;
                while p.peek() != &Tok::Eof {
                    if p.tokens[p.index - 1].tok == Tok::Newline
                        && (p.index >= end || (matches!(p.peek(), Tok::Ident(_)) && p.next_is('=')))
                    {
                        break;
                    }
                    p.index += 1;
                }
                p.nesting = 0;
            }
        }
    }
    stmts
}
impl Parser {
    fn token(&self) -> &Token {
        &self.tokens[self.index]
    }
    fn peek(&self) -> &Tok {
        &self.token().tok
    }
    fn at(&self) -> Pos {
        self.token().at
    }
    fn next_is(&self, c: char) -> bool {
        self.tokens
            .get(self.index + 1)
            .is_some_and(|t| t.tok == Tok::Symbol(c))
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek() == &Tok::Symbol(c) {
            self.index += 1;
            true
        } else {
            false
        }
    }
    fn lines(&mut self) {
        while self.peek() == &Tok::Newline {
            self.index += 1;
        }
    }
    fn expected(&self, what: &str) -> Diagnostic {
        let name = match self.peek() {
            Tok::Str(s) | Tok::Ident(s) | Tok::Bad(s) => s.clone(),
            Tok::Symbol(c) => c.to_string(),
            Tok::Num(n) => n.to_string(),
            Tok::Eof => "end of input".into(),
            Tok::Newline => "end of line".into(),
        };
        let msg = match self.peek() {
            Tok::Bad(s) => s.clone(),
            _ => format!("expected {what}, found {name}"),
        };
        Diagnostic::error(self.at(), "syntax", &name, msg)
    }
    fn expect(&mut self, c: char) -> Parsed<()> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(self.expected(&format!("'{c}'")))
        }
    }
    fn statement(&mut self) -> Parsed<Stmt> {
        let at = self.at();
        let start = self.token().start;
        let Tok::Ident(name) = self.peek().clone() else {
            return Err(self.expected("assignment name"));
        };
        self.index += 1;
        self.expect('=')?;
        let rhs = self.pipeline()?;
        if !matches!(self.peek(), Tok::Newline | Tok::Eof) {
            return Err(self.expected("end of statement"));
        }
        let end = self.tokens[self.index - 1].end;
        Ok(Stmt {
            name,
            at,
            rhs,
            source: start..end,
        })
    }
    fn pipeline(&mut self) -> Parsed<Value> {
        let first = self.expression(0)?;
        if !self.eat('|') {
            return Ok(first);
        }
        let at = first.at;
        let mut stages = vec![first];
        loop {
            self.lines();
            stages.push(self.expression(0)?);
            if !self.eat('|') {
                break;
            }
        }
        Value::new(at, Expr::Pipeline(stages))
    }
    fn expression(&mut self, min: u8) -> Parsed<Value> {
        let mut lhs = self.factor()?;
        while let Tok::Symbol(op) = *self.peek() {
            let prec = match op {
                '+' | '-' => 1,
                '*' | '/' => 2,
                _ => break,
            };
            if prec < min {
                break;
            }
            let at = self.at();
            self.index += 1;
            let rhs = self.expression(prec + 1)?;
            lhs = Value::new(at, Expr::BinOp(op, Box::new(lhs), Box::new(rhs)))?;
        }
        Ok(lhs)
    }
    fn factor(&mut self) -> Parsed<Value> {
        let at = self.at();
        if self.nesting >= MAX_DEPTH {
            return Err(depth_error(at));
        }
        self.nesting += 1;
        let tok = self.peek().clone();
        if !matches!(
            tok,
            Tok::Num(_) | Tok::Str(_) | Tok::Ident(_) | Tok::Symbol('+' | '-' | '(' | '[')
        ) {
            return Err(self.expected("expression"));
        }
        self.index += 1;
        let value = match tok {
            Tok::Num(x) => Value::new(at, Expr::Num(x)),
            Tok::Str(s) => Value::new(at, Expr::Str(s)),
            Tok::Ident(name) if self.eat('(') => self.call(at, name),
            Tok::Ident(name) => Value::new(at, Expr::Ident(name)),
            Tok::Symbol('-') => Value::new(at, Expr::Neg(Box::new(self.factor()?))),
            Tok::Symbol('+') => self.factor(),
            Tok::Symbol('(') => self.collection(at, true),
            Tok::Symbol('[') => self.collection(at, false),
            _ => unreachable!(),
        };
        self.nesting -= 1;
        value
    }
    fn collection(&mut self, at: Pos, tuple: bool) -> Parsed<Value> {
        let close = if tuple { ')' } else { ']' };
        let mut items = vec![];
        let mut comma = false;
        self.lines();
        while !self.eat(close) {
            items.push(self.expression(0)?);
            self.lines();
            if self.eat(close) {
                break;
            }
            self.expect(',')?;
            comma = true;
            self.lines();
        }
        if tuple && items.len() == 1 && !comma {
            return Ok(items.remove(0));
        }
        Value::new(
            at,
            if tuple {
                Expr::Tuple(items)
            } else {
                Expr::List(items)
            },
        )
    }
    fn call(&mut self, at: Pos, name: String) -> Parsed<Value> {
        let mut args = vec![];
        let mut kwargs = vec![];
        self.lines();
        while !self.eat(')') {
            if let (Tok::Ident(key), true) = (self.peek().clone(), self.next_is('=')) {
                let key_pos = self.at();
                self.index += 2;
                let mut v = self.expression(0)?;
                v.keyword = Some(key_pos);
                kwargs.push((key, v));
            } else {
                args.push(self.pipeline()?);
            }
            self.lines();
            if self.eat(')') {
                break;
            }
            if !self.eat(',') {
                return Err(self.expected(&format!("',' or ')' in call '{name}'")));
            }
            self.lines();
        }
        Value::new(at, Expr::Call { name, args, kwargs })
    }
}
