//! Canonical TOM-like semantic model, report AST, document and command
//! (undo) layer for DashCraft.
//!
//! # Design
//!
//! - **TOM-like model** ([`semantic`]): [`Model`] → [`Table`] →
//!   [`Column`]/[`Measure`]/[`Partition`]/[`Hierarchy`], plus relationships,
//!   named expressions (M queries and parameters), query groups, roles,
//!   cultures and perspectives. Readers for TMDL (`pbi-tmdl`), TMSL
//!   (`pbi-tmsl`) and VertiPaq metadata all produce these types.
//! - **Format-agnostic report AST** ([`report`], [`query`]): PBIR,
//!   PBIR-Legacy and the PBIX `Layout` map to [`Report`] → [`Page`] →
//!   [`Visual`], with resolved [`FieldExpr`] references (table names, not
//!   query aliases) and typed [`Filter`]s/[`Condition`]s.
//! - **Lossless-friendly**: every object has an `extra` [`PropertyBag`]
//!   (insertion-ordered) for properties the typed model does not cover, plus
//!   `annotations`, `description` and `lineage_tag` where the source format
//!   has them. Report objects also keep verbatim JSON (`objects`,
//!   `Filter::raw`). Byte-exact round-tripping is the writers' job (e.g. a
//!   TMDL CST); the model only guarantees nothing is dropped.
//! - **Stable identity** ([`ids`]): every object has an [`ObjectId`] assigned
//!   on load ([`Document::assign_ids`]) that survives renames; UI selection,
//!   diagnostics and commands use it.
//! - **Command layer** ([`command`]): edits are [`Command`]s whose `apply`
//!   returns the exact inverse; [`History`] provides undo/redo and dirty
//!   tracking, and commands emit [`ChangeEvent`]s for the UI. Renames
//!   rewrite structured references ([`rewrite`]).
//! - **Names are case-insensitive** everywhere ([`names::names_eq`]);
//!   [`names`] also has DAX/TMDL quoting helpers.
//!
//! All data types derive `Debug, Clone, PartialEq, Serialize, Deserialize`
//! with camelCase JSON (used by `inspect --json` and the Tauri IPC). Default
//! values are omitted when serializing and restored when deserializing.

mod json_text;
mod macros;
mod serde_util;

pub mod command;
pub mod compatibility;
pub mod diagram;
pub mod document;
pub mod filter_paths;
pub mod ids;
pub mod names;
pub mod props;
pub mod query;
pub mod report;
pub mod report_wells;
pub mod rewrite;
pub mod semantic;

#[cfg(test)]
pub(crate) mod test_support;

pub use command::{
    AddPage, AddVisual, AddVisualField, Applied, ChangeEvent, ChangeVisualType, Command,
    CommandError, CommandGroup, CreateColumn, CreateCulture, CreateFunction, CreateHierarchy,
    CreateMeasure, CreatePerspective, CreateRelationship, CreateRole, CreateTable, DeleteColumn,
    DeleteColumnCascade, DeleteCulture, DeleteFunction, DeleteHierarchy, DeleteMeasure, DeletePage,
    DeletePerspective, DeleteRelationship, DeleteRole, DeleteTable, DeleteVisual, History,
    HistoryResult, LevelColumn, LevelUpdate, MarkAsDateTable, MoveMeasure, MoveVisual,
    MoveVisualField, RemoveVisualField, RenameColumn, RenameExpression, RenameMeasure, RenamePage,
    RenameTable, ReplaceModelStructure, ReplaceObjects, SetCalculationGroup, SetColumnProperties,
    SetCulture, SetDescription, SetDiagramLayout, SetDiscourageImplicitMeasures,
    SetFilterDefinition, SetFunction, SetMeasureExpression, SetMeasureProperties, SetModelSettings,
    SetPerspective, SetRelationshipProperties, SetRole, SetTableDefinition, SetVisualObjects,
    SetVisualPosition, Snapshot, UpdateHierarchy, is_valid_culture_name, is_valid_function_name,
    is_valid_pbir_name, synonym_target_exists, translation_target_exists,
};
pub use compatibility::{
    COMPATIBILITY_FEATURES, CompatibilityFeature, KNOWN_COMPATIBILITY_LEVELS, features_in_use,
    is_known_compatibility_level, required_compatibility_level,
};
pub use diagram::{Diagram, DiagramLayout, DiagramLayoutError, DiagramNode};
pub use document::{
    Diagnostic, Document, ModelStatus, ObjectKind, ObjectPath, ObjectRef, PartInfo, Severity,
    SourceFormat, SourceInfo,
};
pub use ids::{IdGen, ObjectId};
pub use names::{
    closest_name, dax_column_ref, dax_measure_ref, dax_table_ref, name_edit_distance,
    name_match_score, names_eq, tmdl_name,
};
pub use props::{
    Annotation, Origin, PropValue, PropertyBag, RawObject, TMDL_EXTENDED_PROPERTY,
    TMSL_EXTENDED_PROPERTIES, json_extended_property, set_json_extended_property,
};
pub use query::{
    AggregationFunction, ComparisonKind, Condition, FieldExpr, Filter, FilterKind, Literal,
    LiteralError, LiteralValue, PropertyVariation, SortDirection, SortItem,
};
pub use report::{
    Bookmark, DatasetReference, DisplayOption, InteractionKind, MAX_GROUP_DEPTH, MeasureReference,
    Page, PageRect, Position, Projection, Report, ReportMeasure, ResourceItem, ResourcePackage,
    ResourceRef, ThemeRef, Visual, VisualInteraction, VisualKind,
};
pub use report_wells::{
    WellSpec, has_series_y_exclusion, well_spec, well_summarizes_columns, wells_for_visual_type,
};
pub use rewrite::{Rename, renames_between};
pub use semantic::{
    AutoDatePlan, AutoDateStyle, CalculationGroup, CalculationGroupExpression, CalculationItem,
    Cardinality, Column, ColumnKind, ColumnPermission, ColumnRef, CrossFilter, Culture, DataType,
    Database, ExpressionKind, FieldKind, Function, Hierarchy, HierarchyRef, KPI_MEMBERS, Kpi,
    Level, LinguisticSchema, MAX_SYNONYM_LEN, MAX_SYNONYMS, Measure, MemberShape,
    MetadataPermission, Model, NamedExpression, ObjectTranslation, Partition, PartitionMode,
    PartitionSource, Perspective, PerspectiveMember, PerspectiveTable, QueryGroup, Relationship,
    Role, SecurityFilteringBehavior, SummarizeBy, SynonymEntity, SynonymError, SynonymTarget,
    SynonymTerm, Table, TableKind, TablePermission, TranslationKind, TranslationProperty,
    TranslationTarget, Variation, plan_auto_date_time,
};
