// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
//! Interpreter for Best Practice Analyzer rule expressions over a [`ModelView`].
//!
//! Every failure (an unknown property, a type mismatch, a null dereference, an unsupported
//! method or regular expression, a budget or size limit) is an `Err` with a reason: the rule is
//! then reported as not evaluated for that object, never as "no violation".
//!
//! Evaluation is bounded per object and per rule in steps ([`OBJECT_BUDGET`], [`RULE_BUDGET`]:
//! expression nodes, regular-expression matching and compiling, elements walked by collection
//! methods, and text read by string methods all count) and in bytes materialized
//! ([`OBJECT_BYTES`], [`RULE_BYTES`]: every intermediate string and collection, and every copy
//! of one, counts), in recursion depth ([`MAX_EVAL_DEPTH`]), and per value: no operation builds
//! a string over [`MAX_STRING_BYTES`] or splits one into more than [`MAX_LIST_ITEMS`] elements.
//! Every step also checks the cancellation flag of the analysis.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use pbi_dax::ExprKind;
use pbi_model::DataType;
use serde_json::{Map, Value};

use super::linq::{self, BinOp, Ex, UnOp};
use super::objects::{
    ColumnKind, ModelView, Obj, Scope, bracket, calculated_table_expression, column_kind,
    is_calculated_table, is_row_number, is_structured, json_string, list, named, quote_table,
    str_of,
};
use super::regex::Regex;
use super::tokens::{self, DaxToken};
use super::{Analysis, Finding, Rule, RuleOutcome, RuleStatus, severity_name};

/// Evaluation steps allowed for one object.
#[cfg(not(test))]
const OBJECT_BUDGET: u64 = 5_000_000;
/// Evaluation steps allowed for one rule over all its objects.
#[cfg(not(test))]
const RULE_BUDGET: u64 = 100_000_000;
// Smaller budgets keep the runaway-rule test fast.
#[cfg(test)]
const OBJECT_BUDGET: u64 = 300_000;
#[cfg(test)]
const RULE_BUDGET: u64 = 3_000_000;
/// Bytes of text a string method reads per evaluation step.
const SCAN_BYTES_PER_STEP: u64 = 8;
/// The reason given for the objects not evaluated once the analysis is cancelled.
pub(crate) const CANCELLED: &str = "the analysis was cancelled";
/// Compiled regular expressions kept between evaluations, and the bytes they may hold (each
/// pattern and its compiled form); the cache is emptied beyond either.
const MAX_CACHED_REGEXES: usize = 4096;
const MAX_CACHED_REGEX_BYTES: usize = 32 << 20;
/// Deepest evaluation recursion; a parsed expression is never taller (see [`linq::MAX_DEPTH`]),
/// so this only stops trees built some other way.
const MAX_EVAL_DEPTH: u32 = linq::MAX_DEPTH;
/// Longest string an operation may build (`+`, `&`, `Replace`, `String.Concat`). Model text
/// longer than this is still read, and operations that do not lengthen it still apply.
pub(crate) const MAX_STRING_BYTES: usize = 1 << 20;
/// Most elements `Split` or `ToCharArray` may produce.
pub(crate) const MAX_LIST_ITEMS: usize = 1 << 18;
/// Bytes of strings and collection elements the evaluation of one object may materialize
/// (every intermediate value and copy counts), and the same over all objects of one rule.
#[cfg(not(test))]
const OBJECT_BYTES: u64 = 256 << 20;
#[cfg(not(test))]
const RULE_BYTES: u64 = 16 << 30;
#[cfg(test)]
const OBJECT_BYTES: u64 = 16 << 20;
#[cfg(test)]
const RULE_BYTES: u64 = 256 << 20;
/// Bytes counted for each element of a collection, besides its text.
const ITEM_BYTES: u64 = std::mem::size_of::<V>() as u64;

type R<T> = Result<T, String>;

/// `DependsOn` entries: each referenced object, and whether each reference is fully qualified.
type DepList = Rc<Vec<(Obj, Vec<bool>)>>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum V {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    /// A TOM enumeration value (compared case-insensitively with strings and other enums).
    Enum(String),
    Obj(Obj),
    List(Vec<V>),
    /// `ReferencedBy` (true) or `DependsOn` (false) of an object, before it is enumerated.
    Refs(Obj, bool),
    /// One `DependsOn` entry: the referenced object (`Key`) and whether each of its references
    /// is fully qualified (`Value`).
    Dep(Obj, Vec<bool>),
    /// One reference of a `DependsOn` entry (`FullyQualified`).
    Reference(bool),
    /// `InPerspective` of an object, indexed by perspective name.
    InPerspective(Obj),
    /// `TranslatedNames` / `TranslatedDescriptions` / `TranslatedDisplayFolders` of an object:
    /// indexed by culture (object or name), enumerated over the model's cultures. Holds the TMSL
    /// key of the translated property.
    Translations(Obj, &'static str),
    /// One token of a `Tokenize()` list: the list and the token's position in it.
    Token(Rc<Vec<DaxToken>>, usize),
}

impl V {
    fn kind(&self) -> &'static str {
        match self {
            V::Null => "null",
            V::Bool(_) => "a boolean",
            V::Num(_) => "a number",
            V::Str(_) => "a string",
            V::Enum(_) => "an enumeration value",
            V::Obj(_) => "an object",
            V::List(_) | V::Refs(..) => "a collection",
            V::Dep(..) => "a dependency entry",
            V::Reference(_) => "a reference",
            V::InPerspective(_) => "a perspective indexer",
            V::Translations(..) => "a translation indexer",
            V::Token(..) => "a DAX token",
        }
    }

    /// Bytes this value holds besides its own slot: text, and the elements of collections
    /// (nested ones included). Walked without recursion.
    fn heap_bytes(&self) -> u64 {
        fn flat(v: &V) -> u64 {
            match v {
                V::Str(s) | V::Enum(s) => s.len() as u64,
                V::Dep(_, refs) => refs.len() as u64,
                _ => 0,
            }
        }
        if !matches!(self, V::List(_)) {
            return flat(self);
        }
        let mut total = 0u64;
        let mut lists = vec![self];
        while let Some(v) = lists.pop() {
            let V::List(l) = v else {
                continue;
            };
            total = total.saturating_add((l.len() as u64).saturating_mul(ITEM_BYTES));
            for x in l {
                if matches!(x, V::List(_)) {
                    lists.push(x);
                } else {
                    total = total.saturating_add(flat(x));
                }
            }
        }
        total
    }
}

/// Enumeration type names usable as `Type.Member` literals.
const ENUM_TYPES: &[&str] = &[
    "DataType",
    "AggregateFunction",
    "CrossFilteringBehavior",
    "RelationshipEndCardinality",
    "ColumnType",
    "PartitionSourceType",
    "ModeType",
    "SecurityFilteringBehavior",
    "ObjectType",
    "StringComparison",
    "RegexOptions",
    "EncodingHintType",
    "ModelPermission",
    "MetadataPermission",
    "DateTimeRelationshipBehavior",
    "ExpressionKind",
    "Alignment",
    "ObjectState",
    "DataViewType",
    "HierarchyHideMembersType",
    "RefreshPolicyType",
    "RelationshipType",
    "PowerBIDataSourceVersion",
    "DataSourceType",
];

fn is_enum_type(n: &str) -> bool {
    ENUM_TYPES.iter().any(|t| t.eq_ignore_ascii_case(n))
}

/// `camelCase` → `PascalCase` (TMSL enum spelling → TOM enum spelling).
fn pascal(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn enum_v(s: &str) -> V {
    V::Enum(pascal(s))
}

/// TMSL properties whose string values are TOM enum members.
const ENUM_PROPERTIES: &[&str] = &[
    "dataType",
    "summarizeBy",
    "crossFilteringBehavior",
    "fromCardinality",
    "toCardinality",
    "securityFilteringBehavior",
    "joinOnDateBehavior",
    "mode",
    "defaultMode",
    "type",
    "kind",
    "modelPermission",
    "metadataPermission",
    "encodingHint",
    "alignment",
    "state",
    "dataView",
    "defaultDataView",
    "hideMembers",
    "defaultPowerBIDataSourceVersion",
    "valueFilterBehavior",
    "dataSourceVariablesOverrideBehavior",
    "directLakeBehavior",
    "policyType",
];

/// A JSON property value as a rule value. The string values of enum properties (TMSL enum
/// values such as `bothDirections` or `powerBI_V3`) become enum values.
fn json_v(v: &Value, name: &str) -> R<V> {
    Ok(match v {
        Value::Null => V::Null,
        Value::Bool(b) => V::Bool(*b),
        Value::Number(n) => V::Num(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => {
            let enum_property =
                is_enum_type(name) || ENUM_PROPERTIES.iter().any(|p| p.eq_ignore_ascii_case(name));
            if enum_property {
                enum_v(s)
            } else {
                V::Str(s.clone())
            }
        }
        // TMSL splits long text into an array of lines; other arrays are collections rules
        // cannot read through a generic property.
        Value::Array(a) if a.iter().all(Value::is_string) => {
            V::Str(json_string(Some(v)).unwrap_or_default())
        }
        Value::Array(_) => {
            return Err(format!(
                "property {name} is a collection the analyzer does not expose to rules"
            ));
        }
        Value::Object(_) => {
            return Err(format!(
                "property {name} is a structure, which rules cannot read"
            ));
        }
    })
}

/// Looks `name` up among the object's TMSL properties (case-insensitive), then in the TOM
/// defaults of properties TMSL leaves out.
fn fallback(o: Option<&Map<String, Value>>, name: &str) -> R<V> {
    if let Some((k, v)) = o.and_then(|o| o.iter().find(|(k, _)| k.eq_ignore_ascii_case(name))) {
        return json_v(v, k);
    }
    let d = match name.to_ascii_lowercase().as_str() {
        "iskey"
        | "isunique"
        | "isdefaultlabel"
        | "isdefaultimage"
        | "keepuniquerows"
        | "isprivate"
        | "isdatatypeinferred"
        | "excludefrommodelrefresh"
        | "relyonreferentialintegrity"
        | "discourageimplicitmeasures"
        | "isnameinferred"
        | "issimplelevel" => V::Bool(false),
        "isavailableinmdx" | "isnullable" => V::Bool(true),
        "encodinghint" => V::Enum("Default".into()),
        "securityfilteringbehavior" => V::Enum("OneDirection".into()),
        "joinondatebehavior" => V::Enum("DateAndTime".into()),
        "defaultpowerbidatasourceversion" => V::Enum("PowerBI_V1".into()),
        "alternateof" | "kpi" | "refreshpolicy" | "detailrowsdefinition" => V::Null,
        "datacategory" | "lineagetag" | "sourcelineagetag" | "description" | "displayfolder"
        | "sourceexpression" | "formatstring" | "connectionstring" | "provider" => {
            V::Str(String::new())
        }
        _ => return Err(format!("property {name} is not supported by the analyzer")),
    };
    Ok(d)
}

fn json_annotation(v: Option<&Value>, name: &str) -> Option<String> {
    v?.get("annotations")?.as_array()?.iter().find_map(|a| {
        (a.get("name")?.as_str()? == name).then(|| match a.get("value") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(_)) => json_string(a.get("value")).unwrap_or_default(),
            Some(other) => other.to_string(),
            None => String::new(),
        })
    })
}

