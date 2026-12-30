// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The extended waterfall chart (`dashcraftWaterfallChart`): a running
//! total drawn step by step, each step a bar floating from the total
//! before it to the total after it, with subtotal bars (after each group
//! of the `group` role, after a row whose `subtotal` flag is set, or after
//! every N steps) and a final total; vertical or horizontal; steps
//! coloured by sign or by category; connectors; value and percent labels;
//! a target drawn across the total with the variance of the total from it
//! above the plot. Several measures in `values` become the steps (each
//! measure's total over the rows) or, broken down, a step per category of
//! each measure with a subtotal after each measure.
//!
//! At most 1,000 rows, 200 bars and 8 measures; values beyond ±1e15 are
//! not read. Formatting: `waterfall` (`orientation`, `showTotal`,
//! `subtotalEvery`, `connectors`, `breakdown`, `barWidth`, `colorBy`),
//! `colors` (`increase`, `decrease`, `total`, `subtotal`, `connector`,
//! `target`), `labels` (`show`, `mode`, `fontSize`, `color`), `valueAxis`
//! (`start`, `end`, `gridlines`, `grid`).

use pbi_engine::Value;

use crate::scene::{Color, Group, Paint, Rect, Stroke, TextAnchor};

use super::{Kit, bar, cell, key, mix, value};

/// Most rows read.
pub const MAX_ROWS: usize = 1000;
/// Most bars (steps, subtotals and the total).
pub const MAX_STEPS: usize = 200;
/// Most measures in the value role.
pub const MAX_MEASURES: usize = 8;
/// Values beyond this size are not read.
pub const MAX_ABS: f64 = 1e15;

/// What a bar is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Step,
    Subtotal,
    Total,
}

/// One bar.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub kind: Kind,
    pub label: String,
    /// A step's change, a subtotal's or the total's value.
    pub value: f64,
    pub start: f64,
    pub end: f64,
    /// The measure of a step.
    pub measure: usize,
    /// The step's rank among the steps (its colour by category).
    pub index: usize,
}

/// One row of input: its category, group, subtotal flag and measures.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub label: String,
    pub group: String,
    pub flag: bool,
    pub values: Vec<Option<f64>>,
}

/// How the steps are built.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// A subtotal after every N steps (0: none).
    pub every: usize,
    pub breakdown: bool,
    pub show_total: bool,
}

/// The bars of `rows` whose measures are named `names`.
pub fn items(rows: &[Row], names: &[String], o: Options) -> Vec<Item> {
    let nm = names.len().min(MAX_MEASURES);
    let mut items: Vec<Item> = Vec::new();
    let mut run = 0.0;
    let mut steps = 0_usize;
    let room = |items: &Vec<Item>| items.len() < MAX_STEPS - 1;
    let sub = |items: &mut Vec<Item>, label: String, run: f64| {
        if items.last().is_some_and(|l| l.kind == Kind::Step) && items.len() < MAX_STEPS - 1 {
            items.push(Item {
                kind: Kind::Subtotal,
                label,
                value: run,
                start: 0.0,
                end: run,
                measure: 0,
                index: 0,
            });
        }
    };
    let mut step = |items: &mut Vec<Item>, run: &mut f64, label: String, v: f64, m: usize| {
        items.push(Item {
            kind: Kind::Step,
            label,
            value: v,
            start: *run,
            end: *run + v,
            measure: m,
            index: steps,
        });
        *run += v;
        steps += 1;
        steps
    };
    let at = |r: &Row, m: usize| {
        r.values
            .get(m)
            .copied()
            .flatten()
            .filter(|v| v.abs() <= MAX_ABS)
    };
    let every = |n: usize| o.every > 0 && n.is_multiple_of(o.every);
    let subtotal = "Subtotal".to_owned();
    if nm == 1 {
        let mut group: Option<&str> = None;
        for r in rows {
            if !room(&items) {
                break;
            }
            let Some(v) = at(r, 0) else {
                continue;
            };
            if let Some(g) = group.filter(|g| *g != r.group) {
                sub(&mut items, g.to_owned(), run);
            }
            if !room(&items) {
                break;
            }
            let n = step(&mut items, &mut run, r.label.clone(), v, 0);
            group = Some(&r.group);
            if r.flag || every(n) {
                sub(&mut items, subtotal.clone(), run);
            }
        }
    } else if nm > 1 && o.breakdown {
        for (m, name) in names.iter().enumerate().take(nm) {
            for r in rows {
                if !room(&items) {
                    break;
                }
                let Some(v) = at(r, m) else {
                    continue;
                };
                let n = step(&mut items, &mut run, r.label.clone(), v, m);
                if every(n) {
                    sub(&mut items, subtotal.clone(), run);
                }
            }
            sub(
                &mut items,
                if name.is_empty() {
                    subtotal.clone()
                } else {
                    name.clone()
                },
                run,
            );
        }
    } else if nm > 1 {
        for (m, name) in names.iter().enumerate().take(nm) {
            if !room(&items) {
                break;
            }
            let vals: Vec<f64> = rows.iter().filter_map(|r| at(r, m)).collect();
            if vals.is_empty() {
                continue;
            }
            let n = step(&mut items, &mut run, name.clone(), vals.iter().sum(), m);
            if every(n) {
                sub(&mut items, subtotal.clone(), run);
            }
        }
    }
    if steps > 0 && o.show_total {
        if items.last().is_some_and(|l| l.kind == Kind::Subtotal) {
            items.pop();
        }
        items.push(Item {
            kind: Kind::Total,
            label: "Total".to_owned(),
            value: run,
            start: 0.0,
            end: run,
            measure: 0,
            index: 0,
        });
    }
    items
}

