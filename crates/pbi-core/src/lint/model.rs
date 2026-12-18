//! Semantic-model checks: DAX (LINT007/LINT008), relationships
//! (LINT009/LINT010), query groups (LINT011), M references (LINT013) and
//! column references inside the model (LINT017), measure format strings
//! (LINT018), circular sortByColumn dependencies (LINT019), active
//! relationships between the same tables (LINT020) or along a second filter
//! path (LINT021) and visible measures in hidden tables (LINT023).

use pbi_model::filter_paths::{FilterEdge, ambiguous_path, filter_edges};
use pbi_model::{
    ColumnRef, DataType, ExpressionKind, Model, ObjectId, Origin, PartitionSource, Relationship,
    Severity, Table, dax_column_ref, dax_table_ref,
};

use super::m::Globals;
use super::{ExprSite, Finding, LineBase, Sink, dax, m, rules, suggest};

pub(crate) fn check_model(sink: &mut Sink<'_>, model: &Model) {
    let globals = Globals::new(model);
    for t in &model.tables {
        check_table(sink, model, &globals, t);
    }
    for e in &model.expressions {
        let site = ExprSite {
            what: format!("expression `{}`", e.name),
            expression: &e.expression,
            origin: e.origin.as_ref(),
            line_base: LineBase::Declaration,
            object: e.id,
        };
        if e.kind == ExpressionKind::M {
            m::check(sink, &globals, &site);
        }
        query_group(
            sink,
            model,
            e.query_group.as_deref(),
            &site.what,
            e.origin.as_ref(),
            e.id,
        );
    }
    for role in &model.roles {
        for p in &role.table_permissions {
            let what = format!("role `{}` filter on `{}`", role.name, p.table);
            if model.table(&p.table).is_none() {
                sink.push(
                    Finding::new(
                        rules::DAX_REF,
                        Severity::Error,
                        format!("{what}: unknown table `{}`", dax_table_ref(&p.table)),
                    )
                    .at(role.origin.clone())
                    .on(p.id)
                    .suggest(suggest::table(model, &p.table)),
                );
            }
            if let Some(expr) = &p.filter_expression {
                let site = ExprSite {
                    what,
                    expression: expr,
                    origin: role.origin.as_ref(),
                    line_base: LineBase::Unknown,
                    object: p.id,
                };
                dax::check(sink, model, &site);
            }
        }
    }
    for r in &model.relationships {
        check_relationship(sink, model, r);
    }
    let duplicates = check_active_relationships(sink, &model.relationships);
    check_ambiguous_paths(sink, model, &duplicates);
}

