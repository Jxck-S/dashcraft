//! User-defined function edits (Power BI Desktop's DAX query view and TMDL
//! view create them; DashCraft also edits them from the Model explorer):
//! create, change (name, definition, description) and delete a model
//! function. Properties the model does not type stay in the function's
//! `extra` bag and are carried along unchanged.

use super::{Applied, ChangeEvent, Command, CommandError, expect_kind, model, model_mut};
use crate::document::{Document, ObjectKind, ObjectPath};
use crate::ids::ObjectId;
use crate::names::names_eq;
use crate::semantic::{Function, Model};

/// Whether `name` can name a user-defined function: a letter or `_` first,
/// then letters, digits, `_` or `.` (`Sales.Margin`), with no trailing `.`.
#[must_use]
pub fn is_valid_function_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '.')
        && !name.ends_with('.')
        && !name.contains("..")
}

/// Checks `function` against `model`, where `id` is the function it
/// replaces (unassigned for a new one): a valid name no other function
/// uses, and a definition.
fn check_function(model: &Model, id: ObjectId, function: &Function) -> Result<(), CommandError> {
    if !is_valid_function_name(&function.name) {
        return Err(CommandError::InvalidName(function.name.clone()));
    }
    if let Some(other) = model
        .functions
        .iter()
        .find(|f| f.id != id && names_eq(&f.name, &function.name))
    {
        return Err(CommandError::NameConflict {
            name: function.name.clone(),
            existing: format!("function '{}'", other.name),
        });
    }
    if function.expression.trim().is_empty() {
        return Err(CommandError::Rejected(format!(
            "function '{}' needs a definition, e.g. (x) => x * 2",
            function.name
        )));
    }
    Ok(())
}

/// Gives an unassigned function ID a fresh one; an assigned ID must not be
/// used by any object other than `replacing`.
fn assign_id(
    doc: &mut Document,
    function: &mut Function,
    replacing: Option<ObjectId>,
) -> Result<(), CommandError> {
    if function.id.is_assigned() {
        if Some(function.id) != replacing && doc.locate(function.id).is_some() {
            return Err(CommandError::Rejected(format!(
                "function '{}': ID {} is in use",
                function.name, function.id
            )));
        }
    } else {
        function.id = doc.ids.next_id();
    }
    doc.ids.reserve_through(function.id);
    Ok(())
}

/// Adds a user-defined function. It gets a fresh ID (unless assigned and
/// unused, as on redo). The name must be valid and unused by another
/// function, and the definition not empty.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateFunction {
    pub function: Function,
    /// Position among the model's functions; `None` (or past the end)
    /// appends.
    pub index: Option<usize>,
}

impl CreateFunction {
    /// The ID the function gets when this command is applied to `doc` now
    /// (with an unassigned ID).
    pub fn created_id(doc: &Document) -> ObjectId {
        doc.ids.peek()
    }
}

impl Command for CreateFunction {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        check_function(model(doc)?, ObjectId::UNASSIGNED, &self.function)?;
        let mut function = self.function.clone();
        assign_id(doc, &mut function, None)?;
        let id = function.id;
        let functions = &mut model_mut(doc)?.functions;
        let index = self
            .index
            .map_or(functions.len(), |i| i.min(functions.len()));
        functions.insert(index, function);
        Ok(Applied::new(
            DeleteFunction { function: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("New function '{}'", self.function.name)
    }
}

/// Removes a user-defined function; undo puts it back where it was, ID
/// included. Expressions that call it are left as they are (they fail to
/// evaluate until a function of that name exists again).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteFunction {
    pub function: ObjectId,
}

impl Command for DeleteFunction {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Function { function: f } =
            expect_kind(doc, self.function, ObjectKind::Function)?
        else {
            return Err(CommandError::NotFound(self.function));
        };
        let functions = &mut model_mut(doc)?.functions;
        if f >= functions.len() {
            return Err(CommandError::NotFound(self.function));
        }
        let function = functions.remove(f);
        Ok(Applied::new(
            RestoreFunction { function, index: f },
            vec![ChangeEvent::ObjectRemoved { id: self.function }],
        ))
    }

    fn label(&self) -> String {
        "Delete function".to_owned()
    }
}

/// Inverse of [`DeleteFunction`]: puts the function back as it was, ID
/// included, without re-validating it.
#[derive(Debug, Clone, PartialEq)]
struct RestoreFunction {
    function: Function,
    index: usize,
}

