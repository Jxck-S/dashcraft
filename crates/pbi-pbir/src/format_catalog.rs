//! Visual formatting property catalog (M19 slice 1, the Format pane).
//!
//! One [`PropertyDescriptor`] per formatting property DashCraft can edit:
//! where it is stored (`visual.objects` or `visual.visualContainerObjects`,
//! object and property name), its value type, its built-in default, its
//! selector and which visual types it applies to. The catalog is the
//! single source of truth for the `report.visual.formatCatalog`,
//! `setProperty` and `resetProperty` registry commands and the app's Format
//! pane.
//!
//! [`PropertyDescriptor::status`] says whether the renderer honours the
//! property: `pbi-render`'s `format_catalog` tests render every descriptor
//! on the Acme Outfitters example and fail when an implemented descriptor
//! does not change the render, or a planned one does. The visual header
//! (`visualHeader`) is drawn by the app's canvas, not by static renders;
//! `pbi-ops` tests that the canvas page reports it.
//!
//! The descriptors are DashCraft's own, written by hand from the PBIR
//! formatting object names (clean-room rule): no generated or copied
//! capability schema. Those of DashCraft's own visual types
//! ([`DASHCRAFT_TYPES`]) keep the formatting property names of the visuals
//! they were ported from (ADR-0031).

use serde_json::Value;

use crate::objects::{
    double_literal, integer_literal, literal_of, literal_value, solid_color_literal, text_literal,
    theme_color_value,
};

/// Where a property is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// `visual.objects` (the visual's own formatting).
    Objects,
    /// `visual.visualContainerObjects` (title, background, border, …).
    Container,
}

impl Scope {
    /// The PBIR key (`objects` / `visualContainerObjects`).
    pub fn pbir_key(self) -> &'static str {
        match self {
            Scope::Objects => "objects",
            Scope::Container => "visualContainerObjects",
        }
    }
}

/// Format pane tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Visual,
    General,
}

impl Tab {
    pub fn as_str(self) -> &'static str {
        match self {
            Tab::Visual => "visual",
            Tab::General => "general",
        }
    }
}

/// Property family, for the behaviour tests and the docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Title,
    Subtitle,
    Background,
    Border,
    VisualHeader,
    Padding,
    Legend,
    Axes,
    Gridlines,
    DataLabels,
    Colors,
    CardText,
    TableGrid,
    TableHeaders,
    TableValues,
    Totals,
    /// The marks and arrangement of DashCraft's own visual types (bins,
    /// bands, boxes, trees, nodes, styles, orientation).
    Layout,
    /// Reference marks drawn over DashCraft's own visual types (trend
    /// lines, quadrants, thresholds, bands between measures).
    Analytics,
}

impl Family {
    pub fn as_str(self) -> &'static str {
        match self {
            Family::Title => "title",
            Family::Subtitle => "subtitle",
            Family::Background => "background",
            Family::Border => "border",
            Family::VisualHeader => "visualHeader",
            Family::Padding => "padding",
            Family::Legend => "legend",
            Family::Axes => "axes",
            Family::Gridlines => "gridlines",
            Family::DataLabels => "dataLabels",
            Family::Colors => "colors",
            Family::CardText => "cardText",
            Family::TableGrid => "tableGrid",
            Family::TableHeaders => "tableHeaders",
            Family::TableValues => "tableValues",
            Family::Totals => "totals",
            Family::Layout => "layout",
            Family::Analytics => "analytics",
        }
    }
}

/// Renderer support of a descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// The renderer draws it (checked by `pbi-render`'s tests), or the app's
    /// canvas for the visual header (checked by `pbi-ops`' tests).
    Implemented,
    /// Stored and round-tripped, but the renderer ignores it for now.
    Planned,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Implemented => "implemented",
            Status::Planned => "planned",
        }
    }
}

/// One choice of an enumeration property.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnumOption {
    pub value: EnumValue,
    pub label: &'static str,
}

/// The stored value of an [`EnumOption`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EnumValue {
    /// A text literal (`'Top'`).
    Text(&'static str),
    /// A number literal (`1000000D`, display units).
    Number(f64),
}

/// Value type of a property.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ValueKind {
    Bool,
    /// A double (`12D`) in `min..=max`.
    Number {
        min: f64,
        max: f64,
    },
    /// An integer (`2L`) in `min..=max`.
    Integer {
        min: f64,
        max: f64,
    },
    Text,
    /// `#RRGGBB` or a theme color (`ThemeDataColor`).
    Color,
    /// A font size in points (`12D`), 1 to 100.
    FontSize,
    /// A font family name (`'Segoe UI'`).
    FontFamily,
    Enum(&'static [EnumOption]),
}

impl ValueKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ValueKind::Bool => "bool",
            ValueKind::Number { .. } => "number",
            ValueKind::Integer { .. } => "integer",
            ValueKind::Text => "text",
            ValueKind::Color => "color",
            ValueKind::FontSize => "fontSize",
            ValueKind::FontFamily => "fontFamily",
            ValueKind::Enum(_) => "enum",
        }
    }
}

/// Built-in default (when neither the visual nor the theme sets it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DefaultValue {
    /// Depends on the visual type, the theme's text classes or the data.
    Auto,
    Bool(bool),
    Number(f64),
    Text(&'static str),
    /// `#RRGGBB`.
    Color(&'static str),
}

/// Which entries of the object a property is set on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelectorKind {
    /// The default entry (no selector).
    None,
    /// One entry per measure of the visual (`{"metadata": queryRef}`).
    PerMeasure,
}

impl SelectorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SelectorKind::None => "none",
            SelectorKind::PerMeasure => "perMeasure",
        }
    }
}

/// One formatting property.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropertyDescriptor {
    /// Section (formatting object) shown in the pane, e.g. `Title`.
    pub section: &'static str,
    pub object: &'static str,
    pub property: &'static str,
    pub label: &'static str,
    pub scope: Scope,
    pub tab: Tab,
    pub family: Family,
    pub kind: ValueKind,
    pub default: DefaultValue,
    pub selector: SelectorKind,
    /// Another property of the same object that must have this boolean
    /// value for this one to show (`show`, `showAxisTitle`, …).
    pub requires: Option<(&'static str, bool)>,
    pub status: Status,
    /// Visual types it applies to.
    pub visual_types: &'static [&'static str],
}

impl PropertyDescriptor {
    /// `object.property`.
    pub fn id(&self) -> String {
        format!("{}.{}", self.object, self.property)
    }

    pub fn applies_to(&self, visual_type: &str) -> bool {
        self.visual_types.contains(&visual_type)
    }

    const fn requires(mut self, property: &'static str, value: bool) -> Self {
        self.requires = Some((property, value));
        self
    }

    const fn per_measure(mut self) -> Self {
        self.selector = SelectorKind::PerMeasure;
        self
    }
}

// ---------------------------------------------------------------------------
// Visual type groups
// ---------------------------------------------------------------------------

/// Bar, column and line charts.
pub const CARTESIAN_TYPES: &[&str] = &[
    "clusteredBarChart",
    "clusteredColumnChart",
    "stackedBarChart",
    "stackedColumnChart",
    "hundredPercentStackedBarChart",
    "hundredPercentStackedColumnChart",
    "lineChart",
];
/// Pie and donut charts.
pub const PIE_TYPES: &[&str] = &["pieChart", "donutChart"];
/// Charts with a legend and data labels.
pub const CHART_TYPES: &[&str] = &[
    "clusteredBarChart",
    "clusteredColumnChart",
    "stackedBarChart",
    "stackedColumnChart",
    "hundredPercentStackedBarChart",
    "hundredPercentStackedColumnChart",
    "lineChart",
    "pieChart",
    "donutChart",
];
/// The classic card.
pub const CARD_TYPES: &[&str] = &["card"];
/// The new card.
pub const NEW_CARD_TYPES: &[&str] = &["cardVisual"];
/// Tables and matrices.
pub const GRID_TYPES: &[&str] = &["tableEx", "pivotTable"];
/// DashCraft's own visual types (drawn by DashCraft only; ADR-0031).
pub const DASHCRAFT_TYPES: &[&str] = &[
    "dashcraftSpec",
    "dashcraftHistogram",
    "dashcraftBulletChart",
    "dashcraftBoxPlot",
    "dashcraftDumbbellChart",
    "dashcraftOrgChart",
    "dashcraftVennDiagram",
    "dashcraftMarimekkoChart",
    "dashcraftCalendarHeatmap",
    "dashcraftSankeyDiagram",
    "dashcraftScatterChart",
    "dashcraftLineAreaChart",
    "dashcraftWaterfallChart",
    "dashcraftGaugeKpi",
];
/// Every visual type of this slice.
pub const ALL_TYPES: &[&str] = &[
    "clusteredBarChart",
    "clusteredColumnChart",
    "stackedBarChart",
    "stackedColumnChart",
    "hundredPercentStackedBarChart",
    "hundredPercentStackedColumnChart",
    "lineChart",
    "pieChart",
    "donutChart",
    "card",
    "cardVisual",
    "tableEx",
    "pivotTable",
    "dashcraftSpec",
    "dashcraftHistogram",
    "dashcraftBulletChart",
    "dashcraftBoxPlot",
    "dashcraftDumbbellChart",
    "dashcraftOrgChart",
    "dashcraftVennDiagram",
    "dashcraftMarimekkoChart",
    "dashcraftCalendarHeatmap",
    "dashcraftSankeyDiagram",
    "dashcraftScatterChart",
    "dashcraftLineAreaChart",
    "dashcraftWaterfallChart",
    "dashcraftGaugeKpi",
];

