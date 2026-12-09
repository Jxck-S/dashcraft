//! Reversible commands for report pages, visuals, visual types and field wells.

use std::mem;

use super::snapshot::{ReplaceObjects, Snapshot};
use super::{Applied, ChangeEvent, Command, CommandError, expect_kind};
use crate::document::{Document, ObjectKind, ObjectPath};
use crate::ids::ObjectId;
use crate::names::names_eq;
use crate::query::FieldExpr;
use crate::report::{Page, Visual, VisualInteraction};
use crate::report_wells::{
    add_projection, change_visual_type, make_projection, move_projection, remove_projection,
    resolve_field_in_document,
};

const MAX_PAGES: usize = 10_000;
const MAX_VISUALS: usize = 10_000;

/// Adds a page to a report (`id` is assigned fresh; see [`Applied::events`]).
#[derive(Debug, Clone, PartialEq)]
pub struct AddPage {
    pub report: ObjectId,
    pub page: Page,
    pub index: Option<usize>,
}

impl Command for AddPage {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Report { report: r } = expect_kind(doc, self.report, ObjectKind::Report)?
        else {
            return Err(CommandError::NotFound(self.report));
        };
        let report = doc
            .reports
            .get(r)
            .ok_or(CommandError::NotFound(self.report))?;
        let page_count = report.pages.len();
        if page_count >= MAX_PAGES {
            return Err(CommandError::Rejected(format!(
                "a report has at most {MAX_PAGES} pages"
            )));
        }
        check_page_names(report, &self.page.name, &self.page.display_name, None)?;

        let mut page = self.page.clone();
        doc.assign_fresh_page_ids(&mut page);
        let id = page.id;
        let at = self.index.map_or(page_count, |i| i.min(page_count));
        doc.reports[r].pages.insert(at, page);
        Ok(Applied::new(
            DeletePage { page: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Add page '{}'", self.page.display_name)
    }
}

/// Renames a page's user-visible `display_name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenamePage {
    pub page: ObjectId,
    pub display_name: String,
}

impl Command for RenamePage {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Page { report: r, page: p } =
            expect_kind(doc, self.page, ObjectKind::Page)?
        else {
            return Err(CommandError::NotFound(self.page));
        };
        let report = doc
            .reports
            .get(r)
            .ok_or(CommandError::NotFound(self.page))?;
        let trimmed = self.display_name.trim();
        if trimmed.is_empty() {
            return Err(CommandError::InvalidName(self.display_name.clone()));
        }
        if let Some(conflict) = report
            .pages
            .iter()
            .find(|other| other.id != self.page && names_eq(&other.display_name, trimmed))
        {
            return Err(CommandError::NameConflict {
                name: trimmed.to_owned(),
                existing: format!("page '{}'", conflict.display_name),
            });
        }
        let slot = doc
            .reports
            .get_mut(r)
            .and_then(|rep| rep.pages.get_mut(p))
            .ok_or(CommandError::NotFound(self.page))?;
        let old = mem::replace(&mut slot.display_name, trimmed.to_owned());
        let events = if old != slot.display_name {
            vec![ChangeEvent::ObjectRenamed {
                id: self.page,
                old: old.clone(),
                new: slot.display_name.clone(),
            }]
        } else {
            Vec::new()
        };
        Ok(Applied::new(
            RenamePage {
                page: self.page,
                display_name: old,
            },
            events,
        ))
    }

    fn label(&self) -> String {
        format!("Rename page '{}'", self.display_name.trim())
    }
}

/// Removes a page from its report (refuses to delete the last remaining page).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletePage {
    pub page: ObjectId,
}

