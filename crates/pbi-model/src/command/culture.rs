//! Culture edits (M11.7; a DashCraft addition: Power BI Desktop has no
//! translation editor): add and delete a culture, and change one (its
//! translations). Translations stay in the culture's `extra` bag, read and
//! edited through [`Culture`]'s accessors; unknown properties, annotations
//! and the linguistic metadata are carried along unchanged.

use std::collections::{HashMap, HashSet};

use super::Snapshot;
use super::{Applied, ChangeEvent, Command, CommandError, expect_kind, model, model_mut};
use crate::document::{Document, ObjectKind, ObjectPath};
use crate::ids::ObjectId;
use crate::names::names_eq;
use crate::semantic::{
    Culture, Model, ObjectTranslation, SynonymEntity, SynonymTarget, TranslationKind,
    TranslationTarget,
};

/// Whether `name` is a culture name (a BCP 47 language tag such as `en-US`,
/// `pt-PT`, `zh-Hans-CN`): hyphen-separated ASCII letter or digit
/// subtags of 1 to 8 characters, the first one 2 or 3 letters.
#[must_use]
pub fn is_valid_culture_name(name: &str) -> bool {
    let mut subtags = name.split('-');
    let Some(language) = subtags.next() else {
        return false;
    };
    (2..=3).contains(&language.len())
        && language.chars().all(|c| c.is_ascii_alphabetic())
        && subtags
            .all(|s| (1..=8).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric()))
        && name.len() <= 85
}

/// Whether `model` has the object `target` names (the model itself always
/// exists).
#[must_use]
pub fn translation_target_exists(model: &Model, target: &TranslationTarget) -> bool {
    let table = || model.table(target.table.as_deref().unwrap_or_default());
    match target.kind {
        TranslationKind::Model => true,
        TranslationKind::Table => model.table(&target.name).is_some(),
        TranslationKind::Column => table().is_some_and(|t| t.column(&target.name).is_some()),
        TranslationKind::Measure => table().is_some_and(|t| t.measure(&target.name).is_some()),
        TranslationKind::Hierarchy => table().is_some_and(|t| t.hierarchy(&target.name).is_some()),
        TranslationKind::Level => table()
            .and_then(|t| t.hierarchy(target.hierarchy.as_deref().unwrap_or_default()))
            .is_some_and(|h| h.levels.iter().any(|l| names_eq(&l.name, &target.name))),
    }
}

/// Checks `culture` against `model`, where `id` is the culture it replaces
/// (unassigned for a new one) and `previous` its current value: a valid
/// culture name no other culture uses, and every translation that is new
/// or changed naming an object of the model, and so every new or changed
/// synonym entity.
fn check_culture(
    model: &Model,
    id: ObjectId,
    culture: &Culture,
    previous: Option<&Culture>,
) -> Result<(), CommandError> {
    if previous.is_none_or(|c| c.name != culture.name) {
        if !is_valid_culture_name(&culture.name) {
            return Err(CommandError::Rejected(format!(
                "'{}' is not a culture name (a language tag such as en-US or pt-PT)",
                culture.name
            )));
        }
        if let Some(other) = model
            .cultures
            .iter()
            .find(|c| c.id != id && names_eq(&c.name, &culture.name))
        {
            return Err(CommandError::NameConflict {
                name: culture.name.clone(),
                existing: format!("culture '{}'", other.name),
            });
        }
    }
    // Hashed lookups: a culture may hold many translations and entities.
    let before = previous.map(Culture::translations).unwrap_or_default();
    let before: HashSet<&ObjectTranslation> = before.iter().collect();
    for t in culture.translations() {
        if translation_target_exists(model, &t.target) || before.contains(&t) {
            continue;
        }
        return Err(CommandError::Rejected(format!(
            "culture '{}': the model has no {}",
            culture.name,
            t.target.label()
        )));
    }
    let before = previous.map(Culture::synonym_entities).unwrap_or_default();
    let before: HashMap<&str, &SynonymEntity> =
        before.iter().map(|e| (e.key.as_str(), e)).collect();
    for e in culture.synonym_entities() {
        let Some(target) = &e.target else {
            continue;
        };
        if synonym_target_exists(model, target) || before.get(e.key.as_str()) == Some(&&e) {
            continue;
        }
        return Err(CommandError::Rejected(format!(
            "culture '{}': the model has no {} for synonyms",
            culture.name,
            target.label()
        )));
    }
    Ok(())
}

