use pbi_model::Visual;
use serde_json::Value as Json;

use crate::visuals::charts::ChartKind;

/// What a data color rule colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    /// `dataPoint.fill`.
    Fill,
    /// `lineStyles.strokeColor`.
    Line,
    /// `lineStyles.markerColor`.
    Marker,
}

/// `true` when the rules of the data colors of `visual` name its categories: a category that they
/// leave uncolored then takes the first color of the theme that is free.
pub(crate) fn colors_by_category(visual: &Visual) -> bool {
    let mut entries = pbi_pbir::objects::entries(&visual.objects, "dataPoint");
    entries.any(|(props, selector)| {
        let named = selector.and_then(named);
        matches!(named, Some(Named::Group | Named::MatchedGroup)) && props.get("fill").is_some()
    })
}

/// What a data color rule is evaluated for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    /// Every data point.
    Points,
    /// Every category of a pie, or group of a treemap, that has details.
    Groups,
    /// Every legend value.
    Legend,
}

/// What the `data` of a selector names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    Wildcard,
    Group,
    MatchedGroup,
    MatchedLegend,
}

/// Roles that split a chart into series.
pub(super) fn is_legend(role: &str) -> bool {
    matches!(role, "Series" | "Legend" | "ColorBy" | "Breakdown")
}

/// Roles on the category axis.
fn is_category(role: &str) -> bool {
    matches!(role, "Category" | "Group" | "Location")
}

/// The role of the points inside a category.
pub(super) fn is_detail(role: &str) -> bool {
    role == "Details"
}

/// `true` when the legend field of `visual` splits its values: a funnel ignores it.
pub(super) fn has_legend(visual: &Visual) -> bool {
    visual.visual_type != "funnel" && visual.projections.iter().any(|p| is_legend(&p.role))
}

/// Number of value fields of a visual.
fn measures(visual: &Visual) -> usize {
    let values = visual.projections.iter();
    values
        .filter(|p| matches!(p.role.as_str(), "Y" | "Values"))
        .count()
}

/// The part of `visual` that `object.prop` colors by data (`None`: not a data color).
pub(super) fn part(visual: &Visual, object: &str, prop: &str) -> Option<Part> {
    use ChartKind as K;
    let kind = ChartKind::from_visual_type(&visual.visual_type)?;
    let has_line = matches!(kind, K::Line | K::Area | K::StackedArea | K::Combo(_));
    match (object, prop) {
        ("dataPoint", "fill") if !matches!(kind, K::Waterfall | K::Gauge) => Some(Part::Fill),
        ("lineStyles", "strokeColor") if has_line => Some(Part::Line),
        ("lineStyles", "markerColor") if has_line => Some(Part::Marker),
        _ => None,
    }
}

/// `true` when `selector` names data, so that its rule isn't evaluated once for the visual.
pub(super) fn names_data(selector: Option<&Json>) -> bool {
    selector.is_some_and(|s| s.get("data").is_some())
}

/// Reads the `data` of a selector; `None` when it names a single point.
fn named(selector: &Json) -> Option<Named> {
    let data = selector.get("data")?.as_array()?;
    let matched = selector.get("hierarchyMatching").is_some();
    let mut out = None;
    for d in data {
        let roles = d.get("roles").and_then(Json::as_array);
        out = match roles {
            None => d.get("dataViewWildcard").map(|_| Named::Wildcard),
            Some(roles) => {
                let names = |is: fn(&str) -> bool| roles.iter().filter_map(Json::as_str).any(is);
                match (names(is_legend), names(is_category), matched) {
                    (true, _, true) => Some(Named::MatchedLegend),
                    (false, true, true) => Some(Named::MatchedGroup),
                    (false, true, false) => Some(Named::Group),
                    _ => None,
                }
            }
        };
        out?;
    }
    out
}

/// What the rule `color` with `selector` is evaluated for (`None`: Power BI ignores it).
pub(super) fn reach(
    visual: &Visual,
    part: Part,
    selector: Option<&Json>,
    color: &Json,
) -> Option<Reach> {
    use ChartKind as K;
    let selector = selector?;
    let named = named(selector)?;
    let kind = ChartKind::from_visual_type(&visual.visual_type)?;
    let has_details = has_legend(visual) || visual.projections.iter().any(|p| is_detail(&p.role));
    if matches!(kind, K::Pie | K::Donut | K::Treemap) && has_details {
        let gradient = color.get("FillRule").is_some();
        return match named {
            Named::Group => Some(Reach::Groups),
            Named::MatchedGroup if !gradient => Some(Reach::Groups),
            _ => None,
        };
    }
    if has_legend(visual) {
        return (named == Named::MatchedLegend && part != Part::Line).then_some(Reach::Legend);
    }
    if named == Named::MatchedLegend || selector.get("metadata").is_some() {
        return None;
    }
    let one = measures(visual) == 1;
    let applies = match (kind, part) {
        (K::Bar(_) | K::Column(_) | K::Ribbon, Part::Fill) => one,
        (K::Combo(_), Part::Fill) => one,
        (K::Combo(_), _) => false,
        (K::Line | K::Area | K::StackedArea, Part::Line | Part::Marker) => {
            one && visual.projections_for("Y2").next().is_none()
        }
        _ => true,
    };
    applies.then_some(Reach::Points)
}

/// `true` when `visual` shows the scale of a gradient with `selector` in place of a legend.
pub(super) fn shows_scale(visual: &Visual, part: Part, selector: Option<&Json>) -> bool {
    use ChartKind as K;
    let one = match ChartKind::from_visual_type(&visual.visual_type) {
        Some(K::Bar(_) | K::Column(_)) => measures(visual) == 1,
        Some(K::Scatter) => true,
        _ => false,
    };
    let points = selector
        .and_then(named)
        .is_some_and(|n| matches!(n, Named::Wildcard | Named::Group | Named::MatchedGroup));
    one && points && part == Part::Fill && !has_legend(visual)
}

/// `true` when one `dataPoint` color without a selected value field can color all of `visual`.
pub(crate) fn colors_data_points(visual: &Visual) -> bool {
    use ChartKind as K;
    let kind = ChartKind::from_visual_type(&visual.visual_type);
    !matches!(
        kind,
        None | Some(K::Waterfall | K::Line | K::Area | K::StackedArea)
    )
}

/// `true` for a color of data points that Power BI doesn't evaluate once for all of them: a
/// gradient, the color of the only measure of a column or bar chart set for that measure, and the
/// color of a line that isn't set for a measure.
pub(crate) fn needs_points(
    visual: &Visual,
    object: &str,
    prop: &str,
    entry: &Json,
    color: &Json,
) -> bool {
    use ChartKind as K;
    let kind = ChartKind::from_visual_type(&visual.visual_type);
    let columns = matches!(kind, Some(K::Bar(_) | K::Column(_)));
    let lines = matches!(kind, Some(K::Line | K::Area | K::StackedArea));
    let of_measure = entry.pointer("/selector/metadata").is_some();
    part(visual, object, prop).is_some()
        && (color.pointer("/solid/color/expr/FillRule").is_some()
            || (columns && of_measure && measures(visual) == 1)
            || (lines && prop == "fill" && !of_measure))
}
