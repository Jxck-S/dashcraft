//! Visual formatting commands (M19 slice 1, the Format pane):
//! `report.visual.formatCatalog`, `report.visual.setProperty`,
//! `report.visual.resetProperty`.
//!
//! The descriptors come from [`pbi_render::formatting`] (data in
//! `pbi_pbir::format_catalog`). Edits replace the visual's `objects` or
//! `visualContainerObjects` as one undoable document command; only the
//! addressed property changes, every other object, entry and key is kept
//! (rule 14). Saves write the bags through `save_in_place`.

use pbi_model::{ReplaceObjects, Snapshot, Visual};
use pbi_render::formatting::{
    self, BUNDLED_FONT_FAMILIES, ColorValue, EnumValue, FormatValue, PropertyDescriptor, Scope,
    SelectorKind, ValueKind, property_for, remove_property, set_property,
};
use pbi_render::theme::ThemeResolver;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::edit::{DocumentEditOut, visual_target};
use super::{BASE, SINCE_0_5_0, doc};
use crate::command::{Category, Command, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::resolve;
use crate::workspace::Workspace;

// ---------------------------------------------------------------------------
// Outputs
// ---------------------------------------------------------------------------

/// One choice of an enumeration property.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FormatOptionOut {
    /// The value to pass to `report.visual.setProperty` (text or number).
    pub value: Value,
    pub label: String,
}

/// A property another one depends on (`show`, `showAxisTitle`, …).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FormatRequiresOut {
    pub property: String,
    pub value: bool,
}

/// The value of a per-measure property for one measure of the visual.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FormatSeriesOut {
    /// The measure's label.
    pub label: String,
    /// The selector to pass to `setProperty` / `resetProperty`.
    pub selector: Value,
    /// The value set on the visual, if any (see `FormatPropertyOut.value`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

/// One formatting property of `report.visual.formatCatalog`.
///
/// Values are JSON: booleans, numbers, text, and colors as `"#RRGGBB"` or
/// `{"themeColor": id, "percent": p}` (id `0` white, `1` black, `2`–`9`
/// the theme's first data colors; percent −1 to 1 darkens or lightens).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FormatPropertyOut {
    /// `object.property`.
    pub id: String,
    /// `visual` or `general` (Format pane tab).
    pub tab: String,
    /// Section shown in the pane (`Title`, `Legend`, `Y-axis`, …).
    pub section: String,
    pub object: String,
    pub property: String,
    pub label: String,
    /// `objects` or `visualContainerObjects`.
    pub scope: String,
    /// `bool`, `number`, `integer`, `text`, `color`, `fontSize`,
    /// `fontFamily` or `enum`.
    pub kind: String,
    /// Choices of an `enum` property.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<FormatOptionOut>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// `none` or `perMeasure` (then see `series`).
    pub selector: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<FormatRequiresOut>,
    /// `implemented` (the renderer draws it) or `planned` (kept in the file,
    /// not drawn yet).
    pub status: String,
    pub family: String,
    /// Built-in default (absent: automatic, from the theme or the data).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// The value set on the visual (absent: not set, the default applies).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// The visual sets the property in a form the pane does not edit (a
    /// conditional-formatting expression): it is kept as it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unrecognized: bool,
    /// The value the renderer uses (the visual's, else the theme's, else the
    /// built-in default; absent when automatic).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective: Option<Value>,
    /// A font family the renderer draws with a substitute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_warning: Option<String>,
    /// `perMeasure` properties: one entry per measure of the visual.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<FormatSeriesOut>,
}

/// A theme color swatch.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeColorOut {
    pub color_id: i64,
    /// `#RRGGBB` in the report's theme.
    pub hex: String,
    pub label: String,
}

/// Result of `report.visual.formatCatalog`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FormatCatalogOut {
    pub visual_type: String,
    /// The visual (absent when only `visualType` was given).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visual: Option<String>,
    /// `false` for visual types outside this slice (no properties).
    pub supported: bool,
    /// Font families drawn with a matching bundled font.
    pub fonts: Vec<String>,
    /// Theme color swatches (ids for `{"themeColor": id}`).
    pub theme_colors: Vec<ThemeColorOut>,
    pub properties: Vec<FormatPropertyOut>,
}

