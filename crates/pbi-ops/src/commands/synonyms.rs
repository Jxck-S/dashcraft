//! Q&A synonyms (M11.8): `model.synonyms` and `model.synonyms.set`.
//!
//! Power BI Desktop keeps the synonyms of tables, columns and measures in
//! each culture's linguistic schema (the `linguisticMetadata` JSON, Q&A's
//! "Entities" with their "Terms"); the Model view's Properties pane edits
//! those of the default culture. These commands read and edit them per
//! culture; everything else in the schema (generated and suggested terms,
//! relationships, unknown keys, the text's formatting) is kept as is.
//! Removing a generated term marks it `Deleted`, as Desktop does, so that
//! it is not generated again.
//!
//! Edits are undoable document commands. Renames of tables, columns and
//! measures keep the entities bound to them (their keys stay); deletes
//! remove them with the linguistic relationships that refer to them.

use pbi_model::names::names_eq;
use pbi_model::{
    CommandGroup, CreateCulture, Culture, Document, MemberShape, Model, ObjectId, SetCulture,
    SynonymEntity, SynonymError, SynonymTarget, synonym_target_exists,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::cultures::{find_culture, model_of};
use super::edit::DocumentEditOut;
use super::perspectives::member_shape;
use super::{BASE, SINCE_0_7_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

/// The culture new synonyms go to when none is named and the model has no
/// default culture.
const FALLBACK_CULTURE: &str = "en-US";

/// The kind of object an entity binds to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum SynonymKindOut {
    Table,
    Column,
    Measure,
}

/// A term of an entity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SynonymTermOut {
    pub term: String,
    /// `Generated`, `Authored`, `Suggested` or `Deleted` (absent when the
    /// schema gives none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
}

/// An entity of a culture's linguistic schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SynonymEntityOut {
    /// The entity's key in the schema (e.g. `orders.amount`).
    pub key: String,
    /// What the binding names in the model; absent when the model has no
    /// such table, column or measure, or for other bindings (hierarchy
    /// levels, filtered entities).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<SynonymKindOut>,
    /// The bound table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    /// The bound column or measure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Every term, in order.
    pub terms: Vec<SynonymTermOut>,
    /// The terms Q&A uses (neither suggested nor deleted), in order.
    pub synonyms: Vec<String>,
}

/// The linguistic schema of a culture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SynonymCultureOut {
    /// The culture name, e.g. `en-US`.
    pub name: String,
    /// Synonyms can be edited: the culture has no linguistic metadata yet
    /// or JSON metadata (XML metadata is kept as is).
    pub editable: bool,
    /// The schema's `Version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The schema's `Language`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The schema's entities, in order.
    pub entities: Vec<SynonymEntityOut>,
}

fn kind_of(model: &Model, target: &SynonymTarget) -> Option<SynonymKindOut> {
    let table = model.table(&target.table)?;
    match &target.field {
        None => Some(SynonymKindOut::Table),
        Some(f) if table.column(f).is_some() => Some(SynonymKindOut::Column),
        Some(f) if table.measure(f).is_some() => Some(SynonymKindOut::Measure),
        Some(_) => None,
    }
}

fn entity_out(model: &Model, e: SynonymEntity) -> SynonymEntityOut {
    let synonyms = e.synonyms();
    SynonymEntityOut {
        key: e.key,
        kind: e.target.as_ref().and_then(|t| kind_of(model, t)),
        table: e.target.as_ref().map(|t| t.table.clone()),
        field: e.target.and_then(|t| t.field),
        state: e.state,
        terms: e
            .terms
            .into_iter()
            .map(|t| SynonymTermOut {
                term: t.term,
                state: t.state,
                weight: t.weight,
            })
            .collect(),
        synonyms,
    }
}

fn culture_out(model: &Model, c: &Culture) -> SynonymCultureOut {
    let schema = c.linguistic_schema().unwrap_or_default();
    SynonymCultureOut {
        name: c.name.clone(),
        editable: c.synonyms_editable(),
        version: schema.version,
        language: schema.language,
        entities: schema
            .entities
            .into_iter()
            .map(|e| entity_out(model, e))
            .collect(),
    }
}

/// The model's default culture (`culture`), if set.
fn default_culture(model: &Model) -> Option<String> {
    model.culture.clone().filter(|c| !c.trim().is_empty())
}

// ---------------------------------------------------------------------------

