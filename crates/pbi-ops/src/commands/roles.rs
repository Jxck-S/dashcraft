//! Security roles (M11.4; Power BI Desktop: Modeling → Manage roles):
//! `security.role.create`, `security.role.update`, `security.role.delete`
//! and `security.role.setTablePermission`.
//!
//! A role has a name, an optional description, a model permission (`read`
//! in Desktop), members kept as text (usually assigned in the Power BI
//! service) and per-table DAX row filters: a row is visible when its
//! table's filter is TRUE. A filter is DAX or a simple rule (`column`
//! `operator` `values`) compiled to DAX. Object-level security
//! (`columnPermission`, `metadataPermission`) and unknown properties stay
//! untouched in the role and its table permissions.
//!
//! Edits are undoable document commands. An active "View as" follows them
//! without a refresh: its roles follow renames, deleted roles leave it, and
//! changed filters apply at once.

use pbi_model::names::{dax_column_ref, dax_string_literal};
use pbi_model::{
    CreateRole, DeleteRole, Document, MemberShape, Model, ObjectId, Role, SetRole, TablePermission,
    names_eq,
};
use pbi_session::dax_syntax_error;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::edit::{DocumentEditOut, present};
use super::security::{SecurityRoleOut, ViewAsOut, role_out};
use super::{BASE, SINCE_0_7_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::{DocEntry, Workspace};

/// The name of a new role when none is given (numbered when taken), as in
/// Power BI Desktop.
const DEFAULT_ROLE: &str = "Untitled";
/// Model permissions a role can have (TOM `ModelPermission`).
const MODEL_PERMISSIONS: [&str; 5] = ["none", "read", "readRefresh", "refresh", "administrator"];
/// Most members a role can list.
const MAX_MEMBERS: usize = 10_000;
/// Longest member name (characters).
const MAX_MEMBER_CHARS: usize = 1024;

/// A comparison of a filter rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum RuleOperator {
    /// `=` (one value).
    Equals,
    /// `<>` (one value).
    NotEquals,
    /// `>` (one value).
    GreaterThan,
    /// `>=` (one value).
    GreaterThanOrEqual,
    /// `<` (one value).
    LessThan,
    /// `<=` (one value).
    LessThanOrEqual,
    /// `IN { … }` (one or more values).
    In,
    /// `NOT … IN { … }` (one or more values).
    NotIn,
    /// `CONTAINSSTRING` (one text value; case-insensitive).
    Contains,
    /// `ISBLANK` (no value).
    IsBlank,
    /// `NOT ISBLANK` (no value).
    IsNotBlank,
}

/// How the rules of a filter combine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum RuleJoin {
    /// Every rule must hold (`&&`).
    #[default]
    And,
    /// Any rule may hold (`||`).
    Or,
}

/// One rule of the simple filter builder: `column operator values`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilterRuleParam {
    /// A column of the filtered table.
    pub column: String,
    pub operator: RuleOperator,
    /// The values compared with: text, numbers or booleans (none for
    /// `isBlank`/`isNotBlank`, one or more for `in`/`notIn`, else one).
    #[serde(default)]
    #[schemars(with = "Vec<RuleValue>")]
    pub values: Vec<serde_json::Value>,
}

/// A value of a filter rule.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum RuleValue {
    Text(String),
    Number(f64),
    Bool(bool),
}

/// A table filter of a new role.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TablePermissionParam {
    /// The filtered table.
    pub table: String,
    /// The DAX row filter (a row is visible when it is TRUE). Give this or
    /// `rules`.
    #[serde(default)]
    pub filter_expression: Option<String>,
    /// Simple rules compiled to the DAX filter, instead of
    /// `filterExpression`.
    #[serde(default)]
    pub rules: Option<Vec<FilterRuleParam>>,
    /// How `rules` combine (default `and`).
    #[serde(default)]
    pub rule_join: Option<RuleJoin>,
}

/// Result of a role edit.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RoleEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    /// Problems that did not stop the edit (a filter whose DAX does not
    /// parse: "View as" with the role shows no rows until it is fixed);
    /// absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The role after the edit (absent after `security.role.delete`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<SecurityRoleOut>,
    /// The "View as" state after the edit (it follows renamed and deleted
    /// roles and applies changed filters at once).
    pub view_as: ViewAsOut,
}