/// Result of `report.visual.setProperty` and `report.visual.resetProperty`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FormatEditOut {
    pub changed: bool,
    pub revision: u64,
    pub dirty: bool,
    pub changed_object_ids: Vec<u64>,
    pub page: String,
    pub visual: String,
    /// `object.property`.
    pub id: String,
    /// The value set on the visual now (absent after a reset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

// ---------------------------------------------------------------------------
// Value conversion
// ---------------------------------------------------------------------------

fn value_json(v: &FormatValue) -> Value {
    match v {
        FormatValue::Bool(b) => json!(b),
        FormatValue::Number(n) => {
            serde_json::Number::from_f64(*n).map_or(Value::Null, Value::Number)
        }
        FormatValue::Text(t) => json!(t),
        FormatValue::Color(ColorValue::Hex(h)) => json!(h),
        FormatValue::Color(ColorValue::Theme { color_id, percent }) => {
            let p = serde_json::Number::from_f64(*percent).map_or(Value::from(0), Value::Number);
            json!({"themeColor": color_id, "percent": p})
        }
    }
}

fn parse_value(desc: &PropertyDescriptor, v: &Value) -> Result<FormatValue, OpError> {
    let bad = || {
        OpError::invalid_params(format!(
            "{} expects a {} value",
            desc.id(),
            desc.kind.as_str()
        ))
    };
    let num = |v: &Value| v.as_f64().filter(|n| n.is_finite()).ok_or_else(bad);
    Ok(match (&desc.kind, v) {
        (ValueKind::Bool, Value::Bool(b)) => FormatValue::Bool(*b),
        (ValueKind::Color, Value::String(s)) => FormatValue::Color(ColorValue::Hex(s.clone())),
        (ValueKind::Color, Value::Object(m)) => {
            let id = m
                .get("themeColor")
                .and_then(Value::as_i64)
                .ok_or_else(bad)?;
            let percent = match m.get("percent") {
                None | Some(Value::Null) => 0.0,
                Some(p) => num(p)?,
            };
            if m.keys().any(|k| k != "themeColor" && k != "percent") {
                return Err(bad());
            }
            FormatValue::Color(ColorValue::Theme {
                color_id: id,
                percent,
            })
        }
        (ValueKind::Text | ValueKind::FontFamily | ValueKind::Enum(_), Value::String(s)) => {
            FormatValue::Text(s.clone())
        }
        (
            ValueKind::Number { .. }
            | ValueKind::Integer { .. }
            | ValueKind::FontSize
            | ValueKind::Enum(_),
            Value::Number(_),
        ) => FormatValue::Number(num(v)?),
        _ => return Err(bad()),
    })
}

fn bag(v: &Visual, scope: Scope) -> &Value {
    match scope {
        Scope::Objects => &v.objects,
        Scope::Container => &v.container_objects,
    }
}

fn bag_mut(v: &mut Visual, scope: Scope) -> &mut Value {
    match scope {
        Scope::Objects => &mut v.objects,
        Scope::Container => &mut v.container_objects,
    }
}

fn scope_name(scope: Scope) -> &'static str {
    scope.pbir_key()
}

fn theme_colors(theme: &ThemeResolver) -> Vec<ThemeColorOut> {
    formatting::theme_swatches(theme)
        .into_iter()
        .map(|(id, hex)| ThemeColorOut {
            color_id: id,
            label: match id {
                0 => "White".to_owned(),
                1 => "Black".to_owned(),
                n => format!("Theme color {}", n - 1),
            },
            hex,
        })
        .collect()
}

/// `{"metadata": queryRef}` per measure-like `Y` / `Values` projection.
fn measure_series(v: &Visual) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = Vec::new();
    for p in &v.projections {
        if !matches!(p.role.as_str(), "Y" | "Y2" | "Values") || p.query_ref.is_empty() {
            continue;
        }
        let sel = json!({"metadata": p.query_ref});
        if !out.iter().any(|(_, s)| *s == sel) {
            out.push((p.label().to_owned(), sel));
        }
    }
    out
}

