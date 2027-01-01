//! Charts: pie/donut, clustered/stacked/100% bar & column, line/area/
//! stacked area and line + column combos, scatter/bubble, funnel, gauge,
//! treemap and waterfall, with axes, gridlines, legends, data labels,
//! category scrolling and hit ids. (owner: visuals-charts)
//!
//! Charts draw only the plot inside `frame.content`; the container chrome
//! (title, background, border) comes from the frame.
//!
//! # Data
//!
//! [`ChartData::from_dataview`] reads a categorical [`DataView`]: category
//! labels (several category columns are joined with a space; BLANK shows
//! as `(Blank)`), and one [`SeriesData`] per value column of the `Y` /
//! `Values` roles (`Y2` for the line part of combos; `Tooltips` and other
//! roles are ignored). Non-numeric, BLANK, NaN and ±∞ values are gaps.
//!
//! # Formatting objects
//!
//! | Object | Properties |
//! |---|---|
//! | `legend` | `show`, `position` (`Top`, `Bottom`, `Left`, `Right`, `TopCenter`, `BottomCenter`, `LeftCenter`, `RightCenter`), `showTitle`, `titleText`, `labelColor`, `fontSize`, `fontFamily` |
//! | `categoryAxis` | `show`, `showAxisTitle`, `titleText`, `titleColor`, `titleFontSize`, `labelColor`, `fontSize`, `fontFamily`, `gridlineShow`, `axisType` (`Categorical`/`Continuous`), `innerPadding`, `preferredCategoryWidth`, `maxMarginFactor` |
//! | `valueAxis` (`y2Axis` for combo lines) | `show`, `showAxisTitle`, `titleText`, `start`, `end`, `labelDisplayUnits`, `labelPrecision`, `gridlineShow`, `gridlineColor`, `gridlineThickness`, `gridlineStyle` (`dotted`, `dashed`, `solid`), fonts and colors as above |
//! | `dataPoint` | `fill` per category / series value (`selector.data` scope ids) or measure (`selector.metadata`), `defaultColor` |
//! | `labels` | `show`, `color`, `fontSize`, `fontFamily`, `labelDisplayUnits`, `labelPrecision`, `labelStyle` (pie: `Category`, `Data value`, `Percent of total`, combinations, `All detail labels`), `labelPosition` (pie `outside`/`inside`/`preferOutside`; bars `OutsideEnd`/`InsideEnd`/`InsideCenter`/`InsideBase`/`Auto`) |
//! | `slices` | `innerRadiusRatio` (donut, % of the radius, default 50) |
//! | `lineStyles` | `strokeWidth`, `showMarker`, `markerSize`, `lineStyle` |
//!
//! Scatter, funnel, gauge, treemap and waterfall read their own objects
//! too (`categoryLabels`, `bubbles`, `fillPoint`, `percentBarLabel`,
//! `axis`, `calloutValue`, `target`, `sentimentColors`,
//! `breakdown`): see their modules.
//!
//! # Conditional colors and dynamic format strings
//!
//! Charts honour conditional `dataPoint.fill` (gradient, rules, field
//! value; [`crate::conditional`]) per legend value
//! ([`SeriesData::legend_fill`]), without a legend field per category
//! ([`SeriesData::conditional_fill`]); a color set for one point wins,
//! and a point the rules leave uncolored keeps its usual color.
//! Data labels format each value with its cell's effective format string
//! ([`SeriesData::format_at`]: a calculation item's percent format shows
//! as a percent next to currency values); axes keep the field's format
//! string.
//!
//! # Hit ids
//!
//! Every slice, bar, line point, scatter marker, funnel bar, treemap
//! rectangle and waterfall column is a group with
//! [`HitId::data_point`]`(visual, series, category index)` (pie slices use
//! series 0); line points are invisible circles over the markers. `series`
//! indexes [`ChartData::series`], so a click or hover resolves to the
//! category row and series value; columns that stand for a category only
//! (waterfall pillars, "Other") use `series = ChartData::series.len()`.

pub mod analytics;
pub mod axis;
pub mod bar;
pub mod cartesian;
mod color_scale;
pub mod colors;
pub mod format;
pub mod funnel;
pub mod gauge;
pub mod geo;
pub mod labels;
pub mod legend;
pub mod line;
pub mod map;
pub mod panels;
pub mod pie;
pub mod ribbon;
pub mod scale;
pub mod scatter;
mod shared;
pub mod treemap;
pub mod waterfall;
pub mod zoom;

pub use shared::{ColorSlots, SharedColors};

use std::collections::HashMap;

use pbi_engine::Value;
use pbi_model::DataType;

use crate::conditional::{
    Action, Bounds, CellSource, CfRule, CfSpec, Input, Stats, colors_groups, evaluate_cells,
    find_input, input_key, is_group, legend_visual,
};
use crate::dataview::{BLANK_LABEL, Categorical, CellValue, ColumnMeta, DataView, place_of};
use crate::scene::{
    Color, Group, HitId, Paint, PathData, PathNode, Rect, RectNode, Stroke, TextAnchor,
};
use crate::text::{FontBook, TextStyle};
use crate::theme::{PropLookup, ThemeResolver, VisualProps};

use self::format::{DisplayUnit, NumberStyle};
use super::VisualCtx;

