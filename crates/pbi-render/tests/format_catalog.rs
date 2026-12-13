//! The Format pane's property catalog against the renderer (M19 slice 1).
//!
//! Every descriptor of [`pbi_render::formatting::catalog`] is rendered on
//! the Acme Outfitters example: for each visual type it applies to, up to
//! four visuals of that type are rendered alone, once with a baseline (the
//! visual's own formatting plus the properties the descriptor requires,
//! such as `show`) and once with a probe value different from the
//! effective one. An implemented descriptor must change the SVG of at
//! least one of them; a planned one must change none (so the status in the
//! catalog and `docs/VISUALS.md` stays honest). Every family of the slice
//! (title, background, border, legend, axes, gridlines, data labels,
//! colors, card text, table grid, headers, values, totals) must have
//! verified implemented descriptors.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod acme_support;

use std::collections::{BTreeMap, BTreeSet};

use acme_support::{ACME_REPORTS, acme, report_index, theme};
use pbi_model::{Page, Report, Visual};
use pbi_pbir::objects::{property_for, set_property};
use pbi_render::formatting::{
    ColorValue, EnumValue, Family, FormatValue, PropertyDescriptor, Scope, SelectorKind, Status,
    ValueKind, catalog, effective_value, encode, find,
};
use pbi_render::query::{InteractionState, QueryEnv};
use pbi_render::svg::{SvgOptions, to_svg};
use pbi_render::theme::ThemeResolver;
use pbi_render::visuals::{PageRenderOptions, render_report_page};
use pbi_session::Session;
use serde_json::{Value, json};

/// Visuals rendered per (descriptor, visual type).
const PER_TYPE: usize = 4;

struct Target {
    report: usize,
    page: Page,
    visual: Visual,
}

fn targets(session: &Session) -> BTreeMap<String, Vec<Target>> {
    let mut out: BTreeMap<String, Vec<Target>> = BTreeMap::new();
    for short in ACME_REPORTS {
        let ri = report_index(session, short);
        let report = &session.document().reports[ri];
        for page in &report.pages {
            for v in &page.visuals {
                if v.is_hidden || !pbi_render::formatting::is_supported(&v.visual_type) {
                    continue;
                }
                let list = out.entry(v.visual_type.clone()).or_default();
                if list.len() < PER_TYPE {
                    list.push(Target {
                        report: ri,
                        page: page.clone(),
                        visual: v.clone(),
                    });
                }
            }
        }
    }
    out
}

fn render_alone(
    session: &Session,
    report: &Report,
    theme: &ThemeResolver,
    page: &Page,
    visual: &Visual,
) -> String {
    let mut v = visual.clone();
    v.parent_group_name = None;
    v.is_hidden = false;
    // Room for labels and legends: the probes test the formatting, not the fit.
    v.position.x = 0.0;
    v.position.y = 0.0;
    v.position.width = v.position.width.max(900.0);
    v.position.height = v.position.height.max(600.0);
    let mut pg = page.clone();
    pg.visuals = vec![v];
    let env = QueryEnv::from_session(session);
    let rendered = render_report_page(
        &env,
        report,
        &pg,
        theme,
        &InteractionState::default(),
        &PageRenderOptions::default(),
    );
    to_svg(&rendered.scene, &SvgOptions::default())
}

fn bag_mut(v: &mut Visual, scope: Scope) -> &mut Value {
    match scope {
        Scope::Objects => &mut v.objects,
        Scope::Container => &mut v.container_objects,
    }
}

fn set(v: &mut Visual, d: &PropertyDescriptor, selector: Option<&Value>, value: &FormatValue) {
    let encoded = encode(d, value).unwrap_or_else(|e| panic!("{}: {e}", d.id()));
    set_property(bag_mut(v, d.scope), d.object, d.property, selector, encoded).unwrap();
}

