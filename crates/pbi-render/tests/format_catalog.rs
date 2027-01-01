//! The Format pane's property catalog against the renderer (M19 slice 1).
//!
//! Every descriptor of [`pbi_render::formatting::catalog`] is rendered on
//! the Acme Outfitters example (DashCraft's own visual types, which the
//! example does not use, on the synthetic model of `extended_support`):
//! for each visual type it applies to, up to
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
mod extended_support;
mod query_support;

use std::collections::{BTreeMap, BTreeSet};

use acme_support::{ACME_REPORTS, acme, report_index, theme};
use extended_support::{c, m, objects, visual};
use pbi_model::{FieldExpr, Page, Report, Visual};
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

/// Where a target visual comes from.
#[derive(Clone, Copy)]
enum Source {
    /// Report `n` of the Acme Outfitters example.
    Acme(usize),
    /// The synthetic model of `extended_support` (DashCraft's own types,
    /// which the example does not use).
    Synthetic,
}

struct Target {
    source: Source,
    page: Page,
    visual: Visual,
}

/// The models the targets render against.
struct World<'a> {
    session: &'a Session,
    acme: QueryEnv,
    reports: Vec<Report>,
    synthetic: QueryEnv,
    report: Report,
}

impl<'a> World<'a> {
    fn new(session: &'a Session) -> Self {
        World {
            session,
            acme: QueryEnv::from_session(session),
            reports: session.document().reports.clone(),
            synthetic: extended_support::env(),
            report: Report {
                name: "r".into(),
                ..Report::default()
            },
        }
    }

    fn report(&self, t: &Target) -> &Report {
        match t.source {
            Source::Acme(ri) => &self.reports[ri],
            Source::Synthetic => &self.report,
        }
    }

    fn env(&self, t: &Target) -> &QueryEnv {
        match t.source {
            Source::Acme(_) => &self.acme,
            Source::Synthetic => &self.synthetic,
        }
    }

    fn theme(&self, t: &Target) -> ThemeResolver {
        match t.source {
            Source::Acme(ri) => theme(self.session, ri),
            Source::Synthetic => ThemeResolver::default(),
        }
    }

    /// Renders `visual` alone on the page of `t`.
    fn render(&self, t: &Target, theme: &ThemeResolver, visual: &Visual) -> String {
        render_alone(self.env(t), self.report(t), theme, &t.page, visual)
    }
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
                        source: Source::Acme(ri),
                        page: page.clone(),
                        visual: v.clone(),
                    });
                }
            }
        }
    }
    synthetic_targets(&mut out);
    out
}

