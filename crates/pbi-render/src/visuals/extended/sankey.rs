// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The Sankey diagram (`dashcraftSankeyDiagram`): weighted links from a
//! source to a destination, through the row's steps when it has some (each
//! consecutive pair a link). Nodes sit in columns by their longest path
//! from a node without incoming links, their heights proportional to the
//! larger of their incoming and outgoing flows; links are ribbons between
//! cubic Bézier edges; the order within each column comes from a fixed
//! number of barycentre sweeps. A link that skips columns runs through a
//! waypoint in each column between its ends, ordered with the nodes, so it
//! passes between them. A link that closes a cycle is left out (the
//! lightest of the cycle) and counted in a note.
//!
//! Roles: `source`, `destination` and `steps` (columns), `weight` (a
//! measure). At most 3,000 rows, 100 nodes, 1,000 links, four steps and
//! 5,000 waypoints. Formatting: `nodes` (`width`, `padding`), `links`
//! (`colorBy`: source, destination or fixed; `fill`; `opacity`), `labels`
//! (`show`, `fontSize`, `color`).

use std::collections::BTreeMap;

use crate::scene::{Group, Paint, Rect, TextAnchor};

use super::{Kit, key, polygon, value};

/// Most link rows read.
pub const MAX_ROWS: usize = 3000;
/// Most distinct nodes.
pub const MAX_NODES: usize = 100;
/// Most distinct source and destination pairs.
pub const MAX_LINKS: usize = 1000;
/// Most steps between a row's source and destination.
pub const MAX_STEPS: usize = 4;
/// Most waypoints of links that skip columns (past it, a link goes
/// straight across).
pub const MAX_WAYPOINTS: usize = 5000;
/// Barycentre sweeps, each one left to right then right to left.
pub const SWEEPS: usize = 4;
/// Segments of each Bézier edge of a ribbon.
pub const STEPS: usize = 16;

/// A node, or a waypoint of a link that skips columns.
#[derive(Debug, Clone, Default)]
pub struct Node {
    pub name: String,
    pub inflow: f64,
    pub outflow: f64,
    pub col: usize,
    pub y: f64,
    pub h: f64,
}

impl Node {
    pub fn value(&self) -> f64 {
        self.inflow.max(self.outflow)
    }

    fn centre(&self) -> f64 {
        self.y + self.h / 2.0
    }
}

/// A link between two nodes.
#[derive(Debug, Clone, Default)]
pub struct Link {
    pub s: usize,
    pub t: usize,
    pub value: f64,
    /// False when it closes a cycle (not drawn).
    pub kept: bool,
    /// Its top edge's y at its source and at its destination.
    pub sy: f64,
    pub ty: f64,
    /// The nodes it runs through: its source, its waypoints, its
    /// destination.
    pub hops: Vec<usize>,
}

/// One column-to-next-column piece of a link.
#[derive(Debug, Clone, Copy)]
struct Seg {
    s: usize,
    t: usize,
    value: f64,
}

/// The nodes and links of the rows' paths.
#[derive(Debug, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    /// Real nodes (the first ones; waypoints follow).
    pub named: usize,
    /// Links left out because they close a cycle.
    pub broken: usize,
    pub ncols: usize,
    outs: Vec<Vec<usize>>,
    ins: Vec<Vec<usize>>,
}

/// A cubic Bézier coordinate at `t`.
fn bez(a: f64, b: f64, c: f64, d: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
}