/// Font families the renderer draws with a bundled font that matches them
/// (Selawik for Segoe UI, Carlito for Calibri). Other families are kept in
/// the file and rendered with a substitute.
pub const BUNDLED_FONT_FAMILIES: &[&str] = &[
    "Segoe UI",
    "Segoe UI Light",
    "Segoe UI Semilight",
    "Segoe UI Semibold",
    "Segoe UI Bold",
    "Calibri",
    "Calibri Light",
];

const ALIGNMENTS: &[EnumOption] = &[
    EnumOption {
        value: EnumValue::Text("left"),
        label: "Left",
    },
    EnumOption {
        value: EnumValue::Text("center"),
        label: "Center",
    },
    EnumOption {
        value: EnumValue::Text("right"),
        label: "Right",
    },
];

const LEGEND_POSITIONS: &[EnumOption] = &[
    EnumOption {
        value: EnumValue::Text("Top"),
        label: "Top left",
    },
    EnumOption {
        value: EnumValue::Text("TopCenter"),
        label: "Top center",
    },
    EnumOption {
        value: EnumValue::Text("Bottom"),
        label: "Bottom left",
    },
    EnumOption {
        value: EnumValue::Text("BottomCenter"),
        label: "Bottom center",
    },
    EnumOption {
        value: EnumValue::Text("Left"),
        label: "Left top",
    },
    EnumOption {
        value: EnumValue::Text("LeftCenter"),
        label: "Left center",
    },
    EnumOption {
        value: EnumValue::Text("Right"),
        label: "Right top",
    },
    EnumOption {
        value: EnumValue::Text("RightCenter"),
        label: "Right center",
    },
];

const DISPLAY_UNITS: &[EnumOption] = &[
    EnumOption {
        value: EnumValue::Number(0.0),
        label: "Auto",
    },
    EnumOption {
        value: EnumValue::Number(1.0),
        label: "None",
    },
    EnumOption {
        value: EnumValue::Number(1_000.0),
        label: "Thousands",
    },
    EnumOption {
        value: EnumValue::Number(1_000_000.0),
        label: "Millions",
    },
    EnumOption {
        value: EnumValue::Number(1_000_000_000.0),
        label: "Billions",
    },
    EnumOption {
        value: EnumValue::Number(1_000_000_000_000.0),
        label: "Trillions",
    },
];

const LINE_STYLES: &[EnumOption] = &[
    EnumOption {
        value: EnumValue::Text("dotted"),
        label: "Dotted",
    },
    EnumOption {
        value: EnumValue::Text("dashed"),
        label: "Dashed",
    },
    EnumOption {
        value: EnumValue::Text("solid"),
        label: "Solid",
    },
];

const PERCENT: ValueKind = ValueKind::Number {
    min: 0.0,
    max: 100.0,
};
const PIXELS: ValueKind = ValueKind::Number {
    min: 0.0,
    max: 100.0,
};
const LINE_WIDTH: ValueKind = ValueKind::Number {
    min: 0.0,
    max: 20.0,
};
const PRECISION: ValueKind = ValueKind::Integer {
    min: 0.0,
    max: 10.0,
};
const AXIS_RANGE: ValueKind = ValueKind::Number {
    min: -1.0e15,
    max: 1.0e15,
};

/// A descriptor with the common defaults (visual tab, `objects`, default
/// selector, implemented).
#[allow(clippy::too_many_arguments)]
const fn d(
    section: &'static str,
    object: &'static str,
    property: &'static str,
    label: &'static str,
    family: Family,
    kind: ValueKind,
    default: DefaultValue,
    visual_types: &'static [&'static str],
) -> PropertyDescriptor {
    PropertyDescriptor {
        section,
        object,
        property,
        label,
        scope: Scope::Objects,
        tab: Tab::Visual,
        family,
        kind,
        default,
        selector: SelectorKind::None,
        requires: None,
        status: Status::Implemented,
        visual_types,
    }
}

/// A General-tab descriptor (`visualContainerObjects`, every type).
const fn g(
    section: &'static str,
    object: &'static str,
    property: &'static str,
    label: &'static str,
    family: Family,
    kind: ValueKind,
    default: DefaultValue,
) -> PropertyDescriptor {
    let mut p = d(
        section, object, property, label, family, kind, default, ALL_TYPES,
    );
    p.scope = Scope::Container;
    p.tab = Tab::General;
    p
}

use DefaultValue::{Auto, Bool as B, Color as C, Number as N, Text as T};
use Family as F;
use ValueKind as K;

const fn legend(types: &'static [&'static str]) -> [PropertyDescriptor; 7] {
    [
        d(
            "Legend",
            "legend",
            "show",
            "Show",
            F::Legend,
            K::Bool,
            B(true),
            types,
        ),
        d(
            "Legend",
            "legend",
            "position",
            "Position",
            F::Legend,
            K::Enum(LEGEND_POSITIONS),
            T("Top"),
            types,
        )
        .requires("show", true),
        d(
            "Legend",
            "legend",
            "fontFamily",
            "Font",
            F::Legend,
            K::FontFamily,
            Auto,
            types,
        )
        .requires("show", true),
        d(
            "Legend",
            "legend",
            "fontSize",
            "Font size",
            F::Legend,
            K::FontSize,
            Auto,
            types,
        )
        .requires("show", true),
        d(
            "Legend",
            "legend",
            "labelColor",
            "Color",
            F::Legend,
            K::Color,
            Auto,
            types,
        )
        .requires("show", true),
        d(
            "Legend",
            "legend",
            "showTitle",
            "Title",
            F::Legend,
            K::Bool,
            B(true),
            types,
        )
        .requires("show", true),
        d(
            "Legend",
            "legend",
            "titleText",
            "Title text",
            F::Legend,
            K::Text,
            Auto,
            types,
        )
        .requires("showTitle", true),
    ]
}

const fn labels(types: &'static [&'static str], shown: bool) -> [PropertyDescriptor; 6] {
    [
        d(
            "Data labels",
            "labels",
            "show",
            "Show",
            F::DataLabels,
            K::Bool,
            B(shown),
            types,
        ),
        d(
            "Data labels",
            "labels",
            "color",
            "Color",
            F::DataLabels,
            K::Color,
            Auto,
            types,
        )
        .requires("show", true),
        d(
            "Data labels",
            "labels",
            "fontFamily",
            "Font",
            F::DataLabels,
            K::FontFamily,
            Auto,
            types,
        )
        .requires("show", true),
        d(
            "Data labels",
            "labels",
            "fontSize",
            "Font size",
            F::DataLabels,
            K::FontSize,
            Auto,
            types,
        )
        .requires("show", true),
        d(
            "Data labels",
            "labels",
            "labelDisplayUnits",
            "Display units",
            F::DataLabels,
            K::Enum(DISPLAY_UNITS),
            N(0.0),
            types,
        )
        .requires("show", true),
        d(
            "Data labels",
            "labels",
            "labelPrecision",
            "Value decimal places",
            F::DataLabels,
            PRECISION,
            Auto,
            types,
        )
        .requires("show", true),
    ]
}