/// `model.synonyms`.
#[derive(Debug)]
pub struct ModelSynonyms;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SynonymsParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// Only this culture (its name, case-insensitive); absent: every
    /// culture.
    #[serde(default)]
    pub culture: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelSynonymsOut {
    /// The model's default culture (`culture` of the model), if set; the
    /// one `model.synonyms.set` edits when none is named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_culture: Option<String>,
    /// The cultures' linguistic schemas, in model order.
    pub cultures: Vec<SynonymCultureOut>,
}

impl Command for ModelSynonyms {
    type Params = SynonymsParams;
    type Output = ModelSynonymsOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.synonyms",
            title: "Q&A synonyms",
            summary: "The Q&A synonyms of tables, columns and measures per culture: the entities of each culture's linguistic schema with their terms and states.",
            category: Category::Inspect,
            examples: &[
                ("Synonyms of d1", r#"{"docId": "d1"}"#),
                ("One culture", r#"{"docId": "d1", "culture": "en-US"}"#),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, _ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        let document = entry.session().document();
        let Some(model) = document.model.as_ref() else {
            return Ok(ModelSynonymsOut {
                default_culture: None,
                cultures: Vec::new(),
            });
        };
        let cultures = match &p.culture {
            Some(name) => vec![culture_out(model, find_culture(model, name)?)],
            None => model
                .cultures
                .iter()
                .map(|c| culture_out(model, c))
                .collect(),
        };
        Ok(ModelSynonymsOut {
            default_culture: default_culture(model),
            cultures,
        })
    }
}

// ---------------------------------------------------------------------------

/// `model.synonyms.set`.
#[derive(Debug)]
pub struct ModelSynonymsSet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SynonymsSetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The culture (its name, case-insensitive). Absent: the model's
    /// default culture (`en-US` when it has none), added in the same undo
    /// step when the model does not have it yet.
    #[serde(default)]
    pub culture: Option<String>,
    /// The table, or the table of the column or measure.
    pub table: String,
    /// A column of `table`.
    #[serde(default)]
    pub column: Option<String>,
    /// A measure of `table`.
    #[serde(default)]
    pub measure: Option<String>,
    /// The synonyms Q&A should use for the object, in order (an empty list
    /// removes them all). Blank and repeated (ignoring case) ones are
    /// ignored; at most 256 of at most 512 characters.
    pub synonyms: Vec<String>,
}

/// Result of `model.synonyms.set`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SynonymsEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The culture was added by this edit (the default culture was
    /// missing).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub created_culture: bool,
    /// The object's synonyms after the edit.
    pub synonyms: Vec<String>,
    /// The culture's linguistic schema after the edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub culture: Option<SynonymCultureOut>,
}

/// The object `p` names, in the model's spelling; one the model does not
/// have is accepted when the culture still has synonyms for it (to clear
/// them).
fn requested_target(
    model: &Model,
    culture: Option<&Culture>,
    p: &SynonymsSetParams,
) -> Result<(SynonymTarget, bool), OpError> {
    let trimmed = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let table = p.table.trim();
    if table.is_empty() {
        return Err(OpError::invalid_params("name the table"));
    }
    let (column, measure) = (trimmed(&p.column), trimmed(&p.measure));
    let model_table = model.table(table);
    let table_name = model_table.map_or(table, |t| t.name.as_str());
    let (target, kind) = match (column, measure) {
        (Some(_), Some(_)) => {
            return Err(OpError::invalid_params(
                "name a column or a measure, not both",
            ));
        }
        (Some(c), None) => (
            SynonymTarget::field(
                table_name,
                model_table
                    .and_then(|t| t.column(&c))
                    .map_or(c.as_str(), |c| c.name.as_str()),
            ),
            "column",
        ),
        (None, Some(m)) => (
            SynonymTarget::field(
                table_name,
                model_table
                    .and_then(|t| t.measure(&m))
                    .map_or(m.as_str(), |m| m.name.as_str()),
            ),
            "measure",
        ),
        (None, None) => (SynonymTarget::table(table_name), "table"),
    };
    let exists = match kind {
        "column" => model_table
            .zip(target.field.as_deref())
            .is_some_and(|(t, f)| t.column(f).is_some()),
        "measure" => model_table
            .zip(target.field.as_deref())
            .is_some_and(|(t, f)| t.measure(f).is_some()),
        _ => synonym_target_exists(model, &target),
    };
    let stale = culture.is_some_and(|c| !c.synonyms(&target).is_empty());
    if !exists && !(stale && p.synonyms.iter().all(|s| s.trim().is_empty())) {
        return Err(OpError::not_found(format!(
            "the model has no {kind} {}",
            target.label()
        )));
    }
    // A field of the other kind with that name keeps its entities.
    Ok((
        target.clone(),
        exists || synonym_target_exists(model, &target),
    ))
}