fn check_table(sink: &mut Sink<'_>, model: &Model, globals: &Globals<'_>, t: &Table) {
    for measure in t.measures.iter().filter(|m| t.is_hidden && !m.is_hidden) {
        sink.push(
            Finding::new(
                rules::MEASURE_IN_HIDDEN_TABLE,
                Severity::Info,
                format!(
                    "measure `{}` is visible but its table `{}` is hidden, so the field list does not show it",
                    dax_column_ref(&t.name, &measure.name),
                    t.name
                ),
            )
            .at(measure.origin.clone())
            .on(measure.id)
            .suggest(Some(format!(
                "hide the measure too, or move it to a visible table (or show `{}`)",
                t.name
            ))),
        );
    }
    for measure in &t.measures {
        let site = ExprSite {
            what: format!("measure `{}`", dax_column_ref(&t.name, &measure.name)),
            expression: &measure.expression,
            origin: measure.origin.as_ref(),
            line_base: LineBase::Declaration,
            object: measure.id,
        };
        dax::check(sink, model, &site);
        if measure
            .format_string
            .as_deref()
            .is_some_and(|f| !f.is_empty())
            && measure.format_string_definition().is_some()
        {
            sink.push(
                Finding::new(
                    rules::MEASURE_FORMAT,
                    Severity::Error,
                    format!(
                        "{} has both `formatString` and `formatStringDefinition`; Power BI Desktop refuses to load the model",
                        site.what
                    ),
                )
                .at(measure.origin.clone())
                .on(measure.id)
                .suggest(Some(
                    "remove `formatString`; the dynamic format string replaces it".into(),
                )),
            );
        }
    }
    for c in &t.columns {
        if let Some(expr) = c.expression() {
            let site = ExprSite {
                what: format!("calculated column `{}`", dax_column_ref(&t.name, &c.name)),
                expression: expr,
                origin: c.origin.as_ref(),
                line_base: LineBase::Declaration,
                object: c.id,
            };
            dax::check(sink, model, &site);
        }
        if let Some(sort_by) = c.sort_by_column.as_deref() {
            if t.column(sort_by).is_none() {
                sink.push(
                    Finding::new(
                        rules::MODEL_COLUMN_REF,
                        Severity::Error,
                        format!(
                            "column `{}` sorts by `{}`, which does not exist",
                            dax_column_ref(&t.name, &c.name),
                            dax_column_ref(&t.name, sort_by)
                        ),
                    )
                    .at(c.origin.clone())
                    .on(c.id)
                    .suggest(column_suggestion(t, sort_by)),
                );
            } else if pbi_model::names_eq(sort_by, &c.name) {
                sink.push(
                    Finding::new(
                        rules::CIRCULAR_SORT_BY,
                        Severity::Error,
                        format!(
                            "column `{}` sorts by itself",
                            dax_column_ref(&t.name, &c.name)
                        ),
                    )
                    .at(c.origin.clone())
                    .on(c.id)
                    .suggest(Some(format!(
                        "remove `sortByColumn` on `{}`",
                        dax_column_ref(&t.name, &c.name)
                    ))),
                );
            } else if let Some(cycle) = t.sort_by_cycle(&c.name, sort_by) {
                let cycle_str = cycle
                    .iter()
                    .map(|name| dax_column_ref(&t.name, name))
                    .collect::<Vec<_>>()
                    .join(" → ");
                sink.push(
                    Finding::new(
                        rules::CIRCULAR_SORT_BY,
                        Severity::Error,
                        format!("circular sortByColumn dependency: {cycle_str}"),
                    )
                    .at(c.origin.clone())
                    .on(c.id)
                    .suggest(Some(format!(
                        "remove `sortByColumn` on `{}` or break the cycle",
                        dax_column_ref(&t.name, &c.name)
                    ))),
                );
            }
        }
    }
    for h in &t.hierarchies {
        for level in &h.levels {
            if level.column.is_empty() || t.column(&level.column).is_some() {
                continue;
            }
            sink.push(
                Finding::new(
                    rules::MODEL_COLUMN_REF,
                    Severity::Error,
                    format!(
                        "hierarchy `{}` level `{}` uses column `{}`, which does not exist",
                        h.name,
                        level.name,
                        dax_column_ref(&t.name, &level.column)
                    ),
                )
                .at(h.origin.clone())
                .on(level.id)
                .suggest(column_suggestion(t, &level.column)),
            );
        }
    }
    for p in &t.partitions {
        let what = if t.partitions.len() == 1 && p.name == t.name {
            format!("partition of `{}`", t.name)
        } else {
            format!("partition `{}` of `{}`", p.name, t.name)
        };
        let site = |expression| ExprSite {
            what: what.clone(),
            expression,
            origin: p.origin.as_ref(),
            line_base: LineBase::Unknown,
            object: p.id,
        };
        match &p.source {
            PartitionSource::Calculated { expression } => {
                dax::check(sink, model, &site(expression));
            }
            PartitionSource::M { expression } => m::check(sink, globals, &site(expression)),
            _ => {}
        }
        query_group(
            sink,
            model,
            p.query_group.as_deref(),
            &what,
            p.origin.as_ref(),
            p.id,
        );
    }
}

fn column_suggestion(t: &Table, name: &str) -> Option<String> {
    suggest::closest(name, t.columns.iter().map(|c| c.name.as_str()))
        .map(|c| format!("did you mean `{}`?", dax_column_ref(&t.name, c)))
}

fn query_group(
    sink: &mut Sink<'_>,
    model: &Model,
    group: Option<&str>,
    what: &str,
    origin: Option<&Origin>,
    object: ObjectId,
) {
    let Some(group) = group else {
        return;
    };
    if model.query_group(group).is_some() {
        return;
    }
    let suggestion = suggest::closest(group, model.query_groups.iter().map(|g| g.folder.as_str()))
        .map(|g| format!("did you mean `{g}`?"))
        .or_else(|| Some(format!("add `queryGroup '{group}'` to model.tmdl")));
    sink.push(
        Finding::new(
            rules::QUERY_GROUP_REF,
            Severity::Error,
            format!("{what} is in query group `{group}`, which is not defined (deploys fail)"),
        )
        .at(origin.cloned())
        .on(object)
        .suggest(suggestion),
    );
}

fn check_relationship(sink: &mut Sink<'_>, model: &Model, r: &Relationship) {
    let name = relationship_label(r);
    let mut resolved = Vec::new();
    for (end, side) in [(&r.from, "from"), (&r.to, "to")] {
        match resolve_end(model, end) {
            Ok(dt) => resolved.push(dt),
            Err((message, suggestion)) => sink.push(
                Finding::new(
                    rules::RELATIONSHIP_REF,
                    Severity::Error,
                    format!("relationship `{name}` {side}Column: {message}"),
                )
                .at(r.origin.clone())
                .on(r.id)
                .suggest(suggestion),
            ),
        }
    }
    if let [from, to] = resolved.as_slice()
        && concrete(from)
        && concrete(to)
        && from != to
    {
        sink.push(
            Finding::new(
                rules::RELATIONSHIP_TYPE,
                Severity::Warning,
                format!(
                    "relationship `{name}` joins `{}` ({}) to `{}` ({})",
                    dax_column_ref(&r.from.table, &r.from.column),
                    from.as_str(),
                    dax_column_ref(&r.to.table, &r.to.column),
                    to.as_str()
                ),
            )
            .at(r.origin.clone())
            .on(r.id)
            .suggest(Some("give both key columns the same data type".to_owned())),
        );
    }
}

