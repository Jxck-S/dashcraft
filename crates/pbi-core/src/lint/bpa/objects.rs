// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
//! A Tabular-Object-Model-like view of a [`Model`]: object handles, rule scopes, the DAX
//! dependency graph in both directions, and the names each object kind goes by.
//!
//! Rule expressions use TOM property names, which are the TMSL names. The view therefore reads
//! properties from the model's TMSL form (`pbi_tmsl::to_json`, unknown properties included) and
//! keeps the typed [`Model`] for what needs it (DAX type inference). Handles are positions in the
//! TMSL collections, which the writer emits in model order.

use std::collections::{HashMap, HashSet};

use pbi_dax::{ExprKind, Reference, parse_expression, reference_sites};
use pbi_model::Model;
use serde_json::Value;

/// A handle to one model object (positions in the model's collections).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Obj {
    Model,
    Database,
    Table(usize),
    Column(usize, usize),
    Measure(usize, usize),
    /// The KPI of a measure (table, measure).
    Kpi(usize, usize),
    Relationship(usize),
    Partition(usize, usize),
    Expression(usize),
    Role(usize),
    /// Role, index in its table permissions.
    TablePermission(usize, usize),
    Hierarchy(usize, usize),
    /// Table, hierarchy, level.
    Level(usize, usize, usize),
    CalculationItem(usize, usize),
    /// Index in the model's `dataSources`.
    DataSource(usize),
    /// Index in the model's `perspectives`.
    Perspective(usize),
    /// Index in the model's `cultures`.
    Culture(usize),
}

/// Rule scopes (the Best Practice Analyzer `Scope` names).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Model,
    Table,
    CalculatedTable,
    CalculationGroup,
    DataColumn,
    CalculatedColumn,
    CalculatedTableColumn,
    Measure,
    Kpi,
    Hierarchy,
    Level,
    Relationship,
    Partition,
    NamedExpression,
    ModelRole,
    TablePermission,
    CalculationItem,
    ProviderDataSource,
    StructuredDataSource,
    Perspective,
    Culture,
}

impl Scope {
    pub(crate) fn parse(name: &str) -> Option<Scope> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "model" => Scope::Model,
            "table" => Scope::Table,
            "calculatedtable" => Scope::CalculatedTable,
            "calculationgroup" => Scope::CalculationGroup,
            "datacolumn" => Scope::DataColumn,
            "calculatedcolumn" => Scope::CalculatedColumn,
            "calculatedtablecolumn" => Scope::CalculatedTableColumn,
            "measure" => Scope::Measure,
            "kpi" => Scope::Kpi,
            "hierarchy" => Scope::Hierarchy,
            "level" => Scope::Level,
            "relationship" | "singlecolumnrelationship" => Scope::Relationship,
            "partition" => Scope::Partition,
            "namedexpression" => Scope::NamedExpression,
            "modelrole" => Scope::ModelRole,
            "tablepermission" => Scope::TablePermission,
            "calculationitem" => Scope::CalculationItem,
            "providerdatasource" => Scope::ProviderDataSource,
            "structureddatasource" => Scope::StructuredDataSource,
            "perspective" => Scope::Perspective,
            "culture" => Scope::Culture,
            _ => return None,
        })
    }
}

/// What a column is (TOM `ColumnType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColumnKind {
    Data,
    Calculated,
    CalculatedTableColumn,
    RowNumber,
}

/// The items of the JSON array `key` of `v` (empty when absent).
pub(crate) fn list<'a>(v: Option<&'a Value>, key: &str) -> &'a [Value] {
    v.and_then(|v| v.get(key))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The JSON string `key` of `v` (empty when absent or not a string).
pub(crate) fn str_of<'a>(v: Option<&'a Value>, key: &str) -> &'a str {
    v.and_then(|v| v.get(key))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// A JSON string, or an array of lines joined (TMSL splits long text into lines).
