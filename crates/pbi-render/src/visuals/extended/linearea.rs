// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! The extended line and area chart (`dashcraftLineAreaChart`): lines or
//! areas by series over a continuous date axis (or a numeric or category
//! axis), with a band between two measures coloured by which one is above,
//! shading beyond up to three thresholds, stacked or 100 % stacked areas,
//! labels on the last, the lowest and highest or every point, one series
//! emphasised, a dashed stretch from a forecast date on, and series named
//! at the end of their line instead of in a legend.
//!
//! Roles: `axis` and `series` (columns), `value` and `value2` (measures).
//! At most 20,000 rows, 12 series and 2,000 points per series (later ones
//! are left out). Formatting: `lines` (`width`, `markers`, `color`,
//! `emphasize`), `area` (`show`, `fill`, `opacity`, `stacked`, `percent`),
//! `seriesColors` (`series1` … `series12`), `band` (`show`, `up`, `down`,
//! `opacity`), `threshold`, `threshold2`, `threshold3` (`show`, `value`,
//! `side`, `color`), `forecast` (`from`, `color`), `labels` (`mode`,
//! `fontSize`, `color`, `endLabels`), `axes` (`type`, `zero`), `legend`,
//! `valueAxis` (`start`, `end`, `gridlines`).

use std::collections::BTreeMap;

use pbi_engine::Value;

use crate::scene::{Color, Group, Paint, Rect, Stroke, TextAnchor};

use super::super::charts::scale::time_ticks;
use super::{Kit, dot, key, label, mix, polygon, polyline, value};

/// Most rows read.
pub const MAX_ROWS: usize = 20_000;
/// Most series drawn.
pub const MAX_SERIES: usize = 12;
/// Most points of one series (distinct axis values).
pub const MAX_POINTS: usize = 2000;
/// Most labels of one series in the `all` mode (above it, none).
pub const MAX_ALL_LABELS: usize = 60;

/// One point of a series.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pt {
    /// Its axis value: a date serial, a number or a category's index.
    pub key: f64,
    /// Its value (its top when stacked).
    pub v: Option<f64>,
    pub v2: Option<f64>,
    /// Its own value (`v` before stacking).
    pub own: Option<f64>,
    /// Stacked: the top of the series below (0 for the first).
    pub base: f64,
}

/// What the axis is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Time,
    Number,
    Category,
}

/// Stacks the series (each value on the ones before it at the same axis
/// value: rises on rises, falls under falls), first as shares of the sizes
/// at each axis value when `percent` (0–1).
pub fn stack(series: &mut [Vec<Pt>], stacked: bool, percent: bool) {
    if percent {
        let mut total: BTreeMap<u64, f64> = BTreeMap::new();
        for q in series.iter().flatten() {
            if let Some(v) = q.v {
                *total.entry(q.key.to_bits()).or_insert(0.0) += v.abs();
            }
        }
        for q in series.iter_mut().flatten() {
            let t = total.get(&q.key.to_bits()).copied().unwrap_or(0.0);
            let share = |x: Option<f64>| x.map(|x| if t > 0.0 { x / t } else { 0.0 });
            q.v = share(q.v);
            q.v2 = share(q.v2);
        }
    }
    let (mut ups, mut downs): (BTreeMap<u64, f64>, BTreeMap<u64, f64>) =
        (BTreeMap::new(), BTreeMap::new());
    for q in series.iter_mut().flatten() {
        q.own = q.v;
        if !stacked {
            continue;
        }
        let Some(v) = q.v else {
            q.v2 = None;
            continue;
        };
        let m = if v >= 0.0 { &mut ups } else { &mut downs };
        let b = m.get(&q.key.to_bits()).copied().unwrap_or(0.0);
        q.base = b;
        q.v = Some(b + v);
        q.v2 = q.v2.map(|v2| b + v2);
        m.insert(q.key.to_bits(), b + v);
    }
}

