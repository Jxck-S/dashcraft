// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The organization chart (`dashcraftOrgChart`): a hierarchy from id and
//! parent id columns drawn as a compact tidy tree (or with the leaves in
//! equal slots), top-down or left to right, each node a box with its label
//! and value, joined to its parent by elbow connectors.
//!
//! Roles: `id`, `parent` and `label` (columns) and `value` (a measure).
//! At most 1,000 nodes; a row whose id was already seen is skipped; a node
//! whose parent is unknown (or itself) is a root, and a cycle is broken at
//! its first node read. Formatting: `tree` (`levels`: depth shown, 0 for
//! all; `compact`; `leftToRight`), `nodes` (`fill`, `fontColor`,
//! `fontSize`, `showValues`), `links` (`color`, `width`).

use std::collections::BTreeMap;

use crate::scene::{Group, Paint, Rect, Stroke, TextAnchor};

use super::{Kit, key, value};

/// Most nodes read.
pub const MAX_NODES: usize = 1000;

/// One node of the tree.
#[derive(Debug, Clone, Default)]
pub struct Node {
    pub label: String,
    pub value: Option<f64>,
    pub parent: Option<usize>,
    pub kids: Vec<usize>,
    /// Its children in the tree (those not reached first from elsewhere).
    pub tree: Vec<usize>,
    pub depth: usize,
    /// Its children shown (none when collapsed by `levels`).
    pub shown: Vec<usize>,
    /// Its place across the levels, in slots.
    pub x: f64,
}

/// A forest: nodes, roots and the shown nodes in preorder.
#[derive(Debug, Default)]
pub struct Forest {
    pub nodes: Vec<Node>,
    pub roots: Vec<usize>,
    pub vis: Vec<usize>,
    /// Levels shown.
    pub depths: usize,
}

/// Builds the forest of `(id, parent, label, value)` rows: distinct ids in
/// order (at most [`MAX_NODES`]), each node a child of the node whose id is
/// its parent's; the tree from each root, then from each node a cycle kept
/// unreached; the nodes shown down to `levels` (0: all).
pub fn forest(rows: &[(String, String, String, Option<f64>)], levels: usize) -> Forest {
    let mut nodes: Vec<Node> = Vec::new();
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    let mut parents: Vec<&str> = Vec::new();
    for (id, parent, name, v) in rows {
        if nodes.len() >= MAX_NODES || id.is_empty() || index.contains_key(id.as_str()) {
            continue;
        }
        index.insert(id, nodes.len());
        parents.push(parent);
        nodes.push(Node {
            label: if name.is_empty() {
                id.clone()
            } else {
                name.clone()
            },
            value: *v,
            ..Node::default()
        });
    }
    for (i, p) in parents.iter().enumerate() {
        if let Some(&p) = index.get(p)
            && p != i
        {
            if let Some(n) = nodes.get_mut(i) {
                n.parent = Some(p);
            }
            if let Some(n) = nodes.get_mut(p) {
                n.kids.push(i);
            }
        }
    }
    let mut seen = vec![false; nodes.len()];
    let mut roots: Vec<usize> = Vec::new();
    for pass in 0..2 {
        for i in 0..nodes.len() {
            let has_parent = nodes.get(i).is_some_and(|n| n.parent.is_some());
            if seen.get(i).copied().unwrap_or(true) || (pass == 0 && has_parent) {
                continue;
            }
            roots.push(i);
            if let Some(s) = seen.get_mut(i) {
                *s = true;
            }
            let mut stack = vec![i];
            while let Some(n) = stack.pop() {
                let Some((kids, depth)) = nodes.get(n).map(|node| (node.kids.clone(), node.depth))
                else {
                    continue;
                };
                let mut fresh = Vec::new();
                for k in kids {
                    if seen.get(k) == Some(&false) {
                        if let Some(s) = seen.get_mut(k) {
                            *s = true;
                        }
                        if let Some(kn) = nodes.get_mut(k) {
                            kn.depth = depth + 1;
                        }
                        fresh.push(k);
                    }
                }
                stack.extend(fresh.iter().rev());
                if let Some(node) = nodes.get_mut(n) {
                    node.tree = fresh;
                }
            }
        }
    }
    let mut vis: Vec<usize> = Vec::new();
    let mut stack: Vec<usize> = roots.iter().rev().copied().collect();
    let mut depths = 0_usize;
    while let Some(n) = stack.pop() {
        let Some(node) = nodes.get_mut(n) else {
            continue;
        };
        vis.push(n);
        depths = depths.max(node.depth + 1);
        let open = levels == 0 || node.depth + 1 < levels;
        node.shown = if open { node.tree.clone() } else { Vec::new() };
        stack.extend(node.shown.iter().rev());
    }
    Forest {
        nodes,
        roots,
        vis,
        depths,
    }
}

