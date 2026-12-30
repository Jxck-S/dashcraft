// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
// Source: crates/model/src/lib.rs

//! The writer's view of a model: the TMSL `model` object split into the properties the writer
//! diffs (typed fields) and everything else (`extra`, keyed by TMSL name, in source order).
//! Nested collections the writer maps declaratively (hierarchies, perspectives, cultures,
//! calculation groups, KPIs, …) stay in `extra` as JSON. [`super::tmsl`] converts from and to
//! TMSL JSON; [`super::build`] maps base rows to the same shape.

/// Unmodelled properties, keyed by TMSL name, in source order.
pub(crate) type Properties = serde_json::Map<String, serde_json::Value>;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct SemanticModel {
    /// Database name (TMSL root; not stored in `metadata.sqlitedb`).
    pub(crate) name: String,
    pub(crate) compatibility_level: Option<u32>,
    pub(crate) culture: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) tables: Vec<Table>,
    pub(crate) relationships: Vec<Relationship>,
    /// Shared expressions (Power Query queries and parameters), `expressions` in TMSL.
    pub(crate) expressions: Vec<NamedExpression>,
    pub(crate) roles: Vec<Role>,
    pub(crate) annotations: Vec<Annotation>,
    /// Unmodelled properties of the database object (TMSL root).
    pub(crate) database_extra: Properties,
    /// Unmodelled properties and collections of the model object.
    pub(crate) extra: Properties,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Table {
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) lineage_tag: Option<String>,
    pub(crate) is_hidden: bool,
    pub(crate) columns: Vec<Column>,
    pub(crate) measures: Vec<Measure>,
    pub(crate) partitions: Vec<Partition>,
    pub(crate) annotations: Vec<Annotation>,
    /// Unmodelled properties and collections (e.g. `hierarchies`, `calculationGroup`).
    pub(crate) extra: Properties,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Column {
    pub(crate) name: String,
    pub(crate) data_type: DataType,
    /// DAX expression of a calculated column.
    pub(crate) expression: Option<String>,
    pub(crate) source_column: Option<String>,
    pub(crate) format_string: Option<String>,
    pub(crate) display_folder: Option<String>,
    pub(crate) summarize_by: Option<String>,
    pub(crate) sort_by_column: Option<String>,
    pub(crate) data_category: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) lineage_tag: Option<String>,
    pub(crate) is_hidden: bool,
    pub(crate) annotations: Vec<Annotation>,
    pub(crate) extra: Properties,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Measure {
    pub(crate) name: String,
    pub(crate) expression: String,
    pub(crate) format_string: Option<String>,
    pub(crate) display_folder: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) lineage_tag: Option<String>,
    pub(crate) is_hidden: bool,
    pub(crate) annotations: Vec<Annotation>,
    pub(crate) extra: Properties,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Relationship {
    pub(crate) name: String,
    pub(crate) from_table: String,
    pub(crate) from_column: String,
    pub(crate) to_table: String,
    pub(crate) to_column: String,
    pub(crate) is_active: bool,
    pub(crate) cross_filtering_behavior: Option<String>,
    pub(crate) from_cardinality: Option<String>,
    pub(crate) to_cardinality: Option<String>,
    pub(crate) annotations: Vec<Annotation>,
    pub(crate) extra: Properties,
}

impl Default for Relationship {
    fn default() -> Self {
        Self {
            name: String::new(),
            from_table: String::new(),
            from_column: String::new(),
            to_table: String::new(),
            to_column: String::new(),
            is_active: true,
            cross_filtering_behavior: None,
            from_cardinality: None,
            to_cardinality: None,
            annotations: Vec::new(),
            extra: Properties::new(),
        }
    }
}

/// A table partition: where the table's rows come from.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Partition {
    pub(crate) name: String,
    pub(crate) mode: Option<String>,
    /// `source.type`: `m`, `calculated`, `query`, `entity`, …
    pub(crate) source_type: String,
    /// `source.expression`: M or DAX text depending on `source_type`.
    pub(crate) expression: Option<String>,
    pub(crate) extra: Properties,
    /// Unmodelled properties of its `source` object.
    pub(crate) source_extra: Properties,
}

/// A shared expression (`expressions` collection): a named M query or parameter.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct NamedExpression {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) expression: String,
    pub(crate) description: Option<String>,
    pub(crate) lineage_tag: Option<String>,
    pub(crate) annotations: Vec<Annotation>,
    pub(crate) extra: Properties,
}

/// A security role.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Role {
    pub(crate) name: String,
    pub(crate) model_permission: Option<String>,
    pub(crate) table_permissions: Vec<TablePermission>,
    pub(crate) annotations: Vec<Annotation>,
    pub(crate) extra: Properties,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct TablePermission {
    /// Table name (`name` in TMSL).
    pub(crate) table: String,
    /// Row-level security DAX filter (`filterExpression`).
    pub(crate) filter_expression: Option<String>,
    pub(crate) extra: Properties,
}

