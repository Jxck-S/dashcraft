//! Translations and cultures (M11.7): `model.cultures`,
//! `model.culture.create`, `model.culture.delete` and
//! `model.translation.set`.
//!
//! A culture (TOM `Culture`, e.g. `pt-PT`) holds the translated captions,
//! descriptions and display folders of the model, its tables, columns,
//! measures, hierarchies and levels. Power BI Desktop has no translation
//! editor (translations are edited with external tools); this one is a
//! DashCraft addition. Translations are kept in the file's shape (TMDL
//! `translations` blocks or the TMSL `translations` object); unknown
//! properties, annotations and linguistic metadata stay untouched.
//!
//! `security.viewAs` with a `culture` shows its captions in the Data pane
//! and the visuals' labels; it restricts no query.
//!
//! Edits are undoable document commands. Renames and deletes of tables,
//! columns, measures, hierarchies and levels keep the translations in step,
//! and an active "View as" follows a renamed culture and drops a deleted
//! one.

use pbi_model::names::names_eq;
use pbi_model::{
    ColumnKind, CreateCulture, Culture, DeleteCulture, Document, MemberShape, Model, ObjectId,
    ObjectTranslation, SetCulture, TranslationKind, TranslationProperty, TranslationTarget,
    is_valid_culture_name, translation_target_exists,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::edit::{DocumentEditOut, present};
use super::perspectives::member_shape;
use super::security::ViewAsOut;
use super::{BASE, DocParams, SINCE_0_7_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

/// The kind of a translatable object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TranslationKindOut {
    Model,
    Table,
    Column,
    Measure,
    Hierarchy,
    Level,
}

impl From<TranslationKind> for TranslationKindOut {
    fn from(kind: TranslationKind) -> Self {
        match kind {
            TranslationKind::Model => Self::Model,
            TranslationKind::Table => Self::Table,
            TranslationKind::Column => Self::Column,
            TranslationKind::Measure => Self::Measure,
            TranslationKind::Hierarchy => Self::Hierarchy,
            TranslationKind::Level => Self::Level,
        }
    }
}

/// The translations of one object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TranslationOut {
    pub kind: TranslationKindOut,
    /// The table of a column, measure, hierarchy or level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    /// The hierarchy of a level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hierarchy: Option<String>,
    /// The object's name (the model's name for the model).
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_folder: Option<String>,
}

impl TranslationOut {
    pub(super) fn of(t: ObjectTranslation) -> Self {
        Self {
            kind: t.target.kind.into(),
            table: t.target.table,
            hierarchy: t.target.hierarchy,
            name: t.target.name,
            caption: t.caption,
            description: t.description,
            display_folder: t.display_folder,
        }
    }
}

/// An object of the model that can be translated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TranslatableObjectOut {
    pub kind: TranslationKindOut,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hierarchy: Option<String>,
    pub name: String,
    /// Hidden in report view (the object or its table).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// It has a display folder to translate (columns, measures and
    /// hierarchies).
    pub has_display_folder: bool,
}

/// A culture of the model.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CultureOut {
    /// The culture name, e.g. `pt-PT`.
    pub name: String,
    /// Its translated objects, in file order.
    pub translations: Vec<TranslationOut>,
    /// It carries linguistic metadata (Q&A synonyms, edited by\n    /// model.synonyms.set and kept as is otherwise).
    pub linguistic_metadata: bool,
}

fn culture_out(c: &Culture) -> CultureOut {
    CultureOut {
        name: c.name.clone(),
        translations: c
            .translations()
            .into_iter()
            .map(TranslationOut::of)
            .collect(),
        linguistic_metadata: c.linguistic_metadata.is_some(),
    }
}

/// The model's name as translations use it (`Model` when unnamed).
fn model_name(model: &Model) -> &str {
    if model.name.trim().is_empty() {
        "Model"
    } else {
        &model.name
    }
}

