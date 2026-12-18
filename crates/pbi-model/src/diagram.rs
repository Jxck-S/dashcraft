//! Model view layouts: the typed, lossless content of a semantic model's
//! `diagramLayout.json` (PBIP) or `DiagramLayout` part (PBIX, PBIT).
//!
//! Every object keeps the properties it does not model, and explicit
//! `null`s, in `extra`, plus the source key order; numbers keep their
//! source digits ([`serde_json::Number`]). An unchanged layout therefore
//! serializes back to the same JSON with the same key order, and an edited
//! one changes only what was edited. Objects created here are written in the
//! key order Power BI Desktop uses. A modelled property holding a value of
//! another type (say a layout that is not an object) makes the whole file
//! unreadable, so callers keep its bytes and do not edit it: typing it
//! partially could drop content on the next edit.
//!
//! Nodes name their table (`nodeIndex`) and carry its lineage tag
//! (`nodeLineageTag`) when it has one; names are matched case-insensitively.

use std::fmt;

use serde::Serialize;
use serde_json::{Number, Value};

use crate::names::names_eq;
use crate::semantic::{ColumnKind, Model, Table};

/// Insertion-ordered JSON object (`preserve_order` is enabled workspace-wide).
pub type JsonMap = serde_json::Map<String, Value>;

/// The name of the layout that shows every table.
pub const ALL_TABLES: &str = "All tables";
/// The `version` Power BI Desktop writes.
pub const LAYOUT_VERSION: &str = "1.1.0";
/// Width of a table card in a layout Power BI Desktop writes.
pub const CARD_WIDTH: f64 = 234.0;
/// Most layouts and nodes per layout a layout file may have; larger files
/// are not read as layouts (they are kept as they are).
pub const MAX_DIAGRAMS: usize = 1_000;
/// See [`MAX_DIAGRAMS`].
pub const MAX_NODES: usize = 10_000;

/// Source order of an object's keys. Equality always holds: key order is
/// presentation, not content.
#[derive(Clone, Default)]
pub struct KeyOrder(Vec<String>);

impl PartialEq for KeyOrder {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl fmt::Debug for KeyOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.0).finish()
    }
}

/// Declares a lossless JSON object: known properties are `Option<T>`
/// fields (a value of another type is an error; an explicit `null` is kept
/// in `extra` until the field is set), the rest stays in `extra`; keys are
/// written back in source order, new ones in declaration order.
macro_rules! layout_object {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $(
                $(#[$fmeta:meta])*
                $key:literal => $field:ident : $ty:ty
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default)]
        pub struct $name {
            $( $(#[$fmeta])* pub $field: Option<$ty>, )*
            /// Properties not modelled above, plus explicit `null`s, in
            /// source order.
            pub extra: JsonMap,
            /// Source key order.
            pub key_order: KeyOrder,
        }

        impl $name {
            /// Builds the value from a JSON object, recording key order.
            ///
            /// # Errors
            /// When a modelled property holds a value of another type
            /// (other than `null`), here or in a nested object.
            pub fn from_map(map: JsonMap) -> Result<Self, DiagramLayoutError> {
                let mut out = Self::default();
                out.key_order.0 = Vec::with_capacity(map.len());
                for (key, value) in map {
                    out.key_order.0.push(key.clone());
                    if value.is_null() {
                        out.extra.insert(key, value);
                        continue;
                    }
                    match key.as_str() {
                        $( $key => match serde_json::from_value::<$ty>(value) {
                            Ok(v) => out.$field = Some(v),
                            Err(e) => {
                                return Err(DiagramLayoutError(format!("`{}`: {e}", $key)));
                            }
                        }, )*
                        _ => {
                            out.extra.insert(key, value);
                        }
                    }
                }
                Ok(out)
            }
        }

        impl Serialize for $name {
            /// A set field supersedes an explicit `null` of the same key in
            /// `extra`; any other value there under a modelled key is an
            /// error rather than silently dropped.
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeMap;
                $(
                    if self.$field.is_some()
                        && self.extra.get($key).is_some_and(|v| !v.is_null())
                    {
                        return Err(<S::Error as serde::ser::Error>::custom(format!(
                            "`{}` is both modelled and kept as another value",
                            $key
                        )));
                    }
                )*
                let mut map = serializer.serialize_map(None)?;
                let mut done: std::collections::HashSet<&str> = std::collections::HashSet::new();
                for key in &self.key_order.0 {
                    let key = key.as_str();
                    if done.contains(key) {
                        continue;
                    }
                    let written = match key {
                        $( $key => match &self.$field {
                            Some(v) => {
                                map.serialize_entry($key, v)?;
                                true
                            }
                            None => false,
                        }, )*
                        _ => false,
                    };
                    if written {
                        done.insert(key);
                    } else if let Some((k, v)) = self.extra.get_key_value(key) {
                        map.serialize_entry(k, v)?;
                        done.insert(k.as_str());
                    }
                }
                $(
                    if !done.contains($key) && let Some(v) = &self.$field {
                        map.serialize_entry($key, v)?;
                        done.insert($key);
                    }
                )*
                for (k, v) in &self.extra {
                    if !done.contains(k.as_str()) {
                        map.serialize_entry(k, v)?;
                        done.insert(k.as_str());
                    }
                }
                map.end()
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let map = <JsonMap as serde::Deserialize>::deserialize(deserializer)?;
                Self::from_map(map).map_err(|e| <D::Error as serde::de::Error>::custom(e.0))
            }
        }
    };
}

