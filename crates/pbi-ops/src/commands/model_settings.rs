//! Model settings (M11.10): the model-level options of Power BI Desktop's
//! Options → Current file (auto date/time, the model's culture and locale
//! for import) and the model's Properties pane (discourage implicit
//! measures, compatibility level).
//!
//! The compatibility level can only be raised, to a level DashCraft knows
//! ([`KNOWN_COMPATIBILITY_LEVELS`]) and not below what the model's features
//! need ([`features_in_use`]). Default summarization has no model-level
//! property in TOM: it is each column's `summarizeBy`
//! (`model.column.update`).

use pbi_locale::Culture;
use pbi_model::{
    CommandGroup, KNOWN_COMPATIBILITY_LEVELS, Model, SetModelSettings, TableKind, features_in_use,
    is_known_compatibility_level, required_compatibility_level,
};
use pbi_session::Session;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::auto_date_time::{check_identifiers, model_state, plan_edit};
use super::edit::DocumentEditOut;
use super::{BASE, SINCE_0_7_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::dto::RecalculatedOut;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::Workspace;

/// A modeled feature and the lowest compatibility level it needs.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CompatibilityFeatureOut {
    pub id: String,
    pub description: String,
    pub min_level: i64,
    /// Whether the level comes from the TMDL ground truth (else from
    /// Microsoft's documentation, not yet checked against Desktop).
    pub verified: bool,
}

/// Result of `model.settings.get` (and the settings after an update).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelSettingsOut {
    /// `discourageImplicitMeasures`: report authoring refuses to summarize
    /// a column (only measures in value wells).
    pub discourage_implicit_measures: bool,
    /// Whether the model has a calculation group, which needs
    /// `discourageImplicitMeasures` on.
    pub has_calculation_groups: bool,
    /// The database's `compatibilityLevel` (absent when the file has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatibility_level: Option<i64>,
    /// The lowest level the model's features need (absent when none of the
    /// features DashCraft checks is in use).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_compatibility_level: Option<i64>,
    /// The features that set `requiredCompatibilityLevel`.
    pub compatibility_features: Vec<CompatibilityFeatureOut>,
    /// The levels `model.settings.update` accepts: known levels above the
    /// current one and not below the required one (empty when the model has
    /// no database).
    pub raisable_compatibility_levels: Vec<i64>,
    /// The model's `culture` (absent when the file has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub culture: Option<String>,
    /// The model's `sourceQueryCulture` (Desktop's locale for import).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_query_culture: Option<String>,
    /// The culture tags accepted for `culture` and `sourceQueryCulture`.
    pub supported_cultures: Vec<String>,
    /// The auto date/time option (`model.autoDateTime.get`).
    pub auto_date_time: bool,
}

fn has_calculation_groups(model: &Model) -> bool {
    model
        .tables
        .iter()
        .any(|t| t.kind() == TableKind::CalculationGroup)
}

fn settings(session: &Session) -> ModelSettingsOut {
    let auto_date_time = model_state(session).enabled;
    let document = session.document();
    let default = Model::default();
    let model = document.model.as_ref().unwrap_or(&default);
    let current = model.compatibility_level();
    let required = required_compatibility_level(model);
    let raisable = if model.database.is_some() {
        KNOWN_COMPATIBILITY_LEVELS
            .iter()
            .copied()
            .filter(|l| current.is_none_or(|c| *l > c) && required.is_none_or(|r| *l >= r))
            .collect()
    } else {
        Vec::new()
    };
    ModelSettingsOut {
        discourage_implicit_measures: model.discourage_implicit_measures,
        has_calculation_groups: has_calculation_groups(model),
        compatibility_level: current,
        required_compatibility_level: required,
        compatibility_features: features_in_use(model)
            .into_iter()
            .map(|f| CompatibilityFeatureOut {
                id: f.id.to_owned(),
                description: f.description.to_owned(),
                min_level: f.min_level,
                verified: f.verified,
            })
            .collect(),
        raisable_compatibility_levels: raisable,
        culture: model.culture.clone(),
        source_query_culture: model.source_query_culture.clone(),
        supported_cultures: Culture::all().iter().map(|c| c.tag.to_owned()).collect(),
        auto_date_time,
    }
}

