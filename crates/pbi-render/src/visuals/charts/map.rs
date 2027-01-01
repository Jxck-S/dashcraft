//! Geographic map visuals (`map`, `filledMap`, `shapeMap`, `azureMap`) backed
//! cleanly by bundled public-domain Natural Earth vector boundaries and the
//! populated-places gazetteer (zero network access).
//!
//! - `map`: Natural Earth land/state basemap with sized bubbles (`Size`), per-legend
//!   or per-category colors, optional `Latitude`/`Longitude`, and `categoryLabels`.
//! - `filledMap` & `azureMap`: choropleth country/state polygons (falling back to
//!   circles for cities/coordinates) honoring conditional `FillRule` gradients and
//!   categorical colors.
//! - `shapeMap`: offline shape-map polygons (USGS `AlbersUsa` for US states or
//!   world countries per `shape.*` / resolved scope) with gradient or categorical fill.
//!
//! Every resolved datum emits `HitId::data_point(visual, series, category)` for
//! selection dimming and tooltips; unresolved locations never fail or panic.

use serde_json::Value as Json;

use crate::conditional::color::lerp;
use crate::dataview::{Categorical, ColumnMeta, DataView, ValueColumn};
use crate::scene::{
    Clip, Color, Group, Paint, PathData, PathNode, Rect, RectNode, Stroke, TextAnchor,
};
use crate::text::TextStyle;
use crate::theme::ThemeResolver;

use super::ChartCtx;
use super::geo::{
    Bounds, GeoDataset, GeoHint, LocationQuery, Projection, ResolvedLocation, ResolvedScope,
    Viewport,
};
use super::labels::{baseline_centered, line_height, tailor, width};
use super::legend::{Legend, LegendItem};

const DEFAULT_BUBBLE_RADIUS: f64 = 5.5;
const MIN_BUBBLE_RADIUS: f64 = 3.5;
/// Largest radius a bubble layer can ask for.
const MAX_BUBBLE_RADIUS: f64 = 200.0;
const MAX_LABELS: usize = 200;

/// Outline of bubbles on an Azure map.
const AZURE_OUTLINE: Color = Color::rgb(0x7F, 0x7F, 0x7F);

/// Geographic map visual variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MapKind {
    /// Bubble map (`map`).
    Bubble,
    /// Choropleth map (`filledMap`).
    Filled,
    /// Shape map (`shapeMap`).
    Shape,
    /// Azure Maps visual (`azureMap`).
    Azure,
}

#[derive(Debug, Clone, Copy)]
struct MapPalette {
    ocean: Option<Color>,
    land: Color,
    border: Color,
    border_width: f64,
    attribution: Color,
}