fn nested_expr(v: Option<&Value>, key: &str) -> V {
    V::Str(
        json_string(v.and_then(|o| o.get(key)).and_then(|d| d.get("expression")))
            .unwrap_or_default(),
    )
}

fn json_text(v: Option<&Value>, key: &str) -> V {
    V::Str(json_string(v.and_then(|o| o.get(key))).unwrap_or_default())
}

fn json_bool(v: Option<&Value>, key: &str, default: bool) -> bool {
    v.and_then(|o| o.get(key))
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

/// A TMSL enum property as a TOM enum value, `default` when absent.
fn json_enum(v: Option<&Value>, key: &str, default: &str) -> V {
    enum_v(
        v.and_then(|o| o.get(key))
            .and_then(Value::as_str)
            .unwrap_or(default),
    )
}

/// `Variant` for a top-level `IF` or `SWITCH` whose results have different known types (the
/// engine types such a measure as a variant); `None` otherwise.
fn mixed_branches(model: &pbi_model::Model, table: Option<&str>, x: &str) -> Option<DataType> {
    let expr = pbi_dax::parse_expression(x).ok()?;
    let ExprKind::Call { name, args, .. } = &expr.kind else {
        return None;
    };
    let results: Vec<&pbi_dax::Expr> = if name.eq_ignore_ascii_case("IF") {
        args.iter().skip(1).collect()
    } else if name.eq_ignore_ascii_case("SWITCH") {
        let mut r: Vec<&pbi_dax::Expr> = args.iter().skip(2).step_by(2).collect();
        if args.len() > 2 && args.len() % 2 == 0 {
            r.extend(args.last());
        }
        r
    } else {
        return None;
    };
    let mut types = Vec::new();
    for e in results {
        let blank = matches!(
            &e.kind,
            ExprKind::Call { name, args, .. } if args.is_empty() && name.eq_ignore_ascii_case("BLANK")
        );
        if blank {
            continue;
        }
        let source = x.get(e.span.start..e.span.end)?;
        types.push(pbi_dax::static_scalar_type(model, table, source)?);
    }
    let first = types.first()?;
    types
        .iter()
        .any(|t| t != first)
        .then_some(DataType::Variant)
}

fn json_fallback(v: Option<&Value>, name: &str) -> R<V> {
    fallback(v.and_then(Value::as_object), name)
}

struct Env {
    it: V,
    outer: Option<V>,
    current: V,
    /// Lambda parameters in scope, innermost first; shared, so entering a lambda copies none.
    params: Option<Rc<Param>>,
}

struct Param {
    name: String,
    value: V,
    next: Option<Rc<Param>>,
}

impl Env {
    /// The value of the innermost lambda parameter called `name`.
    fn param(&self, name: &str) -> Option<&V> {
        let mut p = self.params.as_deref();
        while let Some(x) = p {
            if x.name == name {
                return Some(&x.value);
            }
            p = x.next.as_deref();
        }
        None
    }
}

pub(crate) struct Interp<'a, 'm> {
    view: &'a ModelView<'m>,
    steps: u64,
    /// Steps allowed for the current object: [`OBJECT_BUDGET`], or less when the rule's
    /// [`RULE_BUDGET`] is nearly spent.
    limit: u64,
    /// Current evaluation recursion depth.
    depth: u32,
    /// Bytes materialized for the current object (see [`OBJECT_BYTES`]).
    bytes: u64,
    /// Set (by another thread) to stop the analysis.
    cancel: Option<Arc<AtomicBool>>,
    regexes: HashMap<(String, bool), Option<Rc<Regex>>>,
    /// Bytes held by `regexes` (see [`MAX_CACHED_REGEX_BYTES`]).
    regex_bytes: usize,
    /// `DependsOn` entries per object, from the DAX parser.
    deps: HashMap<Obj, DepList>,
    /// `Tokenize()` lists per object.
    tokens: HashMap<Obj, Rc<Vec<DaxToken>>>,
    /// `DataType` of measures, inferred once each.
    measure_types: HashMap<Obj, R<V>>,
}

impl<'a, 'm> Interp<'a, 'm> {
    pub(crate) fn new(view: &'a ModelView<'m>) -> Self {
        Interp {
            view,
            steps: 0,
            limit: OBJECT_BUDGET,
            depth: 0,
            bytes: 0,
            cancel: None,
            regexes: HashMap::new(),
            regex_bytes: 0,
            deps: HashMap::new(),
            tokens: HashMap::new(),
            measure_types: HashMap::new(),
        }
    }

    /// Stops every evaluation (with [`CANCELLED`]) once `cancel` is set.
    pub(crate) fn with_cancel(mut self, cancel: Option<Arc<AtomicBool>>) -> Self {
        self.cancel = cancel;
        self
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// Bytes the compiled-regex cache holds.
    #[cfg(test)]
    pub(crate) fn regex_cache_bytes(&self) -> usize {
        self.regex_bytes
    }

    /// Evaluates `ex` with `o` as `it`.
    #[cfg(test)]
    pub(crate) fn eval_on(&mut self, ex: &Ex, o: Obj) -> R<V> {
        self.eval_within(ex, o, OBJECT_BUDGET)
    }

    /// Evaluates `ex` with `o` as `it`, within `limit` steps (at most [`OBJECT_BUDGET`]).
    fn eval_within(&mut self, ex: &Ex, o: Obj, limit: u64) -> R<V> {
        self.steps = 0;
        self.limit = limit.min(OBJECT_BUDGET);
        self.depth = 0;
        self.bytes = 0;
        let env = Env {
            it: V::Obj(o),
            outer: None,
            current: V::Obj(o),
            params: None,
        };
        self.eval(ex, &env)
    }

    /// Counts `n` steps against the limit, and stops when the analysis is cancelled.
    fn spend(&mut self, n: u64) -> R<()> {
        self.steps = self.steps.saturating_add(n);
        if self.steps > self.limit {
            Err("the evaluation needs more steps than allowed".into())
        } else if self.cancelled() {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }

    fn tick(&mut self) -> R<()> {
        self.spend(1)
    }

    /// Counts reading `bytes` of text (see [`SCAN_BYTES_PER_STEP`]).
    fn scan(&mut self, bytes: usize) -> R<()> {
        self.spend(bytes as u64 / SCAN_BYTES_PER_STEP)
    }

    /// Counts walking `n` elements of a collection, one step each.
    fn walk(&mut self, n: usize) -> R<()> {
        self.spend(n as u64)
    }

    /// Counts `n` materialized bytes against [`OBJECT_BYTES`].
    fn charge(&mut self, n: u64) -> R<()> {
        self.bytes = self.bytes.saturating_add(n);
        if self.bytes > OBJECT_BYTES {
            Err(format!(
                "the evaluation materializes more than the {} MiB limit",
                OBJECT_BYTES >> 20
            ))
        } else {
            Ok(())
        }
    }

    /// Evaluates one node: bounded in recursion depth, and its result counted in bytes.
    fn eval(&mut self, ex: &Ex, env: &Env) -> R<V> {
        if self.depth >= MAX_EVAL_DEPTH {
            return Err(format!(
                "the expression is nested deeper than {MAX_EVAL_DEPTH} levels"
            ));
        }
        self.depth += 1;
        let r = self.eval_node(ex, env);
        self.depth -= 1;
        let v = r?;
        self.charge(v.heap_bytes())?;
        Ok(v)
    }

    fn eval_node(&mut self, ex: &Ex, env: &Env) -> R<V> {
        self.tick()?;
        match ex {
            Ex::Null => Ok(V::Null),
            Ex::Bool(b) => Ok(V::Bool(*b)),
            Ex::Num(n) => Ok(V::Num(*n)),
            Ex::Str(s) => Ok(V::Str(s.clone())),
            Ex::It => Ok(env.it.clone()),
            Ex::OuterIt => env
                .outer
                .clone()
                .ok_or_else(|| "outerIt is used outside a lambda".into()),
            Ex::Current => Ok(env.current.clone()),
            Ex::Lambda(..) => Err("a lambda is only allowed as a method argument".into()),
            Ex::Name(n) => {
                if let Some(v) = env.param(n) {
                    return Ok(v.clone());
                }
                // `DIV`, `INTEGER_LITERAL`, ...: DAX token types, compared with a token's `Type`.
                if tokens::is_type_name(n) {
                    return Ok(V::Enum(n.clone()));
                }
                self.member(&env.it, n)
            }
            Ex::Member(base, m) => {
                if let Ex::Name(t) = base.as_ref()
                    && is_enum_type(t)
                    && env.param(t).is_none()
                {
                    return Ok(V::Enum(m.clone()));
                }
                let b = self.eval(base, env)?;
                self.member(&b, m)
            }
            Ex::Index(base, i) => {
                let b = self.eval(base, env)?;
                let i = self.eval(i, env)?;
                self.index(&b, &i)
            }
            Ex::Call(target, name, args) => self.call(target.as_deref(), name, args, env),
            Ex::Unary(op, e) => {
                let v = self.eval(e, env)?;
                match (op, v) {
                    (UnOp::Not, V::Bool(b)) => Ok(V::Bool(!b)),
                    (UnOp::Neg, V::Num(n)) => Ok(V::Num(-n)),
                    (UnOp::Not, v) => Err(format!("`!` applied to {}", v.kind())),
                    (UnOp::Neg, v) => Err(format!("`-` applied to {}", v.kind())),
                }
            }
            Ex::Cond(c, a, b) => match self.eval(c, env)? {
                V::Bool(true) => self.eval(a, env),
                V::Bool(false) => self.eval(b, env),
                v => Err(format!(
                    "the condition of `?:` is {}, not a boolean",
                    v.kind()
                )),
            },
            Ex::Binary(op, l, r) => self.binary(*op, l, r, env),
        }
    }

    fn truth(v: V, what: &str) -> R<bool> {
        match v {
            V::Bool(b) => Ok(b),
            v => Err(format!("`{what}` applied to {}", v.kind())),
        }
    }

    fn binary(&mut self, op: BinOp, l: &Ex, r: &Ex, env: &Env) -> R<V> {
        match op {
            BinOp::And => {
                if !Self::truth(self.eval(l, env)?, "and")? {
                    return Ok(V::Bool(false));
                }
                return Ok(V::Bool(Self::truth(self.eval(r, env)?, "and")?));
            }
            BinOp::Or => {
                if Self::truth(self.eval(l, env)?, "or")? {
                    return Ok(V::Bool(true));
                }
                return Ok(V::Bool(Self::truth(self.eval(r, env)?, "or")?));
            }
            BinOp::Coalesce => {
                let a = self.eval(l, env)?;
                return if a == V::Null {
                    self.eval(r, env)
                } else {
                    Ok(a)
                };
            }
            _ => {}
        }
        let a = self.eval(l, env)?;
        let b = self.eval(r, env)?;
        if !matches!(op, BinOp::Add | BinOp::Concat) {
            // Comparing reads the shorter string at most.
            self.scan(compared_bytes(&a, &b))?;
        }
        match op {
            BinOp::Eq => Ok(V::Bool(equal(&a, &b)?)),
            BinOp::Ne => Ok(V::Bool(!equal(&a, &b)?)),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let ord = match (&a, &b) {
                    (V::Null, _) | (_, V::Null) => return Ok(V::Bool(false)),
                    (V::Num(x), V::Num(y)) => x.partial_cmp(y),
                    (V::Str(x), V::Str(y)) => Some(x.cmp(y)),
                    _ => return Err(format!("cannot order {} and {}", a.kind(), b.kind())),
                };
                let Some(ord) = ord else {
                    return Ok(V::Bool(false));
                };
                use std::cmp::Ordering::{Greater, Less};
                Ok(V::Bool(match op {
                    BinOp::Lt => ord == Less,
                    BinOp::Le => ord != Greater,
                    BinOp::Gt => ord == Greater,
                    _ => ord != Less,
                }))
            }
            BinOp::Add | BinOp::Concat
                if op == BinOp::Concat || matches!(a, V::Str(_)) || matches!(b, V::Str(_)) =>
            {
                let (mut x, y) = (to_text(&a)?, to_text(&b)?);
                check_len(x.len().saturating_add(y.len()))?;
                x.push_str(&y);
                Ok(V::Str(x))
            }
            _ => match (&a, &b) {
                (V::Num(x), V::Num(y)) => {
                    if matches!(op, BinOp::Div | BinOp::Mod) && *y == 0.0 {
                        return Err("division by zero".into());
                    }
                    Ok(V::Num(match op {
                        BinOp::Add => x + y,
                        BinOp::Sub => x - y,
                        BinOp::Mul => x * y,
                        BinOp::Div => x / y,
                        _ => x % y,
                    }))
                }
                _ => Err(format!("arithmetic on {} and {}", a.kind(), b.kind())),
            },
        }
    }

    /// The elements of the collections computed on demand (`ReferencedBy`, `DependsOn`,
    /// translations); `None` for other values. Lists are handled by their callers, which move
    /// or borrow them instead of copying.
    fn derived_items(&mut self, v: &V) -> R<Option<Vec<V>>> {
        let items: Vec<V> = match v {
            V::Refs(o, true) => self.view.direct(*o, true).into_iter().map(V::Obj).collect(),
            V::Refs(o, false) => self
                .depends_on(*o)
                .iter()
                .map(|(k, refs)| V::Dep(*k, refs.clone()))
                .collect(),
            V::Translations(o, key) => self
                .view
                .cultures()
                .iter()
                .map(|c| V::Str(self.translation(*o, c, key)))
                .collect(),
            _ => return Ok(None),
        };
        self.walk(items.len())?;
        let bytes = items
            .iter()
            .fold((items.len() as u64).saturating_mul(ITEM_BYTES), |t, x| {
                t.saturating_add(x.heap_bytes())
            });
        self.charge(bytes)?;
        Ok(Some(items))
    }

    fn index(&mut self, b: &V, i: &V) -> R<V> {
        if let V::InPerspective(o) = b {
            let V::Str(p) = i else {
                return Err("InPerspective is indexed by a perspective name".into());
            };
            return self.in_perspective(*o, p);
        }
        if let V::Translations(o, key) = b {
            let all = self.view.cultures();
            let culture = match i {
                V::Obj(Obj::Culture(ci)) => all.get(*ci),
                V::Str(name) => all.iter().find(|c| {
                    c.get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|n| n.eq_ignore_ascii_case(name))
                }),
                other => {
                    return Err(format!(
                        "translations are indexed by a culture, not {}",
                        other.kind()
                    ));
                }
            };
            return match culture {
                Some(c) => Ok(V::Str(self.translation(*o, c, key))),
                None => Err(format!(
                    "the model has no culture {}",
                    to_text(i).unwrap_or_default()
                )),
            };
        }
        if let V::Str(s) = b {
            // `Name[0]`: one character (a Unicode scalar value), as a one-character string.
            let V::Num(n) = i else {
                return Err(format!("cannot index a string with {}", i.kind()));
            };
            if *n < 0.0 || n.fract() != 0.0 {
                return Err(format!("string index {n} is not a valid position"));
            }
            let k = *n as usize;
            self.scan(s.len())?;
            return s
                .chars()
                .nth(k)
                .map(|c| V::Str(c.to_string()))
                .ok_or_else(|| {
                    format!(
                        "index {k} is outside the string `{s}` ({} characters)",
                        s.chars().count()
                    )
                });
        }
        let derived;
        let items: &[V] = match b {
            V::List(l) => l,
            other => match self.derived_items(other)? {
                Some(l) => {
                    derived = l;
                    &derived
                }
                None => return Err(format!("cannot index {}", b.kind())),
            },
        };
        if matches!(i, V::Str(_)) {
            self.walk(items.len())?;
        }
        match i {
            V::Num(n) if *n >= 0.0 && n.fract() == 0.0 => {
                let k = *n as usize;
                items
                    .get(k)
                    .cloned()
                    .ok_or_else(|| format!("index {k} is out of range"))
            }
            V::Str(s) => items
                .iter()
                .find(|x| matches!(x, V::Obj(o) if self.view.name(*o).eq_ignore_ascii_case(s)))
                .cloned()
                .ok_or_else(|| format!("no object named {s} in the collection")),
            _ => Err(format!("cannot index a collection with {}", i.kind())),
        }
    }

    fn in_perspective(&self, o: Obj, perspective: &str) -> R<V> {
        let view = self.view;
        let Some(p) = view.perspectives().iter().find(|p| named(p, perspective)) else {
            return Err(format!("no perspective named {perspective}"));
        };
        let table_name = view.table_of(o).map_or("", |ti| view.table_name(ti));
        let pt = p
            .get("tables")
            .and_then(Value::as_array)
            .and_then(|ts| ts.iter().find(|t| named(t, table_name)));
        let Some(pt) = pt else {
            return Ok(V::Bool(false));
        };
        let member = |key: &str| {
            json_bool(Some(pt), "includeAll", false)
                || pt
                    .get(key)
                    .and_then(Value::as_array)
                    .is_some_and(|l| l.iter().any(|x| named(x, &view.name(o))))
        };
        Ok(V::Bool(match o {
            Obj::Table(_) => true,
            Obj::Column(..) => member("columns"),
            Obj::Measure(..) => member("measures"),
            Obj::Hierarchy(..) => member("hierarchies"),
            _ => {
                return Err(format!(
                    "InPerspective is not available on {}",
                    view.type_name(o)
                ));
            }
        }))
    }

    /// `base.name`.
    fn member(&mut self, base: &V, name: &str) -> R<V> {
        let lower = name.to_ascii_lowercase();
        match base {
            V::Obj(o) => self.prop(*o, &lower, name),
            V::Str(s) if lower == "length" => {
                self.scan(s.len())?;
                Ok(V::Num(s.encode_utf16().count() as f64))
            }
            V::List(l) if lower == "count" => Ok(V::Num(l.len() as f64)),
            V::Refs(..) | V::Translations(..) if lower == "count" => Ok(V::Num(
                self.derived_items(base)?.map_or(0, |l| l.len()) as f64,
            )),
            V::Refs(o, by) => {
                let (deep, kind) = match lower.as_str() {
                    "measures" => (false, "m"),
                    "columns" => (false, "c"),
                    "tables" => (false, "t"),
                    "allmeasures" => (true, "m"),
                    "allcolumns" => (true, "c"),
                    "alltables" => (true, "t"),
                    "deep" | "all" => (true, ""),
                    _ => return Err(format!("{name} is not a property of a dependency list")),
                };
                let objs = if deep {
                    self.view.transitive(*o, *by)
                } else {
                    self.view.direct(*o, *by)
                };
                self.walk(objs.len())?;
                Ok(V::List(
                    objs.into_iter()
                        .filter(|x| match kind {
                            "m" => matches!(x, Obj::Measure(..)),
                            "c" => matches!(x, Obj::Column(..)),
                            "t" => matches!(x, Obj::Table(..)),
                            _ => true,
                        })
                        .map(V::Obj)
                        .collect(),
                ))
            }
            V::Dep(k, refs) => match lower.as_str() {
                "key" => Ok(V::Obj(*k)),
                "value" => Ok(V::List(refs.iter().map(|b| V::Reference(*b)).collect())),
                _ => Err(format!("{name} is not a property of a dependency entry")),
            },
            V::Reference(fq) => match lower.as_str() {
                "fullyqualified" => Ok(V::Bool(*fq)),
                _ => Err(format!("{name} is not a property of a reference")),
            },
            V::Token(list, i) => {
                let at = |k: Option<usize>| {
                    k.filter(|k| *k < list.len())
                        .map_or(V::Null, |k| V::Token(list.clone(), k))
                };
                let t = list.get(*i).ok_or("the token is outside its list")?;
                match lower.as_str() {
                    "type" => Ok(V::Enum(t.ty.into())),
                    "text" => Ok(V::Str(t.text.clone())),
                    "next" => Ok(at(i.checked_add(1))),
                    "previous" => Ok(at(i.checked_sub(1))),
                    "index" => Ok(V::Num(*i as f64)),
                    _ => Err(format!("{name} is not a property of a DAX token")),
                }
            }
            V::Null => Err(format!("{name} read on a null value")),
            other => Err(format!("{name} is not a property of {}", other.kind())),
        }
    }

    /// `DependsOn` of an object: each referenced table, column or measure with one entry per
    /// reference (`true` when it names the table).
    fn depends_on(&mut self, o: Obj) -> DepList {
        if let Some(d) = self.deps.get(&o) {
            return d.clone();
        }
        let mut out: Vec<(Obj, Vec<bool>)> = Vec::new();
        for r in self.view.references(o) {
            match out.iter_mut().find(|(x, _)| *x == r.target) {
                Some((_, refs)) => refs.push(r.fully_qualified),
                None => out.push((r.target, vec![r.fully_qualified])),
            }
        }
        let rc = Rc::new(out);
        self.deps.insert(o, rc.clone());
        rc
    }

    fn annotation(&self, o: Obj, name: &str) -> Option<String> {
        json_annotation(self.view.json(o), name)
    }

    fn objs(list: impl IntoIterator<Item = Obj>) -> V {
        V::List(list.into_iter().map(V::Obj).collect())
    }

    /// The permissions of every role on table `ti`.
    fn permissions_on(&self, ti: usize) -> impl Iterator<Item = Option<&'a Value>> + '_ {
        let view = self.view;
        let table = view.table_name(ti);
        view.roles().iter().map(move |r| {
            list(Some(r), "tablePermissions")
                .iter()
                .find(|p| named(p, table))
        })
    }

    /// Non-empty row filters of the roles on table `ti` (`RowLevelSecurity` of a table).
    fn table_rls(&self, ti: usize) -> V {
        V::List(
            self.permissions_on(ti)
                .flatten()
                .filter_map(|p| json_string(p.get("filterExpression")))
                .filter(|f| !f.trim().is_empty())
                .map(V::Str)
                .collect(),
        )
    }

    /// `ObjectLevelSecurity` of a table or column: its metadata permission in every role.
    fn ols(&self, ti: usize, column: Option<&str>) -> V {
        V::List(
            self.permissions_on(ti)
                .map(|p| {
                    let perm = p.and_then(|p| match column {
                        None => p.get("metadataPermission").and_then(Value::as_str),
                        Some(c) => list(Some(p), "columnPermissions")
                            .iter()
                            .find(|x| named(x, c))
                            .and_then(|x| x.get("metadataPermission"))
                            .and_then(Value::as_str),
                    });
                    perm.map_or(V::Enum("Default".into()), enum_v)
                })
                .collect(),
        )
    }

    /// Property `lower` (lowercase; `name` as written) of object `o`.
    fn prop(&mut self, o: Obj, lower: &str, name: &str) -> R<V> {
        let view = self.view;
        // Properties every object has.
        match lower {
            "name" => return Ok(V::Str(view.name(o))),
            "objecttypename" => return Ok(V::Str(view.type_name(o).into())),
            "objecttype" => {
                return Ok(V::Enum(
                    match o {
                        Obj::Model => "Model",
                        Obj::Database => "Database",
                        Obj::Table(_) => "Table",
                        Obj::Column(..) => "Column",
                        Obj::Measure(..) => "Measure",
                        Obj::Kpi(..) => "KPI",
                        Obj::Relationship(_) => "Relationship",
                        Obj::Partition(..) => "Partition",
                        Obj::Expression(_) => "Expression",
                        Obj::Role(_) => "Role",
                        Obj::TablePermission(..) => "TablePermission",
                        Obj::Hierarchy(..) => "Hierarchy",
                        Obj::Level(..) => "Level",
                        Obj::CalculationItem(..) => "CalculationItem",
                        Obj::DataSource(_) => "DataSource",
                        Obj::Perspective(_) => "Perspective",
                        Obj::Culture(_) => "Culture",
                    }
                    .into(),
                ));
            }
            "model" => return Ok(V::Obj(Obj::Model)),
            "referencedby" => return Ok(V::Refs(o, true)),
            "dependson" => return Ok(V::Refs(o, false)),
            "daxobjectname" => {
                return Ok(V::Str(match o {
                    Obj::Table(_) => quote_table(&view.name(o)),
                    Obj::Column(..) | Obj::Measure(..) => bracket(&view.name(o)),
                    _ => view.name(o),
                }));
            }
            "daxobjectfullname" => {
                let t = view.table_of(o).map(|ti| quote_table(view.table_name(ti)));
                return Ok(V::Str(match (o, t) {
                    (Obj::Column(..) | Obj::Measure(..), Some(t)) => {
                        format!("{t}{}", bracket(&view.name(o)))
                    }
                    (Obj::Table(_), Some(t)) => t,
                    _ => view.name(o),
                }));
            }
            "daxtablename" => {
                return view
                    .table_of(o)
                    .map(|ti| V::Str(quote_table(view.table_name(ti))))
                    .ok_or_else(|| format!("{name} is not a property of {}", view.type_name(o)));
            }
            "inperspective"
                if matches!(
                    o,
                    Obj::Table(_) | Obj::Column(..) | Obj::Measure(..) | Obj::Hierarchy(..)
                ) =>
            {
                return Ok(V::InPerspective(o));
            }
            "translatednames" | "translateddescriptions" | "translateddisplayfolders" => {
                let key = match lower {
                    "translatednames" => "translatedCaption",
                    "translateddescriptions" => "translatedDescription",
                    _ => "translatedDisplayFolder",
                };
                let ok = match o {
                    Obj::Column(..) | Obj::Measure(..) | Obj::Hierarchy(..) => true,
                    _ if key == "translatedDisplayFolder" => false,
                    Obj::Model
                    | Obj::Table(_)
                    | Obj::Level(..)
                    | Obj::Perspective(_)
                    | Obj::Role(_)
                    | Obj::Expression(_) => true,
                    _ => false,
                };
                return if ok {
                    Ok(V::Translations(o, key))
                } else {
                    Err(format!("{name} is not a property of {}", view.type_name(o)))
                };
            }
            "table" => {
                if let Some(ti) = view.table_of(o)
                    && !matches!(o, Obj::Table(_))
                {
                    return Ok(V::Obj(Obj::Table(ti)));
                }
            }
            _ => {}
        }
        let j = view.json(o);
        let missing = || format!("the {} does not exist", view.type_name(o));
        match o {
            Obj::Model => match lower {
                "database" => Ok(V::Obj(Obj::Database)),
                "compatibilitylevel" => Ok(view
                    .compatibility_level()
                    .map_or(V::Null, |c| V::Num(c as f64))),
                "tables" | "alltables" => Ok(Self::objs((0..view.tables().len()).map(Obj::Table))),
                "allcolumns" => Ok(Self::objs(
                    view.objects(Scope::DataColumn)
                        .into_iter()
                        .chain(view.objects(Scope::CalculatedColumn))
                        .chain(view.objects(Scope::CalculatedTableColumn)),
                )),
                "allmeasures" => Ok(Self::objs(view.objects(Scope::Measure))),
                "allhierarchies" => Ok(Self::objs(view.objects(Scope::Hierarchy))),
                "alllevels" => Ok(Self::objs(view.objects(Scope::Level))),
                "allpartitions" => Ok(Self::objs(view.objects(Scope::Partition))),
                "allcalculationitems" => Ok(Self::objs(view.objects(Scope::CalculationItem))),
                "relationships" => Ok(Self::objs(
                    (0..view.relationships().len()).map(Obj::Relationship),
                )),
                "roles" => Ok(Self::objs((0..view.roles().len()).map(Obj::Role))),
                "expressions" => Ok(Self::objs(
                    (0..view.expressions().len()).map(Obj::Expression),
                )),
                "datasources" => Ok(Self::objs(
                    (0..view.data_sources().len()).map(Obj::DataSource),
                )),
                "perspectives" => Ok(Self::objs(
                    (0..view.perspectives().len()).map(Obj::Perspective),
                )),
                "cultures" => Ok(Self::objs((0..view.cultures().len()).map(Obj::Culture))),
                "defaultmode" => Ok(json_enum(j, "defaultMode", "import")),
                _ => json_fallback(j, name),
            },
            Obj::Database => match lower {
                "compatibilitylevel" => Ok(view
                    .compatibility_level()
                    .map_or(V::Null, |c| V::Num(c as f64))),
                "model" => Ok(V::Obj(Obj::Model)),
                _ => json_fallback(Some(view.database_json()), name),
            },
            Obj::Table(ti) => {
                let t = j.ok_or_else(missing)?;
                let table = view.table_name(ti);
                match lower {
                    "ishidden" => Ok(V::Bool(json_bool(j, "isHidden", false))),
                    "isvisible" => Ok(V::Bool(!json_bool(j, "isHidden", false))),
                    "columns" => Ok(Self::objs(
                        view.columns(ti)
                            .iter()
                            .enumerate()
                            .filter(|(_, c)| !is_row_number(c))
                            .map(|(ci, _)| Obj::Column(ti, ci)),
                    )),
                    "measures" => Ok(Self::objs(
                        (0..list(j, "measures").len()).map(|mi| Obj::Measure(ti, mi)),
                    )),
                    "partitions" => Ok(Self::objs(
                        (0..list(j, "partitions").len()).map(|pi| Obj::Partition(ti, pi)),
                    )),
                    "hierarchies" => Ok(Self::objs(
                        (0..view.hierarchies(ti).len()).map(|hi| Obj::Hierarchy(ti, hi)),
                    )),
                    "calculationitems" => Ok(Self::objs(
                        (0..view.calculation_items(ti).len()).map(|i| Obj::CalculationItem(ti, i)),
                    )),
                    "expression" => Ok(V::Str(calculated_table_expression(t).unwrap_or_default())),
                    "iscalculated" | "iscalculatedtable" => Ok(V::Bool(is_calculated_table(t))),
                    "rowlevelsecurity" => Ok(self.table_rls(ti)),
                    "objectlevelsecurity" => Ok(self.ols(ti, None)),
                    "usedinrelationships" => Ok(Self::objs(
                        view.relationships()
                            .iter()
                            .enumerate()
                            .filter(|(_, r)| {
                                str_of(Some(r), "fromTable").eq_ignore_ascii_case(table)
                                    || str_of(Some(r), "toTable").eq_ignore_ascii_case(table)
                            })
                            .map(|(ri, _)| Obj::Relationship(ri)),
                    )),
                    _ => json_fallback(j, name),
                }
            }
            Obj::Column(ti, ci) => {
                let t = view.table(ti).ok_or_else(missing)?;
                let c = j.ok_or_else(missing)?;
                let table = view.table_name(ti);
                let column = str_of(j, "name");
                let names_this = |v: Option<&Value>| {
                    v.and_then(Value::as_str)
                        .is_some_and(|x| x.eq_ignore_ascii_case(column))
                };
                match lower {
                    "ishidden" => Ok(V::Bool(json_bool(j, "isHidden", false))),
                    "isvisible" => Ok(V::Bool(!json_bool(j, "isHidden", false))),
                    "datatype" => Ok(json_enum(j, "dataType", "automatic")),
                    "expression" => Ok(json_text(j, "expression")),
                    "sourcecolumn" => Ok(json_text(j, "sourceColumn")),
                    "summarizeby" => Ok(json_enum(j, "summarizeBy", "default")),
                    "sortbycolumn" => Ok(c
                        .get("sortByColumn")
                        .and_then(Value::as_str)
                        .and_then(|s| view.column_obj(table, s))
                        .map_or(V::Null, V::Obj)),
                    "type" => Ok(V::Enum(
                        match column_kind(t, c) {
                            ColumnKind::Data => "Data",
                            ColumnKind::Calculated => "Calculated",
                            ColumnKind::CalculatedTableColumn => "CalculatedTableColumn",
                            ColumnKind::RowNumber => "RowNumber",
                        }
                        .into(),
                    )),
                    "usedinrelationships" => {
                        let is = |r: &Value, tk: &str, ck: &str| {
                            str_of(Some(r), tk).eq_ignore_ascii_case(table)
                                && str_of(Some(r), ck).eq_ignore_ascii_case(column)
                        };
                        Ok(Self::objs(
                            view.relationships()
                                .iter()
                                .enumerate()
                                .filter(|(_, r)| {
                                    is(r, "fromTable", "fromColumn") || is(r, "toTable", "toColumn")
                                })
                                .map(|(ri, _)| Obj::Relationship(ri)),
                        ))
                    }
                    "usedinsortby" => Ok(Self::objs(
                        view.columns(ti)
                            .iter()
                            .enumerate()
                            .filter(|(k, other)| *k != ci && names_this(other.get("sortByColumn")))
                            .map(|(k, _)| Obj::Column(ti, k)),
                    )),
                    "usedinhierarchies" => Ok(Self::objs(
                        view.hierarchies(ti)
                            .iter()
                            .enumerate()
                            .filter(|(_, h)| {
                                list(Some(h), "levels")
                                    .iter()
                                    .any(|l| names_this(l.get("column")))
                            })
                            .map(|(hi, _)| Obj::Hierarchy(ti, hi)),
                    )),
                    "usedinlevels" => {
                        let mut out = Vec::new();
                        for (hi, h) in view.hierarchies(ti).iter().enumerate() {
                            for (li, l) in list(Some(h), "levels").iter().enumerate() {
                                if names_this(l.get("column")) {
                                    out.push(Obj::Level(ti, hi, li));
                                }
                            }
                        }
                        Ok(Self::objs(out))
                    }
                    "usedinvariations" => {
                        // Variations (anywhere in the model) whose default column is this one.
                        let mut out = Vec::new();
                        for other in view.tables() {
                            for col in list(Some(other), "columns") {
                                for v in list(Some(col), "variations") {
                                    let d = v.get("defaultColumn");
                                    if str_of(d, "table").eq_ignore_ascii_case(table)
                                        && str_of(d, "column").eq_ignore_ascii_case(column)
                                    {
                                        out.push(V::Str(str_of(Some(v), "name").to_string()));
                                    }
                                }
                            }
                        }
                        Ok(V::List(out))
                    }
                    "objectlevelsecurity" => Ok(self.ols(ti, Some(column))),
                    _ => json_fallback(j, name),
                }
            }
            Obj::Measure(ti, mi) => {
                j.ok_or_else(missing)?;
                match lower {
                    "ishidden" => Ok(V::Bool(json_bool(j, "isHidden", false))),
                    "isvisible" => Ok(V::Bool(!json_bool(j, "isHidden", false))),
                    "expression" => Ok(json_text(j, "expression")),
                    "formatstringexpression" => Ok(nested_expr(j, "formatStringDefinition")),
                    "detailrowsexpression" => Ok(nested_expr(j, "detailRowsDefinition")),
                    "kpi" => Ok(
                        if j.and_then(|x| x.get("kpi")).is_some_and(Value::is_object) {
                            V::Obj(Obj::Kpi(ti, mi))
                        } else {
                            V::Null
                        },
                    ),
                    "datatype" => self.measure_type(o),
                    _ => json_fallback(j, name),
                }
            }
            Obj::Kpi(ti, mi) => match lower {
                "measure" => Ok(V::Obj(Obj::Measure(ti, mi))),
                "targetexpression" => Ok(json_text(j, "targetExpression")),
                "statusexpression" => Ok(json_text(j, "statusExpression")),
                "trendexpression" => Ok(json_text(j, "trendExpression")),
                "targetformatstring" => Ok(json_text(j, "targetFormatString")),
                _ => json_fallback(j, name),
            },
            Obj::Relationship(_) => {
                j.ok_or_else(missing)?;
                let col = |tk: &str, ck: &str| {
                    let (t, c) = (str_of(j, tk), str_of(j, ck));
                    view.column_obj(t, c)
                        .map(V::Obj)
                        .ok_or_else(|| format!("the relationship's column {t}[{c}] does not exist"))
                };
                let tab = |tk: &str| {
                    let t = str_of(j, tk);
                    view.table_index(t)
                        .map(|ti| V::Obj(Obj::Table(ti)))
                        .ok_or_else(|| format!("the relationship's table {t} does not exist"))
                };
                match lower {
                    "fromtable" => tab("fromTable"),
                    "totable" => tab("toTable"),
                    "fromcolumn" => col("fromTable", "fromColumn"),
                    "tocolumn" => col("toTable", "toColumn"),
                    "isactive" => Ok(V::Bool(json_bool(j, "isActive", true))),
                    "fromcardinality" => Ok(json_enum(j, "fromCardinality", "many")),
                    "tocardinality" => Ok(json_enum(j, "toCardinality", "one")),
                    "crossfilteringbehavior" => {
                        Ok(json_enum(j, "crossFilteringBehavior", "oneDirection"))
                    }
                    "type" => Ok(V::Enum("SingleColumn".into())),
                    _ => json_fallback(j, name),
                }
            }
            Obj::Partition(..) => {
                j.ok_or_else(missing)?;
                let source = j.and_then(|p| p.get("source"));
                match lower {
                    "sourcetype" => Ok(json_enum(source, "type", "query")),
                    "mode" => Ok(json_enum(j, "mode", "default")),
                    "expression" => Ok(json_text(source, "expression")),
                    "query" => Ok(V::Str(
                        json_string(source.and_then(|s| s.get("query")))
                            .or_else(|| json_string(source.and_then(|s| s.get("expression"))))
                            .unwrap_or_default(),
                    )),
                    "datasource" => Ok(source
                        .and_then(|s| s.get("dataSource"))
                        .and_then(Value::as_str)
                        .and_then(|n| view.data_source_obj(n))
                        .map_or(V::Null, V::Obj)),
                    _ => json_fallback(j, name),
                }
            }
            Obj::Expression(_) => match lower {
                "expression" => Ok(json_text(j, "expression")),
                "kind" => Ok(json_enum(j, "kind", "m")),
                _ => json_fallback(j, name),
            },
            Obj::Role(ri) => {
                let perms = list(j, "tablePermissions");
                match lower {
                    "modelpermission" => Ok(json_enum(j, "modelPermission", "read")),
                    "tablepermissions" => Ok(Self::objs(
                        (0..perms.len()).map(|pi| Obj::TablePermission(ri, pi)),
                    )),
                    "rowlevelsecurity" => Ok(V::List(
                        perms
                            .iter()
                            .filter_map(|p| json_string(p.get("filterExpression")))
                            .filter(|f| !f.trim().is_empty())
                            .map(V::Str)
                            .collect(),
                    )),
                    "members" => Ok(V::List(
                        list(j, "members")
                            .iter()
                            .map(|x| V::Str(str_of(Some(x), "memberName").to_string()))
                            .collect(),
                    )),
                    _ => json_fallback(j, name),
                }
            }
            Obj::TablePermission(ri, _) => match lower {
                "table" => {
                    let t = str_of(j, "name");
                    view.table_index(t)
                        .map(|ti| V::Obj(Obj::Table(ti)))
                        .ok_or_else(|| format!("the permission's table {t} does not exist"))
                }
                "role" => Ok(V::Obj(Obj::Role(ri))),
                "filterexpression" | "expression" => Ok(json_text(j, "filterExpression")),
                "metadatapermission" => Ok(json_enum(j, "metadataPermission", "default")),
                _ => json_fallback(j, name),
            },
            Obj::Hierarchy(ti, hi) => match lower {
                "levels" => Ok(Self::objs(
                    (0..view.levels(ti, hi).len()).map(|li| Obj::Level(ti, hi, li)),
                )),
                "ishidden" => Ok(V::Bool(json_bool(j, "isHidden", false))),
                "isvisible" => Ok(V::Bool(!json_bool(j, "isHidden", false))),
                _ => json_fallback(j, name),
            },
            Obj::Level(ti, hi, li) => match lower {
                "hierarchy" => Ok(V::Obj(Obj::Hierarchy(ti, hi))),
                "column" => view
                    .column_obj(view.table_name(ti), str_of(j, "column"))
                    .map(V::Obj)
                    .ok_or_else(|| "the level's column does not exist".into()),
                "ordinal" => Ok(V::Num(
                    j.and_then(|l| l.get("ordinal"))
                        .and_then(Value::as_f64)
                        .unwrap_or(li as f64),
                )),
                _ => json_fallback(j, name),
            },
            Obj::CalculationItem(ti, _) => match lower {
                "expression" => Ok(json_text(j, "expression")),
                "ordinal" => Ok(V::Num(
                    j.and_then(|c| c.get("ordinal"))
                        .and_then(Value::as_f64)
                        .unwrap_or(-1.0),
                )),
                "formatstringexpression" => Ok(nested_expr(j, "formatStringDefinition")),
                "calculationgroup" => Ok(V::Obj(Obj::Table(ti))),
                _ => json_fallback(j, name),
            },
            Obj::DataSource(_) => match lower {
                "type" => Ok(V::Enum(
                    if j.is_some_and(is_structured) {
                        "Structured"
                    } else {
                        "Provider"
                    }
                    .into(),
                )),
                "usedbypartitions" => {
                    let me = view.name(o);
                    let mut out = Vec::new();
                    for (ti, t) in view.tables().iter().enumerate() {
                        for (pi, p) in list(Some(t), "partitions").iter().enumerate() {
                            let source = p.get("source");
                            if str_of(source, "dataSource").eq_ignore_ascii_case(&me) {
                                out.push(Obj::Partition(ti, pi));
                            }
                        }
                    }
                    Ok(Self::objs(out))
                }
                _ => json_fallback(j, name),
            },
            Obj::Perspective(_) | Obj::Culture(_) => json_fallback(j, name),
        }
    }

    /// The translation (TMSL key `key`) of object `o` in `culture` (a `cultures[]` entry); empty
    /// when the culture does not translate it.
    fn translation(&self, o: Obj, culture: &Value, key: &str) -> String {
        let view = self.view;
        let model = culture.get("translations").and_then(|t| t.get("model"));
        let find = |parent: Option<&Value>, list: &str, name: &str| -> Option<Value> {
            parent?
                .get(list)?
                .as_array()?
                .iter()
                .find(|x| {
                    x.get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|n| n.eq_ignore_ascii_case(name))
                })
                .cloned()
        };
        let table = |ti: usize| find(model, "tables", &view.name(Obj::Table(ti)));
        let entry: Option<Value> = match o {
            Obj::Model => model.cloned(),
            Obj::Table(ti) => table(ti),
            Obj::Column(ti, _) => find(table(ti).as_ref(), "columns", &view.name(o)),
            Obj::Measure(ti, _) => find(table(ti).as_ref(), "measures", &view.name(o)),
            Obj::Hierarchy(ti, _) => find(table(ti).as_ref(), "hierarchies", &view.name(o)),
            Obj::Level(ti, hi, _) => find(
                find(
                    table(ti).as_ref(),
                    "hierarchies",
                    &view.name(Obj::Hierarchy(ti, hi)),
                )
                .as_ref(),
                "levels",
                &view.name(o),
            ),
            Obj::Perspective(_) => find(model, "perspectives", &view.name(o)),
            Obj::Role(_) => find(model, "roles", &view.name(o)),
            Obj::Expression(_) => find(model, "expressions", &view.name(o)),
            _ => None,
        };
        json_string(entry.as_ref().and_then(|e| e.get(key))).unwrap_or_default()
    }

    /// `DataType` of a measure: the result type the DAX type checker infers, with TOM's names.
    fn measure_type(&mut self, o: Obj) -> R<V> {
        if let Some(v) = self.measure_types.get(&o) {
            return v.clone();
        }
        let view = self.view;
        let expression = json_string(view.json(o).and_then(|x| x.get("expression")));
        let table = view.table_of(o).map(|ti| view.table_name(ti));
        let r = match (o, expression) {
            (Obj::Measure(..), Some(x)) if !x.trim().is_empty() => {
                // A measure that is only `BLANK()` is an Int64 measure for the engine.
                let only_blank = matches!(
                    pbi_dax::parse_expression(&x).map(|e| e.kind),
                    Ok(ExprKind::Call { ref name, ref args, .. }) if args.is_empty() && name.eq_ignore_ascii_case("BLANK")
                );
                let found = if only_blank {
                    Some(DataType::Int64)
                } else {
                    pbi_dax::static_scalar_type(view.m, table, &x)
                        .or_else(|| mixed_branches(view.m, table, &x))
                };
                match found {
                    Some(DataType::Int64) => Ok(V::Enum("Int64".into())),
                    Some(DataType::Double) => Ok(V::Enum("Double".into())),
                    Some(DataType::Decimal) => Ok(V::Enum("Decimal".into())),
                    Some(DataType::Boolean) => Ok(V::Enum("Boolean".into())),
                    Some(DataType::String) => Ok(V::Enum("String".into())),
                    Some(DataType::DateTime) => Ok(V::Enum("DateTime".into())),
                    Some(DataType::Variant) => Ok(V::Enum("Variant".into())),
                    Some(DataType::Binary) => Ok(V::Enum("Binary".into())),
                    _ => Err(
                        "Measure.DataType: the result type of the measure cannot be inferred"
                            .into(),
                    ),
                }
            }
            (Obj::Measure(..), Some(_)) => Err("the measure has no expression".into()),
            _ => Err("the measure does not exist".into()),
        };
        self.measure_types.insert(o, r.clone());
        r
    }

    /// `Tokenize()` of an object with DAX.
    fn tokenize(&mut self, o: Obj) -> R<V> {
        if !matches!(
            o,
            Obj::Measure(..)
                | Obj::Column(..)
                | Obj::Table(_)
                | Obj::CalculationItem(..)
                | Obj::Kpi(..)
                | Obj::TablePermission(..)
        ) {
            return Err(format!(
                "Tokenize is not available on {}",
                self.view.type_name(o)
            ));
        }
        let list = match self.tokens.get(&o) {
            Some(l) => l.clone(),
            None => {
                let mut all = Vec::new();
                for (text, home, _) in self.view.dax_texts(o) {
                    all.extend(tokens::tokenize(self.view, &text, home.as_deref())?);
                }
                let rc = Rc::new(all);
                self.tokens.insert(o, rc.clone());
                rc
            }
        };
        self.walk(list.len())?;
        Ok(V::List(
            (0..list.len()).map(|i| V::Token(list.clone(), i)).collect(),
        ))
    }

    /// Applies `f` (a lambda or an expression over `it`) to `item`.
    fn apply(&mut self, f: &Ex, item: &V, env: &Env) -> R<V> {
        let copies = if matches!(f, Ex::Lambda(..)) { 2 } else { 1 };
        self.charge(
            item.heap_bytes()
                .saturating_mul(copies)
                .saturating_add(env.it.heap_bytes()),
        )?;
        let mut inner = Env {
            it: item.clone(),
            outer: Some(env.it.clone()),
            current: env.current.clone(),
            params: env.params.clone(),
        };
        match f {
            Ex::Lambda(p, body) => {
                inner.params = Some(Rc::new(Param {
                    name: p.clone(),
                    value: item.clone(),
                    next: inner.params.take(),
                }));
                self.eval(body, &inner)
            }
            _ => self.eval(f, &inner),
        }
    }

    fn predicate(&mut self, f: &Ex, item: &V, env: &Env) -> R<bool> {
        match self.apply(f, item, env)? {
            V::Bool(b) => Ok(b),
            v => Err(format!(
                "the predicate returned {}, not a boolean",
                v.kind()
            )),
        }
    }

    fn call(&mut self, target: Option<&Ex>, name: &str, args: &[Ex], env: &Env) -> R<V> {
        let lower = name.to_ascii_lowercase();
        if let Some(Ex::Name(t)) = target
            && env.param(t).is_none()
            && let Some(v) = self.static_call(t, &lower, name, args, env)
        {
            return v;
        }
        if target.is_none() && lower == "char" {
            // `char(9)`: a conversion to a character.
            return match args {
                [a] => match self.eval(a, env)? {
                    V::Num(n) if n >= 0.0 && n.fract() == 0.0 && n <= f64::from(u32::MAX) => {
                        char::from_u32(n as u32)
                            .map(|c| V::Str(c.to_string()))
                            .ok_or_else(|| format!("char({n}) is not a character"))
                    }
                    V::Str(s) if s.chars().count() == 1 => Ok(V::Str(s)),
                    v => Err(format!("char() of {}", v.kind())),
                },
                _ => Err("char() takes one argument".into()),
            };
        }
        let recv = match target {
            Some(t) => self.eval(t, env)?,
            None => {
                self.charge(env.it.heap_bytes())?;
                env.it.clone()
            }
        };
        let recv = match recv {
            V::List(items) => return self.collection_call(items, &lower, name, args, env),
            other => other,
        };
        if let Some(items) = self.derived_items(&recv)? {
            return self.collection_call(items, &lower, name, args, env);
        }
        // Checked before the arguments are evaluated: a predicate run on the wrong receiver
        // would report a misleading error (`it` / `outerIt` out of place).
        let collection_only = matches!(
            lower.as_str(),
            "any"
                | "all"
                | "where"
                | "select"
                | "count"
                | "first"
                | "firstordefault"
                | "last"
                | "lastordefault"
        ) || (lower == "contains" && !matches!(recv, V::Str(_)));
        if collection_only {
            return Err(format!("{name} needs a collection, not {}", recv.kind()));
        }
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.eval(a, env)?);
        }
        if lower == "tostring" && vals.is_empty() {
            return Ok(V::Str(to_text(&recv)?));
        }
        if lower == "equals"
            && let [v] = vals.as_slice()
        {
            self.scan(compared_bytes(&recv, v))?;
            return Ok(V::Bool(equal(&recv, v)?));
        }
        match &recv {
            V::Str(s) => {
                let args_len = vals.iter().fold(0usize, |n, v| match v {
                    V::Str(x) | V::Enum(x) => n.saturating_add(x.len()),
                    _ => n,
                });
                self.scan(s.len().saturating_add(args_len))?;
                let r = string_method(s, &lower, name, &vals)?;
                if let V::List(parts) = &r {
                    self.walk(parts.len())?;
                }
                Ok(r)
            }
            V::Obj(o) => match (lower.as_str(), vals.as_slice()) {
                ("getannotation", [V::Str(n)]) => {
                    Ok(self.annotation(*o, n).map_or(V::Null, V::Str))
                }
                ("hasannotation", [V::Str(n)]) => Ok(V::Bool(self.annotation(*o, n).is_some())),
                ("tokenize", []) => self.tokenize(*o),
                _ => Err(format!(
                    "method {name} is not supported on {}",
                    self.view.type_name(*o)
                )),
            },
            V::Null => Err(format!("{name} called on a null value")),
            other => Err(format!(
                "method {name} is not supported on {}",
                other.kind()
            )),
        }
    }

    fn collection_call(
        &mut self,
        items: Vec<V>,
        lower: &str,
        name: &str,
        args: &[Ex],
        env: &Env,
    ) -> R<V> {
        if args.len() > 1 {
            return Err(format!(
                "{name} with {} arguments is not supported",
                args.len()
            ));
        }
        let f = args.first();
        // Methods that walk the elements without evaluating anything per element count them
        // here; with a function, evaluating it counts.
        if (f.is_none()
            && matches!(
                lower,
                "first"
                    | "firstordefault"
                    | "last"
                    | "lastordefault"
                    | "sum"
                    | "min"
                    | "max"
                    | "average"
                    | "distinct"
            ))
            || lower == "contains"
        {
            self.walk(items.len())?;
        }
        match (lower, f) {
            ("any", None) => Ok(V::Bool(!items.is_empty())),
            ("count" | "longcount", None) => Ok(V::Num(items.len() as f64)),
            ("tolist" | "toarray" | "asenumerable", None) => Ok(V::List(items)),
            ("any", Some(f)) => {
                for x in &items {
                    if self.predicate(f, x, env)? {
                        return Ok(V::Bool(true));
                    }
                }
                Ok(V::Bool(false))
            }
            ("all", Some(f)) => {
                for x in &items {
                    if !self.predicate(f, x, env)? {
                        return Ok(V::Bool(false));
                    }
                }
                Ok(V::Bool(true))
            }
            ("count" | "longcount", Some(f)) => {
                let mut n = 0usize;
                for x in &items {
                    if self.predicate(f, x, env)? {
                        n += 1;
                    }
                }
                Ok(V::Num(n as f64))
            }
            ("where", Some(f)) => {
                let mut out = Vec::new();
                for x in items {
                    if self.predicate(f, &x, env)? {
                        out.push(x);
                    }
                }
                Ok(V::List(out))
            }
            ("select", Some(f)) => {
                let mut out = Vec::with_capacity(items.len());
                for x in &items {
                    out.push(self.apply(f, x, env)?);
                }
                Ok(V::List(out))
            }
            ("first" | "firstordefault" | "last" | "lastordefault", f) => {
                let ordered: Vec<&V> = if lower.starts_with("last") {
                    items.iter().rev().collect()
                } else {
                    items.iter().collect()
                };
                for x in ordered {
                    let ok = match f {
                        Some(f) => self.predicate(f, x, env)?,
                        None => true,
                    };
                    if ok {
                        return Ok(x.clone());
                    }
                }
                if lower.ends_with("ordefault") {
                    Ok(V::Null)
                } else {
                    Err(format!("{name} found no element"))
                }
            }
            ("sum" | "min" | "max" | "average", f) => {
                let mut nums = Vec::with_capacity(items.len());
                for x in &items {
                    let v = match f {
                        Some(f) => self.apply(f, x, env)?,
                        None => x.clone(),
                    };
                    match v {
                        V::Num(n) => nums.push(n),
                        other => return Err(format!("{name} over {}", other.kind())),
                    }
                }
                if nums.is_empty() {
                    return if lower == "sum" {
                        Ok(V::Num(0.0))
                    } else {
                        Err(format!("{name} of an empty collection"))
                    };
                }
                Ok(V::Num(match lower {
                    "sum" => nums.iter().sum(),
                    "min" => nums.iter().copied().fold(f64::INFINITY, f64::min),
                    "max" => nums.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    _ => nums.iter().sum::<f64>() / nums.len() as f64,
                }))
            }
            ("contains", Some(f)) => {
                let v = self.eval(f, env)?;
                for x in &items {
                    self.scan(compared_bytes(x, &v))?;
                    if equal(x, &v)? {
                        return Ok(V::Bool(true));
                    }
                }
                Ok(V::Bool(false))
            }
            ("distinct", None) => self.distinct(items).map(V::List),
            _ => Err(format!("collection method {name} is not supported")),
        }
    }

    /// `Distinct()`: the first of each group of equal elements ([`equal`]), in order, found by
    /// hashing. Strings and enumeration values also equal each other ignoring ASCII case, and
    /// enumeration values their token-type aliases ([`tokens::type_aliases`]), so those are
    /// looked up under each form. Hashing reads every string once, which counts.
    fn distinct(&mut self, items: Vec<V>) -> R<Vec<V>> {
        let text = items.iter().fold(0usize, |n, x| match x {
            V::Str(s) | V::Enum(s) => n.saturating_add(s.len()),
            _ => n,
        });
        self.scan(text)?;
        let keep: Vec<bool> = {
            let mut exact: HashSet<Key<'_>> = HashSet::new();
            let mut strs: HashSet<Caseless<'_>> = HashSet::new();
            let mut enums: HashSet<Caseless<'_>> = HashSet::new();
            items
                .iter()
                .map(|x| match x {
                    V::Str(s) => {
                        let new = !exact.contains(&Key::Str(s)) && !enums.contains(&Caseless(s));
                        if new {
                            exact.insert(Key::Str(s));
                            strs.insert(Caseless(s));
                        }
                        new
                    }
                    V::Enum(e) => {
                        let new = !strs.contains(&Caseless(e))
                            && !enums.contains(&Caseless(e))
                            && !tokens::type_aliases(e)
                                .iter()
                                .any(|a| enums.contains(&Caseless(a)));
                        if new {
                            enums.insert(Caseless(e));
                        }
                        new
                    }
                    other => distinct_key(other).is_none_or(|k| exact.insert(k)),
                })
                .collect()
        };
        Ok(items
            .into_iter()
            .zip(keep)
            .filter_map(|(x, k)| k.then_some(x))
            .collect())
    }

    /// `Type.Method(args)` for the static types rules use; `None` when `t` is not one.
    fn static_call(
        &mut self,
        t: &str,
        lower: &str,
        name: &str,
        args: &[Ex],
        env: &Env,
    ) -> Option<R<V>> {
        let ty = t.to_ascii_lowercase();
        if !matches!(
            ty.as_str(),
            "string" | "regex" | "math" | "convert" | "char"
        ) {
            return None;
        }
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            match self.eval(a, env) {
                Ok(v) => vals.push(v),
                Err(e) => return Some(Err(e)),
            }
        }
        // Every static method reads its text and list arguments once (`String.Concat` of a
        // list, `String.Equals`, `Convert.ToDouble`, the input of `RegEx.IsMatch`, …).
        let (text, elements) = vals.iter().fold((0usize, 0usize), |(t, n), v| match v {
            V::Str(s) | V::Enum(s) => (t.saturating_add(s.len()), n),
            V::List(l) => (t, n.saturating_add(l.len())),
            _ => (t, n),
        });
        if let Err(e) = self.scan(text).and_then(|()| self.walk(elements)) {
            return Some(Err(e));
        }
        Some(match (ty.as_str(), lower, vals.as_slice()) {
            ("string", "isnullorempty", [v]) => match v {
                V::Null => Ok(V::Bool(true)),
                V::Str(s) => Ok(V::Bool(s.is_empty())),
                v => Err(format!("string.IsNullOrEmpty on {}", v.kind())),
            },
            ("string", "isnullorwhitespace", [v]) => match v {
                V::Null => Ok(V::Bool(true)),
                V::Str(s) => Ok(V::Bool(s.chars().all(char::is_whitespace))),
                v => Err(format!("string.IsNullOrWhiteSpace on {}", v.kind())),
            },
            ("string", "concat", vs) => {
                let mut s = String::new();
                for v in vs {
                    let parts = match v {
                        V::List(l) => l.as_slice(),
                        other => std::slice::from_ref(other),
                    };
                    for p in parts {
                        let piece = to_text(p).and_then(|x| {
                            check_len(s.len().saturating_add(x.len()))?;
                            Ok(x)
                        });
                        match piece {
                            Ok(x) => s.push_str(&x),
                            Err(e) => return Some(Err(e)),
                        }
                    }
                }
                Ok(V::Str(s))
            }
            ("string", "equals", [a, b]) => equal(a, b).map(V::Bool),
            ("regex", "ismatch", [input, V::Str(p)]) => self.is_match(input, p, None),
            ("regex", "ismatch", [input, V::Str(p), opts]) => self.is_match(input, p, Some(opts)),
            ("math", "abs", [V::Num(n)]) => Ok(V::Num(n.abs())),
            ("math", "floor", [V::Num(n)]) => Ok(V::Num(n.floor())),
            ("math", "ceiling", [V::Num(n)]) => Ok(V::Num(n.ceil())),
            ("math", "round", [V::Num(n)]) => Ok(V::Num(n.round_ties_even())),
            ("math", "min", [V::Num(a), V::Num(b)]) => Ok(V::Num(a.min(*b))),
            ("math", "max", [V::Num(a), V::Num(b)]) => Ok(V::Num(a.max(*b))),
            ("convert", "tostring", [v]) => to_text(v).map(V::Str),
            (
                "convert",
                "toint16" | "toint32" | "toint64" | "todouble" | "todecimal" | "tosingle",
                [v],
            ) => {
                let integer = lower.starts_with("toint");
                match v {
                    V::Num(n) => Ok(V::Num(if integer { n.round_ties_even() } else { *n })),
                    V::Bool(b) => Ok(V::Num(if *b { 1.0 } else { 0.0 })),
                    V::Str(s) => {
                        let parsed = s.trim().parse::<f64>().ok().filter(|n| n.is_finite());
                        match parsed {
                            Some(n) if !integer || n.fract() == 0.0 => Ok(V::Num(n)),
                            _ => Err(format!("Convert.{name}: `{s}` is not a number")),
                        }
                    }
                    // Convert.ToInt64((string)null) is 0.
                    V::Null => Ok(V::Num(0.0)),
                    v => Err(format!("Convert.{name} on {}", v.kind())),
                }
            }
            ("char", f, [V::Str(s)]) => {
                let Some(c) = s.chars().next().filter(|_| s.chars().count() == 1) else {
                    return Some(Err(format!("char.{name} needs one character")));
                };
                match f {
                    "iscontrol" => Ok(V::Bool(c.is_control())),
                    "iswhitespace" => Ok(V::Bool(c.is_whitespace())),
                    "isletter" => Ok(V::Bool(c.is_alphabetic())),
                    "isdigit" => Ok(V::Bool(c.is_numeric())),
                    "isletterordigit" => Ok(V::Bool(c.is_alphanumeric())),
                    "isupper" => Ok(V::Bool(c.is_uppercase())),
                    "islower" => Ok(V::Bool(c.is_lowercase())),
                    "ispunctuation" => Ok(V::Bool(c.is_ascii_punctuation())),
                    "toupper" | "toupperinvariant" => Ok(V::Str(c.to_uppercase().collect())),
                    "tolower" | "tolowerinvariant" => Ok(V::Str(c.to_lowercase().collect())),
                    _ => Err(format!("char.{name} is not supported")),
                }
            }
            _ => Err(format!("{t}.{name} with these arguments is not supported")),
        })
    }

    fn is_match(&mut self, input: &V, pattern: &str, opts: Option<&V>) -> R<V> {
        let V::Str(input) = input else {
            return Err(format!("RegEx.IsMatch on {}", input.kind()));
        };
        let mut ignore_case = false;
        if let Some(o) = opts {
            let (V::Enum(o) | V::Str(o)) = o else {
                return Err("RegEx.IsMatch options must be RegexOptions values".into());
            };
            for part in o.split(',').map(str::trim) {
                match part.to_ascii_lowercase().as_str() {
                    "ignorecase" => ignore_case = true,
                    "none" | "compiled" | "cultureinvariant" | "explicitcapture" => {}
                    other => return Err(format!("RegexOptions.{other} is not supported")),
                }
            }
        }
        let (p, inline) = inline_ignore_case(pattern)?;
        ignore_case |= inline;
        let key = (p, ignore_case);
        let re = match self.regexes.get(&key) {
            Some(re) => re.clone(),
            None => {
                let (re, work) = Regex::build(&key.0, ignore_case);
                let size = key
                    .0
                    .capacity()
                    .saturating_add(re.as_ref().map_or(0, Regex::heap_size));
                if self.regexes.len() >= MAX_CACHED_REGEXES
                    || self.regex_bytes.saturating_add(size) > MAX_CACHED_REGEX_BYTES
                {
                    self.regexes.clear();
                    self.regex_bytes = 0;
                }
                let re = re.map(Rc::new);
                self.regexes.insert(key, re.clone());
                self.regex_bytes = self.regex_bytes.saturating_add(size);
                // Compiling counts, so that patterns built per element cannot compile forever.
                self.spend(work)?;
                re
            }
        };
        let Some(re) = re else {
            return Err(format!(
                "the regular expression `{}` uses syntax the analyzer does not support or is \
                 over its size limits",
                excerpt(pattern)
            ));
        };
        // Matching shares the steps left for the object (and the rule).
        let left = self.limit.saturating_sub(self.steps);
        let mut budget = left;
        let found = re.is_match_within(input, &mut budget);
        self.spend(left.saturating_sub(budget))?;
        found.map(V::Bool).ok_or_else(|| {
            format!(
                "the regular expression `{}` needs more steps than allowed",
                excerpt(pattern)
            )
        })
    }
}