/// Most categories read from a DataView (untrusted-input guard).
pub const MAX_CATEGORIES: usize = 100_000;
/// Most series read from a DataView, for each of its value fields.
pub const MAX_SERIES: usize = 10_000;
/// Opacity of data points that are not part of the current selection.
pub const DIMMED_OPACITY: f64 = 0.4;

/// Chart visual types handled by this module.
pub fn handles(visual_type: &str) -> bool {
    ChartKind::from_visual_type(visual_type).is_some()
}

/// Bar/column series arrangement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stacking {
    Clustered,
    Stacked,
    /// 100% stacked.
    Percent,
}

/// The chart family of a visual type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChartKind {
    Pie,
    Donut,
    /// Horizontal bars.
    Bar(Stacking),
    /// Vertical columns.
    Column(Stacking),
    Line,
    Area,
    StackedArea,
    /// Columns (`Y`) + lines (`Y2`).
    Combo(Stacking),
    /// Scatter / bubble chart (`X`, `Y`, `Size`).
    Scatter,
    Funnel,
    /// Radial gauge (`Y`, `MinValue`, `MaxValue`, `TargetValue`).
    Gauge,
    Treemap,
    Waterfall,
    /// Stacked columns ordered by rank per category, joined by ribbons.
    Ribbon,
    /// Offline geographic map (`map`, `filledMap`, `shapeMap`, `azureMap`).
    Map(map::MapKind),
}

impl ChartKind {
    /// Power BI `visualType` → kind (`barChart`/`columnChart` are the
    /// stacked variants, as in Power BI).
    pub fn from_visual_type(visual_type: &str) -> Option<Self> {
        use Stacking::{Clustered, Percent, Stacked};
        Some(match visual_type {
            "pieChart" => ChartKind::Pie,
            "donutChart" => ChartKind::Donut,
            "clusteredBarChart" => ChartKind::Bar(Clustered),
            "barChart" | "stackedBarChart" => ChartKind::Bar(Stacked),
            "hundredPercentStackedBarChart" => ChartKind::Bar(Percent),
            "clusteredColumnChart" => ChartKind::Column(Clustered),
            "columnChart" | "stackedColumnChart" => ChartKind::Column(Stacked),
            "hundredPercentStackedColumnChart" => ChartKind::Column(Percent),
            "lineChart" => ChartKind::Line,
            "areaChart" => ChartKind::Area,
            "stackedAreaChart" => ChartKind::StackedArea,
            "lineClusteredColumnComboChart" => ChartKind::Combo(Clustered),
            "lineStackedColumnComboChart" => ChartKind::Combo(Stacked),
            "scatterChart" => ChartKind::Scatter,
            "funnel" => ChartKind::Funnel,
            "gauge" => ChartKind::Gauge,
            "treemap" => ChartKind::Treemap,
            "waterfallChart" => ChartKind::Waterfall,
            "ribbonChart" => ChartKind::Ribbon,
            "map" => ChartKind::Map(map::MapKind::Bubble),
            "filledMap" => ChartKind::Map(map::MapKind::Filled),
            "shapeMap" => ChartKind::Map(map::MapKind::Shape),
            "azureMap" => ChartKind::Map(map::MapKind::Azure),
            _ => return None,
        })
    }
}

/// One plotted series (a value column, per series value).
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesData {
    /// Legend text: the series value, or the measure's display name.
    pub name: String,
    /// Display name of the measure.
    pub measure_name: String,
    /// Measure query ref (`dataPoint` `metadata` selectors).
    pub query_ref: String,
    pub format_string: Option<String>,
    /// Value of the series (legend) field.
    pub series_value: Option<Value>,
    /// Values of the other series fields, when there are several.
    pub outer_series_values: Vec<Value>,
    /// Display text of the series value (`(Blank)` for BLANK), without the
    /// measure name.
    pub series_label: Option<String>,
    /// Index of the source column in the DataView's `categorical.values`.
    pub column: usize,
    /// Bound to `Y2` (combo line / secondary axis).
    pub secondary: bool,
    /// The category of each value, when some have none
    /// ([`ValueColumn::rows`](crate::dataview::ValueColumn)).
    pub rows: Vec<usize>,
    /// One value per category, or per category of `rows` (`None`: BLANK, text, NaN, ±∞).
    pub values: Vec<Option<f64>>,
    /// The DataView's formatted text per category.
    pub formatted: Vec<String>,
    /// Per category, the cell's own effective format string when it has
    /// one ([`CellValue::format`]; empty when no cell has).
    pub formats: Vec<Option<String>>,
    /// Conditional fill per category (empty without conditional colors); of the markers of a
    /// line.
    pub fills: Vec<Option<Color>>,
    /// Conditional color of the line at each category.
    pub line_colors: Vec<Option<Color>>,
    /// Conditional color of the marker of each category.
    pub marker_colors: Vec<Option<Color>>,
    /// The color a rule gives this legend value.
    pub legend_fill: Option<Color>,
    /// The color a rule gives the markers of this legend value.
    pub legend_marker: Option<Color>,
    /// Highlighted value per category when another visual's selection
    /// highlights this one (empty otherwise; `None`: nothing highlighted).
    pub highlights: Vec<Option<f64>>,
    /// The DataView's formatted text of the highlighted values (empty
    /// without highlights).
    pub highlight_formatted: Vec<String>,
    /// What the data label of each category shows instead of the value, when
    /// another field gives the labels (empty otherwise; `None`: no label).
    pub labels: Vec<Option<LabelCell>>,
}