/// Visuals of DashCraft's own types on the synthetic model, with the
/// formatting some options need to be visible at all (a density curve,
/// fixed link colors, quadrants at fixed values, a legend title, ...).
fn synthetic_targets(out: &mut BTreeMap<String, Vec<Target>>) {
    type Wells = Vec<(&'static str, FieldExpr)>;
    let wide = || FieldExpr::measure("Wide", "Wide Value");
    // `=Name` is a measure of `Sales`, anything else a column.
    let sales = |w: &[(&'static str, &str)]| -> Wells {
        w.iter()
            .map(|(role, f)| {
                let field = match f.strip_prefix('=') {
                    Some(measure) => m(measure),
                    None => c("Sales", f),
                };
                (*role, field)
            })
            .collect()
    };
    let org = || -> Wells {
        ["id", "parent", "label", "value"]
            .into_iter()
            .zip(["Id", "Parent", "Name", "Headcount"])
            .map(|(role, col)| (role, c("Org", col)))
            .collect()
    };
    let sets =
        |table: &str| -> Wells { vec![("item", c(table, "Item")), ("set", c(table, "Group"))] };
    let flows = || -> Wells {
        vec![
            ("source", c("Flows", "Source")),
            ("destination", c("Flows", "Destination")),
            ("weight", c("Flows", "Weight")),
        ]
    };
    let by_step = |axis: &'static str| -> Wells {
        vec![
            (axis, c("Wide", "Step")),
            ("series", c("Wide", "Name")),
            ("value", wide()),
        ]
    };
    let histogram = sales(&[("values", "Amount"), ("frequency", "=Row Count")]);
    let dumbbell = sales(&[
        ("category", "Product"),
        ("start", "=Total Cost"),
        ("end", "=Total Amount"),
    ]);
    let scatter = sales(&[
        ("details", "Product"),
        ("x", "=Total Amount"),
        ("y", "=Total Cost"),
    ]);
    let by_month = sales(&[
        ("axis", "Month"),
        ("series", "Region"),
        ("value", "=Total Amount"),
    ]);
    let waterfall = sales(&[("category", "Product"), ("values", "=Variance")]);
    let kpi = sales(&[
        ("trend", "Month"),
        ("value", "=Total Amount"),
        ("target", "=Total Target"),
    ]);
    type Opts = &'static [(&'static str, &'static str, &'static str)];
    let spec = sales(&[
        ("category", "Product"),
        ("values", "=Total Amount"),
        ("values", "=Total Cost"),
    ]);
    let list: Vec<(&str, Wells, Opts)> = vec![
        ("dashcraftSpec", spec.clone(), &[]),
        (
            "dashcraftSpec",
            spec,
            &[("legend", "titleText", "'Measures'")],
        ),
        ("dashcraftHistogram", histogram.clone(), &[]),
        (
            "dashcraftHistogram",
            histogram,
            &[("bins", "curve", "true")],
        ),
        (
            "dashcraftBulletChart",
            sales(&[
                ("category", "Region"),
                ("value", "=Total Amount"),
                ("target", "=Total Target"),
            ]),
            &[],
        ),
        (
            "dashcraftBoxPlot",
            sales(&[
                ("category", "Region"),
                ("sample", "Day"),
                ("value", "=Total Amount"),
            ]),
            &[],
        ),
        (
            "dashcraftBoxPlot",
            vec![
                ("category", c("Wide", "Name")),
                ("sample", c("Wide", "Step")),
                ("value", wide()),
            ],
            &[],
        ),
        ("dashcraftDumbbellChart", dumbbell.clone(), &[]),
        (
            "dashcraftDumbbellChart",
            dumbbell,
            &[("legend", "titleText", "'Measures'")],
        ),
        ("dashcraftOrgChart", org(), &[]),
        (
            "dashcraftOrgChart",
            vec![
                ("id", c("Teams", "Id")),
                ("parent", c("Teams", "Parent")),
                ("label", c("Teams", "Name")),
            ],
            &[],
        ),
        ("dashcraftVennDiagram", sets("Members"), &[]),
        ("dashcraftVennDiagram", sets("Quads"), &[]),
        ("dashcraftVennDiagram", sets("Pairs"), &[]),
        (
            "dashcraftMarimekkoChart",
            sales(&[
                ("category", "Region"),
                ("series", "Product"),
                ("value", "=Total Amount"),
            ]),
            &[],
        ),
        ("dashcraftMarimekkoChart", by_step("category"), &[]),
        (
            "dashcraftCalendarHeatmap",
            sales(&[("date", "Day"), ("value", "=Total Amount")]),
            &[],
        ),
        ("dashcraftSankeyDiagram", flows(), &[]),
        (
            "dashcraftSankeyDiagram",
            flows(),
            &[("links", "colorBy", "'fixed'")],
        ),
        (
            "dashcraftScatterChart",
            sales(&[
                ("details", "Day"),
                ("legend", "Region"),
                ("x", "=Total Amount"),
                ("y", "=Total Cost"),
                ("size", "=Total Units"),
            ]),
            &[],
        ),
        ("dashcraftScatterChart", scatter.clone(), &[]),
        (
            "dashcraftScatterChart",
            scatter,
            &[
                ("quadrants", "show", "true"),
                ("quadrants", "at", "'value'"),
                ("quadrants", "x", "8000D"),
                ("quadrants", "y", "5000D"),
            ],
        ),
        (
            "dashcraftLineAreaChart",
            sales(&[
                ("axis", "Day"),
                ("value", "=Total Amount"),
                ("value2", "=Total Target"),
            ]),
            &[
                ("threshold", "show", "true"),
                ("threshold", "value", "190D"),
                ("forecast", "from", "'2025-09-01'"),
            ],
        ),
        ("dashcraftLineAreaChart", by_month.clone(), &[]),
        (
            "dashcraftLineAreaChart",
            by_month,
            &[("labels", "endLabels", "false")],
        ),
        ("dashcraftLineAreaChart", by_step("axis"), &[]),
        ("dashcraftWaterfallChart", waterfall.clone(), &[]),
        (
            "dashcraftWaterfallChart",
            sales(&[
                ("category", "Region"),
                ("group", "Product"),
                ("values", "=Variance"),
            ]),
            &[],
        ),
        (
            "dashcraftWaterfallChart",
            waterfall,
            &[("waterfall", "subtotalEvery", "2L")],
        ),
        (
            "dashcraftWaterfallChart",
            sales(&[
                ("category", "Product"),
                ("values", "=Variance"),
                ("values", "=Amount PY"),
                ("target", "=Total Target"),
            ]),
            &[],
        ),
        (
            "dashcraftGaugeKpi",
            sales(&[("value", "=Total Amount"), ("target", "=Total Target")]),
            &[],
        ),
        (
            "dashcraftGaugeKpi",
            kpi.clone(),
            &[("gauge", "style", "'kpi'")],
        ),
        (
            "dashcraftGaugeKpi",
            kpi,
            &[
                ("gauge", "style", "'kpi'"),
                ("gauge", "lowerIsBetter", "true"),
            ],
        ),
        (
            "dashcraftGaugeKpi",
            sales(&[("value", "=Total Amount")]),
            &[
                ("range", "max", "60000D"),
                ("range", "target", "45000D"),
                ("range", "threshold1", "10000D"),
                ("range", "threshold2", "20000D"),
                ("range", "threshold3", "30000D"),
            ],
        ),
    ];
    for (i, (vt, wells, props)) in list.into_iter().enumerate() {
        let presets = if props.is_empty() {
            Value::Null
        } else {
            objects(props)
        };
        let mut v = visual(vt, wells, presets);
        v.name = format!("v{i}");
        let page = Page {
            name: "p1".into(),
            display_name: "Page 1".into(),
            ..Page::default()
        };
        out.entry(vt.to_owned()).or_default().push(Target {
            source: Source::Synthetic,
            page,
            visual: v,
        });
    }
}