/// The polygons between `a` and `b` over `xs` (in axis-value space): each
/// run where `a − b` keeps its sign is one polygon, split where the two
/// cross; a `None` breaks a run. Returns each polygon's sign (1: `a`
/// above) and points (x, value).
pub fn shade(xs: &[f64], a: &[Option<f64>], b: &[Option<f64>]) -> Vec<(i32, Vec<(f64, f64)>)> {
    let mut out = Vec::new();
    let mut top: Vec<(f64, f64)> = Vec::new();
    let mut bot: Vec<(f64, f64)> = Vec::new();
    let mut sign = 0;
    let flush = |out: &mut Vec<(i32, Vec<(f64, f64)>)>,
                 top: &mut Vec<(f64, f64)>,
                 bot: &mut Vec<(f64, f64)>,
                 sign: &mut i32| {
        if *sign != 0 && top.len() >= 2 {
            let mut shape = top.clone();
            shape.extend(bot.iter().rev().copied());
            out.push((*sign, shape));
        }
        top.clear();
        bot.clear();
        *sign = 0;
    };
    let (mut px, mut pa, mut pb) = (0.0, 0.0, 0.0);
    for (i, &x) in xs.iter().enumerate() {
        let (Some(va), Some(vb)) = (a.get(i).copied().flatten(), b.get(i).copied().flatten())
        else {
            flush(&mut out, &mut top, &mut bot, &mut sign);
            continue;
        };
        let d = va - vb;
        let s = if d > 0.0 {
            1
        } else if d < 0.0 {
            -1
        } else {
            0
        };
        if !top.is_empty() && s != 0 && sign != 0 && s != sign {
            let d0 = pa - pb;
            let t = d0 / (d0 - d);
            let c = (px + (x - px) * t, pa + (va - pa) * t);
            top.push(c);
            bot.push(c);
            flush(&mut out, &mut top, &mut bot, &mut sign);
            top.push(c);
            bot.push(c);
        }
        top.push((x, va));
        bot.push((x, vb));
        if s != 0 {
            sign = s;
        }
        (px, pa, pb) = (x, va, vb);
    }
    flush(&mut out, &mut top, &mut bot, &mut sign);
    out
}

/// The points of a series where labels go (`mode`: `last`, `minmax`,
/// `all`), with whether the label sits above (else below).
pub fn label_points(pts: &[Pt], mode: &str) -> Vec<(usize, bool)> {
    let with: Vec<(usize, f64)> = pts
        .iter()
        .enumerate()
        .filter_map(|(i, q)| q.own.map(|v| (i, v)))
        .collect();
    match mode {
        "none" => Vec::new(),
        "minmax" => {
            let hi = with
                .iter()
                .copied()
                .reduce(|a, b| if b.1 > a.1 { b } else { a });
            let lo = with
                .iter()
                .copied()
                .reduce(|a, b| if b.1 < a.1 { b } else { a });
            let mut out: Vec<(usize, bool)> = hi.map(|h| (h.0, true)).into_iter().collect();
            if let (Some(l), Some(h)) = (lo, hi)
                && l.0 != h.0
            {
                out.push((l.0, false));
            }
            out
        }
        "all" if with.len() <= MAX_ALL_LABELS => with.iter().map(|(i, _)| (*i, true)).collect(),
        "all" => Vec::new(),
        _ => with.last().map(|(i, _)| (*i, true)).into_iter().collect(),
    }
}

/// A threshold: shade above or below `v`.
struct Threshold {
    v: f64,
    above: bool,
    color: Color,
}

/// One date in ISO form (`yyyy-mm-dd`) as an OLE serial day.
pub(super) fn iso_serial(text: &str) -> Option<f64> {
    let mut it = text.trim().splitn(3, '-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.get(..2)?.parse().ok()?;
    if !((1..=9999).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d)) {
        return None;
    }
    Some(super::super::charts::scale::serial_from_civil(y, m, d) as f64)
}