const fn axis(section: &'static str, object: &'static str) -> [PropertyDescriptor; 8] {
    let t = CARTESIAN_TYPES;
    [
        d(
            section,
            object,
            "show",
            "Show",
            F::Axes,
            K::Bool,
            B(true),
            t,
        ),
        d(
            section,
            object,
            "labelColor",
            "Color",
            F::Axes,
            K::Color,
            Auto,
            t,
        )
        .requires("show", true),
        d(
            section,
            object,
            "fontFamily",
            "Font",
            F::Axes,
            K::FontFamily,
            Auto,
            t,
        )
        .requires("show", true),
        d(
            section,
            object,
            "fontSize",
            "Font size",
            F::Axes,
            K::FontSize,
            Auto,
            t,
        )
        .requires("show", true),
        d(
            section,
            object,
            "showAxisTitle",
            "Title",
            F::Axes,
            K::Bool,
            B(true),
            t,
        )
        .requires("show", true),
        d(
            section,
            object,
            "titleText",
            "Title text",
            F::Axes,
            K::Text,
            Auto,
            t,
        )
        .requires("showAxisTitle", true),
        d(
            section,
            object,
            "titleColor",
            "Title color",
            F::Axes,
            K::Color,
            Auto,
            t,
        )
        .requires("showAxisTitle", true),
        d(
            section,
            object,
            "titleFontSize",
            "Title font size",
            F::Axes,
            K::FontSize,
            Auto,
            t,
        )
        .requires("showAxisTitle", true),
    ]
}

const LEGEND_CHARTS: [PropertyDescriptor; 7] = legend(CHART_TYPES);
const LABELS_CARTESIAN: [PropertyDescriptor; 6] = labels(CARTESIAN_TYPES, false);
const LABELS_PIE: [PropertyDescriptor; 6] = labels(PIE_TYPES, true);
const CATEGORY_AXIS: [PropertyDescriptor; 8] = axis("X-axis", "categoryAxis");
const VALUE_AXIS: [PropertyDescriptor; 8] = axis("Y-axis", "valueAxis");

const GENERAL: [PropertyDescriptor; 25] = [
    g("Title", "title", "show", "Show", F::Title, K::Bool, Auto),
    g("Title", "title", "text", "Text", F::Title, K::Text, Auto).requires("show", true),
    g(
        "Title",
        "title",
        "fontFamily",
        "Font",
        F::Title,
        K::FontFamily,
        Auto,
    )
    .requires("show", true),
    g(
        "Title",
        "title",
        "fontSize",
        "Font size",
        F::Title,
        K::FontSize,
        Auto,
    )
    .requires("show", true),
    g(
        "Title",
        "title",
        "bold",
        "Bold",
        F::Title,
        K::Bool,
        B(false),
    )
    .requires("show", true),
    g(
        "Title",
        "title",
        "fontColor",
        "Text color",
        F::Title,
        K::Color,
        Auto,
    )
    .requires("show", true),
    g(
        "Title",
        "title",
        "background",
        "Background color",
        F::Title,
        K::Color,
        Auto,
    )
    .requires("show", true),
    g(
        "Title",
        "title",
        "alignment",
        "Horizontal alignment",
        F::Title,
        K::Enum(ALIGNMENTS),
        T("left"),
    )
    .requires("show", true),
    g(
        "Title",
        "title",
        "titleWrap",
        "Text wrap",
        F::Title,
        K::Bool,
        B(false),
    )
    .requires("show", true),
    g(
        "Subtitle",
        "subTitle",
        "show",
        "Show",
        F::Subtitle,
        K::Bool,
        B(false),
    ),
    g(
        "Subtitle",
        "subTitle",
        "text",
        "Text",
        F::Subtitle,
        K::Text,
        Auto,
    )
    .requires("show", true),
    g(
        "Background",
        "background",
        "show",
        "Show",
        F::Background,
        K::Bool,
        Auto,
    ),
    g(
        "Background",
        "background",
        "color",
        "Color",
        F::Background,
        K::Color,
        Auto,
    )
    .requires("show", true),
    g(
        "Background",
        "background",
        "transparency",
        "Transparency (%)",
        F::Background,
        PERCENT,
        N(0.0),
    )
    .requires("show", true),
    g(
        "Border",
        "border",
        "show",
        "Show",
        F::Border,
        K::Bool,
        B(false),
    ),
    g(
        "Border",
        "border",
        "color",
        "Color",
        F::Border,
        K::Color,
        C("#000000"),
    )
    .requires("show", true),
    g(
        "Border",
        "border",
        "width",
        "Width",
        F::Border,
        LINE_WIDTH,
        N(1.0),
    )
    .requires("show", true),
    g(
        "Border",
        "border",
        "radius",
        "Rounded corners",
        F::Border,
        PIXELS,
        N(0.0),
    ),
    g(
        "Visual header",
        "visualHeader",
        "show",
        "Show",
        F::VisualHeader,
        K::Bool,
        Auto,
    ),
    g(
        "Visual header",
        "visualHeader",
        "background",
        "Background",
        F::VisualHeader,
        K::Color,
        Auto,
    )
    .requires("show", true),
    g(
        "Visual header",
        "visualHeader",
        "foreground",
        "Icon color",
        F::VisualHeader,
        K::Color,
        Auto,
    )
    .requires("show", true),
    g(
        "Padding",
        "padding",
        "top",
        "Top",
        F::Padding,
        PIXELS,
        N(5.0),
    ),
    g(
        "Padding",
        "padding",
        "right",
        "Right",
        F::Padding,
        PIXELS,
        N(5.0),
    ),
    g(
        "Padding",
        "padding",
        "bottom",
        "Bottom",
        F::Padding,
        PIXELS,
        N(5.0),
    ),
    g(
        "Padding",
        "padding",
        "left",
        "Left",
        F::Padding,
        PIXELS,
        N(5.0),
    ),
];

const CARTESIAN: [PropertyDescriptor; 8] = [
    d(
        "Y-axis",
        "valueAxis",
        "start",
        "Range minimum",
        F::Axes,
        AXIS_RANGE,
        Auto,
        CARTESIAN_TYPES,
    ),
    d(
        "Y-axis",
        "valueAxis",
        "end",
        "Range maximum",
        F::Axes,
        AXIS_RANGE,
        Auto,
        CARTESIAN_TYPES,
    ),
    d(
        "Gridlines",
        "valueAxis",
        "gridlineShow",
        "Horizontal gridlines",
        F::Gridlines,
        K::Bool,
        B(true),
        CARTESIAN_TYPES,
    ),
    d(
        "Gridlines",
        "valueAxis",
        "gridlineColor",
        "Color",
        F::Gridlines,
        K::Color,
        C("#C8C6C4"),
        CARTESIAN_TYPES,
    )
    .requires("gridlineShow", true),
    d(
        "Gridlines",
        "valueAxis",
        "gridlineThickness",
        "Width",
        F::Gridlines,
        LINE_WIDTH,
        N(1.0),
        CARTESIAN_TYPES,
    )
    .requires("gridlineShow", true),
    d(
        "Gridlines",
        "valueAxis",
        "gridlineStyle",
        "Line style",
        F::Gridlines,
        K::Enum(LINE_STYLES),
        T("dotted"),
        CARTESIAN_TYPES,
    )
    .requires("gridlineShow", true),
    d(
        "Colors",
        "dataPoint",
        "defaultColor",
        "Default color",
        F::Colors,
        K::Color,
        Auto,
        CARTESIAN_TYPES,
    ),
    d(
        "Colors",
        "dataPoint",
        "fill",
        "Series color",
        F::Colors,
        K::Color,
        Auto,
        CARTESIAN_TYPES,
    )
    .per_measure(),
];

