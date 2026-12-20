//! What refers to a table, column, measure, hierarchy, level or relationship.
//!
//! [`object_dependents`] lists the places that would break if the object
//! were deleted: DAX expressions (measures, dynamic format strings, detail
//! rows, KPI expressions, calculated columns and tables, calculation items,
//! role filters; not a measure's own format string, detail rows or KPI), model
//! structure (relationship ends, hierarchy levels, sort-by columns, role
//! table permissions) and report fields (visual projections, sorts, filters
//! and formatting, page and report filters) and report-level measures
//! (their DAX, and the table they are shown in). For a relationship, the
//! dependents are the DAX expressions whose `USERELATIONSHIP` or
//! `CROSSFILTER` calls name both of its columns and, when it is an active
//! relationship that is the only path between two groups of tables, the
//! visuals with fields on both sides (they lose their filter path); for a
//! user hierarchy or one of its levels, the report fields that use it (DAX
//! cannot name a hierarchy); for a user-defined function of the model, the
//! DAX expressions (other functions too) that call it. A table, column or
//! measure used in a model function's body also breaks what calls that
//! function, directly or through other functions: those are listed too.
//! [`Session::object_dependents`] adds the session's derived DAX columns.
//! References that cannot be confirmed are reported as warnings.

use pbi_model::{
    ColumnKind, ColumnRef, CommandError, Document, FieldExpr, Function, Model, ObjectId,
    ObjectPath, Relationship, Rename, Visual, names_eq,
};
use serde::{Deserialize, Serialize};

use crate::DerivedKind;
use crate::edit::{ExtraDax, dax_scan, report_measure_location};
use crate::session::Session;

/// One object property that refers to the inspected object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dependent {
    /// E.g. `measure 'Orders'[Total Sales]`, `visual 'card1' on page
    /// 'Overview' of report 'Sales'`.
    pub location: String,
    /// E.g. `expression`, `filterExpression`, `fields`, `filters`,
    /// `fromColumn`, `sortByColumn`, `filterPath`.
    pub property: String,
}

impl Dependent {
    /// What kind of object the dependent is, for grouping: `measure`,
    /// `calculatedColumn`, `calculatedTable`, `calculationItem`,
    /// `calculationGroup`, `table` (detail rows), `expression`, `role`,
    /// `reportMeasure`, `derivedColumn`, `visual`, `pageFilter`,
    /// `reportFilter`, `relationship`, `level`, `function`, `sortBy` or
    /// `other`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        const PREFIXES: [(&str, &str); 17] = [
            ("measure '", "measure"),
            ("calculated column '", "calculatedColumn"),
            ("column '", "calculatedColumn"),
            ("calculated table '", "calculatedTable"),
            ("calculation item '", "calculationItem"),
            ("calculation group '", "calculationGroup"),
            ("table '", "table"),
            ("expression '", "expression"),
            ("role '", "role"),
            ("report-level measure '", "reportMeasure"),
            ("derived column '", "derivedColumn"),
            ("visual '", "visual"),
            ("page '", "pageFilter"),
            ("report '", "reportFilter"),
            ("relationship '", "relationship"),
            ("level '", "level"),
            ("function '", "function"),
        ];
        if self.property == "sortByColumn" {
            return "sortBy";
        }
        PREFIXES
            .iter()
            .find(|(prefix, _)| self.location.starts_with(prefix))
            .map_or("other", |(_, kind)| kind)
    }
}

/// The result of [`object_dependents`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dependents {
    pub dependents: Vec<Dependent>,
    /// References that may exist but cannot be confirmed.
    pub warnings: Vec<String>,
}

/// What in `doc` refers to table, column, measure, hierarchy, level,
/// relationship or function `object` (see the [module docs](self)).
///
/// # Errors
/// `object` is unknown or not a table, column, measure, hierarchy, level,
/// relationship or function, or there is no model.
pub fn object_dependents(doc: &Document, object: ObjectId) -> Result<Dependents, CommandError> {
    find(doc, object, &[], &[], true)
}

/// What in `doc` breaks when `object` is deleted: [`object_dependents`]
/// without what goes with it. A table takes its own DAX (measures,
/// calculated columns, its expression, calculation items, role filters on
/// it), its relationships and its role table permissions along; references
/// to its measures elsewhere break too. A table or a date column takes its
/// auto date/time local date tables along. A column deleted with
/// [`DeleteColumnCascade`](pbi_model::DeleteColumnCascade) takes the
/// relationships, hierarchy levels and sort-by settings on it along; the
/// report fields on those levels break.
///
/// # Errors
/// See [`object_dependents`].
pub fn delete_dependents(doc: &Document, object: ObjectId) -> Result<Dependents, CommandError> {
    deleted(doc, object, &[])
}

impl Session {
    /// [`object_dependents`] on the current document, including the DAX of
    /// the session's derived columns.
    ///
    /// # Errors
    /// See [`object_dependents`].
    pub fn object_dependents(&self, object: ObjectId) -> Result<Dependents, CommandError> {
        let derived = self.derived_columns();
        find(&self.document(), object, &derived_dax(&derived), &[], true)
    }

    /// [`delete_dependents`] on the current document, including the DAX of
    /// the session's derived columns.
    ///
    /// # Errors
    /// See [`object_dependents`].
    pub fn delete_dependents(&self, object: ObjectId) -> Result<Dependents, CommandError> {
        let derived = self.derived_columns();
        deleted(&self.document(), object, &derived_dax(&derived))
    }
}

fn derived_dax(derived: &[crate::DerivedColumnInfo]) -> Vec<ExtraDax<'_>> {
    derived
        .iter()
        .filter(|d| d.kind == DerivedKind::Expression)
        .filter_map(|d| {
            Some(ExtraDax {
                table: &d.table,
                location: format!("derived column '{}'[{}]", d.table, d.name),
                property: "expression",
                text: d.dax.as_deref()?,
            })
        })
        .collect()
}

