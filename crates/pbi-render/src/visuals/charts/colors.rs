//! Data colors: theme `dataColors` and `dataPoint` formatting objects.
//!
//! Precedence (as Power BI's color helper): an explicit `dataPoint.fill`
//! whose selector matches the point (per category / per series value via
//! `selector.data[].scopeId` comparisons, per measure via
//! `selector.metadata`), then `dataPoint.defaultColor` (or a
//! default-selector / `dataViewWildcard` `fill`), then the next palette
//! color. A palette slot is consumed only by points without an explicit
//! color, so in a pie whose "Online" slice is pinned to green the other
//! slices still start at `dataColors[0]`.

use pbi_engine::{Value, ValueKey};
use pbi_model::LiteralValue;
use serde_json::Value as Json;

use crate::conditional::is_group;
use crate::dataview::ColumnMeta;
use crate::scene::Color;
use crate::theme::ThemeResolver;

use super::shared::{ColorKey, ColorSlots, measure_key};
use super::{ChartData, SeriesData};

/// `dataPoint` entries of a visual, resolved against the theme.
#[derive(Debug, Clone, Copy)]
pub struct DataPointColors<'a> {
    objects: &'a Json,
    resolver: &'a ThemeResolver,
    pub(super) theme_default: Option<Color>,
    slots: Option<&'a ColorSlots>,
}

impl<'a> DataPointColors<'a> {
    pub fn new(objects: &'a Json, resolver: &'a ThemeResolver) -> Self {
        Self {
            objects,
            resolver,
            theme_default: None,
            slots: None,
        }
    }

    /// Sets the `defaultColor` of the theme, which a color of the visual wins from.
    pub fn with_theme_default(self, theme_default: Option<Color>) -> Self {
        Self {
            theme_default,
            ..self
        }
    }

    /// With the theme colors that the values of this chart have on the page.
    pub fn with_slots(self, slots: Option<&'a ColorSlots>) -> Self {
        Self { slots, ..self }
    }

    /// The place in the theme colors of a value without a color of its own: the one it has on the
    /// page, else the `next` one.
    pub fn slot(&self, key: &[ValueKey], next: &mut usize) -> usize {
        self.slots.and_then(|s| s.get(key)).unwrap_or_else(|| {
            *next += 1;
            *next - 1
        })
    }

    fn entries(&self) -> impl Iterator<Item = (&'a Json, Option<&'a Json>)> + 'a {
        pbi_pbir::objects::entries(self.objects, "dataPoint")
    }

    fn fill_of(&self, props: &Json, prop: &str) -> Option<Color> {
        props.get(prop).and_then(|v| self.resolver.color(v))
    }

    /// A fixed `fill` for every point (wildcard selector).
    pub fn every_point_color(&self) -> Option<Color> {
        self.entries()
            .filter(|(_, selector)| {
                let of_measure = selector.is_some_and(|s| s.get("metadata").is_some());
                is_wildcard(*selector) && !of_measure
            })
            .find_map(|(props, _)| self.fill_of(props, "fill"))
    }

    /// The color of every legend value or slice without one of its own.
    pub fn every_value_color(&self) -> Option<Color> {
        self.every_point_color().or_else(|| self.default_fill())
    }

    /// `defaultColor` of the chart itself.
    pub fn default_fill(&self) -> Option<Color> {
        self.entries()
            .filter(|(_, selector)| pbi_pbir::objects::is_default_selector(*selector))
            .find_map(|(props, _)| self.fill_of(props, "defaultColor"))
    }

    /// `defaultColor` (or a `fill` with the default / wildcard selector).
    pub fn default_color(&self) -> Option<Color> {
        let mut fallback = None;
        for (props, selector) in self.entries() {
            if pbi_pbir::objects::is_default_selector(selector) || is_wildcard(selector) {
                if let Some(c) = self.fill_of(props, "defaultColor") {
                    return Some(c);
                }
                if fallback.is_none() {
                    fallback = self.fill_of(props, "fill");
                }
            }
        }
        fallback
    }

    /// Explicit color for a measure (`selector.metadata == query_ref`).
    pub fn measure_color(&self, query_ref: &str) -> Option<Color> {
        self.entries().find_map(|(props, selector)| {
            let s = selector?;
            (s.get("metadata").and_then(Json::as_str) == Some(query_ref) && s.get("data").is_none())
                .then(|| self.fill_of(props, "fill"))
                .flatten()
        })
    }

    /// Explicit color for the point identified by `fields` (column meta,
    /// value) pairs (a category row, a series value, or both).
    pub fn scoped_color(&self, fields: &[(&ColumnMeta, &Value)]) -> Option<Color> {
        if fields.is_empty() {
            return None;
        }
        self.entries().find_map(|(props, selector)| {
            let data = selector?.get("data")?.as_array()?;
            let scoped: Vec<&Json> = data.iter().filter_map(|d| d.get("scopeId")).collect();
            if scoped.is_empty() {
                return None;
            }
            scoped
                .iter()
                .all(|scope| scope_matches(scope, fields, 0))
                .then(|| self.fill_of(props, "fill"))
                .flatten()
        })
    }
}