/// Every translatable object of `model`, in model order (auto date/time
/// tables left out).
fn translatable_objects(model: &Model) -> Vec<TranslatableObjectOut> {
    let object = |kind: TranslationKind,
                  table: Option<&str>,
                  hierarchy: Option<&str>,
                  name: &str,
                  hidden: bool| TranslatableObjectOut {
        kind: kind.into(),
        table: table.map(str::to_owned),
        hierarchy: hierarchy.map(str::to_owned),
        name: name.to_owned(),
        hidden,
        has_display_folder: kind
            .properties()
            .contains(&TranslationProperty::DisplayFolder),
    };
    let mut out = vec![object(
        TranslationKind::Model,
        None,
        None,
        model_name(model),
        false,
    )];
    for t in model.tables.iter().filter(|t| !t.is_auto_date_table()) {
        let table = Some(t.name.as_str());
        out.push(object(
            TranslationKind::Table,
            None,
            None,
            &t.name,
            t.is_hidden,
        ));
        for c in t
            .columns
            .iter()
            .filter(|c| !matches!(c.kind, ColumnKind::RowNumber))
        {
            out.push(object(
                TranslationKind::Column,
                table,
                None,
                &c.name,
                t.is_hidden || c.is_hidden,
            ));
        }
        for m in &t.measures {
            out.push(object(
                TranslationKind::Measure,
                table,
                None,
                &m.name,
                t.is_hidden || m.is_hidden,
            ));
        }
        for h in &t.hierarchies {
            let hidden = t.is_hidden || h.is_hidden;
            out.push(object(
                TranslationKind::Hierarchy,
                table,
                None,
                &h.name,
                hidden,
            ));
            for l in &h.levels {
                out.push(object(
                    TranslationKind::Level,
                    table,
                    Some(&h.name),
                    &l.name,
                    hidden,
                ));
            }
        }
    }
    out
}

/// Result of a culture or translation edit.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CultureEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The culture after the edit (absent after `model.culture.delete`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub culture: Option<CultureOut>,
    /// The "View as" state after the edit (it drops a deleted culture).
    pub view_as: ViewAsOut,
}

pub(super) fn model_of(document: &Document) -> Result<&Model, OpError> {
    document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))
}

/// The culture named `name` (case-insensitive).
pub(super) fn find_culture<'a>(model: &'a Model, name: &str) -> Result<&'a Culture, OpError> {
    model.culture(name.trim()).ok_or_else(|| {
        let names: Vec<String> = model.cultures.iter().map(|c| c.name.clone()).collect();
        let hint = if names.is_empty() {
            "the model has no cultures".to_owned()
        } else {
            format!("cultures: {}", names.join(", "))
        };
        OpError::not_found(format!("no culture named '{name}' ({hint})"))
            .with_data(serde_json::json!({ "cultures": names }))
    })
}

/// The shape new translations take in this model: the one its cultures
/// already use, else the one of its perspectives or files.
fn translation_shape(model: &Model) -> MemberShape {
    model
        .cultures
        .iter()
        .find_map(Culture::translation_shape)
        .unwrap_or_else(|| member_shape(model))
}

/// Runs `command` and reports the culture `id` after it.
async fn commit(
    entry: &DocEntry,
    ctx: &Ctx,
    id: Option<ObjectId>,
    command: impl pbi_model::Command + 'static,
) -> Result<CultureEditOut, OpError> {
    let session = entry.session();
    let result = session.execute_document_command(command).await?;
    let edit = DocumentEditOut::committed(ctx, entry, &result);
    let culture = id.and_then(|id| {
        let document = session.document();
        document
            .model
            .as_ref()
            .and_then(|m| m.cultures.iter().find(|c| c.id == id))
            .map(culture_out)
    });
    Ok(CultureEditOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        culture,
        view_as: ViewAsOut::of(session),
    })
}

// ---------------------------------------------------------------------------

/// `model.cultures`.
#[derive(Debug)]
pub struct ModelCultures;

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelCulturesOut {
    /// The model's default culture (`culture` of the model), if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_culture: Option<String>,
    /// The model's cultures with their translations, in model order.
    pub cultures: Vec<CultureOut>,
    /// The objects that can be translated, in model order: the model, then
    /// each table with its columns, measures, hierarchies and levels.
    pub objects: Vec<TranslatableObjectOut>,
}

