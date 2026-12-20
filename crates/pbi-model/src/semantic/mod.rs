//! TOM-like (Tabular Object Model) semantic model.
//!
//! Hierarchy: [`Model`] → [`Table`] → [`Column`] / [`Measure`] /
//! [`Partition`] / [`Hierarchy`] / [`CalculationGroup`] (of a
//! calculation-group table, with its [`CalculationItem`]s), plus model-level [`Relationship`]s,
//! [`NamedExpression`]s (M queries and parameters), [`QueryGroup`]s,
//! [`Role`]s, [`Culture`]s, [`Perspective`]s and user-defined [`Function`]s.
//! The optional [`Database`] carries `database.tmdl` / `model.bim` root properties.
//!
//! Names are case-insensitive, as in Power BI; every lookup helper compares
//! with [`crate::names::names_eq`].

mod auto_date;
mod calc_group;
mod expression;
mod function;
mod kpi;
mod linguistic;
mod model;
mod perspective;
mod relationship;
mod table;
mod translation;
mod types;

pub use auto_date::{
    AutoDatePlan, AutoDateStyle, DATE_HIERARCHY, DATE_TABLE_TEMPLATE_ANNOTATION,
    DATE_TABLE_TEMPLATE_PREFIX, HierarchyRef, LOCAL_DATE_TABLE_ANNOTATION, LOCAL_DATE_TABLE_PREFIX,
    TIME_INTELLIGENCE_ANNOTATION, Variation, local_date_table_expression, plan_auto_date_time,
};
pub use calc_group::{CalculationGroup, CalculationGroupExpression, CalculationItem};
pub use expression::{NamedExpression, parse_m_record, split_m_meta};
pub use function::Function;
pub use kpi::{KPI_MEMBERS, Kpi};
pub use linguistic::{
    LinguisticSchema, MAX_SYNONYM_LEN, MAX_SYNONYMS, SynonymEntity, SynonymError, SynonymTarget,
    SynonymTerm,
};
pub use model::{
    ColumnPermission, Culture, Database, FieldKind, MemberShape, MetadataPermission, Model,
    QueryGroup, Role, TablePermission,
};
pub use perspective::{Perspective, PerspectiveMember, PerspectiveTable};
pub use relationship::{ColumnRef, Relationship};
pub use table::{
    Column, ColumnKind, Hierarchy, Level, Measure, Partition, PartitionSource, Table, TableKind,
};
pub use translation::{ObjectTranslation, TranslationKind, TranslationProperty, TranslationTarget};
pub use types::{
    Cardinality, CrossFilter, DataType, ExpressionKind, PartitionMode, SecurityFilteringBehavior,
    SummarizeBy,
};
