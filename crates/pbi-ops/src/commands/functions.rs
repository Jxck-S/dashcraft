//! User-defined functions (M11.9): `model.function.create`,
//! `model.function.update` and `model.function.delete`.
//!
//! A model function is a named DAX definition, `(params) => body`, that
//! measures, calculated columns, calculated tables and queries call like a
//! built-in function (`Sales.Net ( [Total Sales] )`). Power BI Desktop
//! creates them in the DAX query view and the TMDL view; here the Model
//! explorer's Functions node and these commands edit them. They are kept in
//! the file's shape (TMDL `function` blocks, the TMSL `functions` array)
//! with unknown properties untouched, and the edits are undoable document
//! commands. Changing a definition recomputes the calculated columns and
//! tables that call it.
//!
//! A definition that does not parse is kept with a warning (calls to it
//! fail until it is fixed). A rename does not rewrite the DAX that calls the
//! old name; those callers are listed in `dependents` and fail until they
//! are changed, as after a delete.

use pbi_model::names::names_eq;
use pbi_model::{CreateFunction, DeleteFunction, Document, Function, Model, ObjectId, SetFunction};
use pbi_session::{dax_function_parameters, dax_function_syntax_error, is_dax_builtin_function};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::edit::{DependentOut, DocumentEditOut, present};
use super::{BASE, SINCE_0_7_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::dto::RecalculatedOut;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

/// A parameter of a model function.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FunctionParamOut {
    pub name: String,
    /// The type hint as written, e.g. `SCALAR NUMERIC VAL` (absent when
    /// none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_hint: Option<String>,
}

/// A user-defined function of the model.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FunctionOut {
    /// Its object id.
    pub id: u64,
    pub name: String,
    /// The definition, `(params) => body`.
    pub expression: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_hidden: bool,
    /// Its parameters in order (empty when the definition does not parse).
    pub parameters: Vec<FunctionParamOut>,
}

pub(super) fn function_out(f: &Function) -> FunctionOut {
    FunctionOut {
        id: f.id.get(),
        name: f.name.clone(),
        expression: f.expression.clone(),
        description: f.description.clone().filter(|d| !d.trim().is_empty()),
        is_hidden: f.is_hidden,
        parameters: dax_function_parameters(&f.expression)
            .unwrap_or_default()
            .into_iter()
            .map(|(name, type_hint)| FunctionParamOut { name, type_hint })
            .collect(),
    }
}

/// Result of a function edit.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FunctionEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// The calculated tables and columns the edit recomputed over the
    /// loaded data, in order (absent when none); a failed one has no values
    /// until an edit or a refresh computes it again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recalculated: Vec<RecalculatedOut>,
    /// The function after the edit (absent after `model.function.delete`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<FunctionOut>,
    /// `model.function.delete` with `dryRun`: nothing was changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
    /// After a delete or a rename: the DAX that calls the function by its
    /// old name and fails until it is changed (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependents: Vec<DependentOut>,
    /// Problems that did not stop the edit: a definition that does not
    /// parse, callers that cannot be confirmed (absent when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

fn model_of(document: &Document) -> Result<&Model, OpError> {
    document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))
}

/// The function named `name` (case-insensitive).
fn find_function<'a>(model: &'a Model, name: &str) -> Result<&'a Function, OpError> {
    model.function(name.trim()).ok_or_else(|| {
        let names: Vec<String> = model.functions.iter().map(|f| f.name.clone()).collect();
        let hint = if names.is_empty() {
            "the model has no functions".to_owned()
        } else {
            format!("functions: {}", names.join(", "))
        };
        OpError::not_found(format!("no function named '{name}' ({hint})"))
            .with_data(serde_json::json!({ "functions": names }))
    })
}

/// `name` trimmed, refused when it is empty or a built-in DAX function.
fn function_name(name: &str) -> Result<String, OpError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(OpError::invalid_params("a function needs a name"));
    }
    if is_dax_builtin_function(name) {
        return Err(OpError::invalid_params(format!(
            "'{name}' is the name of a DAX function; choose another name"
        )));
    }
    Ok(name.to_owned())
}

/// A warning when `expression` does not parse as a function definition.
fn syntax_warning(name: &str, expression: &str) -> Option<String> {
    dax_function_syntax_error(expression).map(|err| {
        format!("the definition of function '{name}' does not parse ({err}); calls to it fail until it is fixed")
    })
}

/// Runs `command` and reports the function `id` after it.
async fn commit(
    entry: &DocEntry,
    ctx: &Ctx,
    id: Option<ObjectId>,
    command: impl pbi_model::Command + 'static,
    dependents: Vec<DependentOut>,
    warnings: Vec<String>,
) -> Result<FunctionEditOut, OpError> {
    let session = entry.session();
    let result = session.execute_document_command(command).await?;
    let edit = DocumentEditOut::committed(ctx, entry, &result);
    let function = id.and_then(|id| {
        let document = session.document();
        document
            .model
            .as_ref()
            .and_then(|m| m.functions.iter().find(|f| f.id == id))
            .map(function_out)
    });
    Ok(FunctionEditOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        recalculated: edit.recalculated,
        function,
        dry_run: false,
        dependents,
        warnings,
    })
}

// ---------------------------------------------------------------------------

/// `model.function.create`.
#[derive(Debug)]
pub struct ModelFunctionCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FunctionCreateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The function name: a letter or `_` first, then letters, digits, `_`
    /// or `.` (`Sales.Net`); not used by another function or a DAX
    /// function.
    pub name: String,
    /// The definition, `(params) => body`, e.g. `(amount) => amount * 0.9`.
    pub expression: String,
    #[serde(default)]
    pub description: Option<String>,
}