/// Removes the inline `(?i)` options of a .NET pattern. Case-insensitivity then applies to the
/// whole pattern, which is only right when nothing before the first `(?i)` depends on case (a
/// letter outside an escape); such patterns are refused.
fn inline_ignore_case(pattern: &str) -> R<(String, bool)> {
    const FLAG: &str = "(?i)";
    let Some(first) = pattern.find(FLAG) else {
        return Ok((pattern.to_string(), false));
    };
    let before = pattern.get(..first).unwrap_or_default();
    let mut escaped = false;
    for c in before.chars() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c.is_alphabetic() {
            return Err(format!(
                "the regular expression `{}` switches case sensitivity after a letter",
                excerpt(pattern)
            ));
        }
    }
    Ok((pattern.replace(FLAG, ""), true))
}

/// The first 80 characters of `text` (patterns can be built up to 1 MiB long), for messages.
fn excerpt(text: &str) -> String {
    const SHOWN: usize = 80;
    match text.char_indices().nth(SHOWN) {
        Some((at, _)) => format!("{}…", text.get(..at).unwrap_or_default()),
        None => text.to_string(),
    }
}

/// Refuses to build a string of `len` bytes past [`MAX_STRING_BYTES`].
fn check_len(len: usize) -> R<()> {
    if len > MAX_STRING_BYTES {
        Err(format!(
            "the expression builds a string longer than the {} MiB limit",
            MAX_STRING_BYTES >> 20
        ))
    } else {
        Ok(())
    }
}