layout_object! {
    /// The Model view layouts of a semantic model.
    pub struct DiagramLayout {
        "version" => version: String,
        "diagrams" => diagrams: Vec<Diagram>,
        "selectedDiagram" => selected_diagram: String,
        "defaultDiagram" => default_diagram: String,
    }
}

layout_object! {
    /// One layout (a tab of the Model view).
    pub struct Diagram {
        "ordinal" => ordinal: Number,
        "scrollPosition" => scroll_position: Point,
        "nodes" => nodes: Vec<DiagramNode>,
        "name" => name: String,
        "zoomValue" => zoom_value: Number,
        "pinKeyFieldsToTop" => pin_key_fields_to_top: bool,
        "showExtraHeaderInfo" => show_extra_header_info: bool,
        "hideKeyFieldsWhenCollapsed" => hide_key_fields_when_collapsed: bool,
        "tablesLocked" => tables_locked: bool,
    }
}

layout_object! {
    /// A table card in a layout.
    pub struct DiagramNode {
        "location" => location: Point,
        "nodeIndex" => node_index: String,
        "nodeLineageTag" => node_lineage_tag: String,
        "size" => size: Size,
        "zIndex" => z_index: Number,
    }
}

layout_object! {
    /// A position.
    pub struct Point {
        "x" => x: Number,
        "y" => y: Number,
    }
}

layout_object! {
    /// A card size.
    pub struct Size {
        "height" => height: Number,
        "width" => width: Number,
    }
}

/// Why a layout file could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid diagram layout: {0}")]
pub struct DiagramLayoutError(pub String);

/// `value` as a JSON number: integral values as integers (`50`, not
/// `50.0`), others with the shortest digits that read back the same; `0`
/// for non-finite values.
#[must_use]
pub fn json_number(value: f64) -> Number {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 9.0e15 {
        return Number::from(value as i64);
    }
    Number::from_f64(value).unwrap_or_else(|| Number::from(0))
}

fn finite(n: Option<&Number>) -> Option<f64> {
    n.and_then(Number::as_f64).filter(|f| f.is_finite())
}

/// Replaces `slot` unless it already holds `value` (keeps the source digits
/// of unchanged numbers).
fn set_number(slot: &mut Option<Number>, value: f64) {
    if finite(slot.as_ref()) != Some(value) {
        *slot = Some(json_number(value));
    }
}