impl Command for ModelFunctionCreate {
    type Params = FunctionCreateParams;
    type Output = FunctionEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.function.create",
            title: "Create a function",
            summary: "Adds a user-defined DAX function to the model, `(params) => body`, that measures, calculated columns and queries call by name.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "A net amount function",
                    r#"{"docId": "d1", "name": "Sales.Net", "expression": "(amount) => amount * 0.9"}"#,
                ),
                (
                    "Typed parameters and a description",
                    r#"{"docId": "d1", "name": "Ratio", "expression": "(num : SCALAR NUMERIC VAL, den : SCALAR NUMERIC VAL) => DIVIDE ( num, den )", "description": "num / den, BLANK when den is 0"}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let name = function_name(&p.name)?;
        let warnings: Vec<String> = syntax_warning(&name, &p.expression).into_iter().collect();
        let (command, created) = {
            let document = entry.session().document();
            model_of(&document)?;
            let mut function = Function::new(name, p.expression);
            function.description = p.description.filter(|d| !d.trim().is_empty());
            (
                CreateFunction {
                    function,
                    index: None,
                },
                CreateFunction::created_id(&document),
            )
        };
        commit(&entry, ctx, Some(created), command, Vec::new(), warnings).await
    }
}

// ---------------------------------------------------------------------------

/// `model.function.update`.
#[derive(Debug)]
pub struct ModelFunctionUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FunctionUpdateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The function to change (its name, case-insensitive).
    pub function: String,
    /// A new name, not used by another function (rename). DAX that calls
    /// the old name is not rewritten; it is listed in `dependents`.
    #[serde(default)]
    pub name: Option<String>,
    /// A new definition, `(params) => body`.
    #[serde(default)]
    pub expression: Option<String>,
    /// The description (`null` or empty clears it).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub description: Option<Option<String>>,
}

impl Command for ModelFunctionUpdate {
    type Params = FunctionUpdateParams;
    type Output = FunctionEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.function.update",
            title: "Change a function",
            summary: "Renames a user-defined function or changes its definition or description in one undo step; the calculated columns that call it are recomputed.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Change the definition",
                    r#"{"docId": "d1", "function": "Sales.Net", "expression": "(amount) => amount * 0.8"}"#,
                ),
                (
                    "Rename",
                    r#"{"docId": "d1", "function": "Sales.Net", "name": "Sales.NetAmount"}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let (command, id, old_name) = {
            let document = session.document();
            let old = find_function(model_of(&document)?, &p.function)?;
            let mut function = old.clone();
            if let Some(name) = p.name.as_deref() {
                function.name = function_name(name)?;
            }
            if let Some(expression) = p.expression {
                function.expression = expression;
            }
            if let Some(description) = p.description {
                function.description = description.filter(|d| !d.trim().is_empty());
            }
            let label = if function.name != old.name {
                format!("Rename function '{}' to '{}'", old.name, function.name)
            } else {
                format!("Edit function '{}'", old.name)
            };
            (SetFunction { function, label }, old.id, old.name.clone())
        };
        let mut warnings = Vec::new();
        let mut dependents = Vec::new();
        // A case-only rename keeps every call working (DAX names are
        // case-insensitive).
        if !names_eq(&old_name, &command.function.name) {
            let found = session.delete_dependents(id)?;
            dependents = found
                .dependents
                .into_iter()
                .map(DependentOut::from)
                .collect();
            warnings.extend(found.warnings);
        }
        if let Some(w) = syntax_warning(&command.function.name, &command.function.expression) {
            warnings.push(w);
        }
        commit(&entry, ctx, Some(id), command, dependents, warnings).await
    }
}

// ---------------------------------------------------------------------------

/// `model.function.delete`.
#[derive(Debug)]
pub struct ModelFunctionDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FunctionDeleteParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The function to delete (its name, case-insensitive).
    pub function: String,
    /// List what calls the function without deleting it.
    #[serde(default)]
    pub dry_run: bool,
}

impl Command for ModelFunctionDelete {
    type Params = FunctionDeleteParams;
    type Output = FunctionEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "model.function.delete",
            title: "Delete a function",
            summary: "Deletes a user-defined function (undoable) and lists the measures, columns, tables and functions that call it, which fail until they are changed; `dryRun` only lists them.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "What calls it",
                    r#"{"docId": "d1", "function": "Sales.Net", "dryRun": true}"#,
                ),
                (
                    "Delete a function",
                    r#"{"docId": "d1", "function": "Sales.Net"}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let session = entry.session();
        let (id, function) = {
            let document = session.document();
            let f = find_function(model_of(&document)?, &p.function)?;
            (f.id, function_out(f))
        };
        let found = session.delete_dependents(id)?;
        let dependents: Vec<DependentOut> = found
            .dependents
            .into_iter()
            .map(DependentOut::from)
            .collect();
        if p.dry_run {
            let history = session.document_history();
            return Ok(FunctionEditOut {
                changed: false,
                revision: history.revision,
                dirty: history.dirty,
                changed_object_ids: Vec::new(),
                recalculated: Vec::new(),
                function: Some(function),
                dry_run: true,
                dependents,
                warnings: found.warnings,
            });
        }
        commit(
            &entry,
            ctx,
            None,
            DeleteFunction { function: id },
            dependents,
            found.warnings,
        )
        .await
    }
}