/// Refuses to build a list of `n` elements past [`MAX_LIST_ITEMS`].
fn check_items(n: usize) -> R<()> {
    if n > MAX_LIST_ITEMS {
        Err(format!(
            "the expression builds a list longer than the {MAX_LIST_ITEMS} element limit"
        ))
    } else {
        Ok(())
    }
}

fn to_text(v: &V) -> R<String> {
    Ok(match v {
        V::Null => String::new(),
        V::Bool(true) => "True".into(),
        V::Bool(false) => "False".into(),
        V::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                format!("{}", *n as i64)
            } else {
                n.to_string()
            }
        }
        V::Str(s) | V::Enum(s) => s.clone(),
        V::Token(list, i) => list.get(*i).map(|t| t.text.clone()).unwrap_or_default(),
        other => return Err(format!("cannot turn {} into text", other.kind())),
    })
}

/// What [`equal`] compares exactly: equal keys for equal values (strings compared with
/// strings). `None` for values equal to nothing (`NaN`, collections, dependency entries).
#[derive(PartialEq, Eq, Hash)]
enum Key<'v> {
    Null,
    Bool(bool),
    /// The bits of the number, with `-0` as `0`.
    Num(u64),
    Str(&'v str),
    Token(*const Vec<DaxToken>, usize),
    Obj(Obj),
}

