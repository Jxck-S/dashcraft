// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
//! `Tokenize()`: the DAX tokens of an object's expression, typed the way BPA rules test them
//! (`Type = DIV and Next.Type <> INTEGER_LITERAL`). Built on `pbi_dax`'s lexer; the type names
//! are listed in `RULES.md` (Best Practice Analyzer).

use pbi_dax::TokenKind;

use super::objects::ModelView;

/// Most tokens kept for one object (the rest are dropped with an error).
pub(crate) const MAX_TOKENS: usize = 200_000;

/// One token: its type name and its text as written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DaxToken {
    pub(crate) ty: &'static str,
    pub(crate) text: String,
}

/// Every token type name `Tokenize()` produces, plus the two ambiguous names that compare equal
/// to their resolved forms ([`same_type`]). Bare names written exactly like this in a rule are
/// token-type constants.
pub(crate) const TYPE_NAMES: &[&str] = &[
    "TABLE",
    "VARIABLE",
    "TABLE_OR_VARIABLE",
    "COLUMN",
    "MEASURE",
    "COLUMN_OR_MEASURE",
    "FUNCTION",
    "STRING_LITERAL",
    "INTEGER_LITERAL",
    "REAL_LITERAL",
    "VAR",
    "RETURN",
    "IN",
    "NOT",
    "TRUE",
    "FALSE",
    "ASC",
    "DESC",
    "PLUS",
    "MINUS",
    "MULT",
    "DIV",
    "EXP",
    "CONCAT",
    "EQUALS",
    "STRICT_EQUALS",
    "NOT_EQUALS",
    "LESS_THAN",
    "LESS_THAN_OR_EQUAL",
    "GREATER_THAN",
    "GREATER_THAN_OR_EQUAL",
    "AND",
    "OR",
    "OPEN_PARENS",
    "CLOSE_PARENS",
    "OPEN_CURLY",
    "CLOSE_CURLY",
    "COMMA",
    "DOT",
    "OTHER",
];

/// Keywords that are their own token type when not called like a function.
const KEYWORDS: &[&str] = &["VAR", "RETURN", "IN", "NOT", "TRUE", "FALSE", "ASC", "DESC"];

pub(crate) fn is_type_name(name: &str) -> bool {
    TYPE_NAMES.contains(&name)
}

/// Whether two token type names match: equal (ignoring case), or an ambiguous name
/// (`COLUMN_OR_MEASURE`, `TABLE_OR_VARIABLE`) against one of its resolved forms.
pub(crate) fn same_type(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || type_aliases(a).iter().any(|x| x.eq_ignore_ascii_case(b))
}

/// The other names [`same_type`] matches `name` with, besides `name` itself.
pub(crate) fn type_aliases(name: &str) -> &'static [&'static str] {
    let is = |x: &str| name.eq_ignore_ascii_case(x);
    if is("COLUMN_OR_MEASURE") {
        &["COLUMN", "MEASURE"]
    } else if is("COLUMN") || is("MEASURE") {
        &["COLUMN_OR_MEASURE"]
    } else if is("TABLE_OR_VARIABLE") {
        &["TABLE", "VARIABLE"]
    } else if is("TABLE") || is("VARIABLE") {
        &["TABLE_OR_VARIABLE"]
    } else {
        &[]
    }
}

/// The token type of an operator or punctuation token.
fn op_type(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::Plus => "PLUS",
        TokenKind::Minus => "MINUS",
        TokenKind::Star => "MULT",
        TokenKind::Slash => "DIV",
        TokenKind::Caret => "EXP",
        TokenKind::Amp => "CONCAT",
        TokenKind::Eq => "EQUALS",
        TokenKind::EqEq => "STRICT_EQUALS",
        TokenKind::Neq => "NOT_EQUALS",
        TokenKind::Lt => "LESS_THAN",
        TokenKind::Le => "LESS_THAN_OR_EQUAL",
        TokenKind::Gt => "GREATER_THAN",
        TokenKind::Ge => "GREATER_THAN_OR_EQUAL",
        TokenKind::AmpAmp => "AND",
        TokenKind::PipePipe => "OR",
        TokenKind::Dot => "DOT",
        TokenKind::LParen => "OPEN_PARENS",
        TokenKind::RParen => "CLOSE_PARENS",
        TokenKind::LBrace => "OPEN_CURLY",
        TokenKind::RBrace => "CLOSE_CURLY",
        TokenKind::Comma => "COMMA",
        _ => "OTHER",
    }
}

/// The tokens of `text`, a DAX expression whose home table is `home`.
pub(crate) fn tokenize(
    view: &ModelView<'_>,
    text: &str,
    home: Option<&str>,
) -> Result<Vec<DaxToken>, String> {
    let toks: Vec<pbi_dax::Token> = pbi_dax::tokenize(text)
        .into_iter()
        .filter(|t| !t.is_trivia())
        .collect();
    if toks.len() > MAX_TOKENS {
        return Err(format!(
            "the expression has more than {MAX_TOKENS} DAX tokens"
        ));
    }
    // Variables declared anywhere in the expression (`VAR name = …`).
    let mut vars: Vec<String> = Vec::new();
    for w in toks.windows(2) {
        if let [a, b] = w
            && a.kind == TokenKind::Ident
            && b.kind == TokenKind::Ident
            && a.text(text).eq_ignore_ascii_case("VAR")
        {
            vars.push(b.text(text).to_lowercase());
        }
    }
    let is_table = |name: &str| view.table_index(name).is_some();
    let mut out = Vec::with_capacity(toks.len());
    for (i, t) in toks.iter().enumerate() {
        let prev = i.checked_sub(1).and_then(|p| toks.get(p));
        let next = toks.get(i.saturating_add(1)).map(|n| n.kind);
        let ty: &'static str = match t.kind {
            TokenKind::Ident => {
                let n = t.text(text);
                let upper = n.to_ascii_uppercase();
                if next == Some(TokenKind::LParen) {
                    "FUNCTION"
                } else if let Some(k) = KEYWORDS.iter().find(|k| **k == upper) {
                    k
                } else if vars.contains(&n.to_lowercase()) {
                    "VARIABLE"
                } else if is_table(n) {
                    "TABLE"
                } else {
                    "TABLE_OR_VARIABLE"
                }
            }
            TokenKind::QuotedIdent => "TABLE",
            TokenKind::BracketIdent => {
                let qualified = prev.is_some_and(|p| match p.kind {
                    TokenKind::QuotedIdent | TokenKind::Dot => true,
                    TokenKind::Ident => !KEYWORDS
                        .iter()
                        .any(|k| p.text(text).eq_ignore_ascii_case(k)),
                    _ => false,
                });
                let n = t.value(text);
                if qualified {
                    "COLUMN"
                } else if view.measure_obj(&n).is_some() {
                    "MEASURE"
                } else if home.is_some_and(|h| view.column_obj(h, &n).is_some()) {
                    "COLUMN"
                } else {
                    "COLUMN_OR_MEASURE"
                }
            }
            TokenKind::String => "STRING_LITERAL",
            TokenKind::Number => {
                if t.text(text).contains(['.', 'e', 'E']) {
                    "REAL_LITERAL"
                } else {
                    "INTEGER_LITERAL"
                }
            }
            other => op_type(other),
        };
        out.push(DaxToken {
            ty,
            text: t.text(text).to_owned(),
        });
    }
    Ok(out)
}