/// The value of a data label that comes from another field than its series.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelCell {
    value: f64,
    text: String,
    format: Option<String>,
}

impl SeriesData {
    /// Row of `category` in the values of this series.
    fn at(&self, category: usize) -> Option<usize> {
        place_of(&self.rows, category)
    }

    pub fn value(&self, i: usize) -> Option<f64> {
        self.values.get(self.at(i)?).copied().flatten()
    }

    /// The highlighted value of category `i`.
    pub fn highlight(&self, i: usize) -> Option<f64> {
        self.highlights.get(self.at(i)?).copied().flatten()
    }

    pub fn formatted(&self, i: usize) -> &str {
        let cell = self.at(i).and_then(|i| self.formatted.get(i));
        cell.map_or("", String::as_str)
    }

    /// Whether another visual's selection highlights this series.
    pub fn is_highlighted(&self) -> bool {
        !self.highlights.is_empty()
    }

    /// The formatted highlighted value of category `i`.
    pub fn highlight_text(&self, i: usize) -> &str {
        let cell = self.at(i).and_then(|i| self.highlight_formatted.get(i));
        cell.map_or("", String::as_str)
    }

    /// The value and text a data label of category `i` shows: the
    /// highlighted value while the series is highlighted (none when that
    /// is blank), as in Power BI, else the value.
    pub fn label_value(&self, i: usize) -> Option<(f64, &str)> {
        if !self.labels.is_empty() {
            let cell = self.labels.get(i)?.as_ref()?;
            Some((cell.value, &cell.text))
        } else if self.is_highlighted() {
            self.highlight(i).map(|h| (h, self.highlight_text(i)))
        } else {
            self.value(i).map(|v| (v, self.formatted(i)))
        }
    }

    /// The effective format string of category `i`'s value: the cell's
    /// own (dynamic format strings), else the field's.
    pub fn format_at(&self, i: usize) -> Option<&str> {
        match self.formats.get(self.at(i)?).and_then(Option::as_deref) {
            Some("") => None,
            Some(f) => Some(f),
            None => self.format_string.as_deref(),
        }
    }

    /// The effective format string of the data label of category `i`.
    pub fn label_format(&self, i: usize) -> Option<&str> {
        match self.labels.get(i) {
            Some(cell) => cell.as_ref()?.format.as_deref(),
            None => self.format_at(i),
        }
    }

    /// How the data label of category `i` is written. Another measure as the
    /// label (`dynamicLabelValue`) without a format keeps two decimals in a
    /// chosen display unit, zeros included.
    pub fn label_style(
        &self,
        i: usize,
        unit: Option<DisplayUnit>,
        culture: &'static pbi_locale::Culture,
    ) -> NumberStyle {
        let mut style = NumberStyle::from_format_in(self.label_format(i), culture);
        if style.missing && !self.labels.is_empty() && unit.is_some_and(|u| !u.is_none()) {
            style.missing = false;
            style.decimals = 2;
        }
        style
    }

    /// The conditional fill of category `i`, if a rule colors it.
    pub fn conditional_fill(&self, i: usize) -> Option<Color> {
        self.fills.get(i).copied().flatten()
    }
}

/// The values of one series as conditional-formatting rules see them.
struct SeriesCells<'a> {
    dv: &'a DataView,
    cat: &'a Categorical,
    column: usize,
    len: usize,
}

const HIDDEN: usize = usize::MAX / 4;

impl SeriesCells<'_> {
    /// The cell of a value column or, from [`HIDDEN`], of a column that is only used for
    /// formatting.
    fn cell(&self, column: usize, cell: usize) -> Option<(usize, &CellValue)> {
        if column >= HIDDEN {
            let h = self.cat.hidden.get(column - HIDDEN)?;
            Some((h.meta_idx, h.values.get(cell)?))
        } else {
            let v = self.cat.values.get(column)?;
            Some((v.meta_idx, v.value(cell)?))
        }
    }

    /// Text and number of a cell for a data label; `None` when it is blank.
    fn label(&self, (column, cell): (usize, usize)) -> Option<LabelCell> {
        let (meta, found) = self.cell(column, cell)?;
        if found.raw == Value::default() {
            return None;
        }
        let format = found
            .format
            .clone()
            .or_else(|| self.dv.meta(meta)?.format_string.clone())
            .filter(|f| !f.is_empty());
        Some(LabelCell {
            value: found
                .raw
                .as_f64()
                .filter(|_| found.raw.is_numeric())
                .unwrap_or(f64::NAN),
            text: found.formatted.clone(),
            format,
        })
    }
}

impl CellSource for SeriesCells<'_> {
    fn cell_count(&self) -> usize {
        self.len
    }

    fn is_total(&self, _cell: usize) -> bool {
        false
    }

    fn bind(&self, input: &Input) -> Option<usize> {
        let Input::Field(field) = input else {
            return Some(self.column);
        };
        let meta = find_input(&self.dv.metadata, field)?;
        if let Some(c) = self
            .cat
            .values
            .iter()
            .position(|v| v.meta_idx == meta && v.series.is_none())
        {
            return Some(c);
        }
        let h = self.cat.hidden.iter().position(|h| h.meta_idx == meta)?;
        Some(HIDDEN + h)
    }

    fn value(&self, column: usize, cell: usize) -> Value {
        self.cell(column, cell)
            .map(|(_, c)| c.raw.clone())
            .unwrap_or_default()
    }
}