const CARDS: [PropertyDescriptor; 16] = [
    d(
        "Callout value",
        "labels",
        "fontFamily",
        "Font",
        F::CardText,
        K::FontFamily,
        Auto,
        CARD_TYPES,
    ),
    d(
        "Callout value",
        "labels",
        "fontSize",
        "Font size",
        F::CardText,
        K::FontSize,
        Auto,
        CARD_TYPES,
    ),
    d(
        "Callout value",
        "labels",
        "color",
        "Color",
        F::CardText,
        K::Color,
        Auto,
        CARD_TYPES,
    ),
    d(
        "Callout value",
        "labels",
        "labelDisplayUnits",
        "Display units",
        F::CardText,
        K::Enum(DISPLAY_UNITS),
        N(0.0),
        CARD_TYPES,
    ),
    d(
        "Category label",
        "categoryLabels",
        "show",
        "Show",
        F::CardText,
        K::Bool,
        B(true),
        CARD_TYPES,
    ),
    d(
        "Category label",
        "categoryLabels",
        "fontFamily",
        "Font",
        F::CardText,
        K::FontFamily,
        Auto,
        CARD_TYPES,
    )
    .requires("show", true),
    d(
        "Category label",
        "categoryLabels",
        "fontSize",
        "Font size",
        F::CardText,
        K::FontSize,
        Auto,
        CARD_TYPES,
    )
    .requires("show", true),
    d(
        "Category label",
        "categoryLabels",
        "color",
        "Color",
        F::CardText,
        K::Color,
        Auto,
        CARD_TYPES,
    )
    .requires("show", true),
    d(
        "Callout value",
        "value",
        "fontFamily",
        "Font",
        F::CardText,
        K::FontFamily,
        Auto,
        NEW_CARD_TYPES,
    ),
    d(
        "Callout value",
        "value",
        "fontSize",
        "Font size",
        F::CardText,
        K::FontSize,
        Auto,
        NEW_CARD_TYPES,
    ),
    d(
        "Callout value",
        "value",
        "fontColor",
        "Color",
        F::CardText,
        K::Color,
        Auto,
        NEW_CARD_TYPES,
    ),
    d(
        "Callout value",
        "value",
        "labelDisplayUnits",
        "Display units",
        F::CardText,
        K::Enum(DISPLAY_UNITS),
        N(0.0),
        NEW_CARD_TYPES,
    ),
    d(
        "Label",
        "label",
        "show",
        "Show",
        F::CardText,
        K::Bool,
        B(true),
        NEW_CARD_TYPES,
    ),
    d(
        "Label",
        "label",
        "fontFamily",
        "Font",
        F::CardText,
        K::FontFamily,
        Auto,
        NEW_CARD_TYPES,
    )
    .requires("show", true),
    d(
        "Label",
        "label",
        "fontSize",
        "Font size",
        F::CardText,
        K::FontSize,
        Auto,
        NEW_CARD_TYPES,
    )
    .requires("show", true),
    d(
        "Label",
        "label",
        "fontColor",
        "Color",
        F::CardText,
        K::Color,
        Auto,
        NEW_CARD_TYPES,
    )
    .requires("show", true),
];

const GRIDS: [PropertyDescriptor; 17] = [
    d(
        "Grid",
        "grid",
        "gridHorizontal",
        "Horizontal gridlines",
        F::TableGrid,
        K::Bool,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Grid",
        "grid",
        "gridHorizontalColor",
        "Horizontal gridline color",
        F::TableGrid,
        K::Color,
        Auto,
        GRID_TYPES,
    )
    .requires("gridHorizontal", true),
    d(
        "Grid",
        "grid",
        "gridVertical",
        "Vertical gridlines",
        F::TableGrid,
        K::Bool,
        B(false),
        GRID_TYPES,
    ),
    d(
        "Grid",
        "grid",
        "gridVerticalColor",
        "Vertical gridline color",
        F::TableGrid,
        K::Color,
        Auto,
        GRID_TYPES,
    )
    .requires("gridVertical", true),
    d(
        "Grid",
        "grid",
        "rowPadding",
        "Row padding",
        F::TableGrid,
        PIXELS,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Grid",
        "grid",
        "textSize",
        "Text size",
        F::TableGrid,
        K::FontSize,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Column headers",
        "columnHeaders",
        "fontFamily",
        "Font",
        F::TableHeaders,
        K::FontFamily,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Column headers",
        "columnHeaders",
        "fontSize",
        "Font size",
        F::TableHeaders,
        K::FontSize,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Column headers",
        "columnHeaders",
        "fontColor",
        "Text color",
        F::TableHeaders,
        K::Color,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Column headers",
        "columnHeaders",
        "backColor",
        "Background color",
        F::TableHeaders,
        K::Color,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Values",
        "values",
        "fontFamily",
        "Font",
        F::TableValues,
        K::FontFamily,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Values",
        "values",
        "fontSize",
        "Font size",
        F::TableValues,
        K::FontSize,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Values",
        "values",
        "fontColorPrimary",
        "Text color",
        F::TableValues,
        K::Color,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Values",
        "values",
        "backColorPrimary",
        "Background color",
        F::TableValues,
        K::Color,
        Auto,
        GRID_TYPES,
    ),
    d(
        "Totals",
        "total",
        "totals",
        "Show",
        F::Totals,
        K::Bool,
        B(true),
        &["tableEx"],
    ),
    d(
        "Subtotals",
        "subTotals",
        "rowSubtotals",
        "Row subtotals",
        F::Totals,
        K::Bool,
        B(true),
        &["pivotTable"],
    ),
    d(
        "Subtotals",
        "subTotals",
        "columnSubtotals",
        "Column subtotals",
        F::Totals,
        K::Bool,
        B(true),
        &["pivotTable"],
    ),
];

// ---------------------------------------------------------------------------
// DashCraft's own visual types
// ---------------------------------------------------------------------------

const fn opt(value: &'static str, label: &'static str) -> EnumOption {
    EnumOption {
        value: EnumValue::Text(value),
        label,
    }
}

const fn num(min: f64, max: f64) -> ValueKind {
    ValueKind::Number { min, max }
}

const fn int(min: f64, max: f64) -> ValueKind {
    ValueKind::Integer { min, max }
}

const SANKEY_COLOR_BY: &[EnumOption] = &[
    opt("source", "Source"),
    opt("destination", "Destination"),
    opt("fixed", "Fixed color"),
];
const ORIENTATIONS: &[EnumOption] = &[opt("vertical", "Vertical"), opt("horizontal", "Horizontal")];
const WATERFALL_COLOR_BY: &[EnumOption] = &[
    opt("sign", "Increase and decrease"),
    opt("category", "Category"),
];
const WATERFALL_LABELS: &[EnumOption] = &[
    opt("value", "Value"),
    opt("percent", "Percent of the first bar"),
    opt("both", "Value and percent"),
];
const GAUGE_STYLES: &[EnumOption] = &[
    opt("arc", "Arc"),
    opt("bullet", "Bullet"),
    opt("kpi", "KPI"),
];
const GAUGE_COMPARE: &[EnumOption] = &[opt("target", "Target"), opt("previous", "Previous value")];
const QUADRANT_AT: &[EnumOption] = &[opt("average", "Averages"), opt("value", "Fixed values")];
const LINE_AXIS_TYPES: &[EnumOption] = &[opt("auto", "Automatic"), opt("category", "Categorical")];
const LINE_LABELS: &[EnumOption] = &[
    opt("last", "Last point"),
    opt("minmax", "Lowest and highest"),
    opt("all", "Every point"),
    opt("none", "None"),
];
const THRESHOLD_SIDES: &[EnumOption] = &[opt("above", "Shade above"), opt("below", "Shade below")];

/// Descriptor lists of DashCraft's own visual types, one per line:
/// `section, object, property, label, family, kind, default` and an
/// optional `if property = bool` requirement (implemented, in `objects`, on
/// the Visual tab).
macro_rules! own {
    ($types:expr; $($section:literal, $object:literal, $property:literal, $label:literal, $family:ident, $kind:expr, $default:expr $(, if $req:literal = $val:literal)?;)*) => {
        &[$(own!(@one $types, $section, $object, $property, $label, $family, $kind, $default $(, $req, $val)?)),*]
    };
    (@one $types:expr, $section:literal, $object:literal, $property:literal, $label:literal, $family:ident, $kind:expr, $default:expr) => {
        d($section, $object, $property, $label, F::$family, $kind, $default, $types)
    };
    (@one $types:expr, $section:literal, $object:literal, $property:literal, $label:literal, $family:ident, $kind:expr, $default:expr, $req:literal, $val:literal) => {
        d($section, $object, $property, $label, F::$family, $kind, $default, $types).requires($req, $val)
    };
}

const DC_LEGEND: [PropertyDescriptor; 7] = legend(&[
    "dashcraftSpec",
    "dashcraftDumbbellChart",
    "dashcraftVennDiagram",
    "dashcraftMarimekkoChart",
    "dashcraftScatterChart",
    "dashcraftLineAreaChart",
]);

const DC_SPEC: &[PropertyDescriptor] = own! { &["dashcraftSpec"];
    "Spec", "spec", "json", "Spec (JSON)", Layout, K::Text, Auto;
};

const DC_HISTOGRAM: &[PropertyDescriptor] = own! { &["dashcraftHistogram"];
    "Bins", "bins", "count", "Number of bins", Layout, int(1.0, 200.0), N(10.0);
    "Bins", "bins", "size", "Bin size (0: from the number of bins)", Layout, num(0.0, 1.0e15), N(0.0);
    "Bins", "bins", "cumulative", "Cumulative", Layout, K::Bool, B(false);
    "Bins", "bins", "density", "Density", Layout, K::Bool, B(false);
    "Bins", "bins", "curve", "Density curve", Analytics, K::Bool, B(false);
    "Colors", "colors", "fill", "Bars", Colors, K::Color, Auto;
    "Colors", "colors", "curve", "Curve", Colors, K::Color, Auto;
    "Axes", "axis", "title", "Titles", Axes, K::Bool, B(false);
    "Axes", "axis", "start", "Start", Axes, AXIS_RANGE, Auto;
    "Axes", "axis", "end", "End", Axes, AXIS_RANGE, Auto;
    "Gridlines", "axis", "gridlines", "Show", Gridlines, K::Bool, B(true);
    "Gridlines", "colors", "grid", "Color", Gridlines, K::Color, Auto;
    "Data labels", "labels", "show", "Show", DataLabels, K::Bool, B(false);
};