impl MapPalette {
    fn resolve(cc: &ChartCtx<'_>, kind: MapKind) -> Self {
        let o = cc.objects();
        if kind == MapKind::Shape {
            let land = o
                .color("defaultColors", "defaultColor")
                .unwrap_or(Color::rgb(0xE6, 0xE6, 0xE6));
            let border = o
                .color("defaultColors", "borderColor")
                .unwrap_or(Color::WHITE);
            let border_width = o
                .number("defaultColors", "borderThickness")
                .unwrap_or(1.0)
                .clamp(0.25, 4.0);
            return Self {
                ocean: None,
                land,
                border,
                border_width,
                attribution: Color::rgb(0x60, 0x5E, 0x5C),
            };
        }
        let style = o
            .text("mapStyles", "mapTheme")
            .or_else(|| o.text("mapControls", "defaultStyle"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let style = match style.as_str() {
            "" if kind == MapKind::Azure => "road",
            "night" | "grayscale_dark" | "high_contrast_dark" => "dark",
            "grayscale_light" => "grayscale",
            "satellite" | "satellite_road_labels" => "aerial",
            other => other,
        };
        match style {
            "road" if kind == MapKind::Azure => Self {
                ocean: Some(Color::rgb(0xA6, 0xD5, 0xFF)),
                land: Color::rgb(0xB0, 0xE5, 0xBD),
                border: Color::rgb(0xCB, 0xEF, 0xD4),
                border_width: 0.35,
                attribution: Color::rgb(0x60, 0x5E, 0x5C),
            },
            "dark" => Self {
                ocean: Some(Color::rgb(0x1F, 0x24, 0x2B)),
                land: Color::rgb(0x32, 0x38, 0x42),
                border: Color::rgb(0x4A, 0x52, 0x60),
                border_width: 0.5,
                attribution: Color::rgb(0xA1, 0x9F, 0x9D),
            },
            "grayscale" => Self {
                ocean: Some(Color::rgb(0xF5, 0xF5, 0xF5)),
                land: Color::rgb(0xDF, 0xDF, 0xDF),
                border: Color::rgb(0xB8, 0xB8, 0xB8),
                border_width: 0.5,
                attribution: Color::rgb(0x60, 0x5E, 0x5C),
            },
            "aerial" => Self {
                ocean: Some(Color::rgb(0x1D, 0x35, 0x57)),
                land: Color::rgb(0x2B, 0x46, 0x3C),
                border: Color::rgb(0x4A, 0x6B, 0x5D),
                border_width: 0.5,
                attribution: Color::rgb(0xD2, 0xD0, 0xCE),
            },
            _ => Self {
                ocean: Some(Color::rgb(0xEF, 0xF4, 0xF8)),
                land: Color::rgb(0xE8, 0xEC, 0xEF),
                border: Color::rgb(0xC8, 0xC6, 0xC4),
                border_width: 0.5,
                attribution: Color::rgb(0x60, 0x5E, 0x5C),
            },
        }
    }
}

/// Extracted row ready for map geocoding and rendering.
struct MapDatum {
    row: usize,
    series: usize,
    label: String,
    size: Option<f64>,
    color: Color,
    loc: ResolvedLocation,
}

fn has_role(meta: Option<&ColumnMeta>, role: &str) -> bool {
    meta.is_some_and(|m| m.roles.iter().any(|r| r.eq_ignore_ascii_case(role)))
}

fn num_at(vc: &ValueColumn, row: usize) -> Option<f64> {
    vc.values
        .get(row)
        .filter(|c| c.raw.is_numeric())
        .and_then(|c| c.raw.as_f64())
        .filter(|v| v.is_finite())
}

struct FillGradient {
    min: Color,
    mid: Option<Color>,
    max: Color,
    bounds: Option<(f64, Option<f64>, f64)>,
}

fn fill_rule_colors(cc: &ChartCtx<'_>) -> Option<FillGradient> {
    let entries = pbi_pbir::objects::entries(&cc.visual.visual.objects, "dataPoint");
    for (props, _) in entries {
        let Some(rule) = props.get("fillRule") else {
            continue;
        };
        if let Some(g2) = rule.get("linearGradient2") {
            let min = stop_color(cc.resolver(), g2.get("min"))?;
            let max = stop_color(cc.resolver(), g2.get("max"))?;
            let bounds = match (stop_val(g2.get("min")), stop_val(g2.get("max"))) {
                (Some(a), Some(b)) => Some((a, None, b)),
                _ => None,
            };
            return Some(FillGradient {
                min,
                mid: None,
                max,
                bounds,
            });
        }
        if let Some(g3) = rule.get("linearGradient3") {
            let min = stop_color(cc.resolver(), g3.get("min"))?;
            let mid = stop_color(cc.resolver(), g3.get("mid"));
            let max = stop_color(cc.resolver(), g3.get("max"))?;
            let bounds = match (stop_val(g3.get("min")), stop_val(g3.get("max"))) {
                (Some(a), Some(b)) => Some((a, stop_val(g3.get("mid")), b)),
                _ => None,
            };
            return Some(FillGradient {
                min,
                mid,
                max,
                bounds,
            });
        }
    }
    None
}

fn stop_color(resolver: &ThemeResolver, node: Option<&Json>) -> Option<Color> {
    let c = node?.get("color")?;
    resolver.color(c)
}

fn stop_val(node: Option<&Json>) -> Option<f64> {
    let v = node?.get("value")?;
    crate::theme::as_number(v)
}

fn gradient_color(t: f64, grad: &FillGradient) -> Color {
    let t = t.clamp(0.0, 1.0);
    match grad.mid {
        Some(mid) if t <= 0.5 => lerp(grad.min, mid, t * 2.0),
        Some(mid) => lerp(mid, grad.max, (t - 0.5) * 2.0),
        None => lerp(grad.min, grad.max, t),
    }
}

fn find_role_col<'a>(
    dv: &'a DataView,
    cat: &'a Categorical,
    roles: &[&str],
) -> Option<&'a ValueColumn> {
    roles.iter().find_map(|r| {
        cat.values
            .iter()
            .find(|vc| has_role(dv.meta(vc.meta_idx), r))
    })
}