pub(crate) fn json_string(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Array(lines) => Some(
            lines
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

/// Whether the JSON object's `name` is `name` (case-insensitive).
pub(crate) fn named(v: &Value, name: &str) -> bool {
    v.get("name")
        .and_then(Value::as_str)
        .is_some_and(|n| n.eq_ignore_ascii_case(name))
}

fn find_named(items: &[Value], name: &str) -> Option<usize> {
    items.iter().position(|x| named(x, name))
}

fn eq_text(v: Option<&Value>, want: &str) -> bool {
    v.and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case(want))
}

/// Whether a data source is a structured (Power Query) one.
pub(crate) fn is_structured(ds: &Value) -> bool {
    eq_text(ds.get("type"), "structured")
}

pub(crate) fn is_calculation_group(t: &Value) -> bool {
    t.get("calculationGroup").is_some_and(Value::is_object)
}

/// The DAX definition of a calculated table: its `calculated` partition's expression.
pub(crate) fn calculated_table_expression(t: &Value) -> Option<String> {
    list(Some(t), "partitions").iter().find_map(|p| {
        let source = p.get("source")?;
        eq_text(source.get("type"), "calculated").then(|| json_string(source.get("expression")))?
    })
}

pub(crate) fn is_calculated_table(t: &Value) -> bool {
    calculated_table_expression(t).is_some()
}

/// A table with a DirectQuery partition.
pub(crate) fn is_direct_query(t: &Value) -> bool {
    list(Some(t), "partitions")
        .iter()
        .any(|p| eq_text(p.get("mode"), "directQuery"))
}

pub(crate) fn column_kind(t: &Value, c: &Value) -> ColumnKind {
    match c.get("type").and_then(Value::as_str) {
        Some(k) if k.eq_ignore_ascii_case("rowNumber") => ColumnKind::RowNumber,
        Some(k) if k.eq_ignore_ascii_case("calculated") => ColumnKind::Calculated,
        Some(k) if k.eq_ignore_ascii_case("calculatedTableColumn") => {
            ColumnKind::CalculatedTableColumn
        }
        Some(k) if k.eq_ignore_ascii_case("data") => ColumnKind::Data,
        _ if c.get("expression").is_some() => ColumnKind::Calculated,
        _ if is_calculated_table(t) => ColumnKind::CalculatedTableColumn,
        _ => ColumnKind::Data,
    }
}

pub(crate) fn is_row_number(c: &Value) -> bool {
    eq_text(c.get("type"), "rowNumber")
}

/// `'Table'` with quotes doubled.
pub(crate) fn quote_table(name: &str) -> String {
    format!("'{}'", name.replace('\'', "''"))
}

/// `[Name]` with closing brackets doubled.
pub(crate) fn bracket(name: &str) -> String {
    format!("[{}]", name.replace(']', "]]"))
}

/// One reference of a DAX expression to a model object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DaxRef {
    pub(crate) target: Obj,
    /// The reference names the table (`'Sales'[Amount]`, `Sales`).
    pub(crate) fully_qualified: bool,
}

pub(crate) struct ModelView<'m> {
    /// The typed model (DAX type inference).
    pub(crate) m: &'m Model,
    /// The model's TMSL form: the database object, with `model` inside.
    root: Value,
    /// What each object's DAX references directly (deduplicated, in source order).
    uses: HashMap<Obj, Vec<Obj>>,
    /// What references each object directly.
    used_by: HashMap<Obj, Vec<Obj>>,
}

impl<'m> ModelView<'m> {
    pub(crate) fn new(m: &'m Model) -> Self {
        let root = pbi_tmsl::to_json(m, &pbi_tmsl::WriteOptions::default());
        let mut view = ModelView {
            m,
            root,
            uses: HashMap::new(),
            used_by: HashMap::new(),
        };
        view.build_graph();
        view
    }

    fn build_graph(&mut self) {
        let mut sources: Vec<Obj> = Vec::new();
        for (ti, t) in self.tables().iter().enumerate() {
            sources.push(Obj::Table(ti));
            for (ci, c) in list(Some(t), "columns").iter().enumerate() {
                if !is_row_number(c) {
                    sources.push(Obj::Column(ti, ci));
                }
            }
            sources.extend((0..list(Some(t), "measures").len()).map(|mi| Obj::Measure(ti, mi)));
            sources
                .extend((0..self.calculation_items(ti).len()).map(|i| Obj::CalculationItem(ti, i)));
        }
        for (ri, r) in self.roles().iter().enumerate() {
            sources.extend(
                (0..list(Some(r), "tablePermissions").len()).map(|pi| Obj::TablePermission(ri, pi)),
            );
        }
        let mut uses = HashMap::new();
        let mut used_by: HashMap<Obj, Vec<Obj>> = HashMap::new();
        for o in sources {
            let mut targets: Vec<Obj> = Vec::new();
            for r in self.references(o) {
                if r.target != o && !targets.contains(&r.target) {
                    targets.push(r.target);
                }
            }
            // The columns of a calculated table exist only through its definition.
            if let Obj::Column(ti, _) = o
                && self.table(ti).is_some_and(is_calculated_table)
                && !targets.contains(&Obj::Table(ti))
            {
                targets.push(Obj::Table(ti));
            }
            for t in &targets {
                used_by.entry(*t).or_default().push(o);
            }
            if !targets.is_empty() {
                uses.insert(o, targets);
            }
        }
        self.uses = uses;
        self.used_by = used_by;
    }