impl Command for ModelCultures {
    type Params = DocParams;
    type Output = ModelCulturesOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.cultures",
            title: "Cultures and translations",
            summary: "The model's cultures with their translated captions, descriptions and display folders, and the objects that can be translated.",
            category: Category::Inspect,
            examples: &[("Cultures of d1", r#"{"docId": "d1"}"#)],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, _ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        let document = entry.session().document();
        let Some(model) = document.model.as_ref() else {
            return Ok(ModelCulturesOut {
                default_culture: None,
                cultures: Vec::new(),
                objects: Vec::new(),
            });
        };
        Ok(ModelCulturesOut {
            default_culture: model.culture.clone().filter(|c| !c.trim().is_empty()),
            cultures: model.cultures.iter().map(culture_out).collect(),
            objects: translatable_objects(model),
        })
    }
}

// ---------------------------------------------------------------------------

/// `model.culture.create`.
#[derive(Debug)]
pub struct ModelCultureCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CultureCreateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The culture name: a language tag such as `pt-PT` or `de-DE`, not
    /// used by another culture.
    pub name: String,
}

impl Command for ModelCultureCreate {
    type Params = CultureCreateParams;
    type Output = CultureEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.culture.create",
            title: "Add a culture",
            summary: "Adds a culture (a language such as pt-PT) to translate captions, descriptions and display folders into (a DashCraft addition; Desktop has no translation editor).",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Portuguese (Portugal)",
                r#"{"docId": "d1", "name": "pt-PT"}"#,
            )],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let name = p.name.trim();
        if !is_valid_culture_name(name) {
            return Err(OpError::invalid_params(format!(
                "'{name}' is not a culture name (a language tag such as en-US or pt-PT)"
            )));
        }
        let (command, created) = {
            let document = entry.session().document();
            let model = model_of(&document)?;
            if let Some(c) = model.culture(name) {
                return Err(OpError::invalid_params(format!(
                    "the model already has culture '{}'",
                    c.name
                )));
            }
            let culture = Culture {
                name: name.to_owned(),
                ..Culture::default()
            };
            (
                CreateCulture {
                    culture,
                    index: None,
                },
                CreateCulture::created_id(&document),
            )
        };
        commit(&entry, ctx, Some(created), command).await
    }
}

// ---------------------------------------------------------------------------

/// `model.culture.delete`.
#[derive(Debug)]
pub struct ModelCultureDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CultureDeleteParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The culture to delete (its name, case-insensitive).
    pub culture: String,
}

impl Command for ModelCultureDelete {
    type Params = CultureDeleteParams;
    type Output = CultureEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.culture.delete",
            title: "Delete a culture",
            summary: "Deletes a culture with its translations (undoable); it leaves an active \"View as\".",
            category: Category::Edit,
            mutates_document: true,
            examples: &[("Delete a culture", r#"{"docId": "d1", "culture": "pt-PT"}"#)],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let id = {
            let document = entry.session().document();
            find_culture(model_of(&document)?, &p.culture)?.id
        };
        commit(&entry, ctx, None, DeleteCulture { culture: id }).await
    }
}

// ---------------------------------------------------------------------------

/// `model.translation.set`.
#[derive(Debug)]
pub struct ModelTranslationSet;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TranslationSetParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The culture (its name, case-insensitive).
    pub culture: String,
    /// The table, or the table of the column, measure, hierarchy or level.
    /// Absent: the model itself.
    #[serde(default)]
    pub table: Option<String>,
    /// A column of `table`.
    #[serde(default)]
    pub column: Option<String>,
    /// A measure of `table`.
    #[serde(default)]
    pub measure: Option<String>,
    /// A hierarchy of `table` (with `level`: a level of it).
    #[serde(default)]
    pub hierarchy: Option<String>,
    /// A level of `hierarchy`.
    #[serde(default)]
    pub level: Option<String>,
    /// The translated caption (`null` or empty clears it).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub caption: Option<Option<String>>,
    /// The translated description (`null` or empty clears it).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub description: Option<Option<String>>,
    /// The translated display folder of a column, measure or hierarchy
    /// (`null` or empty clears it).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub display_folder: Option<Option<String>>,
}