impl Point {
    #[must_use]
    pub fn new(x: f64, y: f64) -> Self {
        Self {
            x: Some(json_number(x)),
            y: Some(json_number(y)),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn x_value(&self) -> f64 {
        finite(self.x.as_ref()).unwrap_or(0.0)
    }

    #[must_use]
    pub fn y_value(&self) -> f64 {
        finite(self.y.as_ref()).unwrap_or(0.0)
    }
}

impl Size {
    #[must_use]
    pub fn new(width: f64, height: f64) -> Self {
        Self {
            height: Some(json_number(height)),
            width: Some(json_number(width)),
            ..Self::default()
        }
    }
}

/// The card size Power BI Desktop gives a table it adds to a layout: 234
/// wide, 80 plus 24 per column, measure and hierarchy high, at most 300.
#[must_use]
pub fn card_size(table: &Table) -> (f64, f64) {
    let fields = table
        .columns
        .iter()
        .filter(|c| c.kind != ColumnKind::RowNumber)
        .count()
        + table.measures.len()
        + table.hierarchies.len();
    let height = (80.0 + 24.0 * fields as f64).min(300.0);
    (CARD_WIDTH, height)
}

impl DiagramNode {
    /// A node for `table` at `(x, y)`, sized and keyed as Power BI Desktop
    /// does.
    #[must_use]
    pub fn new(table: &Table, x: f64, y: f64) -> Self {
        let (width, height) = card_size(table);
        Self {
            location: Some(Point::new(x, y)),
            node_index: Some(table.name.clone()),
            node_lineage_tag: table.lineage_tag.clone(),
            size: Some(Size::new(width, height)),
            z_index: Some(Number::from(0)),
            ..Self::default()
        }
    }

    /// The table name (`nodeIndex`).
    #[must_use]
    pub fn table(&self) -> Option<&str> {
        self.node_index.as_deref()
    }

    #[must_use]
    pub fn x(&self) -> f64 {
        self.location.as_ref().map_or(0.0, Point::x_value)
    }

    #[must_use]
    pub fn y(&self) -> f64 {
        self.location.as_ref().map_or(0.0, Point::y_value)
    }

    #[must_use]
    pub fn width(&self) -> f64 {
        finite(self.size.as_ref().and_then(|s| s.width.as_ref()))
            .unwrap_or(CARD_WIDTH)
            .max(0.0)
    }

    #[must_use]
    pub fn height(&self) -> f64 {
        finite(self.size.as_ref().and_then(|s| s.height.as_ref()))
            .unwrap_or(0.0)
            .max(0.0)
    }

    /// Whether the card is shown collapsed (a property some files have).
    #[must_use]
    pub fn collapsed(&self) -> bool {
        ["isCollapsed", "collapsed"]
            .iter()
            .any(|k| self.extra.get(*k).and_then(Value::as_bool) == Some(true))
    }

    /// Moves the card; unchanged coordinates keep their source digits.
    pub fn set_location(&mut self, x: f64, y: f64) {
        let location = self.location.get_or_insert_with(Point::default);
        set_number(&mut location.x, x);
        set_number(&mut location.y, y);
    }

    /// Whether this node is the card of `table` (by name, else by lineage
    /// tag when the name matches no table of `model`).
    #[must_use]
    pub fn is_for(&self, table: &Table, model: &Model) -> bool {
        match self.table() {
            Some(name) if names_eq(name, &table.name) => true,
            Some(name) if model.table(name).is_some() => false,
            _ => match (&self.node_lineage_tag, &table.lineage_tag) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
        }
    }

    /// The table of `model` this node shows (see [`Self::is_for`]).
    #[must_use]
    pub fn resolve<'m>(&self, model: &'m Model) -> Option<&'m Table> {
        if let Some(t) = self.table().and_then(|name| model.table(name)) {
            return Some(t);
        }
        let tag = self.node_lineage_tag.as_deref()?;
        model
            .tables
            .iter()
            .find(|t| t.lineage_tag.as_deref() == Some(tag))
    }
}