    /// The DAX expressions of an object, with their home table and whether an unqualified
    /// `[Name]` prefers a home-table column (row context) over a measure.
    pub(crate) fn dax_texts(&self, o: Obj) -> Vec<(String, Option<String>, bool)> {
        let home = self
            .table_of(o)
            .map(|ti| self.table_name(ti).to_string())
            .filter(|n| !n.is_empty());
        let mut out = Vec::new();
        let j = self.json(o);
        match o {
            Obj::Measure(..) => out.extend(json_string(j.and_then(|v| v.get("expression")))),
            Obj::Column(..) => {
                if matches!(self.column_kind_of(o), Some(ColumnKind::Calculated)) {
                    out.extend(json_string(j.and_then(|v| v.get("expression"))));
                }
            }
            Obj::Table(_) => out.extend(j.and_then(calculated_table_expression)),
            Obj::CalculationItem(..) => {
                out.extend(json_string(j.and_then(|v| v.get("expression"))))
            }
            Obj::Kpi(..) => {
                for k in ["targetExpression", "statusExpression", "trendExpression"] {
                    out.extend(json_string(j.and_then(|v| v.get(k))));
                }
            }
            Obj::TablePermission(..) => {
                out.extend(json_string(j.and_then(|v| v.get("filterExpression"))));
            }
            _ => {}
        }
        let row_context = matches!(o, Obj::Column(..) | Obj::TablePermission(..));
        out.into_iter()
            .filter(|t| !t.trim().is_empty())
            .map(|t| (t, home.clone(), row_context))
            .collect()
    }

    /// Every reference the object's DAX makes to a table, column or measure, in source order.
    /// Unparsable DAX has no references.
    pub(crate) fn references(&self, o: Obj) -> Vec<DaxRef> {
        let mut out = Vec::new();
        for (text, home, row_context) in self.dax_texts(o) {
            let Ok(tree) = parse_expression(&text) else {
                continue;
            };
            // `ExprKind::TableRef` never names a variable; a `var[Column]` qualifier may.
            let mut vars: HashSet<String> = HashSet::new();
            pbi_dax::for_each_expr(&tree, |e| {
                if let ExprKind::Var { bindings, .. } = &e.kind {
                    for b in bindings {
                        vars.insert(b.name.to_lowercase());
                    }
                }
            });
            for (r, _) in reference_sites(&tree) {
                let found = match r {
                    Reference::Table(name) => self.table_index(&name).map(|ti| DaxRef {
                        target: Obj::Table(ti),
                        fully_qualified: true,
                    }),
                    Reference::Column { table, column } => {
                        if vars.contains(&table.to_lowercase()) {
                            None
                        } else {
                            self.column_obj(&table, &column)
                                .or_else(|| self.measure_obj(&column))
                                .map(|target| DaxRef {
                                    target,
                                    fully_qualified: true,
                                })
                        }
                    }
                    Reference::Measure(name) => {
                        let column = || home.as_deref().and_then(|h| self.column_obj(h, &name));
                        let measure = || self.measure_obj(&name);
                        let target = if row_context {
                            column().or_else(measure)
                        } else {
                            measure().or_else(column)
                        };
                        target.map(|target| DaxRef {
                            target,
                            fully_qualified: false,
                        })
                    }
                    Reference::Function(_) => None,
                };
                out.extend(found);
            }
        }
        out
    }

    /// Objects whose DAX references `o` (`referenced_by`), or that `o`'s DAX references.
    pub(crate) fn direct(&self, o: Obj, referenced_by: bool) -> Vec<Obj> {
        let map = if referenced_by {
            &self.used_by
        } else {
            &self.uses
        };
        map.get(&o).cloned().unwrap_or_default()
    }

    /// [`ModelView::direct`], followed transitively (each object once, `o` excluded).
    pub(crate) fn transitive(&self, o: Obj, referenced_by: bool) -> Vec<Obj> {
        let map = if referenced_by {
            &self.used_by
        } else {
            &self.uses
        };
        let mut seen: HashSet<Obj> = HashSet::from([o]);
        let mut stack = vec![o];
        let mut out = Vec::new();
        while let Some(n) = stack.pop() {
            for &j in map.get(&n).map_or(&[][..], Vec::as_slice) {
                if seen.insert(j) {
                    stack.push(j);
                    out.push(j);
                }
            }
        }
        out
    }

