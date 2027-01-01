//! Properties whose value comes from a measure: a title, a button text, a
//! color or an axis bound with `{"expr": {"Measure": …}}` in place of a
//! literal. They are evaluated under the visual's own filters, without its
//! groups, and stand in the definition as literals before it is drawn.

use std::borrow::Cow;
use std::collections::HashMap;

use pbi_model::{FieldExpr, Page, Projection, Report, Visual};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use super::{InteractionState, QueryEnv, QueryLimits, QueryWarning, WarningScope};
use crate::conditional::color::parse_css_color;
use crate::conditional::{
    CfRule, Input, colors_data_points, input_key, legend_visual, needs_points, per_cell,
    whole_visual_gradient, whole_visual_rules,
};
use crate::dataview::{CellValue, DataView};
use crate::visuals::page::PageData;

/// A property that took its value from a measure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoundProperty {
    /// In the container's formatting (`visualContainerObjects`), not the visual's own.
    pub container: bool,
    /// JSON pointer to the property's expression.
    pub pointer: String,
    /// The value as an expression of the report format.
    pub value: Json,
}

/// Properties that hold a field on purpose: they name it, they don't show its value.
const NOT_VALUES: &[&str] = &[
    "sourceField",
    "altText",
    "dynamicLabelTitle",
    "dynamicLabelValue",
    "dynamicLabelDetail",
];

/// Properties whose literal is a number.
const NUMBERS: &[&str] = &[
    "value",
    "start",
    "end",
    "minimum",
    "maximum",
    "transparency",
];

/// One property bound to a field.
struct Binding {
    container: bool,
    pointer: String,
    /// The property, for warnings (`title.fontColor`).
    origin: String,
    number: bool,
    color: bool,
    source: Source,
}

impl Binding {
    /// The JSON that replaces the binding once `cell` is known.
    fn value_of(&self, cell: &CellValue) -> Json {
        let css = if self.color {
            parse_css_color(&cell.formatted)
        } else {
            None
        };
        match css {
            _ if cell.is_blank() => literal_expr("''"),
            Some(color) => literal_expr(&format!("'{}'", color.to_hex_alpha())),
            None => literal_expr(&literal(cell, self.number)),
        }
    }
}

/// Where the value of a property comes from.
enum Source {
    Field(FieldExpr),
    Rules(Box<CfRule>),
    /// A gradient over a field: the bound value is the gradient with a number as its input.
    Gradient(FieldExpr, Json),
}

/// Reads a bound color: a field, or rules over one.
fn color_source(expr: &Json) -> Option<Source> {
    value_field(expr)
        .map(Source::Field)
        .or_else(|| whole_visual_rules(expr).map(|rule| Source::Rules(Box::new(rule))))
        .or_else(|| whole_visual_gradient(expr).map(|input| Source::Gradient(input, expr.clone())))
}

/// `true` when the color `value` of `entry` is evaluated once for the whole visual.
pub(crate) fn takes_one_color(visual: &Visual, object: &str, entry: &Json, value: &Json) -> bool {
    let one_series = entry.pointer("/selector/metadata").is_some()
        && !matches!(visual.visual_type.as_str(), "waterfallChart");
    entry.pointer("/selector/data").is_none()
        && (object != "dataPoint" || one_series || colors_data_points(visual))
        && value
            .pointer("/solid/color/expr")
            .and_then(color_source)
            .is_some()
}

/// A measure or an aggregated column; a plain column has no single value.
fn value_field(expr: &Json) -> Option<FieldExpr> {
    let whole =
        expr.get("Measure").is_some() || expr.pointer("/Aggregation/Expression/Column").is_some();
    if whole {
        crate::conditional::field(expr)
    } else {
        None
    }
}

/// Finds the bound properties of `visual`, in its own objects or its container's.
fn collect(visual: &Visual, container: bool, out: &mut Vec<Binding>) {
    let objects = if container {
        &visual.container_objects
    } else {
        &visual.objects
    };
    let Some(objects) = objects.as_object() else {
        return;
    };
    for (object, entries) in objects {
        for (at, entry) in entries.as_array().into_iter().flatten().enumerate() {
            if entry.pointer("/selector/data").is_some() {
                continue;
            }
            let Some(properties) = entry.get("properties").and_then(Json::as_object) else {
                continue;
            };
            for (name, value) in properties {
                if NOT_VALUES.contains(&name.as_str())
                    || (!container
                        && (per_cell(visual, object, name)
                            || needs_points(visual, object, name, entry, value)))
                {
                    continue;
                }
                let (nested, source) = match value.get("expr") {
                    Some(expr) => ("", value_field(expr).map(Source::Field)),
                    None => (
                        "/solid/color",
                        value.pointer("/solid/color/expr").and_then(color_source),
                    ),
                };
                let Some(source) = source else {
                    continue;
                };
                out.push(Binding {
                    container,
                    pointer: format!("/{object}/{at}/properties/{name}{nested}/expr"),
                    origin: format!("{object}.{name}"),
                    color: !nested.is_empty(),
                    number: NUMBERS.contains(&name.as_str()),
                    source,
                });
            }
        }
    }
}

/// `cell` as a PBIR literal (`12D`, `'text'`).
fn literal(cell: &CellValue, number: bool) -> String {
    if number && let Some(n) = cell.raw.as_f64() {
        return format!("{n}D");
    }
    format!("'{}'", cell.formatted.replace('\'', "''"))
}

