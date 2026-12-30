// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
//! Lexer and parser for the Dynamic LINQ predicates of BPA rules.
//!
//! ```text
//! expr    := coalesce ('?' expr ':' expr)?
//! coalesce:= or ('??' or)*
//! or      := and (('||' | 'or') and)*
//! and     := cmp (('&&' | 'and') cmp)*
//! cmp     := add (('=' | '==' | '!=' | '<>' | '<' | '<=' | '>' | '>=') add)*
//! add     := mul (('+' | '-' | '&') mul)*
//! mul     := unary (('*' | '/' | '%' | 'mod') unary)*
//! unary   := ('!' | 'not' | '-') unary | postfix
//! postfix := primary ('.' NAME ('(' args ')')? | '[' expr ']')*
//! primary := NUMBER | STRING | 'true' | 'false' | 'null' | 'it' | 'outerIt' | 'current'
//!          | 'iif' '(' expr ',' expr ',' expr ')' | NAME ('(' args ')')? | '(' expr ')'
//! args    := (arg (',' arg)*)?        arg := NAME '=>' expr | expr
//! ```
//!
//! String literals use `"` or `'`; a doubled quote stands for one quote and backslashes are
//! kept as written (so regular-expression escapes reach `RegEx.IsMatch` unchanged). Keywords
//! are case-insensitive. Parsing is bounded: the parser tracks the exact height of the tree it
//! builds and refuses one taller than [`MAX_DEPTH`] (every operator, member access, call,
//! index and lambda is a level, at every precedence; parentheses add none), so evaluating or
//! dropping a tree recurses at most that deep; [`MAX_TOKENS`] bounds the input and
//! [`MAX_NEST`] the parser's own recursion.