/// The role named `name` (case-insensitive).
fn find_role(model: &Model, name: &str) -> Result<Role, OpError> {
    model.role(name.trim()).cloned().ok_or_else(|| {
        let names: Vec<String> = model.roles.iter().map(|r| r.name.clone()).collect();
        let hint = if names.is_empty() {
            "the model has no roles".to_owned()
        } else {
            format!("roles: {}", names.join(", "))
        };
        OpError::not_found(format!("no role named '{name}' ({hint})"))
            .with_data(serde_json::json!({ "roles": names }))
    })
}

fn model_of(document: &Document) -> Result<&Model, OpError> {
    document
        .model
        .as_ref()
        .ok_or_else(|| OpError::no_document("the document has no semantic model"))
}

/// The canonical spelling of a model permission.
fn model_permission(value: &str) -> Result<String, OpError> {
    MODEL_PERMISSIONS
        .iter()
        .find(|p| p.eq_ignore_ascii_case(value.trim()))
        .map(|p| (*p).to_owned())
        .ok_or_else(|| {
            OpError::invalid_params(format!(
                "unknown model permission '{value}' (one of: {})",
                MODEL_PERMISSIONS.join(", ")
            ))
        })
}

/// Checks a member list (as text).
fn check_members(members: &[String]) -> Result<(), OpError> {
    if members.len() > MAX_MEMBERS {
        return Err(OpError::invalid_params(format!(
            "a role lists at most {MAX_MEMBERS} members"
        )));
    }
    if let Some(m) = members
        .iter()
        .find(|m| m.chars().count() > MAX_MEMBER_CHARS)
    {
        return Err(OpError::invalid_params(format!(
            "member '{}…' is longer than {MAX_MEMBER_CHARS} characters",
            m.chars().take(40).collect::<String>()
        )));
    }
    Ok(())
}

/// The shape new members take in this model: the one its roles already use,
/// else the one of the files it was read from (TMDL or TMSL JSON).
fn member_shape(model: &Model, role: &Role) -> MemberShape {
    if let Some(shape) = role
        .member_shape()
        .or_else(|| model.roles.iter().find_map(Role::member_shape))
    {
        return shape;
    }
    let tmdl = model
        .roles
        .iter()
        .filter_map(|r| r.origin.as_ref())
        .chain(model.tables.iter().filter_map(|t| t.origin.as_ref()))
        .any(|o| o.path.to_ascii_lowercase().ends_with(".tmdl"));
    if tmdl {
        MemberShape::Tmdl
    } else {
        MemberShape::Tmsl
    }
}

/// The DAX literal of a rule value.
fn dax_value(value: &serde_json::Value) -> Result<String, OpError> {
    match value {
        serde_json::Value::String(s) => Ok(dax_string_literal(s)),
        serde_json::Value::Number(n) if n.as_f64().is_some_and(f64::is_finite) => Ok(n.to_string()),
        serde_json::Value::Bool(true) => Ok("TRUE()".to_owned()),
        serde_json::Value::Bool(false) => Ok("FALSE()".to_owned()),
        other => Err(OpError::invalid_params(format!(
            "a rule value must be text, a number or a boolean, not {other}"
        ))),
    }
}