/// Places the subtrees of `list` left to right, each as far left as its
/// contour allows: one unit between any two nodes of a level. `lc` and
/// `rc` are each subtree's left and right contours (by depth below its
/// root, relative to the root); `off` gets each root's place, relative to
/// the first. Returns the merged contours.
fn place(
    list: &[usize],
    lc: &[Vec<f64>],
    rc: &[Vec<f64>],
    off: &mut [f64],
) -> (Vec<f64>, Vec<f64>) {
    let mut left: Vec<f64> = Vec::new();
    let mut right: Vec<f64> = Vec::new();
    let empty: Vec<f64> = Vec::new();
    for (i, &k) in list.iter().enumerate() {
        let l = lc.get(k).unwrap_or(&empty);
        let r = rc.get(k).unwrap_or(&empty);
        let mut s = 0.0;
        if i > 0 {
            for (d, (a, b)) in right.iter().zip(l).enumerate() {
                let need = a + 1.0 - b;
                s = if d == 0 { need } else { f64::max(s, need) };
            }
        }
        if let Some(o) = off.get_mut(k) {
            *o = s;
        }
        for (d, v) in r.iter().enumerate() {
            match right.get_mut(d) {
                Some(x) => *x = s + v,
                None => right.push(s + v),
            }
        }
        let start = left.len();
        for v in l.iter().skip(start) {
            left.push(s + v);
        }
    }
    (left, right)
}

impl Forest {
    /// The compact tidy tree: children before parents, each node's
    /// children placed by [`place`] and the node at the middle of its first
    /// and last child, then the roots placed the same way. Sets every shown
    /// node's `x` (the leftmost 0) and returns the width in slots.
    pub fn tidy(&mut self) -> f64 {
        let n = self.nodes.len();
        let mut lc: Vec<Vec<f64>> = vec![Vec::new(); n];
        let mut rc: Vec<Vec<f64>> = vec![Vec::new(); n];
        let mut off: Vec<f64> = vec![0.0; n];
        for &i in self.vis.iter().rev() {
            let Some(kids) = self.nodes.get(i).map(|node| node.shown.clone()) else {
                continue;
            };
            let (l, r) = if kids.is_empty() {
                (vec![0.0], vec![0.0])
            } else {
                let (l, r) = place(&kids, &lc, &rc, &mut off);
                let at = |k: Option<&usize>| k.and_then(|k| off.get(*k)).copied().unwrap_or(0.0);
                let mid = (at(kids.first()) + at(kids.last())) / 2.0;
                for k in &kids {
                    if let Some(o) = off.get_mut(*k) {
                        *o -= mid;
                    }
                }
                (
                    std::iter::once(0.0)
                        .chain(l.iter().map(|v| v - mid))
                        .collect(),
                    std::iter::once(0.0)
                        .chain(r.iter().map(|v| v - mid))
                        .collect(),
                )
            };
            if let Some(x) = lc.get_mut(i) {
                *x = l;
            }
            if let Some(x) = rc.get_mut(i) {
                *x = r;
            }
        }
        place(&self.roots, &lc, &rc, &mut off);
        for &i in &self.roots {
            if let (Some(node), Some(o)) = (self.nodes.get_mut(i), off.get(i)) {
                node.x = *o;
            }
        }
        for &i in &self.vis {
            let Some((x, kids)) = self.nodes.get(i).map(|node| (node.x, node.shown.clone())) else {
                continue;
            };
            for k in kids {
                if let (Some(kn), Some(o)) = (self.nodes.get_mut(k), off.get(k)) {
                    kn.x = x + o;
                }
            }
        }
        self.normalise()
    }