/// Tallest expression tree accepted.
pub(crate) const MAX_DEPTH: u32 = 256;
/// Deepest nesting of parentheses, arguments and branches (each level costs the parser a dozen
/// stack frames, so it is bounded more tightly than the tree).
pub(crate) const MAX_NEST: u32 = 40;
/// Most tokens in one expression.
pub(crate) const MAX_TOKENS: usize = 20_000;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tok {
    Name(String),
    Num(f64),
    Str(String),
    Op(&'static str),
}

const OPS: &[&str] = &[
    "==", "!=", "<>", "<=", ">=", "&&", "||", "=>", "??", "=", "<", ">", "!", "&", "+", "-", "*",
    "/", "%", "?", ":", "(", ")", "[", "]", ",", ".",
];

pub(crate) fn lex(text: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while let Some(&c) = chars.get(i) {
        if out.len() > MAX_TOKENS {
            return Err(format!("the expression has more than {MAX_TOKENS} tokens"));
        }
        if c.is_whitespace() {
            i += 1;
        } else if c.is_alphabetic() || c == '_' || c == '@' {
            let start = i;
            while chars
                .get(i)
                .is_some_and(|c| c.is_alphanumeric() || *c == '_' || *c == '@')
            {
                i += 1;
            }
            out.push(Tok::Name(
                chars.get(start..i).unwrap_or_default().iter().collect(),
            ));
        } else if c.is_ascii_digit() {
            let start = i;
            while chars.get(i).is_some_and(char::is_ascii_digit) {
                i += 1;
            }
            if chars.get(i) == Some(&'.') && chars.get(i + 1).is_some_and(char::is_ascii_digit) {
                i += 1;
                while chars.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
            }
            let s: String = chars.get(start..i).unwrap_or_default().iter().collect();
            // Type suffixes (`1L`, `2.5m`, `1d`, `1f`, `1u`) do not change the value here.
            if chars.get(i).is_some_and(|c| "LlMmDdFfUu".contains(*c))
                && !chars.get(i + 1).is_some_and(|c| c.is_alphanumeric())
            {
                i += 1;
            }
            let n = s.parse::<f64>().map_err(|_| format!("bad number `{s}`"))?;
            out.push(Tok::Num(n));
        } else if c == '"' || c == '\'' {
            let quote = c;
            i += 1;
            let mut s = String::new();
            loop {
                match chars.get(i) {
                    None => return Err("unterminated string literal".into()),
                    Some(&q) if q == quote => {
                        if chars.get(i + 1) == Some(&quote) {
                            s.push(quote);
                            i += 2;
                        } else {
                            i += 1;
                            break;
                        }
                    }
                    Some(&x) => {
                        s.push(x);
                        i += 1;
                    }
                }
            }
            out.push(Tok::Str(s));
        } else {
            let rest: String = chars
                .get(i..(i + 2).min(chars.len()))
                .unwrap_or_default()
                .iter()
                .collect();
            let Some(op) = OPS.iter().find(|op| rest.starts_with(**op)) else {
                return Err(format!("unexpected character `{c}`"));
            };
            i += op.chars().count();
            out.push(Tok::Op(op));
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Concat,
    Mul,
    Div,
    Mod,
    Coalesce,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnOp {
    Not,
    Neg,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Ex {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    It,
    OuterIt,
    Current,
    /// A bare name: a lambda parameter, a property of `it`, or a type name before `.`.
    Name(String),
    Member(Box<Ex>, String),
    /// `target.name(args)`; `target` is `None` for a call on `it` (or a conversion like
    /// `char(9)`).
    Call(Option<Box<Ex>>, String, Vec<Ex>),
    Index(Box<Ex>, Box<Ex>),
    Unary(UnOp, Box<Ex>),
    Binary(BinOp, Box<Ex>, Box<Ex>),
    Cond(Box<Ex>, Box<Ex>, Box<Ex>),
    /// `x => body`.
    Lambda(String, Box<Ex>),
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    nest: u32,
}

/// A parsed subtree and its height (a leaf is 1).
type Parsed = Result<(Ex, u32), String>;

/// Height of a node whose tallest child is `h` high; refused past [`MAX_DEPTH`], so no tree
/// deeper than that is ever built (evaluating and dropping a tree recurse over its height).
fn up(h: u32) -> Result<u32, String> {
    let h = h.saturating_add(1);
    if h > MAX_DEPTH {
        Err(format!(
            "the expression is nested deeper than {MAX_DEPTH} levels"
        ))
    } else {
        Ok(h)
    }
}

/// Parses a rule expression.
pub(crate) fn parse(text: &str) -> Result<Ex, String> {
    let toks = lex(text)?;
    if toks.is_empty() {
        return Err("the expression is empty".into());
    }
    let mut p = Parser {
        toks,
        pos: 0,
        nest: 0,
    };
    let (e, _) = p.expr()?;
    match p.peek() {
        None => Ok(e),
        Some(t) => Err(format!("unexpected {} after the expression", describe(t))),
    }
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Name(n) => format!("`{n}`"),
        Tok::Num(n) => format!("number {n}"),
        Tok::Str(_) => "string".into(),
        Tok::Op(o) => format!("`{o}`"),
    }
}

fn is_kw(t: &Tok, kw: &str) -> bool {
    matches!(t, Tok::Name(n) if n.eq_ignore_ascii_case(kw))
}

fn coalesce_op(t: &Tok) -> Option<BinOp> {
    matches!(t, Tok::Op("??")).then_some(BinOp::Coalesce)
}

fn or_op(t: &Tok) -> Option<BinOp> {
    (matches!(t, Tok::Op("||")) || is_kw(t, "or")).then_some(BinOp::Or)
}

fn and_op(t: &Tok) -> Option<BinOp> {
    (matches!(t, Tok::Op("&&")) || is_kw(t, "and")).then_some(BinOp::And)
}

fn cmp_op(t: &Tok) -> Option<BinOp> {
    match t {
        Tok::Op("=" | "==") => Some(BinOp::Eq),
        Tok::Op("!=" | "<>") => Some(BinOp::Ne),
        Tok::Op("<") => Some(BinOp::Lt),
        Tok::Op("<=") => Some(BinOp::Le),
        Tok::Op(">") => Some(BinOp::Gt),
        Tok::Op(">=") => Some(BinOp::Ge),
        _ => None,
    }
}

fn add_op(t: &Tok) -> Option<BinOp> {
    match t {
        Tok::Op("+") => Some(BinOp::Add),
        Tok::Op("-") => Some(BinOp::Sub),
        Tok::Op("&") => Some(BinOp::Concat),
        _ => None,
    }
}

fn mul_op(t: &Tok) -> Option<BinOp> {
    match t {
        Tok::Op("*") => Some(BinOp::Mul),
        Tok::Op("/") => Some(BinOp::Div),
        Tok::Op("%") => Some(BinOp::Mod),
        t if is_kw(t, "mod") => Some(BinOp::Mod),
        _ => None,
    }
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn peek_at(&self, k: usize) -> Option<&Tok> {
        self.toks.get(self.pos.saturating_add(k))
    }

    fn is_op(&self, op: &str) -> bool {
        matches!(self.peek(), Some(Tok::Op(o)) if *o == op)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        if self.is_op(op) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        if self.peek().is_some_and(|t| is_kw(t, kw)) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, op: &str) -> Result<(), String> {
        if self.eat_op(op) {
            Ok(())
        } else {
            Err(match self.peek() {
                Some(t) => format!("expected `{op}`, found {}", describe(t)),
                None => format!("expected `{op}` at the end of the expression"),
            })
        }
    }

    fn expr(&mut self) -> Parsed {
        if self.nest >= MAX_NEST {
            return Err(format!(
                "the expression nests deeper than {MAX_NEST} levels"
            ));
        }
        self.nest += 1;
        let r = self.conditional();
        self.nest -= 1;
        r
    }

    fn conditional(&mut self) -> Parsed {
        let (c, hc) = self.coalesce()?;
        if self.eat_op("?") {
            let (a, ha) = self.expr()?;
            self.expect(":")?;
            let (b, hb) = self.expr()?;
            let h = up(hc.max(ha).max(hb))?;
            return Ok((Ex::Cond(Box::new(c), Box::new(a), Box::new(b)), h));
        }
        Ok((c, hc))
    }

    /// A left-associative chain of the operators `op` picks, over operands parsed by `next`.
    fn chain(&mut self, next: fn(&mut Self) -> Parsed, op: fn(&Tok) -> Option<BinOp>) -> Parsed {
        let (mut l, mut h) = next(self)?;
        while let Some(o) = self.peek().and_then(op) {
            self.pos += 1;
            let (r, hr) = next(self)?;
            h = up(h.max(hr))?;
            l = Ex::Binary(o, Box::new(l), Box::new(r));
        }
        Ok((l, h))
    }

    fn coalesce(&mut self) -> Parsed {
        self.chain(Self::or, coalesce_op)
    }

    fn or(&mut self) -> Parsed {
        self.chain(Self::and, or_op)
    }

    fn and(&mut self) -> Parsed {
        self.chain(Self::cmp, and_op)
    }

    fn cmp(&mut self) -> Parsed {
        self.chain(Self::add, cmp_op)
    }

    fn add(&mut self) -> Parsed {
        self.chain(Self::mul, add_op)
    }

    fn mul(&mut self) -> Parsed {
        self.chain(Self::unary, mul_op)
    }

    /// Prefix operators are collected in a loop rather than by recursion, so a long run of
    /// them cannot exhaust the stack before the depth check refuses it.
    fn unary(&mut self) -> Parsed {
        let mut ops = Vec::new();
        loop {
            let op = if self.eat_op("!") || self.eat_kw("not") {
                UnOp::Not
            } else if self.eat_op("-") {
                UnOp::Neg
            } else {
                break;
            };
            ops.push(op);
            if ops.len() >= MAX_DEPTH as usize {
                return Err(format!(
                    "the expression is nested deeper than {MAX_DEPTH} levels"
                ));
            }
        }
        let (mut e, mut h) = self.postfix()?;
        for op in ops.into_iter().rev() {
            h = up(h)?;
            e = Ex::Unary(op, Box::new(e));
        }
        Ok((e, h))
    }

    fn postfix(&mut self) -> Parsed {
        let (mut e, mut h) = self.primary()?;
        loop {
            if self.eat_op(".") {
                let Some(Tok::Name(name)) = self.peek().cloned() else {
                    return Err("expected a member name after `.`".to_string());
                };
                self.pos += 1;
                if self.is_op("(") {
                    let (args, ha) = self.args()?;
                    h = up(h.max(ha))?;
                    e = Ex::Call(Some(Box::new(e)), name, args);
                } else {
                    h = up(h)?;
                    e = Ex::Member(Box::new(e), name);
                }
            } else if self.eat_op("[") {
                let (i, hi) = self.expr()?;
                self.expect("]")?;
                h = up(h.max(hi))?;
                e = Ex::Index(Box::new(e), Box::new(i));
            } else {
                return Ok((e, h));
            }
        }
    }

    /// The arguments of a call and the height of the tallest one (0 when there are none).
    fn args(&mut self) -> Result<(Vec<Ex>, u32), String> {
        self.expect("(")?;
        let mut args = Vec::new();
        let mut h = 0;
        if self.eat_op(")") {
            return Ok((args, h));
        }
        loop {
            let lambda = match (self.peek(), self.peek_at(1)) {
                (Some(Tok::Name(n)), Some(Tok::Op("=>"))) => Some(n.clone()),
                _ => None,
            };
            if let Some(param) = lambda {
                self.pos += 2;
                let (body, hb) = self.expr()?;
                h = h.max(up(hb)?);
                args.push(Ex::Lambda(param, Box::new(body)));
            } else {
                let (a, ha) = self.expr()?;
                h = h.max(ha);
                args.push(a);
            }
            if self.eat_op(")") {
                return Ok((args, h));
            }
            self.expect(",")?;
        }
    }

    fn primary(&mut self) -> Parsed {
        let Some(t) = self.peek().cloned() else {
            return Err("the expression ends too early".into());
        };
        self.pos += 1;
        match t {
            Tok::Num(n) => Ok((Ex::Num(n), 1)),
            Tok::Str(s) => Ok((Ex::Str(s), 1)),
            Tok::Op("(") => {
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::Op(o) => Err(format!("unexpected `{o}`")),
            Tok::Name(n) => {
                let lower = n.to_ascii_lowercase();
                let leaf = match lower.as_str() {
                    "true" => Some(Ex::Bool(true)),
                    "false" => Some(Ex::Bool(false)),
                    "null" => Some(Ex::Null),
                    "it" => Some(Ex::It),
                    "outerit" => Some(Ex::OuterIt),
                    "current" => Some(Ex::Current),
                    "new" => return Err("`new` (object creation) is not supported".into()),
                    _ => None,
                };
                if let Some(leaf) = leaf {
                    return Ok((leaf, 1));
                }
                if self.is_op("(") {
                    let (args, ha) = self.args()?;
                    let h = up(ha)?;
                    if lower == "iif" {
                        let mut it = args.into_iter();
                        return match (it.next(), it.next(), it.next(), it.next()) {
                            (Some(c), Some(a), Some(b), None) => {
                                Ok((Ex::Cond(Box::new(c), Box::new(a), Box::new(b)), h))
                            }
                            _ => Err("iif takes three arguments".into()),
                        };
                    }
                    return Ok((Ex::Call(None, n, args), h));
                }
                Ok((Ex::Name(n), 1))
            }
        }
    }
}