const DC_BULLET: &[PropertyDescriptor] = own! { &["dashcraftBulletChart"];
    "Layout", "style", "vertical", "Vertical", Layout, K::Bool, B(false);
    "Bar", "bar", "thickness", "Thickness (% of the row)", Layout, num(5.0, 100.0), Auto;
    "Bar", "colors", "value", "Color", Colors, K::Color, Auto;
    "Target", "target", "length", "Length (% of the row)", Layout, num(10.0, 100.0), N(70.0);
    "Target", "target", "width", "Width", Layout, num(1.0, 12.0), N(2.0);
    "Target", "colors", "target", "Color", Colors, K::Color, Auto;
    "Bands", "bands", "first", "First band (% of the target)", Layout, num(0.0, 1000.0), N(60.0);
    "Bands", "bands", "second", "Second band (% of the target)", Layout, num(0.0, 1000.0), N(80.0);
    "Bands", "bands", "third", "Third band (% of the target)", Layout, num(0.0, 1000.0), N(100.0);
    "Bands", "bands", "color", "Color", Colors, K::Color, Auto;
    "Bands", "bands", "opacity", "Opacity", Colors, PERCENT, N(30.0);
    "Data labels", "labels", "show", "Show", DataLabels, K::Bool, B(false);
};

const DC_BOX: &[PropertyDescriptor] = own! { &["dashcraftBoxPlot"];
    "Box", "box", "horizontal", "Horizontal", Layout, K::Bool, B(false);
    "Box", "box", "violin", "Violin", Layout, K::Bool, B(false);
    "Box", "box", "notch", "Notch", Layout, K::Bool, B(false);
    "Box", "box", "mean", "Mean", Layout, K::Bool, B(true);
    "Box", "box", "outliers", "Outliers", Layout, K::Bool, B(true);
    "Colors", "colors", "fill", "Box", Colors, K::Color, Auto;
    "Colors", "colors", "median", "Median", Colors, K::Color, Auto;
    "Colors", "colors", "mean", "Mean", Colors, K::Color, Auto;
    "Colors", "colors", "outliers", "Outliers", Colors, K::Color, Auto;
    "Axes", "axis", "title", "Titles", Axes, K::Bool, B(false);
    "Axes", "axis", "start", "Start", Axes, AXIS_RANGE, Auto;
    "Axes", "axis", "end", "End", Axes, AXIS_RANGE, Auto;
    "Gridlines", "axis", "gridlines", "Show", Gridlines, K::Bool, B(true);
    "Gridlines", "colors", "grid", "Color", Gridlines, K::Color, Auto;
};

const DC_DUMBBELL: &[PropertyDescriptor] = own! { &["dashcraftDumbbellChart"];
    "Layout", "style", "slope", "Slope chart", Layout, K::Bool, B(false);
    "Colors", "colors", "start", "Start", Colors, K::Color, Auto;
    "Colors", "colors", "end", "End", Colors, K::Color, Auto;
    "Colors", "colors", "line", "Connector", Colors, K::Color, Auto;
    "Axes", "axis", "start", "Start", Axes, AXIS_RANGE, Auto;
    "Axes", "axis", "end", "End", Axes, AXIS_RANGE, Auto;
    "Gridlines", "axis", "gridlines", "Show", Gridlines, K::Bool, B(true);
    "Gridlines", "colors", "grid", "Color", Gridlines, K::Color, Auto;
    "Data labels", "labels", "show", "Show", DataLabels, K::Bool, B(true);
};

const DC_ORG: &[PropertyDescriptor] = own! { &["dashcraftOrgChart"];
    "Tree", "tree", "levels", "Levels shown (0: all)", Layout, int(0.0, 20.0), N(0.0);
    "Tree", "tree", "compact", "Compact", Layout, K::Bool, B(true);
    "Tree", "tree", "leftToRight", "Left to right", Layout, K::Bool, B(false);
    "Nodes", "nodes", "fill", "Fill", Colors, K::Color, Auto;
    "Nodes", "nodes", "fontColor", "Text color", Colors, K::Color, Auto;
    "Nodes", "nodes", "fontSize", "Text size", Layout, num(6.0, 24.0), N(10.0);
    "Nodes", "nodes", "showValues", "Values", DataLabels, K::Bool, B(true);
    "Links", "links", "color", "Color", Colors, K::Color, Auto;
    "Links", "links", "width", "Width", Layout, num(0.5, 10.0), N(1.0);
};

const DC_VENN: &[PropertyDescriptor] = own! { &["dashcraftVennDiagram"];
    "Layout", "layout", "proportional", "Proportional (two sets)", Layout, K::Bool, B(false);
    "Colors", "colors", "set1", "Set 1", Colors, K::Color, Auto;
    "Colors", "colors", "set2", "Set 2", Colors, K::Color, Auto;
    "Colors", "colors", "set3", "Set 3", Colors, K::Color, Auto;
    "Colors", "colors", "set4", "Set 4", Colors, K::Color, Auto;
    "Data labels", "labels", "show", "Show", DataLabels, K::Bool, B(true);
    "Data labels", "labels", "fontSize", "Text size", DataLabels, num(8.0, 24.0), N(12.0), if "show" = true;
};

const DC_MEKKO: &[PropertyDescriptor] = own! { &["dashcraftMarimekkoChart"];
    "Columns", "columns", "sort", "Widest first", Layout, K::Bool, B(false);
    "Columns", "columns", "widthAxis", "Width shares", Layout, K::Bool, B(false);
    "Colors", "colors", "default", "Every series", Colors, K::Color, Auto;
    "Colors", "colors", "series1", "Series 1", Colors, K::Color, Auto;
    "Colors", "colors", "series2", "Series 2", Colors, K::Color, Auto;
    "Colors", "colors", "series3", "Series 3", Colors, K::Color, Auto;
    "Colors", "colors", "series4", "Series 4", Colors, K::Color, Auto;
    "Colors", "colors", "series5", "Series 5", Colors, K::Color, Auto;
    "Colors", "colors", "series6", "Series 6", Colors, K::Color, Auto;
    "Gridlines", "valueAxis", "gridlines", "Show", Gridlines, K::Bool, B(true);
    "Gridlines", "valueAxis", "grid", "Color", Gridlines, K::Color, Auto, if "gridlines" = true;
    "Data labels", "labels", "show", "Show", DataLabels, K::Bool, B(true);
    "Data labels", "labels", "fontSize", "Text size", DataLabels, num(8.0, 20.0), N(9.0), if "show" = true;
};

const DC_CALENDAR: &[PropertyDescriptor] = own! { &["dashcraftCalendarHeatmap"];
    "Range", "range", "fiscalStart", "First month of the year", Layout, int(1.0, 12.0), N(1.0);
    "Range", "range", "sundayFirst", "Weeks start on Sunday", Layout, K::Bool, B(false);
    "Range", "range", "weeksOnly", "Weeks with data only", Layout, K::Bool, B(false);
    "Range", "range", "monthsOnly", "Months with data only", Layout, K::Bool, B(false);
    "Colors", "colors", "low", "Lowest", Colors, K::Color, Auto;
    "Colors", "colors", "high", "Highest", Colors, K::Color, Auto;
    "Colors", "colors", "empty", "No data", Colors, K::Color, Auto;
    "Legend", "legend", "show", "Show", Legend, K::Bool, B(true);
};

const DC_SANKEY: &[PropertyDescriptor] = own! { &["dashcraftSankeyDiagram"];
    "Nodes", "nodes", "width", "Width", Layout, num(2.0, 60.0), N(12.0);
    "Nodes", "nodes", "padding", "Spacing", Layout, num(0.0, 60.0), N(10.0);
    "Links", "links", "colorBy", "Color by", Colors, K::Enum(SANKEY_COLOR_BY), T("source");
    "Links", "links", "fill", "Fixed color", Colors, K::Color, Auto;
    "Links", "links", "opacity", "Opacity", Colors, num(5.0, 100.0), N(40.0);
    "Data labels", "labels", "show", "Show", DataLabels, K::Bool, B(true);
    "Data labels", "labels", "fontSize", "Text size", DataLabels, num(8.0, 20.0), N(11.0), if "show" = true;
    "Data labels", "labels", "color", "Color", DataLabels, K::Color, Auto, if "show" = true;
};