fn render_alone(
    env: &QueryEnv,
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
    let rendered = render_report_page(
        env,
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
/// - `subTitle.show`: a subtitle text (an empty subtitle draws nothing);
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
        ("subTitle", "show") => set(
            &mut out,
            general("subTitle", "text"),
            None,
            &FormatValue::Text("Probe subtitle".into()),
        ),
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

/// Probe values to try: one different from the current value, both
/// booleans when the current one is automatic, or every other option of
/// a list (`Auto` or `None` display units draw the same text).
fn probes(d: &PropertyDescriptor, current: Option<&FormatValue>) -> Vec<FormatValue> {
    if d.kind == ValueKind::Bool && current.is_none() {
        return vec![FormatValue::Bool(true), FormatValue::Bool(false)];
    }
    if let ValueKind::Enum(options) = d.kind {
        return options
            .iter()
            .map(|o| match o.value {
                EnumValue::Text(t) => FormatValue::Text(t.to_owned()),
                EnumValue::Number(n) => FormatValue::Number(n),
            })
            .filter(|v| Some(v) != current)
            .collect();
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
fn changes(world: &World, t: &Target, d: &PropertyDescriptor) -> bool {
    let theme = world.theme(t);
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
    let before = world.render(t, &theme, &base);
    probes(d, current.as_ref()).iter().any(|value| {
        let mut probed = base.clone();
        set(&mut probed, d, selector.as_ref(), value);
        world.render(t, &theme, &probed) != before
    })
}

const ONE_MEASURE: &str = "Acme's charts of this type have one measure: Power BI shows the color set for it only in a legend";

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
    ("clusteredColumnChart", "dataPoint.fill", ONE_MEASURE),
    ("stackedBarChart", "dataPoint.fill", ONE_MEASURE),
    ("stackedColumnChart", "dataPoint.fill", ONE_MEASURE),
    (
        "hundredPercentStackedBarChart",
        "dataPoint.fill",
        ONE_MEASURE,
    ),
    (
        "hundredPercentStackedColumnChart",
        "dataPoint.fill",
        ONE_MEASURE,
    ),
    (
        "pieChart",
        "labels.labelDisplayUnits",
        "Acme's pie charts show a measure with a dynamic format string, which sets the units itself",
    ),
];

/// Objects the app's interactive canvas draws, not static renders: they
/// must not change the SVG (`pbi-ops`' `visual_header_formatting_reaches_the_canvas`
/// checks that the canvas reports them).
const APP_DRAWN: &[&str] = &["visualHeader"];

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
    let world = World::new(session);
    let targets = targets(session);
    let mut failures = Vec::new();
    let mut verified: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut planned = BTreeSet::new();
    for d in catalog() {
        let mut changed_somewhere = false;
        let mut exempted = Vec::new();
        for vt in d.visual_types {
            let Some(list) = targets.get(*vt) else {
                failures.push(format!("{vt}: no visual to test {}", d.id()));
                continue;
            };
            let changed = list.iter().any(|t| changes(&world, t, d));
            if APP_DRAWN.contains(&d.object) {
                if changed {
                    failures.push(format!(
                        "{vt}: app-drawn {} changes the static render",
                        d.id()
                    ));
                }
                continue;
            }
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
        Family::Layout,
        Family::Analytics,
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
    let world = World::new(session);
    let targets = targets(session);
    let t = &targets["clusteredColumnChart"][0];
    let theme = world.theme(t);
    let original = world.render(t, &theme, &t.visual);
    let d = find("clusteredColumnChart", "border", "color").unwrap();
    let mut edited = t.visual.clone();
    set(
        &mut edited,
        d,
        None,
        &FormatValue::Color(ColorValue::Hex("#D10A7E".into())),
    );
    assert_ne!(world.render(t, &theme, &edited), original);
    pbi_pbir::objects::remove_property(&mut edited.container_objects, "border", "color", None)
        .unwrap();
    // Container objects that were absent before stay absent after a reset.
    if t.visual.container_objects.is_null() {
        assert!(edited.container_objects.is_null());
    }
    assert_eq!(world.render(t, &theme, &edited), original);
}

/// Renders `visual` alone and returns the text of its SVG.
fn render_with(world: &World, t: &Target, edit: impl FnOnce(&mut Visual)) -> String {
    let mut v = t.visual.clone();
    edit(&mut v);
    world.render(t, &world.theme(t), &v)
}

#[test]
fn subtitle_draws_under_the_title_and_moves_the_content_down() {
    let Some(session) = acme() else { return };
    let world = World::new(session);
    let targets = targets(session);
    let t = &targets["clusteredColumnChart"][0];
    let general = |o: &str, p: &str| find("clusteredColumnChart", o, p).unwrap();
    let text = FormatValue::Text("Probe subtitle".into());
    let plain = render_with(&world, t, |_| {});
    let hidden = render_with(&world, t, |v| {
        set(v, general("subTitle", "text"), None, &text)
    });
    assert_eq!(hidden, plain, "subTitle.text without subTitle.show");
    let empty = render_with(&world, t, |v| {
        set(
            v,
            general("subTitle", "show"),
            None,
            &FormatValue::Bool(true),
        );
    });
    assert_eq!(empty, plain, "an empty subtitle draws nothing");
    let shown = render_with(&world, t, |v| {
        set(
            v,
            general("subTitle", "show"),
            None,
            &FormatValue::Bool(true),
        );
        set(v, general("subTitle", "text"), None, &text);
    });
    assert!(shown.contains("Probe subtitle"), "subtitle text drawn");
    assert_ne!(shown, plain);
}

#[test]
fn card_display_units_scale_the_callout() {
    let Some(session) = acme() else { return };
    let world = World::new(session);
    let targets = targets(session);
    for (vt, object) in [("card", "labels"), ("cardVisual", "value")] {
        let Some(list) = targets.get(vt) else {
            panic!("no Acme {vt}");
        };
        let d = find(vt, object, "labelDisplayUnits").unwrap();
        let scaled = list.iter().any(|t| {
            let plain = render_with(&world, t, |_| {});
            let thousands = render_with(&world, t, |v| {
                set(v, d, None, &FormatValue::Number(1000.0));
            });
            let none = render_with(&world, t, |v| set(v, d, None, &FormatValue::Number(1.0)));
            thousands != plain
                && thousands.contains("K<")
                && none
                    == render_with(&world, t, |v| {
                        set(v, d, None, &FormatValue::Number(0.0));
                    })
        });
        assert!(
            scaled,
            "{vt}: {object}.labelDisplayUnits = K scales a value"
        );
    }
}

#[test]
fn the_visual_cache_rerenders_a_visual_after_a_format_edit() {
    use pbi_render::query::QueryLimits;
    use pbi_render::visuals::{
        PageViewState, VisualCache, query_page_data, render_interactive_page_cached,
    };
    let Some(session) = acme() else { return };
    let world = World::new(session);
    let targets = targets(session);
    let t = &targets["clusteredColumnChart"][0];
    let report = world.report(t);
    let theme = world.theme(t);
    let env = &world.acme;
    let state = InteractionState::default();
    let data = query_page_data(env, report, &t.page, &state, &QueryLimits::default());
    let opts = PageRenderOptions::default();
    let view = PageViewState::new();
    let cache = VisualCache::new();
    let render = |page: &Page| {
        let cached = render_interactive_page_cached(
            report,
            page,
            &theme,
            &state,
            &opts,
            &view,
            &data,
            Some(&cache),
        );
        let fresh =
            render_interactive_page_cached(report, page, &theme, &state, &opts, &view, &data, None);
        let svg = to_svg(&cached.page.scene, &SvgOptions::default());
        assert_eq!(svg, to_svg(&fresh.page.scene, &SvgOptions::default()));
        (svg, cached.reused)
    };
    let (before, _) = render(&t.page);
    let (warm, reused) = render(&t.page);
    assert_eq!(warm, before);
    assert!(
        reused.contains(&t.visual.name),
        "warm render reuses the visual"
    );
    // `objects` and `visualContainerObjects` are part of the fingerprint.
    for (object, property, value) in [
        (
            "title",
            "fontColor",
            FormatValue::Color(ColorValue::Hex("#D10A7E".into())),
        ),
        (
            "border",
            "color",
            FormatValue::Color(ColorValue::Hex("#1A2B3C".into())),
        ),
    ] {
        let mut page = t.page.clone();
        let v = page
            .visuals
            .iter_mut()
            .find(|v| v.name == t.visual.name)
            .unwrap();
        if object == "border" {
            let show = find(&v.visual_type, "border", "show").unwrap();
            set(v, show, None, &FormatValue::Bool(true));
        }
        let d = find(&v.visual_type, object, property).unwrap();
        set(v, d, None, &value);
        let (after, reused) = render(&page);
        assert_ne!(after, before, "{object}.{property} changes the page");
        assert!(
            !reused.contains(&t.visual.name),
            "{object}.{property}: the edited visual is rendered again"
        );
    }
}
