//! Calculation group edits: a group's properties and items, and the model's
//! "discourage implicit measures" option that Power BI Desktop turns on with
//! the first calculation group.

use super::snapshot::{ReplaceObjects, Snapshot};
use super::{Applied, ChangeEvent, Command, CommandError, expect_kind, model, model_mut};
use crate::document::{Document, ObjectKind, ObjectPath};
use crate::ids::ObjectId;
use crate::names::{is_valid_object_name, names_eq};
use crate::semantic::{CalculationGroup, Model, TableKind};

/// Checks a calculation group of table `table` (unassigned for a new one):
/// item names valid and unique, and a precedence no other calculation group
/// of the model uses (as Analysis Services requires). An unchanged
/// precedence (`previous`) is not checked again.
pub(super) fn check_group(
    model: &Model,
    table: ObjectId,
    group: &CalculationGroup,
    previous: Option<i64>,
) -> Result<(), CommandError> {
    for (i, item) in group.calculation_items.iter().enumerate() {
        if !is_valid_object_name(&item.name) {
            return Err(CommandError::InvalidName(item.name.clone()));
        }
        if let Some(earlier) = group
            .calculation_items
            .iter()
            .take(i)
            .find(|e| names_eq(&e.name, &item.name))
        {
            return Err(CommandError::NameConflict {
                name: item.name.clone(),
                existing: format!("calculation item '{}'", earlier.name),
            });
        }
    }
    if previous != Some(group.precedence)
        && let Some(other) = model.tables.iter().find(|t| {
            t.id != table
                && t.effective_calculation_group()
                    .is_some_and(|g| g.precedence == group.precedence)
        })
    {
        return Err(CommandError::Rejected(format!(
            "calculation group '{}' already has precedence {}: each calculation group needs its own",
            other.name, group.precedence
        )));
    }
    Ok(())
}

/// Replaces the calculation group of calculation-group table `table`: its
/// precedence, description, selection expressions and items (their names,
/// expressions, order, ordinals and format string expressions). Item names
/// must be valid and unique, and a changed precedence unused by the model's
/// other calculation groups. A group the reader kept untyped becomes typed.
/// The table's rows are its items: the session rebuilds them.
#[derive(Debug, Clone, PartialEq)]
pub struct SetCalculationGroup {
    pub table: ObjectId,
    pub group: CalculationGroup,
    /// Undo label, e.g. `New calculation item 'YTD'`.
    pub label: String,
}

impl Command for SetCalculationGroup {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Table { table: t } = expect_kind(doc, self.table, ObjectKind::Table)?
        else {
            return Err(CommandError::NotFound(self.table));
        };
        let m = model(doc)?;
        let current = m.tables.get(t).ok_or(CommandError::NotFound(self.table))?;
        if current.kind() != TableKind::CalculationGroup {
            return Err(CommandError::Rejected(format!(
                "table '{}' is not a calculation group",
                current.name
            )));
        }
        let previous = current.effective_calculation_group().map(|g| g.precedence);
        check_group(m, self.table, &self.group, previous)?;
        let mut table = current.clone();
        table.calculation_group = Some(Box::new(self.group.clone()));
        table
            .extra
            .retain(|k, _| !k.eq_ignore_ascii_case("calculationGroup"));
        ReplaceObjects {
            label: self.label.clone(),
            items: vec![Snapshot::Table(table)],
        }
        .apply(doc)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Sets the model's "discourage implicit measures" option
/// (`discourageImplicitMeasures`): with it on, report visuals do not
/// summarize columns on their own. Calculation groups need it on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetDiscourageImplicitMeasures {
    pub value: bool,
}