impl Command for DeletePage {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Page { report: r, page: p } =
            expect_kind(doc, self.page, ObjectKind::Page)?
        else {
            return Err(CommandError::NotFound(self.page));
        };
        let report = doc
            .reports
            .get_mut(r)
            .ok_or(CommandError::NotFound(self.page))?;
        if report.pages.len() <= 1 {
            return Err(CommandError::Rejected(
                "cannot delete the last page of a report".into(),
            ));
        }
        let page = report.pages.remove(p);
        let prev_active = report.active_page.clone();
        if report.active_page.as_deref() == Some(page.name.as_str()) {
            let next = report
                .pages
                .get(p.min(report.pages.len().saturating_sub(1)))
                .map(|pg| pg.name.clone());
            report.active_page = next;
        }
        Ok(Applied::new(
            RestorePage {
                report: report.id,
                page,
                index: p,
                active_page: prev_active,
            },
            vec![ChangeEvent::ObjectRemoved { id: self.page }],
        ))
    }

    fn label(&self) -> String {
        "Delete page".to_owned()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct RestorePage {
    report: ObjectId,
    page: Page,
    index: usize,
    active_page: Option<String>,
}

impl Command for RestorePage {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let id = self.page.id;
        if !id.is_assigned() || doc.locate(id).is_some() {
            return Err(CommandError::Rejected(format!(
                "cannot restore page '{}': its ID {id} is in use",
                self.page.display_name
            )));
        }
        let ObjectPath::Report { report: r } = expect_kind(doc, self.report, ObjectKind::Report)?
        else {
            return Err(CommandError::NotFound(self.report));
        };
        let report = &mut doc.reports[r];
        let at = self.index.min(report.pages.len());
        report.pages.insert(at, self.page.clone());
        report.active_page = self.active_page.clone();
        doc.ids.reserve_through(id);
        Ok(Applied::new(
            DeletePage { page: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Restore page '{}'", self.page.display_name)
    }
}

/// Adds a visual to a page (`id` is assigned fresh; see [`Applied::events`]).
#[derive(Debug, Clone, PartialEq)]
pub struct AddVisual {
    pub page: ObjectId,
    pub visual: Visual,
    pub index: Option<usize>,
}

impl Command for AddVisual {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Page { report: r, page: p } =
            expect_kind(doc, self.page, ObjectKind::Page)?
        else {
            return Err(CommandError::NotFound(self.page));
        };
        let page = doc
            .reports
            .get(r)
            .and_then(|rep| rep.pages.get(p))
            .ok_or(CommandError::NotFound(self.page))?;
        if page.visuals.len() >= MAX_VISUALS {
            return Err(CommandError::Rejected(format!(
                "a page has at most {MAX_VISUALS} visuals"
            )));
        }
        if !is_valid_pbir_name(&self.visual.name) {
            return Err(CommandError::InvalidName(self.visual.name.clone()));
        }
        if page.visual(&self.visual.name).is_some() {
            return Err(CommandError::NameConflict {
                name: self.visual.name.clone(),
                existing: format!(
                    "visual '{}' on page '{}'",
                    self.visual.name, page.display_name
                ),
            });
        }
        let at = self
            .index
            .map_or(page.visuals.len(), |i| i.min(page.visuals.len()));
        let mut visual = self.visual.clone();
        doc.assign_fresh_visual_ids(&mut visual);
        let id = visual.id;
        doc.reports[r].pages[p].visuals.insert(at, visual);
        Ok(Applied::new(
            DeleteVisual { visual: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Add '{}' visual", self.visual.visual_type)
    }
}

/// Removes a visual from its page along with interactions referencing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteVisual {
    pub visual: ObjectId,
}

impl Command for DeleteVisual {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let ObjectPath::Visual {
            report: r,
            page: p,
            visual: v,
        } = expect_kind(doc, self.visual, ObjectKind::Visual)?
        else {
            return Err(CommandError::NotFound(self.visual));
        };
        let page = doc
            .reports
            .get_mut(r)
            .and_then(|rep| rep.pages.get_mut(p))
            .ok_or(CommandError::NotFound(self.visual))?;
        let visual = page.visuals.remove(v);
        let mut removed_interactions = Vec::new();
        let mut kept = Vec::with_capacity(page.visual_interactions.len());
        for (idx, item) in page.visual_interactions.drain(..).enumerate() {
            if item.source == visual.name || item.target == visual.name {
                removed_interactions.push((idx, item));
            } else {
                kept.push(item);
            }
        }
        page.visual_interactions = kept;
        Ok(Applied::new(
            RestoreVisual {
                page: page.id,
                visual,
                index: v,
                interactions: removed_interactions,
            },
            vec![ChangeEvent::ObjectRemoved { id: self.visual }],
        ))
    }

    fn label(&self) -> String {
        "Delete visual".to_owned()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct RestoreVisual {
    page: ObjectId,
    visual: Visual,
    index: usize,
    interactions: Vec<(usize, VisualInteraction)>,
}

impl Command for RestoreVisual {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        let id = self.visual.id;
        if !id.is_assigned() || doc.locate(id).is_some() {
            return Err(CommandError::Rejected(format!(
                "cannot restore visual '{}': its ID {id} is in use",
                self.visual.name
            )));
        }
        let ObjectPath::Page { report: r, page: p } =
            expect_kind(doc, self.page, ObjectKind::Page)?
        else {
            return Err(CommandError::NotFound(self.page));
        };
        let page = &mut doc.reports[r].pages[p];
        let at = self.index.min(page.visuals.len());
        page.visuals.insert(at, self.visual.clone());
        for (idx, item) in &self.interactions {
            let pos = (*idx).min(page.visual_interactions.len());
            page.visual_interactions.insert(pos, item.clone());
        }
        doc.ids.reserve_through(id);
        Ok(Applied::new(
            DeleteVisual { visual: id },
            vec![ChangeEvent::ObjectAdded { id }],
        ))
    }

    fn label(&self) -> String {
        format!("Restore visual '{}'", self.visual.name)
    }
}

/// Changes a visual's `visualType`, pruning incompatible projections and sorts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeVisualType {
    pub visual: ObjectId,
    pub visual_type: String,
}

impl Command for ChangeVisualType {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        edit_visual(doc, self.visual, self.label(), |_, _, v| {
            change_visual_type(v, &self.visual_type)
        })
    }

    fn label(&self) -> String {
        format!("Change visual type to '{}'", self.visual_type)
    }
}

/// Binds a resolved model or report-measure field to a visual's data role.
#[derive(Debug, Clone, PartialEq)]
pub struct AddVisualField {
    pub visual: ObjectId,
    pub role: String,
    pub field: FieldExpr,
    pub index: Option<usize>,
}

impl Command for AddVisualField {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        edit_visual(doc, self.visual, self.label(), |d, report_idx, v| {
            let (canonical, _) =
                resolve_field_in_document(d, report_idx, &self.field).ok_or_else(|| {
                    CommandError::Rejected(format!(
                        "field {:?} not found in the semantic model",
                        self.field.query_ref().unwrap_or_default()
                    ))
                })?;
            add_projection(
                v,
                &self.role,
                make_projection(&self.role, canonical),
                self.index,
            )
        })
    }

    fn label(&self) -> String {
        format!("Add field to '{}'", self.role)
    }
}

/// Removes the `index`-th projection from `role`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveVisualField {
    pub visual: ObjectId,
    pub role: String,
    pub index: usize,
}