/// Compiles simple rules on `table` to a DAX row filter.
pub(crate) fn compile_rules(
    model: &Model,
    table: &str,
    rules: &[FilterRuleParam],
    join: RuleJoin,
) -> Result<String, OpError> {
    let t = model
        .table(table)
        .ok_or_else(|| OpError::not_found(format!("no table '{table}'")))?;
    if rules.is_empty() {
        return Err(OpError::invalid_params("give at least one rule"));
    }
    let mut parts = Vec::with_capacity(rules.len());
    for rule in rules {
        let column = t
            .columns
            .iter()
            .find(|c| names_eq(&c.name, rule.column.trim()))
            .ok_or_else(|| {
                OpError::not_found(format!(
                    "table '{}' has no column '{}'",
                    t.name, rule.column
                ))
            })?;
        let reference = dax_column_ref(&t.name, &column.name);
        let values = rule
            .values
            .iter()
            .map(dax_value)
            .collect::<Result<Vec<_>, _>>()?;
        let one = || -> Result<&String, OpError> {
            match values.as_slice() {
                [v] => Ok(v),
                _ => Err(OpError::invalid_params(format!(
                    "the rule on '{}' needs exactly one value",
                    column.name
                ))),
            }
        };
        let many = || -> Result<String, OpError> {
            if values.is_empty() {
                return Err(OpError::invalid_params(format!(
                    "the rule on '{}' needs at least one value",
                    column.name
                )));
            }
            Ok(format!("{{{}}}", values.join(", ")))
        };
        let none = || -> Result<(), OpError> {
            if values.is_empty() {
                Ok(())
            } else {
                Err(OpError::invalid_params(format!(
                    "the rule on '{}' takes no value",
                    column.name
                )))
            }
        };
        let compare = |op: &str| one().map(|v| format!("{reference} {op} {v}"));
        parts.push(match rule.operator {
            RuleOperator::Equals => compare("=")?,
            RuleOperator::NotEquals => compare("<>")?,
            RuleOperator::GreaterThan => compare(">")?,
            RuleOperator::GreaterThanOrEqual => compare(">=")?,
            RuleOperator::LessThan => compare("<")?,
            RuleOperator::LessThanOrEqual => compare("<=")?,
            RuleOperator::In => format!("{reference} IN {}", many()?),
            RuleOperator::NotIn => format!("NOT {reference} IN {}", many()?),
            RuleOperator::Contains => format!("CONTAINSSTRING({reference}, {})", one()?),
            RuleOperator::IsBlank => {
                none()?;
                format!("ISBLANK({reference})")
            }
            RuleOperator::IsNotBlank => {
                none()?;
                format!("NOT ISBLANK({reference})")
            }
        });
    }
    if parts.len() == 1 {
        return Ok(parts.remove(0));
    }
    let glue = match join {
        RuleJoin::And => " && ",
        RuleJoin::Or => " || ",
    };
    Ok(parts
        .iter()
        .map(|p| format!("({p})"))
        .collect::<Vec<_>>()
        .join(glue))
}

/// The filter a `filterExpression`/`rules` pair asks for: `Some(None)` to
/// clear it (an empty expression), `None` when neither is given.
fn requested_filter(
    model: &Model,
    table: &str,
    expression: Option<Option<String>>,
    rules: Option<&[FilterRuleParam]>,
    join: Option<RuleJoin>,
) -> Result<Option<Option<String>>, OpError> {
    match (expression, rules) {
        (Some(_), Some(_)) => Err(OpError::invalid_params(
            "give filterExpression or rules, not both",
        )),
        (Some(e), None) => Ok(Some(e.filter(|e| !e.trim().is_empty()))),
        (None, Some(rules)) => Ok(Some(Some(compile_rules(
            model,
            table,
            rules,
            join.unwrap_or_default(),
        )?))),
        (None, None) => Ok(None),
    }
}

/// Warns about a filter that does not parse.
fn check_filter(role: &str, table: &str, expression: &str, warnings: &mut Vec<String>) {
    if let Some(err) = dax_syntax_error(expression) {
        warnings.push(format!(
            "the filter of role '{role}' on '{table}' does not parse ({err}); \"View as\" with the role shows no rows until it is fixed"
        ));
    }
}

/// Runs `command` and reports the role `id` after it.
async fn commit(
    entry: &DocEntry,
    ctx: &Ctx,
    id: Option<ObjectId>,
    command: impl pbi_model::Command + 'static,
    warnings: Vec<String>,
) -> Result<RoleEditOut, OpError> {
    let session = entry.session();
    let viewing = session.view_as().is_some();
    let result = session.execute_document_command(command).await?;
    let edit = DocumentEditOut::committed(ctx, entry, &result);
    if result.changed && viewing {
        // Results computed under the previous filters are stale.
        entry.bump_generation();
    }
    let role = id.and_then(|id| {
        let document = session.document();
        document
            .model
            .as_ref()
            .and_then(|m| m.roles.iter().find(|r| r.id == id))
            .map(role_out)
    });
    Ok(RoleEditOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        warnings,
        role,
        view_as: ViewAsOut::of(session),
    })
}

// ---------------------------------------------------------------------------