    /// The visible leaves in equal slots, left to right, each parent at the
    /// middle of its first and last child; returns the width in slots.
    pub fn slots(&mut self) -> f64 {
        let mut leaves = 0_usize;
        for &i in &self.vis {
            if let Some(node) = self.nodes.get_mut(i)
                && node.shown.is_empty()
            {
                node.x = leaves as f64;
                leaves += 1;
            }
        }
        for &i in self.vis.iter().rev() {
            let x_of = |k: Option<&usize>| k.and_then(|k| self.nodes.get(*k)).map_or(0.0, |n| n.x);
            let (first, last) = match self.nodes.get(i) {
                Some(node) if !node.shown.is_empty() => {
                    (x_of(node.shown.first()), x_of(node.shown.last()))
                }
                _ => continue,
            };
            if let Some(node) = self.nodes.get_mut(i) {
                node.x = (first + last) / 2.0;
            }
        }
        self.normalise()
    }

    fn normalise(&mut self) -> f64 {
        let xs = || {
            self.vis
                .iter()
                .filter_map(|i| self.nodes.get(*i))
                .map(|n| n.x)
        };
        let lo = xs().fold(f64::INFINITY, f64::min);
        let hi = xs().fold(f64::NEG_INFINITY, f64::max);
        if !(lo.is_finite() && hi.is_finite()) {
            return 1.0;
        }
        for &i in &self.vis {
            if let Some(node) = self.nodes.get_mut(i) {
                node.x -= lo;
            }
        }
        hi - lo + 1.0
    }
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let Some(ic) = k.col("id") else {
        return false;
    };
    let (pc, lc, vc) = (k.col("parent"), k.col("label"), k.col("value"));
    let rows: Vec<(String, String, String, Option<f64>)> = k
        .rows(MAX_NODES * 4)
        .map(|r| (key(r, Some(ic)), key(r, pc), key(r, lc), value(r, vc)))
        .collect();
    let levels = k.num("tree", "levels", 0.0, 0.0, 20.0).floor() as usize;
    let mut f = forest(&rows, levels);
    if f.vis.is_empty() {
        return false;
    }
    let units = if k.flag("tree", "compact", true) {
        f.tidy()
    } else {
        f.slots()
    };
    let ltr = k.flag("tree", "leftToRight", false);
    const PAD: f64 = 4.0;
    let (aw, ah) = (k.w - 2.0 * PAD, k.h - 2.0 * PAD);
    if aw < 8.0 || ah < 8.0 {
        return true;
    }
    let (across, along) = if ltr { (ah, aw) } else { (aw, ah) };
    let slot = across / units.max(1.0);
    let lh = along / f.depths.max(1) as f64;
    let (bw, bh) = if ltr {
        ((lh * 0.75).min(160.0), (slot * 0.85).min(44.0))
    } else {
        ((slot * 0.85).min(160.0), (lh * 0.6).min(44.0))
    };
    if bw < 2.0 || bh < 2.0 {
        return true;
    }
    let cx = |n: &Node| {
        if ltr {
            PAD + lh * n.depth as f64 + bw / 2.0
        } else {
            PAD + slot * (n.x + 0.5)
        }
    };
    let top = |n: &Node| {
        if ltr {
            PAD + slot * (n.x + 0.5) - bh / 2.0
        } else {
            PAD + lh * n.depth as f64
        }
    };
    let link = Stroke::new(
        k.color("links", "color", k.neutral()),
        k.num("links", "width", 1.0, 0.5, 10.0),
    );
    for &i in &f.vis {
        let Some(node) = f.nodes.get(i) else {
            continue;
        };
        if node.shown.is_empty() {
            continue;
        }
        let first = node.shown.first().and_then(|j| f.nodes.get(*j));
        let last = node.shown.last().and_then(|j| f.nodes.get(*j));
        if ltr {
            let right = cx(node) + bw / 2.0;
            let mx = right + (lh - bw) / 2.0;
            let my = |m: &Node| top(m) + bh / 2.0;
            g.line(right, my(node), mx, my(node), link.clone());
            if let (Some(a), Some(b)) = (first, last) {
                g.line(mx, my(a), mx, my(b), link.clone());
            }
            for kn in node.shown.iter().filter_map(|j| f.nodes.get(*j)) {
                g.line(mx, my(kn), cx(kn) - bw / 2.0, my(kn), link.clone());
            }
        } else {
            let mid = top(node) + bh + (lh - bh) / 2.0;
            g.line(cx(node), top(node) + bh, cx(node), mid, link.clone());
            if let (Some(a), Some(b)) = (first, last) {
                g.line(cx(a), mid, cx(b), mid, link.clone());
            }
            for kn in node.shown.iter().filter_map(|j| f.nodes.get(*j)) {
                g.line(cx(kn), mid, cx(kn), top(kn), link.clone());
            }
        }
    }
    let fill = k.color("nodes", "fill", k.data_color(0));
    let ink = k.color("nodes", "fontColor", k.bg());
    let size = k.num("nodes", "fontSize", 10.0, 6.0, 24.0);
    let style = k.style(size, ink);
    let small = k.style((size - 1.0).max(6.0), ink);
    let show_values = k.flag("nodes", "showValues", true);
    let most = f
        .nodes
        .iter()
        .filter_map(|n| n.value)
        .fold(0.0_f64, |m, v| m.max(v.abs()));
    for &i in &f.vis {
        let Some(node) = f.nodes.get(i) else {
            continue;
        };
        let (x, y) = (cx(node), top(node));
        g.rect(
            Rect::new(x - bw / 2.0, y, bw, bh),
            Some(Paint::solid(fill)),
            None,
        );
        let lh_text = style.line_height();
        if bh < lh_text {
            continue;
        }
        let name = k.fit(&node.label, &style, bw - 8.0);
        let shown_value = node
            .value
            .filter(|_| show_values && bh >= lh_text + small.line_height() + 2.0)
            .map(|v| k.fit(&k.label(v, most, vc), &small, bw - 8.0));
        match shown_value {
            Some(v) => {
                let total = lh_text + small.line_height();
                let y0 = y + (bh - total) / 2.0;
                k.text(g, x, y0 + style.ascent(), name, &style, TextAnchor::Middle);
                k.text(
                    g,
                    x,
                    y0 + lh_text + small.ascent(),
                    v,
                    &small,
                    TextAnchor::Middle,
                );
            }
            None => k.text_mid(g, x, y + bh / 2.0, name, &style, TextAnchor::Middle),
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(list: &[(&str, &str)]) -> Vec<(String, String, String, Option<f64>)> {
        list.iter()
            .map(|(id, p)| ((*id).to_owned(), (*p).to_owned(), String::new(), None))
            .collect()
    }

    #[test]
    fn the_tidy_tree_centres_parents_over_children() {
        let mut f = forest(
            &rows(&[("1", ""), ("2", "1"), ("3", "1"), ("4", "2"), ("5", "2")]),
            0,
        );
        assert_eq!(f.roots, vec![0]);
        assert_eq!(f.depths, 3);
        let width = f.tidy();
        let x: Vec<f64> = f.nodes.iter().map(|n| n.x).collect();
        assert_eq!(width, 2.5);
        // 4 and 5 one slot apart, 2 over them, 3 one slot right of 2, 1 over 2 and 3
        assert_eq!(x, vec![1.0, 0.5, 1.5, 0.0, 1.0]);
    }

    #[test]
    fn cycles_unknown_parents_and_levels() {
        // 1 → 2 → 1 is a cycle; 3's parent is unknown; 4 is its own parent
        let f = forest(
            &rows(&[("1", "2"), ("2", "1"), ("3", "x"), ("4", "4"), ("1", "")]),
            0,
        );
        assert_eq!(f.nodes.len(), 4);
        assert_eq!(f.roots, vec![2, 3, 0]);
        assert_eq!(f.vis.len(), 4);
        let f = forest(&rows(&[("1", ""), ("2", "1"), ("3", "2")]), 2);
        assert_eq!(f.vis, vec![0, 1]);
        let mut f = forest(&rows(&[("1", ""), ("2", "1"), ("3", "1")]), 0);
        assert_eq!(f.slots(), 2.0);
    }
}