const DC_SCATTER: &[PropertyDescriptor] = own! { &["dashcraftScatterChart"];
    "Markers", "markers", "size", "Size", Layout, num(2.0, 20.0), N(5.0);
    "Markers", "markers", "border", "Border", Layout, K::Bool, B(true);
    "Markers", "markers", "color", "Color", Colors, K::Color, Auto;
    "Markers", "markers", "opacity", "Opacity", Colors, num(10.0, 100.0), N(70.0);
    "X axis", "categoryAxis", "title", "Title", Axes, K::Bool, B(true);
    "X axis", "categoryAxis", "start", "Start", Axes, AXIS_RANGE, Auto;
    "X axis", "categoryAxis", "end", "End", Axes, AXIS_RANGE, Auto;
    "Y axis", "valueAxis", "title", "Title", Axes, K::Bool, B(true);
    "Y axis", "valueAxis", "start", "Start", Axes, AXIS_RANGE, Auto;
    "Y axis", "valueAxis", "end", "End", Axes, AXIS_RANGE, Auto;
    "Gridlines", "categoryAxis", "gridlines", "Vertical", Gridlines, K::Bool, B(true);
    "Gridlines", "categoryAxis", "grid", "Vertical color", Gridlines, K::Color, Auto, if "gridlines" = true;
    "Gridlines", "valueAxis", "gridlines", "Horizontal", Gridlines, K::Bool, B(true);
    "Gridlines", "valueAxis", "grid", "Horizontal color", Gridlines, K::Color, Auto, if "gridlines" = true;
    "Data labels", "labels", "show", "Show", DataLabels, K::Bool, B(false);
    "Data labels", "labels", "count", "Most labels", DataLabels, int(1.0, 50.0), N(5.0), if "show" = true;
    "Data labels", "labels", "fontSize", "Text size", DataLabels, num(6.0, 20.0), N(9.0), if "show" = true;
    "Data labels", "labels", "color", "Color", DataLabels, K::Color, Auto, if "show" = true;
    "Trend line", "trend", "show", "Show", Analytics, K::Bool, B(false);
    "Trend line", "trend", "color", "Color", Analytics, K::Color, Auto, if "show" = true;
    "Quadrants", "quadrants", "show", "Show", Analytics, K::Bool, B(false);
    "Quadrants", "quadrants", "at", "Split at", Analytics, K::Enum(QUADRANT_AT), T("average"), if "show" = true;
    "Quadrants", "quadrants", "x", "X value", Analytics, AXIS_RANGE, Auto, if "show" = true;
    "Quadrants", "quadrants", "y", "Y value", Analytics, AXIS_RANGE, Auto, if "show" = true;
    "Quadrants", "quadrants", "lineColor", "Line color", Analytics, K::Color, Auto, if "show" = true;
    "Quadrants", "quadrants", "topRight", "Top right name", Analytics, K::Text, Auto, if "show" = true;
    "Quadrants", "quadrants", "topLeft", "Top left name", Analytics, K::Text, Auto, if "show" = true;
    "Quadrants", "quadrants", "bottomLeft", "Bottom left name", Analytics, K::Text, Auto, if "show" = true;
    "Quadrants", "quadrants", "bottomRight", "Bottom right name", Analytics, K::Text, Auto, if "show" = true;
};

const DC_LINE_AREA: &[PropertyDescriptor] = own! { &["dashcraftLineAreaChart"];
    "X axis", "axes", "type", "Type", Axes, K::Enum(LINE_AXIS_TYPES), T("auto");
    "Y axis", "axes", "zero", "Start at zero", Axes, K::Bool, Auto;
    "Y axis", "valueAxis", "start", "Start", Axes, AXIS_RANGE, Auto;
    "Y axis", "valueAxis", "end", "End", Axes, AXIS_RANGE, Auto;
    "Gridlines", "valueAxis", "gridlines", "Show", Gridlines, K::Bool, B(true);
    "Gridlines", "valueAxis", "grid", "Color", Gridlines, K::Color, Auto, if "gridlines" = true;
    "Lines", "lines", "width", "Width", Layout, num(0.5, 8.0), N(2.0);
    "Lines", "lines", "markers", "Markers", Layout, K::Bool, B(false);
    "Lines", "lines", "color", "Color", Colors, K::Color, Auto;
    "Area", "area", "show", "Show", Layout, K::Bool, B(false);
    "Area", "area", "stacked", "Stacked", Layout, K::Bool, B(false), if "show" = true;
    "Area", "area", "percent", "100% stacked", Layout, K::Bool, B(false), if "stacked" = true;
    "Area", "area", "fill", "Color", Colors, K::Color, Auto, if "show" = true;
    "Area", "area", "opacity", "Opacity", Colors, PERCENT, N(25.0), if "show" = true;
    "Series colors", "seriesColors", "series1", "Series 1", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series2", "Series 2", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series3", "Series 3", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series4", "Series 4", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series5", "Series 5", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series6", "Series 6", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series7", "Series 7", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series8", "Series 8", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series9", "Series 9", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series10", "Series 10", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series11", "Series 11", Colors, K::Color, Auto;
    "Series colors", "seriesColors", "series12", "Series 12", Colors, K::Color, Auto;
    "Data labels", "labels", "mode", "Points labelled", DataLabels, K::Enum(LINE_LABELS), T("last");
    "Data labels", "labels", "endLabels", "Series names at the line ends", DataLabels, K::Bool, B(true);
    "Data labels", "labels", "fontSize", "Text size", DataLabels, num(6.0, 20.0), N(9.0);
    "Data labels", "labels", "color", "Color", DataLabels, K::Color, Auto;
    "Band", "band", "show", "Show", Analytics, K::Bool, B(true);
    "Band", "band", "up", "First above", Analytics, K::Color, Auto, if "show" = true;
    "Band", "band", "down", "Second above", Analytics, K::Color, Auto, if "show" = true;
    "Band", "band", "opacity", "Opacity", Analytics, num(5.0, 100.0), N(30.0), if "show" = true;
    "Threshold 1", "threshold", "show", "Show", Analytics, K::Bool, B(false);
    "Threshold 1", "threshold", "value", "Value", Analytics, AXIS_RANGE, N(0.0), if "show" = true;
    "Threshold 1", "threshold", "side", "Side", Analytics, K::Enum(THRESHOLD_SIDES), T("above"), if "show" = true;
    "Threshold 1", "threshold", "color", "Color", Analytics, K::Color, Auto, if "show" = true;
    "Threshold 2", "threshold2", "show", "Show", Analytics, K::Bool, B(false);
    "Threshold 2", "threshold2", "value", "Value", Analytics, AXIS_RANGE, N(0.0), if "show" = true;
    "Threshold 2", "threshold2", "side", "Side", Analytics, K::Enum(THRESHOLD_SIDES), T("above"), if "show" = true;
    "Threshold 2", "threshold2", "color", "Color", Analytics, K::Color, Auto, if "show" = true;
    "Threshold 3", "threshold3", "show", "Show", Analytics, K::Bool, B(false);
    "Threshold 3", "threshold3", "value", "Value", Analytics, AXIS_RANGE, N(0.0), if "show" = true;
    "Threshold 3", "threshold3", "side", "Side", Analytics, K::Enum(THRESHOLD_SIDES), T("above"), if "show" = true;
    "Threshold 3", "threshold3", "color", "Color", Analytics, K::Color, Auto, if "show" = true;
    "Forecast", "forecast", "color", "Color", Analytics, K::Color, Auto;
};