/// The gradient of the data colors, which a chart without a legend shows in its place.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorScale {
    /// The field that the gradient reads.
    pub title: String,
    pub format_string: Option<String>,
    /// The value and color of the ends, and of the middle of three colors.
    pub stops: Vec<(f64, Color)>,
}

impl ColorScale {
    /// Reads a gradient rule as the scale of a legend.
    fn read(rule: &CfRule, source: &SeriesCells<'_>, theme: &ThemeResolver) -> Option<Self> {
        let Action::Scale(gradient) = &rule.action else {
            return None;
        };
        let input = rule.inputs.first()?;
        let Input::Field(field) = input else {
            return None;
        };
        let meta = source.dv.meta(find_input(&source.dv.metadata, field)?)?;
        let title = if meta.hidden {
            let input = pbi_model::Projection {
                query_ref: input_key(field),
                field: field.clone(),
                ..Default::default()
            };
            input.label().to_owned()
        } else {
            meta.display_name.clone()
        };
        let stats = Stats::collect(&[source.bind(input)?], source, rule);
        let Bounds { min, mid, max } = gradient.bounds(&stats)?;
        let mut stops = vec![(min, theme.color(&gradient.min.color)?)];
        if let (Some(value), Some(stop)) = (mid, &gradient.mid) {
            stops.push((value, theme.color(&stop.color)?));
        }
        stops.push((max, theme.color(&gradient.max.color)?));
        Some(Self {
            title,
            format_string: meta.format_string.clone(),
            stops,
        })
    }
}

/// Chart-ready view of a categorical DataView.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartData {
    /// Category labels (`(Blank)` for BLANK).
    pub categories: Vec<String>,
    /// Raw values per category row, one entry per category column.
    pub category_values: Vec<Vec<Value>>,
    /// Metadata of the category columns.
    pub category_metas: Vec<ColumnMeta>,
    /// The labels of each category per level, outermost first (more than
    /// one level only).
    pub category_levels: Vec<Vec<String>>,
    /// [`Categorical::places`](crate::dataview::Categorical::places).
    pub category_places: Vec<Vec<usize>>,
    pub series: Vec<SeriesData>,
    /// Metadata of the series (legend) field, the last one when there are several.
    pub series_meta: Option<ColumnMeta>,
    /// Metadata of the other series fields.
    pub outer_series_metas: Vec<ColumnMeta>,
    /// The gradient of the data colors, shown in place of a legend.
    pub scale: Option<ColorScale>,
    /// The query cut rows.
    pub truncated: bool,
    /// Row of each category in the DataView when they differ (small
    /// multiples; `None`: no such row).
    pub rows: Vec<Option<usize>>,
}