/// Builds the graph of `(path, weight)` rows: each path's nodes in order
/// (a node past [`MAX_NODES`] ends it), each consecutive pair a link of the
/// row's weight; links are kept heaviest first, each unless it closes a
/// cycle with those kept (so a cycle loses its lightest link); the
/// columns are the longest paths from a node without incoming links.
pub fn graph(paths: &[(Vec<String>, f64)]) -> Graph {
    let mut g = Graph::default();
    let mut ix: BTreeMap<String, usize> = BTreeMap::new();
    let mut lix: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (path, v) in paths {
        if !(v.is_finite() && *v > 0.0) {
            continue;
        }
        let mut hops: Vec<usize> = Vec::new();
        for name in path {
            let i = match ix.get(name) {
                Some(&i) => i,
                None if g.nodes.len() < MAX_NODES => {
                    ix.insert(name.clone(), g.nodes.len());
                    g.nodes.push(Node {
                        name: name.clone(),
                        ..Node::default()
                    });
                    g.nodes.len() - 1
                }
                None => break,
            };
            hops.push(i);
        }
        for pair in hops.windows(2) {
            let &[s, t] = pair else {
                continue;
            };
            let li = match lix.get(&(s, t)) {
                Some(&li) => li,
                None if g.links.len() < MAX_LINKS => {
                    lix.insert((s, t), g.links.len());
                    g.links.push(Link {
                        s,
                        t,
                        kept: true,
                        ..Link::default()
                    });
                    g.links.len() - 1
                }
                None => continue,
            };
            if let Some(l) = g.links.get_mut(li) {
                l.value += v;
            }
        }
    }
    let n = g.nodes.len();
    g.named = n;
    // keep the links heaviest first, each unless it closes a cycle with
    // the ones kept so far (so cycles lose their lightest links)
    let mut order: Vec<usize> = (0..g.links.len()).collect();
    order.sort_by(|a, b| {
        let w = |i: &usize| g.links.get(*i).map_or(0.0, |l| l.value);
        w(b).total_cmp(&w(a)).then(a.cmp(b))
    });
    let mut kept_outs: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut seen = vec![false; n];
    for li in order {
        let Some((s, t)) = g.links.get(li).map(|l| (l.s, l.t)) else {
            continue;
        };
        // does `t` already reach `s`?
        seen.iter_mut().for_each(|x| *x = false);
        let mut todo = vec![t];
        let mut closes = false;
        while let Some(v) = todo.pop() {
            if v == s {
                closes = true;
                break;
            }
            match seen.get_mut(v) {
                Some(x) if !*x => *x = true,
                _ => continue,
            }
            if let Some(next) = kept_outs.get(v) {
                todo.extend(next.iter().copied());
            }
        }
        if closes {
            if let Some(l) = g.links.get_mut(li) {
                l.kept = false;
            }
        } else if let Some(x) = kept_outs.get_mut(s) {
            x.push(t);
        }
    }
    g.broken = g.links.iter().filter(|l| !l.kept).count();
    g.outs = vec![Vec::new(); n];
    g.ins = vec![Vec::new(); n];
    let mut indeg = vec![0_usize; n];
    for (li, l) in g.links.iter().enumerate() {
        if !l.kept {
            continue;
        }
        if let Some(x) = g.outs.get_mut(l.s) {
            x.push(li);
        }
        if let Some(x) = g.ins.get_mut(l.t) {
            x.push(li);
        }
        if let Some(x) = indeg.get_mut(l.t) {
            *x += 1;
        }
        if let Some(x) = g.nodes.get_mut(l.s) {
            x.outflow += l.value;
        }
        if let Some(x) = g.nodes.get_mut(l.t) {
            x.inflow += l.value;
        }
    }
    let mut queue: Vec<usize> = (0..n).filter(|&i| indeg.get(i) == Some(&0)).collect();
    let mut head = 0;
    while let Some(&v) = queue.get(head) {
        head += 1;
        let cv = g.nodes.get(v).map_or(0, |x| x.col);
        for &li in g.outs.get(v).map_or(&[][..], Vec::as_slice) {
            let Some(t) = g.links.get(li).map(|l| l.t) else {
                continue;
            };
            if let Some(x) = g.nodes.get_mut(t) {
                x.col = x.col.max(cv + 1);
            }
            if let Some(x) = indeg.get_mut(t) {
                *x = x.saturating_sub(1);
                if *x == 0 {
                    queue.push(t);
                }
            }
        }
    }
    g.ncols = g
        .drawn()
        .into_iter()
        .filter_map(|i| g.nodes.get(i).map(|x| x.col + 1))
        .max()
        .unwrap_or(0);
    g
}

/// Stacks the nodes of a column from the top, centred in the height.
fn pack(nodes: &mut [Node], list: &[usize], y0: f64, ih: f64, pad: f64) {
    let total: f64 = list
        .iter()
        .map(|&i| nodes.get(i).map_or(0.0, |n| n.h))
        .sum::<f64>()
        + list.len().saturating_sub(1) as f64 * pad;
    let mut y = y0 + (ih - total) / 2.0;
    for &i in list {
        if let Some(n) = nodes.get_mut(i) {
            n.y = y;
            y += n.h + pad;
        }
    }
}