pub(super) fn draw(k: &Kit<'_>, g: &mut Group) -> bool {
    let Some(vc) = k.col("value") else {
        return false;
    };
    let (ac, sc, v2c) = (k.col("axis"), k.col("series"), k.col("value2"));
    let rows: Vec<_> = k.rows(MAX_ROWS).collect();
    let category = k.word("axes", "type") == "category";
    let kind = if ac.is_none() || category {
        Kind::Category
    } else if k.is_date(ac) {
        Kind::Time
    } else if rows
        .iter()
        .all(|r| super::cell(r, ac).is_blank() || value(r, ac).is_some())
    {
        Kind::Number
    } else {
        Kind::Category
    };
    let mut cats: Vec<String> = Vec::new();
    let mut cat_ix: BTreeMap<String, usize> = BTreeMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut ser_ix: BTreeMap<String, usize> = BTreeMap::new();
    let mut pts: Vec<Vec<Pt>> = Vec::new();
    let mut key_ix: Vec<BTreeMap<u64, usize>> = Vec::new();
    for r in &rows {
        let kv = match kind {
            Kind::Time | Kind::Number => match value(r, ac) {
                Some(n) if n.abs() <= 1e15 => n + 0.0,
                _ => continue,
            },
            Kind::Category => {
                let t = key(r, ac);
                match cat_ix.get(&t) {
                    Some(i) => *i as f64,
                    None if cats.len() < MAX_POINTS => {
                        cat_ix.insert(t, cats.len());
                        cats.push(if ac.is_some() {
                            label(r, ac)
                        } else {
                            String::new()
                        });
                        (cats.len() - 1) as f64
                    }
                    None => continue,
                }
            }
        };
        let sk = key(r, sc);
        let si = match ser_ix.get(&sk) {
            Some(i) => *i,
            None if names.len() < MAX_SERIES => {
                ser_ix.insert(sk, names.len());
                names.push(if sc.is_some() {
                    label(r, sc)
                } else {
                    String::new()
                });
                pts.push(Vec::new());
                key_ix.push(BTreeMap::new());
                names.len() - 1
            }
            None => continue,
        };
        let (Some(l), Some(ix)) = (pts.get_mut(si), key_ix.get_mut(si)) else {
            continue;
        };
        let pi = match ix.get(&kv.to_bits()) {
            Some(i) => *i,
            None if l.len() < MAX_POINTS => {
                ix.insert(kv.to_bits(), l.len());
                l.push(Pt {
                    key: kv,
                    ..Pt::default()
                });
                l.len() - 1
            }
            None => continue,
        };
        let Some(q) = l.get_mut(pi) else { continue };
        let add = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (a, Some(b)) => Some(a.unwrap_or(0.0) + b),
            (a, None) => a,
        };
        q.v = add(q.v, value(r, Some(vc)).filter(|v| v.abs() <= 1e15));
        q.v2 = add(q.v2, value(r, v2c).filter(|v| v.abs() <= 1e15));
    }
    for l in &mut pts {
        l.sort_by(|a, b| a.key.total_cmp(&b.key));
    }
    let area = k.flag("area", "show", false);
    let stacked = k.flag("area", "stacked", false) && pts.len() > 1;
    let percent = stacked && k.flag("area", "percent", false);
    stack(&mut pts, stacked, percent);
    let mut vals: Vec<f64> = Vec::new();
    let mut has_v2 = false;
    for q in pts.iter().flatten() {
        vals.extend(q.v);
        if let Some(v2) = q.v2 {
            vals.push(v2);
            has_v2 = true;
        }
    }
    if vals.is_empty() {
        return false;
    }
    let palette = [
        k.named("bad", Color::rgb(0xD6, 0x45, 0x54)),
        k.named("neutral", Color::rgb(0xD9, 0xB3, 0x00)),
        k.data_color(1),
    ];
    let thresholds: Vec<Threshold> = ["threshold", "threshold2", "threshold3"]
        .iter()
        .zip(palette)
        .filter(|(o, _)| k.flag(o, "show", false))
        .map(|(o, def)| Threshold {
            v: k.opt(o, "value").unwrap_or(0.0),
            above: k.word(o, "side") != "below",
            color: k.color(o, "color", def),
        })
        .collect();
    vals.extend(thresholds.iter().map(|t| t.v));
    let y_zero = k.flag("axes", "zero", area || stacked);
    let lo = vals
        .iter()
        .copied()
        .fold(if y_zero { 0.0 } else { f64::INFINITY }, f64::min);
    let hi = vals
        .iter()
        .copied()
        .fold(if y_zero { 0.0 } else { f64::NEG_INFINITY }, f64::max);
    let named = sc.is_some();
    let one = k.o.color("lines", "color");
    let colors: Vec<Color> = (0..names.len())
        .map(|i| {
            let def = match one {
                Some(c) if !named => c,
                _ => k.data_color(i),
            };
            k.color("seriesColors", &format!("series{}", i + 1), def)
        })
        .collect();
    let color_of = |si: usize| colors.get(si).copied().unwrap_or_else(|| k.data_color(si));
    let end_labels = named && k.flag("labels", "endLabels", true);
    let mut area_rect = Rect::new(0.0, 0.0, k.w, k.h);
    if named && !end_labels {
        area_rect = k.legend(
            g,
            area_rect,
            true,
            Some(k.name(sc)),
            names.iter().cloned().zip(colors.iter().copied()).collect(),
        );
    }
    let ax = k.axis_style();
    let lh = ax.line_height();
    let label_mode = match k.word("labels", "mode").as_str() {
        "" => "last".to_owned(),
        m => m.to_owned(),
    };
    let lstyle = k.style(
        k.num("labels", "fontSize", 9.0, 6.0, 20.0),
        k.color("labels", "color", k.fg()),
    );
    let top = area_rect.y
        + 4.0
        + if label_mode == "none" {
            lh / 2.0
        } else {
            lstyle.line_height() + 4.0
        };
    let bottom = area_rect.bottom() - 4.0 - lh - 4.0;
    let fmt = if percent {
        Some("0%")
    } else {
        k.format(Some(vc))
    };
    let range = (k.opt("valueAxis", "start"), k.opt("valueAxis", "end"));
    let probe = k.axis_fmt(lo, hi, bottom - top, false, range, fmt);
    let left = area_rect.x + 4.0 + k.tick_width(&probe) + 6.0;
    let name_style = {
        let mut s = k.style(9.0, k.fg());
        s.weight = 600;
        s
    };
    let end_w = if end_labels {
        let widest = names
            .iter()
            .map(|n| k.tw(&k.fit(n, &name_style, 110.0), &name_style))
            .fold(0.0, f64::max);
        if widest > 0.0 {
            (widest + 20.0).min(130.0)
        } else {
            0.0
        }
    } else {
        0.0
    };
    let right = area_rect.right() - if end_w > 0.0 { end_w } else { 12.0 };
    let plot = Rect::new(left, top, right - left, bottom - top);
    if !(plot.width >= 20.0 && plot.height >= 20.0) {
        return true;
    }
    let yaxis = k.axis_fmt(lo, hi, plot.height, false, range, fmt);
    let grid = k
        .flag("valueAxis", "gridlines", true)
        .then(|| k.grid("valueAxis"));
    let sy_scale = k.y_axis(g, &yaxis, plot, grid.as_ref());
    let sy = |v: f64| sy_scale.map(v);
    // the x scale and its ticks
    let keys: Vec<f64> = pts.iter().flatten().map(|q| q.key).collect();
    let (mut xlo, mut xhi) = (
        keys.iter().copied().fold(f64::INFINITY, f64::min),
        keys.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    );
    if !(xlo.is_finite() && xhi.is_finite()) {
        (xlo, xhi) = (0.0, 1.0);
    }
    let days = (xlo, xhi);
    let base_y = plot.bottom() + 4.0 + ax.ascent();
    let ncat = cats.len();
    let sx: Box<dyn Fn(f64) -> f64> = match kind {
        Kind::Category => Box::new(move |key: f64| {
            if ncat <= 1 {
                plot.x + plot.width / 2.0
            } else {
                plot.x + key * plot.width / (ncat - 1) as f64
            }
        }),
        Kind::Time | Kind::Number => {
            if xhi <= xlo {
                xlo -= 1.0;
                xhi += 1.0;
            }
            Box::new(move |key: f64| plot.x + (key - xlo) / (xhi - xlo) * plot.width)
        }
    };
    let axis_ink = Stroke::new(k.neutral(), 1.0);
    match kind {
        Kind::Time => {
            let count = ((plot.width / 90.0).floor() as usize).clamp(2, 12);
            for t in time_ticks(days.0, days.1, count) {
                let v = Value::from_oadate(t.serial).unwrap_or(Value::Blank);
                let s = pbi_dax::format_value(&v, Some(&t.unit.format(k.culture)), k.culture.tag);
                let x = sx(t.serial);
                g.line(x, plot.bottom(), x, plot.bottom() + 3.0, axis_ink.clone());
                k.text(g, x, base_y, s, &ax, TextAnchor::Middle);
            }
        }
        Kind::Number => {
            let xaxis = k.axis(xlo, xhi, plot.width, true, (Some(xlo), Some(xhi)), ac);
            for t in &xaxis.ticks {
                let x = sx(*t);
                g.line(x, plot.bottom(), x, plot.bottom() + 3.0, axis_ink.clone());
                k.text(g, x, base_y, k.tick(&xaxis, *t), &ax, TextAnchor::Middle);
            }
        }
        Kind::Category => {
            let widest = cats.iter().map(|c| k.tw(c, &ax)).fold(0.0, f64::max);
            let room = if ncat > 1 {
                plot.width / (ncat - 1) as f64
            } else {
                plot.width
            };
            let every = ((widest + 6.0) / room.max(1.0)).ceil().clamp(1.0, 1e6) as usize;
            for (i, c) in cats
                .iter()
                .enumerate()
                .filter(|(i, _)| i.is_multiple_of(every))
            {
                let x = sx(i as f64);
                let s = k.fit(c, &ax, (room * every as f64 - 4.0).max(0.0));
                g.line(x, plot.bottom(), x, plot.bottom() + 3.0, axis_ink.clone());
                k.text(g, x, base_y, s, &ax, TextAnchor::Middle);
            }
        }
    }
    g.line(plot.x, plot.bottom(), plot.right(), plot.bottom(), axis_ink);
    let mut body = Group::new().with_clip(crate::scene::Clip::rect(Rect::new(
        plot.x - 6.0,
        plot.y - 6.0,
        plot.width + 12.0,
        plot.height + 12.0,
    )));
    let xs: Vec<Vec<f64>> = pts
        .iter()
        .map(|l| l.iter().map(|q| sx(q.key)).collect())
        .collect();
    let empty = Vec::new();
    let xs_of = |si: usize| xs.get(si).unwrap_or(&empty);
    let to_px = |shape: &[(f64, f64)]| -> Vec<(f64, f64)> {
        shape.iter().map(|(x, v)| (*x, sy(*v))).collect()
    };
    for t in &thresholds {
        for (si, l) in pts.iter().enumerate() {
            let a: Vec<Option<f64>> = l.iter().map(|q| q.v).collect();
            let b: Vec<Option<f64>> = l.iter().map(|_| Some(t.v)).collect();
            for (s, shape) in shade(xs_of(si), &a, &b) {
                if (s > 0) == t.above {
                    polygon(
                        &mut body,
                        &to_px(&shape),
                        Some(Paint::new(t.color, 0.25)),
                        None,
                    );
                }
            }
        }
    }
    if has_v2 && k.flag("band", "show", true) {
        let up = k.color("band", "up", k.named("good", Color::rgb(0x1A, 0xAB, 0x40)));
        let down = k.color("band", "down", k.named("bad", Color::rgb(0xD6, 0x45, 0x54)));
        let op = k.num("band", "opacity", 30.0, 5.0, 100.0) / 100.0;
        for (si, l) in pts.iter().enumerate() {
            let a: Vec<Option<f64>> = l.iter().map(|q| q.v).collect();
            let b: Vec<Option<f64>> = l.iter().map(|q| q.v2).collect();
            for (s, shape) in shade(xs_of(si), &a, &b) {
                let c = if s > 0 { up } else { down };
                polygon(&mut body, &to_px(&shape), Some(Paint::new(c, op)), None);
            }
        }
    }
    let zero = sy(0f64.clamp(yaxis.d0, yaxis.d1));
    if area {
        let fill = k.o.color("area", "fill");
        let op = k.num("area", "opacity", 25.0, 0.0, 100.0) / 100.0;
        for (si, l) in pts.iter().enumerate() {
            let c = fill.unwrap_or_else(|| color_of(si));
            let mut run: Vec<(f64, f64)> = Vec::new();
            let mut low: Vec<(f64, f64)> = Vec::new();
            let flush = |run: &mut Vec<(f64, f64)>, low: &mut Vec<(f64, f64)>, body: &mut Group| {
                if let (true, Some(first), Some(last)) =
                    (run.len() >= 2, run.first().copied(), run.last().copied())
                {
                    let mut shape = run.clone();
                    if stacked {
                        shape.extend(low.iter().rev());
                    } else {
                        shape.push((last.0, zero));
                        shape.push((first.0, zero));
                    }
                    polygon(body, &shape, Some(Paint::new(c, op)), None);
                }
                run.clear();
                low.clear();
            };
            for (i, q) in l.iter().enumerate() {
                match q.v {
                    None => flush(&mut run, &mut low, &mut body),
                    Some(v) => {
                        let x = xs_of(si).get(i).copied().unwrap_or(plot.x);
                        run.push((x, sy(v)));
                        low.push((x, sy(q.base.clamp(yaxis.d0, yaxis.d1))));
                    }
                }
            }
            flush(&mut run, &mut low, &mut body);
        }
    }
    let width = k.num("lines", "width", 2.0, 0.5, 8.0);
    if has_v2 {
        for (si, l) in pts.iter().enumerate() {
            let c = mix(color_of(si), k.bg(), 0.45);
            let stroke = Stroke::new(c, (width * 0.6).max(1.0));
            for run in runs(l, |q| q.v2) {
                let line: Vec<(f64, f64)> = run
                    .iter()
                    .filter_map(|(i, v)| xs_of(si).get(*i).map(|x| (*x, sy(*v))))
                    .collect();
                polyline(&mut body, &line, stroke.clone());
            }
        }
    }
    let cutoff = (kind == Kind::Time)
        .then(|| k.o.text("forecast", "from"))
        .flatten()
        .and_then(|t| iso_serial(&t))
        .filter(|s| *s > xlo && *s <= xhi)
        .map(&sx);
    let emphasize =
        k.o.text("lines", "emphasize")
            .map(|t| t.trim().to_owned())
            .unwrap_or_default();
    let hot = (!emphasize.is_empty())
        .then(|| names.iter().position(|n| *n == emphasize))
        .flatten();
    let markers = k.flag("lines", "markers", false);
    for (si, l) in pts.iter().enumerate() {
        let base = color_of(si);
        let (c, wd) = match hot {
            Some(h) if h == si => (base, width * 1.6),
            Some(_) => (mix(base, k.bg(), 0.55), (width * 0.7).max(1.0)),
            None => (base, width),
        };
        let solid = Stroke::new(c, wd);
        let dashed = Stroke::new(c, wd).with_dash(vec![6.0, 4.0]);
        for run in runs(l, |q| q.v) {
            let line: Vec<(f64, f64)> = run
                .iter()
                .filter_map(|(i, v)| xs_of(si).get(*i).map(|x| (*x, sy(*v))))
                .collect();
            if let [only] = line.as_slice() {
                if !markers {
                    dot(
                        &mut body,
                        only.0,
                        only.1,
                        wd / 2.0 + 1.5,
                        Some(Paint::solid(c)),
                        None,
                    );
                }
                continue;
            }
            match cutoff {
                Some(cx) => {
                    let (before, after) = split_at_x(&line, cx);
                    polyline(&mut body, &before, solid.clone());
                    polyline(&mut body, &after, dashed.clone());
                }
                None => polyline(&mut body, &line, solid.clone()),
            }
        }
        if markers {
            for (i, q) in l.iter().enumerate() {
                if let (Some(v), Some(x)) = (q.v, xs_of(si).get(i)) {
                    dot(
                        &mut body,
                        *x,
                        sy(v),
                        (wd + 1.0).max(3.0),
                        Some(Paint::solid(c)),
                        None,
                    );
                }
            }
        }
    }
    for t in thresholds
        .iter()
        .filter(|t| t.v >= yaxis.d0 && t.v <= yaxis.d1)
    {
        let ty = sy(t.v);
        body.line(
            plot.x,
            ty,
            plot.right(),
            ty,
            Stroke::new(t.color, 1.5).with_dash(vec![6.0, 4.0]),
        );
        let s = if percent {
            format!("{:.0}%", t.v * 100.0)
        } else {
            k.label(t.v, yaxis.d0.abs().max(yaxis.d1.abs()), Some(vc))
        };
        k.text_mid(
            &mut body,
            plot.right() - 2.0,
            (ty - lh / 2.0 - 2.0).max(plot.y + lh / 2.0),
            s,
            &ax,
            TextAnchor::End,
        );
    }
    if let Some(cx) = cutoff {
        let ink = k.color("forecast", "color", k.fg2());
        body.line(
            cx,
            plot.y,
            cx,
            plot.bottom(),
            Stroke::new(ink, 1.0).with_dash(vec![4.0, 3.0]),
        );
        let s = k.fit("Forecast", &ax, plot.right() - cx - 6.0);
        k.text_mid(
            &mut body,
            cx + 4.0,
            plot.y + lh / 2.0,
            s,
            &ax,
            TextAnchor::Start,
        );
    }
    g.push(body);
    let max_abs = yaxis.d0.abs().max(yaxis.d1.abs());
    for (si, l) in pts.iter().enumerate() {
        for (i, above) in label_points(l, &label_mode) {
            let (Some(q), Some(x)) = (l.get(i), xs_of(si).get(i)) else {
                continue;
            };
            let (Some(own), Some(topv)) = (q.own, q.v) else {
                continue;
            };
            let s = if percent {
                format!("{:.0}%", own * 100.0)
            } else {
                k.label(own, max_abs, Some(vc))
            };
            let half = k.tw(&s, &lstyle) / 2.0;
            let x = x.clamp(half, (k.w - half).max(half));
            let lh2 = lstyle.line_height();
            let y = sy(topv)
                + if above {
                    -(6.0 + lh2 / 2.0)
                } else {
                    6.0 + lh2 / 2.0
                };
            k.text_mid(g, x, y, s, &lstyle, TextAnchor::Middle);
        }
    }
    if end_labels && end_w > 0.0 {
        let mut ends: Vec<(usize, f64)> = pts
            .iter()
            .enumerate()
            .filter_map(|(si, l)| l.iter().rev().find_map(|q| q.v).map(|v| (si, sy(v))))
            .collect();
        ends.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let gap = name_style.line_height() + 1.0;
        for i in 1..ends.len() {
            let prev = ends.get(i - 1).map_or(f64::NEG_INFINITY, |e| e.1);
            if let Some(e) = ends.get_mut(i) {
                e.1 = e.1.max(prev + gap);
            }
        }
        for i in (0..ends.len()).rev() {
            let lim = ends.get(i + 1).map_or(plot.bottom(), |e| e.1 - gap);
            if let Some(e) = ends.get_mut(i) {
                e.1 = e.1.min(lim);
            }
        }
        for (si, y) in ends {
            let y = y.max(gap / 2.0);
            let s = k.fit(
                names.get(si).map_or("", String::as_str),
                &name_style,
                k.w - plot.right() - 16.0,
            );
            if s.is_empty() {
                continue;
            }
            dot(
                g,
                plot.right() + 8.0,
                y,
                3.5,
                Some(Paint::solid(color_of(si))),
                None,
            );
            k.text_mid(g, plot.right() + 15.0, y, s, &name_style, TextAnchor::Start);
        }
    }
    true
}