    /// The TMSL `model` object.
    pub(crate) fn model_json(&self) -> Option<&Value> {
        self.root.get("model")
    }

    /// The TMSL database object (the root).
    pub(crate) fn database_json(&self) -> &Value {
        &self.root
    }

    pub(crate) fn compatibility_level(&self) -> Option<i64> {
        self.root.get("compatibilityLevel").and_then(Value::as_i64)
    }

    pub(crate) fn tables(&self) -> &[Value] {
        list(self.model_json(), "tables")
    }

    pub(crate) fn relationships(&self) -> &[Value] {
        list(self.model_json(), "relationships")
    }

    pub(crate) fn roles(&self) -> &[Value] {
        list(self.model_json(), "roles")
    }

    pub(crate) fn expressions(&self) -> &[Value] {
        list(self.model_json(), "expressions")
    }

    pub(crate) fn data_sources(&self) -> &[Value] {
        list(self.model_json(), "dataSources")
    }

    pub(crate) fn perspectives(&self) -> &[Value] {
        list(self.model_json(), "perspectives")
    }

    pub(crate) fn cultures(&self) -> &[Value] {
        list(self.model_json(), "cultures")
    }

    pub(crate) fn table(&self, ti: usize) -> Option<&Value> {
        self.tables().get(ti)
    }

    pub(crate) fn table_name(&self, ti: usize) -> &str {
        str_of(self.table(ti), "name")
    }

    pub(crate) fn columns(&self, ti: usize) -> &[Value] {
        list(self.table(ti), "columns")
    }

    pub(crate) fn hierarchies(&self, ti: usize) -> &[Value] {
        list(self.table(ti), "hierarchies")
    }

    pub(crate) fn levels(&self, ti: usize, hi: usize) -> &[Value] {
        list(self.hierarchies(ti).get(hi), "levels")
    }

    pub(crate) fn calculation_items(&self, ti: usize) -> &[Value] {
        list(
            self.table(ti).and_then(|t| t.get("calculationGroup")),
            "calculationItems",
        )
    }

    pub(crate) fn column_kind_of(&self, o: Obj) -> Option<ColumnKind> {
        let Obj::Column(ti, ci) = o else {
            return None;
        };
        Some(column_kind(self.table(ti)?, self.columns(ti).get(ci)?))
    }

    pub(crate) fn table_index(&self, name: &str) -> Option<usize> {
        find_named(self.tables(), name)
    }

    /// The column `table[name]` as an object (row-number columns excluded).
    pub(crate) fn column_obj(&self, table: &str, name: &str) -> Option<Obj> {
        let ti = self.table_index(table)?;
        let ci = self
            .columns(ti)
            .iter()
            .position(|c| !is_row_number(c) && named(c, name))?;
        Some(Obj::Column(ti, ci))
    }

    /// The measure named `name` anywhere in the model.
    pub(crate) fn measure_obj(&self, name: &str) -> Option<Obj> {
        self.tables().iter().enumerate().find_map(|(ti, t)| {
            find_named(list(Some(t), "measures"), name).map(|mi| Obj::Measure(ti, mi))
        })
    }

    pub(crate) fn data_source_obj(&self, name: &str) -> Option<Obj> {
        find_named(self.data_sources(), name).map(Obj::DataSource)
    }