const DC_WATERFALL: &[PropertyDescriptor] = own! { &["dashcraftWaterfallChart"];
    "Layout", "waterfall", "orientation", "Orientation", Layout, K::Enum(ORIENTATIONS), T("vertical");
    "Layout", "waterfall", "barWidth", "Bar width (%)", Layout, num(10.0, 100.0), N(60.0);
    "Layout", "waterfall", "connectors", "Connectors", Layout, K::Bool, B(true);
    "Layout", "waterfall", "showTotal", "Total", Layout, K::Bool, B(true);
    "Layout", "waterfall", "subtotalEvery", "Subtotal every (0: none)", Layout, int(0.0, 100.0), N(0.0);
    "Layout", "waterfall", "breakdown", "Break down by group", Layout, K::Bool, B(false);
    "Colors", "waterfall", "colorBy", "Color by", Colors, K::Enum(WATERFALL_COLOR_BY), T("sign");
    "Colors", "colors", "increase", "Increase", Colors, K::Color, Auto;
    "Colors", "colors", "decrease", "Decrease", Colors, K::Color, Auto;
    "Colors", "colors", "total", "Total", Colors, K::Color, Auto;
    "Colors", "colors", "subtotal", "Subtotal", Colors, K::Color, Auto;
    "Colors", "colors", "connector", "Connector", Colors, K::Color, Auto;
    "Colors", "colors", "target", "Target", Colors, K::Color, Auto;
    "Y axis", "valueAxis", "start", "Start", Axes, AXIS_RANGE, Auto;
    "Y axis", "valueAxis", "end", "End", Axes, AXIS_RANGE, Auto;
    "Gridlines", "valueAxis", "gridlines", "Show", Gridlines, K::Bool, B(true);
    "Gridlines", "valueAxis", "grid", "Color", Gridlines, K::Color, Auto, if "gridlines" = true;
    "Data labels", "labels", "show", "Show", DataLabels, K::Bool, B(true);
    "Data labels", "labels", "mode", "Value", DataLabels, K::Enum(WATERFALL_LABELS), T("value"), if "show" = true;
    "Data labels", "labels", "fontSize", "Text size", DataLabels, num(6.0, 20.0), N(9.0), if "show" = true;
    "Data labels", "labels", "color", "Color", DataLabels, K::Color, Auto, if "show" = true;
};

const DC_GAUGE: &[PropertyDescriptor] = own! { &["dashcraftGaugeKpi"];
    "Gauge", "gauge", "style", "Style", Layout, K::Enum(GAUGE_STYLES), T("arc");
    "Gauge", "gauge", "compareTo", "Compare with", Layout, K::Enum(GAUGE_COMPARE), T("target");
    "Gauge", "gauge", "lowerIsBetter", "Lower is better", Layout, K::Bool, B(false);
    "Gauge", "gauge", "showTrend", "Trend", Layout, K::Bool, B(true);
    "Gauge", "gauge", "needle", "Needle", Layout, K::Bool, B(false);
    "Gauge", "gauge", "ticks", "Ticks", Layout, K::Bool, B(false);
    "Range", "range", "min", "Minimum", Axes, AXIS_RANGE, Auto;
    "Range", "range", "max", "Maximum", Axes, AXIS_RANGE, Auto;
    "Range", "range", "target", "Target", Axes, AXIS_RANGE, Auto;
    "Range", "range", "threshold1", "Threshold 1", Axes, AXIS_RANGE, Auto;
    "Range", "range", "threshold2", "Threshold 2", Axes, AXIS_RANGE, Auto;
    "Range", "range", "threshold3", "Threshold 3", Axes, AXIS_RANGE, Auto;
    "Colors", "colors", "value", "Value", Colors, K::Color, Auto;
    "Colors", "colors", "target", "Target", Colors, K::Color, Auto;
    "Colors", "colors", "band1", "Band 1", Colors, K::Color, Auto;
    "Colors", "colors", "band2", "Band 2", Colors, K::Color, Auto;
    "Colors", "colors", "band3", "Band 3", Colors, K::Color, Auto;
    "Colors", "colors", "band4", "Band 4", Colors, K::Color, Auto;
    "Colors", "colors", "good", "Good", Colors, K::Color, Auto;
    "Colors", "colors", "bad", "Bad", Colors, K::Color, Auto;
    "Colors", "colors", "trend", "Trend", Colors, K::Color, Auto;
    "Callout", "labels", "fontSize", "Text size", DataLabels, num(6.0, 60.0), Auto;
};

const fn concat<const LEN: usize>(parts: &[&[PropertyDescriptor]]) -> [PropertyDescriptor; LEN] {
    let mut out = [GENERAL[0]; LEN];
    let mut n = 0;
    let mut i = 0;
    while i < parts.len() {
        let part = parts[i];
        let mut j = 0;
        while j < part.len() {
            out[n] = part[j];
            n += 1;
            j += 1;
        }
        i += 1;
    }
    assert!(n == LEN, "catalog length mismatch");
    out
}

const TOTAL: usize = GENERAL.len()
    + LEGEND_CHARTS.len()
    + LABELS_CARTESIAN.len()
    + LABELS_PIE.len()
    + CATEGORY_AXIS.len()
    + VALUE_AXIS.len()
    + CARTESIAN.len()
    + CARDS.len()
    + GRIDS.len()
    + DC_LEGEND.len()
    + DC_SPEC.len()
    + DC_HISTOGRAM.len()
    + DC_BULLET.len()
    + DC_BOX.len()
    + DC_DUMBBELL.len()
    + DC_ORG.len()
    + DC_VENN.len()
    + DC_MEKKO.len()
    + DC_CALENDAR.len()
    + DC_SANKEY.len()
    + DC_SCATTER.len()
    + DC_LINE_AREA.len()
    + DC_WATERFALL.len()
    + DC_GAUGE.len();

static CATALOG: [PropertyDescriptor; TOTAL] = concat(&[
    &GENERAL,
    &CATEGORY_AXIS,
    &VALUE_AXIS,
    &CARTESIAN,
    &LEGEND_CHARTS,
    &LABELS_CARTESIAN,
    &LABELS_PIE,
    &CARDS,
    &GRIDS,
    DC_SPEC,
    DC_HISTOGRAM,
    DC_BULLET,
    DC_BOX,
    DC_DUMBBELL,
    DC_ORG,
    DC_VENN,
    DC_MEKKO,
    DC_CALENDAR,
    DC_SANKEY,
    DC_SCATTER,
    DC_LINE_AREA,
    DC_WATERFALL,
    DC_GAUGE,
    &DC_LEGEND,
]);

/// Every descriptor, in pane order (General first, then the Visual tab).
pub fn catalog() -> &'static [PropertyDescriptor] {
    &CATALOG
}

/// The descriptors of `visual_type` (empty for types outside this slice).
pub fn for_visual_type(visual_type: &str) -> impl Iterator<Item = &'static PropertyDescriptor> {
    let vt = visual_type.to_owned();
    CATALOG.iter().filter(move |d| d.applies_to(&vt))
}

/// The descriptor of `object.property` for `visual_type`.
pub fn find(
    visual_type: &str,
    object: &str,
    property: &str,
) -> Option<&'static PropertyDescriptor> {
    CATALOG
        .iter()
        .find(|d| d.object == object && d.property == property && d.applies_to(visual_type))
}

/// `true` if `visual_type` has a catalog in this slice.
pub fn is_supported(visual_type: &str) -> bool {
    ALL_TYPES.contains(&visual_type)
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// A typed property value.
#[derive(Debug, Clone, PartialEq)]
pub enum FormatValue {
    Bool(bool),
    Number(f64),
    Text(String),
    Color(ColorValue),
}

/// A color: fixed or from the theme palette.
#[derive(Debug, Clone, PartialEq)]
pub enum ColorValue {
    /// `#RRGGBB` (upper case).
    Hex(String),
    /// `ThemeDataColor`: `0` white, `1` black, `2..` the theme's
    /// `dataColors`, shaded by `percent` (-1 to 1).
    Theme { color_id: i64, percent: f64 },
}

/// Why a value cannot be stored for a descriptor.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ValueError(pub String);

fn err(msg: impl Into<String>) -> ValueError {
    ValueError(msg.into())
}

/// `#RGB` / `#RRGGBB` (any case) as `#RRGGBB`.
pub fn normalize_hex(text: &str) -> Option<String> {
    let hex = text.trim().strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        6 => Some(format!("#{}", hex.to_ascii_uppercase())),
        3 => {
            let mut out = String::from("#");
            for c in hex.chars() {
                out.push(c.to_ascii_uppercase());
                out.push(c.to_ascii_uppercase());
            }
            Some(out)
        }
        _ => None,
    }
}

fn in_range(label: &str, n: f64, min: f64, max: f64) -> Result<f64, ValueError> {
    if n.is_finite() && n >= min && n <= max {
        Ok(n)
    } else {
        Err(err(format!("{label} must be a number from {min} to {max}")))
    }
}