/// A string compared and hashed ignoring ASCII case, as [`equal`] compares a string with an
/// enumeration value.
struct Caseless<'v>(&'v str);

impl PartialEq for Caseless<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(other.0)
    }
}

impl Eq for Caseless<'_> {}

impl std::hash::Hash for Caseless<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        for chunk in self.0.as_bytes().chunks(64) {
            let mut lower = [0u8; 64];
            for (d, s) in lower.iter_mut().zip(chunk) {
                *d = s.to_ascii_lowercase();
            }
            state.write(lower.get(..chunk.len()).unwrap_or_default());
        }
        state.write_usize(self.0.len());
    }
}

/// Bytes [`equal`] may read comparing `a` with `b`.
fn compared_bytes(a: &V, b: &V) -> usize {
    match (a, b) {
        (V::Str(x) | V::Enum(x), V::Str(y) | V::Enum(y)) => x.len().min(y.len()),
        _ => 0,
    }
}

fn distinct_key(v: &V) -> Option<Key<'_>> {
    Some(match v {
        V::Null => Key::Null,
        V::Bool(b) => Key::Bool(*b),
        V::Num(n) if n.is_nan() => return None,
        V::Num(n) => Key::Num(if *n == 0.0 { 0 } else { n.to_bits() }),
        V::Str(s) => Key::Str(s),
        V::Token(list, i) => Key::Token(Rc::as_ptr(list), *i),
        V::Obj(o) => Key::Obj(*o),
        _ => return None,
    })
}