/// The visual's `objects` as series `s` has them: entries whose selector
/// matches the series (its value, or its measure) win over the general ones.
pub fn series_objects(objects: &Json, names: &[&str], data: &ChartData, s: &SeriesData) -> Json {
    let fields = data.series_fields(s);
    let matches = |selector: &Json| {
        if let Some(conditions) = selector.get("data").and_then(Json::as_array) {
            return !conditions.is_empty()
                && conditions.iter().all(|d| {
                    d.get("scopeId")
                        .is_some_and(|scope| scope_matches(scope, &fields, 0))
                });
        }
        selector.get("metadata").and_then(Json::as_str) == Some(s.query_ref.as_str())
    };
    let mut out = serde_json::Map::new();
    for name in names {
        let mut general = serde_json::Map::new();
        let mut own = serde_json::Map::new();
        for (props, selector) in pbi_pbir::objects::entries(objects, name) {
            let target =
                if pbi_pbir::objects::is_default_selector(selector) || is_wildcard(selector) {
                    &mut general
                } else if selector.is_some_and(matches) {
                    &mut own
                } else {
                    continue;
                };
            for (k, v) in props.as_object().into_iter().flatten() {
                target.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        general.extend(own);
        out.insert(
            (*name).to_owned(),
            serde_json::json!([{ "properties": general }]),
        );
    }
    Json::Object(out)
}

fn is_wildcard(selector: Option<&Json>) -> bool {
    selector
        .and_then(|s| s.get("data"))
        .and_then(Json::as_array)
        .is_some_and(|d| !d.is_empty() && d.iter().all(|e| e.get("dataViewWildcard").is_some()))
}

/// `true` if a `scopeId` condition holds for `fields`.
fn scope_matches(scope: &Json, fields: &[(&ColumnMeta, &Value)], depth: u8) -> bool {
    if depth > 8 {
        return false;
    }
    if let Some(and) = scope.get("And") {
        return match (and.get("Left"), and.get("Right")) {
            (Some(l), Some(r)) => {
                scope_matches(l, fields, depth + 1) && scope_matches(r, fields, depth + 1)
            }
            _ => false,
        };
    }
    let Some(cmp) = scope.get("Comparison") else {
        return false;
    };
    if cmp
        .get("ComparisonKind")
        .and_then(Json::as_i64)
        .unwrap_or(0)
        != 0
    {
        return false;
    }
    let (Some(left), Some(raw)) = (
        cmp.get("Left"),
        cmp.get("Right")
            .and_then(|r| r.get("Literal"))
            .and_then(|l| l.get("Value"))
            .and_then(Json::as_str),
    ) else {
        return false;
    };
    let Some((entity, property)) = column_of(left) else {
        return false;
    };
    let Ok(literal) = LiteralValue::parse(raw) else {
        return false;
    };
    fields.iter().any(|(meta, value)| {
        let src = &meta.source;
        let prop_ok = src.property.as_deref() == Some(property);
        let entity_ok = match (entity, src.entity.as_deref()) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        prop_ok && entity_ok && literal_eq(&literal, value)
    })
}

/// `(entity, property)` of a `Column` / `HierarchyLevel` expression.
fn column_of(expr: &Json) -> Option<(Option<&str>, &str)> {
    if let Some(col) = expr.get("Column") {
        let entity = col
            .get("Expression")
            .and_then(|e| e.get("SourceRef"))
            .and_then(|s| s.get("Entity"))
            .and_then(Json::as_str);
        return Some((entity, col.get("Property")?.as_str()?));
    }
    if let Some(level) = expr.get("HierarchyLevel") {
        return Some((None, level.get("Level")?.as_str()?));
    }
    None
}

/// Literal ↔ engine value equality (text exact, numbers numerically, dates
/// by their ISO text).
pub fn literal_eq(literal: &LiteralValue, value: &Value) -> bool {
    match (literal, value) {
        (LiteralValue::Null, Value::Blank) => true,
        (LiteralValue::Text(s), Value::String(v)) => s.as_str() == v.as_ref(),
        (LiteralValue::Boolean(a), Value::Boolean(b)) => a == b,
        (LiteralValue::Integer(i), v) if v.is_numeric() => v.as_f64() == Some(*i as f64),
        (LiteralValue::Double(d) | LiteralValue::Decimal(d), v) if v.is_numeric() => v
            .as_f64()
            .is_some_and(|x| (x - d).abs() <= 1e-9 * d.abs().max(1.0)),
        (LiteralValue::DateTime(iso), Value::DateTime(_)) => {
            let json = pbi_session::value_to_json(value);
            let text = json.as_str().unwrap_or("");
            let n = 19.min(iso.len()).min(text.len());
            n >= 10 && iso.get(..n) == text.get(..n)
        }
        _ => false,
    }
}

/// Assigns colors in order: explicit colors win, other items take
/// `default` when set, else the next palette color.
fn allocate(
    explicit: impl Iterator<Item = (Option<Color>, ColorKey)>,
    default: Option<Color>,
    colors: &DataPointColors<'_>,
) -> Vec<Color> {
    let mut next = 0usize;
    explicit
        .map(|(own, key)| {
            own.or(default)
                .unwrap_or_else(|| colors.resolver.data_color(colors.slot(&key, &mut next)))
        })
        .collect()
}

/// One color per category, that of its rule with `by_rule` (pie/donut slices; bars with per-category
/// colors use [`DataPointColors::scoped_color`] directly).
pub fn category_colors(
    colors: &DataPointColors<'_>,
    data: &ChartData,
    by_rule: bool,
) -> Vec<Color> {
    let rule = |i: usize| data.series.first()?.conditional_fill(i);
    let explicit = (0..data.categories.len()).map(|i| {
        let fields = data.category_fields(i);
        let own = colors.scoped_color(&fields);
        let groups = fields.iter().filter(|(meta, _)| is_group(&meta.roles));
        let key = groups.map(|(_, v)| ValueKey::from(*v)).collect();
        (own.or_else(|| rule(i).filter(|_| by_rule)), key)
    });
    allocate(explicit, colors.every_value_color(), colors)
}

/// One color per series: series value / measure overrides, then the color for every legend value or
/// (charts with one measure) for the whole chart, then the palette.
pub fn series_colors(
    colors: &DataPointColors<'_>,
    data: &ChartData,
    resolver: &ThemeResolver,
) -> Vec<Color> {
    let default = colors
        .default_color()
        .filter(|_| data.series.len() == 1 && data.series_meta.is_none())
        .or(colors.theme_default.filter(|_| data.series_meta.is_none()));
    let of_legend = colors.every_value_color();
    let explicit = data.series.iter().map(|s| {
        let by_value = colors.scoped_color(&data.series_fields(s));
        by_value.or(s.legend_fill).or_else(|| {
            let whole = s.series_value.is_none();
            let of_measure = colors.measure_color(&s.query_ref).filter(|_| whole);
            of_measure.or(of_legend.filter(|_| !whole))
        })
    });
    let several_measures = data.series_meta.is_none() && data.series.len() > 1;
    if several_measures {
        let color_of = |(i, c): (usize, Option<Color>)| {
            c.or(default).unwrap_or_else(|| resolver.data_color(i))
        };
        return explicit.enumerate().map(color_of).collect();
    }
    let mut lines = 0;
    let keys = data.series.iter().map(|s| {
        if s.series_value.is_none() {
            lines += 1;
            return measure_key(data.outer_series_metas.len() + 1, lines - 1);
        }
        let values = s.outer_series_values.iter().chain(&s.series_value);
        values.map(ValueKey::from).collect()
    });
    let mut next = 0;
    explicit
        .zip(keys)
        .zip(&data.series)
        .map(|((own, key), s): ((Option<Color>, ColorKey), _)| {
            let own = own.or(default);
            let takes_slot = own.is_none() || s.series_value.is_none();
            let slot = takes_slot.then(|| colors.slot(&key, &mut next));
            own.unwrap_or_else(|| resolver.data_color(slot.unwrap_or(0)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn literals_compare_with_engine_values() {
        let text = LiteralValue::parse("'Online'").unwrap();
        assert!(literal_eq(&text, &Value::String("Online".into())));
        assert!(!literal_eq(&text, &Value::String("online".into())));
        let int = LiteralValue::parse("3L").unwrap();
        assert!(literal_eq(&int, &Value::Double(3.0)));
        assert!(literal_eq(&LiteralValue::Null, &Value::Blank));
        assert!(!literal_eq(&int, &Value::Blank));
    }

    #[test]
    fn default_and_measure_colors() {
        let objects = json!({"dataPoint": [
            {"properties": {"defaultColor": {"solid": {"color": "#112233"}}}},
            {"properties": {"fill": {"solid": {"color": "#445566"}}}, "selector": {"metadata": "T.M"}}
        ]});
        let r = ThemeResolver::default();
        let c = DataPointColors::new(&objects, &r);
        assert_eq!(c.default_color(), Some(Color::rgb(0x11, 0x22, 0x33)));
        assert_eq!(c.measure_color("T.M"), Some(Color::rgb(0x44, 0x55, 0x66)));
        assert_eq!(c.measure_color("T.X"), None);
    }
}