/// `security.role.create`.
#[derive(Debug)]
pub struct SecurityRoleCreate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoleCreateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The role name, not used by another role (default `Untitled`,
    /// numbered when taken).
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// `read` (default, as Power BI Desktop), `readRefresh`, `refresh`,
    /// `administrator` or `none`.
    #[serde(default)]
    pub model_permission: Option<String>,
    /// Members as text (user or group names; usually assigned in the Power
    /// BI service).
    #[serde(default)]
    pub members: Vec<String>,
    /// Table filters, one per table.
    #[serde(default)]
    pub table_permissions: Vec<TablePermissionParam>,
}

impl Command for SecurityRoleCreate {
    type Params = RoleCreateParams;
    type Output = RoleEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "security.role.create",
            title: "Create a security role",
            summary: "Adds a row-level security role (Modeling → Manage roles → New) with its table filters (DAX or simple rules) and members as text.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                ("An empty role named Untitled", r#"{"docId": "d1"}"#),
                (
                    "A region role with a DAX filter",
                    r#"{"docId": "d1", "name": "Region East", "tablePermissions": [{"table": "Stores", "filterExpression": "Stores[Region] = \"East\""}]}"#,
                ),
                (
                    "A role built from rules",
                    r#"{"docId": "d1", "name": "Big stores", "members": ["ann@contoso.com"], "tablePermissions": [{"table": "Stores", "rules": [{"column": "Region", "operator": "in", "values": ["East", "West"]}]}]}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        check_members(&p.members)?;
        let mut warnings = Vec::new();
        let (command, created) = {
            let document = entry.session().document();
            let model = model_of(&document)?;
            let name = match p.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                Some(name) => name.to_owned(),
                None => (1..)
                    .map(|n| {
                        if n == 1 {
                            DEFAULT_ROLE.to_owned()
                        } else {
                            format!("{DEFAULT_ROLE} {n}")
                        }
                    })
                    .find(|n| model.role(n).is_none())
                    .unwrap_or_else(|| DEFAULT_ROLE.to_owned()),
            };
            let mut role = Role {
                name,
                description: p.description.filter(|d| !d.trim().is_empty()),
                model_permission: Some(model_permission(
                    p.model_permission.as_deref().unwrap_or("read"),
                )?),
                ..Role::default()
            };
            for tp in p.table_permissions {
                let table = model
                    .table(tp.table.trim())
                    .map(|t| t.name.clone())
                    .ok_or_else(|| OpError::not_found(format!("no table '{}'", tp.table)))?;
                let filter = requested_filter(
                    model,
                    &table,
                    tp.filter_expression.map(Some),
                    tp.rules.as_deref(),
                    tp.rule_join,
                )?
                .flatten();
                if let Some(f) = &filter {
                    check_filter(&role.name, &table, f, &mut warnings);
                }
                role.table_permissions.push(TablePermission {
                    table,
                    filter_expression: filter,
                    ..TablePermission::default()
                });
            }
            let shape = member_shape(model, &role);
            role.set_members(&p.members, shape);
            (
                CreateRole { role, index: None },
                CreateRole::created_id(&document),
            )
        };
        commit(&entry, ctx, Some(created), command, warnings).await
    }
}

// ---------------------------------------------------------------------------

/// `security.role.update`.
#[derive(Debug)]
pub struct SecurityRoleUpdate;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoleUpdateParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The role to change (its name, case-insensitive).
    pub role: String,
    /// A new name, not used by another role (rename).
    #[serde(default)]
    pub name: Option<String>,
    /// The description (`null` or empty clears it).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub description: Option<Option<String>>,
    /// `read`, `readRefresh`, `refresh`, `administrator` or `none`.
    #[serde(default)]
    pub model_permission: Option<String>,
    /// The members as text, replacing the list (`[]` removes them all);
    /// kept members keep their member type and identity provider.
    #[serde(default)]
    pub members: Option<Vec<String>>,
}