fn equal(a: &V, b: &V) -> R<bool> {
    Ok(match (a, b) {
        (V::Null, V::Null) => true,
        (V::Null, _) | (_, V::Null) => false,
        (V::Bool(x), V::Bool(y)) => x == y,
        (V::Num(x), V::Num(y)) => x == y,
        (V::Str(x), V::Str(y)) => x == y,
        // Token types: `COLUMN_OR_MEASURE` / `TABLE_OR_VARIABLE` also match their resolved forms.
        (V::Enum(x), V::Enum(y)) => tokens::same_type(x, y),
        (V::Enum(x), V::Str(y)) | (V::Str(x), V::Enum(y)) => x.eq_ignore_ascii_case(y),
        (V::Token(a, i), V::Token(b, j)) => Rc::ptr_eq(a, b) && i == j,
        (V::Obj(x), V::Obj(y)) => x == y,
        _ => return Err(format!("cannot compare {} with {}", a.kind(), b.kind())),
    })
}

/// Whether a `StringComparison` argument asks to ignore case.
fn ignore_case_arg(v: Option<&V>) -> R<bool> {
    match v {
        None => Ok(false),
        Some(V::Enum(e) | V::Str(e)) => Ok(e.to_ascii_lowercase().contains("ignorecase")),
        Some(V::Bool(b)) => Ok(*b),
        Some(other) => Err(format!("unexpected comparison argument: {}", other.kind())),
    }
}