fn extract_queries<'a>(dv: &'a DataView, cat: &'a Categorical) -> Vec<LocationQuery<'a>> {
    let lat_col = find_role_col(dv, cat, &["Latitude"]);
    let lon_col = find_role_col(dv, cat, &["Longitude"]);
    (0..cat.len())
        .map(|row| {
            let cells: Vec<&str> = cat
                .categories
                .iter()
                .map(|col| col.values.get(row).map_or("", |c| c.formatted.as_str()))
                .collect();
            let lat_lon = match (
                lat_col.and_then(|c| num_at(c, row)),
                lon_col.and_then(|c| num_at(c, row)),
            ) {
                (Some(lat), Some(lon)) => Some((lat, lon)),
                _ => None,
            };
            LocationQuery { cells, lat_lon }
        })
        .collect()
}

fn shape_usa_hint(cc: &ChartCtx<'_>) -> bool {
    let o = cc.objects();
    let proj_usa = o
        .text("shape", "projectionEnum")
        .is_some_and(|p| p.eq_ignore_ascii_case("albersusa"));
    let geo_name = pbi_pbir::objects::property(&cc.visual.visual.objects, "shape", "map")
        .and_then(|m| m.get("geoJson"))
        .and_then(|g| g.get("name"))
        .and_then(crate::theme::as_text)
        .is_some_and(|n| n.to_ascii_lowercase().contains("usa.states"));
    proj_usa || geo_name
}

fn pick_projection(cc: &ChartCtx<'_>, kind: MapKind, scope: ResolvedScope) -> Projection {
    if kind == MapKind::Shape {
        if let Some(p) = Projection::parse(cc.objects().text("shape", "projectionEnum").as_deref())
        {
            return p;
        }
        if scope == ResolvedScope::UsStates {
            return Projection::AlbersUsa;
        }
        return Projection::Equirectangular;
    }
    Projection::Mercator
}

fn resolve_legend(cc: &ChartCtx<'_>, series_colors: &[Color]) -> Option<Legend> {
    let data = cc.data;
    if data.series_meta.is_none() || data.series.is_empty() {
        return None;
    }
    let items: Vec<LegendItem> = data
        .series
        .iter()
        .enumerate()
        .map(|(i, s)| LegendItem {
            line: None,
            mark: None,
            label: s.series_label.clone().unwrap_or_else(|| s.name.clone()),
            color: series_colors
                .get(i)
                .copied()
                .unwrap_or_else(|| cc.resolver().data_color(i)),
        })
        .collect();
    let title = data.series_meta.as_ref().map(|m| m.display_name.clone());
    Legend::read(&cc.props, false, title, items, cc.area.height)
}

fn compute_viewport(
    ds: &GeoDataset,
    proj: Projection,
    kind: MapKind,
    scope: ResolvedScope,
    items: &[MapDatum],
    plot: Rect,
) -> Option<Viewport> {
    let mut lonlat = Bounds::empty();
    let mut projected = Bounds::empty();

    if kind == MapKind::Shape && scope == ResolvedScope::UsStates {
        for f in &ds.us_states {
            lonlat.extend_bounds(f.lonlat_bounds);
            for ring in &f.rings {
                for &(lon, lat) in ring {
                    if let Some((px, py)) = proj.project(lon, lat) {
                        projected.extend_point(px, py);
                    }
                }
            }
        }
    } else if items.is_empty() {
        for f in &ds.countries {
            // Skip Antarctica when framing an empty world basemap.
            if f.code == "ATA" {
                continue;
            }
            lonlat.extend_bounds(f.lonlat_bounds);
            projected.extend_bounds(proj.project_bounds(f.lonlat_bounds));
        }
    } else {
        for item in items {
            if let Some(poly) = item.loc.polygon(ds) {
                lonlat.extend_bounds(poly.lonlat_bounds);
                for ring in &poly.rings {
                    for &(lon, lat) in ring {
                        if let Some((px, py)) = proj.project(lon, lat) {
                            projected.extend_point(px, py);
                        }
                    }
                }
            } else {
                let (lon, lat) = item.loc.center(ds);
                lonlat.extend_point(lon, lat);
                if let Some((px, py)) = proj.project(lon, lat) {
                    projected.extend_point(px, py);
                }
            }
        }
    }

    if !projected.is_valid() {
        return None;
    }

    // Pad small/single-point viewports so a single city or state shows regional land context.
    let min_span = if items.iter().all(|i| {
        matches!(
            i.loc,
            ResolvedLocation::Place(_) | ResolvedLocation::LatLon(..)
        )
    }) {
        0.16
    } else {
        0.04
    };
    let span_x = projected.width().max(min_span);
    let span_y = projected.height().max(min_span);
    let pad_x = span_x * 0.22;
    let pad_y = span_y * 0.22;
    let cx = (projected.min_x + projected.max_x) * 0.5;
    let cy = (projected.min_y + projected.max_y) * 0.5;
    let padded = Bounds {
        min_x: cx - span_x * 0.5 - pad_x,
        max_x: cx + span_x * 0.5 + pad_x,
        min_y: cy - span_y * 0.5 - pad_y,
        max_y: cy + span_y * 0.5 + pad_y,
    };
    // Expand lonlat bounds slightly for basemap culling when fitting a tight point cluster.
    let ll_pad_x = (lonlat.width() * 0.4).max(18.0);
    let ll_pad_y = (lonlat.height() * 0.4).max(12.0);
    let culled_ll = Bounds {
        min_x: (lonlat.min_x - ll_pad_x).max(-180.0),
        max_x: (lonlat.max_x + ll_pad_x).min(180.0),
        min_y: (lonlat.min_y - ll_pad_y).max(-85.0),
        max_y: (lonlat.max_y + ll_pad_y).min(85.0),
    };
    Viewport::fit(padded, culled_ll, plot)
}