/// The runs of points that have a value (`get`), each `(index, value)`.
fn runs(l: &[Pt], get: impl Fn(&Pt) -> Option<f64>) -> Vec<Vec<(usize, f64)>> {
    let mut out = Vec::new();
    let mut run = Vec::new();
    for (i, q) in l.iter().enumerate() {
        match get(q) {
            Some(v) => run.push((i, v)),
            None if !run.is_empty() => out.push(std::mem::take(&mut run)),
            None => {}
        }
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

/// Points of a polyline.
type Polyline = Vec<(f64, f64)>;

/// A polyline split at `cx`: the part left of it and the part right of it
/// (both include the crossing point).
pub fn split_at_x(line: &[(f64, f64)], cx: f64) -> (Polyline, Polyline) {
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for (i, p) in line.iter().enumerate() {
        if p.0 <= cx {
            before.push(*p);
        } else {
            if let Some(prev) = i.checked_sub(1).and_then(|j| line.get(j))
                && prev.0 < cx
            {
                let t = (cx - prev.0) / (p.0 - prev.0);
                let c = (cx, prev.1 + (p.1 - prev.1) * t);
                before.push(c);
                after.push(c);
            } else if let Some(last) = before.last().copied().filter(|_| after.is_empty())
                && last.0 == cx
            {
                after.push(last);
            }
            after.push(*p);
        }
    }
    (before, after)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(key: f64, v: f64) -> Pt {
        Pt {
            key,
            v: Some(v),
            ..Pt::default()
        }
    }

    #[test]
    fn stacks_and_shares() {
        let mut s = vec![
            vec![pt(0.0, 2.0), pt(1.0, -1.0)],
            vec![pt(0.0, 3.0), pt(1.0, -2.0)],
        ];
        stack(&mut s, true, false);
        let tops: Vec<Option<f64>> = s.iter().flatten().map(|q| q.v).collect();
        assert_eq!(tops, vec![Some(2.0), Some(-1.0), Some(5.0), Some(-3.0)]);
        assert_eq!(
            s.get(1).and_then(|l| l.first()).map(|q| (q.base, q.own)),
            Some((2.0, Some(3.0)))
        );
        let mut p = vec![vec![pt(0.0, 1.0)], vec![pt(0.0, 3.0)]];
        stack(&mut p, true, true);
        let tops: Vec<Option<f64>> = p.iter().flatten().map(|q| q.v).collect();
        assert_eq!(tops, vec![Some(0.25), Some(1.0)]);
    }

    #[test]
    fn shading_splits_where_lines_cross() {
        let xs = [0.0, 1.0, 2.0];
        let a = [Some(1.0), Some(-1.0), None];
        let b = [Some(0.0), Some(0.0), Some(0.0)];
        let shapes = shade(&xs, &a, &b);
        assert_eq!(shapes.len(), 2);
        assert_eq!(shapes.first().map(|s| s.0), Some(1));
        assert_eq!(shapes.get(1).map(|s| s.0), Some(-1));
        assert!(shapes.iter().all(|(_, s)| s.contains(&(0.5, 0.0))));
    }

    #[test]
    fn labels_go_on_the_chosen_points() {
        let l = vec![
            Pt {
                own: Some(3.0),
                ..pt(0.0, 3.0)
            },
            Pt {
                own: Some(9.0),
                ..pt(1.0, 9.0)
            },
            Pt {
                own: Some(1.0),
                ..pt(2.0, 1.0)
            },
            Pt::default(),
        ];
        assert_eq!(label_points(&l, "last"), vec![(2, true)]);
        assert_eq!(label_points(&l, "minmax"), vec![(1, true), (2, false)]);
        assert_eq!(label_points(&l, "all").len(), 3);
        assert!(label_points(&l, "none").is_empty());
    }

    #[test]
    fn lines_split_at_the_forecast() {
        let (a, b) = split_at_x(&[(0.0, 0.0), (10.0, 10.0), (20.0, 0.0)], 5.0);
        assert_eq!(a, vec![(0.0, 0.0), (5.0, 5.0)]);
        assert_eq!(b, vec![(5.0, 5.0), (10.0, 10.0), (20.0, 0.0)]);
        assert_eq!(iso_serial("2025-01-01"), Some(45658.0));
        assert_eq!(iso_serial("2025-13-01"), None);
        assert_eq!(iso_serial("x"), None);
    }
}