/// Position (in UTF-16 units, as .NET counts) of byte offset `at` in `s`.
fn utf16_pos(s: &str, at: usize) -> f64 {
    s.get(..at).map_or(0, |p| p.encode_utf16().count()) as f64
}

fn string_method(s: &str, lower: &str, name: &str, vals: &[V]) -> R<V> {
    let arg_str = |i: usize| -> R<String> {
        match vals.get(i) {
            Some(V::Str(x) | V::Enum(x)) => Ok(x.clone()),
            Some(V::Null) => Err(format!("{name}: null argument")),
            Some(other) => Err(format!("{name}: argument is {}", other.kind())),
            None => Err(format!("{name}: missing argument")),
        }
    };
    let fold = |x: &str, ic: bool| if ic { x.to_lowercase() } else { x.to_string() };
    match lower {
        "contains" | "startswith" | "endswith" => {
            let needle = arg_str(0)?;
            let ic = ignore_case_arg(vals.get(1))?;
            let (h, n) = (fold(s, ic), fold(&needle, ic));
            Ok(V::Bool(match lower {
                "contains" => h.contains(&n),
                "startswith" => h.starts_with(&n),
                _ => h.ends_with(&n),
            }))
        }
        "toupper" | "toupperinvariant" | "tolower" | "tolowerinvariant" => {
            let out = if lower.starts_with("toupper") {
                s.to_uppercase()
            } else {
                s.to_lowercase()
            };
            // A few characters change length with case; the result is still capped.
            if out.len() > s.len() {
                check_len(out.len())?;
            }
            Ok(V::Str(out))
        }
        "trim" | "trimstart" | "trimend" => {
            let chars: HashSet<char> = match vals.first() {
                None => HashSet::new(),
                Some(_) => arg_str(0)?.chars().collect(),
            };
            let pred = |c: char| {
                if chars.is_empty() {
                    c.is_whitespace()
                } else {
                    chars.contains(&c)
                }
            };
            Ok(V::Str(
                match lower {
                    "trim" => s.trim_matches(pred),
                    "trimstart" => s.trim_start_matches(pred),
                    _ => s.trim_end_matches(pred),
                }
                .to_string(),
            ))
        }
        "replace" => {
            let from = arg_str(0)?;
            if from.is_empty() {
                return Err("Replace with an empty search string".into());
            }
            let to = match vals.get(1) {
                Some(V::Null) => String::new(),
                _ => arg_str(1)?,
            };
            if to.len() > from.len() {
                // The exact length of the result, checked before it is built.
                let hits = s.matches(from.as_str()).count();
                if hits > 0 {
                    check_len(
                        s.len()
                            .saturating_add(hits.saturating_mul(to.len() - from.len())),
                    )?;
                }
            }
            Ok(V::Str(s.replace(&from, &to)))
        }
        "indexof" | "lastindexof" => {
            let needle = arg_str(0)?;
            let ic = ignore_case_arg(vals.get(1))?;
            let (h, n) = if ic {
                // Simple case folding keeps one character per character for the scripts names
                // use; positions are counted on the folded text.
                (fold(s, true), fold(&needle, true))
            } else {
                (s.to_string(), needle)
            };
            let pos = if lower == "indexof" {
                h.find(&n)
            } else {
                h.rfind(&n)
            };
            Ok(V::Num(pos.map_or(-1.0, |p| utf16_pos(&h, p))))
        }
        "substring" => {
            let chars: Vec<char> = s.chars().collect();
            let num = |i: usize| match vals.get(i) {
                Some(V::Num(n)) if *n >= 0.0 && n.fract() == 0.0 => Ok(*n as usize),
                _ => Err(format!("{name}: bad index")),
            };
            let start = num(0)?;
            let len = if vals.len() > 1 {
                num(1)?
            } else {
                chars.len().saturating_sub(start)
            };
            let end = start.checked_add(len).ok_or("Substring: range overflow")?;
            chars
                .get(start..end)
                .map(|c| V::Str(c.iter().collect()))
                .ok_or_else(|| "Substring: the range is outside the string".into())
        }
        "split" => {
            let sep = arg_str(0)?;
            if sep.is_empty() {
                return Err("Split with an empty separator".into());
            }
            check_items(s.matches(sep.as_str()).count().saturating_add(1))?;
            Ok(V::List(
                s.split(sep.as_str())
                    .map(|x| V::Str(x.to_string()))
                    .collect(),
            ))
        }
        "tochararray" => {
            check_items(s.chars().count())?;
            Ok(V::List(s.chars().map(|c| V::Str(c.to_string())).collect()))
        }
        _ => Err(format!("string method {name} is not supported")),
    }
}

