//! Model view layout edits.

use super::{Applied, Command, CommandError};
use crate::diagram::DiagramLayout;
use crate::document::Document;

/// Replaces the document's Model view layouts (`diagramLayout.json`) as one
/// edit; `None` removes them. Layouts are not model objects, so no change
/// events are reported.
#[derive(Debug, Clone)]
pub struct SetDiagramLayout {
    pub layout: Option<DiagramLayout>,
    pub label: String,
}

impl SetDiagramLayout {
    pub fn new(layout: Option<DiagramLayout>, label: impl Into<String>) -> Self {
        Self {
            layout,
            label: label.into(),
        }
    }
}

impl Command for SetDiagramLayout {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let previous = std::mem::replace(&mut doc.diagram_layout, self.layout.clone());
        Ok(Applied::new(
            SetDiagramLayout {
                layout: previous,
                label: self.label.clone(),
            },
            Vec::new(),
        ))
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}
