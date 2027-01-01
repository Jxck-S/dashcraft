use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use pbi_engine::ValueKey;
use pbi_model::{Page, Visual};

use crate::conditional::{colors_by_category, is_group, legend_visual};
use crate::dataview::{CellValue, ColumnMeta, DataView, ValueColumn};
use crate::theme::ThemeResolver;

use super::ChartKind;
use super::colors::DataPointColors;

/// A value of the fields that color a chart; a measure among them has one key more.
pub type ColorKey = Vec<ValueKey>;

/// The key of the `nth` measure beside a legend of `fields` fields (a line of a combo chart).
pub fn measure_key(fields: usize, nth: usize) -> ColorKey {
    let mut key = vec![ValueKey::Blank; fields];
    key.push(ValueKey::text(&nth.to_string()));
    key
}

/// The theme colors of the values of one chart.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ColorSlots(HashMap<ColorKey, usize>);

impl ColorSlots {
    /// The slot of a value.
    pub fn get(&self, key: &[ValueKey]) -> Option<usize> {
        self.0.get(key).copied()
    }

    /// Equal for equal colors.
    pub fn fingerprint(&self) -> u64 {
        let of = |entry: (&ColorKey, &usize)| {
            let mut hasher = DefaultHasher::new();
            entry.hash(&mut hasher);
            hasher.finish()
        };
        self.0.iter().map(of).fold(0, u64::wrapping_add)
    }
}

/// The theme colors that the charts of a page share: a value of a field has the same color in each
/// of them, in the order in which the charts first use the values.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SharedColors(BTreeMap<String, ColorSlots>);

impl SharedColors {
    /// Without shared colors.
    pub const NONE: SharedColors = SharedColors(BTreeMap::new());

    /// The colors of the visuals of `page`, given the query result of each.
    pub fn new<'a>(
        page: &Page,
        theme: &ThemeResolver,
        data: impl Fn(&str) -> Option<&'a DataView>,
    ) -> Self {
        let mut charts: Vec<(&Visual, &DataView, Source)> = page
            .visuals
            .iter()
            .filter_map(|v| {
                let dv = data(&v.name)?;
                Some((v, dv, Source::of(v, dv)?))
            })
            .collect();
        let fields: Vec<String> = charts.iter().map(|c| c.2.fields.clone()).collect();
        charts.retain(|c| fields.iter().filter(|f| **f == c.2.fields).count() > 1);
        charts.sort_by(|a, b| {
            let (a, b) = (&a.0.position, &b.0.position);
            a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
        });
        let mut scales: HashMap<String, HashMap<ColorKey, usize>> = HashMap::new();
        let mut out = BTreeMap::new();
        for (visual, dv, source) in charts {
            let (values, lines) = source.keys(visual, dv, theme);
            let scale = scales.entry(source.fields).or_default();
            let mut slots = HashMap::new();
            for key in values {
                let next = scale.len();
                slots.insert(key.clone(), *scale.entry(key).or_insert(next));
            }
            // Power BI gives a line the next free color without taking it.
            slots.extend(lines.into_iter().zip(scale.len()..));
            out.insert(visual.name.clone(), ColorSlots(slots));
        }
        Self(out)
    }

    /// The slots of a visual.
    pub fn of(&self, visual: &str) -> Option<&ColorSlots> {
        self.0.get(visual)
    }
}

/// Where the colors of a chart come from.
struct Source {
    fields: String,
    by_legend: bool,
}

