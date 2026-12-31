//! Slicers over several fields: their values as a tree, one level per
//! field.
//!
//! - Only the active `Values` projections are queried, as the report saved
//!   them. Without a saved expansion state (`expansionStates`) every queried
//!   level is open.
//! - Opening a row that has no queried children widens the query to the next
//!   field ([`query_drill`]), as a matrix does; the added level only opens
//!   under the rows the reader opened.
//! - Every visible row is a [`SlicerRowRef`]; the row's hit index is its
//!   place in [`super::SlicerLayout::tree_rows`], before scrolling.

use indexmap::IndexMap;
use pbi_model::Visual;
use serde::{Deserialize, Serialize};

use crate::dataview::{Categorical, CellValue};
use crate::query::{DrillState, is_slicer_type, slicer_fields};

use super::super::VisualCtx;
use super::super::matrix::Expansion;
use super::{Item, SlicerOptions, cell_label};

/// A visible row of a slicer over several fields.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlicerRowRef {
    /// Values from the first field down to this row's.
    pub path: Vec<CellValue>,
    /// Whether the row is open; `None` for a row of the last field, which
    /// has nothing to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
}

impl SlicerRowRef {
    /// The row's key in [`SlicerOptions::toggled`]: its labels from the first
    /// field down.
    pub fn key(&self) -> Vec<String> {
        self.path.iter().map(cell_label).collect()
    }
}

/// The levels to query for a slicer whose reader opened rows below its saved
/// ones; `None` when the saved levels hold them all. The query itself goes
/// down to the level of the selected values.
pub fn query_drill(visual: &Visual, opts: &SlicerOptions) -> Option<DrillState> {
    if !is_slicer_type(&visual.visual_type) {
        return None;
    }
    let all = visual.projections_for("Values").count();
    let saved = slicer_fields(visual).len();
    let opened = opts.toggled.iter().map(|path| path.len() + 1).max();
    let wanted = opened.unwrap_or(0).min(all);
    (wanted > saved).then(|| DrillState {
        first: 0,
        last: wanted - 1,
        path: Vec::new(),
    })
}

/// The visible rows of the tree and what each one stands for, for
/// `categories` with the category rows `items`. With a search text the rows
/// that match, the ones above them and the ones below them show, all open.
pub(super) fn rows(
    ctx: &VisualCtx<'_>,
    categories: &Categorical,
    items: &[Item],
    levels: usize,
    opts: &SlicerOptions,
) -> (Vec<Item>, Vec<SlicerRowRef>) {
    let shown = slicer_fields(ctx.visual)
        .len()
        .min(categories.categories.len());
    let mut tree = Tree {
        categories,
        items,
        levels,
        expansion: Expansion::of_slicer(ctx, shown, &opts.toggled),
        needle: opts.search.trim().to_lowercase(),
        rows: Vec::new(),
        refs: Vec::new(),
    };
    let all: Vec<usize> = (0..items.len()).collect();
    tree.add_level(&all, &mut Vec::new(), false);
    (tree.rows, tree.refs)
}

/// The tree while its rows are collected.
struct Tree<'a> {
    categories: &'a Categorical,
    /// One per category row.
    items: &'a [Item],
    /// Fields of the slicer, queried or not.
    levels: usize,
    expansion: Expansion,
    /// Search text in lower case.
    needle: String,
    rows: Vec<Item>,
    refs: Vec<SlicerRowRef>,
}

impl Tree<'_> {
    /// Adds the values of the category rows `of` at the level below `path`.
    /// `found`: a row above matches the search text.
    fn add_level(&mut self, of: &[usize], path: &mut Vec<String>, found: bool) {
        let depth = path.len();
        let Some(field) = self.categories.categories.get(depth) else {
            return;
        };
        let mut values: IndexMap<String, Vec<usize>> = IndexMap::new();
        for &row in of {
            let label = field.values.get(row).map(cell_label).unwrap_or_default();
            values.entry(label).or_default().push(row);
        }
        let queried = depth + 1 < self.categories.categories.len();
        for (label, below) in values {
            let searching = !self.needle.is_empty() && !found;
            let matches = searching && label.to_lowercase().contains(&self.needle);
            if searching && !matches && !(queried && self.finds_below(&below, depth + 1)) {
                continue;
            }
            path.push(label);
            let open = queried
                && if self.needle.is_empty() {
                    self.expansion.expanded(depth, path)
                } else {
                    !matches && !found
                };
            let row = self.item(&below, path, open);
            self.rows.push(row);
            self.refs.push(SlicerRowRef {
                path: self.path_of(&below, depth),
                open: (depth + 1 < self.levels).then_some(open),
            });
            if open {
                self.add_level(&below, path, matches || found);
            }
            path.pop();
        }
    }

    /// Whether a value of the category rows `of` at `depth` or deeper matches
    /// the search text.
    fn finds_below(&self, of: &[usize], depth: usize) -> bool {
        self.categories.categories.iter().skip(depth).any(|field| {
            of.iter()
                .filter_map(|&row| field.values.get(row))
                .any(|cell| cell_label(cell).to_lowercase().contains(&self.needle))
        })
    }

    /// The row labelled with the end of `path`, over the category rows
    /// `below`.
    fn item(&self, below: &[usize], path: &[String], open: bool) -> Item {
        let depth = path.len() - 1;
        let checked = below
            .iter()
            .filter(|&&row| self.items.get(row).is_some_and(|item| item.checked))
            .count();
        Item {
            index: self.rows.len(),
            label: path.last().cloned().unwrap_or_default(),
            checked: checked == below.len(),
            parent: (depth + 1 < self.levels).then_some(open),
            depth,
            partial: checked > 0 && checked < below.len(),
        }
    }

    /// The values of the first of the category rows `below` down to `depth`.
    fn path_of(&self, below: &[usize], depth: usize) -> Vec<CellValue> {
        let Some(&row) = below.first() else {
            return Vec::new();
        };
        self.categories
            .categories
            .iter()
            .take(depth + 1)
            .filter_map(|field| field.values.get(row).cloned())
            .collect()
    }
}