/// Sorts a column by the weighted barycentre of its nodes' neighbours
/// (`by`: each one's pieces; `incoming`: the neighbour is the piece's
/// source), ties in the current order.
fn reorder(nodes: &[Node], segs: &[Seg], list: &mut Vec<usize>, by: &[Vec<usize>], incoming: bool) {
    let mut keyed: Vec<(f64, usize, usize)> = Vec::with_capacity(list.len());
    for (rank, &i) in list.iter().enumerate() {
        let (mut sum, mut weight) = (0.0, 0.0);
        for l in by
            .get(i)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .filter_map(|&s| segs.get(s))
        {
            let other = if incoming { l.s } else { l.t };
            if let Some(o) = nodes.get(other) {
                sum += o.centre() * l.value;
                weight += l.value;
            }
        }
        let own = nodes.get(i).map_or(0.0, Node::centre);
        let at = if weight > 0.0 { sum / weight } else { own };
        keyed.push((if at.is_finite() { at } else { own }, rank, i));
    }
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    *list = keyed.into_iter().map(|k| k.2).collect();
}

/// Where the columns are: `x0 + col * step`, the nodes `node_w` wide, a
/// weight of 1 `ky` high.
#[derive(Debug, Clone, Copy)]
pub struct Placed {
    pub x0: f64,
    pub step: f64,
    pub node_w: f64,
    pub ky: f64,
}

impl Placed {
    pub fn x(&self, col: usize) -> f64 {
        self.x0 + col as f64 * self.step
    }
}

impl Graph {
    /// The real nodes with a flow, in the order seen.
    pub fn drawn(&self) -> Vec<usize> {
        (0..self.named)
            .filter(|&i| self.nodes.get(i).is_some_and(|x| x.value() > 0.0))
            .collect()
    }