/// The view saved in `mapControls` (centre and zoom), with the width of the world at that zoom.
fn saved_viewport(cc: &ChartCtx<'_>, proj: Projection, plot: Rect) -> Option<(Viewport, f64)> {
    let o = cc.objects();
    let zoom = o.number("mapControls", "zoom")?.clamp(-2.0, 22.0);
    let lon = o.number("mapControls", "centerLongitude")?;
    let lat = o.number("mapControls", "centerLatitude")?;
    let (x, y) = proj.project(lon, lat)?;
    let world = AZURE_WORLD * 2f64.powf(zoom);
    let scale = world / std::f64::consts::TAU;
    let (cx, cy) = plot.center();
    let vp = Viewport {
        scale,
        offset_x: cx - x * scale,
        offset_y: cy - y * scale,
        lonlat_bounds: Bounds {
            min_x: -180.0,
            min_y: -90.0,
            max_x: 180.0,
            max_y: 90.0,
        },
    };
    Some((vp, world))
}

/// Width of the world at zoom 0.
const AZURE_WORLD: f64 = 512.0;
/// Most copies of the world on each side.
const MAX_WORLDS: i32 = 8;

/// The copies of the world that are visible in `plot`.
fn worlds(vp: Viewport, world: f64, plot: Rect) -> Vec<Viewport> {
    (-MAX_WORLDS..=MAX_WORLDS)
        .map(|k| Viewport {
            offset_x: vp.offset_x + f64::from(k) * world,
            ..vp
        })
        .filter(|v| v.offset_x + world / 2.0 > plot.x && v.offset_x - world / 2.0 < plot.right())
        .collect()
}

struct BasemapCtx {
    proj: Projection,
    vp: Viewport,
    kind: MapKind,
    scope: ResolvedScope,
    palette: MapPalette,
}

fn draw_basemap(g: &mut Group, ds: &GeoDataset, ctx: &BasemapCtx) {
    let mut land = Group::new().with_class("pbi-map-land");
    let stroke = Stroke::new(ctx.palette.border, ctx.palette.border_width);
    if ctx.kind == MapKind::Shape {
        let base_features = if ctx.scope == ResolvedScope::UsStates {
            &ds.us_states
        } else {
            &ds.countries
        };
        for f in base_features {
            if f.code == "ATA" {
                continue;
            }
            if let Some(path) = ctx.vp.feature_path(ctx.proj, f) {
                land.push(
                    PathNode::new(path)
                        .fill(Paint::solid(ctx.palette.land))
                        .stroke(stroke.clone()),
                );
            }
        }
        g.push(land);
        return;
    }

    for f in &ds.countries {
        if f.code == "ATA" && ctx.vp.lonlat_bounds.min_y > -60.0 {
            continue;
        }
        if !f.lonlat_bounds.intersects(ctx.vp.lonlat_bounds) {
            continue;
        }
        if let Some(path) = ctx.vp.feature_path(ctx.proj, f) {
            land.push(
                PathNode::new(path)
                    .fill(Paint::solid(ctx.palette.land))
                    .stroke(stroke.clone()),
            );
        }
    }
    // Add US state subdivisions whenever viewport overlaps the US cleanly.
    let us_box = Bounds {
        min_x: -175.0,
        min_y: 18.0,
        max_x: -64.0,
        max_y: 72.0,
    };
    if ctx.kind != MapKind::Azure && ctx.vp.lonlat_bounds.intersects(us_box) {
        let sub_stroke = Stroke::new(
            ctx.palette.border,
            (ctx.palette.border_width * 0.85).max(0.35),
        );
        for f in &ds.us_states {
            if !f.lonlat_bounds.intersects(ctx.vp.lonlat_bounds) {
                continue;
            }
            if let Some(path) = ctx.vp.feature_path(ctx.proj, f) {
                land.push(PathNode::new(path).stroke(sub_stroke.clone()));
            }
        }
    }
    g.push(land);
}