/// The object `p` names, in the model's spelling; a name the model does
/// not have is kept when the culture still translates it (to clear a
/// stale translation).
fn requested_target(
    model: &Model,
    culture: &Culture,
    p: &TranslationSetParams,
) -> Result<TranslationTarget, OpError> {
    let trimmed = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let (table, column, measure, hierarchy, level) = (
        trimmed(&p.table),
        trimmed(&p.column),
        trimmed(&p.measure),
        trimmed(&p.hierarchy),
        trimmed(&p.level),
    );
    let members = [column.is_some(), measure.is_some(), hierarchy.is_some()];
    if members.iter().filter(|m| **m).count() > 1 {
        return Err(OpError::invalid_params(
            "name one of column, measure and hierarchy",
        ));
    }
    if level.is_some() && hierarchy.is_none() {
        return Err(OpError::invalid_params("a level needs its hierarchy"));
    }
    let Some(table) = table else {
        if members.contains(&true) || level.is_some() {
            return Err(OpError::invalid_params(
                "a column, measure, hierarchy or level needs its table",
            ));
        }
        return Ok(TranslationTarget::model(model_name(model)));
    };
    let model_table = model.table(&table);
    let table_name = model_table.map_or(table, |t| t.name.clone());
    let mut target = match (column, measure, hierarchy, level) {
        (Some(c), _, _, _) => TranslationTarget::member(
            TranslationKind::Column,
            &table_name,
            model_table
                .and_then(|t| t.column(&c))
                .map_or(c.as_str(), |c| c.name.as_str()),
        ),
        (_, Some(m), _, _) => TranslationTarget::member(
            TranslationKind::Measure,
            &table_name,
            model_table
                .and_then(|t| t.measure(&m))
                .map_or(m.as_str(), |m| m.name.as_str()),
        ),
        (_, _, Some(h), level) => {
            let model_h = model_table.and_then(|t| t.hierarchy(&h));
            let h = model_h.map_or(h.as_str(), |h| h.name.as_str());
            match level {
                Some(l) => {
                    let spelled = model_h
                        .and_then(|h| h.levels.iter().find(|x| names_eq(&x.name, &l)))
                        .map_or(l.as_str(), |x| x.name.as_str());
                    TranslationTarget::level(&table_name, h, spelled)
                }
                None => TranslationTarget::member(TranslationKind::Hierarchy, &table_name, h),
            }
        }
        _ => TranslationTarget::table(&table_name),
    };
    if !translation_target_exists(model, &target) {
        match culture.translation(&target) {
            Some(existing) => target = existing.target,
            None => {
                return Err(OpError::not_found(format!(
                    "the model has no {}",
                    target.label()
                )));
            }
        }
    }
    Ok(target)
}

impl Command for ModelTranslationSet {
    type Params = TranslationSetParams;
    type Output = CultureEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.translation.set",
            title: "Set a translation",
            summary: "Sets or clears the translated caption, description and/or display folder of the model, a table, column, measure, hierarchy or level in a culture, in one undo step.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Caption of a table",
                    r#"{"docId": "d1", "culture": "pt-PT", "table": "Stores", "caption": "Lojas"}"#,
                ),
                (
                    "Caption and display folder of a measure",
                    r#"{"docId": "d1", "culture": "pt-PT", "table": "Orders", "measure": "Total Sales", "caption": "Vendas totais", "displayFolder": "Vendas"}"#,
                ),
                (
                    "Clear a column caption",
                    r#"{"docId": "d1", "culture": "pt-PT", "table": "Stores", "column": "Region", "caption": null}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let values = [
            (TranslationProperty::Caption, p.caption.clone()),
            (TranslationProperty::Description, p.description.clone()),
            (TranslationProperty::DisplayFolder, p.display_folder.clone()),
        ];
        if values.iter().all(|(_, v)| v.is_none()) {
            return Err(OpError::invalid_params(
                "nothing to set: give caption, description and/or displayFolder",
            ));
        }
        let (command, id) = {
            let document = entry.session().document();
            let model = model_of(&document)?;
            let old = find_culture(model, &p.culture)?;
            let target = requested_target(model, old, &p)?;
            let shape = old
                .translation_shape()
                .unwrap_or_else(|| translation_shape(model));
            let mut culture = old.clone();
            for (property, value) in values {
                let Some(value) = value else {
                    continue;
                };
                let value = value.as_deref().map(str::trim).filter(|v| !v.is_empty());
                if value.is_some() && !target.kind.properties().contains(&property) {
                    return Err(OpError::invalid_params(format!(
                        "{} has no {} to translate",
                        target.label(),
                        property.label()
                    )));
                }
                culture.set_translation(&target, property, value, shape, model_name(model));
            }
            let label = format!("Edit translation of {} ({})", target.label(), old.name);
            (SetCulture { culture, label }, old.id)
        };
        commit(&entry, ctx, Some(id), command).await
    }
}