fn property_out(
    desc: &PropertyDescriptor,
    visual: Option<&Visual>,
    theme: &ThemeResolver,
) -> FormatPropertyOut {
    let (min, max) = match desc.kind {
        ValueKind::Number { min, max } | ValueKind::Integer { min, max } => (Some(min), Some(max)),
        ValueKind::FontSize => (Some(1.0), Some(100.0)),
        _ => (None, None),
    };
    let options = match desc.kind {
        ValueKind::Enum(opts) => opts
            .iter()
            .map(|o| FormatOptionOut {
                value: match o.value {
                    EnumValue::Text(t) => json!(t),
                    EnumValue::Number(n) => {
                        serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
                    }
                },
                label: o.label.to_owned(),
            })
            .collect(),
        _ => Vec::new(),
    };
    let mut out = FormatPropertyOut {
        id: desc.id(),
        tab: desc.tab.as_str().to_owned(),
        section: desc.section.to_owned(),
        object: desc.object.to_owned(),
        property: desc.property.to_owned(),
        label: desc.label.to_owned(),
        scope: scope_name(desc.scope).to_owned(),
        kind: desc.kind.as_str().to_owned(),
        options,
        min,
        max,
        selector: desc.selector.as_str().to_owned(),
        requires: desc.requires.map(|(p, v)| FormatRequiresOut {
            property: p.to_owned(),
            value: v,
        }),
        status: desc.status.as_str().to_owned(),
        family: desc.family.as_str().to_owned(),
        default: formatting::default_value(desc).as_ref().map(value_json),
        value: None,
        unrecognized: false,
        effective: None,
        font_warning: None,
        series: Vec::new(),
    };
    let Some(v) = visual else {
        return out;
    };
    match desc.selector {
        SelectorKind::None => {
            if let Some(raw) = property_for(bag(v, desc.scope), desc.object, desc.property, None) {
                match formatting::decode(desc, raw) {
                    Some(fv) => out.value = Some(value_json(&fv)),
                    None => out.unrecognized = true,
                }
            }
            let effective = formatting::effective_value(&theme.visual(v), desc);
            if desc.kind == ValueKind::FontFamily
                && let Some(FormatValue::Text(f)) = &effective
                && !formatting::is_bundled_font(f)
            {
                out.font_warning = Some(format!(
                    "'{f}' is not bundled: the render uses a substitute font"
                ));
            }
            out.effective = effective.as_ref().map(value_json);
        }
        SelectorKind::PerMeasure => {
            out.series = measure_series(v)
                .into_iter()
                .map(|(label, selector)| FormatSeriesOut {
                    value: property_for(
                        bag(v, desc.scope),
                        desc.object,
                        desc.property,
                        Some(&selector),
                    )
                    .and_then(|raw| formatting::decode(desc, raw))
                    .as_ref()
                    .map(value_json),
                    label,
                    selector,
                })
                .collect();
        }
    }
    out
}

/// The descriptor of `object.property` for `visual`, and the checked
/// selector.
fn descriptor_for(
    v: &Visual,
    object: &str,
    property: &str,
    selector: Option<&Value>,
) -> Result<&'static PropertyDescriptor, OpError> {
    let desc = formatting::find(&v.visual_type, object, property).ok_or_else(|| {
        OpError::invalid_params(format!(
            "{object}.{property} is not a formatting property of visual type '{}' (see report.visual.formatCatalog)",
            v.visual_type
        ))
    })?;
    match (desc.selector, selector) {
        (SelectorKind::None, Some(_)) => Err(OpError::invalid_params(format!(
            "{} takes no selector",
            desc.id()
        ))),
        (SelectorKind::PerMeasure, None) => Err(OpError::invalid_params(format!(
            "{} needs a selector (see the series of report.visual.formatCatalog)",
            desc.id()
        ))),
        (SelectorKind::PerMeasure, Some(s)) if !s.is_object() => Err(OpError::invalid_params(
            "selector must be a JSON object such as {\"metadata\": \"Sum(Sales.Amount)\"}",
        )),
        _ => Ok(desc),
    }
}

// ---------------------------------------------------------------------------
// report.visual.formatCatalog
// ---------------------------------------------------------------------------

/// `report.visual.formatCatalog`.
#[derive(Debug)]
pub struct ReportVisualFormatCatalog;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormatCatalogParams {
    /// The document; required with `visual`.
    #[serde(default)]
    pub doc_id: Option<String>,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    /// The visual's name: adds its values, the effective values and the
    /// report theme's colors.
    #[serde(default)]
    pub visual: Option<String>,
    /// A PBIR visual type, when no visual is given.
    #[serde(default)]
    pub visual_type: Option<String>,
}