    /// Lays the graph out in the box from (`x0`, `y0`), `iw` × `ih`:
    /// waypoints, node heights, the barycentre sweeps, each link's ends.
    pub fn place(
        &mut self,
        x0: f64,
        y0: f64,
        iw: f64,
        ih: f64,
        node_w: f64,
        padding: f64,
    ) -> Option<Placed> {
        let ncols = self.ncols;
        if ncols == 0 || !(iw >= node_w + 2.0 && ih >= 8.0) {
            return None;
        }
        let n = self.named;
        let mut segs: Vec<Seg> = Vec::new();
        let mut seg_ins: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut seg_outs: Vec<Vec<usize>> = vec![Vec::new(); n];
        let piece = |segs: &mut Vec<Seg>,
                     ins: &mut Vec<Vec<usize>>,
                     outs: &mut Vec<Vec<usize>>,
                     seg: Seg| {
            if let Some(x) = outs.get_mut(seg.s) {
                x.push(segs.len());
            }
            if let Some(x) = ins.get_mut(seg.t) {
                x.push(segs.len());
            }
            segs.push(seg);
        };
        let mut budget = MAX_WAYPOINTS;
        for li in 0..self.links.len() {
            let Some(&Link {
                s, t, value, kept, ..
            }) = self.links.get(li)
            else {
                continue;
            };
            if !kept {
                continue;
            }
            let col = |i: usize| self.nodes.get(i).map_or(0, |x| x.col);
            let (sc, tc) = (col(s), col(t));
            let mut hops = vec![s];
            let mut prev = s;
            let skip = tc.saturating_sub(sc + 1);
            if skip <= budget {
                budget -= skip;
                for c in sc + 1..tc {
                    let d = self.nodes.len();
                    self.nodes.push(Node {
                        inflow: value,
                        outflow: value,
                        col: c,
                        ..Node::default()
                    });
                    seg_ins.push(Vec::new());
                    seg_outs.push(Vec::new());
                    piece(
                        &mut segs,
                        &mut seg_ins,
                        &mut seg_outs,
                        Seg {
                            s: prev,
                            t: d,
                            value,
                        },
                    );
                    hops.push(d);
                    prev = d;
                }
            }
            piece(
                &mut segs,
                &mut seg_ins,
                &mut seg_outs,
                Seg { s: prev, t, value },
            );
            hops.push(t);
            if let Some(l) = self.links.get_mut(li) {
                l.hops = hops;
            }
        }
        let mut cols: Vec<Vec<usize>> = vec![Vec::new(); ncols];
        for i in self.drawn().into_iter().chain(n..self.nodes.len()) {
            if let Some(c) = self.nodes.get(i).and_then(|x| cols.get_mut(x.col)) {
                c.push(i);
            }
        }
        let step = if ncols > 1 {
            (iw - node_w) / (ncols - 1) as f64
        } else {
            0.0
        };
        let max_n = cols.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let mut pad = padding;
        if max_n > 1 && (max_n - 1) as f64 * pad > ih / 2.0 {
            pad = ih / 2.0 / (max_n - 1) as f64;
        }
        let mut ky = f64::INFINITY;
        for c in &cols {
            let total: f64 = c
                .iter()
                .map(|&i| self.nodes.get(i).map_or(0.0, Node::value))
                .sum();
            if total > 0.0 {
                ky = ky.min((ih - c.len().saturating_sub(1) as f64 * pad) / total);
            }
        }
        if !(ky.is_finite() && ky > 0.0) {
            return None;
        }
        for c in &cols {
            for &i in c {
                if let Some(x) = self.nodes.get_mut(i) {
                    x.h = x.value() * ky;
                }
            }
            pack(&mut self.nodes, c, y0, ih, pad);
        }
        for _ in 0..SWEEPS {
            for c in 1..ncols {
                if let Some(list) = cols.get_mut(c) {
                    reorder(&self.nodes, &segs, list, &seg_ins, true);
                    pack(&mut self.nodes, list, y0, ih, pad);
                }
            }
            for c in (0..ncols - 1).rev() {
                if let Some(list) = cols.get_mut(c) {
                    reorder(&self.nodes, &segs, list, &seg_outs, false);
                    pack(&mut self.nodes, list, y0, ih, pad);
                }
            }
        }
        // each node's links stacked from its top in the order of the other
        // end of their first or last piece
        let y_of = |i: usize| self.nodes.get(i).map_or(0.0, |x| x.y);
        let hop = |li: usize, last: bool| {
            self.links
                .get(li)
                .and_then(|x| {
                    let j = if last {
                        x.hops.len().checked_sub(2)?
                    } else {
                        1
                    };
                    x.hops.get(j)
                })
                .copied()
                .unwrap_or(0)
        };
        let weight = |li: usize| self.links.get(li).map_or(0.0, |x| x.value) * ky;
        let mut tops: Vec<(usize, f64)> = Vec::new();
        let mut bottoms: Vec<(usize, f64)> = Vec::new();
        for i in self.drawn() {
            for (list, last, out) in [
                (&self.outs, false, &mut tops),
                (&self.ins, true, &mut bottoms),
            ] {
                let mut l: Vec<usize> = list.get(i).cloned().unwrap_or_default();
                l.sort_by(|a, b| {
                    y_of(hop(*a, last))
                        .total_cmp(&y_of(hop(*b, last)))
                        .then(a.cmp(b))
                });
                let mut y = y_of(i);
                for li in l {
                    out.push((li, y));
                    y += weight(li);
                }
            }
        }
        for (li, y) in tops {
            if let Some(l) = self.links.get_mut(li) {
                l.sy = y;
            }
        }
        for (li, y) in bottoms {
            if let Some(l) = self.links.get_mut(li) {
                l.ty = y;
            }
        }
        Some(Placed {
            x0,
            step,
            node_w,
            ky,
        })
    }

