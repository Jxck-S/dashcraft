//! Colors per legend value, or per category of a chart with details.

use pbi_model::{Projection, Visual};
use serde_json::{Value as Json, json};

use super::parse::cf_color_expr;
use super::scope::{Reach, is_detail, is_legend, part, reach};

/// Roles whose measure the rules fall back on, first match first.
const VALUE_ROLES: &[&[&str]] = &[&["Y", "Values"], &["Size"], &["X"]];

/// The query whose rows are the legend values (or the categories, see [`colors_groups`]) of
/// `visual`, with the rules of its data colors (`None`: no such rules).
pub(crate) fn legend_visual(visual: &Visual) -> Option<Visual> {
    let mut objects = serde_json::Map::new();
    let mut groups = false;
    for name in ["dataPoint", "lineStyles"] {
        let mut entries: Vec<Json> = Vec::new();
        for (props, selector) in pbi_pbir::objects::entries(&visual.objects, name) {
            for (prop, value) in props.as_object().into_iter().flatten() {
                let of = part(visual, name, prop).zip(cf_color_expr(value));
                let to = of.and_then(|(part, color)| reach(visual, part, selector, color));
                if !matches!(to, Some(Reach::Legend | Reach::Groups)) {
                    continue;
                }
                groups |= to == Some(Reach::Groups);
                entries.push(json!({
                    "properties": {prop: value},
                    "selector": {"data": [{"dataViewWildcard": {"matchingOption": 1}}]}
                }));
            }
        }
        if !entries.is_empty() {
            objects.insert(name.to_owned(), Json::Array(entries));
        }
    }
    if objects.is_empty() {
        return None;
    }
    let is_key = |role: &str| {
        if groups {
            matches!(role, "Category" | "Group")
        } else {
            is_legend(role)
        }
    };
    let keys = visual.projections.iter().filter(|p| is_key(&p.role));
    let mut projections: Vec<Projection> = keys
        .map(|key| Projection {
            role: "Category".into(),
            ..key.clone()
        })
        .collect();
    let value = VALUE_ROLES.iter().find_map(|roles| {
        let mut all = visual.projections.iter();
        all.find(|p| roles.contains(&p.role.as_str()))
    })?;
    projections.push(Projection {
        role: "Y".into(),
        ..value.clone()
    });
    Some(Visual {
        visual_type: "lineChart".into(),
        projections,
        sort: Vec::new(),
        objects: Json::Object(objects),
        container_objects: Json::Null,
        ..visual.clone()
    })
}

/// `true` when [`legend_visual`] has the categories of `visual` instead of its legend values.
pub(crate) fn colors_groups(visual: &Visual) -> bool {
    matches!(
        visual.visual_type.as_str(),
        "pieChart" | "donutChart" | "treemap"
    )
}

/// `true` for a category column that [`legend_visual`] of such a chart has too.
pub(crate) fn is_group(roles: &[String]) -> bool {
    !roles.iter().any(|role| is_detail(role))
}
