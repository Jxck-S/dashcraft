//! Perspective edits (a DashCraft addition: Power BI Desktop has no
//! perspective editor): create, change (name, description, membership) and
//! delete a perspective. Membership stays in the perspective's `extra` bag,
//! read and edited through [`Perspective`]'s accessors; unknown properties
//! are carried along unchanged. Perspectives are not security.

use super::rename::validate_name;
use super::{Applied, ChangeEvent, Command, CommandError, expect_kind, model, model_mut};
use super::{CommandGroup, ReplaceObjects, Snapshot};
use crate::document::{Document, ObjectKind, ObjectPath};
use crate::ids::ObjectId;
use crate::names::names_eq;
use crate::semantic::{Model, Perspective, PerspectiveMember};

/// Checks `perspective` against `model`, where `id` is the perspective it
/// replaces (unassigned for a new one) and `previous` its current value: a
/// valid name no other perspective uses, each table once, and every table
/// and member that is new or changed naming an object of the model (entries
/// already there stay as they are).
fn check_perspective(
    model: &Model,
    id: ObjectId,
    perspective: &Perspective,
    previous: Option<&Perspective>,
) -> Result<(), CommandError> {
    if previous.is_none_or(|p| p.name != perspective.name) {
        validate_name(&perspective.name)?;
        if let Some(other) = model
            .perspectives
            .iter()
            .find(|p| p.id != id && names_eq(&p.name, &perspective.name))
        {
            return Err(CommandError::NameConflict {
                name: perspective.name.clone(),
                existing: format!("perspective '{}'", other.name),
            });
        }
    }
    let before = previous.map(Perspective::tables).unwrap_or_default();
    let tables = perspective.tables();
    for (i, entry) in tables.iter().enumerate() {
        if tables
            .iter()
            .take(i)
            .any(|t| names_eq(&t.table, &entry.table))
        {
            return Err(CommandError::Rejected(format!(
                "perspective '{}' lists table '{}' twice",
                perspective.name, entry.table
            )));
        }
        let prior = before.iter().find(|t| t.table == entry.table);
        if prior == Some(entry) {
            continue;
        }
        let Some(table) = model.table(&entry.table) else {
            if prior.is_some() {
                continue;
            }
            return Err(CommandError::Rejected(format!(
                "perspective '{}': the model has no table '{}'",
                perspective.name, entry.table
            )));
        };
        for kind in PerspectiveMember::ALL {
            for name in entry.members(kind) {
                let known = prior.is_some_and(|p| p.members(kind).contains(name));
                let exists = match kind {
                    PerspectiveMember::Column => table.column(name).is_some(),
                    PerspectiveMember::Measure => table.measure(name).is_some(),
                    PerspectiveMember::Hierarchy => table.hierarchy(name).is_some(),
                };
                if !known && !exists {
                    return Err(CommandError::Rejected(format!(
                        "perspective '{}': table '{}' has no {} '{}'",
                        perspective.name,
                        table.name,
                        kind.label(),
                        name
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Snapshots of the perspectives dit changes (it returns whether it
/// did), for a [super::ReplaceObjects] that keeps their name-matched
/// members in step with a rename or delete.
pub(super) fn perspective_snapshots(
    model: &Model,
    mut edit: impl FnMut(&mut Perspective) -> bool,
) -> Vec<Snapshot> {
    model
        .perspectives
        .iter()
        .filter_map(|p| {
            let mut p = p.clone();
            edit(&mut p).then_some(Snapshot::Perspective(p))
        })
        .collect()
}

/// Follows pplied (a delete just applied) with items (the
/// perspectives' snapshots without the deleted objects) as one step; on
/// failure pplied is undone.
pub(super) fn and_replace(
    doc: &mut Document,
    label: String,
    applied: Applied,
    items: Vec<Snapshot>,
) -> Result<Applied, CommandError> {
    if items.is_empty() {
        return Ok(applied);
    }
    match (ReplaceObjects {
        label: label.clone(),
        items,
    })
    .apply(doc)
    {
        Ok(replaced) => {
            let mut events = applied.events;
            events.extend(replaced.events);
            Ok(Applied {
                inverse: Box::new(CommandGroup {
                    label,
                    commands: vec![replaced.inverse, applied.inverse],
                }),
                events,
            })
        }
        Err(err) => {
            // Undoing a delete just applied cannot fail; nothing better to
            // do if it does.
            let _ = applied.inverse.apply(doc);
            Err(err)
        }
    }
}

/// Gives an unassigned perspective ID a fresh one; an assigned ID must not
/// be used by any object other than `replacing`.
fn assign_id(
    doc: &mut Document,
    perspective: &mut Perspective,
    replacing: Option<ObjectId>,
) -> Result<(), CommandError> {
    if perspective.id.is_assigned() {
        if Some(perspective.id) != replacing && doc.locate(perspective.id).is_some() {
            return Err(CommandError::Rejected(format!(
                "perspective '{}': ID {} is in use",
                perspective.name, perspective.id
            )));
        }
    } else {
        perspective.id = doc.ids.next_id();
    }
    doc.ids.reserve_through(perspective.id);
    Ok(())
}

/// Adds a perspective. It gets a fresh ID (unless assigned and unused, as
/// on redo). The name must be valid and unused by another perspective; its
/// tables and members must be objects of the model.
#[derive(Debug, Clone, PartialEq)]
pub struct CreatePerspective {
    pub perspective: Perspective,
    /// Position among the model's perspectives; `None` (or past the end)
    /// appends.
    pub index: Option<usize>,
}

impl CreatePerspective {
    /// The ID the perspective gets when this command is applied to `doc`
    /// now (with an unassigned ID).
    pub fn created_id(doc: &Document) -> ObjectId {
        doc.ids.peek()
    }
}

impl Command for CreatePerspective {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        check_perspective(model(doc)?, ObjectId::UNASSIGNED, &self.perspective, None)?;
        let mut perspective = self.perspective.clone();
        assign_id(doc, &mut perspective, None)?;
        let id = perspective.id;
        let perspectives = &mut model_mut(doc)?.perspectives;
        let index = self
            .index
            .map_or(perspectives.len(), |i| i.min(perspectives.len()));
        perspectives.insert(index, perspective);
        Ok(Applied::new(
            DeletePerspective { perspective: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("New perspective '{}'", self.perspective.name)
    }
}

/// Removes a perspective; undo puts it back where it was, ID included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletePerspective {
    pub perspective: ObjectId,
}

impl Command for DeletePerspective {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Perspective { perspective: p } =
            expect_kind(doc, self.perspective, ObjectKind::Perspective)?
        else {
            return Err(CommandError::NotFound(self.perspective));
        };
        let perspectives = &mut model_mut(doc)?.perspectives;
        if p >= perspectives.len() {
            return Err(CommandError::NotFound(self.perspective));
        }
        let perspective = perspectives.remove(p);
        Ok(Applied::new(
            RestorePerspective {
                perspective,
                index: p,
            },
            vec![ChangeEvent::ObjectRemoved {
                id: self.perspective,
            }],
        ))
    }

    fn label(&self) -> String {
        "Delete perspective".to_owned()
    }
}

/// Inverse of [`DeletePerspective`]: puts the perspective back as it was,
/// ID included, without re-validating it.
#[derive(Debug, Clone, PartialEq)]
struct RestorePerspective {
    perspective: Perspective,
    index: usize,
}

impl Command for RestorePerspective {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let mut perspective = self.perspective.clone();
        if !perspective.id.is_assigned() {
            return Err(CommandError::Rejected(format!(
                "cannot restore perspective '{}' without its ID",
                perspective.name
            )));
        }
        assign_id(doc, &mut perspective, None)?;
        let id = perspective.id;
        let perspectives = &mut model_mut(doc)?.perspectives;
        perspectives.insert(self.index.min(perspectives.len()), perspective);
        Ok(Applied::new(
            DeletePerspective { perspective: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Restore perspective '{}'", self.perspective.name)
    }
}

/// Replaces a perspective (same ID) as one exactly reversible step: its
/// name, description, annotations, membership and unknown properties. A
/// changed name must be valid and unused by another perspective; new or
/// changed tables and members must be objects of the model.
#[derive(Debug, Clone, PartialEq)]
pub struct SetPerspective {
    pub perspective: Perspective,
    /// Undo-menu label, e.g. `Rename perspective`.
    pub label: String,
}

impl Command for SetPerspective {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let (p, old) = current(doc, self.perspective.id)?;
        check_perspective(model(doc)?, old.id, &self.perspective, Some(&old))?;
        swap_perspective(doc, p, old, self.perspective.clone(), &self.label)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Inverse of [`SetPerspective`]: puts a perspective value back without
/// re-validating it.
#[derive(Debug, Clone, PartialEq)]
struct SwapPerspective {
    perspective: Perspective,
    label: String,
}

impl Command for SwapPerspective {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let (p, old) = current(doc, self.perspective.id)?;
        swap_perspective(doc, p, old, self.perspective.clone(), &self.label)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// The index and value of perspective `id`.
fn current(doc: &Document, id: ObjectId) -> Result<(usize, Perspective), CommandError> {
    let ObjectPath::Perspective { perspective: p } = expect_kind(doc, id, ObjectKind::Perspective)?
    else {
        return Err(CommandError::NotFound(id));
    };
    let old = model(doc)?
        .perspectives
        .get(p)
        .cloned()
        .ok_or(CommandError::NotFound(id))?;
    Ok((p, old))
}

/// Replaces perspective `p` (currently `old`) with `perspective`; the
/// inverse swaps `old` back.
fn swap_perspective(
    doc: &mut Document,
    p: usize,
    old: Perspective,
    mut perspective: Perspective,
    label: &str,
) -> Result<Applied, CommandError> {
    let id = old.id;
    assign_id(doc, &mut perspective, Some(id))?;
    let mut events = Vec::new();
    if old.name != perspective.name {
        events.push(ChangeEvent::ObjectRenamed {
            id,
            old: old.name.clone(),
            new: perspective.name.clone(),
        });
    } else if old != perspective {
        events.push(ChangeEvent::ObjectChanged { id });
    }
    let slot = model_mut(doc)?
        .perspectives
        .get_mut(p)
        .ok_or(CommandError::NotFound(id))?;
    *slot = perspective;
    Ok(Applied::new(
        SwapPerspective {
            perspective: old,
            label: label.to_owned(),
        },
        events,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::History;
    use crate::semantic::{MemberShape, PerspectiveTable};
    use crate::test_support::sample_document;

    fn new_perspective(name: &str) -> Perspective {
        let mut p = Perspective {
            name: name.into(),
            ..Perspective::default()
        };
        p.set_tables(
            &[PerspectiveTable {
                table: "Stores".into(),
                columns: vec!["Region".into()],
                measures: vec!["Store Count".into()],
                hierarchies: vec!["Geography".into()],
                ..PerspectiveTable::default()
            }],
            MemberShape::Tmdl,
        );
        p
    }

    fn perspectives(doc: &Document) -> &[Perspective] {
        &doc.model.as_ref().unwrap().perspectives
    }

    #[test]
    fn create_set_delete_undo_exactly() {
        let mut doc = sample_document();
        let before = doc.clone();
        let mut history = History::new();
        let expected = CreatePerspective::created_id(&doc);
        history
            .execute(
                &mut doc,
                CreatePerspective {
                    perspective: new_perspective("Sales"),
                    index: None,
                },
            )
            .unwrap();
        assert_eq!(perspectives(&doc)[0].id, expected);
        assert_eq!(
            doc.locate(expected),
            Some(ObjectPath::Perspective { perspective: 0 })
        );
        let created = doc.clone();

        let mut changed = perspectives(&doc)[0].clone();
        changed.name = "Sales view".into();
        changed.description = Some("Store figures.".into());
        changed.set_tables(
            &[PerspectiveTable {
                table: "Orders".into(),
                include_all: true,
                ..PerspectiveTable::default()
            }],
            MemberShape::Tmdl,
        );
        let events = history
            .execute(
                &mut doc,
                SetPerspective {
                    perspective: changed,
                    label: "Edit perspective".into(),
                },
            )
            .unwrap();
        assert!(events.iter().any(|e| matches!(
            e,
            ChangeEvent::ObjectRenamed { new, .. } if new == "Sales view"
        )));
        assert_eq!(perspectives(&doc)[0].tables()[0].table, "Orders");
        let set = doc.clone();

        history
            .execute(
                &mut doc,
                DeletePerspective {
                    perspective: expected,
                },
            )
            .unwrap();
        assert!(perspectives(&doc).is_empty());

        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, set.model);
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, created.model);
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(&mut doc).unwrap();
        history.redo(&mut doc).unwrap();
        history.redo(&mut doc).unwrap();
        assert!(perspectives(&doc).is_empty());
    }

    #[test]
    fn rejects_bad_names_tables_and_members() {
        let mut doc = sample_document();
        CreatePerspective {
            perspective: new_perspective("Sales"),
            index: None,
        }
        .apply(&mut doc)
        .unwrap();
        let before = doc.clone();
        let duplicate = CreatePerspective {
            perspective: new_perspective("sales"),
            index: None,
        };
        assert!(matches!(
            duplicate.apply(&mut doc),
            Err(CommandError::NameConflict { .. })
        ));
        let blank = CreatePerspective {
            perspective: new_perspective(" "),
            index: None,
        };
        assert!(blank.apply(&mut doc).is_err());
        for table in [
            PerspectiveTable {
                table: "Missing".into(),
                ..PerspectiveTable::default()
            },
            PerspectiveTable {
                table: "Stores".into(),
                measures: vec!["Region".into()],
                ..PerspectiveTable::default()
            },
        ] {
            let mut p = Perspective {
                name: "Other".into(),
                ..Perspective::default()
            };
            p.set_tables(&[table], MemberShape::Tmsl);
            let err = CreatePerspective {
                perspective: p,
                index: None,
            }
            .apply(&mut doc)
            .unwrap_err();
            assert!(matches!(err, CommandError::Rejected(_)), "{err:?}");
        }
        assert_eq!(doc.model, before.model);
    }

    fn id_of(doc: &Document, table: &str, member: Option<(PerspectiveMember, &str)>) -> ObjectId {
        let t = doc.model.as_ref().unwrap().table(table).unwrap();
        match member {
            None => t.id,
            Some((PerspectiveMember::Column, n)) => t.column(n).unwrap().id,
            Some((PerspectiveMember::Measure, n)) => t.measure(n).unwrap().id,
            Some((PerspectiveMember::Hierarchy, n)) => t.hierarchy(n).unwrap().id,
        }
    }

    /// Runs `command`, checks the perspective's tables afterwards, then
    /// undoes it and checks the model is back as it was.
    fn check(doc: &mut Document, command: impl Command + 'static, expected: &[PerspectiveTable]) {
        let before = doc.clone();
        let mut history = History::new();
        history.execute(doc, command).unwrap();
        assert_eq!(perspectives(doc)[0].tables(), expected);
        history.undo(doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(doc).unwrap();
        assert_eq!(perspectives(doc)[0].tables(), expected);
        history.undo(doc).unwrap();
    }

    #[test]
    fn renames_and_deletes_keep_members_in_step_and_undo_exactly() {
        use crate::command::{
            DeleteColumn, DeleteHierarchy, DeleteMeasure, DeleteTable, MoveMeasure, RenameColumn,
            RenameMeasure, RenameTable, UpdateHierarchy,
        };
        for shape in [MemberShape::Tmdl, MemberShape::Tmsl] {
            let mut doc = sample_document();
            let mut p = Perspective {
                name: "Sales".into(),
                ..Perspective::default()
            };
            let stores = PerspectiveTable {
                table: "Stores".into(),
                columns: vec!["Region".into(), "Sales Status".into()],
                measures: vec!["Store Count".into()],
                hierarchies: vec!["Geography".into()],
                ..PerspectiveTable::default()
            };
            let orders = PerspectiveTable {
                table: "Orders".into(),
                include_all: true,
                ..PerspectiveTable::default()
            };
            p.set_tables(&[stores.clone(), orders.clone()], shape);
            CreatePerspective {
                perspective: p,
                index: None,
            }
            .apply(&mut doc)
            .unwrap();
            let with = |f: &dyn Fn(&mut PerspectiveTable)| {
                let mut s = stores.clone();
                f(&mut s);
                vec![s, orders.clone()]
            };

            let table = id_of(&doc, "Stores", None);
            let mut renamed = with(&|_| {});
            renamed[0].table = "Shops".into();
            check(
                &mut doc,
                RenameTable {
                    table,
                    new_name: "Shops".into(),
                },
                &renamed,
            );
            let column = id_of(&doc, "Stores", Some((PerspectiveMember::Column, "Region")));
            check(
                &mut doc,
                RenameColumn {
                    column,
                    new_name: "Area".into(),
                },
                &with(&|s| s.columns[0] = "Area".into()),
            );
            let measure = id_of(
                &doc,
                "Stores",
                Some((PerspectiveMember::Measure, "Store Count")),
            );
            check(
                &mut doc,
                RenameMeasure {
                    measure,
                    new_name: "Stores".into(),
                },
                &with(&|s| s.measures[0] = "Stores".into()),
            );
            let hierarchy = id_of(
                &doc,
                "Stores",
                Some((PerspectiveMember::Hierarchy, "Geography")),
            );
            check(
                &mut doc,
                UpdateHierarchy {
                    hierarchy,
                    name: Some("Places".into()),
                    description: None,
                    display_folder: None,
                    is_hidden: None,
                    levels: None,
                },
                &with(&|s| s.hierarchies[0] = "Places".into()),
            );
            check(
                &mut doc,
                DeleteMeasure { measure },
                &with(&|s| s.measures.clear()),
            );
            check(
                &mut doc,
                DeleteHierarchy { hierarchy },
                &with(&|s| s.hierarchies.clear()),
            );
            let status = id_of(
                &doc,
                "Stores",
                Some((PerspectiveMember::Column, "Sales Status")),
            );
            check(
                &mut doc,
                DeleteColumn { column: status },
                &with(&|s| s.columns.truncate(1)),
            );
            let unknown = id_of(&doc, "Unknown Store Orders", None);
            check(
                &mut doc,
                MoveMeasure {
                    measure,
                    table: unknown,
                    index: None,
                },
                &[
                    PerspectiveTable {
                        measures: Vec::new(),
                        ..stores.clone()
                    },
                    orders.clone(),
                    PerspectiveTable {
                        table: "Unknown Store Orders".into(),
                        measures: vec!["Store Count".into()],
                        ..PerspectiveTable::default()
                    },
                ],
            );
            check(
                &mut doc,
                DeleteTable { table },
                std::slice::from_ref(&orders),
            );
        }
    }
}