    /// The outline of link `li`'s ribbon: its top edge piece by piece from
    /// the source through the waypoints, then the bottom edge back.
    pub fn ribbon(&self, li: usize, p: &Placed) -> Vec<(f64, f64)> {
        let Some(l) = self.links.get(li) else {
            return Vec::new();
        };
        let th = l.value * p.ky;
        let last = l.hops.len().saturating_sub(1);
        let top_of = |j: usize| {
            if j == 0 {
                l.sy
            } else if j == last {
                l.ty
            } else {
                l.hops
                    .get(j)
                    .and_then(|&d| self.nodes.get(d))
                    .map_or(0.0, |x| x.y)
            }
        };
        let col_of = |j: usize| {
            l.hops
                .get(j)
                .and_then(|&d| self.nodes.get(d))
                .map_or(0, |x| x.col)
        };
        let mut pts: Vec<(f64, f64)> = Vec::with_capacity(last * (2 * STEPS + 2));
        for (down, off) in [(false, 0.0), (true, th)] {
            let pieces: Vec<usize> = if down {
                (0..last).rev().collect()
            } else {
                (0..last).collect()
            };
            for j in pieces {
                let sx = p.x(col_of(j)) + p.node_w;
                let tx = p.x(col_of(j + 1));
                let xm = (sx + tx) / 2.0;
                let (a, b) = (top_of(j) + off, top_of(j + 1) + off);
                for q in 0..=STEPS {
                    let q = if down { STEPS - q } else { q };
                    let u = q as f64 / STEPS as f64;
                    pts.push((bez(sx, xm, xm, tx, u), bez(a, a, b, b, u)));
                }
            }
        }
        pts
    }
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let (Some(sc), Some(dc), Some(wc)) = (k.col("source"), k.col("destination"), k.col("weight"))
    else {
        return false;
    };
    let steps: Vec<usize> = k.cols("steps").into_iter().take(MAX_STEPS).collect();
    let mut paths: Vec<(Vec<String>, f64)> = Vec::new();
    for row in k.rows(MAX_ROWS) {
        let (s, d) = (key(row, Some(sc)), key(row, Some(dc)));
        let Some(v) = value(row, Some(wc)) else {
            continue;
        };
        if s.is_empty() || d.is_empty() {
            continue;
        }
        let mut path = vec![s];
        path.extend(
            steps
                .iter()
                .map(|c| key(row, Some(*c)))
                .filter(|t| !t.is_empty()),
        );
        path.push(d);
        paths.push((path, v));
    }
    let mut gr = graph(&paths);
    let drawn = gr.drawn();
    if drawn.is_empty() {
        return false;
    }
    const PAD: f64 = 4.0;
    let node_w = k.num("nodes", "width", 12.0, 2.0, 60.0);
    let padding = k.num("nodes", "padding", 10.0, 0.0, 60.0);
    let opacity = k.num("links", "opacity", 40.0, 5.0, 100.0) / 100.0;
    let style = k.style(
        k.num("labels", "fontSize", 11.0, 8.0, 20.0),
        k.color("labels", "color", k.fg()),
    );
    let show_labels = k.flag("labels", "show", true);
    let ncols = gr.ncols;
    let room = (k.w - 2.0 * PAD) * 0.3;
    let (mut ml, mut mr) = (0.0_f64, 0.0_f64);
    if show_labels {
        for x in drawn.iter().filter_map(|&i| gr.nodes.get(i)) {
            let wd = (k.tw(&x.name, &style) + 6.0).min(room);
            if ncols > 1 && x.col == 0 {
                ml = ml.max(wd);
            }
            if x.col + 1 == ncols {
                mr = mr.max(wd);
            }
        }
    }
    let ax = k.axis_style();
    let note_h = if gr.broken > 0 {
        ax.line_height() + 4.0
    } else {
        0.0
    };
    let (x0, y0) = (PAD + ml, PAD);
    let (iw, ih) = (k.w - PAD - mr - x0, k.h - PAD - note_h - y0);
    let Some(p) = gr.place(x0, y0, iw, ih, node_w, padding) else {
        return true;
    };
    let color = |i: usize| k.data_color(i);
    let fixed = k.color("links", "fill", k.neutral());
    let by = k.word("links", "colorBy");
    for (li, l) in gr.links.iter().enumerate() {
        if !l.kept {
            continue;
        }
        let fill = match by.as_str() {
            "destination" => color(l.t),
            "fixed" => fixed,
            _ => color(l.s),
        };
        polygon(g, &gr.ribbon(li, &p), Some(Paint::new(fill, opacity)), None);
    }
    for &i in &drawn {
        if let Some(x) = gr.nodes.get(i) {
            g.rect(
                Rect::new(p.x(x.col), x.y, node_w, x.h.max(0.5)),
                Some(Paint::solid(color(i))),
                None,
            );
        }
    }
    if show_labels {
        // in each column the larger nodes' labels first: one closer than a
        // line to a label kept is left out
        let line = style.line_height();
        let mut order = drawn.clone();
        let size_of = |i: usize| gr.nodes.get(i).map_or(0.0, Node::value);
        order.sort_by(|a, b| size_of(*b).total_cmp(&size_of(*a)).then(a.cmp(b)));
        let mut kept: Vec<Vec<f64>> = vec![Vec::new(); ncols];
        for i in order {
            let Some(x) = gr.nodes.get(i) else {
                continue;
            };
            let y = x.centre();
            let Some(ys) = kept.get_mut(x.col) else {
                continue;
            };
            if ys.iter().any(|q| (q - y).abs() < line) {
                continue;
            }
            let left = ncols > 1 && x.col == 0;
            let outer = if left {
                ml
            } else if x.col + 1 == ncols {
                mr
            } else {
                0.0
            };
            let avail = if outer > 0.0 {
                outer - 6.0
            } else {
                p.step - node_w - 8.0
            };
            let text = k.fit(&x.name, &style, avail);
            if text.is_empty() {
                continue;
            }
            ys.push(y);
            let nx = p.x(x.col);
            if left {
                k.text_mid(g, nx - 4.0, y, text, &style, TextAnchor::End);
            } else {
                if outer == 0.0 {
                    let wd = k.tw(&text, &style);
                    let halo = Rect::new(nx + node_w + 2.0, y - line / 2.0, wd + 4.0, line);
                    g.rect(halo, Some(Paint::new(k.bg(), 0.85)), None);
                }
                k.text_mid(g, nx + node_w + 4.0, y, text, &style, TextAnchor::Start);
            }
        }
    }
    if gr.broken > 0 {
        let note = if gr.broken == 1 {
            "1 link in a cycle not drawn".to_owned()
        } else {
            format!("{} links in cycles not drawn", gr.broken)
        };
        let note = k.fit(&note, &ax, k.w - 2.0 * PAD);
        k.text(
            g,
            PAD,
            k.h - PAD - ax.line_height() + ax.ascent(),
            note,
            &ax,
            TextAnchor::Start,
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(names: &[&str], v: f64) -> (Vec<String>, f64) {
        (names.iter().map(|s| (*s).to_owned()).collect(), v)
    }

    #[test]
    fn cycles_are_broken_and_columns_follow_the_longest_path() {
        let g = graph(&[
            path(&["A", "B"], 5.0),
            path(&["B", "C"], 3.0),
            path(&["C", "A"], 1.0),
            path(&["A", "C"], 2.0),
            path(&["A", "A"], 4.0),
            path(&["D", "B"], -1.0),
        ]);
        assert_eq!(g.named, 3);
        assert_eq!(g.broken, 2);
        let cols: Vec<usize> = g.nodes.iter().map(|n| n.col).collect();
        assert_eq!(cols, vec![0, 1, 2]);
        assert_eq!(g.ncols, 3);
        let flows: Vec<(f64, f64)> = g.nodes.iter().map(|n| (n.inflow, n.outflow)).collect();
        assert_eq!(flows, vec![(0.0, 7.0), (5.0, 3.0), (5.0, 0.0)]);
    }

    #[test]
    fn skipping_links_get_waypoints_and_nodes_do_not_overlap() {
        let mut g = graph(&[
            path(&["A", "B", "C"], 5.0),
            path(&["A", "C"], 2.0),
            path(&["E", "B"], 3.0),
        ]);
        let Some(p) = g.place(0.0, 0.0, 300.0, 200.0, 10.0, 10.0) else {
            panic!("no layout");
        };
        assert_eq!(g.nodes.len(), 5);
        let skip = g
            .links
            .iter()
            .find(|l| l.s == 0 && l.t == 2)
            .map(|l| l.hops.len());
        assert_eq!(skip, Some(3));
        let mut col0: Vec<&Node> = g.nodes.iter().filter(|n| n.col == 0).collect();
        col0.sort_by(|a, b| a.y.total_cmp(&b.y));
        assert!(col0.windows(2).all(|w| w[0].y + w[0].h <= w[1].y + 1e-9));
        for li in 0..g.links.len() {
            assert!(
                g.ribbon(li, &p)
                    .iter()
                    .all(|(x, y)| x.is_finite() && y.is_finite())
            );
        }
        // too small a box: no layout
        assert!(
            graph(&[path(&["A", "B"], 1.0)])
                .place(0.0, 0.0, 5.0, 5.0, 10.0, 0.0)
                .is_none()
        );
    }
}