/// Whether `model` has the table, or the column, measure or hierarchy of
/// it, that a linguistic-schema entity binds to.
#[must_use]
pub fn synonym_target_exists(model: &Model, target: &SynonymTarget) -> bool {
    model
        .table(&target.table)
        .is_some_and(|t| match &target.field {
            None => true,
            Some(f) => t.column(f).is_some() || t.measure(f).is_some() || t.hierarchy(f).is_some(),
        })
}

/// Snapshots of the cultures `edit` changes (it returns whether it did),
/// for a [`super::ReplaceObjects`] that keeps their name-matched
/// translations in step with a rename or delete.
pub(super) fn culture_snapshots(
    model: &Model,
    mut edit: impl FnMut(&mut Culture) -> bool,
) -> Vec<Snapshot> {
    model
        .cultures
        .iter()
        .filter_map(|c| {
            let mut c = c.clone();
            edit(&mut c).then_some(Snapshot::Culture(c))
        })
        .collect()
}

/// Gives an unassigned culture ID a fresh one; an assigned ID must not be
/// used by any object other than `replacing`.
fn assign_id(
    doc: &mut Document,
    culture: &mut Culture,
    replacing: Option<ObjectId>,
) -> Result<(), CommandError> {
    if culture.id.is_assigned() {
        if Some(culture.id) != replacing && doc.locate(culture.id).is_some() {
            return Err(CommandError::Rejected(format!(
                "culture '{}': ID {} is in use",
                culture.name, culture.id
            )));
        }
    } else {
        culture.id = doc.ids.next_id();
    }
    doc.ids.reserve_through(culture.id);
    Ok(())
}

/// Adds a culture. It gets a fresh ID (unless assigned and unused, as on
/// redo). The name must be a culture name no other culture uses; its
/// translations must name objects of the model.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateCulture {
    pub culture: Culture,
    /// Position among the model's cultures; `None` (or past the end)
    /// appends.
    pub index: Option<usize>,
}

impl CreateCulture {
    /// The ID the culture gets when this command is applied to `doc` now
    /// (with an unassigned ID).
    pub fn created_id(doc: &Document) -> ObjectId {
        doc.ids.peek()
    }
}

impl Command for CreateCulture {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        check_culture(model(doc)?, ObjectId::UNASSIGNED, &self.culture, None)?;
        let mut culture = self.culture.clone();
        assign_id(doc, &mut culture, None)?;
        let id = culture.id;
        let cultures = &mut model_mut(doc)?.cultures;
        let index = self.index.map_or(cultures.len(), |i| i.min(cultures.len()));
        cultures.insert(index, culture);
        Ok(Applied::new(
            DeleteCulture { culture: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("New culture '{}'", self.culture.name)
    }
}

/// Removes a culture with its translations; undo puts it back where it
/// was, ID included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteCulture {
    pub culture: ObjectId,
}

impl Command for DeleteCulture {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Culture { culture: c } =
            expect_kind(doc, self.culture, ObjectKind::Culture)?
        else {
            return Err(CommandError::NotFound(self.culture));
        };
        let cultures = &mut model_mut(doc)?.cultures;
        if c >= cultures.len() {
            return Err(CommandError::NotFound(self.culture));
        }
        let culture = cultures.remove(c);
        Ok(Applied::new(
            RestoreCulture { culture, index: c },
            vec![ChangeEvent::ObjectRemoved { id: self.culture }],
        ))
    }

    fn label(&self) -> String {
        "Delete culture".to_owned()
    }
}

/// Inverse of [`DeleteCulture`]: puts the culture back as it was, ID
/// included, without re-validating it.
#[derive(Debug, Clone, PartialEq)]
struct RestoreCulture {
    culture: Culture,
    index: usize,
}