    /// Every object a rule with `scope` runs on.
    pub(crate) fn objects(&self, scope: Scope) -> Vec<Obj> {
        let mut out = Vec::new();
        let tables = self.tables();
        match scope {
            Scope::Model => out.push(Obj::Model),
            Scope::Table | Scope::CalculatedTable | Scope::CalculationGroup => {
                for (ti, t) in tables.iter().enumerate() {
                    let kind = if is_calculation_group(t) {
                        Scope::CalculationGroup
                    } else if is_calculated_table(t) {
                        Scope::CalculatedTable
                    } else {
                        Scope::Table
                    };
                    if kind == scope {
                        out.push(Obj::Table(ti));
                    }
                }
            }
            Scope::DataColumn | Scope::CalculatedColumn | Scope::CalculatedTableColumn => {
                let want = match scope {
                    Scope::DataColumn => ColumnKind::Data,
                    Scope::CalculatedColumn => ColumnKind::Calculated,
                    _ => ColumnKind::CalculatedTableColumn,
                };
                for (ti, t) in tables.iter().enumerate() {
                    for (ci, c) in list(Some(t), "columns").iter().enumerate() {
                        if column_kind(t, c) == want {
                            out.push(Obj::Column(ti, ci));
                        }
                    }
                }
            }
            Scope::Measure | Scope::Kpi => {
                for (ti, t) in tables.iter().enumerate() {
                    for (mi, x) in list(Some(t), "measures").iter().enumerate() {
                        if scope == Scope::Measure {
                            out.push(Obj::Measure(ti, mi));
                        } else if x.get("kpi").is_some_and(Value::is_object) {
                            out.push(Obj::Kpi(ti, mi));
                        }
                    }
                }
            }
            Scope::Hierarchy => {
                for ti in 0..tables.len() {
                    out.extend((0..self.hierarchies(ti).len()).map(|hi| Obj::Hierarchy(ti, hi)));
                }
            }
            Scope::Level => {
                for ti in 0..tables.len() {
                    for hi in 0..self.hierarchies(ti).len() {
                        out.extend((0..self.levels(ti, hi).len()).map(|li| Obj::Level(ti, hi, li)));
                    }
                }
            }
            Scope::Relationship => {
                out.extend((0..self.relationships().len()).map(Obj::Relationship));
            }
            Scope::Partition => {
                for (ti, t) in tables.iter().enumerate() {
                    out.extend(
                        (0..list(Some(t), "partitions").len()).map(|pi| Obj::Partition(ti, pi)),
                    );
                }
            }
            Scope::NamedExpression => {
                out.extend((0..self.expressions().len()).map(Obj::Expression))
            }
            Scope::ModelRole => out.extend((0..self.roles().len()).map(Obj::Role)),
            Scope::TablePermission => {
                for (ri, r) in self.roles().iter().enumerate() {
                    out.extend(
                        (0..list(Some(r), "tablePermissions").len())
                            .map(|pi| Obj::TablePermission(ri, pi)),
                    );
                }
            }
            Scope::CalculationItem => {
                for ti in 0..tables.len() {
                    out.extend(
                        (0..self.calculation_items(ti).len()).map(|i| Obj::CalculationItem(ti, i)),
                    );
                }
            }
            Scope::ProviderDataSource | Scope::StructuredDataSource => {
                let structured = scope == Scope::StructuredDataSource;
                for (i, d) in self.data_sources().iter().enumerate() {
                    if is_structured(d) == structured {
                        out.push(Obj::DataSource(i));
                    }
                }
            }
            Scope::Perspective => out.extend((0..self.perspectives().len()).map(Obj::Perspective)),
            Scope::Culture => out.extend((0..self.cultures().len()).map(Obj::Culture)),
        }
        out
    }