impl Command for RemoveVisualField {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        edit_visual(doc, self.visual, self.label(), |_, _, v| {
            remove_projection(v, &self.role, self.index).map(|_| ())
        })
    }

    fn label(&self) -> String {
        format!("Remove field from '{}'", self.role)
    }
}

/// Moves a bound projection within `role` or across to `to_role`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveVisualField {
    pub visual: ObjectId,
    pub role: String,
    pub index: usize,
    pub to_role: Option<String>,
    pub to_index: Option<usize>,
}

impl Command for MoveVisualField {
    fn apply(&self, doc: &mut Document) -> Result<Applied, CommandError> {
        edit_visual(doc, self.visual, self.label(), |_, _, v| {
            move_projection(
                v,
                &self.role,
                self.index,
                self.to_role.as_deref(),
                self.to_index,
            )
        })
    }

    fn label(&self) -> String {
        format!("Move field in '{}'", self.role)
    }
}

fn edit_visual(
    doc: &mut Document,
    visual_id: ObjectId,
    label: String,
    mutate: impl FnOnce(&Document, usize, &mut Visual) -> Result<(), CommandError>,
) -> Result<Applied, CommandError> {
    let ObjectPath::Visual {
        report,
        page,
        visual,
    } = expect_kind(doc, visual_id, ObjectKind::Visual)?
    else {
        return Err(CommandError::NotFound(visual_id));
    };
    let current = doc
        .reports
        .get(report)
        .and_then(|r| r.pages.get(page))
        .and_then(|p| p.visuals.get(visual))
        .ok_or(CommandError::NotFound(visual_id))?;
    let mut next = current.clone();
    mutate(doc, report, &mut next)?;
    ReplaceObjects {
        label,
        items: vec![Snapshot::Visual(next)],
    }
    .apply(doc)
}

/// Whether `name` can name a new PBIR page or visual: it becomes a folder name
/// on save, so 1 to 50 ASCII letters, digits, `_` or `-` (the PBIR schema's
/// `^[\w-]+$`, kept to ASCII), and not a reserved Windows device name.
pub fn is_valid_pbir_name(name: &str) -> bool {
    const RESERVED: &[&str] = &["CON", "PRN", "AUX", "NUL"];
    let reserved = RESERVED.iter().any(|r| r.eq_ignore_ascii_case(name))
        || (name.len() == 4
            && ["COM", "LPT"]
                .iter()
                .any(|p| name.get(..3).is_some_and(|h| h.eq_ignore_ascii_case(p)))
            && name.as_bytes().get(3).is_some_and(u8::is_ascii_digit));
    (1..=50).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !reserved
}

fn check_page_names(
    report: &crate::report::Report,
    name: &str,
    display_name: &str,
    skip: Option<ObjectId>,
) -> Result<(), CommandError> {
    if !is_valid_pbir_name(name) {
        return Err(CommandError::InvalidName(name.to_owned()));
    }
    let display_trimmed = display_name.trim();
    if display_trimmed.is_empty() {
        return Err(CommandError::InvalidName(display_name.to_owned()));
    }
    for p in &report.pages {
        if Some(p.id) == skip {
            continue;
        }
        if p.name == name {
            return Err(CommandError::NameConflict {
                name: name.to_owned(),
                existing: format!("page '{}'", p.name),
            });
        }
        if names_eq(&p.display_name, display_trimmed) {
            return Err(CommandError::NameConflict {
                name: display_trimmed.to_owned(),
                existing: format!("page '{}'", p.display_name),
            });
        }
    }
    Ok(())
}

// Inserted pages and visuals always get fresh IDs, also for nested objects, so a
// copied page or visual can never collide with an existing object.
impl Document {
    fn assign_fresh_page_ids(&mut self, page: &mut Page) {
        page.id = self.ids.next_id();
        for f in &mut page.filters {
            f.id = self.ids.next_id();
        }
        for v in &mut page.visuals {
            self.assign_fresh_visual_ids(v);
        }
    }

    fn assign_fresh_visual_ids(&mut self, visual: &mut Visual) {
        visual.id = self.ids.next_id();
        for f in &mut visual.filters {
            f.id = self.ids.next_id();
        }
    }
}
