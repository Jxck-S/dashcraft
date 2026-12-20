//! Model settings (M11.10): the model-level options Power BI Desktop shows in
//! Options → Current file and the model's Properties pane. Validation that
//! needs more than the document (known compatibility levels, the features a
//! level must cover, the cultures DashCraft can format) is the caller's.

use super::{Applied, ChangeEvent, Command, CommandError, model_mut};
use crate::document::Document;

/// Sets some of the model's settings as one edit: each `Some` field is set,
/// `None` fields are left alone. The inverse restores exactly the fields
/// this edit set (an absent culture or compatibility level comes back
/// absent), so unchanged files stay byte for byte.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SetModelSettings {
    /// `discourageImplicitMeasures`.
    pub discourage_implicit_measures: Option<bool>,
    /// `database.compatibilityLevel`; the model must have a database.
    pub compatibility_level: Option<Option<i64>>,
    /// The model's `culture`.
    pub culture: Option<Option<String>>,
    /// The model's `sourceQueryCulture`.
    pub source_query_culture: Option<Option<String>>,
}

impl SetModelSettings {
    /// Whether the edit sets nothing.
    pub fn is_empty(&self) -> bool {
        self.discourage_implicit_measures.is_none()
            && self.compatibility_level.is_none()
            && self.culture.is_none()
            && self.source_query_culture.is_none()
    }
}

impl Command for SetModelSettings {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let model = model_mut(doc)?;
        if self.compatibility_level.is_some() && model.database.is_none() {
            return Err(CommandError::Rejected(
                "the model has no database to hold a compatibility level".into(),
            ));
        }
        let mut inverse = SetModelSettings::default();
        let mut model_changed = false;
        if let Some(value) = self.discourage_implicit_measures {
            let previous = std::mem::replace(&mut model.discourage_implicit_measures, value);
            model_changed |= previous != value;
            inverse.discourage_implicit_measures = Some(previous);
        }
        if let Some(value) = &self.culture {
            let previous = std::mem::replace(&mut model.culture, value.clone());
            model_changed |= previous != *value;
            inverse.culture = Some(previous);
        }
        if let Some(value) = &self.source_query_culture {
            let previous = std::mem::replace(&mut model.source_query_culture, value.clone());
            model_changed |= previous != *value;
            inverse.source_query_culture = Some(previous);
        }
        let mut events = Vec::new();
        if model_changed {
            events.push(ChangeEvent::ObjectChanged { id: model.id });
        }
        if let (Some(value), Some(db)) = (self.compatibility_level, model.database.as_mut()) {
            let previous = std::mem::replace(&mut db.compatibility_level, value);
            if previous != value {
                events.push(ChangeEvent::ObjectChanged { id: db.id });
            }
            inverse.compatibility_level = Some(previous);
        }
        Ok(Applied::new(inverse, events))
    }

    fn label(&self) -> String {
        let mut parts = Vec::new();
        if let Some(on) = self.discourage_implicit_measures {
            parts.push(if on {
                "discourage implicit measures"
            } else {
                "allow implicit measures"
            });
        }
        if self.compatibility_level.is_some() {
            parts.push("compatibility level");
        }
        if self.culture.is_some() {
            parts.push("model culture");
        }
        if self.source_query_culture.is_some() {
            parts.push("source query culture");
        }
        match parts.as_slice() {
            [] => "Model settings".to_owned(),
            [one] => format!("Model settings: {one}"),
            _ => format!("Model settings: {}", parts.join(", ")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::History;

    #[test]
    fn only_given_settings_change_and_undo_restores_them() {
        let mut doc = crate::test_support::sample_document();
        let before = doc.clone();
        let mut history = History::new();
        let edit = SetModelSettings {
            discourage_implicit_measures: Some(true),
            compatibility_level: Some(Some(1702)),
            culture: Some(Some("de-DE".into())),
            source_query_culture: None,
        };
        assert_eq!(
            edit.label(),
            "Model settings: discourage implicit measures, compatibility level, model culture"
        );
        let result = history.execute(&mut doc, edit).unwrap();
        assert_eq!(result.len(), 2);
        let m = doc.model.as_ref().unwrap();
        assert!(m.discourage_implicit_measures);
        assert_eq!(m.compatibility_level(), Some(1702));
        assert_eq!(m.culture.as_deref(), Some("de-DE"));
        assert_eq!(
            m.source_query_culture,
            before.model.as_ref().unwrap().source_query_culture
        );
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.model, before.model);
        history.redo(&mut doc).unwrap();
        assert_eq!(
            doc.model.as_ref().unwrap().compatibility_level(),
            Some(1702)
        );
    }

    #[test]
    fn a_compatibility_level_needs_a_database() {
        let mut doc = crate::test_support::sample_document();
        doc.model.as_mut().unwrap().database = None;
        let before = doc.clone();
        let err = SetModelSettings {
            culture: Some(Some("fr-FR".into())),
            compatibility_level: Some(Some(1702)),
            ..SetModelSettings::default()
        }
        .apply(&mut doc)
        .unwrap_err();
        assert!(matches!(err, CommandError::Rejected(_)), "{err}");
        assert_eq!(doc, before);
    }
}