    /// The `ObjectTypeName` of an object.
    pub(crate) fn type_name(&self, o: Obj) -> &'static str {
        match o {
            Obj::Model => "Model",
            Obj::Database => "Database",
            Obj::Table(ti) => match self.table(ti) {
                Some(t) if is_calculation_group(t) => "Calculation Group Table",
                Some(t) if is_calculated_table(t) => "Calculated Table",
                Some(t) if is_direct_query(t) => "Table (DirectQuery)",
                _ => "Table",
            },
            Obj::Column(..) => match self.column_kind_of(o) {
                Some(ColumnKind::Calculated) => "Calculated Column",
                Some(ColumnKind::CalculatedTableColumn) => "Calculated Table Column",
                _ => "Data Column",
            },
            Obj::Measure(..) => "Measure",
            Obj::Kpi(..) => "KPI",
            Obj::Relationship(_) => "Relationship",
            Obj::Partition(..) => "Partition",
            Obj::Expression(_) => "Shared Expression",
            Obj::Role(_) => "Role",
            Obj::TablePermission(..) => "Table Permission",
            Obj::Hierarchy(..) => "Hierarchy",
            Obj::Level(..) => "Level",
            Obj::CalculationItem(..) => "Calculation Item",
            Obj::DataSource(i) => match self.data_sources().get(i) {
                Some(d) if is_structured(d) => "Structured Data Source",
                _ => "Provider Data Source",
            },
            Obj::Perspective(_) => "Perspective",
            Obj::Culture(_) => "Culture",
        }
    }

    /// The TMSL object behind `o`.
    pub(crate) fn json(&self, o: Obj) -> Option<&Value> {
        match o {
            Obj::Model => self.model_json(),
            Obj::Database => Some(self.database_json()),
            Obj::Table(ti) => self.table(ti),
            Obj::Column(ti, ci) => self.columns(ti).get(ci),
            Obj::Measure(ti, mi) => list(self.table(ti), "measures").get(mi),
            Obj::Kpi(ti, mi) => list(self.table(ti), "measures").get(mi)?.get("kpi"),
            Obj::Relationship(ri) => self.relationships().get(ri),
            Obj::Partition(ti, pi) => list(self.table(ti), "partitions").get(pi),
            Obj::Expression(ei) => self.expressions().get(ei),
            Obj::Role(ri) => self.roles().get(ri),
            Obj::TablePermission(ri, pi) => list(self.roles().get(ri), "tablePermissions").get(pi),
            Obj::Hierarchy(ti, hi) => self.hierarchies(ti).get(hi),
            Obj::Level(ti, hi, li) => self.levels(ti, hi).get(li),
            Obj::CalculationItem(ti, i) => self.calculation_items(ti).get(i),
            Obj::DataSource(i) => self.data_sources().get(i),
            Obj::Perspective(i) => self.perspectives().get(i),
            Obj::Culture(i) => self.cultures().get(i),
        }
    }

    /// The object's name.
    pub(crate) fn name(&self, o: Obj) -> String {
        match o {
            Obj::Model | Obj::Database => {
                let model = str_of(self.model_json(), "name");
                if model.is_empty() {
                    self.m.name.clone()
                } else {
                    model.to_string()
                }
            }
            Obj::Kpi(ti, mi) => str_of(self.json(Obj::Measure(ti, mi)), "name").to_string(),
            Obj::TablePermission(..) => str_of(self.json(o), "name").to_string(),
            _ => str_of(self.json(o), "name").to_string(),
        }
    }

    /// The table an object belongs to.
    pub(crate) fn table_of(&self, o: Obj) -> Option<usize> {
        match o {
            Obj::Table(ti)
            | Obj::Column(ti, _)
            | Obj::Measure(ti, _)
            | Obj::Kpi(ti, _)
            | Obj::Partition(ti, _)
            | Obj::Hierarchy(ti, _)
            | Obj::Level(ti, _, _)
            | Obj::CalculationItem(ti, _) => Some(ti),
            Obj::TablePermission(..) => self.table_index(str_of(self.json(o), "name")),
            _ => None,
        }
    }

    /// How a finding names the object: DAX syntax where there is one.
    pub(crate) fn display(&self, o: Obj) -> String {
        let table = || {
            self.table_of(o)
                .map(|ti| quote_table(self.table_name(ti)))
                .unwrap_or_default()
        };
        match o {
            Obj::Model | Obj::Database => format!("model {}", self.name(o)),
            Obj::Table(_) => table(),
            Obj::Column(..) => format!("{}{}", table(), bracket(&self.name(o))),
            Obj::Measure(..) => bracket(&self.name(o)),
            Obj::Kpi(..) => format!("KPI of {}", bracket(&self.name(o))),
            Obj::Relationship(_) => {
                let r = self.json(o);
                format!(
                    "{}{} -> {}{}",
                    quote_table(str_of(r, "fromTable")),
                    bracket(str_of(r, "fromColumn")),
                    quote_table(str_of(r, "toTable")),
                    bracket(str_of(r, "toColumn"))
                )
            }
            Obj::Partition(..) => format!("partition {} of {}", self.name(o), table()),
            Obj::Expression(_) => format!("expression {}", self.name(o)),
            Obj::Role(_) => format!("role {}", self.name(o)),
            Obj::TablePermission(ri, _) => format!(
                "row filter of role {} on {}",
                self.name(Obj::Role(ri)),
                table()
            ),
            Obj::Hierarchy(..) => format!("hierarchy {} of {}", self.name(o), table()),
            Obj::Level(ti, hi, _) => format!(
                "level {} of hierarchy {} on {}",
                self.name(o),
                self.name(Obj::Hierarchy(ti, hi)),
                table()
            ),
            Obj::CalculationItem(..) => format!("calculation item {} of {}", self.name(o), table()),
            Obj::DataSource(_) => format!("data source {}", self.name(o)),
            Obj::Perspective(_) => format!("perspective {}", self.name(o)),
            Obj::Culture(_) => format!("culture {}", self.name(o)),
        }
    }
}