/// Validates `value` for `desc` and encodes it the way Power BI Desktop
/// writes it (`{"expr": {"Literal": …}}` or a `solid` color).
pub fn encode(desc: &PropertyDescriptor, value: &FormatValue) -> Result<Value, ValueError> {
    let label = desc.id();
    let number = |n: f64| double_literal(n).ok_or_else(|| err(format!("{label}: not a number")));
    match (&desc.kind, value) {
        (ValueKind::Bool, FormatValue::Bool(b)) => Ok(literal_value(b.to_string())),
        (ValueKind::Number { min, max }, FormatValue::Number(n)) => {
            Ok(literal_value(number(in_range(&label, *n, *min, *max)?)?))
        }
        (ValueKind::FontSize, FormatValue::Number(n)) => {
            Ok(literal_value(number(in_range(&label, *n, 1.0, 100.0)?)?))
        }
        (ValueKind::Integer { min, max }, FormatValue::Number(n)) => {
            let n = in_range(&label, *n, *min, *max)?;
            integer_literal(n)
                .map(literal_value)
                .ok_or_else(|| err(format!("{label} must be a whole number")))
        }
        (ValueKind::Text, FormatValue::Text(t)) => {
            if t.chars().count() > 1000 {
                return Err(err(format!("{label} is longer than 1000 characters")));
            }
            Ok(literal_value(text_literal(t)))
        }
        (ValueKind::FontFamily, FormatValue::Text(t)) => {
            let t = t.trim();
            if t.is_empty() || t.len() > 200 {
                return Err(err(format!("{label} must be a font family name")));
            }
            Ok(literal_value(text_literal(t)))
        }
        (ValueKind::Enum(options), v) => {
            let found = options.iter().find(|o| match (o.value, v) {
                (EnumValue::Text(s), FormatValue::Text(t)) => s.eq_ignore_ascii_case(t.trim()),
                (EnumValue::Number(a), FormatValue::Number(b)) => a == *b,
                _ => false,
            });
            match found.map(|o| o.value) {
                Some(EnumValue::Text(s)) => Ok(literal_value(text_literal(s))),
                Some(EnumValue::Number(n)) => Ok(literal_value(number(n)?)),
                None => Err(err(format!(
                    "{label} must be one of {}",
                    options
                        .iter()
                        .map(|o| match o.value {
                            EnumValue::Text(s) => format!("'{s}'"),
                            EnumValue::Number(n) => format!("{n}"),
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                ))),
            }
        }
        (ValueKind::Color, FormatValue::Color(ColorValue::Hex(h))) => normalize_hex(h)
            .map(|h| solid_color_literal(&h))
            .ok_or_else(|| err(format!("{label} must be a #RRGGBB color"))),
        (ValueKind::Color, FormatValue::Color(ColorValue::Theme { color_id, percent })) => {
            if !(0..=9).contains(color_id) {
                return Err(err(format!("{label}: theme color ids are 0 to 9")));
            }
            let p = in_range(&label, *percent, -1.0, 1.0)?;
            Ok(theme_color_value(*color_id, p))
        }
        (kind, _) => Err(err(format!("{label} expects a {} value", kind.as_str()))),
    }
}

/// Decodes a stored value (`None` when it has another form, such as a
/// conditional-formatting expression: such values are kept as they are).
pub fn decode(desc: &PropertyDescriptor, raw: &Value) -> Option<FormatValue> {
    if desc.kind == ValueKind::Color {
        let color = raw.get("solid").and_then(|s| s.get("color")).unwrap_or(raw);
        let expr = color.get("expr").unwrap_or(color);
        if let Some(tdc) = expr.get("ThemeDataColor") {
            let id = tdc
                .get("ColorId")
                .and_then(Value::as_number)
                .and_then(crate::json::num_i64)?;
            let percent = tdc
                .get("Percent")
                .and_then(Value::as_number)
                .and_then(crate::json::num_f64)
                .unwrap_or(0.0);
            return Some(FormatValue::Color(ColorValue::Theme {
                color_id: id,
                percent,
            }));
        }
        let text = match color {
            Value::String(s) => s.clone(),
            _ => match literal_of(color)?.value().ok()? {
                pbi_model::LiteralValue::Text(s) => s,
                _ => return None,
            },
        };
        return normalize_hex(&text).map(|h| FormatValue::Color(ColorValue::Hex(h)));
    }
    let lit = literal_of(raw)?.value().ok()?;
    use pbi_model::LiteralValue as L;
    match (&desc.kind, lit) {
        (ValueKind::Bool, L::Boolean(b)) => Some(FormatValue::Bool(b)),
        (ValueKind::Number { .. } | ValueKind::Integer { .. } | ValueKind::FontSize, other) => {
            other.as_f64().map(FormatValue::Number)
        }
        (ValueKind::Text | ValueKind::FontFamily, L::Text(s)) => Some(FormatValue::Text(s)),
        (ValueKind::Enum(_), L::Text(s)) => Some(FormatValue::Text(s)),
        (ValueKind::Enum(_), other) => other.as_f64().map(FormatValue::Number),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    #[test]
    fn descriptors_are_unique_per_visual_type() {
        for vt in ALL_TYPES {
            let mut seen = HashSet::new();
            for d in for_visual_type(vt) {
                assert!(seen.insert(d.id()), "{vt}: duplicate {}", d.id());
                if let Some((req, _)) = d.requires {
                    assert!(
                        find(vt, d.object, req).is_some(),
                        "{vt}: {} requires missing {req}",
                        d.id()
                    );
                }
            }
            assert!(seen.len() >= 25, "{vt}: only {} descriptors", seen.len());
        }
        assert!(catalog().iter().all(|d| !d.visual_types.is_empty()));
        assert!(!is_supported("slicer"));
        assert_eq!(for_visual_type("slicer").count(), 0);
    }

    #[test]
    fn values_encode_and_decode() {
        let show = find("lineChart", "legend", "show").unwrap();
        let v = encode(show, &FormatValue::Bool(false)).unwrap();
        assert_eq!(v, json!({"expr": {"Literal": {"Value": "false"}}}));
        assert_eq!(decode(show, &v), Some(FormatValue::Bool(false)));

        let size = find("card", "labels", "fontSize").unwrap();
        let v = encode(size, &FormatValue::Number(14.0)).unwrap();
        assert_eq!(v["expr"]["Literal"]["Value"], "14D");
        assert_eq!(decode(size, &v), Some(FormatValue::Number(14.0)));
        assert!(encode(size, &FormatValue::Number(0.0)).is_err());
        assert!(encode(size, &FormatValue::Bool(true)).is_err());

        let precision = find("lineChart", "labels", "labelPrecision").unwrap();
        let v = encode(precision, &FormatValue::Number(2.0)).unwrap();
        assert_eq!(v["expr"]["Literal"]["Value"], "2L");
        assert!(encode(precision, &FormatValue::Number(2.5)).is_err());

        let pos = find("pieChart", "legend", "position").unwrap();
        let v = encode(pos, &FormatValue::Text("bottomcenter".into())).unwrap();
        assert_eq!(v["expr"]["Literal"]["Value"], "'BottomCenter'");
        assert!(encode(pos, &FormatValue::Text("Middle".into())).is_err());

        let units = find("lineChart", "labels", "labelDisplayUnits").unwrap();
        let v = encode(units, &FormatValue::Number(1_000_000.0)).unwrap();
        assert_eq!(v["expr"]["Literal"]["Value"], "1000000D");
        assert_eq!(decode(units, &v), Some(FormatValue::Number(1_000_000.0)));

        let text = find("tableEx", "title", "text").unwrap();
        let v = encode(text, &FormatValue::Text("Sales by 'Region'".into())).unwrap();
        assert_eq!(v["expr"]["Literal"]["Value"], "'Sales by ''Region'''");
        assert_eq!(
            decode(text, &v),
            Some(FormatValue::Text("Sales by 'Region'".into()))
        );

        let color = find("tableEx", "border", "color").unwrap();
        let v = encode(color, &FormatValue::Color(ColorValue::Hex("#c00".into()))).unwrap();
        assert_eq!(
            decode(color, &v),
            Some(FormatValue::Color(ColorValue::Hex("#CC0000".into())))
        );
        let theme = FormatValue::Color(ColorValue::Theme {
            color_id: 3,
            percent: -0.25,
        });
        let v = encode(color, &theme).unwrap();
        assert_eq!(decode(color, &v), Some(theme));
        assert!(encode(color, &FormatValue::Color(ColorValue::Hex("red".into()))).is_err());
        // Expression-based (conditional) values are not decoded.
        let cf = json!({"solid": {"color": {"expr": {"Measure": {"Property": "X"}}}}});
        assert_eq!(decode(color, &cf), None);
    }

    #[test]
    fn most_descriptors_are_implemented() {
        let all = catalog().len();
        let implemented = catalog()
            .iter()
            .filter(|d| d.status == Status::Implemented)
            .count();
        assert!(implemented * 10 >= all * 9, "{implemented} of {all}");
    }
}
