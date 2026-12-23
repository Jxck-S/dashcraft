//! Auto date/time (M10.9): the hidden local date tables Power BI Desktop
//! gives every eligible date column (`LocalDateTable_<guid>`, cloned from
//! the `DateTableTemplate_<guid>` template, joined `datePartOnly` and shown
//! through the column's `variation`), and the file option that creates or
//! removes them (`__PBI_TimeIntelligenceEnabled`).

use pbi_core::ModelSource;
use pbi_model::{
    AutoDateStyle, ColumnRef, Model, ReplaceModelStructure, names_eq, plan_auto_date_time,
};
use pbi_session::Session;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::edit::DocumentEditOut;
use super::{BASE, SINCE_0_6_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::dto::RecalculatedOut;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::Workspace;

/// A column with its table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AutoDateColumnOut {
    pub table: String,
    pub column: String,
}

impl From<&ColumnRef> for AutoDateColumnOut {
    fn from(c: &ColumnRef) -> Self {
        Self {
            table: c.table.clone(),
            column: c.column.clone(),
        }
    }
}

/// A date column's local date table.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LocalDateTableOut {
    pub table: String,
    pub column: String,
    /// The hidden `LocalDateTable_<guid>` table.
    pub local_table: String,
    /// Its hierarchy the column's variation shows (`Date Hierarchy`).
    pub hierarchy: String,
    /// The hierarchy's levels, in order (`Year`, `Quarter`, `Month`, `Day`).
    pub levels: Vec<String>,
    /// The `datePartOnly` relationship from the column to the table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relationship: Option<String>,
}

/// Result of `model.autoDateTime.get`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AutoDateTimeOut {
    /// The option for this file: the model annotation
    /// `__PBI_TimeIntelligenceEnabled`, else whether local date tables exist.
    pub enabled: bool,
    /// The annotation's value (absent when the model has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotation: Option<bool>,
    /// The `DateTableTemplate_<guid>` table, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// The date columns with a local date table.
    pub local_date_tables: Vec<LocalDateTableOut>,
    /// Date columns turning the option on would give a local date table
    /// (Desktop's rules: import tables not marked as date table, date or
    /// date/time columns not on the many side of a relationship).
    pub eligible_columns: Vec<AutoDateColumnOut>,
}

fn state(model: &Model) -> AutoDateTimeOut {
    let mut local_date_tables = Vec::new();
    let mut eligible_columns = Vec::new();
    for table in &model.tables {
        for column in &table.columns {
            if let Some((local, hierarchy)) = model
                .variation_hierarchy(column)
                .filter(|(t, _)| model.is_genuine_local_date_table(t))
            {
                local_date_tables.push(LocalDateTableOut {
                    table: table.name.clone(),
                    column: column.name.clone(),
                    local_table: local.name.clone(),
                    hierarchy: hierarchy.name.clone(),
                    levels: hierarchy.levels.iter().map(|l| l.name.clone()).collect(),
                    relationship: column
                        .default_variation()
                        .and_then(|v| v.relationship)
                        .filter(|r| model.relationships.iter().any(|x| names_eq(&x.name, r))),
                });
            } else if model.is_auto_date_eligible(table, column) {
                eligible_columns.push(AutoDateColumnOut {
                    table: table.name.clone(),
                    column: column.name.clone(),
                });
            }
        }
    }
    let annotation = model.time_intelligence_enabled();
    AutoDateTimeOut {
        enabled: annotation.unwrap_or_else(|| {
            model
                .tables
                .iter()
                .any(|t| model.is_genuine_local_date_table(t))
        }),
        annotation,
        template: model
            .tables
            .iter()
            .find(|t| model.is_genuine_date_table_template(t))
            .map(|t| t.name.clone()),
        local_date_tables,
        eligible_columns,
    }
}

pub(super) fn model_state(session: &Session) -> AutoDateTimeOut {
    let document = session.document();
    document
        .model
        .as_ref()
        .map_or_else(|| state(&Model::default()), state)
}

/// `model.autoDateTime.get`.
#[derive(Debug)]
pub struct ModelAutoDateTimeGet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoDateTimeGetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
}

impl Command for ModelAutoDateTimeGet {
    type Params = AutoDateTimeGetParams;
    type Output = AutoDateTimeOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.autoDateTime.get",
            title: "Auto date/time",
            summary: "The file's auto date/time option, the hidden local date table of each date column and the date columns turning it on would cover.",
            category: Category::Inspect,
            since: SINCE_0_6_0,
            examples: &[("The option and the local date tables", r#"{"docId": "d1"}"#)],
            ..BASE
        }
    }

    async fn run(
        ws: &Workspace,
        params: Self::Params,
        _ctx: &Ctx,
    ) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        Ok(model_state(entry.session()))
    }
}

/// `model.autoDateTime.set`.
#[derive(Debug)]
pub struct ModelAutoDateTimeSet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoDateTimeSetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// On: a local date table, relationship and variation for every
    /// eligible date column without one. Off: removes them all.
    pub enabled: bool,
    /// GUIDs for the new tables, partitions, relationships and lineage
    /// tags, used in order (`8-4-4-4-12` hex digits); when absent or used
    /// up, the session generates them.
    #[serde(default)]
    pub identifiers: Vec<String>,
}