impl Command for ReportVisualFormatCatalog {
    type Params = FormatCatalogParams;
    type Output = FormatCatalogOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.formatCatalog",
            title: "List visual formatting properties",
            summary: "Returns the Format pane properties of a visual (or visual type): type, default, selector, renderer status, and the visual's current and effective values.",
            category: Category::Inspect,
            examples: &[
                (
                    "Properties of a visual",
                    r#"{"docId": "d1", "page": "1", "visual": "f7a9c9413fef68532313"}"#,
                ),
                (
                    "Properties of a visual type",
                    r#"{"visualType": "clusteredColumnChart"}"#,
                ),
            ],
            since: SINCE_0_5_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, _ctx: &Ctx) -> Result<Self::Output, OpError> {
        let fonts = BUNDLED_FONT_FAMILIES
            .iter()
            .map(|f| (*f).to_owned())
            .collect();
        let Some(visual_name) = p.visual.as_deref() else {
            let vt = p
                .visual_type
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .ok_or_else(|| OpError::invalid_params("give visual (with docId) or visualType"))?;
            let theme = ThemeResolver::default();
            return Ok(FormatCatalogOut {
                visual_type: vt.to_owned(),
                visual: None,
                supported: formatting::is_supported(vt),
                fonts,
                theme_colors: theme_colors(&theme),
                properties: formatting::for_visual_type(vt)
                    .map(|d| property_out(d, None, &theme))
                    .collect(),
            });
        };
        let doc_id = p
            .doc_id
            .as_deref()
            .ok_or_else(|| OpError::invalid_params("docId is required with visual"))?;
        let entry = doc(ws, doc_id)?;
        let session = entry.session();
        let ri = resolve::report_index(session, p.report.as_deref())?;
        let (pg, idx) =
            visual_target(session, p.report.as_deref(), p.page.as_deref(), visual_name)?;
        let v = pg
            .visuals
            .get(idx)
            .ok_or_else(|| OpError::not_found("no such visual"))?;
        let theme = crate::canvas::report_theme(&session.opened(), ri);
        Ok(FormatCatalogOut {
            visual_type: v.visual_type.clone(),
            visual: Some(v.name.clone()),
            supported: formatting::is_supported(&v.visual_type),
            fonts,
            theme_colors: theme_colors(&theme),
            properties: formatting::for_visual_type(&v.visual_type)
                .map(|d| property_out(d, Some(v), &theme))
                .collect(),
        })
    }
}

// ---------------------------------------------------------------------------
// report.visual.setProperty / resetProperty
// ---------------------------------------------------------------------------

/// `report.visual.setProperty`.
#[derive(Debug)]
pub struct ReportVisualSetProperty;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetPropertyParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    pub visual: String,
    /// Formatting object (`title`, `legend`, `valueAxis`, …).
    pub object: String,
    /// Property of the object (`show`, `fontSize`, …).
    pub property: String,
    /// The value: boolean, number, text, or a color (`"#RRGGBB"` or
    /// `{"themeColor": id, "percent": p}`), as listed by
    /// `report.visual.formatCatalog`.
    pub value: Value,
    /// For `perMeasure` properties: the measure's selector from the catalog
    /// (`{"metadata": "Sum(Sales.Amount)"}`).
    #[serde(default)]
    pub selector: Option<Value>,
}

/// `report.visual.resetProperty`.
#[derive(Debug)]
pub struct ReportVisualResetProperty;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResetPropertyParams {
    pub doc_id: String,
    #[serde(default)]
    pub report: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    pub visual: String,
    pub object: String,
    pub property: String,
    /// For `perMeasure` properties: the measure's selector.
    #[serde(default)]
    pub selector: Option<Value>,
}