/// `names` as an axis title: `Year, Month and Day`.
fn list_names(names: &[&str]) -> String {
    match names {
        [rest @ .., last] if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

fn cell_label(c: Option<&CellValue>) -> String {
    match c {
        Some(c) if !c.formatted.is_empty() => c.formatted.clone(),
        Some(c) if !c.is_blank() => String::new(),
        _ => BLANK_LABEL.to_owned(),
    }
}

impl ChartData {
    /// Reads `dv` for a visual of type `visual_type`: a stacked area chart
    /// leaves out its `Y2` fields. A hit's series is a place in these series.
    pub fn of_visual(dv: &DataView, visual_type: &str) -> Self {
        let mut data = Self::from_dataview(dv);
        if ChartKind::from_visual_type(visual_type) == Some(ChartKind::StackedArea) {
            data.series.retain(|s| !s.secondary);
        }
        data
    }

    /// Reads `dv` (an empty view when it is not categorical).
    pub fn from_dataview(dv: &DataView) -> Self {
        let Some(cat) = dv.categorical.as_ref() else {
            return Self {
                truncated: dv.truncated,
                ..Self::default()
            };
        };
        let n = cat.len().min(MAX_CATEGORIES);
        let category_metas: Vec<ColumnMeta> = cat
            .categories
            .iter()
            .filter_map(|c| dv.meta(c.meta_idx).cloned())
            .collect();
        let (categories, category_values) = if cat.categories.is_empty() {
            (vec![String::new(); n], vec![Vec::new(); n])
        } else {
            (0..n)
                .map(|i| {
                    let labels: Vec<String> = cat
                        .categories
                        .iter()
                        .map(|c| cell_label(c.values.get(i)))
                        .filter(|s| !s.is_empty())
                        .collect();
                    let raws = cat
                        .categories
                        .iter()
                        .map(|c| c.values.get(i).map_or(Value::Blank, |v| v.raw.clone()))
                        .collect();
                    (labels.join(" "), raws)
                })
                .unzip()
        };
        let category_levels = if cat.categories.len() > 1 {
            (0..n)
                .map(|i| {
                    cat.categories
                        .iter()
                        .map(|c| cell_label(c.values.get(i)))
                        .collect()
                })
                .collect()
        } else {
            Vec::new()
        };
        let has_role = |idx: usize, roles: &[&str]| {
            dv.meta(idx)
                .is_some_and(|m| m.roles.iter().any(|r| roles.contains(&r.as_str())))
        };
        let primary = ["Y", "Values"];
        let secondary = ["Y2"];
        let any_known = cat
            .values
            .iter()
            .any(|v| has_role(v.meta_idx, &primary) || has_role(v.meta_idx, &secondary));
        let multi_measure = {
            let mut idx: Vec<usize> = cat
                .values
                .iter()
                .filter(|v| v.series.is_some() && !has_role(v.meta_idx, &["Tooltips"]))
                .map(|v| v.meta_idx)
                .collect();
            idx.sort_unstable();
            idx.dedup();
            idx.len() > 1
        };
        let mut series = Vec::new();
        let mut read: HashMap<usize, usize> = HashMap::new();
        for (column, vc) in cat.values.iter().enumerate() {
            let of_field = read.entry(vc.meta_idx).or_default();
            *of_field += 1;
            if *of_field > MAX_SERIES {
                continue;
            }
            let is_secondary = has_role(vc.meta_idx, &secondary)
                && (!has_role(vc.meta_idx, &primary)
                    || (vc.series.is_none()
                        && cat
                            .values
                            .iter()
                            .take(column)
                            .any(|v| v.meta_idx == vc.meta_idx)));
            let wanted = if any_known {
                has_role(vc.meta_idx, &primary) || is_secondary
            } else {
                !has_role(vc.meta_idx, &["Tooltips"])
            };
            if !wanted {
                continue;
            }
            let Some(meta) = dv.meta(vc.meta_idx) else {
                continue;
            };
            let name = match &vc.series {
                Some(s) if multi_measure => {
                    format!("{} {}", cell_label(Some(s)), meta.display_name)
                }
                Some(s) => cell_label(Some(s)),
                None => meta.display_name.clone(),
            };
            let len = n.min(vc.values.len());
            let number = |cells: &[CellValue]| -> Vec<Option<f64>> {
                (0..len)
                    .map(|i| {
                        cells
                            .get(i)
                            .filter(|c| c.raw.is_numeric())
                            .and_then(|c| c.raw.as_f64())
                            .filter(|v| v.is_finite())
                    })
                    .collect()
            };
            let values = number(&vc.values);
            let highlights = vc.highlights.as_deref().map(number).unwrap_or_default();
            let highlight_formatted = vc
                .highlights
                .as_deref()
                .map(|h| {
                    (0..len)
                        .map(|i| h.get(i).map(|c| c.formatted.clone()).unwrap_or_default())
                        .collect()
                })
                .unwrap_or_default();
            let formatted = (0..len)
                .map(|i| {
                    vc.values
                        .get(i)
                        .map(|c| c.formatted.clone())
                        .unwrap_or_default()
                })
                .collect();
            let formats = if vc.values.iter().any(|c| c.format.is_some()) {
                (0..len)
                    .map(|i| vc.values.get(i).and_then(|c| c.format.clone()))
                    .collect()
            } else {
                Vec::new()
            };
            series.push(SeriesData {
                name,
                measure_name: meta.display_name.clone(),
                query_ref: meta.query_ref.clone(),
                format_string: meta.format_string.clone(),
                series_value: vc.series.as_ref().map(|s| s.raw.clone()),
                outer_series_values: vc.outer_series.iter().map(|s| s.raw.clone()).collect(),
                series_label: vc.series.as_ref().map(|s| cell_label(Some(s))),
                column,
                rows: vc.rows.clone(),
                secondary: is_secondary,
                values,
                formatted,
                formats,
                fills: Vec::new(),
                line_colors: Vec::new(),
                marker_colors: Vec::new(),
                legend_fill: None,
                legend_marker: None,
                highlights,
                highlight_formatted,
                labels: Vec::new(),
            });
        }
        Self {
            categories,
            category_values,
            category_metas,
            category_levels,
            category_places: cat.places.clone(),
            series,
            series_meta: cat.series_meta_idx.and_then(|i| dv.meta(i).cloned()),
            outer_series_metas: cat
                .outer_series_metas
                .iter()
                .filter_map(|i| dv.meta(*i).cloned())
                .collect(),
            scale: None,
            truncated: dv.truncated,
            rows: Vec::new(),
        }
    }

    /// One measure without a legend: Power BI then ignores label settings of that measure alone.
    pub fn is_lone(&self) -> bool {
        self.series.len() == 1 && self.series_meta.is_none()
    }

    /// Evaluates the visual's conditional `dataPoint.fill` rules into
    /// [`SeriesData::fills`] (see the module docs).
    pub fn apply_conditional(
        &mut self,
        visual: &pbi_model::Visual,
        dv: &DataView,
        theme: &ThemeResolver,
    ) {
        let spec = CfSpec::parse(visual);
        self.apply_legend(visual, dv, theme);
        if spec.is_empty() {
            return;
        }
        let Some(cat) = dv.categorical.as_ref() else {
            return;
        };
        let len = self.categories.len();
        let split = self.series_meta.is_some();
        let whole = |s: &&mut SeriesData| !split || s.series_value.is_none();
        let combo = visual.visual_type.ends_with("ComboChart");
        for s in self.series.iter_mut().filter(whole) {
            let colors = |action: &Action| {
                matches!(
                    action,
                    Action::Fill(_) | Action::Line(_) | Action::Marker(_) | Action::Scale(_)
                )
            };
            let rules: Vec<_> = spec
                .rules_for(&s.query_ref, true)
                .into_iter()
                .filter(|r| colors(&r.action))
                .collect();
            if rules.is_empty() || (combo && s.secondary) {
                continue;
            }
            let source = SeriesCells {
                dv,
                cat,
                column: s.column,
                len,
            };
            if self.scale.is_none() {
                self.scale = rules
                    .iter()
                    .find_map(|r| ColorScale::read(r, &source, theme));
            }
            let styles = evaluate_cells(&rules, &source, theme);
            let has = |wanted: fn(&Action) -> bool| rules.iter().any(|r| wanted(&r.action));
            if has(|a| matches!(a, Action::Fill(_))) {
                s.fills = styles.iter().map(|style| style.fill).collect();
            }
            if has(|a| matches!(a, Action::Line(_))) {
                s.line_colors = styles.iter().map(|style| style.line).collect();
            }
            if has(|a| matches!(a, Action::Marker(_))) {
                s.marker_colors = styles.iter().map(|style| style.marker).collect();
            }
        }
        for s in self.series.iter_mut().filter(whole) {
            let rules: Vec<_> = spec
                .rules_for(&s.query_ref, true)
                .into_iter()
                .filter(|r| matches!(r.action, Action::Label))
                .collect();
            if rules.is_empty() {
                continue;
            }
            let source = SeriesCells {
                dv,
                cat,
                column: s.column,
                len,
            };
            s.labels = evaluate_cells(&rules, &source, theme)
                .into_iter()
                .map(|style| source.label(style.label?))
                .collect();
            if s.labels.iter().all(Option::is_none) {
                s.labels.clear();
            }
        }
    }

    /// Takes the colors that rules give to legend values.
    fn apply_legend(&mut self, visual: &pbi_model::Visual, dv: &DataView, theme: &ThemeResolver) {
        let (Some(probe), Some(rows)) = (legend_visual(visual), &dv.legend) else {
            return;
        };
        let mut legend = Self::from_dataview(rows);
        legend.apply_conditional(&probe, rows, theme);
        let Some(found) = legend.series.first() else {
            return;
        };
        let row_of = |key: &[&Value]| {
            let mut rows = legend.category_values.iter();
            rows.position(|row| row.iter().eq(key.iter().copied()))
        };
        if colors_groups(visual) {
            let fills: Vec<Option<Color>> = (0..self.categories.len())
                .map(|i| {
                    let fields = self.category_fields(i).into_iter();
                    let key: Vec<&Value> = fields
                        .filter(|(meta, _)| is_group(&meta.roles))
                        .map(|(_, value)| value)
                        .collect();
                    found.conditional_fill(row_of(&key)?)
                })
                .collect();
            for s in &mut self.series {
                s.fills.clone_from(&fills);
            }
            return;
        }
        for s in &mut self.series {
            let key: Vec<&Value> = s
                .outer_series_values
                .iter()
                .chain(&s.series_value)
                .collect();
            let Some(row) = row_of(&key) else {
                continue;
            };
            s.legend_fill = found.conditional_fill(row);
            s.legend_marker = found.marker_colors.get(row).copied().flatten();
        }
    }

    /// `(column, value)` pairs identifying series `s` (selectors), of every series field.
    pub fn series_fields<'a>(&'a self, s: &'a SeriesData) -> Vec<(&'a ColumnMeta, &'a Value)> {
        let metas = self.outer_series_metas.iter().chain(&self.series_meta);
        metas
            .zip(s.outer_series_values.iter().chain(&s.series_value))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.categories.len()
    }

    /// No category or no series.
    pub fn is_empty(&self) -> bool {
        self.categories.is_empty() || self.series.is_empty()
    }

    /// Another visual's selection highlights this one.
    pub fn has_highlights(&self) -> bool {
        self.series.iter().any(|s| !s.highlights.is_empty())
    }

    /// `true` when no series has a value.
    pub fn all_blank(&self) -> bool {
        self.series
            .iter()
            .all(|s| s.values.iter().all(Option::is_none))
    }

    /// Category axis title: the category display names joined with "and".
    pub fn category_title(&self) -> Option<String> {
        let names: Vec<&str> = self
            .category_metas
            .iter()
            .map(|m| m.display_name.as_str())
            .collect();
        (!names.is_empty()).then(|| list_names(&names))
    }

    /// Value axis title: the distinct measure names joined with "and".
    pub fn value_title(&self, secondary: bool) -> Option<String> {
        let mut names: Vec<&str> = Vec::new();
        for s in self.series.iter().filter(|s| s.secondary == secondary) {
            if !names.contains(&s.measure_name.as_str()) {
                names.push(&s.measure_name);
            }
        }
        (!names.is_empty()).then(|| list_names(&names))
    }

    /// `(column, value)` pairs identifying category row `i` (selectors).
    pub fn category_fields(&self, i: usize) -> Vec<(&ColumnMeta, &Value)> {
        match self.category_values.get(i) {
            Some(vals) => self.category_metas.iter().zip(vals.iter()).collect(),
            None => Vec::new(),
        }
    }

    /// The single category column holds dates or numbers (candidate for a
    /// continuous axis).
    pub fn continuous_kind(&self) -> Option<ContinuousKind> {
        if self.category_metas.len() != 1 {
            return None;
        }
        let meta = self.category_metas.first()?;
        let first = self
            .category_values
            .iter()
            .filter_map(|v| v.first())
            .find(|v| !v.is_blank());
        match (&meta.data_type, first) {
            (Some(DataType::DateTime), _) | (_, Some(Value::DateTime(_))) => {
                Some(ContinuousKind::Date)
            }
            (Some(t), _) if t.is_numeric() => Some(ContinuousKind::Number),
            (_, Some(v)) if v.is_numeric() => Some(ContinuousKind::Number),
            _ => None,
        }
    }

    /// Numeric position of category `i` on a continuous axis (dates as OLE
    /// serial days).
    pub fn category_number(&self, i: usize) -> Option<f64> {
        self.category_values
            .get(i)?
            .first()?
            .as_f64()
            .filter(|v| v.is_finite())
    }
}

/// Kind of a continuous category axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContinuousKind {
    Date,
    Number,
}