/// Result of `model.autoDateTime.set`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AutoDateTimeSetOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The local date tables the edit computed, in order (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    pub enabled: bool,
    /// The tables created (the template first; absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_tables: Vec<String>,
    /// The tables removed (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_tables: Vec<String>,
    /// The columns given or stripped of a variation (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<AutoDateColumnOut>,
}

fn is_guid(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.chars().all(|c| c.is_ascii_hexdigit()))
}

impl Command for ModelAutoDateTimeSet {
    type Params = AutoDateTimeSetParams;
    type Output = AutoDateTimeSetOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.autoDateTime.set",
            title: "Auto date/time",
            summary: "Turns the file's auto date/time option on or off as one undoable edit: on adds a hidden local date table, relationship and variation for every eligible date column; off removes them.",
            category: Category::Edit,
            mutates_document: true,
            since: SINCE_0_6_0,
            examples: &[
                (
                    "Turn auto date/time on",
                    r#"{"docId": "d1", "enabled": true}"#,
                ),
                (
                    "Turn it off (removes the local date tables)",
                    r#"{"docId": "d1", "enabled": false}"#,
                ),
            ],
            ..BASE
        }
    }

    async fn run(ws: &Workspace, params: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        check_identifiers(&params.identifiers)?;
        let entry = doc(ws, &params.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let Some(edit) = plan_edit(session, params.enabled, params.identifiers) else {
            let history = session.document_history();
            return Ok(AutoDateTimeSetOut {
                changed: false,
                revision: history.revision,
                dirty: history.dirty,
                changed_object_ids: Vec::new(),
                recalculated: Vec::new(),
                enabled: params.enabled,
                created_tables: Vec::new(),
                removed_tables: Vec::new(),
                columns: Vec::new(),
            });
        };
        let result = session.execute_document_command(edit.command).await?;
        ctx.journal_as(
            Self::meta().id,
            json!({"docId": params.doc_id, "enabled": params.enabled, "identifiers": edit.identifiers}),
        );
        let out = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(AutoDateTimeSetOut {
            changed: out.changed,
            revision: out.revision,
            dirty: out.dirty,
            changed_object_ids: out.changed_object_ids,
            recalculated: out.recalculated,
            enabled: params.enabled,
            created_tables: edit.created_tables,
            removed_tables: edit.removed_tables,
            columns: edit.columns,
        })
    }
}

/// Refuses identifiers that are not GUIDs.
pub(super) fn check_identifiers(identifiers: &[String]) -> Result<(), OpError> {
    match identifiers.iter().find(|i| !is_guid(i)) {
        Some(bad) => Err(OpError::invalid_params(format!(
            "identifier '{bad}' is not a GUID (8-4-4-4-12 hex digits)"
        ))),
        None => Ok(()),
    }
}

/// An auto date/time edit (shared by `model.autoDateTime.set` and
/// `model.settings.update`).
pub(super) struct AutoDateEdit {
    pub command: ReplaceModelStructure,
    /// The identifiers the edit used, for a deterministic replay.
    pub identifiers: Vec<String>,
    pub created_tables: Vec<String>,
    pub removed_tables: Vec<String>,
    pub columns: Vec<AutoDateColumnOut>,
}

/// The edit turning auto date/time on or off (`None` when there is nothing
/// to do), drawing identifiers from `identifiers`, then the session.
pub(super) fn plan_edit(
    session: &Session,
    enabled: bool,
    identifiers: Vec<String>,
) -> Option<AutoDateEdit> {
    let style = match session.opened().model_source {
        Some(ModelSource::Tmsl { .. }) => AutoDateStyle::Tmsl,
        _ => AutoDateStyle::Tmdl,
    };
    let mut given = identifiers.into_iter();
    let mut used = Vec::new();
    let plan = {
        let document = session.document();
        let model = document.model.clone().unwrap_or_default();
        let mut next = || {
            let id = given
                .next()
                .map_or_else(|| session.new_identifier(), |g| g.to_ascii_lowercase());
            used.push(id.clone());
            id
        };
        plan_auto_date_time(&model, enabled, style, &mut next)
    }?;
    let label = if enabled {
        "Turn on auto date/time"
    } else {
        "Turn off auto date/time"
    };
    Some(AutoDateEdit {
        command: ReplaceModelStructure {
            label: label.to_owned(),
            tables: plan.tables,
            relationships: plan.relationships,
            annotations: plan.annotations,
        },
        identifiers: used,
        created_tables: plan.created_tables,
        removed_tables: plan.removed_tables,
        columns: plan.columns.iter().map(AutoDateColumnOut::from).collect(),
    })
}
#[cfg(test)]
mod tests {
    use super::is_guid;

    #[test]
    fn identifiers_must_be_guids() {
        assert!(is_guid("0000acce-0000-4000-8000-000000000001"));
        assert!(is_guid("D10BC129-7E77-4C5A-B3DD-B8487B54DFE3"));
        for bad in [
            "",
            "x",
            "0000acce-0000-4000-8000-00000000000",
            "0000acce'0000-4000-8000-000000000001",
            "0000acce-0000-4000-8000-00000000000g",
        ] {
            assert!(!is_guid(bad), "{bad}");
        }
    }
}