impl Command for RestoreFunction {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let mut function = self.function.clone();
        if !function.id.is_assigned() {
            return Err(CommandError::Rejected(format!(
                "cannot restore function '{}' without its ID",
                function.name
            )));
        }
        assign_id(doc, &mut function, None)?;
        let id = function.id;
        let functions = &mut model_mut(doc)?.functions;
        functions.insert(self.index.min(functions.len()), function);
        Ok(Applied::new(
            DeleteFunction { function: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Restore function '{}'", self.function.name)
    }
}

/// Replaces a user-defined function (same ID) as one exactly reversible
/// step: its name, definition, description, annotations and unknown
/// properties. The name must be valid and unused by another function.
/// Expressions that call the function by its old name are not rewritten.
#[derive(Debug, Clone, PartialEq)]
pub struct SetFunction {
    pub function: Function,
    /// Undo-menu label, e.g. `Rename function`.
    pub label: String,
}

impl Command for SetFunction {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let (f, old) = current(doc, self.function.id)?;
        if old.name != self.function.name || old.expression != self.function.expression {
            check_function(model(doc)?, old.id, &self.function)?;
        }
        swap_function(doc, f, old, self.function.clone(), &self.label)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Inverse of [`SetFunction`]: puts a function value back without
/// re-validating it.
#[derive(Debug, Clone, PartialEq)]
struct SwapFunction {
    function: Function,
    label: String,
}

impl Command for SwapFunction {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let (f, old) = current(doc, self.function.id)?;
        swap_function(doc, f, old, self.function.clone(), &self.label)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// The index and value of function `id`.
fn current(doc: &Document, id: ObjectId) -> Result<(usize, Function), CommandError> {
    let ObjectPath::Function { function: f } = expect_kind(doc, id, ObjectKind::Function)? else {
        return Err(CommandError::NotFound(id));
    };
    let old = model(doc)?
        .functions
        .get(f)
        .cloned()
        .ok_or(CommandError::NotFound(id))?;
    Ok((f, old))
}

/// Replaces function `f` (currently `old`) with `function`; the inverse
/// swaps `old` back.
fn swap_function(
    doc: &mut Document,
    f: usize,
    old: Function,
    mut function: Function,
    label: &str,
) -> Result<Applied, CommandError> {
    let id = old.id;
    assign_id(doc, &mut function, Some(id))?;
    let mut events = Vec::new();
    if old.name != function.name {
        events.push(ChangeEvent::ObjectRenamed {
            id,
            old: old.name.clone(),
            new: function.name.clone(),
        });
    }
    let renamed = Function {
        name: function.name.clone(),
        ..old.clone()
    };
    if renamed != function {
        events.push(ChangeEvent::ObjectChanged { id });
    }
    let slot = model_mut(doc)?
        .functions
        .get_mut(f)
        .ok_or(CommandError::NotFound(id))?;
    *slot = function;
    Ok(Applied::new(
        SwapFunction {
            function: old,
            label: label.to_owned(),
        },
        events,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::History;
    use crate::test_support::sample_document;

    fn functions(doc: &Document) -> &[Function] {
        &doc.model.as_ref().unwrap().functions
    }

    #[test]
    fn create_set_delete_undo_exactly() {
        let mut doc = sample_document();
        let before = doc.clone();
        let mut history = History::new();
        let expected = CreateFunction::created_id(&doc);
        history
            .execute(
                &mut doc,
                CreateFunction {
                    function: Function::new("Twice", "(x) => x * 2"),
                    index: None,
                },
            )
            .unwrap();
        assert_eq!(functions(&doc)[0].id, expected);
        assert_eq!(
            doc.locate(expected),
            Some(ObjectPath::Function { function: 0 })
        );
        assert_eq!(
            doc.model.as_ref().unwrap().function("twice").unwrap().id,
            expected
        );
        let created = doc.clone();

        let mut changed = functions(&doc)[0].clone();
        changed.name = "Double".into();
        changed.expression = "(x : NUMERIC) => x + x".into();
        changed.description = Some("Adds a value to itself.".into());
        let events = history
            .execute(
                &mut doc,
                SetFunction {
                    function: changed,
                    label: "Edit function".into(),
                },
            )
            .unwrap();
        assert!(events.iter().any(|e| matches!(
            e,
            ChangeEvent::ObjectRenamed { new, .. } if new == "Double"
        )));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, ChangeEvent::ObjectChanged { id } if *id == expected))
        );
        let set = doc.clone();

        history
            .execute(&mut doc, DeleteFunction { function: expected })
            .unwrap();
        assert!(functions(&doc).is_empty());

        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, set.model);
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, created.model);
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(&mut doc).unwrap();
        history.redo(&mut doc).unwrap();
        history.redo(&mut doc).unwrap();
        assert!(functions(&doc).is_empty());
    }

    #[test]
    fn rejects_bad_names_duplicates_and_empty_definitions() {
        let mut doc = sample_document();
        let create = |name: &str, expr: &str| CreateFunction {
            function: Function::new(name, expr),
            index: None,
        };
        create("Twice", "(x) => x * 2").apply(&mut doc).unwrap();
        for (name, expr) in [
            ("TWICE", "(x) => x"),
            ("1st", "(x) => x"),
            ("Has space", "(x) => x"),
            ("Trailing.", "(x) => x"),
            ("", "(x) => x"),
            ("Blank", "  "),
        ] {
            assert!(create(name, expr).apply(&mut doc).is_err(), "{name}");
        }
        assert!(create("Sales.Margin", "() => 1").apply(&mut doc).is_ok());
        assert!(is_valid_function_name("_private"));
        assert_eq!(functions(&doc).len(), 2);
    }
}