impl QueryEnv {
    /// Queries the legend values of `visual` for the rules of its data colors into `data`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn query_legend(
        &self,
        report: &Report,
        page: &Page,
        visual: &Visual,
        state: &InteractionState,
        limits: &QueryLimits,
        page_base: Option<&super::context::PageFilterBase>,
        data: &mut DataView,
    ) {
        let Some(probe) = legend_visual(visual) else {
            return;
        };
        let warnings = match super::exec::run_visual_with_base(
            self, report, page, &probe, state, limits, page_base,
        ) {
            Ok(mut legend) => {
                let warnings = std::mem::take(&mut legend.warnings);
                data.legend = Some(Box::new(legend));
                warnings
            }
            Err(e) => vec![
                QueryWarning::new(
                    WarningScope::Visual,
                    format!("dataPoint.fill not applied: {}", e.message),
                )
                .not_applied(),
            ],
        };
        for warning in warnings {
            if !data.warnings.contains(&warning) {
                data.warnings.push(warning);
            }
        }
    }

    /// Evaluates the measure-bound properties of `visual` into `data`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn bind_properties(
        &self,
        report: &Report,
        page: &Page,
        visual: &Visual,
        state: &InteractionState,
        limits: &QueryLimits,
        page_base: Option<&super::context::PageFilterBase>,
        data: &mut DataView,
    ) {
        let mut bindings = Vec::new();
        collect(visual, true, &mut bindings);
        collect(visual, false, &mut bindings);
        let mut known: HashMap<String, Result<Option<CellValue>, String>> = HashMap::new();
        let mut cell_of = |field: &FieldExpr| {
            known
                .entry(input_key(field))
                .or_insert_with(|| {
                    let probe = Visual {
                        visual_type: "card".into(),
                        projections: vec![Projection {
                            role: "Values".into(),
                            query_ref: field.query_ref().unwrap_or_default(),
                            field: field.clone(),
                            ..Projection::default()
                        }],
                        sort: Vec::new(),
                        objects: Json::Null,
                        container_objects: Json::Null,
                        ..visual.clone()
                    };
                    super::exec::run_visual_with_base(
                        self, report, page, &probe, state, limits, page_base,
                    )
                    .map(|dv| dv.single)
                    .map_err(|e| e.message.clone())
                })
                .clone()
        };
        for binding in bindings {
            let value = match &binding.source {
                Source::Field(field) => {
                    cell_of(field).map(|cell| cell.map(|cell| binding.value_of(&cell)))
                }
                Source::Gradient(field, expr) => {
                    cell_of(field).map(|cell| cell.map(|cell| with_input(expr, &cell)))
                }
                Source::Rules(rule) => rule
                    .inputs
                    .iter()
                    .filter_map(|input| match input {
                        Input::Field(field) => cell_of(field).transpose(),
                        Input::Own => None,
                    })
                    .map(|cell| cell.map(|c| c.raw))
                    .collect::<Result<Vec<_>, _>>()
                    .map(|inputs| {
                        (inputs.len() == rule.inputs.len()).then(|| {
                            rule.color_for(&inputs)
                                .cloned()
                                .unwrap_or_else(|| literal_expr("''"))
                        })
                    }),
            };
            let value = value.unwrap_or_else(|message| {
                data.warnings.push(
                    QueryWarning::new(
                        WarningScope::Visual,
                        format!("{} not applied: {message}", binding.origin),
                    )
                    .not_applied(),
                );
                None
            });
            if let Some(value) = value {
                data.bound.push(BoundProperty {
                    container: binding.container,
                    pointer: binding.pointer,
                    value,
                });
            }
        }
    }
}

/// `gradient` with its input replaced by the value of `cell`.
fn with_input(gradient: &Json, cell: &CellValue) -> Json {
    let input = match cell.raw.as_f64() {
        Some(n) if cell.raw.is_numeric() => format!("{n}D"),
        _ => "null".to_owned(),
    };
    let mut bound = gradient.clone();
    if let Some(slot) = bound.pointer_mut("/FillRule/Input") {
        *slot = literal_expr(&input);
    }
    bound
}

/// A PBIR literal expression.
fn literal_expr(value: &str) -> Json {
    json!({"Literal": {"Value": value}})
}

/// Writes the values found into the definition.
fn bind(visual: &mut Visual, bound: &[BoundProperty]) {
    for b in bound {
        let objects = if b.container {
            &mut visual.container_objects
        } else {
            &mut visual.objects
        };
        if let Some(expr) = objects.pointer_mut(&b.pointer) {
            *expr = b.value.clone();
        }
    }
}

/// `page` with the values from `data` in place of its measure-bound properties.
pub(crate) fn bound_page<'a>(page: Cow<'a, Page>, data: &PageData) -> Cow<'a, Page> {
    let bound = |v: &Visual| match data.get(&v.name) {
        Some(Ok(dv)) if !dv.bound.is_empty() => Some(dv.bound.as_slice()),
        _ => None,
    };
    if !page.visuals.iter().any(|v| bound(v).is_some()) {
        return page;
    }
    let mut page = page.into_owned();
    for v in &mut page.visuals {
        if let Some(bound) = bound(v) {
            bind(v, bound);
        }
    }
    Cow::Owned(page)
}
