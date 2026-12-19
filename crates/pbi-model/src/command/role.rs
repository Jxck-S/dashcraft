//! Security role edits (Power BI Desktop: Modeling → Manage roles): create,
//! change (name, description, permission, members, table filters) and
//! delete a role. Object-level security (table and column
//! `metadataPermission`) stays in the table permissions' `extra` bags, read
//! and edited through [`TablePermission`]'s accessors; unknown properties are
//! carried along unchanged.

use std::collections::HashSet;

use super::rename::validate_name;
use super::{Applied, ChangeEvent, Command, CommandError, expect_kind, model, model_mut};
use crate::document::{Document, ObjectKind, ObjectPath};
use crate::ids::ObjectId;
use crate::names::names_eq;
use crate::semantic::{Model, Role, TablePermission};

/// Checks `role` against `model`, where `id` is the role it replaces
/// (unassigned for a new one) and `previous` its current value: a valid
/// name no other role uses, and table permissions on distinct tables, a new
/// or changed one on a table of the model whose column permissions name
/// columns of that table.
fn check_role(
    model: &Model,
    id: ObjectId,
    role: &Role,
    previous: Option<&Role>,
) -> Result<(), CommandError> {
    if previous.is_none_or(|p| p.name != role.name) {
        validate_name(&role.name)?;
        if let Some(other) = model
            .roles
            .iter()
            .find(|r| r.id != id && names_eq(&r.name, &role.name))
        {
            return Err(CommandError::NameConflict {
                name: role.name.clone(),
                existing: format!("role '{}'", other.name),
            });
        }
    }
    for (i, permission) in role.table_permissions.iter().enumerate() {
        if role
            .table_permissions
            .iter()
            .take(i)
            .any(|p| names_eq(&p.table, &permission.table))
        {
            return Err(CommandError::Rejected(format!(
                "role '{}' has two permissions on table '{}'",
                role.name, permission.table
            )));
        }
        let unchanged = previous.is_some_and(|p| p.table_permissions.contains(permission));
        if !unchanged && model.table(&permission.table).is_none() {
            return Err(CommandError::Rejected(format!(
                "role '{}': the model has no table '{}'",
                role.name, permission.table
            )));
        }
        if !unchanged && let Some(table) = model.table(&permission.table) {
            // Entries already there stay as they are (a column renamed or
            // removed outside the model keeps its entry until cleared).
            let before: Vec<_> = previous
                .and_then(|p| {
                    p.table_permissions
                        .iter()
                        .find(|x| names_eq(&x.table, &permission.table))
                })
                .map(TablePermission::column_permissions)
                .unwrap_or_default();
            for column in permission.column_permissions() {
                if table.column(&column.column).is_none() && !before.contains(&column) {
                    return Err(CommandError::Rejected(format!(
                        "role '{}': table '{}' has no column '{}'",
                        role.name, table.name, column.column
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Gives the unassigned IDs of `role` and its table permissions fresh ones;
/// an assigned ID must not be used by any object other than `replacing`
/// (the role being replaced) or its table permissions.
fn assign_ids(
    doc: &mut Document,
    role: &mut Role,
    replacing: Option<&Role>,
) -> Result<(), CommandError> {
    let own: HashSet<ObjectId> = replacing
        .map(|r| {
            std::iter::once(r.id)
                .chain(r.table_permissions.iter().map(|p| p.id))
                .collect()
        })
        .unwrap_or_default();
    let mut seen = HashSet::new();
    let ids = std::iter::once(role.id).chain(role.table_permissions.iter().map(|p| p.id));
    for id in ids.filter(|id| id.is_assigned()) {
        if !seen.insert(id) || (!own.contains(&id) && doc.locate(id).is_some()) {
            return Err(CommandError::Rejected(format!(
                "role '{}': ID {id} is in use",
                role.name
            )));
        }
    }
    if !role.id.is_assigned() {
        role.id = doc.ids.next_id();
    }
    for permission in &mut role.table_permissions {
        if !permission.id.is_assigned() {
            permission.id = doc.ids.next_id();
        }
    }
    for id in std::iter::once(role.id).chain(role.table_permissions.iter().map(|p| p.id)) {
        doc.ids.reserve_through(id);
    }
    Ok(())
}

/// Adds a security role. The role and its table permissions get fresh IDs
/// (unless assigned and unused, as on redo). The name must be valid and
/// unused by another role; each table permission must name a table of the
/// model, once.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateRole {
    pub role: Role,
    /// Position among the model's roles; `None` (or past the end) appends.
    pub index: Option<usize>,
}

impl CreateRole {
    /// The ID the role gets when this command is applied to `doc` now (with
    /// an unassigned role ID).
    pub fn created_id(doc: &Document) -> ObjectId {
        doc.ids.peek()
    }
}

impl Command for CreateRole {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        check_role(model(doc)?, ObjectId::UNASSIGNED, &self.role, None)?;
        let mut role = self.role.clone();
        assign_ids(doc, &mut role, None)?;
        let id = role.id;
        let roles = &mut model_mut(doc)?.roles;
        let index = self.index.map_or(roles.len(), |i| i.min(roles.len()));
        roles.insert(index, role);
        Ok(Applied::new(
            DeleteRole { role: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("New role '{}'", self.role.name)
    }
}

/// Removes a security role with its table permissions; undo puts it back
/// where it was, IDs included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteRole {
    pub role: ObjectId,
}

impl Command for DeleteRole {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Role { role: r } = expect_kind(doc, self.role, ObjectKind::Role)? else {
            return Err(CommandError::NotFound(self.role));
        };
        let roles = &mut model_mut(doc)?.roles;
        if r >= roles.len() {
            return Err(CommandError::NotFound(self.role));
        }
        let role = roles.remove(r);
        Ok(Applied::new(
            RestoreRole { role, index: r },
            vec![ChangeEvent::ObjectRemoved { id: self.role }],
        ))
    }

    fn label(&self) -> String {
        "Delete role".to_owned()
    }
}

/// Inverse of [`DeleteRole`]: puts the role back as it was, IDs included,
/// without re-validating it.
#[derive(Debug, Clone, PartialEq)]
struct RestoreRole {
    role: Role,
    index: usize,
}

impl Command for RestoreRole {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let mut role = self.role.clone();
        if !role.id.is_assigned() {
            return Err(CommandError::Rejected(format!(
                "cannot restore role '{}' without its ID",
                role.name
            )));
        }
        assign_ids(doc, &mut role, None)?;
        let id = role.id;
        let roles = &mut model_mut(doc)?.roles;
        roles.insert(self.index.min(roles.len()), role);
        Ok(Applied::new(
            DeleteRole { role: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Restore role '{}'", self.role.name)
    }
}

/// Replaces a security role (same ID) as one exactly reversible step: its
/// name, description, model permission, members, annotations, unknown
/// properties and table permissions. A table permission with an unassigned
/// ID is new and gets a fresh ID; one left out is removed. A changed name
/// must be valid and unused by another role; a new or changed table
/// permission must name a table of the model, each table once.
#[derive(Debug, Clone, PartialEq)]
pub struct SetRole {
    pub role: Role,
    /// Undo-menu label, e.g. `Rename role`.
    pub label: String,
}

impl Command for SetRole {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let id = self.role.id;
        let ObjectPath::Role { role: r } = expect_kind(doc, id, ObjectKind::Role)? else {
            return Err(CommandError::NotFound(id));
        };
        let old = model(doc)?
            .roles
            .get(r)
            .cloned()
            .ok_or(CommandError::NotFound(id))?;
        check_role(model(doc)?, id, &self.role, Some(&old))?;
        swap_role(doc, r, old, self.role.clone(), &self.label)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Inverse of [`SetRole`]: puts a role value back without re-validating it.
#[derive(Debug, Clone, PartialEq)]
struct SwapRole {
    role: Role,
    label: String,
}

impl Command for SwapRole {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let id = self.role.id;
        let ObjectPath::Role { role: r } = expect_kind(doc, id, ObjectKind::Role)? else {
            return Err(CommandError::NotFound(id));
        };
        let old = model(doc)?
            .roles
            .get(r)
            .cloned()
            .ok_or(CommandError::NotFound(id))?;
        swap_role(doc, r, old, self.role.clone(), &self.label)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Replaces role `r` (currently `old`) with `role`; the inverse swaps `old`
/// back.
fn swap_role(
    doc: &mut Document,
    r: usize,
    old: Role,
    mut role: Role,
    label: &str,
) -> Result<Applied, CommandError> {
    let id = old.id;
    assign_ids(doc, &mut role, Some(&old))?;
    let mut events = Vec::new();
    if old.name != role.name {
        events.push(ChangeEvent::ObjectRenamed {
            id,
            old: old.name.clone(),
            new: role.name.clone(),
        });
    } else if old != role {
        events.push(ChangeEvent::ObjectChanged { id });
    }
    permission_events(&old.table_permissions, &role.table_permissions, &mut events);
    let slot = model_mut(doc)?
        .roles
        .get_mut(r)
        .ok_or(CommandError::NotFound(id))?;
    *slot = role;
    Ok(Applied::new(
        SwapRole {
            role: old,
            label: label.to_owned(),
        },
        events,
    ))
}

fn permission_events(
    old: &[TablePermission],
    new: &[TablePermission],
    events: &mut Vec<ChangeEvent>,
) {
    for n in new {
        match old.iter().find(|o| o.id == n.id) {
            Some(o) if o != n => events.push(ChangeEvent::ObjectChanged { id: n.id }),
            Some(_) => {}
            None => events.push(ChangeEvent::ObjectAdded { id: n.id }),
        }
    }
    for o in old {
        if !new.iter().any(|n| n.id == o.id) {
            events.push(ChangeEvent::ObjectRemoved { id: o.id });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::History;
    use crate::props::PropValue;
    use crate::test_support::sample_document;

    fn role_id(doc: &Document, name: &str) -> ObjectId {
        doc.model
            .as_ref()
            .and_then(|m| m.roles.iter().find(|r| r.name == name))
            .map(|r| r.id)
            .unwrap_or_default()
    }

    fn new_role(name: &str, table: &str, filter: &str) -> Role {
        Role {
            name: name.into(),
            model_permission: Some("read".into()),
            table_permissions: vec![TablePermission {
                table: table.into(),
                filter_expression: Some(filter.into()),
                ..TablePermission::default()
            }],
            ..Role::default()
        }
    }

    #[test]
    fn create_role_assigns_ids_and_undoes_exactly() {
        let mut doc = sample_document();
        let before = doc.clone();
        let mut history = History::new();
        let expected = CreateRole::created_id(&doc);
        history
            .execute(
                &mut doc,
                CreateRole {
                    role: new_role("East", "Stores", "[Region] = \"East\""),
                    index: Some(0),
                },
            )
            .unwrap();
        let model = doc.model.as_ref().unwrap();
        assert_eq!(model.roles[0].name, "East");
        assert_eq!(model.roles[0].id, expected);
        assert!(model.roles[0].table_permissions[0].id.is_assigned());
        assert_ne!(model.roles[0].table_permissions[0].id, expected);
        let after = doc.clone();
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(&mut doc).unwrap();
        assert_eq!(doc.model, after.model);
    }

    #[test]
    fn create_role_rejects_bad_names_and_tables() {
        let mut doc = sample_document();
        let before = doc.clone();
        let duplicate = CreateRole {
            role: new_role("region west", "Stores", "TRUE()"),
            index: None,
        };
        assert!(matches!(
            duplicate.apply(&mut doc),
            Err(CommandError::NameConflict { .. })
        ));
        let invalid = CreateRole {
            role: new_role("", "Stores", "TRUE()"),
            index: None,
        };
        assert!(matches!(
            invalid.apply(&mut doc),
            Err(CommandError::InvalidName(_))
        ));
        let missing = CreateRole {
            role: new_role("East", "Nope", "TRUE()"),
            index: None,
        };
        assert!(matches!(
            missing.apply(&mut doc),
            Err(CommandError::Rejected(_))
        ));
        let mut twice = new_role("East", "Stores", "TRUE()");
        twice
            .table_permissions
            .push(twice.table_permissions[0].clone());
        assert!(matches!(
            CreateRole {
                role: twice,
                index: None
            }
            .apply(&mut doc),
            Err(CommandError::Rejected(_))
        ));
        assert_eq!(doc, before);
    }

    #[test]
    fn delete_role_restores_in_place() {
        let mut doc = sample_document();
        let mut history = History::new();
        history
            .execute(
                &mut doc,
                CreateRole {
                    role: new_role("East", "Stores", "[Region] = \"East\""),
                    index: None,
                },
            )
            .unwrap();
        let before = doc.clone();
        let id = role_id(&doc, "Region West");
        history.execute(&mut doc, DeleteRole { role: id }).unwrap();
        let model = doc.model.as_ref().unwrap();
        assert_eq!(model.roles.len(), 1);
        assert_eq!(model.roles[0].name, "East");
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
    }

    #[test]
    fn set_role_renames_edits_permissions_and_keeps_extra() {
        let mut doc = sample_document();
        let id = role_id(&doc, "Region West");
        if let Some(role) = doc.model.as_mut().and_then(|m| m.roles.first_mut()) {
            role.table_permissions[0]
                .extra
                .insert("columnPermission".into(), PropValue::Bool(true));
        }
        let before = doc.clone();
        let mut role = before.model.as_ref().unwrap().roles[0].clone();
        role.name = "West Region".into();
        role.table_permissions[0].filter_expression = Some("[Region] = \"North\"".into());
        role.table_permissions.push(TablePermission {
            table: "Orders".into(),
            filter_expression: Some("TRUE()".into()),
            ..TablePermission::default()
        });
        let mut history = History::new();
        let result = history
            .execute(
                &mut doc,
                SetRole {
                    role,
                    label: "Edit role".into(),
                },
            )
            .unwrap();
        assert!(result.iter().any(|e| matches!(
            e,
            ChangeEvent::ObjectRenamed { id: i, .. } if i == &id
        )));
        let edited = &doc.model.as_ref().unwrap().roles[0];
        assert_eq!(edited.name, "West Region");
        assert!(edited.table_permissions[1].id.is_assigned());
        assert!(
            edited.table_permissions[0]
                .extra
                .contains_key("columnPermission")
        );
        let after = doc.clone();
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(&mut doc).unwrap();
        assert_eq!(doc.model, after.model);
    }

    #[test]
    fn set_role_edits_object_security_and_checks_columns() {
        let mut doc = sample_document();
        let before = doc.clone();
        let mut role = before.model.as_ref().unwrap().roles[0].clone();
        role.table_permissions[0].set_column_permission(
            "store name",
            crate::semantic::MetadataPermission::None,
            crate::semantic::MemberShape::Tmdl,
        );
        let mut orders = TablePermission {
            table: "Orders".into(),
            ..TablePermission::default()
        };
        orders.set_metadata_permission(
            crate::semantic::MetadataPermission::None,
            crate::semantic::MemberShape::Tmdl,
        );
        role.table_permissions.push(orders);
        let mut history = History::new();
        history
            .execute(
                &mut doc,
                SetRole {
                    role: role.clone(),
                    label: "Edit object security".into(),
                },
            )
            .unwrap();
        let edited = &doc.model.as_ref().unwrap().roles[0];
        assert_eq!(edited.table_permissions[0].hidden_columns(), ["store name"]);
        assert!(edited.table_permissions[1].hides_table());
        let after = doc.clone();
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(&mut doc).unwrap();
        assert_eq!(doc.model, after.model);

        let mut bad = role;
        bad.table_permissions[0].set_column_permission(
            "Nope",
            crate::semantic::MetadataPermission::None,
            crate::semantic::MemberShape::Tmdl,
        );
        let err = SetRole {
            role: bad,
            label: "Edit object security".into(),
        }
        .apply(&mut doc);
        assert!(
            matches!(&err, Err(CommandError::Rejected(m)) if m.contains("no column 'Nope'")),
            "{err:?}"
        );
        assert_eq!(doc.model, after.model);
    }

    #[test]
    fn set_role_rejects_a_taken_name_and_keeps_the_document() {
        let mut doc = sample_document();
        CreateRole {
            role: new_role("East", "Stores", "TRUE()"),
            index: None,
        }
        .apply(&mut doc)
        .unwrap();
        let before = doc.clone();
        let mut role = before.model.as_ref().unwrap().roles[1].clone();
        role.name = "REGION WEST".into();
        let err = SetRole {
            role,
            label: "Rename role".into(),
        }
        .apply(&mut doc);
        assert!(matches!(err, Err(CommandError::NameConflict { .. })));
        assert_eq!(doc, before);
    }

    #[test]
    fn members_round_trip_in_both_shapes() {
        let mut role = Role::default();
        role.extra.insert(
            "member".into(),
            PropValue::Object(Box::new(crate::props::RawObject {
                name: Some("ann@contoso.com".into()),
                properties: [("memberType".to_owned(), PropValue::Text("user".into()))]
                    .into_iter()
                    .collect(),
                ..Default::default()
            })),
        );
        assert_eq!(role.members(), ["ann@contoso.com"]);
        role.set_members(
            &[
                "ANN@contoso.com".into(),
                "dan@contoso.com".into(),
                " ".into(),
            ],
            crate::semantic::MemberShape::Tmsl,
        );
        assert_eq!(role.members(), ["ann@contoso.com", "dan@contoso.com"]);
        let PropValue::List(items) = &role.extra["member"] else {
            panic!("expected a list");
        };
        let PropValue::Object(first) = &items[0] else {
            panic!("expected an object");
        };
        assert!(first.properties.contains_key("memberType"));
        role.set_members(&[], crate::semantic::MemberShape::Tmdl);
        assert!(role.extra.is_empty());

        role.set_members(
            &["x@contoso.com".into()],
            crate::semantic::MemberShape::Tmsl,
        );
        assert_eq!(
            role.extra["members"],
            PropValue::Json(serde_json::json!([{ "memberName": "x@contoso.com" }]))
        );
        assert_eq!(role.members(), ["x@contoso.com"]);
    }

    #[test]
    fn members_convert_between_shapes() {
        let mut role = Role::default();
        role.extra
            .insert("modelPermission2".into(), PropValue::Bool(true));
        role.extra.insert(
            "members".into(),
            PropValue::Json(serde_json::json!([
                {"memberName": "ann@contoso.com", "identityProvider": "AzureAD"},
                {"memberName": "Team", "memberType": "group"}
            ])),
        );
        let tmsl = role.clone();
        role.convert_members(crate::semantic::MemberShape::Tmdl);
        assert_eq!(
            role.member_shape(),
            Some(crate::semantic::MemberShape::Tmdl)
        );
        assert_eq!(role.extra.get_index_of("member"), Some(1));
        let PropValue::List(items) = &role.extra["member"] else {
            panic!("expected a list");
        };
        let PropValue::Object(first) = &items[0] else {
            panic!("expected an object");
        };
        assert_eq!(first.name.as_deref(), Some("ann@contoso.com"));
        assert_eq!(
            first.properties["identityProvider"],
            PropValue::Text("AzureAD".into())
        );
        role.convert_members(crate::semantic::MemberShape::Tmsl);
        assert_eq!(role, tmsl);

        // TMDL members written as JSON objects (`{"name": …}`) are read and
        // normalized by the next edit.
        let mut mangled = Role::default();
        mangled.extra.insert(
            "member".into(),
            PropValue::Json(serde_json::json!([{"name": "a", "memberType": "user"}])),
        );
        assert_eq!(mangled.members(), ["a"]);
        mangled.set_members(
            &["a".into(), "b".into()],
            crate::semantic::MemberShape::Tmsl,
        );
        assert_eq!(mangled.members(), ["a", "b"]);
        assert_eq!(
            mangled.member_shape(),
            Some(crate::semantic::MemberShape::Tmdl)
        );
    }
}