/// The bundled culture `tag` names (case-insensitive, `_` for `-`), as
/// its canonical tag. Exact: no fallback from a region to its language.
fn canonical_culture(tag: &str) -> Option<&'static str> {
    let wanted = tag.trim().replace('_', "-");
    Culture::all()
        .iter()
        .find(|c| c.tag.eq_ignore_ascii_case(&wanted))
        .map(|c| c.tag)
}

fn check_culture(field: &str, tag: &str) -> Result<String, OpError> {
    canonical_culture(tag).map(str::to_owned).ok_or_else(|| {
        OpError::invalid_params(format!(
            "unknown culture '{tag}' for {field}; model.settings.get lists the supported ones"
        ))
    })
}

/// `model.settings.get`.
#[derive(Debug)]
pub struct ModelSettingsGet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelSettingsGetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
}

impl Command for ModelSettingsGet {
    type Params = ModelSettingsGetParams;
    type Output = ModelSettingsOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.settings.get",
            title: "Model settings",
            summary: "The model's settings: discourage implicit measures, compatibility level (needed and raisable levels), culture, locale for import and auto date/time.",
            category: Category::Inspect,
            since: SINCE_0_7_0,
            examples: &[("The model's settings", r#"{"docId": "d1"}"#)],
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
        Ok(settings(entry.session()))
    }
}

/// `model.settings.update`.
#[derive(Debug)]
pub struct ModelSettingsUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelSettingsUpdateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Discourage implicit measures; cannot be turned off while the model
    /// has a calculation group.
    #[serde(default)]
    pub discourage_implicit_measures: Option<bool>,
    /// A new compatibility level: raise only, to a known level not below
    /// what the model's features need.
    #[serde(default)]
    pub compatibility_level: Option<i64>,
    /// The model's culture (a supported culture tag, such as `en-US`).
    #[serde(default)]
    pub culture: Option<String>,
    /// The model's `sourceQueryCulture` (Desktop's locale for import).
    #[serde(default)]
    pub source_query_culture: Option<String>,
    /// The auto date/time option (as `model.autoDateTime.set`).
    #[serde(default)]
    pub auto_date_time: Option<bool>,
    /// GUIDs for the tables auto date/time creates, used in order; when
    /// absent or used up, the session generates them.
    #[serde(default)]
    pub identifiers: Vec<String>,
}

/// Result of `model.settings.update`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelSettingsUpdateOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The local date tables the edit computed (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    /// The settings after the edit.
    pub settings: ModelSettingsOut,
}

/// The `SetModelSettings` for `params` against `model`, with only the
/// fields that change, after checking them.
fn settings_edit(
    model: &Model,
    params: &ModelSettingsUpdateParams,
) -> Result<SetModelSettings, OpError> {
    let mut edit = SetModelSettings::default();
    if let Some(on) = params.discourage_implicit_measures
        && on != model.discourage_implicit_measures
    {
        if !on && has_calculation_groups(model) {
            return Err(OpError::invalid_params(
                "discourage implicit measures cannot be turned off while the model has a calculation group",
            ));
        }
        edit.discourage_implicit_measures = Some(on);
    }
    if let Some(level) = params.compatibility_level {
        let current = model.compatibility_level();
        if model.database.is_none() {
            return Err(OpError::invalid_params(
                "the model has no database to hold a compatibility level",
            ));
        }
        if current.is_some_and(|c| level < c) {
            return Err(OpError::invalid_params(format!(
                "the compatibility level can only be raised (current {}, asked {level})",
                current.unwrap_or_default()
            )));
        }
        if current != Some(level) {
            if !is_known_compatibility_level(level) {
                let known: Vec<String> = KNOWN_COMPATIBILITY_LEVELS
                    .iter()
                    .map(i64::to_string)
                    .collect();
                return Err(OpError::invalid_params(format!(
                    "unknown compatibility level {level}; known levels: {}",
                    known.join(", ")
                )));
            }
            let features = features_in_use(model);
            let needing: Vec<String> = features
                .iter()
                .filter(|f| f.min_level > level)
                .map(|f| format!("{} ({})", f.description, f.min_level))
                .collect();
            if !needing.is_empty() {
                return Err(OpError::invalid_params(format!(
                    "compatibility level {level} is below what the model uses: {}",
                    needing.join("; ")
                )));
            }
            edit.compatibility_level = Some(Some(level));
        }
    }
    if let Some(tag) = &params.culture {
        let tag = check_culture("culture", tag)?;
        if model.culture.as_deref() != Some(tag.as_str()) {
            edit.culture = Some(Some(tag));
        }
    }
    if let Some(tag) = &params.source_query_culture {
        let tag = check_culture("sourceQueryCulture", tag)?;
        if model.source_query_culture.as_deref() != Some(tag.as_str()) {
            edit.source_query_culture = Some(Some(tag));
        }
    }
    Ok(edit)
}