fn deleted(
    doc: &Document,
    object: ObjectId,
    extra: &[ExtraDax<'_>],
) -> Result<Dependents, CommandError> {
    let model = doc.model.as_ref().ok_or(CommandError::NoModel)?;
    let table = match doc.locate(object) {
        Some(ObjectPath::Table { table }) => table,
        Some(ObjectPath::Column { table, column }) => {
            let t = model
                .tables
                .get(table)
                .ok_or(CommandError::NotFound(object))?;
            let c = t
                .columns
                .get(column)
                .ok_or(CommandError::NotFound(object))?;
            let owned = local_date_table_ids(model, &model.owned_local_date_tables(t, Some(c)));
            let mut out = find(doc, object, extra, &owned, false)?;
            for h in &t.hierarchies {
                let gone: Vec<&str> = h
                    .levels
                    .iter()
                    .filter(|l| names_eq(&l.column, &c.name))
                    .map(|l| l.name.as_str())
                    .collect();
                if gone.len() == h.levels.len() && !gone.is_empty() {
                    merge(&mut out, hierarchy_dependents(doc, &t.name, &h.name, None));
                    continue;
                }
                for level in gone {
                    let found = hierarchy_dependents(doc, &t.name, &h.name, Some(level));
                    merge(&mut out, found);
                }
            }
            return Ok(out);
        }
        _ => return find(doc, object, extra, &[], true),
    };
    let t = model
        .tables
        .get(table)
        .ok_or(CommandError::NotFound(object))?;
    let mut gone = local_date_table_ids(model, &model.owned_local_date_tables(t, None));
    gone.push(object);
    let mut out = Dependents::default();
    for id in std::iter::once(object).chain(t.measures.iter().map(|m| m.id)) {
        merge(&mut out, find(doc, id, extra, &gone, false)?);
    }
    Ok(out)
}

/// The ids of the auto date/time local date tables `names`, which go with
/// the date column or table they belong to.
fn local_date_table_ids(model: &Model, names: &[String]) -> Vec<ObjectId> {
    names
        .iter()
        .filter_map(|n| model.table(n).map(|t| t.id))
        .collect()
}

/// Adds the dependents and warnings of `found` that `out` does not have yet.
fn merge(out: &mut Dependents, found: Dependents) {
    for d in found.dependents {
        if !out.dependents.contains(&d) {
            out.dependents.push(d);
        }
    }
    for w in found.warnings {
        if !out.warnings.contains(&w) {
            out.warnings.push(w);
        }
    }
}

/// `deleted_tables`: leave out what goes with those tables when they are
/// deleted.
/// `with_structure`: list the relationships, levels, sort-by columns and
/// role permissions that use the object.
fn find(
    doc: &Document,
    object: ObjectId,
    extra: &[ExtraDax<'_>],
    deleted_tables: &[ObjectId],
    with_structure: bool,
) -> Result<Dependents, CommandError> {
    if let Some(ObjectPath::Relationship { relationship }) = doc.locate(object) {
        let model = doc.model.as_ref().ok_or(CommandError::NoModel)?;
        let r = model
            .relationships
            .get(relationship)
            .ok_or(CommandError::NotFound(object))?;
        let mut out = relationship_dependents(doc, model, r, extra)?;
        out.dependents.extend(path_dependents(doc, model, r));
        return Ok(out);
    }
    if let Some(ObjectPath::Function { function }) = doc.locate(object) {
        let model = doc.model.as_ref().ok_or(CommandError::NoModel)?;
        let f = model
            .functions
            .get(function)
            .ok_or(CommandError::NotFound(object))?;
        return Ok(function_dependents(doc, model, f, extra));
    }
    if let Some(
        ObjectPath::Hierarchy { table, hierarchy }
        | ObjectPath::Level {
            table, hierarchy, ..
        },
    ) = doc.locate(object)
    {
        let model = doc.model.as_ref().ok_or(CommandError::NoModel)?;
        let t = model
            .tables
            .get(table)
            .ok_or(CommandError::NotFound(object))?;
        let h = t
            .hierarchies
            .get(hierarchy)
            .ok_or(CommandError::NotFound(object))?;
        let level = match doc.locate(object) {
            Some(ObjectPath::Level { level, .. }) => Some(
                h.levels
                    .get(level)
                    .ok_or(CommandError::NotFound(object))?
                    .name
                    .as_str(),
            ),
            _ => None,
        };
        return Ok(hierarchy_dependents(doc, &t.name, &h.name, level));
    }
    let scan = dax_scan(doc, object, extra)?;
    let mut out = Dependents {
        dependents: scan
            .references
            .into_iter()
            .filter(|r| !deleted_tables.contains(&r.owner))
            .map(|r| Dependent {
                location: r.location,
                property: r.property,
            })
            .collect(),
        warnings: scan
            .warnings
            .into_iter()
            .filter(|(owner, _)| !deleted_tables.contains(owner))
            .map(|(_, w)| w)
            .collect(),
    };
    let model = doc.model.as_ref().ok_or(CommandError::NoModel)?;
    callers_of_dependent_functions(doc, model, extra, &mut out);
    let target = target(model, doc.locate(object), object)?;
    if with_structure {
        structure(model, &target, &mut out.dependents);
    }
    let probe = target.probe();
    for report in &doc.reports {
        let in_report = format!("report '{}'", report.name);
        if probe.apply_to_filters(&mut report.filters.clone()) {
            push(&mut out.dependents, &in_report, "filters");
        }
        if let Target::Table(table) = &target {
            for m in report.measures.iter().filter(|m| names_eq(&m.table, table)) {
                let location = report_measure_location(&m.table, &m.name, &report.name);
                push(&mut out.dependents, &location, "table");
            }
        }
        for page in &report.pages {
            let on_page = format!("page '{}' of {in_report}", page.display_name);
            if probe.apply_to_filters(&mut page.filters.clone()) {
                push(&mut out.dependents, &on_page, "filters");
            }
            for visual in &page.visuals {
                if probe.apply_to_visual(&mut visual.clone()) {
                    let location = format!("{} on {on_page}", visual_label(visual));
                    push(&mut out.dependents, &location, "fields");
                }
            }
        }
    }
    Ok(out)
}

/// Adds what calls the model functions among `out`'s dependents, directly
/// or through other functions.
fn callers_of_dependent_functions(
    doc: &Document,
    model: &Model,
    extra: &[ExtraDax<'_>],
    out: &mut Dependents,
) {
    let location = |f: &Function| format!("function '{}'", f.name);
    let mut seen: Vec<ObjectId> = Vec::new();
    loop {
        let next = model.functions.iter().find(|f| {
            !seen.contains(&f.id) && out.dependents.iter().any(|d| d.location == location(f))
        });
        let Some(f) = next else {
            break;
        };
        seen.push(f.id);
        merge(out, function_dependents(doc, model, f, extra));
    }
}

/// The inspected object, by name.
enum Target {
    Table(String),
    Column { table: String, column: String },
    Measure { table: String, measure: String },
}

impl Target {
    /// A rename whose matches are exactly the references to the object.
    fn probe(&self) -> Rename {
        let new = "\u{e000}".to_owned();
        match self {
            Target::Table(old) => Rename::Table {
                old: old.clone(),
                new,
            },
            Target::Column { table, column } => Rename::Column {
                table: table.clone(),
                old: column.clone(),
                new,
            },
            Target::Measure { table, measure } => Rename::Measure {
                table: table.clone(),
                old: measure.clone(),
                new,
            },
        }
    }
}

fn target(
    model: &Model,
    path: Option<ObjectPath>,
    object: ObjectId,
) -> Result<Target, CommandError> {
    let missing = || CommandError::NotFound(object);
    let table = |t: usize| model.tables.get(t).ok_or_else(missing);
    match path.ok_or_else(missing)? {
        ObjectPath::Table { table: t } => Ok(Target::Table(table(t)?.name.clone())),
        ObjectPath::Column { table: t, column } => {
            let t = table(t)?;
            let c = t.columns.get(column).ok_or_else(missing)?;
            Ok(Target::Column {
                table: t.name.clone(),
                column: c.name.clone(),
            })
        }
        ObjectPath::Measure { table: t, measure } => {
            let t = table(t)?;
            let m = t.measures.get(measure).ok_or_else(missing)?;
            Ok(Target::Measure {
                table: t.name.clone(),
                measure: m.name.clone(),
            })
        }
        other => Err(CommandError::Unsupported {
            kind: other.kind(),
            operation: "dependents",
        }),
    }
}

/// Structured model references: relationships, hierarchies, sort-by
/// columns, role table permissions.
fn structure(model: &Model, target: &Target, out: &mut Vec<Dependent>) {
    let (table, column) = match target {
        Target::Table(table) => (table, None),
        Target::Column { table, column } => (table, Some(column.as_str())),
        Target::Measure { .. } => return,
    };
    let hits = |r: &pbi_model::ColumnRef| {
        names_eq(&r.table, table) && column.is_none_or(|c| names_eq(&r.column, c))
    };
    for r in &model.relationships {
        let location = format!(
            "relationship '{}'[{}] → '{}'[{}]",
            r.from.table, r.from.column, r.to.table, r.to.column
        );
        if hits(&r.from) {
            push(out, &location, "fromColumn");
        }
        if hits(&r.to) {
            push(out, &location, "toColumn");
        }
    }
    let Some(column) = column else {
        for role in &model.roles {
            if role
                .table_permissions
                .iter()
                .any(|p| names_eq(&p.table, table))
            {
                push(out, &format!("role '{}'", role.name), "tablePermission");
            }
        }
        return;
    };
    let Some(t) = model.table(table) else {
        return;
    };
    for h in &t.hierarchies {
        for level in h.levels.iter().filter(|l| names_eq(&l.column, column)) {
            let location = format!("level '{}'[{}].[{}]", t.name, h.name, level.name);
            push(out, &location, "column");
        }
    }
    for c in &t.columns {
        if c.sort_by_column
            .as_deref()
            .is_some_and(|s| names_eq(s, column))
            && !names_eq(&c.name, column)
        {
            let kind = match c.kind {
                ColumnKind::Calculated { .. } => "calculated column",
                _ => "column",
            };
            push(
                out,
                &format!("{kind} '{}'[{}]", t.name, c.name),
                "sortByColumn",
            );
        }
    }
}

/// The DAX that names both ends of relationship `r` in a `USERELATIONSHIP`
/// or `CROSSFILTER` call: the expressions that change or fail when it is
/// deleted. Report fields and other structure never name a relationship.
fn relationship_dependents(
    doc: &Document,
    model: &Model,
    r: &Relationship,
    extra: &[ExtraDax<'_>],
) -> Result<Dependents, CommandError> {
    let mut out = Dependents::default();
    // Without the from column no expression can name both ends.
    let Some(from) = model.column(&r.from.table, &r.from.column) else {
        return Ok(out);
    };
    let scan = dax_scan(doc, from.id, extra)?;
    for found in &scan.references {
        let parsed = pbi_dax::parse_expression(&found.text)
            .or_else(|_| pbi_dax::parse_function_definition(&found.text).map(|d| d.body));
        if parsed.is_ok_and(|e| names_relationship(&e, r)) {
            push(&mut out.dependents, &found.location, &found.property);
        }
    }
    let lower = |s: &str| s.to_lowercase();
    for u in &scan.unparsed {
        let text = lower(&u.text);
        let uses = text.contains("userelationship") || text.contains("crossfilter");
        if uses && text.contains(&lower(&r.from.column)) && text.contains(&lower(&r.to.column)) {
            out.warnings.push(format!(
                "{} {} does not parse and mentions both columns; it may use the relationship",
                u.location, u.property
            ));
        }
    }
    Ok(out)
}

/// Whether `expr` calls `USERELATIONSHIP` or `CROSSFILTER` on the two
/// columns of `r`, in either order.
fn names_relationship(expr: &pbi_dax::Expr, r: &Relationship) -> bool {
    let column = |e: &pbi_dax::Expr, end: &ColumnRef| match &e.kind {
        pbi_dax::ExprKind::ColumnRef {
            table: Some(table),
            column,
        } => names_eq(table, &end.table) && names_eq(column, &end.column),
        _ => false,
    };
    let mut found = false;
    pbi_dax::for_each_expr(expr, |e| {
        if let pbi_dax::ExprKind::Call { name, args, .. } = &e.kind
            && (name == "USERELATIONSHIP" || name == "CROSSFILTER")
            && let [a, b, ..] = args.as_slice()
            && ((column(a, &r.from) && column(b, &r.to))
                || (column(a, &r.to) && column(b, &r.from)))
        {
            found = true;
        }
    });
    found
}

/// The DAX of `doc` (and `extra`) that calls model function `f`: measures
/// (with their format string, detail rows and KPI expressions), calculated
/// columns and tables, calculation items and the selection expressions of
/// calculation groups, tables' default detail rows, other functions, role
/// filters and report-level measures. Expressions that do not parse but mention the
/// name are warnings.
fn function_dependents(
    doc: &Document,
    model: &Model,
    f: &Function,
    extra: &[ExtraDax<'_>],
) -> Dependents {
    let mut out = Dependents::default();
    let needle = f.name.to_lowercase();
    let mut check = |text: &str, location: &str, property: &str, definition: bool| {
        let parsed = if definition {
            pbi_dax::parse_function_definition(text).map(|d| d.body)
        } else {
            pbi_dax::parse_expression(text)
        };
        match parsed {
            Ok(expr) => {
                let calls = pbi_dax::reference_sites(&expr).into_iter().any(
                    |(r, _)| matches!(r, pbi_dax::Reference::Function(n) if names_eq(&n, &f.name)),
                );
                if calls {
                    push(&mut out.dependents, location, property);
                }
            }
            Err(_) if text.to_lowercase().contains(&needle) => {
                let warning = format!(
                    "{location} {property} does not parse and mentions '{}'; it may call the function",
                    f.name
                );
                if !out.warnings.contains(&warning) {
                    out.warnings.push(warning);
                }
            }
            Err(_) => {}
        }
    };
    for t in &model.tables {
        for m in &t.measures {
            let location = format!("measure '{}'[{}]", t.name, m.name);
            check(&m.expression, &location, "expression", false);
            for (key, member) in [
                ("formatStringDefinition", None),
                ("detailRowsDefinition", None),
                ("kpi", Some("targetExpression")),
                ("kpi", Some("statusExpression")),
                ("kpi", Some("trendExpression")),
            ] {
                if let Some(text) = m.extra.get(key).and_then(|v| prop_dax(v, member)) {
                    let property = member.map_or_else(|| key.to_owned(), |m| format!("{key}.{m}"));
                    check(&text, &location, &property, false);
                }
            }
        }
        for c in &t.columns {
            if let ColumnKind::Calculated { expression } = &c.kind {
                let location = format!("column '{}'[{}]", t.name, c.name);
                check(expression, &location, "expression", false);
            }
        }
        if let Some(expression) = t.calculated_expression() {
            let location = format!("calculated table '{}'", t.name);
            check(expression, &location, "expression", false);
        }
        if let Some(group) = &t.calculation_group {
            for item in &group.calculation_items {
                let location = format!("calculation item '{}'[{}]", t.name, item.name);
                check(&item.expression, &location, "expression", false);
                if let Some(text) = &item.format_string_definition {
                    check(text, &location, "formatStringDefinition", false);
                }
            }
            let location = format!("calculation group '{}'", t.name);
            for (property, selection) in [
                (
                    "multipleOrEmptySelectionExpression",
                    &group.multiple_or_empty_selection_expression,
                ),
                ("noSelectionExpression", &group.no_selection_expression),
            ] {
                let Some(selection) = selection else {
                    continue;
                };
                check(&selection.expression, &location, property, false);
                if let Some(text) = &selection.format_string_definition {
                    let property = format!("{property}.formatStringDefinition");
                    check(text, &location, &property, false);
                }
            }
        }
        if let Some(text) = t
            .extra
            .get("defaultDetailRowsDefinition")
            .and_then(|v| prop_dax(v, None))
        {
            let location = format!("table '{}'", t.name);
            check(&text, &location, "defaultDetailRowsDefinition", false);
        }
    }
    for other in model.functions.iter().filter(|o| o.id != f.id) {
        let location = format!("function '{}'", other.name);
        check(&other.expression, &location, "expression", true);
    }
    for role in &model.roles {
        for p in &role.table_permissions {
            if let Some(filter) = &p.filter_expression {
                let location = format!("role '{}' on '{}'", role.name, p.table);
                check(filter, &location, "filterExpression", false);
            }
        }
    }
    for report in &doc.reports {
        for m in &report.measures {
            let location = report_measure_location(&m.table, &m.name, &report.name);
            check(&m.expression, &location, "expression", false);
        }
    }
    for e in extra {
        check(e.text, &e.location, e.property, false);
    }
    out
}

/// The DAX text kept in untyped property `value` (its `member` when
/// given): an expression, an object with an `expression`, or TMSL's list
/// of lines.
fn prop_dax(value: &pbi_model::PropValue, member: Option<&str>) -> Option<String> {
    use pbi_model::PropValue;
    match (value, member) {
        (PropValue::Expression(s) | PropValue::Text(s), None) => Some(s.clone()),
        (PropValue::Object(o), None) => o.expression.clone(),
        (PropValue::Object(o), Some(member)) => {
            o.properties.get(member).and_then(|v| prop_dax(v, None))
        }
        (PropValue::Json(v), member) => json_dax(v, member),
        (PropValue::List(items), member) => items.first().and_then(|v| prop_dax(v, member)),
        _ => None,
    }
}

fn json_dax(value: &serde_json::Value, member: Option<&str>) -> Option<String> {
    use serde_json::Value;
    match (value, member) {
        (Value::Object(map), Some(member)) => map.get(member).and_then(|v| json_dax(v, None)),
        (Value::Object(map), None) => map.get("expression").and_then(|v| json_dax(v, None)),
        (Value::String(s), None) => Some(s.clone()),
        (Value::Array(lines), None) => lines
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()
            .map(|parts| parts.join("\n")),
        _ => None,
    }
}

/// Calls its argument with each field expression of a report part.
type FieldVisit<'a> = &'a dyn Fn(&mut dyn FnMut(&FieldExpr));

/// The visuals that lose their filter path when active relationship `r` is
/// deleted: when no other chain of active relationships joins its two
/// tables, those with fields on both sides (columns, hierarchy levels, and
/// measures by their home table). A heuristic: it does not follow the
/// measures' DAX, nor page and report filters.
fn path_dependents(doc: &Document, model: &Model, r: &Relationship) -> Vec<Dependent> {
    let mut out = Vec::new();
    if !r.is_active {
        return out;
    }
    let key = |s: &str| s.to_lowercase();
    let edges: Vec<(String, String)> = model
        .relationships
        .iter()
        .filter(|o| o.is_active && !std::ptr::eq(*o, r))
        .map(|o| (key(&o.from.table), key(&o.to.table)))
        .collect();
    let side = |start: &str| {
        let mut seen = std::collections::HashSet::from([key(start)]);
        let mut stack = vec![key(start)];
        while let Some(t) = stack.pop() {
            for (a, b) in &edges {
                let next = if *a == t {
                    b
                } else if *b == t {
                    a
                } else {
                    continue;
                };
                if seen.insert(next.clone()) {
                    stack.push(next.clone());
                }
            }
        }
        seen
    };
    let from = side(&r.from.table);
    if from.contains(&key(&r.to.table)) {
        return out;
    }
    let to = side(&r.to.table);
    for report in &doc.reports {
        for page in &report.pages {
            for visual in &page.visuals {
                let (mut on_from, mut on_to) = (false, false);
                visual.visit_fields(&mut |f| {
                    if let Some(entity) = f.entity() {
                        let entity = key(entity);
                        on_from |= from.contains(&entity);
                        on_to |= to.contains(&entity);
                    }
                });
                if on_from && on_to {
                    let location = format!(
                        "{} on page '{}' of report '{}'",
                        visual_label(visual),
                        page.display_name,
                        report.name
                    );
                    push(&mut out, &location, "filterPath");
                }
            }
        }
    }
    out
}

/// The report fields that use user hierarchy `table`[`name`], or only its
/// level `level`.
fn hierarchy_dependents(
    doc: &Document,
    table: &str,
    name: &str,
    level: Option<&str>,
) -> Dependents {
    fn uses(field: &FieldExpr, table: &str, name: &str, only: Option<&str>) -> bool {
        match field {
            FieldExpr::HierarchyLevel {
                entity,
                hierarchy,
                level,
                variation: None,
            } => {
                names_eq(entity, table)
                    && names_eq(hierarchy, name)
                    && only.is_none_or(|l| names_eq(level, l))
            }
            FieldExpr::Aggregation { expr, .. } => uses(expr, table, name, only),
            _ => false,
        }
    }
    let hit = |visit: FieldVisit<'_>| {
        let mut found = false;
        visit(&mut |f| found |= uses(f, table, name, level));
        found
    };
    let mut out = Dependents::default();
    for report in &doc.reports {
        let in_report = format!("report '{}'", report.name);
        if hit(&|f| report.filters.iter().for_each(|x| x.visit_fields(f))) {
            push(&mut out.dependents, &in_report, "filters");
        }
        for page in &report.pages {
            let on_page = format!("page '{}' of {in_report}", page.display_name);
            if hit(&|f| page.filters.iter().for_each(|x| x.visit_fields(f))) {
                push(&mut out.dependents, &on_page, "filters");
            }
            for visual in &page.visuals {
                if hit(&|f| visual.visit_fields(f)) {
                    let location = format!("{} on {on_page}", visual_label(visual));
                    push(&mut out.dependents, &location, "fields");
                }
            }
        }
    }
    out
}

fn visual_label(visual: &Visual) -> String {
    let kind = if visual.visual_type.is_empty() {
        "group".to_owned()
    } else {
        visual.visual_type.clone()
    };
    format!("visual '{}' ({kind})", visual.name)
}

fn push(out: &mut Vec<Dependent>, location: &str, property: &str) {
    out.push(Dependent {
        location: location.to_owned(),
        property: property.to_owned(),
    });
}

#[cfg(test)]
mod tests {
    use pbi_model::{
        Column, ColumnRef, DataType, FieldExpr, Hierarchy, Level, Measure, Page, Projection,
        Relationship, Report, Table,
    };

    use super::*;

    fn doc() -> Document {
        let mut orders = Table::new("Orders");
        let mut month = Column::data("Month", DataType::String);
        month.sort_by_column = Some("Month No".into());
        orders.columns = vec![
            Column::data("Store ID", DataType::String),
            Column::data("Line Amount", DataType::Double),
            month,
            Column::data("Month No", DataType::Int64),
        ];
        orders.hierarchies = vec![Hierarchy {
            name: "Calendar".into(),
            levels: vec![Level {
                name: "Month".into(),
                column: "Month".into(),
                ..Level::default()
            }],
            ..Hierarchy::default()
        }];
        orders.measures = vec![
            Measure::new("Total Sales", "SUM ( Orders[Line Amount] )"),
            Measure::new("Twice", "[Total Sales] * 2"),
            Measure::new("Broken", "SUM([Total Sales]"),
            Measure::new("Unrelated", "1"),
        ];
        let mut stores = Table::new("Stores");
        stores.columns = vec![
            Column::data("Store ID", DataType::String),
            Column::calculated("Share", DataType::Double, "[Total Sales] / 2"),
        ];
        let card = |name: &str, field: FieldExpr| pbi_model::Visual {
            name: name.into(),
            visual_type: "card".into(),
            projections: vec![Projection {
                role: "Values".into(),
                field,
                query_ref: "q".into(),
                native_query_ref: None,
                display_name: None,
                active: None,
                extra: pbi_model::PropertyBag::default(),
            }],
            ..pbi_model::Visual::default()
        };
        let measure = |name: &str| FieldExpr::Measure {
            entity: "Orders".into(),
            property: name.into(),
        };
        let mut doc = Document {
            model: Some(Model {
                tables: vec![orders, stores],
                relationships: vec![Relationship {
                    from: ColumnRef::new("Orders", "Store ID"),
                    to: ColumnRef::new("Stores", "Store ID"),
                    ..Relationship::default()
                }],
                ..Model::default()
            }),
            reports: vec![Report {
                name: "Sales".into(),
                pages: vec![Page {
                    display_name: "Overview".into(),
                    visuals: vec![
                        card("card1", measure("Total Sales")),
                        card("card2", measure("Unrelated")),
                    ],
                    ..Page::default()
                }],
                ..Report::default()
            }],
            ..Document::default()
        };
        doc.assign_ids();
        doc
    }

    fn locations(found: &Dependents) -> Vec<(&str, &str)> {
        found
            .dependents
            .iter()
            .map(|d| (d.location.as_str(), d.property.as_str()))
            .collect()
    }

    #[test]
    fn function_dependents_are_the_dax_that_calls_it() {
        let mut d = doc();
        let model = d.model.as_mut().unwrap();
        model.functions = vec![
            pbi_model::Function::new("Sales.Net", "(x) => x * 0.9"),
            pbi_model::Function::new("Gross", "(x) => sales.net(x) / 0.9"),
            pbi_model::Function::new("Lone", "() => 1"),
        ];
        model.tables[0]
            .measures
            .push(Measure::new("Net", "SALES.NET([Total Sales])"));
        model.tables[0]
            .measures
            .push(Measure::new("Half", "Sales.Net( [Total"));
        model.tables[1].columns.push(Column::calculated(
            "Net Share",
            DataType::Double,
            "Sales.Net([Total Sales]) / 2",
        ));
        d.assign_ids();
        let id = |name: &str| d.model.as_ref().unwrap().function(name).unwrap().id;
        let found = object_dependents(&d, id("Sales.Net")).unwrap();
        assert_eq!(
            locations(&found),
            [
                ("measure 'Orders'[Net]", "expression"),
                ("column 'Stores'[Net Share]", "expression"),
                ("function 'Gross'", "expression"),
            ]
        );
        assert_eq!(found.dependents[2].kind(), "function");
        assert_eq!(found.warnings.len(), 1, "{found:#?}");
        assert!(found.warnings[0].contains("'Orders'[Half]"));
        assert_eq!(delete_dependents(&d, id("Sales.Net")).unwrap(), found);
        assert_eq!(
            object_dependents(&d, id("Lone")).unwrap(),
            Dependents::default()
        );
    }

    #[test]
    fn function_dependents_include_selection_expressions_and_detail_rows() {
        use pbi_model::{CalculationGroup, CalculationGroupExpression, PropValue};
        let mut d = doc();
        let model = d.model.as_mut().unwrap();
        model.functions = vec![pbi_model::Function::new("Pct", "(x) => x / 100")];
        let mut selection = CalculationGroupExpression::new("Pct ( SELECTEDMEASURE () )");
        selection.format_string_definition = Some("IF ( Pct ( 1 ) > 0, \"0%\" )".into());
        let mut group = Table::new("Scenarios");
        group.calculation_group = Some(Box::new(CalculationGroup {
            multiple_or_empty_selection_expression: Some(selection),
            no_selection_expression: Some(CalculationGroupExpression::new("PCT ( 5 )")),
            ..CalculationGroup::default()
        }));
        model.tables.push(group);
        model.tables[0].extra.insert(
            "defaultDetailRowsDefinition".into(),
            PropValue::Expression("FILTER ( Orders, Orders[Line Amount] > Pct ( 5 ) )".into()),
        );
        d.assign_ids();
        let pct = d.model.as_ref().unwrap().function("Pct").unwrap().id;
        assert_eq!(
            locations(&object_dependents(&d, pct).unwrap()),
            [
                ("table 'Orders'", "defaultDetailRowsDefinition"),
                (
                    "calculation group 'Scenarios'",
                    "multipleOrEmptySelectionExpression"
                ),
                (
                    "calculation group 'Scenarios'",
                    "multipleOrEmptySelectionExpression.formatStringDefinition"
                ),
                ("calculation group 'Scenarios'", "noSelectionExpression"),
            ]
        );
    }

    #[test]
    fn what_a_function_body_uses_lists_the_function_and_its_callers() {
        let mut d = doc();
        let model = d.model.as_mut().unwrap();
        model.functions = vec![
            pbi_model::Function::new("Scaled", "(Orders) => [Total Sales] * Orders"),
            pbi_model::Function::new("Doubled", "() => Scaled ( 2 )"),
        ];
        model.tables[0]
            .measures
            .push(Measure::new("Double Sales", "Doubled ()"));
        d.assign_ids();
        let model = d.model.as_ref().unwrap();
        let total = model.measure("Orders", "Total Sales").unwrap().id;
        let found = locations(&delete_dependents(&d, total).unwrap())
            .into_iter()
            .map(|(l, _)| l.to_owned())
            .collect::<Vec<_>>();
        for expected in [
            "function 'Scaled'",
            "function 'Doubled'",
            "measure 'Orders'[Double Sales]",
        ] {
            assert!(found.iter().any(|l| l == expected), "{found:?}");
        }
        // A parameter named like a table is not the table.
        let orders = model.table("Orders").unwrap().id;
        let found = object_dependents(&d, orders).unwrap();
        assert!(
            !found
                .dependents
                .iter()
                .any(|d| d.location.starts_with("function")),
            "{found:#?}"
        );
    }

    #[test]
    fn measure_dependents_cover_dax_and_report_fields() {
        let d = doc();
        let total = d
            .model
            .as_ref()
            .unwrap()
            .measure("Orders", "Total Sales")
            .unwrap()
            .id;
        let found = object_dependents(&d, total).unwrap();
        assert_eq!(
            locations(&found),
            [
                ("measure 'Orders'[Twice]", "expression"),
                ("column 'Stores'[Share]", "expression"),
                (
                    "visual 'card1' (card) on page 'Overview' of report 'Sales'",
                    "fields"
                ),
            ]
        );
        assert_eq!(found.warnings.len(), 1, "{found:#?}");
        assert!(found.warnings[0].contains("'Orders'[Broken]"));
        assert!(found.warnings[0].contains("may refer to it"));

        let unrelated = d
            .model
            .as_ref()
            .unwrap()
            .measure("Orders", "Twice")
            .unwrap()
            .id;
        assert_eq!(
            object_dependents(&d, unrelated).unwrap(),
            Dependents::default()
        );
    }

    #[test]
    fn column_and_table_dependents_include_model_structure() {
        let d = doc();
        let model = d.model.as_ref().unwrap();
        let month = model.column("Orders", "Month No").unwrap().id;
        let found = object_dependents(&d, month).unwrap();
        assert_eq!(
            locations(&found),
            [("column 'Orders'[Month]", "sortByColumn")]
        );
        let month = model.column("Orders", "Month").unwrap().id;
        assert_eq!(
            locations(&object_dependents(&d, month).unwrap()),
            [("level 'Orders'[Calendar].[Month]", "column")]
        );
        let stores = model.table("Stores").unwrap().id;
        assert_eq!(
            locations(&object_dependents(&d, stores).unwrap()),
            [(
                "relationship 'Orders'[Store ID] → 'Stores'[Store ID]",
                "toColumn"
            )]
        );
        let page = d.reports[0].pages[0].id;
        assert!(matches!(
            object_dependents(&d, page),
            Err(CommandError::Unsupported {
                operation: "dependents",
                ..
            })
        ));
    }

    #[test]
    fn delete_dependents_leave_out_what_goes_with_a_table() {
        let d = doc();
        let model = d.model.as_ref().unwrap();
        let orders = model.table("Orders").unwrap().id;
        // Orders' own measures and its relationship go with it; Stores[Share]
        // uses its measure [Total Sales] without naming the table.
        let found = delete_dependents(&d, orders).unwrap();
        assert_eq!(
            locations(&found),
            [
                (
                    "visual 'card1' (card) on page 'Overview' of report 'Sales'",
                    "fields"
                ),
                (
                    "visual 'card2' (card) on page 'Overview' of report 'Sales'",
                    "fields"
                ),
                ("column 'Stores'[Share]", "expression"),
            ]
        );
        assert_eq!(
            found.warnings,
            Vec::<String>::new(),
            "Orders[Broken] goes too"
        );
        // Measures: the same as object_dependents.
        let twice = model.measure("Orders", "Total Sales").unwrap().id;
        assert_eq!(
            delete_dependents(&d, twice).unwrap(),
            object_dependents(&d, twice).unwrap()
        );
    }

    #[test]
    fn delete_dependents_of_a_column_leave_out_the_structure_that_goes_with_it() {
        let mut d = doc();
        let month = d
            .model
            .as_ref()
            .unwrap()
            .column("Orders", "Month")
            .unwrap()
            .id;
        // The level (and with it the one-level hierarchy) goes with the
        // column; the report fields on it break.
        assert_eq!(
            locations(&object_dependents(&d, month).unwrap()),
            [("level 'Orders'[Calendar].[Month]", "column")]
        );
        assert_eq!(delete_dependents(&d, month).unwrap(), Dependents::default());
        d.reports[0].pages[0].visuals[1].projections[0].field = FieldExpr::HierarchyLevel {
            entity: "Orders".into(),
            hierarchy: "Calendar".into(),
            level: "Month".into(),
            variation: None,
        };
        assert_eq!(
            locations(&delete_dependents(&d, month).unwrap()),
            [(
                "visual 'card2' (card) on page 'Overview' of report 'Sales'",
                "fields"
            )]
        );
        let found = object_dependents(&d, month).unwrap();
        assert_eq!(
            found
                .dependents
                .iter()
                .map(Dependent::kind)
                .collect::<Vec<_>>(),
            ["level"]
        );
    }

    #[test]
    fn dependent_kinds_follow_their_location() {
        let kind = |location: &str, property: &str| {
            Dependent {
                location: location.into(),
                property: property.into(),
            }
            .kind()
        };
        assert_eq!(kind("measure 'T'[M]", "expression"), "measure");
        assert_eq!(kind("column 'T'[C]", "expression"), "calculatedColumn");
        assert_eq!(kind("column 'T'[C]", "sortByColumn"), "sortBy");
        assert_eq!(kind("calculated column 'T'[C]", "sortByColumn"), "sortBy");
        assert_eq!(
            kind("calculated table 'T'", "expression"),
            "calculatedTable"
        );
        assert_eq!(
            kind("calculation item 'T'[I]", "expression"),
            "calculationItem"
        );
        assert_eq!(kind("role 'R' on 'T'", "filterExpression"), "role");
        assert_eq!(
            kind("report-level measure 'T'[M] of report 'R'", "table"),
            "reportMeasure"
        );
        assert_eq!(kind("report 'R'", "filters"), "reportFilter");
        assert_eq!(kind("page 'P' of report 'R'", "filters"), "pageFilter");
        assert_eq!(
            kind("visual 'v' (card) on page 'P' of report 'R'", "fields"),
            "visual"
        );
        assert_eq!(
            kind("relationship 'A'[x] → 'B'[y]", "fromColumn"),
            "relationship"
        );
        assert_eq!(kind("level 'T'[H].[L]", "column"), "level");
        assert_eq!(kind("derived column 'T'[C]", "expression"), "derivedColumn");
        assert_eq!(kind("something else", "x"), "other");
    }
    #[test]
    fn report_level_measures_are_dependents() {
        let mut d = doc();
        d.reports[0].measures.push(pbi_model::ReportMeasure {
            table: "Orders".into(),
            name: "Per Line".into(),
            expression: "DIVIDE([Total Sales], COUNTROWS(Orders))".into(),
            ..pbi_model::ReportMeasure::default()
        });
        let model = d.model.as_ref().unwrap();
        let location = "report-level measure 'Orders'[Per Line] of report 'Sales'";
        let total = model.measure("Orders", "Total Sales").unwrap().id;
        assert!(
            locations(&object_dependents(&d, total).unwrap()).contains(&(location, "expression"))
        );
        // It stays in the report when its table is deleted.
        let orders = model.table("Orders").unwrap().id;
        let found = delete_dependents(&d, orders).unwrap();
        let found = locations(&found);
        assert!(found.contains(&(location, "expression")), "{found:?}");
        assert!(found.contains(&(location, "table")), "{found:?}");
        let stores = model.table("Stores").unwrap().id;
        let found = object_dependents(&d, stores).unwrap();
        assert!(!locations(&found).iter().any(|(l, _)| *l == location));
    }

    #[test]
    fn relationship_dependents_are_the_dax_that_names_both_ends() {
        let mut d = doc();
        let model = d.model.as_mut().unwrap();
        model.tables[0].measures.extend([
            Measure::new(
                "Via",
                "CALCULATE ( [Total Sales], USERELATIONSHIP ( Stores[Store ID], 'Orders'[store id] ) )",
            ),
            Measure::new(
                "Both",
                "CALCULATE ( [Total Sales], CROSSFILTER ( Orders[Store ID], Stores[Store ID], BOTH ) )",
            ),
            // Names both columns but not in a relationship function.
            Measure::new(
                "Count",
                "COUNTROWS ( Orders ) + DISTINCTCOUNT ( Stores[Store ID] ) + MAX ( Orders[Store ID] )",
            ),
            Measure::new(
                "Other",
                "CALCULATE ( 1, USERELATIONSHIP ( Orders[Month No], Stores[Store ID] ) )",
            ),
            Measure::new(
                "Typo",
                "CALCULATE ( 1, USERELATIONSHIP ( Orders[Store ID], Stores[Store ID] )",
            ),
        ]);
        d.assign_ids();
        let relationship = d.model.as_ref().unwrap().relationships[0].id;
        let found = object_dependents(&d, relationship).unwrap();
        assert_eq!(
            locations(&found),
            [
                ("measure 'Orders'[Via]", "expression"),
                ("measure 'Orders'[Both]", "expression"),
            ]
        );
        assert_eq!(found.warnings.len(), 1, "{found:#?}");
        assert!(found.warnings[0].starts_with("measure 'Orders'[Typo] expression does not parse"));

        // A relationship whose column is gone has no DAX dependents.
        d.model.as_mut().unwrap().relationships[0].from.column = "Gone".into();
        assert_eq!(
            object_dependents(&d, relationship).unwrap(),
            Dependents::default()
        );
    }

    #[test]
    fn hierarchy_dependents_are_the_report_fields_on_its_levels() {
        let mut d = doc();
        let level = |hierarchy: &str| FieldExpr::HierarchyLevel {
            entity: "orders".into(),
            hierarchy: hierarchy.into(),
            level: "Month".into(),
            variation: None,
        };
        let page = &mut d.reports[0].pages[0];
        page.visuals[0].projections[0].field = level("calendar");
        page.visuals[1].projections[0].field = level("Other");
        let calendar = d.model.as_ref().unwrap().tables[0].hierarchies[0].id;
        assert_eq!(
            locations(&object_dependents(&d, calendar).unwrap()),
            [(
                "visual 'card1' (card) on page 'Overview' of report 'Sales'",
                "fields"
            )]
        );
        assert_eq!(
            delete_dependents(&d, calendar).unwrap(),
            object_dependents(&d, calendar).unwrap()
        );
        // A level: the fields on that level only.
        let month = d.model.as_ref().unwrap().tables[0].hierarchies[0].levels[0].id;
        assert_eq!(
            object_dependents(&d, month).unwrap(),
            object_dependents(&d, calendar).unwrap()
        );
        if let FieldExpr::HierarchyLevel { level, .. } =
            &mut d.reports[0].pages[0].visuals[0].projections[0].field
        {
            *level = "Quarter".into();
        }
        assert_eq!(object_dependents(&d, month).unwrap(), Dependents::default());
        assert_eq!(object_dependents(&d, calendar).unwrap().dependents.len(), 1);
    }

    #[test]
    fn relationship_dependents_include_visuals_that_lose_their_filter_path() {
        let mut d = doc();
        let visual = &mut d.reports[0].pages[0].visuals[0];
        let mut by_store = visual.projections[0].clone();
        by_store.field = FieldExpr::column("stores", "Store ID");
        visual.projections.push(by_store);
        let relationship = d.model.as_ref().unwrap().relationships[0].id;
        assert_eq!(
            locations(&object_dependents(&d, relationship).unwrap()),
            [(
                "visual 'card1' (card) on page 'Overview' of report 'Sales'",
                "filterPath"
            )]
        );
        // Another active path between the two tables keeps the filter.
        let mut other = d.clone();
        other
            .model
            .as_mut()
            .unwrap()
            .relationships
            .push(Relationship {
                from: ColumnRef::new("Stores", "Share"),
                to: ColumnRef::new("Orders", "Month No"),
                ..Relationship::default()
            });
        other.assign_ids();
        assert_eq!(
            object_dependents(&other, relationship).unwrap(),
            Dependents::default()
        );
        // An inactive relationship filters nothing by default.
        d.model.as_mut().unwrap().relationships[0].is_active = false;
        assert_eq!(
            object_dependents(&d, relationship).unwrap(),
            Dependents::default()
        );
    }
}