impl Command for RestoreCulture {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let mut culture = self.culture.clone();
        if !culture.id.is_assigned() {
            return Err(CommandError::Rejected(format!(
                "cannot restore culture '{}' without its ID",
                culture.name
            )));
        }
        assign_id(doc, &mut culture, None)?;
        let id = culture.id;
        let cultures = &mut model_mut(doc)?.cultures;
        cultures.insert(self.index.min(cultures.len()), culture);
        Ok(Applied::new(
            DeleteCulture { culture: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Restore culture '{}'", self.culture.name)
    }
}

/// Replaces a culture (same ID) as one exactly reversible step: its name,
/// translations, linguistic metadata, annotations and unknown properties.
/// A changed name must be a culture name no other culture uses; new or
/// changed translations must name objects of the model.
#[derive(Debug, Clone, PartialEq)]
pub struct SetCulture {
    pub culture: Culture,
    /// Undo-menu label, e.g. `Edit translation`.
    pub label: String,
}

impl Command for SetCulture {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let (c, old) = current(doc, self.culture.id)?;
        check_culture(model(doc)?, old.id, &self.culture, Some(&old))?;
        swap_culture(doc, c, old, self.culture.clone(), &self.label)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Inverse of [`SetCulture`]: puts a culture value back without
/// re-validating it.
#[derive(Debug, Clone, PartialEq)]
struct SwapCulture {
    culture: Culture,
    label: String,
}

impl Command for SwapCulture {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let (c, old) = current(doc, self.culture.id)?;
        swap_culture(doc, c, old, self.culture.clone(), &self.label)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// The index and value of culture `id`.
fn current(doc: &Document, id: ObjectId) -> Result<(usize, Culture), CommandError> {
    let ObjectPath::Culture { culture: c } = expect_kind(doc, id, ObjectKind::Culture)? else {
        return Err(CommandError::NotFound(id));
    };
    let old = model(doc)?
        .cultures
        .get(c)
        .cloned()
        .ok_or(CommandError::NotFound(id))?;
    Ok((c, old))
}

/// Replaces culture `c` (currently `old`) with `culture`; the inverse swaps
/// `old` back.
fn swap_culture(
    doc: &mut Document,
    c: usize,
    old: Culture,
    mut culture: Culture,
    label: &str,
) -> Result<Applied, CommandError> {
    let id = old.id;
    assign_id(doc, &mut culture, Some(id))?;
    let mut events = Vec::new();
    if old.name != culture.name {
        events.push(ChangeEvent::ObjectRenamed {
            id,
            old: old.name.clone(),
            new: culture.name.clone(),
        });
    } else if old != culture {
        events.push(ChangeEvent::ObjectChanged { id });
    }
    let slot = model_mut(doc)?
        .cultures
        .get_mut(c)
        .ok_or(CommandError::NotFound(id))?;
    *slot = culture;
    Ok(Applied::new(
        SwapCulture {
            culture: old,
            label: label.to_owned(),
        },
        events,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::History;
    use crate::semantic::{Level, MemberShape, TranslationProperty};
    use crate::test_support::sample_document;

    fn cultures(doc: &Document) -> &[Culture] {
        &doc.model.as_ref().unwrap().cultures
    }

    fn caption(target: &TranslationTarget, value: &str, shape: MemberShape) -> Culture {
        let mut c = Culture {
            name: "pt-PT".into(),
            ..Culture::default()
        };
        c.set_translation(
            target,
            TranslationProperty::Caption,
            Some(value),
            shape,
            "Model",
        );
        c
    }

    #[test]
    fn culture_names_are_language_tags() {
        for ok in ["en-US", "pt-PT", "de", "zh-Hans-CN", "es-419"] {
            assert!(is_valid_culture_name(ok), "{ok}");
        }
        for bad in ["", "e", "english", "en_US", "en-", "-US", "en-US!", "1a-US"] {
            assert!(!is_valid_culture_name(bad), "{bad}");
        }
    }

    #[test]
    fn create_set_delete_undo_exactly() {
        let mut doc = sample_document();
        let before = doc.clone();
        let mut history = History::new();
        let id = CreateCulture::created_id(&doc);
        let region = TranslationTarget::member(TranslationKind::Column, "Stores", "Region");
        history
            .execute(
                &mut doc,
                CreateCulture {
                    culture: Culture {
                        name: "pt-PT".into(),
                        ..Culture::default()
                    },
                    index: None,
                },
            )
            .unwrap();
        assert_eq!(doc.locate(id), Some(ObjectPath::Culture { culture: 0 }));
        let created = doc.clone();
        let mut changed = cultures(&doc)[0].clone();
        changed.set_translation(
            &region,
            TranslationProperty::Caption,
            Some("Região"),
            MemberShape::Tmdl,
            "Model",
        );
        let events = history
            .execute(
                &mut doc,
                SetCulture {
                    culture: changed,
                    label: "Edit translation".into(),
                },
            )
            .unwrap();
        assert_eq!(events, vec![ChangeEvent::ObjectChanged { id }]);
        assert_eq!(
            cultures(&doc)[0].caption(&region).as_deref(),
            Some("Região")
        );
        let set = doc.clone();
        history
            .execute(&mut doc, DeleteCulture { culture: id })
            .unwrap();
        assert!(cultures(&doc).is_empty());
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, set.model);
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, created.model);
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(&mut doc).unwrap();
        history.redo(&mut doc).unwrap();
        history.redo(&mut doc).unwrap();
        assert!(cultures(&doc).is_empty());
    }

    #[test]
    fn rejects_bad_names_duplicates_and_missing_objects() {
        let mut doc = sample_document();
        let region = TranslationTarget::member(TranslationKind::Column, "Stores", "Region");
        CreateCulture {
            culture: caption(&region, "Região", MemberShape::Tmdl),
            index: None,
        }
        .apply(&mut doc)
        .unwrap();
        let before = doc.clone();
        let mut dup = caption(&region, "x", MemberShape::Tmdl);
        dup.name = "PT-pt".into();
        assert!(matches!(
            CreateCulture {
                culture: dup,
                index: None
            }
            .apply(&mut doc),
            Err(CommandError::NameConflict { .. })
        ));
        let bad = Culture {
            name: "Portuguese".into(),
            ..Culture::default()
        };
        assert!(
            CreateCulture {
                culture: bad,
                index: None
            }
            .apply(&mut doc)
            .is_err()
        );
        let mut missing = caption(
            &TranslationTarget::member(TranslationKind::Measure, "Stores", "Nope"),
            "x",
            MemberShape::Tmsl,
        );
        missing.name = "de-DE".into();
        let err = CreateCulture {
            culture: missing,
            index: None,
        }
        .apply(&mut doc)
        .unwrap_err();
        assert!(matches!(err, CommandError::Rejected(_)), "{err:?}");
        assert_eq!(doc.model, before.model);
    }

    fn id_of(doc: &Document, table: &str, member: Option<(TranslationKind, &str)>) -> ObjectId {
        let t = doc.model.as_ref().unwrap().table(table).unwrap();
        match member {
            None => t.id,
            Some((TranslationKind::Column, n)) => t.column(n).unwrap().id,
            Some((TranslationKind::Measure, n)) => t.measure(n).unwrap().id,
            Some((_, n)) => t.hierarchy(n).unwrap().id,
        }
    }

    fn labels(doc: &Document) -> Vec<(String, Option<String>)> {
        cultures(doc)[0]
            .translations()
            .into_iter()
            .map(|t| (t.target.label(), t.caption))
            .collect()
    }

    /// Runs `command`, checks the translations afterwards, then undoes it
    /// and checks the model is back as it was.
    fn check(doc: &mut Document, command: impl Command + 'static, expected: &[(&str, &str)]) {
        let expected: Vec<(String, Option<String>)> = expected
            .iter()
            .map(|(l, c)| ((*l).to_owned(), Some((*c).to_owned())))
            .collect();
        let before = doc.clone();
        let mut history = History::new();
        history.execute(doc, command).unwrap();
        assert_eq!(labels(doc), expected);
        history.undo(doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(doc).unwrap();
        assert_eq!(labels(doc), expected);
        history.undo(doc).unwrap();
    }

    #[test]
    fn renames_and_deletes_keep_translations_in_step_and_undo_exactly() {
        use crate::command::{
            DeleteColumn, DeleteHierarchy, DeleteMeasure, DeleteTable, LevelUpdate, MoveMeasure,
            RenameColumn, RenameMeasure, RenameTable, UpdateHierarchy,
        };
        for shape in [MemberShape::Tmdl, MemberShape::Tmsl] {
            let mut doc = sample_document();
            let level = doc
                .model
                .as_ref()
                .unwrap()
                .table("Stores")
                .unwrap()
                .hierarchy("Geography")
                .and_then(|h| h.levels.first())
                .map(|l: &Level| l.name.clone())
                .unwrap();
            let mut c = Culture {
                name: "pt-PT".into(),
                ..Culture::default()
            };
            for (target, value) in [
                (TranslationTarget::table("Stores"), "Lojas"),
                (
                    TranslationTarget::member(TranslationKind::Column, "Stores", "Sales Status"),
                    "Região",
                ),
                (
                    TranslationTarget::member(TranslationKind::Measure, "Stores", "Store Count"),
                    "Contagem",
                ),
                (
                    TranslationTarget::member(TranslationKind::Hierarchy, "Stores", "Geography"),
                    "Geografia",
                ),
                (
                    TranslationTarget::level("Stores", "Geography", &level),
                    "Nível",
                ),
            ] {
                c.set_translation(
                    &target,
                    TranslationProperty::Caption,
                    Some(value),
                    shape,
                    "Model",
                );
            }
            CreateCulture {
                culture: c,
                index: None,
            }
            .apply(&mut doc)
            .unwrap();
            let l = format!("level '{level}' of 'Stores'[Geography]");
            let all = [
                ("table 'Stores'", "Lojas"),
                ("column 'Stores'[Sales Status]", "Região"),
                ("measure 'Stores'[Store Count]", "Contagem"),
                ("hierarchy 'Stores'[Geography]", "Geografia"),
                (l.as_str(), "Nível"),
            ];
            let table = id_of(&doc, "Stores", None);
            let shops = format!("level '{level}' of 'Shops'[Geography]");
            check(
                &mut doc,
                RenameTable {
                    table,
                    new_name: "Shops".into(),
                },
                &[
                    ("table 'Shops'", "Lojas"),
                    ("column 'Shops'[Sales Status]", "Região"),
                    ("measure 'Shops'[Store Count]", "Contagem"),
                    ("hierarchy 'Shops'[Geography]", "Geografia"),
                    (shops.as_str(), "Nível"),
                ],
            );
            let column = id_of(
                &doc,
                "Stores",
                Some((TranslationKind::Column, "Sales Status")),
            );
            let mut e = all;
            e[1].0 = "column 'Stores'[Area]";
            check(
                &mut doc,
                RenameColumn {
                    column,
                    new_name: "Area".into(),
                },
                &e,
            );
            let measure = id_of(
                &doc,
                "Stores",
                Some((TranslationKind::Measure, "Store Count")),
            );
            let mut e = all;
            e[2].0 = "measure 'Stores'[Shops]";
            check(
                &mut doc,
                RenameMeasure {
                    measure,
                    new_name: "Shops".into(),
                },
                &e,
            );
            let hierarchy = id_of(
                &doc,
                "Stores",
                Some((TranslationKind::Hierarchy, "Geography")),
            );
            let level_id = doc
                .model
                .as_ref()
                .unwrap()
                .table("Stores")
                .unwrap()
                .hierarchy("Geography")
                .and_then(|h| h.levels.first())
                .map(|l| l.id)
                .unwrap();
            let mut e = all;
            e[3].0 = "hierarchy 'Stores'[Places]";
            e[4].0 = "level 'Top' of 'Stores'[Places]";
            let levels = doc
                .model
                .as_ref()
                .unwrap()
                .table("Stores")
                .unwrap()
                .hierarchy("Geography")
                .unwrap()
                .levels
                .iter()
                .map(|l| LevelUpdate {
                    level: Some(l.id),
                    name: (l.id == level_id).then(|| "Top".to_owned()),
                    ..LevelUpdate::default()
                })
                .collect();
            check(
                &mut doc,
                UpdateHierarchy {
                    hierarchy,
                    name: Some("Places".into()),
                    description: None,
                    display_folder: None,
                    is_hidden: None,
                    levels: Some(levels),
                },
                &e,
            );
            check(
                &mut doc,
                DeleteMeasure { measure },
                &[all[0], all[1], all[3], all[4]],
            );
            check(&mut doc, DeleteHierarchy { hierarchy }, &all[..3]);
            check(
                &mut doc,
                DeleteColumn { column },
                &[all[0], all[2], all[3], all[4]],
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
                    all[0],
                    all[1],
                    all[3],
                    all[4],
                    ("measure 'Unknown Store Orders'[Store Count]", "Contagem"),
                ],
            );
            check(&mut doc, DeleteTable { table }, &[]);
        }
    }

    #[test]
    fn renames_and_deletes_keep_synonyms_in_step_and_undo_exactly() {
        use crate::command::{
            DeleteColumn, DeleteMeasure, DeleteTable, MoveMeasure, RenameColumn, RenameMeasure,
            RenameTable,
        };
        let mut doc = sample_document();
        let mut c = Culture {
            name: "en-US".into(),
            ..Culture::default()
        };
        for (target, term) in [
            (SynonymTarget::table("Stores"), "shops"),
            (SynonymTarget::field("Stores", "Sales Status"), "status"),
            (SynonymTarget::field("Stores", "Store Count"), "outlets"),
        ] {
            c.set_synonyms(&target, &[term.to_owned()], MemberShape::Tmdl)
                .unwrap();
        }
        CreateCulture {
            culture: c,
            index: None,
        }
        .apply(&mut doc)
        .unwrap();
        let targets = |doc: &Document| -> Vec<String> {
            cultures(doc)[0]
                .synonym_entities()
                .iter()
                .filter_map(|e| e.target.as_ref().map(SynonymTarget::label))
                .collect()
        };
        let run = |doc: &mut Document, command: Box<dyn Command>, expected: &[&str]| {
            let before = doc.clone();
            let mut history = History::new();
            history.execute_boxed(doc, command).unwrap();
            assert_eq!(targets(doc), expected);
            history.undo(doc).unwrap();
            assert_eq!(doc.model, before.model);
        };
        let table = id_of(&doc, "Stores", None);
        let column = id_of(
            &doc,
            "Stores",
            Some((TranslationKind::Column, "Sales Status")),
        );
        let measure = id_of(
            &doc,
            "Stores",
            Some((TranslationKind::Measure, "Store Count")),
        );
        let unknown = id_of(&doc, "Unknown Store Orders", None);
        let all = [
            "table 'Stores'",
            "'Stores'[Sales Status]",
            "'Stores'[Store Count]",
        ];
        run(
            &mut doc,
            Box::new(RenameTable {
                table,
                new_name: "Shops".into(),
            }),
            &[
                "table 'Shops'",
                "'Shops'[Sales Status]",
                "'Shops'[Store Count]",
            ],
        );
        run(
            &mut doc,
            Box::new(RenameColumn {
                column,
                new_name: "Area".into(),
            }),
            &[all[0], "'Stores'[Area]", all[2]],
        );
        run(
            &mut doc,
            Box::new(RenameMeasure {
                measure,
                new_name: "Outlets".into(),
            }),
            &[all[0], all[1], "'Stores'[Outlets]"],
        );
        run(
            &mut doc,
            Box::new(MoveMeasure {
                measure,
                table: unknown,
                index: None,
            }),
            &[all[0], all[1], "'Unknown Store Orders'[Store Count]"],
        );
        run(&mut doc, Box::new(DeleteMeasure { measure }), &all[..2]);
        run(
            &mut doc,
            Box::new(DeleteColumn { column }),
            &[all[0], all[2]],
        );
        run(&mut doc, Box::new(DeleteTable { table }), &[]);

        // A new entity must bind an object of the model.
        let mut missing = cultures(&doc)[0].clone();
        missing
            .set_synonyms(
                &SynonymTarget::field("Stores", "Nope"),
                &["x".to_owned()],
                MemberShape::Tmdl,
            )
            .unwrap();
        let err = SetCulture {
            culture: missing,
            label: "Edit synonyms".into(),
        }
        .apply(&mut doc)
        .unwrap_err();
        assert!(matches!(err, CommandError::Rejected(_)), "{err:?}");
    }

    /// Edits, renames and deletes stay linear in the size of the metadata
    /// (Desktop writes one entity per table, column and measure; a file may
    /// hold many more).
    #[test]
    fn large_linguistic_metadata_edits_quickly() {
        use crate::command::{DeleteColumn, RenameTable};
        use std::fmt::Write as _;
        const ENTITIES: usize = 50_000;
        let mut text = String::from(
            "{\n  \"Version\": \"1.0.0\",\n  \"Language\": \"en-US\",\n  \"Entities\": {",
        );
        let mut relationships = String::new();
        for i in 0..ENTITIES {
            let sep = if i == 0 { "" } else { "," };
            // Leftovers of fields the model no longer has.
            write!(
                text,
                "{sep}\n    \"stores.f{i}\": {{ \"Definition\": {{ \"Binding\": \
                 {{ \"ConceptualEntity\": \"Stores\", \"ConceptualProperty\": \"F{i}\" }} }}, \
                 \"State\": \"Generated\", \"Terms\": [ {{ \"f{i}\": {{ \"State\": \"Generated\" }} }} ] }}"
            )
            .unwrap();
            if i < ENTITIES / 10 {
                write!(
                relationships,
                "{sep}\n    \"r{i}\": {{ \"Roles\": {{ \"a\": {{ \"Target\": {{ \"Entity\": \"stores.f{i}\" }} }} }} }}"
            )
            .unwrap();
            }
        }
        text.push_str(",\n    \"stores.sales_status\": { \"Definition\": { \"Binding\": { \"ConceptualEntity\": \"Stores\", \"ConceptualProperty\": \"Sales Status\" } }, \"State\": \"Generated\", \"Terms\": [ { \"status\": { \"State\": \"Generated\" } } ] }");
        write!(
            text,
            "\n  }},\n  \"Relationships\": {{{relationships}\n  }}\n}}"
        )
        .unwrap();

        let started = std::time::Instant::now();
        let mut doc = sample_document();
        CreateCulture {
            culture: Culture {
                name: "en-US".into(),
                ..Culture::default()
            },
            index: None,
        }
        .apply(&mut doc)
        .unwrap();
        doc.model.as_mut().unwrap().cultures[0].linguistic_metadata = Some(text);
        let mut history = History::new();
        let mut c = cultures(&doc)[0].clone();
        c.set_synonyms(
            &SynonymTarget::table("Stores"),
            &["shops".to_owned()],
            MemberShape::Tmdl,
        )
        .unwrap();
        history
            .execute(
                &mut doc,
                SetCulture {
                    culture: c,
                    label: "Edit synonyms".into(),
                },
            )
            .unwrap();
        let table = id_of(&doc, "Stores", None);
        history
            .execute(
                &mut doc,
                RenameTable {
                    table,
                    new_name: "Shops".into(),
                },
            )
            .unwrap();
        let column = id_of(
            &doc,
            "Shops",
            Some((TranslationKind::Column, "Sales Status")),
        );
        history.execute(&mut doc, DeleteColumn { column }).unwrap();
        let entities = cultures(&doc)[0].synonym_entities();
        assert_eq!(entities.len(), ENTITIES + 1);
        assert_eq!(
            entities[ENTITIES].target,
            Some(SynonymTarget::table("Shops"))
        );
        for _ in 0..3 {
            history.undo(&mut doc).unwrap();
        }
        let elapsed = started.elapsed();
        // About 9 s in a debug build; the former quadratic lookups took 43 s.
        assert!(elapsed.as_secs() < 30, "{elapsed:?}");
    }
}