impl Command for ModelSettingsUpdate {
    type Params = ModelSettingsUpdateParams;
    type Output = ModelSettingsUpdateOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.settings.update",
            title: "Update model settings",
            summary: "Sets model settings as one undo step: discourage implicit measures, compatibility level (raise only), culture, locale for import and auto date/time; others are kept.",
            category: Category::Edit,
            mutates_document: true,
            since: SINCE_0_7_0,
            examples: &[
                (
                    "Discourage implicit measures",
                    r#"{"docId": "d1", "discourageImplicitMeasures": true}"#,
                ),
                (
                    "Raise the compatibility level and set the culture",
                    r#"{"docId": "d1", "compatibilityLevel": 1702, "culture": "de-DE"}"#,
                ),
                (
                    "Turn off auto date/time",
                    r#"{"docId": "d1", "autoDateTime": false}"#,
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
        let edit = {
            let document = session.document();
            let model = document
                .model
                .as_ref()
                .ok_or_else(|| OpError::no_document("the document has no semantic model"))?;
            settings_edit(model, &params)?
        };
        let auto = params
            .auto_date_time
            .and_then(|on| plan_edit(session, on, params.identifiers.clone()));
        if edit.is_empty() && auto.is_none() {
            let history = session.document_history();
            return Ok(ModelSettingsUpdateOut {
                changed: false,
                revision: history.revision,
                dirty: history.dirty,
                changed_object_ids: Vec::new(),
                recalculated: Vec::new(),
                settings: settings(session),
            });
        }
        let mut label = pbi_model::Command::label(&edit);
        let mut journal = json!({"docId": params.doc_id});
        for (key, value) in [
            (
                "discourageImplicitMeasures",
                params.discourage_implicit_measures.map(|v| json!(v)),
            ),
            (
                "compatibilityLevel",
                params.compatibility_level.map(|v| json!(v)),
            ),
            ("culture", params.culture.as_ref().map(|v| json!(v))),
            (
                "sourceQueryCulture",
                params.source_query_culture.as_ref().map(|v| json!(v)),
            ),
            ("autoDateTime", params.auto_date_time.map(|v| json!(v))),
        ] {
            if let (Some(value), Some(obj)) = (value, journal.as_object_mut()) {
                obj.insert(key.to_owned(), value);
            }
        }
        let mut group = CommandGroup::new(String::new());
        if !edit.is_empty() {
            group = group.with(edit);
        }
        if let Some(auto) = auto {
            if group.commands.is_empty() {
                label = auto.command.label.clone();
            } else {
                label = format!("{label}, auto date/time");
            }
            if let Some(obj) = journal.as_object_mut() {
                obj.insert("identifiers".to_owned(), json!(auto.identifiers));
            }
            group = group.with(auto.command);
        }
        group.label = label;
        let result = session.execute_document_command(group).await?;
        ctx.journal_as(Self::meta().id, journal);
        let out = DocumentEditOut::committed(ctx, &entry, &result);
        Ok(ModelSettingsUpdateOut {
            changed: out.changed,
            revision: out.revision,
            dirty: out.dirty,
            changed_object_ids: out.changed_object_ids,
            recalculated: out.recalculated,
            settings: settings(session),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::canonical_culture;

    #[test]
    fn cultures_match_exactly_and_canonically() {
        assert_eq!(canonical_culture("en-US"), Some("en-US"));
        assert_eq!(canonical_culture(" de_de "), Some("de-DE"));
        assert_eq!(canonical_culture("xx-YY"), None);
        assert_eq!(canonical_culture(""), None);
    }
}