/// Runs one rule and records its outcome and findings.
pub(crate) fn run_rule(interp: &mut Interp<'_, '_>, rule: &Rule, max: usize, out: &mut Analysis) {
    let view = interp.view;
    let mut outcome = RuleOutcome {
        rule_id: rule.id.clone(),
        rule_name: rule.name.clone(),
        category: rule.category.clone(),
        severity: severity_name(rule.severity),
        severity_level: rule.severity,
        source: rule.source.clone(),
        status: RuleStatus::Evaluated,
        objects: 0,
        findings: 0,
        reason: None,
        expression: None,
        fix_expression: rule.fix_expression.clone(),
    };
    if let (Some(need), Some(have)) = (rule.compatibility_level, view.compatibility_level())
        && i64::from(need) > have
    {
        outcome.status = RuleStatus::Skipped;
        outcome.reason = Some(format!(
            "the rule needs compatibility level {need}; the model is at {have}"
        ));
        out.rules.push(outcome);
        return;
    }
    let mut scopes = Vec::new();
    let mut unsupported = Vec::new();
    for s in rule
        .scope
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        match Scope::parse(s) {
            Some(sc) => {
                if !scopes.contains(&sc) {
                    scopes.push(sc);
                }
            }
            None => unsupported.push(s.to_string()),
        }
    }
    let unsupported_note = (!unsupported.is_empty())
        .then(|| format!("scope {} is not supported", unsupported.join(", ")));
    if scopes.is_empty() {
        outcome.status = RuleStatus::Unsupported;
        outcome.reason = Some(unsupported_note.unwrap_or_else(|| "the rule has no scope".into()));
        outcome.expression = Some(rule.expression.clone());
        out.rules.push(outcome);
        return;
    }
    let ex = match linq::parse(&rule.expression) {
        Ok(e) => e,
        Err(e) => {
            outcome.status = RuleStatus::Unsupported;
            outcome.reason = Some(format!("the expression cannot be read: {e}"));
            outcome.expression = Some(rule.expression.clone());
            out.rules.push(outcome);
            return;
        }
    };
    let mut errors = 0usize;
    let mut first_error: Option<String> = None;
    let mut stopped = false;
    let mut total_steps = 0u64;
    let mut total_bytes = 0u64;
    let objects: Vec<Obj> = scopes.iter().flat_map(|s| view.objects(*s)).collect();
    for o in &objects {
        if interp.cancelled() {
            errors += 1;
            stopped = true;
            continue;
        }
        if total_steps >= RULE_BUDGET {
            errors += 1;
            first_error
                .get_or_insert_with(|| "the rule needs more evaluation steps than allowed".into());
            continue;
        }
        if total_bytes > RULE_BYTES {
            errors += 1;
            first_error.get_or_insert_with(|| {
                format!(
                    "the rule materializes more than the {} MiB limit",
                    RULE_BYTES >> 20
                )
            });
            continue;
        }
        let r = interp.eval_within(&ex, *o, RULE_BUDGET - total_steps);
        total_steps = total_steps.saturating_add(interp.steps);
        total_bytes = total_bytes.saturating_add(interp.bytes);
        match r {
            Ok(V::Bool(true)) => {
                outcome.objects += 1;
                outcome.findings += 1;
                out.push(
                    Finding {
                        rule_id: rule.id.clone(),
                        rule_name: rule.name.clone(),
                        category: rule.category.clone(),
                        severity: severity_name(rule.severity),
                        severity_level: rule.severity,
                        description: rule.description.clone(),
                        object_type: view.type_name(*o).into(),
                        object: view.display(*o),
                        name: view.name(*o),
                        table: view.table_of(*o).map(|ti| view.table_name(ti).to_string()),
                    },
                    max,
                );
            }
            Ok(V::Bool(false)) => outcome.objects += 1,
            Ok(other) => {
                errors += 1;
                first_error.get_or_insert_with(|| {
                    format!(
                        "the expression returned {}, not true or false",
                        other.kind()
                    )
                });
            }
            Err(e) if e == CANCELLED => {
                errors += 1;
                stopped = true;
            }
            Err(e) => {
                errors += 1;
                first_error.get_or_insert_with(|| format!("{e} (on {})", view.display(*o)));
            }
        }
    }
    let mut reasons: Vec<String> = Vec::new();
    if errors > 0 {
        outcome.status = if errors == objects.len() {
            RuleStatus::Unsupported
        } else {
            RuleStatus::Partial
        };
        let why = match (first_error, stopped) {
            (Some(e), true) => format!("{e}; {CANCELLED}"),
            (Some(e), false) => e,
            (None, _) => CANCELLED.into(),
        };
        reasons.push(format!(
            "{errors} of {} objects not evaluated: {why}",
            objects.len(),
        ));
    }
    if let Some(n) = unsupported_note {
        if outcome.status == RuleStatus::Evaluated {
            outcome.status = RuleStatus::Partial;
        }
        reasons.push(n);
    }
    if !reasons.is_empty() {
        outcome.reason = Some(reasons.join("; "));
    }
    if matches!(
        outcome.status,
        RuleStatus::Partial | RuleStatus::Unsupported
    ) {
        outcome.expression = Some(rule.expression.clone());
    }
    out.rules.push(outcome);
}
