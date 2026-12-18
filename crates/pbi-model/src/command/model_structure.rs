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
        AutoDateStyle, Column, ColumnKind, ColumnRef, DataType, Model, Partition, PartitionSource,
        Relationship, plan_auto_date_time,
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

    /// Orders[Order Date] and the calculated Orders[Due Date], Returns[Return
    /// Date], with auto date/time on.
    fn two_tables_with_auto_date() -> Document {
        let mut doc = document();
        let model = doc.model.as_mut().unwrap();
        model.tables[0].columns.push(Column::calculated(
            "Due Date",
            DataType::DateTime,
            "Orders[Order Date] + 30",
        ));
        let mut returns = Table::new("Returns");
        returns.partitions.push(Partition {
            name: "Returns".into(),
            ..Partition::default()
        });
        returns
            .columns
            .push(Column::data("Return Date", DataType::DateTime));
        model.tables.push(returns);
        doc.assign_ids();
        auto_date_on(&doc).apply(&mut doc).unwrap();
        doc
    }

    fn local_table_of<'a>(model: &'a Model, table: &str, column: &str) -> &'a str {
        model
            .column(table, column)
            .unwrap()
            .default_variation()
            .and_then(|v| v.default_hierarchy)
            .map(|h| model.table(&h.table).unwrap().name.as_str())
            .unwrap()
    }

    /// No relationship or variation refers to a missing table.
    fn assert_consistent(model: &Model) {
        for r in &model.relationships {
            assert!(
                model.column(&r.from.table, &r.from.column).is_some(),
                "{r:?}"
            );
            assert!(model.column(&r.to.table, &r.to.column).is_some(), "{r:?}");
        }
        for t in &model.tables {
            for c in &t.columns {
                for v in c.variations() {
                    assert!(
                        model.is_live_auto_date_variation(&t.name, &c.name, &v),
                        "{v:?}"
                    );
                }
            }
        }
    }

    fn execute_round_trip(doc: &mut Document, command: impl Command + 'static) -> Document {
        let before = doc.clone();
        let mut history = History::default();
        history.execute(doc, command).unwrap();
        let after = doc.clone();
        history.undo(doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(doc).unwrap();
        assert_eq!(doc.model, after.model);
        after
    }

    #[test]
    fn deleting_a_table_deletes_its_local_date_tables() {
        let mut doc = two_tables_with_auto_date();
        let model = doc.model.as_ref().unwrap();
        assert_eq!(model.tables.len(), 6);
        let local = local_table_of(model, "Returns", "Return Date").to_owned();
        let kept = local_table_of(model, "Orders", "Order Date").to_owned();
        let returns = model.table("Returns").unwrap().id;
        let after = execute_round_trip(&mut doc, crate::command::DeleteTable { table: returns });
        let model = after.model.as_ref().unwrap();
        assert!(model.table("Returns").is_none());
        assert!(model.table(&local).is_none());
        assert!(model.table(&kept).is_some());
        assert_eq!(model.tables.len(), 4);
        assert_eq!(model.relationships.len(), 2);
        assert_consistent(model);
    }

    #[test]
    fn deleting_a_calculated_date_column_deletes_its_local_date_table() {
        let mut doc = two_tables_with_auto_date();
        let model = doc.model.as_ref().unwrap();
        let local = local_table_of(model, "Orders", "Due Date").to_owned();
        let due = model.column("Orders", "Due Date").unwrap().id;
        let after = execute_round_trip(&mut doc, crate::command::DeleteColumn { column: due });
        let model = after.model.as_ref().unwrap();
        assert!(model.column("Orders", "Due Date").is_none());
        assert!(model.table(&local).is_none());
        assert_eq!(model.tables.len(), 5);
        assert_eq!(model.relationships.len(), 2);
        assert_consistent(model);
    }

    #[test]
    fn local_date_tables_and_their_relationships_are_not_deleted_alone() {
        let mut doc = two_tables_with_auto_date();
        let before = doc.clone();
        let model = doc.model.as_ref().unwrap();
        let local = model
            .table(local_table_of(model, "Orders", "Order Date"))
            .unwrap()
            .id;
        let relationship = model
            .relationships
            .iter()
            .find(|r| r.from.matches("Orders", "Order Date"))
            .unwrap()
            .id;
        for result in [
            crate::command::DeleteTable { table: local }.apply(&mut doc),
            crate::command::DeleteRelationship { relationship }.apply(&mut doc),
        ] {
            let Err(CommandError::Rejected(message)) = result else {
                panic!("expected a refusal, got {result:?}");
            };
            assert!(message.contains("Orders[Order Date]"), "{message}");
        }
        assert_eq!(doc, before);
    }

    #[test]
    fn turning_on_again_replaces_a_broken_local_date_table() {
        let mut doc = document();
        auto_date_on(&doc).apply(&mut doc).unwrap();
        let model = doc.model.as_mut().unwrap();
        let stale = local_table_of(model, "Orders", "Order Date").to_owned();
        // The relationship went missing (e.g. a file edited by another tool).
        model.relationships.clear();
        let mut n = 100u32;
        let plan = plan_auto_date_time(model, true, AutoDateStyle::Tmdl, &mut || {
            n += 1;
            format!("00000000-0000-0000-0000-{n:012}")
        })
        .unwrap();
        assert_eq!(plan.removed_tables, std::slice::from_ref(&stale));
        let fresh = Model {
            tables: plan.tables,
            relationships: plan.relationships,
            ..model.clone()
        };
        let variations = fresh.column("Orders", "Order Date").unwrap().variations();
        assert_eq!(variations.len(), 1);
        assert!(fresh.table(&stale).is_none());
        assert_eq!(
            fresh
                .tables
                .iter()
                .filter(|t| t.is_local_date_table())
                .count(),
            1
        );
        assert_eq!(fresh.relationships.len(), 1);
        assert_consistent(&fresh);
    }

    /// Calculated table `name` = `expression` with one column from it.
    fn calculated_table(name: &str, expression: &str, column: &str, data_type: DataType) -> Table {
        let mut table = Table::new(name);
        table.partitions.push(Partition {
            name: name.into(),
            source: PartitionSource::Calculated {
                expression: expression.into(),
            },
            ..Partition::default()
        });
        table.columns.push(Column {
            name: column.into(),
            data_type,
            kind: ColumnKind::CalculatedTableColumn {
                source_column: format!("[{column}]"),
            },
            ..Column::default()
        });
        table
    }

    #[test]
    fn a_table_definition_without_a_date_column_deletes_its_local_date_table() {
        let mut doc = document();
        doc.model.as_mut().unwrap().tables.push(calculated_table(
            "Cal",
            "CALENDAR(DATE(2020, 1, 1), DATE(2020, 1, 31))",
            "Date",
            DataType::DateTime,
        ));
        doc.assign_ids();
        auto_date_on(&doc).apply(&mut doc).unwrap();
        let model = doc.model.as_ref().unwrap();
        let local = local_table_of(model, "Cal", "Date").to_owned();
        let local_id = model.table(&local).unwrap().id;
        let kept = local_table_of(model, "Orders", "Order Date").to_owned();
        let mut cal = model.table("Cal").unwrap().clone();
        let row = calculated_table("Cal", "ROW(\"N\", 1)", "N", DataType::Int64);
        cal.partitions[0].source = row.partitions[0].source.clone();
        cal.columns = row.columns;
        // Undo eviction keeps the local table's data for the undo step.
        let inverse = crate::command::SetTableDefinition { table: cal.clone() }
            .apply(&mut doc.clone())
            .unwrap()
            .inverse;
        assert!(inverse.retained_ids().contains(&local_id));
        let after = execute_round_trip(&mut doc, crate::command::SetTableDefinition { table: cal });
        let model = after.model.as_ref().unwrap();
        assert!(model.column("Cal", "Date").is_none());
        assert!(model.column("Cal", "N").is_some());
        assert!(model.table(&local).is_none());
        assert!(model.table(&kept).is_some());
        assert_eq!(model.relationships.len(), 1);
        assert_consistent(model);
    }

    #[test]
    fn a_date_column_retyped_to_text_loses_its_local_date_table() {
        let mut doc = two_tables_with_auto_date();
        let before = doc.clone();
        let model = doc.model.as_ref().unwrap();
        let local = local_table_of(model, "Orders", "Order Date").to_owned();
        let local_id = model.table(&local).unwrap().id;
        let others = [
            local_table_of(model, "Orders", "Due Date").to_owned(),
            local_table_of(model, "Returns", "Return Date").to_owned(),
        ];
        let relationship = model
            .relationships
            .iter()
            .find(|r| r.from.matches("Orders", "Order Date"))
            .unwrap()
            .id;
        let column = model.column("Orders", "Order Date").unwrap().id;
        let command = crate::command::SetColumnProperties {
            column,
            data_type: Some(DataType::String),
            ..Default::default()
        };
        let applied = command.apply(&mut doc.clone()).unwrap();
        for event in [
            ChangeEvent::ObjectChanged { id: column },
            ChangeEvent::ObjectRemoved { id: local_id },
            ChangeEvent::ObjectRemoved { id: relationship },
        ] {
            assert!(applied.events.contains(&event), "{event:?}");
        }
        assert!(applied.inverse.retained_ids().contains(&local_id));
        let after = execute_round_trip(&mut doc, command.clone());
        let model = after.model.as_ref().unwrap();
        let order_date = model.column("Orders", "Order Date").unwrap();
        assert_eq!(order_date.data_type, DataType::String);
        assert!(order_date.variations().is_empty());
        assert!(model.table(&local).is_none());
        assert!(others.iter().all(|t| model.table(t).is_some()));
        assert_eq!(model.relationships.len(), 2);
        assert!(
            !model
                .relationships
                .iter()
                .any(|r| r.from.matches("Orders", "Order Date"))
        );
        assert_consistent(model);
        let mut doc = before.clone();
        let mut history = History::default();
        history.execute(&mut doc, command).unwrap();
        history.undo(&mut doc).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn a_date_column_kept_a_date_keeps_its_local_date_table() {
        let mut doc = two_tables_with_auto_date();
        let model = doc.model.as_ref().unwrap();
        let tables = model.tables.clone();
        let relationships = model.relationships.clone();
        let column = model.column("Orders", "Order Date").unwrap().id;
        let after = execute_round_trip(
            &mut doc,
            crate::command::SetColumnProperties {
                column,
                data_type: Some(DataType::DateTime),
                format_string: Some(Some("yyyy-mm-dd".into())),
                ..Default::default()
            },
        );
        let model = after.model.as_ref().unwrap();
        let order_date = model.column("Orders", "Order Date").unwrap();
        assert_eq!(order_date.format_string.as_deref(), Some("yyyy-mm-dd"));
        assert_eq!(order_date.variations().len(), 1);
        assert_eq!(model.relationships, relationships);
        assert_eq!(
            model.tables.iter().map(|t| &t.name).collect::<Vec<_>>(),
            tables.iter().map(|t| &t.name).collect::<Vec<_>>()
        );
        assert_consistent(model);
    }

    #[test]
    fn a_table_definition_retyping_a_date_column_deletes_its_local_date_table() {
        let mut doc = document();
        doc.model.as_mut().unwrap().tables.push(calculated_table(
            "Cal",
            "CALENDAR(DATE(2020, 1, 1), DATE(2020, 1, 31))",
            "Date",
            DataType::DateTime,
        ));
        doc.assign_ids();
        auto_date_on(&doc).apply(&mut doc).unwrap();
        let before = doc.clone();
        let model = doc.model.as_ref().unwrap();
        let local = local_table_of(model, "Cal", "Date").to_owned();
        let local_id = model.table(&local).unwrap().id;
        let kept = local_table_of(model, "Orders", "Order Date").to_owned();
        let mut cal = model.table("Cal").unwrap().clone();
        let column = cal.columns[0].id;
        cal.partitions[0].source = PartitionSource::Calculated {
            expression: "SELECTCOLUMNS(CALENDAR(DATE(2020, 1, 1), DATE(2020, 1, 31)), \
                         \"Date\", FORMAT([Date], \"yyyy-mm-dd\"))"
                .into(),
        };
        cal.columns[0].data_type = DataType::String;
        let command = crate::command::SetTableDefinition { table: cal };
        let inverse = command.apply(&mut doc.clone()).unwrap().inverse;
        assert!(inverse.retained_ids().contains(&local_id));
        let after = execute_round_trip(&mut doc, command.clone());
        let model = after.model.as_ref().unwrap();
        let date = model.column("Cal", "Date").unwrap();
        assert_eq!(date.id, column);
        assert_eq!(date.data_type, DataType::String);
        assert!(date.variations().is_empty());
        assert!(model.table(&local).is_none());
        assert!(model.table(&kept).is_some());
        assert_eq!(model.relationships.len(), 1);
        assert_consistent(model);
        let mut doc = before.clone();
        let mut history = History::default();
        history.execute(&mut doc, command).unwrap();
        history.undo(&mut doc).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn a_users_table_named_like_a_local_date_table_is_not_auto_date_times() {
        const FISCAL: &str = "LocalDateTable_Fiscal";
        let mut doc = document();
        let model = doc.model.as_mut().unwrap();
        model.tables.push(calculated_table(
            "Periods",
            "CALENDAR(DATE(2021, 1, 1), DATE(2021, 1, 31))",
            "Date",
            DataType::DateTime,
        ));
        let mut fiscal = Table::new(FISCAL);
        fiscal.partitions.push(Partition {
            name: FISCAL.into(),
            ..Partition::default()
        });
        fiscal.columns.push(Column::data("Day", DataType::DateTime));
        fiscal
            .columns
            .push(Column::data("Period End", DataType::DateTime));
        model.tables.push(fiscal);
        model.relationships.push(Relationship::new(
            "fiscal",
            ColumnRef::new(FISCAL, "Day"),
            ColumnRef::new("Periods", "Date"),
        ));
        doc.assign_ids();
        let model = doc.model.as_ref().unwrap();
        let fiscal = model.table(FISCAL).unwrap();
        assert!(fiscal.is_local_date_table());
        assert!(!model.is_genuine_local_date_table(fiscal));
        assert!(!model.is_auto_date_relationship(&model.relationships[0]));
        let periods = model.table("Periods").unwrap();
        assert!(model.owned_local_date_tables(periods, None).is_empty());

        // On: its date column that is not on a many side gets a local date
        // table like any other.
        auto_date_on(&doc).apply(&mut doc).unwrap();
        let model = doc.model.as_ref().unwrap();
        let fiscal_local = local_table_of(model, FISCAL, "Period End").to_owned();
        let periods_local = local_table_of(model, "Periods", "Date").to_owned();
        assert!(!model.is_genuine_local_date_table(model.table(FISCAL).unwrap()));
        assert!(model.is_genuine_local_date_table(model.table(&fiscal_local).unwrap()));
        assert_consistent(model);

        // Deleting the table it is related to deletes that table's local date
        // table only.
        let periods = model.table("Periods").unwrap().id;
        let after = execute_round_trip(&mut doc, crate::command::DeleteTable { table: periods });
        let model = after.model.as_ref().unwrap();
        assert!(model.table(&periods_local).is_none());
        assert!(model.table(FISCAL).is_some());
        assert!(model.table(&fiscal_local).is_some());
        assert_consistent(model);

        // Off removes auto date/time's tables, not the user's.
        let plan = plan_auto_date_time(model, false, AutoDateStyle::Tmdl, &mut guids()).unwrap();
        let names: Vec<&str> = plan.tables.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Orders", FISCAL]);
        assert!(!plan.removed_tables.iter().any(|t| t == FISCAL));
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