/// Shared state of one chart render.
#[derive(Debug, Clone, Copy)]
pub struct ChartCtx<'a> {
    pub visual: &'a VisualCtx<'a>,
    pub props: VisualProps<'a>,
    pub data: &'a ChartData,
    pub kind: ChartKind,
    /// The drawing area (`frame.content`).
    pub area: Rect,
    /// The place of a small multiple and the axes it shares.
    pub panel: Option<&'a cartesian::Panel>,
    /// One of the small multiples, which share one legend.
    pub in_grid: bool,
    /// The value domain that horizontal bars share with the other small multiples.
    pub bar_domain: Option<(f64, f64)>,
}

impl<'a> ChartCtx<'a> {
    pub fn objects(&self) -> PropLookup<'a> {
        self.props.objects()
    }

    pub fn resolver(&self) -> &'a ThemeResolver {
        self.visual.theme
    }

    pub fn fonts(&self) -> &'a FontBook {
        self.visual.fonts
    }

    /// The shorter side, which decides how large texts may be.
    pub fn text_side(&self) -> f64 {
        let width = self.area.width.max(axis::SHORT_CHART);
        self.area.height.min(width)
    }

    /// The query result being drawn.
    pub fn dataview(&self) -> Option<&'a DataView> {
        match self.visual.data {
            Some(Ok(dv)) => Some(dv),
            _ => None,
        }
    }

    /// Model culture for number, currency, unit, and date-tick formatting.
    pub fn culture(&self) -> &'static pbi_locale::Culture {
        pbi_locale::Culture::for_dax(self.dataview().map_or("en-US", DataView::culture))
    }

    pub fn hit(&self, series: usize, index: usize) -> HitId {
        let row = self
            .data
            .rows
            .get(index)
            .copied()
            .flatten()
            .unwrap_or(index);
        HitId::data_point(self.visual.visual.name.clone(), series, row)
    }

    pub fn data_point_colors(&self) -> colors::DataPointColors<'a> {
        let theme = self
            .props
            .objects()
            .get("dataPoint", "defaultColor")
            .filter(|p| p.source != crate::theme::PropSource::Visual)
            .and_then(|p| self.visual.theme.color(&p.value));
        colors::DataPointColors::new(&self.visual.visual.objects, self.visual.theme)
            .with_theme_default(theme)
            .with_slots(self.visual.nav.colors.of(&self.visual.visual.name))
    }

    /// Per-category opacity when this visual is the source of the current
    /// point selection (selected points opaque, others dimmed).
    pub fn selection_opacity(&self) -> Option<Vec<f64>> {
        let sel = self.visual.state.selected_points.as_ref()?;
        if sel.source != self.visual.visual.name || sel.points.is_empty() {
            return None;
        }
        let out = (0..self.data.len())
            .map(|i| {
                let fields = self.data.category_fields(i);
                let hit = sel.points.iter().any(|point| {
                    point.iter().all(|pf| {
                        let prop = pf.field.property();
                        match fields
                            .iter()
                            .find(|(m, _)| m.source.property.as_deref() == prop)
                        {
                            Some((_, v)) => **v == pf.value,
                            // Series fields of the point do not dim categories.
                            None => true,
                        }
                    })
                });
                if hit { 1.0 } else { DIMMED_OPACITY }
            })
            .collect();
        Some(out)
    }
}