/// The visual with every property `d` requires set (transitively), plus
/// the context a few properties need to be visible at all:
/// - `title.titleWrap`: a title too long for one line;
/// - `padding.top`: no title (the title band replaces the top padding);
/// - `dataPoint.*`: no `Series` field (series values have their own colors).
fn baseline(v: &Visual, d: &PropertyDescriptor) -> Visual {
    let mut out = v.clone();
    let general = |o: &str, p: &str| find(&v.visual_type, o, p).unwrap();
    match (d.object, d.property) {
        ("title", "titleWrap") => set(
            &mut out,
            general("title", "text"),
            None,
            &FormatValue::Text(
                "A deliberately long visual title that cannot fit on a single line of the visual header band at all, "
                    .repeat(4),
            ),
        ),
        ("padding", "top") => set(&mut out, general("title", "show"), None, &FormatValue::Bool(false)),
        ("dataPoint", "defaultColor") => {
            // `defaultColor` applies to a single series: one measure, no Series field.
            out.projections.retain(|p| p.role != "Series");
            let mut seen_y = false;
            out.projections.retain(|p| {
                if p.role != "Y" {
                    return true;
                }
                let keep = !seen_y;
                seen_y = true;
                keep
            });
        }
        ("dataPoint", _) => out.projections.retain(|p| p.role != "Series"),
        _ => {}
    }
    let mut cur = *d;
    for _ in 0..4 {
        let Some((req, value)) = cur.requires else {
            break;
        };
        let Some(rd) = find(&v.visual_type, d.object, req) else {
            break;
        };
        set(&mut out, rd, None, &FormatValue::Bool(value));
        cur = *rd;
    }
    out
}

/// Probe values to try: one different from the current value, or both
/// booleans when the current one is automatic.
fn probes(d: &PropertyDescriptor, current: Option<&FormatValue>) -> Vec<FormatValue> {
    if d.kind == ValueKind::Bool && current.is_none() {
        return vec![FormatValue::Bool(true), FormatValue::Bool(false)];
    }
    vec![probe(d, current)]
}

fn probe(d: &PropertyDescriptor, current: Option<&FormatValue>) -> FormatValue {
    let pick = |candidates: Vec<FormatValue>| {
        candidates
            .iter()
            .find(|c| Some(*c) != current)
            .cloned()
            .unwrap_or_else(|| candidates[0].clone())
    };
    let numbers = |list: &[f64]| list.iter().map(|n| FormatValue::Number(*n)).collect();
    match d.kind {
        ValueKind::Bool => FormatValue::Bool(!matches!(current, Some(FormatValue::Bool(true)))),
        ValueKind::Number { min, max } => match d.property {
            "start" => pick(numbers(&[-10_000_000.0, -20_000_000.0])),
            "end" => pick(numbers(&[10_000_000_000.0, 20_000_000_000.0])),
            _ => pick(numbers(&[
                (min + (max - min) * 0.37).round(),
                (min + (max - min) * 0.11).round(),
            ])),
        },
        ValueKind::Integer { .. } => pick(numbers(&[3.0, 1.0])),
        ValueKind::FontSize => pick(numbers(&[23.0, 9.0])),
        ValueKind::Text => pick(vec![
            FormatValue::Text("Format probe".into()),
            FormatValue::Text("Other probe".into()),
        ]),
        ValueKind::FontFamily => pick(vec![
            FormatValue::Text("Calibri".into()),
            FormatValue::Text("Segoe UI Bold".into()),
        ]),
        ValueKind::Enum(options) => pick(
            options
                .iter()
                .map(|o| match o.value {
                    EnumValue::Text(t) => FormatValue::Text(t.to_owned()),
                    EnumValue::Number(n) => FormatValue::Number(n),
                })
                .collect(),
        ),
        ValueKind::Color => pick(vec![
            FormatValue::Color(ColorValue::Hex("#D10A7E".into())),
            FormatValue::Color(ColorValue::Hex("#1A2B3C".into())),
        ]),
    }
}

/// `{"metadata": queryRef}` of the visual's first measure in `Y`.
fn measure_selector(v: &Visual) -> Option<Value> {
    v.projections
        .iter()
        .find(|p| p.role == "Y" && p.field.is_measure())
        .or_else(|| v.projections.iter().find(|p| p.role == "Y"))
        .map(|p| json!({"metadata": p.query_ref}))
}

/// `true` if setting `d` to a probe value changes the render of `t`.
fn changes(session: &Session, t: &Target, d: &PropertyDescriptor) -> bool {
    let report = &session.document().reports[t.report];
    let theme = theme(session, t.report);
    let base = baseline(&t.visual, d);
    let selector = match d.selector {
        SelectorKind::None => None,
        SelectorKind::PerMeasure => match measure_selector(&base) {
            Some(s) => Some(s),
            None => return false,
        },
    };
    let current = match &selector {
        None => effective_value(&theme.visual(&base), d),
        Some(s) => {
            let bag = match d.scope {
                Scope::Objects => &base.objects,
                Scope::Container => &base.container_objects,
            };
            property_for(bag, d.object, d.property, Some(s))
                .and_then(|raw| pbi_render::formatting::decode(d, raw))
        }
    };
    let before = render_alone(session, report, &theme, &t.page, &base);
    probes(d, current.as_ref()).iter().any(|value| {
        let mut probed = base.clone();
        set(&mut probed, d, selector.as_ref(), value);
        render_alone(session, report, &theme, &t.page, &probed) != before
    })
}