/// `annotations` entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Annotation {
    pub(crate) name: String,
    pub(crate) value: String,
}

/// Column data types, named as TMSL names them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum DataType {
    #[default]
    Unknown,
    String,
    Int64,
    Double,
    Decimal,
    DateTime,
    Boolean,
    Binary,
    Variant,
}

impl DataType {
    /// Parses a TMSL `dataType` value, case-insensitively; unknown names map to `Unknown`.
    pub(crate) fn from_tmsl(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "string" => Self::String,
            "int64" => Self::Int64,
            "double" => Self::Double,
            "decimal" => Self::Decimal,
            "datetime" => Self::DateTime,
            "boolean" => Self::Boolean,
            "binary" => Self::Binary,
            "variant" => Self::Variant,
            _ => Self::Unknown,
        }
    }

    /// The TMSL spelling; `None` for `Unknown` (writers then omit `dataType`).
    pub(crate) fn as_tmsl(self) -> Option<&'static str> {
        match self {
            Self::Unknown => None,
            Self::String => Some("string"),
            Self::Int64 => Some("int64"),
            Self::Double => Some("double"),
            Self::Decimal => Some("decimal"),
            Self::DateTime => Some("dateTime"),
            Self::Boolean => Some("boolean"),
            Self::Binary => Some("binary"),
            Self::Variant => Some("variant"),
        }
    }
}

impl SemanticModel {
    /// Finds a table by name (ASCII case-insensitive, as the engine compares names).
    #[cfg(test)]
    pub(crate) fn table(&self, name: &str) -> Option<&Table> {
        self.tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
    }

    /// Finds a measure anywhere in the model (measure names are unique per model).
    pub(crate) fn measure(&self, name: &str) -> Option<(&Table, &Measure)> {
        self.tables.iter().find_map(|t| {
            t.measures
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(name))
                .map(|m| (t, m))
        })
    }

    /// The relationships `self` renamed from `before`, as (old name, new name): same position,
    /// same ends, the old name gone and the new one new.
    pub(crate) fn relationship_renames(&self, before: &SemanticModel) -> Vec<(String, String)> {
        before
            .relationships
            .iter()
            .zip(&self.relationships)
            .filter(|(o, r)| {
                o.name != r.name
                    && o.from_table == r.from_table
                    && o.from_column == r.from_column
                    && o.to_table == r.to_table
                    && o.to_column == r.to_column
                    && !self.relationships.iter().any(|x| x.name == o.name)
                    && !before.relationships.iter().any(|x| x.name == r.name)
            })
            .map(|(o, r)| (o.name.clone(), r.name.clone()))
            .collect()
    }
}

/// One entry of a column's TMSL `variations` collection (kept in [`Column::extra`]); only the
/// name is needed by the writer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Variation {
    pub(crate) name: String,
    pub(crate) is_default: bool,
}

impl Column {
    /// Engine-internal `RowNumber-…` column (TMSL `"type": "rowNumber"`, kept in `extra`).
    pub(crate) fn is_row_number(&self) -> bool {
        self.extra.get("type").and_then(serde_json::Value::as_str) == Some("rowNumber")
    }

    /// The column's variations (TMSL `variations`, in `extra`), the default one first. Entries
    /// without a name are skipped.
    pub(crate) fn variations(&self) -> Vec<Variation> {
        let mut out: Vec<Variation> = self
            .extra
            .get("variations")
            .and_then(serde_json::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| {
                        Some(Variation {
                            name: v.get("name")?.as_str()?.to_owned(),
                            is_default: v.get("isDefault").and_then(serde_json::Value::as_bool)
                                == Some(true),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by_key(|v| !v.is_default);
        out
    }
}

#[cfg(test)]
impl Table {
    /// Finds a user-visible column (engine-internal row-number columns are skipped).
    pub(crate) fn column(&self, name: &str) -> Option<&Column> {
        self.columns
            .iter()
            .find(|c| !c.is_row_number() && c.name.eq_ignore_ascii_case(name))
    }

    pub(crate) fn measure(&self, name: &str) -> Option<&Measure> {
        self.measures
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(name))
    }

    pub(crate) fn column_mut(&mut self, name: &str) -> Option<&mut Column> {
        self.columns
            .iter_mut()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }

    pub(crate) fn measure_mut(&mut self, name: &str) -> Option<&mut Measure> {
        self.measures
            .iter_mut()
            .find(|m| m.name.eq_ignore_ascii_case(name))
    }
}

#[cfg(test)]
impl SemanticModel {
    pub(crate) fn table_mut(&mut self, name: &str) -> Option<&mut Table> {
        self.tables
            .iter_mut()
            .find(|t| t.name.eq_ignore_ascii_case(name))
    }
}