/// The kind to draw: stacks of one measure without a legend are drawn as clusters, because Power
/// BI puts their labels after the end too.
fn beside_its_label(kind: ChartKind, data: &ChartData, props: &VisualProps<'_>) -> ChartKind {
    let combo = matches!(kind, ChartKind::Combo(_));
    let stacks = data.series.iter().filter(|s| !s.secondary).count();
    if data.series_meta.is_some()
        || stacks != 1
        || labels::DataLabels::read_totals(props, combo).show
    {
        return kind;
    }
    match kind {
        ChartKind::Bar(Stacking::Stacked) => ChartKind::Bar(Stacking::Clustered),
        ChartKind::Column(Stacking::Stacked) => ChartKind::Column(Stacking::Clustered),
        ChartKind::Combo(Stacking::Stacked) => ChartKind::Combo(Stacking::Clustered),
        other => other,
    }
}

/// Renders a chart into `frame.content` (nothing for an unknown type, a
/// missing query result or a too small box).
pub fn render(ctx: &VisualCtx<'_>) -> Option<Group> {
    let kind = ChartKind::from_visual_type(&ctx.visual.visual_type)?;
    let area = ctx.frame.content;
    if area.is_empty() || area.width < 4.0 || area.height < 4.0 {
        return None;
    }
    let dv = match ctx.data {
        Some(Ok(dv)) => dv,
        _ => return None,
    };
    let mut data = ChartData::of_visual(dv, &ctx.visual.visual_type);
    data.apply_conditional(ctx.visual, dv, ctx.theme);
    let props = ctx.theme.visual(ctx.visual);
    let kind = beside_its_label(kind, &data, &props);
    let cc = ChartCtx {
        visual: ctx,
        props,
        data: &data,
        kind,
        area,
        panel: None,
        in_grid: false,
        bar_domain: None,
    };
    let blank = data
        .series
        .iter()
        .all(|s| s.values.iter().all(Option::is_none));
    if blank
        && matches!(
            kind,
            ChartKind::Bar(_)
                | ChartKind::Column(_)
                | ChartKind::Combo(_)
                | ChartKind::Line
                | ChartKind::Area
                | ChartKind::StackedArea
        )
    {
        let single = ctx.visual.projections_for("Category").next().is_none();
        return (single && matches!(kind, ChartKind::Column(_))).then(|| blank_columns(area));
    }
    let grid = panels::render(&cc);
    let g = match kind {
        _ if grid.is_some() => grid.unwrap_or_default(),
        ChartKind::Pie | ChartKind::Donut => pie::render(&cc),
        ChartKind::Bar(stacking) => bar::render_bar(&cc, stacking),
        ChartKind::Column(stacking) => bar::render_column(&cc, stacking, false),
        ChartKind::Combo(stacking) => bar::render_column(&cc, stacking, true),
        ChartKind::Line | ChartKind::Area | ChartKind::StackedArea => line::render(&cc),
        ChartKind::Scatter => scatter::render(&cc),
        ChartKind::Funnel => funnel::render(&cc),
        ChartKind::Gauge => gauge::render(&cc),
        ChartKind::Treemap => treemap::render(&cc),
        ChartKind::Waterfall => waterfall::render(&cc),
        ChartKind::Ribbon => ribbon::render(&cc),
        ChartKind::Map(map_kind) => map::render(&cc, map_kind),
    };
    let mut g = g.with_class("pbi-chart");
    if data.truncated {
        data_reduced_hint(&mut g, area, ctx.theme);
    }
    if zoom::Zoom::read(&cc.objects()).is_none() {
        return Some(g);
    }
    let (right, bottom) = (area.right() + zoom::OUTSIDE, area.bottom() + zoom::OUTSIDE);
    let shown = Rect::new(area.x, area.y, right - area.x, bottom - area.y);
    let clip = shown.intersect(&ctx.frame.inner).unwrap_or(area);
    Some(g.with_clip(crate::scene::Clip::rect(clip)))
}

