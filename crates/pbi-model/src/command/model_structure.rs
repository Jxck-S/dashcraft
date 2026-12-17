//! Replacing the model's tables, relationships and annotations at once: the
//! exactly reversible edit behind model-wide options such as auto date/time,
//! which add or remove whole tables with hierarchies together with
//! relationships and column properties.

use std::collections::HashSet;
use std::mem;

use super::{Applied, ChangeEvent, Command, CommandError, model, model_mut};
use crate::document::Document;
use crate::ids::ObjectId;
use crate::names::name_key;
use crate::props::Annotation;
use crate::semantic::{Relationship, Table};

/// Sets the model's tables, relationships and annotations. Objects that keep
/// their [`ObjectId`] are the same objects; objects without one (new tables
/// and their children, new relationships) get fresh IDs. The inverse puts
/// the previous values back.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplaceModelStructure {
    pub label: String,
    pub tables: Vec<Table>,
    pub relationships: Vec<Relationship>,
    pub annotations: Vec<Annotation>,
}

impl ReplaceModelStructure {
    fn validate(&self) -> Result<(), CommandError> {
        let mut names = HashSet::with_capacity(self.tables.len());
        for table in &self.tables {
            if table.name.trim().is_empty() {
                return Err(CommandError::InvalidName(table.name.clone()));
            }
            if !names.insert(name_key(&table.name)) {
                return Err(CommandError::NameConflict {
                    name: table.name.clone(),
                    existing: format!("another table named {:?}", table.name),
                });
            }
        }
        for r in &self.relationships {
            for end in [&r.from, &r.to] {
                let found = self
                    .tables
                    .iter()
                    .find(|t| crate::names::names_eq(&t.name, &end.table))
                    .is_some_and(|t| t.column(&end.column).is_some());
                if !found {
                    return Err(CommandError::Rejected(format!(
                        "relationship {:?} refers to the missing column {}",
                        r.name,
                        crate::names::dax_column_ref(&end.table, &end.column)
                    )));
                }
            }
        }
        Ok(())
    }
}

impl Command for ReplaceModelStructure {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        model(doc)?;
        self.validate()?;
        let mut tables = self.tables.clone();
        let mut relationships = self.relationships.clone();
        let mut annotations = self.annotations.clone();
        let model_id = {
            let m = model_mut(doc)?;
            mem::swap(&mut m.tables, &mut tables);
            mem::swap(&mut m.relationships, &mut relationships);
            mem::swap(&mut m.annotations, &mut annotations);
            m.id
        };
        doc.assign_ids();
        let m = model(doc)?;
        let mut events = Vec::new();
        diff_tables(&tables, &m.tables, &mut events);
        diff_by_id(&relationships, &m.relationships, |r| r.id, &mut events);
        if annotations != m.annotations {
            events.push(ChangeEvent::ObjectChanged { id: model_id });
        }
        Ok(Applied::new(
            ReplaceModelStructure {
                label: self.label.clone(),
                tables,
                relationships,
                annotations,
            },
            events,
        ))
    }

    fn label(&self) -> String {
        self.label.clone()
    }

    fn retained_ids(&self) -> Vec<ObjectId> {
        self.tables
            .iter()
            .flat_map(|t| std::iter::once(t.id).chain(t.columns.iter().map(|c| c.id)))
            .filter(|id| id.is_assigned())
            .collect()
    }
}

fn diff_by_id<T: PartialEq>(
    old: &[T],
    new: &[T],
    id: impl Fn(&T) -> ObjectId,
    events: &mut Vec<ChangeEvent>,
) {
    for n in new {
        match old.iter().find(|o| id(o) == id(n)) {
            None => events.push(ChangeEvent::ObjectAdded { id: id(n) }),
            Some(o) if o != n => events.push(ChangeEvent::ObjectChanged { id: id(n) }),
            Some(_) => {}
        }
    }
    for o in old {
        if !new.iter().any(|n| id(n) == id(o)) {
            events.push(ChangeEvent::ObjectRemoved { id: id(o) });
        }
    }
}

fn diff_tables(old: &[Table], new: &[Table], events: &mut Vec<ChangeEvent>) {
    for n in new {
        match old.iter().find(|o| o.id == n.id) {
            None => events.push(ChangeEvent::ObjectAdded { id: n.id }),
            Some(o) if o != n => {
                let before = events.len();
                diff_by_id(&o.columns, &n.columns, |c| c.id, events);
                diff_by_id(&o.hierarchies, &n.hierarchies, |h| h.id, events);
                diff_by_id(&o.partitions, &n.partitions, |p| p.id, events);
                diff_by_id(&o.measures, &n.measures, |m| m.id, events);
                if events.len() == before {
                    events.push(ChangeEvent::ObjectChanged { id: n.id });
                }
            }
            Some(_) => {}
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
    use crate::semantic::{
        AutoDateStyle, Column, ColumnRef, DataType, Model, Partition, plan_auto_date_time,
    };

    fn document() -> Document {
        let mut orders = Table::new("Orders");
        orders.partitions.push(Partition {
            name: "Orders".into(),
            ..Partition::default()
        });
        orders
            .columns
            .push(Column::data("Order Date", DataType::DateTime));
        let mut doc = Document {
            model: Some(Model {
                tables: vec![orders],
                ..Model::default()
            }),
            ..Document::default()
        };
        doc.assign_ids();
        doc
    }

    fn guids() -> impl FnMut() -> String {
        let mut n = 0u32;
        move || {
            n += 1;
            format!("00000000-0000-0000-0000-{n:012}")
        }
    }

    fn auto_date_on(doc: &Document) -> ReplaceModelStructure {
        let model = doc.model.as_ref().unwrap();
        let plan = plan_auto_date_time(model, true, AutoDateStyle::Tmdl, &mut guids()).unwrap();
        ReplaceModelStructure {
            label: "Auto date/time".into(),
            tables: plan.tables,
            relationships: plan.relationships,
            annotations: plan.annotations,
        }
    }

    #[test]
    fn new_objects_get_ids_and_undo_redo_are_exact() {
        let mut doc = document();
        let before = doc.clone();
        let mut history = History::default();
        let command = auto_date_on(&doc);
        history.execute(&mut doc, command).unwrap();
        let model = doc.model.as_ref().unwrap();
        assert_eq!(model.tables.len(), 3);
        let local = &model.tables[2];
        assert!(local.id.is_assigned());
        assert!(local.columns.iter().all(|c| c.id.is_assigned()));
        assert!(
            local.hierarchies[0]
                .levels
                .iter()
                .all(|l| l.id.is_assigned())
        );
        assert!(model.relationships[0].id.is_assigned());
        // The existing table keeps its ID.
        assert_eq!(
            model.tables[1].id,
            before.model.as_ref().unwrap().tables[0].id
        );
        let after = doc.clone();
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(&mut doc).unwrap();
        assert_eq!(doc.model, after.model);
    }

    #[test]
    fn dangling_relationships_and_duplicate_names_are_refused() {
        let mut doc = document();
        let mut command = auto_date_on(&doc);
        command.relationships[0].to = ColumnRef::new("Missing", "Date");
        assert!(matches!(
            command.apply(&mut doc),
            Err(CommandError::Rejected(_))
        ));
        let mut command = auto_date_on(&doc);
        command.tables[2].name = "orders".into();
        assert!(matches!(
            command.apply(&mut doc),
            Err(CommandError::NameConflict { .. })
        ));
        assert_eq!(doc.model, document().model);
    }
}