impl Source {
    /// The fields of `visual` that get colors; `None` if it does not share any.
    fn of(visual: &Visual, dv: &DataView) -> Option<Self> {
        let kind = ChartKind::from_visual_type(&visual.visual_type)?;
        let cat = dv.categorical.as_ref()?;
        let legend = cat.series_meta_idx.is_some();
        let by_legend = match kind {
            ChartKind::Pie | ChartKind::Donut => false,
            ChartKind::Treemap => legend,
            ChartKind::Bar(_)
            | ChartKind::Column(_)
            | ChartKind::Line
            | ChartKind::Area
            | ChartKind::StackedArea
            | ChartKind::Combo(_)
            | ChartKind::Scatter
            | ChartKind::Ribbon
                if legend =>
            {
                true
            }
            _ => return None,
        };
        let by_rule = legend_visual(visual).is_some() || (!by_legend && colors_by_category(visual));
        if by_rule || (by_legend && kind != ChartKind::Scatter && several_measures(dv)) {
            return None;
        }
        let metas: Vec<&ColumnMeta> = if by_legend {
            let outer = cat.outer_series_metas.iter().copied();
            outer
                .chain(cat.series_meta_idx)
                .filter_map(|i| dv.meta(i))
                .collect()
        } else {
            let all = cat.categories.iter().filter_map(|c| dv.meta(c.meta_idx));
            all.filter(|m| is_group(&m.roles)).collect()
        };
        if !by_legend && metas.iter().any(|m| m.roles.iter().any(|r| r == "Rows")) {
            return None;
        }
        let names: Option<Vec<String>> = metas
            .iter()
            .map(|m| {
                let source = &m.source;
                Some(format!(
                    "{:?}.{:?}",
                    source.entity.as_ref()?,
                    source.property.as_ref()?
                ))
            })
            .collect();
        let fields = names.filter(|n| !n.is_empty())?.join(" ");
        Some(Self { fields, by_legend })
    }

    /// The values that take a color, and those that only look one up.
    fn keys(
        &self,
        visual: &Visual,
        dv: &DataView,
        theme: &ThemeResolver,
    ) -> (Vec<ColorKey>, Vec<ColorKey>) {
        let Some(cat) = &dv.categorical else {
            return (Vec::new(), Vec::new());
        };
        let colors = DataPointColors::new(&visual.objects, theme);
        let one_color = if visual.visual_type == "treemap" && !self.by_legend {
            colors.every_point_color()
        } else {
            colors.every_value_color()
        };
        if one_color.is_some() {
            return (Vec::new(), Vec::new());
        }
        let pinned = |cells: &[(&ColumnMeta, &CellValue)]| {
            let fields: Vec<_> = cells.iter().map(|(m, c)| (*m, &c.raw)).collect();
            colors.scoped_color(&fields).is_some()
        };
        let key = |cells: &[(&ColumnMeta, &CellValue)]| -> ColorKey {
            cells.iter().map(|(_, c)| ValueKey::from(&c.raw)).collect()
        };
        let (mut out, mut line_keys) = (Vec::new(), Vec::new());
        if !self.by_legend {
            let columns = cat.categories.iter().filter_map(|c| {
                let meta = dv.meta(c.meta_idx).filter(|m| is_group(&m.roles))?;
                Some((meta, &c.values))
            });
            let columns: Vec<_> = columns.collect();
            for i in 0..cat.len() {
                let cells: Vec<_> = columns
                    .iter()
                    .filter_map(|(m, values)| Some((*m, values.get(i)?)))
                    .collect();
                if !pinned(&cells) {
                    out.push(key(&cells));
                }
            }
            return (out, line_keys);
        }
        let metas: Vec<&ColumnMeta> = (cat.outer_series_metas.iter().copied())
            .chain(cat.series_meta_idx)
            .filter_map(|i| dv.meta(i))
            .collect();
        let mut lines = 0;
        for column in cat.values.iter().filter(|c| is_drawn(dv, c)) {
            if column.series.is_none() {
                line_keys.push(measure_key(metas.len(), lines));
                lines += 1;
                continue;
            }
            let values = column.outer_series.iter().chain(&column.series);
            let cells: Vec<_> = metas.iter().copied().zip(values).collect();
            if !pinned(&cells) {
                out.push(key(&cells));
            }
        }
        (out, line_keys)
    }
}

/// `false` for tooltip fields.
fn is_drawn(dv: &DataView, column: &ValueColumn) -> bool {
    dv.meta(column.meta_idx)
        .is_some_and(|m| !m.roles.iter().any(|r| r == "Tooltips"))
}

/// `true` if a legend field is combined with more than one measure.
fn several_measures(dv: &DataView) -> bool {
    let columns = dv.categorical.iter().flat_map(|c| &c.values);
    let mut of_legend = columns.filter(|c| c.series.is_some() && is_drawn(dv, c));
    let first = of_legend.next().map(|c| c.meta_idx);
    of_legend.any(|c| Some(c.meta_idx) != first)
}