/// Properties whose effect depends on data the Acme visuals of a type do
/// not have; they must still change the render of another type they apply
/// to (same renderer code). `(visual type, object.property or object.*,
/// reason)`.
const DATA_DEPENDENT: &[(&str, &str, &str)] = &[
    (
        "clusteredColumnChart",
        "legend.*",
        "Acme's clustered column charts have one measure and no Legend field: no legend is drawn",
    ),
    (
        "clusteredBarChart",
        "legend.showTitle",
        "Acme's clustered bar charts have no Legend field: a legend of measures has no title",
    ),
    (
        "lineChart",
        "legend.showTitle",
        "Acme's line charts have no Legend field: a legend of measures has no title",
    ),
    (
        "stackedColumnChart",
        "labels.*",
        "Acme's stacked column chart (one column per store, a segment per category) has segments shorter than a label line in the default font: no label fits",
    ),
    (
        "pieChart",
        "labels.labelDisplayUnits",
        "Acme's pie charts show a measure with a dynamic format string, which sets the units itself",
    ),
];

fn exempt(vt: &str, id: &str) -> bool {
    DATA_DEPENDENT.iter().any(|(t, p, _)| {
        *t == vt
            && (*p == id
                || p.strip_suffix(".*")
                    .is_some_and(|o| id.split('.').next() == Some(o)))
    })
}

#[test]
fn every_descriptor_status_matches_the_renderer() {
    let Some(session) = acme() else { return };
    let targets = targets(session);
    let mut failures = Vec::new();
    let mut verified: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut planned = BTreeSet::new();
    for d in catalog() {
        let mut changed_somewhere = false;
        let mut exempted = Vec::new();
        for vt in d.visual_types {
            let Some(list) = targets.get(*vt) else {
                failures.push(format!("{vt}: no Acme visual to test {}", d.id()));
                continue;
            };
            let changed = list.iter().any(|t| changes(session, t, d));
            changed_somewhere |= changed;
            if !changed && d.status == Status::Implemented && exempt(vt, &d.id()) {
                exempted.push(*vt);
                continue;
            }
            match (d.status, changed) {
                (Status::Implemented, true) => {
                    *verified.entry(d.family.as_str()).or_default() += 1;
                }
                (Status::Implemented, false) => failures.push(format!(
                    "{vt}: implemented {} does not change the render",
                    d.id()
                )),
                (Status::Planned, true) => failures.push(format!(
                    "{vt}: planned {} changes the render (mark it implemented)",
                    d.id()
                )),
                (Status::Planned, false) => {
                    planned.insert(d.id());
                }
            }
        }
        if !exempted.is_empty() && !changed_somewhere {
            failures.push(format!(
                "{}: changes no render (exempted on {exempted:?})",
                d.id()
            ));
        }
    }
    println!("verified per family: {verified:?}; planned: {planned:?}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for family in [
        Family::Title,
        Family::Background,
        Family::Border,
        Family::Padding,
        Family::Legend,
        Family::Axes,
        Family::Gridlines,
        Family::DataLabels,
        Family::Colors,
        Family::CardText,
        Family::TableGrid,
        Family::TableHeaders,
        Family::TableValues,
        Family::Totals,
    ] {
        assert!(
            verified.get(family.as_str()).copied().unwrap_or(0) > 0,
            "no verified descriptor of family {}",
            family.as_str()
        );
    }
}

#[test]
fn resetting_restores_the_render() {
    let Some(session) = acme() else { return };
    let targets = targets(session);
    let t = &targets["clusteredColumnChart"][0];
    let report = &session.document().reports[t.report];
    let theme = theme(session, t.report);
    let original = render_alone(session, report, &theme, &t.page, &t.visual);
    let d = find("clusteredColumnChart", "border", "color").unwrap();
    let mut edited = t.visual.clone();
    set(
        &mut edited,
        d,
        None,
        &FormatValue::Color(ColorValue::Hex("#D10A7E".into())),
    );
    assert_ne!(
        render_alone(session, report, &theme, &t.page, &edited),
        original
    );
    pbi_pbir::objects::remove_property(&mut edited.container_objects, "border", "color", None)
        .unwrap();
    // Container objects that were absent before stay absent after a reset.
    if t.visual.container_objects.is_null() {
        assert!(edited.container_objects.is_null());
    }
    assert_eq!(
        render_alone(session, report, &theme, &t.page, &edited),
        original
    );
}