fn build_items(
    cc: &ChartCtx<'_>,
    dv: &DataView,
    cat: &Categorical,
    resolved: &[Option<ResolvedLocation>],
    series_colors: &[Color],
    fallback_gradient: Option<&FillGradient>,
    kind: MapKind,
) -> Vec<MapDatum> {
    let data = cc.data;
    let dpc = cc.data_point_colors();
    let default_color = dpc
        .default_color()
        .unwrap_or_else(|| cc.resolver().data_color(0));
    let size_col = find_role_col(dv, cat, &["Size"]);
    let val_col = find_role_col(dv, cat, &["Value", "Values", "Y", "Color", "Gradient"]);
    let primary_series_idx = val_col
        .or(size_col)
        .and_then(|vc| {
            data.series.iter().position(|s| {
                dv.meta(vc.meta_idx)
                    .is_some_and(|m| m.query_ref == s.query_ref)
            })
        })
        .unwrap_or(0);

    // Compute quantitative min/max range across resolved values when choropleth coloring applies.
    let (v_min, v_max) = {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for (row, loc) in resolved.iter().enumerate() {
            if loc.is_none() {
                continue;
            }
            let val = val_col
                .and_then(|c| num_at(c, row))
                .or_else(|| size_col.and_then(|c| num_at(c, row)))
                .or_else(|| data.series.first().and_then(|s| s.value(row)));
            if let Some(v) = val {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        (lo, hi)
    };
    let use_auto_gradient = (kind == MapKind::Shape || kind == MapKind::Filled)
        && data.series_meta.is_none()
        && v_min.is_finite()
        && v_max.is_finite()
        && v_max > v_min;
    let default_grad = FillGradient {
        min: Color::rgb(0xA0, 0xD1, 0xFF),
        mid: None,
        max: cc.resolver().data_color(0),
        bounds: None,
    };

    let mut out = Vec::new();
    for (row, loc) in resolved.iter().enumerate() {
        let Some(loc) = *loc else {
            continue;
        };
        let label = data.categories.get(row).cloned().unwrap_or_default();

        // Pick active series when a legend field splits points across series.
        let series_idx = if data.series_meta.is_some() && !data.series.is_empty() {
            (0..data.series.len())
                .find(|&s| data.series[s].value(row).is_some())
                .unwrap_or(0)
        } else {
            primary_series_idx
        };

        let size = size_col.and_then(|c| num_at(c, row)).or_else(|| {
            (kind == MapKind::Bubble)
                .then(|| data.series.first()?.value(row))
                .flatten()
        });
        let val = val_col
            .and_then(|c| num_at(c, row))
            .or(size)
            .or_else(|| data.series.get(series_idx).and_then(|s| s.value(row)));

        let by_rule = data.series.get(series_idx);
        let color = if let Some(c) = dpc.scoped_color(&data.category_fields(row)) {
            c
        } else if let Some(c) = by_rule.and_then(|s| s.conditional_fill(row)) {
            c
        } else if data.series_meta.is_some() && !data.series.is_empty() {
            series_colors
                .get(series_idx)
                .copied()
                .unwrap_or(default_color)
        } else if let (Some(v), Some(grad)) = (val, fallback_gradient) {
            let (lo, hi) = grad.bounds.map_or((v_min, v_max), |(a, _, b)| (a, b));
            let t = if hi > lo { (v - lo) / (hi - lo) } else { 0.5 };
            gradient_color(t, grad)
        } else if let (Some(v), true) = (val, use_auto_gradient) {
            let t = (v - v_min) / (v_max - v_min);
            gradient_color(t, &default_grad)
        } else {
            default_color
        };

        out.push(MapDatum {
            row,
            series: series_idx,
            label,
            size,
            color,
            loc,
        });
    }
    out
}

fn bubble_radii(items: &[MapDatum], cc: &ChartCtx<'_>, plot: Rect) -> Vec<f64> {
    let layer = |name: &str| {
        cc.objects()
            .number("bubbleLayer", name)
            .filter(|r| r.is_finite() && *r >= 0.0)
    };
    let bubble_adj = cc.objects().number("bubbles", "bubbleSize").unwrap_or(0.0);
    let scale_adj = 2f64.powf(bubble_adj / 10.0).clamp(0.4, 3.0);
    let max_mag = items
        .iter()
        .filter_map(|i| i.size.map(f64::abs))
        .fold(0.0, f64::max);
    let max_r = (plot.width.min(plot.height) * 0.08).clamp(6.0, 22.0) * scale_adj;
    let max_r = layer("maxRadius").unwrap_or(max_r).min(MAX_BUBBLE_RADIUS);
    let min_r = layer("minBubbleRadius")
        .unwrap_or(MIN_BUBBLE_RADIUS * scale_adj)
        .min(max_r);
    items
        .iter()
        .map(|i| match i.size {
            Some(s) if max_mag > 0.0 && s.is_finite() => {
                let frac = (s.abs() / max_mag).sqrt().clamp(0.0, 1.0);
                min_r + (max_r - min_r) * frac
            }
            _ => layer("bubbleRadius")
                .unwrap_or(DEFAULT_BUBBLE_RADIUS * scale_adj)
                .min(max_r),
        })
        .collect()
}

/// Renders `map`, `filledMap`, `shapeMap`, or `azureMap`.
pub fn render(cc: &ChartCtx<'_>, kind: MapKind) -> Group {
    let mut g = Group::new();
    let Some(dv) = cc.dataview() else {
        return g;
    };
    let Some(cat) = dv.categorical.as_ref() else {
        return g;
    };

    let dpc = cc.data_point_colors();
    let series_colors = super::colors::series_colors(&dpc, cc.data, cc.resolver());
    let mut plot = cc.area;
    if let Some(legend) = resolve_legend(cc, &series_colors) {
        plot = legend.draw(&mut g, plot, cc.fonts()).plot;
    }
    if plot.is_empty() || plot.width < 4.0 || plot.height < 4.0 {
        return g;
    }

    let queries = extract_queries(dv, cat);
    let col_names: Vec<&str> = cc
        .data
        .category_metas
        .iter()
        .map(|m| m.display_name.as_str())
        .collect();
    let hint = GeoHint::from_column_names(&col_names, shape_usa_hint(cc));
    let (resolved, scope) = super::geo::resolve_batch(&queries, hint);

    let ds = GeoDataset::global();
    let proj = pick_projection(cc, kind, scope);
    let fallback_grad = fill_rule_colors(cc);
    let items = build_items(
        cc,
        dv,
        cat,
        &resolved,
        &series_colors,
        fallback_grad.as_ref(),
        kind,
    );

    let saved = (kind == MapKind::Azure)
        .then(|| saved_viewport(cc, proj, plot))
        .flatten();
    let shown = match saved {
        Some((vp, world)) => worlds(vp, world, plot),
        None => compute_viewport(ds, proj, kind, scope, &items, plot)
            .into_iter()
            .collect(),
    };
    let Some(&vp) = shown.first() else {
        return g;
    };

    let palette = MapPalette::resolve(cc, kind);
    let mut map_group = Group::new()
        .with_class("pbi-map")
        .with_clip(Clip::rect(plot));
    if let Some(ocean) = palette.ocean {
        map_group.push(RectNode::new(plot).fill(Paint::solid(ocean)));
    }
    for &vp in &shown {
        draw_basemap(
            &mut map_group,
            ds,
            &BasemapCtx {
                proj,
                vp,
                kind,
                scope,
                palette,
            },
        );
    }

    let sel_opacity = cc.selection_opacity();
    let radii = bubble_radii(&items, cc, plot);

    // Draw polygons/bubbles in deterministic order; large bubbles first so small stay clickable.
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        radii[b]
            .total_cmp(&radii[a])
            .then(items[a].row.cmp(&items[b].row))
    });

    let filled_polygons = match kind {
        MapKind::Filled | MapKind::Shape => true,
        MapKind::Bubble => false,
        MapKind::Azure => items
            .iter()
            .all(|i| i.size.is_none() && i.loc.polygon(ds).is_some()),
    };

    let mut marks = Group::new().with_class("pbi-map-marks");
    for &idx in &order {
        let item = &items[idx];
        let row_opacity = sel_opacity
            .as_ref()
            .and_then(|o| o.get(item.row))
            .copied()
            .unwrap_or(1.0);
        let mut mark = Group::new().with_id(cc.hit(item.series, item.row));
        if row_opacity < 1.0 {
            mark = mark.with_opacity(row_opacity);
        }

        if filled_polygons
            && let Some(feature) = item.loc.polygon(ds)
            && let Some(path) = vp.feature_path(proj, feature)
        {
            let border = if kind == MapKind::Shape {
                Stroke::new(palette.border, palette.border_width)
            } else {
                Stroke::new(Color::WHITE, 0.75)
            };
            mark.push(
                PathNode::new(path)
                    .fill(Paint::new(item.color, 0.88))
                    .stroke(border),
            );
            marks.push(mark);
            continue;
        }

        let (lon, lat) = item.loc.center(ds);
        let r = radii[idx];
        let (opacity, outline) = if kind == MapKind::Azure {
            (1.0, Stroke::new(AZURE_OUTLINE, 1.0))
        } else {
            (0.85, Stroke::new(Color::WHITE, 0.9))
        };
        for (cx, cy) in shown.iter().filter_map(|vp| vp.map_xy(proj, lon, lat)) {
            if cx + r < plot.x || cx - r > plot.right() {
                continue;
            }
            let mut copy = mark.clone();
            copy.push(
                PathNode::new(PathData::pie_slice(cx, cy, r, 0.0, 0.0, 360.0))
                    .fill(Paint::new(item.color, opacity))
                    .stroke(outline.clone()),
            );
            marks.push(copy);
        }
    }
    map_group.push(marks);

    // Optional categoryLabels with simple bounding-box collision suppression.
    let o = cc.objects();
    if o.bool("categoryLabels", "show").unwrap_or(false) {
        let style: TextStyle = o.text_style("categoryLabels", "label");
        let fonts = cc.fonts();
        let mut drawn_boxes: Vec<Rect> = Vec::new();
        let mut lg = Group::new().with_class("pbi-map-labels");
        for &idx in order.iter().take(MAX_LABELS) {
            let item = &items[idx];
            if item.label.is_empty() {
                continue;
            }
            let (lon, lat) = item.loc.center(ds);
            let Some((cx, cy)) = vp.map_xy(proj, lon, lat) else {
                continue;
            };
            let text = tailor(fonts, &item.label, &style, (plot.width * 0.35).max(32.0));
            let tw = width(fonts, &text, &style);
            let lh = line_height(&style);
            let ly = cy - radii[idx] - 2.0;
            let b = Rect::new(cx - tw * 0.5, ly - lh, tw, lh);
            if b.x < plot.x
                || b.right() > plot.right()
                || b.y < plot.y
                || b.bottom() > plot.bottom()
            {
                continue;
            }
            if drawn_boxes.iter().any(|prev| {
                b.x < prev.right() + 2.0
                    && b.right() + 2.0 > prev.x
                    && b.y < prev.bottom() + 1.0
                    && b.bottom() + 1.0 > prev.y
            }) {
                continue;
            }
            drawn_boxes.push(b);
            lg.text(
                cx,
                baseline_centered(&style, b.y + lh * 0.5),
                text,
                style.clone(),
                TextAnchor::Middle,
            );
        }
        map_group.push(lg);
    }

    if kind != MapKind::Shape && plot.width >= 140.0 && plot.height >= 80.0 {
        let attr_style = TextStyle::default()
            .with_size_pt(6.5)
            .with_color(palette.attribution);
        let baseline = baseline_centered(
            &attr_style,
            plot.bottom() - line_height(&attr_style) * 0.5 - 2.0,
        );
        map_group.text(
            plot.right() - 4.0,
            baseline,
            "Natural Earth",
            attr_style,
            TextAnchor::End,
        );
    }

    g.push(map_group);
    g
}