impl Diagram {
    /// An empty layout named `name` with Power BI Desktop's defaults.
    #[must_use]
    pub fn new(name: &str, ordinal: i64) -> Self {
        Self {
            ordinal: Some(Number::from(ordinal)),
            scroll_position: Some(Point::new(0.0, 0.0)),
            nodes: Some(Vec::new()),
            name: Some(name.to_owned()),
            zoom_value: Some(Number::from(100)),
            pin_key_fields_to_top: Some(false),
            show_extra_header_info: Some(false),
            hide_key_fields_when_collapsed: Some(false),
            tables_locked: Some(false),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        self.name.as_deref().unwrap_or_default()
    }

    /// `zoomValue` in percent (100 when missing or invalid).
    #[must_use]
    pub fn zoom(&self) -> f64 {
        finite(self.zoom_value.as_ref())
            .filter(|z| *z > 0.0)
            .unwrap_or(100.0)
    }

    #[must_use]
    pub fn nodes(&self) -> &[DiagramNode] {
        self.nodes.as_deref().unwrap_or_default()
    }

    pub fn nodes_mut(&mut self) -> &mut Vec<DiagramNode> {
        self.nodes.get_or_insert_with(Vec::new)
    }

    /// The card of `table`.
    #[must_use]
    pub fn node(&self, table: &Table, model: &Model) -> Option<&DiagramNode> {
        self.nodes().iter().find(|n| n.is_for(table, model))
    }

    /// The card of `table`, mutable.
    pub fn node_mut(&mut self, table: &Table, model: &Model) -> Option<&mut DiagramNode> {
        self.nodes_mut().iter_mut().find(|n| n.is_for(table, model))
    }

    fn ordinal_value(&self) -> Option<i64> {
        self.ordinal.as_ref().and_then(Number::as_i64)
    }
}

impl DiagramLayout {
    /// A layout file with an empty "All tables" layout, as Power BI Desktop
    /// starts one.
    #[must_use]
    pub fn new() -> Self {
        Self {
            version: Some(LAYOUT_VERSION.to_owned()),
            diagrams: Some(vec![Diagram::new(ALL_TABLES, 0)]),
            selected_diagram: Some(ALL_TABLES.to_owned()),
            default_diagram: Some(ALL_TABLES.to_owned()),
            ..Self::default()
        }
    }

    /// Reads a layout file's text (without a byte-order mark).
    ///
    /// # Errors
    /// When the text is not a JSON object, a modelled property holds a
    /// value of another type (a layout or node that is not an object, a
    /// name that is not a string, …), or it has more than [`MAX_DIAGRAMS`]
    /// layouts or [`MAX_NODES`] nodes in one layout.
    pub fn parse(text: &str) -> Result<Self, DiagramLayoutError> {
        let map: JsonMap = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|e| DiagramLayoutError(e.to_string()))?;
        let layout = Self::from_map(map)?;
        if layout.diagrams().len() > MAX_DIAGRAMS
            || layout
                .diagrams()
                .iter()
                .any(|d| d.nodes().len() > MAX_NODES)
        {
            return Err(DiagramLayoutError("too many layouts or nodes".into()));
        }
        Ok(layout)
    }

    #[must_use]
    pub fn diagrams(&self) -> &[Diagram] {
        self.diagrams.as_deref().unwrap_or_default()
    }

    pub fn diagrams_mut(&mut self) -> &mut Vec<Diagram> {
        self.diagrams.get_or_insert_with(Vec::new)
    }

    /// The layout named `name` (case-insensitive).
    #[must_use]
    pub fn diagram(&self, name: &str) -> Option<&Diagram> {
        self.diagrams().iter().find(|d| names_eq(d.name(), name))
    }

    /// The layout named `name` (case-insensitive), mutable.
    pub fn diagram_mut(&mut self, name: &str) -> Option<&mut Diagram> {
        self.diagrams_mut()
            .iter_mut()
            .find(|d| names_eq(d.name(), name))
    }

    /// The name of the layout that shows every table: `defaultDiagram`,
    /// else the first layout's, else "All tables".
    #[must_use]
    pub fn default_name(&self) -> &str {
        self.default_diagram
            .as_deref()
            .filter(|n| self.diagram(n).is_some())
            .or_else(|| self.diagrams().first().map(Diagram::name))
            .unwrap_or(ALL_TABLES)
    }

    /// Whether `name` is the layout that shows every table.
    #[must_use]
    pub fn is_default(&self, name: &str) -> bool {
        names_eq(self.default_name(), name)
    }