/// A small `i` badge in the top-right corner: not every data point is
/// shown (the query cut rows).
fn data_reduced_hint(g: &mut Group, area: Rect, theme: &ThemeResolver) {
    let color = theme
        .named_color("foregroundNeutralSecondary")
        .unwrap_or(Color::rgb(0x60, 0x5E, 0x5C));
    let r = 5.0;
    let (cx, cy) = (area.right() - r - 1.0, area.y + r + 1.0);
    let mut hint = Group::new().with_class("pbi-data-reduced");
    hint.push(
        PathNode::new(PathData::pie_slice(cx, cy, r, 0.0, 0.0, 360.0))
            .fill(Paint::solid(Color::WHITE))
            .stroke(Stroke::new(color, 1.0)),
    );
    let style = TextStyle::default()
        .with_size_pt(6.0)
        .with_color(color)
        .bold();
    let baseline = labels::baseline_centered(&style, cy);
    hint.text(cx, baseline, "i", style, TextAnchor::Middle);
    g.push(hint);
}

/// The icon of a chart without values.
fn blank_columns(area: Rect) -> Group {
    /// Side of the icon.
    const SIZE: f64 = 32.0;
    let ink = Paint::solid(Color::rgb(0x33, 0x33, 0x33));
    let (cx, cy) = area.center();
    let (x, y) = (cx - SIZE / 2.0, cy - SIZE / 2.0);
    let mut g = Group::new().with_class("pbi-chart-blank");
    g.rect(Rect::new(x + 0.4, y + 0.4, 2.1, 31.2), Some(ink), None);
    g.rect(Rect::new(x + 2.5, y + 29.4, 29.1, 2.2), Some(ink), None);
    for (left, top) in [(5.7, 8.1), (14.8, 12.6), (23.9, 3.8)] {
        g.push(
            RectNode::new(Rect::new(x + left, y + top, 4.7, 26.0 - top))
                .stroke(Stroke::new(ink.color, 2.2)),
        );
    }
    g
}