impl Command for SetDiscourageImplicitMeasures {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let model = model_mut(doc)?;
        let previous = std::mem::replace(&mut model.discourage_implicit_measures, self.value);
        let events = if previous == self.value {
            Vec::new()
        } else {
            vec![ChangeEvent::ObjectChanged { id: model.id }]
        };
        Ok(Applied::new(
            SetDiscourageImplicitMeasures { value: previous },
            events,
        ))
    }

    fn label(&self) -> String {
        if self.value {
            "Discourage implicit measures".to_owned()
        } else {
            "Allow implicit measures".to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{CommandGroup, CreateTable, History};
    use crate::semantic::{
        CalculationItem, Column, ColumnKind, DataType, Partition, PartitionMode, PartitionSource,
        Table,
    };
    use crate::{Document, PropertyBag};

    fn group_table(name: &str, precedence: i64) -> Table {
        let mut t = Table::new(name);
        let mut column = Column::data("Name", DataType::String);
        column.sort_by_column = Some("Ordinal".into());
        let mut ordinal = Column::data("Ordinal", DataType::Int64);
        ordinal.is_hidden = true;
        t.columns = vec![column, ordinal];
        t.partitions.push(Partition {
            name: name.into(),
            mode: PartitionMode::Import,
            source: PartitionSource::Unknown {
                kind: "calculationGroup".into(),
                props: PropertyBag::new(),
            },
            ..Partition::default()
        });
        t.calculation_group = Some(Box::new(CalculationGroup {
            precedence,
            calculation_items: vec![CalculationItem::new("Current", "SELECTEDMEASURE()")],
            ..CalculationGroup::default()
        }));
        t
    }

    fn doc() -> Document {
        crate::test_support::sample_document()
    }

    #[test]
    fn a_calculation_group_is_created_with_its_option_and_undone() {
        let mut doc = doc();
        let before = doc.clone();
        let mut history = History::new();
        let create = CommandGroup::new("New calculation group")
            .with(CreateTable {
                table: group_table("Time", 0),
                index: None,
            })
            .with(SetDiscourageImplicitMeasures { value: true });
        history.execute(&mut doc, create).unwrap();
        let model = doc.model.as_ref().unwrap();
        assert!(model.discourage_implicit_measures);
        let t = model.table("Time").unwrap();
        assert_eq!(t.kind(), TableKind::CalculationGroup);
        assert!(t.columns.iter().all(|c| c.id.is_assigned()));
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(&mut doc).unwrap();
        assert!(doc.model.as_ref().unwrap().discourage_implicit_measures);
    }

    #[test]
    fn items_and_precedence_are_checked() {
        let mut doc = doc();
        let mut history = History::new();
        history
            .execute(
                &mut doc,
                CreateTable {
                    table: group_table("A", 1),
                    index: None,
                },
            )
            .unwrap();
        let err = history
            .execute(
                &mut doc,
                CreateTable {
                    table: group_table("B", 1),
                    index: None,
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("precedence 1"), "{err}");
        let id = doc.model.as_ref().unwrap().table("A").unwrap().id;
        let mut group = CalculationGroup {
            precedence: 1,
            calculation_items: vec![
                CalculationItem::new("YTD", "SELECTEDMEASURE()"),
                CalculationItem::new("ytd", "SELECTEDMEASURE()"),
            ],
            ..CalculationGroup::default()
        };
        let set = |group: &CalculationGroup| SetCalculationGroup {
            table: id,
            group: group.clone(),
            label: "Change calculation group".into(),
        };
        let err = history.execute(&mut doc, set(&group)).unwrap_err();
        assert!(matches!(err, CommandError::NameConflict { .. }), "{err}");
        group.calculation_items.pop();
        let before = doc.clone();
        history.execute(&mut doc, set(&group)).unwrap();
        let t = doc.model.as_ref().unwrap().table("A").unwrap();
        assert_eq!(
            t.calculation_group.as_ref().unwrap().calculation_items[0].name,
            "YTD"
        );
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
        // A calculated table is not a calculation group.
        let mut calc = Table::new("C");
        calc.columns.push(Column {
            kind: ColumnKind::CalculatedTableColumn {
                source_column: "[Value]".into(),
            },
            ..Column::data("Value", DataType::Int64)
        });
        calc.partitions.push(Partition {
            name: "C".into(),
            source: PartitionSource::Calculated {
                expression: "{1}".into(),
            },
            ..Partition::default()
        });
        history
            .execute(
                &mut doc,
                CreateTable {
                    table: calc,
                    index: None,
                },
            )
            .unwrap();
        let c = doc.model.as_ref().unwrap().table("C").unwrap().id;
        let err = history
            .execute(
                &mut doc,
                SetCalculationGroup {
                    table: c,
                    group: CalculationGroup::default(),
                    label: "x".into(),
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("not a calculation group"), "{err}");
    }
}