/// Whether a subtotal flag cell is set: true, a number other than 0, or a
/// text other than "", "0", "false", "no".
fn flag_set(v: &Value) -> bool {
    match v {
        Value::Boolean(b) => *b,
        Value::String(s) => {
            let t = s.trim().to_ascii_lowercase();
            !matches!(t.as_str(), "" | "0" | "false" | "no")
        }
        Value::Blank => false,
        v => v.as_f64().is_some_and(|x| x.is_finite() && x != 0.0),
    }
}

/// A change as a signed percentage with one decimal.
fn pct(p: f64) -> String {
    let s = format!("{:.1}%", p * 100.0);
    if p > 0.0 { format!("+{s}") } else { s }
}

fn signed(v: f64, s: String) -> String {
    if v > 0.0 && !s.starts_with(['+', '-']) {
        format!("+{s}")
    } else {
        s
    }
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let vals: Vec<usize> = k.cols("values").into_iter().take(MAX_MEASURES).collect();
    let Some(&first) = vals.first() else {
        return false;
    };
    let (cc, gc, sc, tc) = (
        k.col("category"),
        k.col("group"),
        k.col("subtotal"),
        k.col("target"),
    );
    let mut rows: Vec<Row> = Vec::new();
    let mut target: Option<f64> = None;
    for r in k.rows(MAX_ROWS) {
        rows.push(Row {
            label: key(r, cc),
            group: key(r, gc),
            flag: sc.is_some_and(|c| flag_set(&cell(r, Some(c)).raw)),
            values: vals.iter().map(|c| value(r, Some(*c))).collect(),
        });
        if let Some(t) = value(r, tc).filter(|t| t.abs() <= MAX_ABS) {
            target = Some(target.unwrap_or(0.0) + t);
        }
    }
    let names: Vec<String> = vals.iter().map(|c| k.name(Some(*c))).collect();
    // each group's rows together, the groups in the order first seen
    if gc.is_some() {
        let mut seen: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for r in &rows {
            let n = seen.len();
            seen.entry(r.group.clone()).or_insert(n);
        }
        rows.sort_by_key(|r| seen.get(&r.group).copied().unwrap_or(usize::MAX));
    }
    let o = Options {
        every: k.num("waterfall", "subtotalEvery", 0.0, 0.0, 100.0).floor() as usize,
        breakdown: k.flag("waterfall", "breakdown", false),
        show_total: k.flag("waterfall", "showTotal", true),
    };
    let items = items(&rows, &names, o);
    let Some(last) = items.last() else {
        return false;
    };
    let horizontal = k.word("waterfall", "orientation") == "horizontal";
    let total_c = k.color("colors", "total", k.data_color(0));
    let increase = k.color(
        "colors",
        "increase",
        k.named("good", Color::rgb(0x1A, 0xAB, 0x40)),
    );
    let decrease = k.color(
        "colors",
        "decrease",
        k.named("bad", Color::rgb(0xD6, 0x45, 0x54)),
    );
    let subtotal_c = k.color("colors", "subtotal", mix(total_c, k.bg(), 0.35));
    let by_category = k.word("waterfall", "colorBy") == "category";
    let fill_of = |it: &Item| match it.kind {
        Kind::Total => total_c,
        Kind::Subtotal => subtotal_c,
        Kind::Step if by_category => k.data_color(it.index),
        Kind::Step if it.value >= 0.0 => increase,
        Kind::Step => decrease,
    };
    let show_labels = k.flag("labels", "show", true);
    let mode = k.word("labels", "mode");
    let lstyle = k.style(
        k.num("labels", "fontSize", 9.0, 6.0, 20.0),
        k.color("labels", "color", k.fg2()),
    );
    let ax = k.axis_style();
    let lh = ax.line_height();
    let mut lo = 0.0_f64;
    let mut hi = 0.0_f64;
    for it in &items {
        lo = lo.min(it.start.min(it.end));
        hi = hi.max(it.start.max(it.end));
    }
    if let Some(t) = target {
        lo = lo.min(t);
        hi = hi.max(t);
    }
    let max_abs = lo.abs().max(hi.abs());
    let fmt = |it: &Item| k.label(it.value, max_abs, vals.get(it.measure).copied());
    let label_of = |it: &Item| -> String {
        if !show_labels {
            return String::new();
        }
        let v = if it.kind == Kind::Step {
            signed(it.value, fmt(it))
        } else {
            fmt(it)
        };
        let p = (it.kind == Kind::Step && it.start != 0.0).then(|| pct(it.value / it.start.abs()));
        match (mode.as_str(), p) {
            ("percent", Some(p)) => p,
            ("both", Some(p)) => format!("{v} ({p})"),
            _ => v,
        }
    };
    let labels: Vec<String> = items.iter().map(label_of).collect();
    let mut top = 4.0;
    let fin = last.end;
    if let Some(t) = target {
        let diff = fin - t;
        let mut s = format!(
            "vs target: {}",
            signed(diff, k.label(diff, max_abs, Some(first)))
        );
        if t != 0.0 {
            s.push_str(&format!(" ({})", pct(diff / t.abs())));
        }
        let hs = k.style(10.0, k.fg());
        let s = k.fit(&s, &hs, k.w - 8.0);
        k.text(g, k.w - 4.0, top + hs.ascent(), s, &hs, TextAnchor::End);
        top += hs.line_height() + 4.0;
    }
    let range = (k.opt("valueAxis", "start"), k.opt("valueAxis", "end"));
    let name_style = k.style(9.0, k.fg2());
    let label_room = if show_labels {
        lstyle.line_height() + 4.0
    } else {
        0.0
    };
    let plot = if horizontal {
        let lw = items
            .iter()
            .map(|it| k.tw(&it.label, &name_style))
            .fold(0.0, f64::max)
            .min((k.w - 8.0) * 0.35);
        let left = 4.0 + lw + 6.0;
        let right_room = if show_labels {
            labels
                .iter()
                .map(|s| k.tw(s, &lstyle))
                .fold(0.0, f64::max)
                .min((k.w - 8.0) * 0.25)
                + 4.0
        } else {
            0.0
        };
        let bottom = k.h - 4.0 - lh - 4.0;
        Rect::new(left, top, k.w - 4.0 - right_room - left, bottom - top)
    } else {
        let y0 = top + label_room.max(lh / 2.0);
        let bottom = k.h - 4.0 - lh - 4.0 - label_room;
        let probe = k.axis(lo, hi, bottom - y0, false, range, Some(first));
        let left = 4.0 + k.tick_width(&probe) + 6.0;
        Rect::new(left, y0, k.w - 4.0 - left, bottom - y0)
    };
    if !(plot.width >= 20.0 && plot.height >= 20.0) {
        return true;
    }
    let grid = k
        .flag("valueAxis", "gridlines", true)
        .then(|| k.grid("valueAxis"));
    let axis = k.axis(
        lo,
        hi,
        if horizontal { plot.width } else { plot.height },
        horizontal,
        range,
        Some(first),
    );
    let scale = if horizontal {
        k.x_axis(g, &axis, plot, grid.as_ref())
    } else {
        k.y_axis(g, &axis, plot, grid.as_ref())
    };
    let (d0, d1) = (axis.d0.min(axis.d1), axis.d0.max(axis.d1));
    let at = |v: f64| scale.map(v.clamp(d0, d1));
    let n = items.len();
    let slot = if horizontal { plot.height } else { plot.width } / n as f64;
    let share = k.num("waterfall", "barWidth", 60.0, 10.0, 100.0) / 100.0;
    let bw = slot * share;
    let connectors = k.flag("waterfall", "connectors", true);
    let connector = Stroke::new(k.color("colors", "connector", k.fg2()), 1.0);
    let mut body = Group::new().with_clip(crate::scene::Clip::rect(plot));
    let mut texts = Group::new();
    for (i, (it, s)) in items.iter().zip(&labels).enumerate() {
        let c0 = if horizontal { plot.y } else { plot.x } + slot * i as f64;
        let mid = c0 + slot / 2.0;
        let (a, b) = (at(it.start), at(it.end));
        let (p0, p1) = (a.min(b), a.max(b).max(a.min(b) + 1.0));
        let fill = Some(Paint::solid(fill_of(it)));
        if horizontal {
            bar(&mut body, p0, mid - bw / 2.0, p1 - p0, bw, fill, None);
        } else {
            bar(&mut body, mid - bw / 2.0, p0, bw, p1 - p0, fill, None);
        }
        if connectors && i + 1 < n {
            let e = at(it.end);
            let (u0, u1) = (mid + bw / 2.0, mid + slot - bw / 2.0);
            if horizontal {
                body.line(e, u0, e, u1, connector.clone());
            } else {
                body.line(u0, e, u1, e, connector.clone());
            }
        }
        if !s.is_empty() {
            let up = it.value >= 0.0;
            if horizontal {
                if lstyle.line_height() <= slot {
                    let (x, anchor) = if up {
                        (p1 + 3.0, TextAnchor::Start)
                    } else {
                        (p0 - 3.0, TextAnchor::End)
                    };
                    k.text_mid(&mut texts, x, mid, s.clone(), &lstyle, anchor);
                }
            } else if k.tw(s, &lstyle) <= slot {
                let y = if up {
                    p0 - 3.0 - lstyle.line_height() / 2.0
                } else {
                    p1 + 3.0 + lstyle.line_height() / 2.0
                };
                k.text_mid(&mut texts, mid, y, s.clone(), &lstyle, TextAnchor::Middle);
            }
        }
        if horizontal {
            let name = k.fit(&it.label, &name_style, plot.x - 10.0);
            k.text_mid(
                &mut texts,
                plot.x - 6.0,
                mid,
                name,
                &name_style,
                TextAnchor::End,
            );
        } else {
            let name = k.fit(&it.label, &name_style, slot - 2.0);
            let base = plot.bottom() + label_room + 4.0 + name_style.ascent();
            k.text(&mut texts, mid, base, name, &name_style, TextAnchor::Middle);
        }
    }
    if let Some(t) = target.filter(|t| (d0..=d1).contains(t)) {
        let c0 = if horizontal { plot.y } else { plot.x } + slot * (n - 1) as f64;
        let (u0, u1) = (
            c0 + slot / 2.0 - bw / 2.0 - 3.0,
            c0 + slot / 2.0 + bw / 2.0 + 3.0,
        );
        let st = Stroke::new(k.color("colors", "target", k.fg()), 2.0);
        let v = at(t);
        if horizontal {
            body.line(v, u0, v, u1, st);
        } else {
            body.line(u0, v, u1, v, st);
        }
    }
    g.push(body);
    g.push(texts);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(label: &str, group: &str, flag: bool, values: &[Option<f64>]) -> Row {
        Row {
            label: label.to_owned(),
            group: group.to_owned(),
            flag,
            values: values.to_vec(),
        }
    }

    fn kinds(items: &[Item]) -> Vec<(Kind, f64, f64)> {
        items.iter().map(|i| (i.kind, i.start, i.end)).collect()
    }

    #[test]
    fn steps_subtotals_and_the_total() {
        let rows = [
            row("a", "G1", false, &[Some(10.0)]),
            row("b", "G1", false, &[Some(-4.0)]),
            row("c", "G2", true, &[Some(5.0)]),
            row("d", "G2", false, &[None]),
            row("e", "G2", false, &[Some(1e20)]),
        ];
        let o = Options {
            show_total: true,
            ..Options::default()
        };
        let got = items(&rows, &["Amount".to_owned()], o);
        assert_eq!(
            kinds(&got),
            vec![
                (Kind::Step, 0.0, 10.0),
                (Kind::Step, 10.0, 6.0),
                (Kind::Subtotal, 0.0, 6.0),
                (Kind::Step, 6.0, 11.0),
                (Kind::Total, 0.0, 11.0),
            ]
        );
        assert_eq!(got.get(2).map(|i| i.label.as_str()), Some("G1"));
    }

    #[test]
    fn several_measures_and_breakdowns() {
        let rows = [
            row("a", "", false, &[Some(1.0), Some(2.0)]),
            row("b", "", false, &[Some(3.0), None]),
        ];
        let names = ["X".to_owned(), "Y".to_owned()];
        let o = Options {
            show_total: true,
            ..Options::default()
        };
        let got = items(&rows, &names, o);
        assert_eq!(
            kinds(&got),
            vec![
                (Kind::Step, 0.0, 4.0),
                (Kind::Step, 4.0, 6.0),
                (Kind::Total, 0.0, 6.0)
            ]
        );
        let got = items(
            &rows,
            &names,
            Options {
                breakdown: true,
                ..o
            },
        );
        let labels: Vec<&str> = got.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, vec!["a", "b", "X", "a", "Total"]);
        // every second step a subtotal; never more than MAX_STEPS bars
        let many: Vec<Row> = (0..1000)
            .map(|i| row(&i.to_string(), "", false, &[Some(1.0)]))
            .collect();
        let got = items(&many[..], &names[..1], Options { every: 2, ..o });
        assert!(got.len() <= MAX_STEPS);
        assert_eq!(got.get(2).map(|i| i.kind), Some(Kind::Subtotal));
    }
}