impl Command for SecurityRoleUpdate {
    type Params = RoleUpdateParams;
    type Output = RoleEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "security.role.update",
            title: "Change a security role",
            summary: "Renames a row-level security role or changes its description, model permission or members (as text) in one undo step; \"View as\" follows a rename.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Rename",
                    r#"{"docId": "d1", "role": "Untitled", "name": "Region East"}"#,
                ),
                (
                    "Members and description",
                    r#"{"docId": "d1", "role": "Region East", "description": "Eastern stores", "members": ["ann@contoso.com", "East managers"]}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let (command, id) = {
            let document = entry.session().document();
            let model = model_of(&document)?;
            let old = find_role(model, &p.role)?;
            let mut role = old.clone();
            if let Some(name) = p.name.as_deref().map(str::trim) {
                if name.is_empty() {
                    return Err(OpError::invalid_params("a role needs a name"));
                }
                role.name = name.to_owned();
            }
            if let Some(description) = p.description {
                role.description = description.filter(|d| !d.trim().is_empty());
            }
            if let Some(permission) = p.model_permission.as_deref() {
                role.model_permission = Some(model_permission(permission)?);
            }
            if let Some(members) = &p.members {
                check_members(members)?;
                let shape = member_shape(model, &role);
                role.set_members(members, shape);
            }
            let label = if role.name != old.name {
                format!("Rename role '{}' to '{}'", old.name, role.name)
            } else {
                format!("Edit role '{}'", old.name)
            };
            (SetRole { role, label }, old.id)
        };
        commit(&entry, ctx, Some(id), command, Vec::new()).await
    }
}

// ---------------------------------------------------------------------------

/// `security.role.delete`.
#[derive(Debug)]
pub struct SecurityRoleDelete;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoleDeleteParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The role to delete (its name, case-insensitive).
    pub role: String,
}

impl Command for SecurityRoleDelete {
    type Params = RoleDeleteParams;
    type Output = RoleEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "security.role.delete",
            title: "Delete a security role",
            summary: "Deletes a row-level security role with its table filters (undoable); it leaves an active \"View as\".",
            category: Category::Edit,
            mutates_document: true,
            examples: &[("Delete a role", r#"{"docId": "d1", "role": "Region East"}"#)],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let id = {
            let document = entry.session().document();
            find_role(model_of(&document)?, &p.role)?.id
        };
        commit(&entry, ctx, None, DeleteRole { role: id }, Vec::new()).await
    }
}

// ---------------------------------------------------------------------------

/// `security.role.setTablePermission`.
#[derive(Debug)]
pub struct SecurityRoleSetTablePermission;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTablePermissionParams {
    /// The document id from `doc.open` (`d1`, …).
    pub doc_id: String,
    /// The role (its name, case-insensitive).
    pub role: String,
    /// The filtered table.
    pub table: String,
    /// The DAX row filter (a row is visible when it is TRUE); `null` or
    /// empty clears the table's filter. Give this or `rules`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "Option<String>")]
    pub filter_expression: Option<Option<String>>,
    /// Simple rules compiled to the DAX filter, instead of
    /// `filterExpression`.
    #[serde(default)]
    pub rules: Option<Vec<FilterRuleParam>>,
    /// How `rules` combine (default `and`).
    #[serde(default)]
    pub rule_join: Option<RuleJoin>,
}