#[allow(clippy::too_many_arguments)]
async fn edit_format(
    ws: &Workspace,
    ctx: &Ctx,
    doc_id: &str,
    report: Option<&str>,
    page: Option<&str>,
    visual: &str,
    object: &str,
    property: &str,
    selector: Option<&Value>,
    value: Option<&Value>,
) -> Result<FormatEditOut, OpError> {
    let entry = doc(ws, doc_id)?;
    let session = entry.session();
    let (pg, idx) = visual_target(session, report, page, visual)?;
    let current = pg
        .visuals
        .get(idx)
        .ok_or_else(|| OpError::not_found("no such visual"))?;
    if current.is_group() {
        return Err(OpError::invalid_params(
            "visual groups have no Format pane properties in this version",
        ));
    }
    let desc = descriptor_for(current, object, property, selector)?;
    let mut next = current.clone();
    let label = match value {
        Some(raw) => {
            let fv = parse_value(desc, raw)?;
            let encoded = formatting::encode(desc, &fv)
                .map_err(|e| OpError::invalid_params(e.to_string()))?;
            set_property(
                bag_mut(&mut next, desc.scope),
                desc.object,
                desc.property,
                selector,
                encoded,
            )
            .map_err(|e| OpError::invalid_params(format!("visual `{}`: {e}", current.name)))?;
            format!("Format {} {}", desc.section, desc.label)
        }
        None => {
            remove_property(
                bag_mut(&mut next, desc.scope),
                desc.object,
                desc.property,
                selector,
            )
            .map_err(|e| OpError::invalid_params(format!("visual `{}`: {e}", current.name)))?;
            format!("Reset {} {}", desc.section, desc.label)
        }
    };
    let now = property_for(bag(&next, desc.scope), desc.object, desc.property, selector)
        .and_then(|raw| formatting::decode(desc, raw))
        .as_ref()
        .map(value_json);
    let result = session
        .execute_document_command(ReplaceObjects {
            label,
            items: vec![Snapshot::Visual(next)],
        })
        .await?;
    let edit = DocumentEditOut::committed(ctx, &entry, &result);
    Ok(FormatEditOut {
        changed: edit.changed,
        revision: edit.revision,
        dirty: edit.dirty,
        changed_object_ids: edit.changed_object_ids,
        page: pg.name.clone(),
        visual: current.name.clone(),
        id: desc.id(),
        value: now,
    })
}

impl Command for ReportVisualSetProperty {
    type Params = SetPropertyParams;
    type Output = FormatEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.setProperty",
            title: "Set a visual formatting property",
            summary: "Sets one Format pane property of a visual (in objects or visualContainerObjects, as Desktop encodes it) as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[
                (
                    "Show the border",
                    r#"{"docId": "d1", "page": "1", "visual": "f7a9c9413fef68532313", "object": "border", "property": "show", "value": true}"#,
                ),
                (
                    "Legend at the bottom",
                    r#"{"docId": "d1", "page": "1", "visual": "v1", "object": "legend", "property": "position", "value": "Bottom"}"#,
                ),
                (
                    "Theme color for the title",
                    r#"{"docId": "d1", "page": "1", "visual": "v1", "object": "title", "property": "fontColor", "value": {"themeColor": 2, "percent": -0.25}}"#,
                ),
            ],
            since: SINCE_0_5_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        edit_format(
            ws,
            ctx,
            &p.doc_id,
            p.report.as_deref(),
            p.page.as_deref(),
            &p.visual,
            &p.object,
            &p.property,
            p.selector.as_ref(),
            Some(&p.value),
        )
        .await
    }
}

impl Command for ReportVisualResetProperty {
    type Params = ResetPropertyParams;
    type Output = FormatEditOut;

    fn meta() -> CommandMeta {
        CommandMeta {
            id: "report.visual.resetProperty",
            title: "Reset a visual formatting property",
            summary: "Removes one Format pane property from a visual so the theme or built-in default applies, as one undoable edit.",
            category: Category::Edit,
            mutates_document: true,
            examples: &[(
                "Reset the title font size",
                r#"{"docId": "d1", "page": "1", "visual": "v1", "object": "title", "property": "fontSize"}"#,
            )],
            since: SINCE_0_5_0,
            ..BASE
        }
    }

    async fn run(ws: &Workspace, p: Self::Params, ctx: &Ctx) -> Result<Self::Output, OpError> {
        edit_format(
            ws,
            ctx,
            &p.doc_id,
            p.report.as_deref(),
            p.page.as_deref(),
            &p.visual,
            &p.object,
            &p.property,
            p.selector.as_ref(),
            None,
        )
        .await
    }
}