fn synonym_error(e: SynonymError) -> OpError {
    match e {
        SynonymError::NotEditable => OpError::unsupported(e.to_string()),
        SynonymError::TooMany | SynonymError::TooLong(_) => OpError::invalid_params(e.to_string()),
    }
}

/// The shape a culture without linguistic metadata gets it in: its
/// translations' shape, else the model's.
fn shape_of(model: &Model, culture: &Culture) -> MemberShape {
    culture
        .translation_shape()
        .unwrap_or_else(|| member_shape(model))
}

async fn commit(
    entry: &DocEntry,
    ctx: &Ctx,
    id: ObjectId,
    target: &SynonymTarget,
    created_culture: bool,
    command: impl pbi_model::Command + 'static,
) -> Result<SynonymsEditOut, OpError> {
    let session = entry.session();
    let result = session.execute_document_command(command).await?;
    let edit = DocumentEditOut::committed(ctx, entry, &result);
    let document = session.document();
    let after = document
        .model
        .as_ref()
        .and_then(|m| m.cultures.iter().find(|c| c.id == id).map(|c| (m, c)));
    Ok(SynonymsEditOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        created_culture: created_culture && edit.changed,
        synonyms: after.map(|(_, c)| c.synonyms(target)).unwrap_or_default(),
        culture: after.map(|(m, c)| culture_out(m, c)),
    })
}

impl Command for ModelSynonymsSet {
    type Params = SynonymsSetParams;
    type Output = SynonymsEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.synonyms.set",
            title: "Set Q&A synonyms",
            summary: "Sets the Q&A synonyms of a table, column or measure in a culture's linguistic schema (the default culture when none is named), in one undo step; other terms and the rest of the schema are kept.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Synonyms of a table",
                    r#"{"docId": "d1", "table": "Stores", "synonyms": ["shops", "outlets"]}"#,
                ),
                (
                    "Synonyms of a measure in a culture",
                    r#"{"docId": "d1", "culture": "en-US", "table": "Orders", "measure": "Total Sales", "synonyms": ["revenue", "turnover"]}"#,
                ),
                (
                    "Remove the synonyms of a column",
                    r#"{"docId": "d1", "table": "Stores", "column": "Region", "synonyms": []}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let (command, id, target, created) = {
            let document: &Document = &entry.session().document();
            let model = model_of(document)?;
            let existing = match p.culture.as_deref().map(str::trim) {
                Some(name) => Some(find_culture(model, name)?),
                None => {
                    let name = default_culture(model).unwrap_or_else(|| FALLBACK_CULTURE.into());
                    model
                        .cultures
                        .iter()
                        .find(|c| names_eq(&c.name, name.trim()))
                }
            };
            let (target, exists) = requested_target(model, existing, &p)?;
            match existing {
                Some(old) => {
                    let mut culture = old.clone();
                    if exists {
                        culture
                            .set_synonyms(&target, &p.synonyms, shape_of(model, old))
                            .map_err(synonym_error)?;
                    } else {
                        // Leftovers of an object the model no longer has: its
                        // entities go (kept as Deleted terms, they would bind
                        // to nothing).
                        culture.remove_synonym_target(&target);
                    }
                    let label = format!("Edit synonyms of {} ({})", target.label(), old.name);
                    let command =
                        CommandGroup::new(label.clone()).with(SetCulture { culture, label });
                    (command, old.id, target, false)
                }
                None => {
                    let name = default_culture(model)
                        .map_or_else(|| FALLBACK_CULTURE.to_owned(), |c| c.trim().to_owned());
                    let mut culture = Culture {
                        name: name.clone(),
                        ..Culture::default()
                    };
                    culture
                        .set_synonyms(&target, &p.synonyms, member_shape(model))
                        .map_err(synonym_error)?;
                    let id = CreateCulture::created_id(document);
                    let label = format!("Edit synonyms of {} ({name})", target.label());
                    let mut command = CommandGroup::new(label);
                    // Nothing to add (no synonyms): no culture either.
                    if culture.linguistic_metadata.is_some() {
                        command = command.with(CreateCulture {
                            culture,
                            index: None,
                        });
                    }
                    (command, id, target, true)
                }
            }
        };
        commit(&entry, ctx, id, &target, created, command).await
    }
}