fn concrete(dt: &DataType) -> bool {
    !matches!(
        dt,
        DataType::Automatic | DataType::Variant | DataType::Unknown(_)
    )
}

type EndError = (String, Option<String>);

fn resolve_end(model: &Model, end: &ColumnRef) -> Result<DataType, EndError> {
    let Some(t) = model.table(&end.table) else {
        return Err((
            format!("table `{}` does not exist", end.table),
            suggest::table(model, &end.table),
        ));
    };
    match t.column(&end.column) {
        Some(c) => Ok(c.data_type.clone()),
        None => Err((
            format!(
                "column `{}` does not exist",
                dax_column_ref(&t.name, &end.column)
            ),
            column_suggestion(t, &end.column),
        )),
    }
}

/// LINT020; returns the relationships it flagged.
fn check_active_relationships(
    sink: &mut Sink<'_>,
    relationships: &[Relationship],
) -> Vec<ObjectId> {
    let mut flagged = Vec::new();
    let mut seen_active: Vec<&Relationship> = Vec::new();
    for r in relationships {
        if !r.is_active || r.from.table.is_empty() || r.to.table.is_empty() {
            continue;
        }
        let same_tables = |o: &Relationship| {
            (pbi_model::names_eq(&r.from.table, &o.from.table)
                && pbi_model::names_eq(&r.to.table, &o.to.table))
                || (pbi_model::names_eq(&r.from.table, &o.to.table)
                    && pbi_model::names_eq(&r.to.table, &o.from.table))
        };
        if let Some(other) = seen_active.iter().find(|o| same_tables(o)) {
            let r_name = relationship_label(r);
            let other_name = relationship_label(other);
            sink.push(
                Finding::new(
                    rules::MULTIPLE_ACTIVE_RELATIONSHIPS,
                    Severity::Error,
                    format!(
                        "multiple active relationships between `{}` and `{}`: `{r_name}` and `{other_name}` are both active",
                        r.from.table, r.to.table
                    ),
                )
                .at(r.origin.clone())
                .on(r.id)
                .suggest(Some(format!(
                    "deactivate `{r_name}` or `{other_name}`"
                ))),
            );
            flagged.push(r.id);
        } else {
            seen_active.push(r);
        }
    }
    flagged
}

/// LINT021: takes the active relationships in model order and flags one
/// that lets a table filter another the earlier ones already connect (as
/// Power BI Desktop refuses to activate it). A flagged relationship is left
/// out of the paths the later ones are checked against; the relationships
/// LINT020 flags (and ones with a missing table) are skipped.
fn check_ambiguous_paths(sink: &mut Sink<'_>, model: &Model, skip: &[ObjectId]) {
    if !sink.enabled(rules::AMBIGUOUS_PATHS) {
        return;
    }
    let display = |key: &str| {
        model
            .tables
            .iter()
            .find(|t| pbi_model::names::name_key(&t.name) == key)
            .map_or_else(|| key.to_owned(), |t| t.name.clone())
    };
    let describe = |rels: &[ObjectId]| {
        rels.iter()
            .filter_map(|id| model.relationships.iter().find(|o| o.id == *id))
            .map(|r| format!("`{}`", relationship_label(r)))
            .collect::<Vec<_>>()
            .join(" then ")
    };
    let mut graph: Vec<FilterEdge> = Vec::new();
    for r in &model.relationships {
        if !r.is_active
            || skip.contains(&r.id)
            || model.table(&r.from.table).is_none()
            || model.table(&r.to.table).is_none()
        {
            continue;
        }
        let edges = filter_edges(r);
        let Some(found) = ambiguous_path(&graph, r.id, &edges) else {
            graph.extend(edges);
            continue;
        };
        let name = relationship_label(r);
        sink.push(
            Finding::new(
                rules::AMBIGUOUS_PATHS,
                Severity::Error,
                format!(
                    "active relationship `{name}` lets `{}` filter `{}` along two paths: through {} and through {}",
                    display(&found.source),
                    display(&found.target),
                    describe(&found.through),
                    describe(&found.existing)
                ),
            )
            .at(r.origin.clone())
            .on(r.id)
            .suggest(Some(format!(
                "deactivate `{name}` or a relationship of the other path (USERELATIONSHIP can still use it)"
            ))),
        );
    }
}

fn relationship_label(r: &Relationship) -> String {
    if r.name.is_empty() {
        format!(
            "{} → {}",
            dax_column_ref(&r.from.table, &r.from.column),
            dax_column_ref(&r.to.table, &r.to.column)
        )
    } else {
        r.name.clone()
    }
}