    /// The first free name of the form `Layout N` (N ≥ 1).
    #[must_use]
    pub fn next_layout_name(&self) -> String {
        (1..)
            .map(|n| format!("Layout {n}"))
            .find(|name| self.diagram(name).is_none())
            .unwrap_or_else(|| "Layout".to_owned())
    }

    /// The ordinal for a new layout (one past the largest).
    #[must_use]
    pub fn next_ordinal(&self) -> i64 {
        self.diagrams()
            .iter()
            .filter_map(Diagram::ordinal_value)
            .max()
            .map_or(0, |m| m.saturating_add(1))
    }

    /// Renames the nodes of table `old` to `new` in every layout; returns
    /// whether any changed.
    pub fn rename_table(&mut self, old: &str, new: &str) -> bool {
        let mut changed = false;
        for diagram in self.diagrams.iter_mut().flatten() {
            for node in diagram.nodes.iter_mut().flatten() {
                if let Some(name) = &mut node.node_index
                    && names_eq(name, old)
                    && name != new
                {
                    new.clone_into(name);
                    changed = true;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::{Column, DataType, Measure};

    const SAMPLE: &str = r#"{
  "version": "1.1.0",
  "diagrams": [
    {
      "ordinal": 0,
      "scrollPosition": { "x": 0, "y": 12.5 },
      "nodes": [
        {
          "location": { "x": 751.67378180665571, "y": -50 },
          "nodeIndex": "Orders",
          "nodeLineageTag": "tag-orders",
          "size": { "height": 300, "width": 234 },
          "zIndex": 0,
          "custom": [1, 2]
        }
      ],
      "name": "All tables",
      "zoomValue": 72.888888888888886,
      "pinKeyFieldsToTop": false,
      "showExtraHeaderInfo": false,
      "hideKeyFieldsWhenCollapsed": false,
      "tablesLocked": false,
      "future": null
    }
  ],
  "selectedDiagram": "All tables",
  "defaultDiagram": "All tables"
}"#;

    fn value(layout: &DiagramLayout) -> Value {
        serde_json::to_value(layout).unwrap()
    }

    fn same_text(a: &Value, b: &Value) -> bool {
        serde_json::to_string(a).unwrap() == serde_json::to_string(b).unwrap()
    }

    #[test]
    fn layouts_round_trip_with_key_order_digits_and_unknown_properties() {
        let layout = DiagramLayout::parse(SAMPLE).unwrap();
        let source: Value = serde_json::from_str(SAMPLE).unwrap();
        assert!(same_text(&value(&layout), &source));
        let node = &layout.diagrams()[0].nodes()[0];
        assert_eq!(node.table(), Some("Orders"));
        assert!((node.x() - 751.673_781_806_655_7).abs() < 1e-9);
        assert_eq!(node.y(), -50.0);
        assert_eq!(layout.default_name(), ALL_TABLES);
        assert!((layout.diagrams()[0].zoom() - 72.888).abs() < 0.01);
    }

    #[test]
    fn moving_a_node_changes_only_its_coordinates() {
        let mut layout = DiagramLayout::parse(SAMPLE).unwrap();
        let node = &mut layout.diagrams_mut()[0].nodes_mut()[0];
        node.set_location(751.673_781_806_655_7, 40.0);
        let text = serde_json::to_string(&layout).unwrap();
        assert!(text.contains(r#""x":751.67378180665571"#), "{text}");
        assert!(text.contains(r#""y":40}"#), "{text}");
        assert!(text.contains(r#""custom":[1,2]"#), "{text}");
    }

    #[test]
    fn values_of_an_unexpected_type_make_the_layout_unreadable() {
        for text in [
            "[1]",
            r#"{"diagrams": 3, "version": "1.1.0"}"#,
            r#"{"version": 1}"#,
            // A layout that is not an object next to real ones.
            r#"{"version":"1.1.0","diagrams":[{"ordinal":0,"nodes":[{"nodeIndex":"Orders","location":{"x":1,"y":2}}],"name":"All tables"},{"ordinal":1,"nodes":[],"name":"Sales"},"x"]}"#,
            // A node that is not an object next to a real one.
            r#"{"diagrams":[{"name":"All tables","nodes":[{"nodeIndex":"Orders"},null]}]}"#,
            r#"{"diagrams":[{"name":"All tables","nodes":[{"nodeIndex":"Orders","location":{"x":"1"}}]}]}"#,
        ] {
            let err = DiagramLayout::parse(text).unwrap_err();
            assert!(!err.0.is_empty(), "{text}");
        }
    }

    #[test]
    fn explicit_nulls_are_kept_until_set_and_kept_values_are_never_dropped() {
        let text =
            r#"{"version":null,"diagrams":[{"name":"All tables","nodes":null,"zoomValue":null}]}"#;
        let mut layout = DiagramLayout::parse(text).unwrap();
        assert_eq!(serde_json::to_string(&layout).unwrap(), text);
        let mut table = Table::new("Orders");
        table.columns.push(Column::data("Id", DataType::Int64));
        layout.diagrams_mut()[0]
            .nodes_mut()
            .push(DiagramNode::new(&table, 1.0, 2.0));
        let written = serde_json::to_string(&layout).unwrap();
        assert!(
            written.starts_with(
                r#"{"version":null,"diagrams":[{"name":"All tables","nodes":[{"location""#
            ),
            "{written}"
        );
        assert!(written.ends_with(r#""zoomValue":null}]}"#), "{written}");

        layout
            .extra
            .insert("diagrams".into(), Value::String("x".into()));
        assert!(serde_json::to_string(&layout).is_err());
    }

    #[test]
    fn new_objects_use_desktop_key_order_and_card_sizes() {
        let mut table = Table::new("Targets");
        table.lineage_tag = Some("tag-targets".into());
        for c in ["Store", "Month", "Target"] {
            table.columns.push(Column::data(c, DataType::Int64));
        }
        for m in ["A", "B", "C"] {
            table.measures.push(Measure::new(m, "1"));
        }
        let mut layout = DiagramLayout::new();
        layout.diagrams_mut()[0]
            .nodes_mut()
            .push(DiagramNode::new(&table, 50.0, 12.25));
        assert_eq!(
            serde_json::to_string(&layout).unwrap(),
            concat!(
                r#"{"version":"1.1.0","diagrams":[{"ordinal":0,"scrollPosition":{"x":0,"y":0},"#,
                r#""nodes":[{"location":{"x":50,"y":12.25},"nodeIndex":"Targets","#,
                r#""nodeLineageTag":"tag-targets","size":{"height":224,"width":234},"zIndex":0}],"#,
                r#""name":"All tables","zoomValue":100,"pinKeyFieldsToTop":false,"#,
                r#""showExtraHeaderInfo":false,"hideKeyFieldsWhenCollapsed":false,"tablesLocked":false}],"#,
                r#""selectedDiagram":"All tables","defaultDiagram":"All tables"}"#
            )
        );
        for _ in 0..10 {
            table.measures.push(Measure::new("M", "1"));
        }
        assert_eq!(card_size(&table), (CARD_WIDTH, 300.0));
    }

    #[test]
    fn layout_names_and_ordinals() {
        let mut layout = DiagramLayout::new();
        assert_eq!(layout.next_layout_name(), "Layout 1");
        layout.diagrams_mut().push(Diagram::new("layout 1", 4));
        assert_eq!(layout.next_layout_name(), "Layout 2");
        assert_eq!(layout.next_ordinal(), 5);
        assert!(layout.is_default("ALL TABLES"));
        assert!(!layout.is_default("Layout 1"));
    }

    #[test]
    fn nodes_follow_renamed_tables() {
        let mut layout = DiagramLayout::parse(SAMPLE).unwrap();
        let mut model = Model::default();
        let mut table = Table::new("Sales");
        table.lineage_tag = Some("tag-orders".into());
        model.tables.push(table);
        let node = &layout.diagrams()[0].nodes()[0];
        assert_eq!(node.resolve(&model).map(|t| t.name.as_str()), Some("Sales"));
        assert!(layout.rename_table("orders", "Sales"));
        assert_eq!(layout.diagrams()[0].nodes()[0].table(), Some("Sales"));
        assert!(!layout.rename_table("Orders", "Sales"));
    }
}