impl Command for SecurityRoleSetTablePermission {
    type Params = SetTablePermissionParams;
    type Output = RoleEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "security.role.setTablePermission",
            title: "Set a role's table filter",
            summary: "Sets or clears a role's DAX row filter on one table, given as DAX or as simple rules (column, operator, values) compiled to DAX; object-level security on the table is kept.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "A DAX filter",
                    r#"{"docId": "d1", "role": "Region East", "table": "Stores", "filterExpression": "Stores[Region] = \"East\""}"#,
                ),
                (
                    "Rules",
                    r#"{"docId": "d1", "role": "Region East", "table": "Stores", "rules": [{"column": "Region", "operator": "equals", "values": ["East"]}, {"column": "Store Name", "operator": "isNotBlank"}]}"#,
                ),
                (
                    "Clear the filter",
                    r#"{"docId": "d1", "role": "Region East", "table": "Stores", "filterExpression": null}"#,
                ),
            ],
            since: SINCE_0_7_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        let entry = doc(ws, &p.doc_id)?;
        resolve::require_model(&entry)?;
        let mut warnings = Vec::new();
        let (command, id) = {
            let document = entry.session().document();
            let model = model_of(&document)?;
            let old = find_role(model, &p.role)?;
            let existing = old
                .table_permissions
                .iter()
                .position(|tp| names_eq(&tp.table, p.table.trim()));
            let table = match existing.and_then(|i| old.table_permissions.get(i)) {
                Some(tp) => tp.table.clone(),
                None => model
                    .table(p.table.trim())
                    .map(|t| t.name.clone())
                    .ok_or_else(|| OpError::not_found(format!("no table '{}'", p.table)))?,
            };
            let filter = requested_filter(
                model,
                &table,
                p.filter_expression,
                p.rules.as_deref(),
                p.rule_join,
            )?
            .ok_or_else(|| {
                OpError::invalid_params("give filterExpression (null clears it) or rules")
            })?;
            if let Some(f) = &filter {
                check_filter(&old.name, &table, f, &mut warnings);
            }
            let mut role = old.clone();
            match (existing, filter) {
                (Some(i), filter) => {
                    let keep = role.table_permissions.get(i).is_some_and(|tp| {
                        filter.is_some() || !tp.extra.is_empty() || !tp.annotations.is_empty()
                    });
                    if keep {
                        if let Some(tp) = role.table_permissions.get_mut(i) {
                            tp.filter_expression = filter;
                        }
                    } else {
                        role.table_permissions.remove(i);
                    }
                }
                (None, Some(filter)) => role.table_permissions.push(TablePermission {
                    table: table.clone(),
                    filter_expression: Some(filter),
                    ..TablePermission::default()
                }),
                (None, None) => {}
            }
            let label = format!("Edit filter of role '{}' on '{}'", old.name, table);
            (SetRole { role, label }, old.id)
        };
        commit(&entry, ctx, Some(id), command, warnings).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(column: &str, operator: RuleOperator, values: serde_json::Value) -> FilterRuleParam {
        FilterRuleParam {
            column: column.into(),
            operator,
            values: serde_json::from_value(values).unwrap_or_default(),
        }
    }

    fn model() -> Model {
        let mut table = pbi_model::Table::new("Stores");
        table.columns = vec![
            pbi_model::Column::data("Region", pbi_model::DataType::String),
            pbi_model::Column::data("Size", pbi_model::DataType::Int64),
        ];
        Model {
            tables: vec![table],
            ..Model::default()
        }
    }

    #[test]
    fn rules_compile_to_dax() {
        let m = model();
        let one = |r| compile_rules(&m, "stores", &[r], RuleJoin::And);
        assert_eq!(
            one(rule(
                "region",
                RuleOperator::Equals,
                serde_json::json!(["We\"st"])
            ))
            .unwrap(),
            "Stores[Region] = \"We\"\"st\""
        );
        assert_eq!(
            one(rule(
                "Region",
                RuleOperator::NotIn,
                serde_json::json!(["A", "B"])
            ))
            .unwrap(),
            "NOT Stores[Region] IN {\"A\", \"B\"}"
        );
        assert_eq!(
            one(rule(
                "Size",
                RuleOperator::GreaterThanOrEqual,
                serde_json::json!([10])
            ))
            .unwrap(),
            "Stores[Size] >= 10"
        );
        assert_eq!(
            one(rule("Region", RuleOperator::IsBlank, serde_json::json!([]))).unwrap(),
            "ISBLANK(Stores[Region])"
        );
        assert_eq!(
            compile_rules(
                &m,
                "Stores",
                &[
                    rule("Region", RuleOperator::Contains, serde_json::json!(["st"])),
                    rule("Size", RuleOperator::LessThan, serde_json::json!([3.5])),
                ],
                RuleJoin::Or
            )
            .unwrap(),
            "(CONTAINSSTRING(Stores[Region], \"st\")) || (Stores[Size] < 3.5)"
        );
        assert!(one(rule("Nope", RuleOperator::Equals, serde_json::json!(["x"]))).is_err());
        assert!(one(rule("Region", RuleOperator::Equals, serde_json::json!([]))).is_err());
        assert!(
            one(rule(
                "Region",
                RuleOperator::IsBlank,
                serde_json::json!(["x"])
            ))
            .is_err()
        );
        assert!(
            one(rule(
                "Region",
                RuleOperator::Equals,
                serde_json::json!([null])
            ))
            .is_err()
        );
    }
}
