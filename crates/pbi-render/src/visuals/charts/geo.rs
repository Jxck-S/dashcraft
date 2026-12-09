//! Offline Natural Earth geodata, geocoding, and map projections.
//!
//! Embeds public-domain Natural Earth vector assets (`countries.tsv`,
//! `us_states.tsv`, `places.tsv`) once per process via [`OnceLock`], resolves
//! bound categories with column-name hints and dataset-level scope
//! disambiguation (e.g. `CA` as California vs Canada), and projects coordinates
//! deterministically onto viewport rectangles with `Mercator`,
//! `Equirectangular`, or composite `AlbersUsa`.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::scene::{PathBuilder, PathData, Rect};

const COUNTRIES_TSV: &str = include_str!("../../../assets/geo/countries.tsv");
const US_STATES_TSV: &str = include_str!("../../../assets/geo/us_states.tsv");
const PLACES_TSV: &str = include_str!("../../../assets/geo/places.tsv");

/// Safety caps for untrusted custom/parsed coordinate parsing.
const MAX_RINGS_PER_FEATURE: usize = 512;
const MAX_POINTS_PER_RING: usize = 16_384;

/// 2D geographic/projected bounding box `(min_x, min_y, max_x, max_y)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl Bounds {
    pub fn empty() -> Self {
        Self {
            min_x: f64::INFINITY,
            min_y: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            max_y: f64::NEG_INFINITY,
        }
    }

    pub fn is_valid(self) -> bool {
        self.min_x.is_finite()
            && self.min_y.is_finite()
            && self.max_x.is_finite()
            && self.max_y.is_finite()
            && self.max_x >= self.min_x
            && self.max_y >= self.min_y
    }

    pub fn extend_point(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() {
            self.min_x = self.min_x.min(x);
            self.min_y = self.min_y.min(y);
            self.max_x = self.max_x.max(x);
            self.max_y = self.max_y.max(y);
        }
    }

    pub fn extend_bounds(&mut self, other: Self) {
        if other.is_valid() {
            self.extend_point(other.min_x, other.min_y);
            self.extend_point(other.max_x, other.max_y);
        }
    }

    pub fn width(self) -> f64 {
        (self.max_x - self.min_x).max(0.0)
    }

    pub fn height(self) -> f64 {
        (self.max_y - self.min_y).max(0.0)
    }

    pub fn intersects(self, other: Self) -> bool {
        self.is_valid()
            && other.is_valid()
            && self.max_x >= other.min_x
            && self.min_x <= other.max_x
            && self.max_y >= other.min_y
            && self.min_y <= other.max_y
    }
}

/// Polygon region (`countries.tsv` or `us_states.tsv`).
#[derive(Debug, Clone)]
pub struct RegionFeature {
    pub name: String,
    pub code: String,
    pub iso2: String,
    /// Visual center `(lon_deg, lat_deg)`.
    pub center: (f64, f64),
    pub lonlat_bounds: Bounds,
    pub rings: Vec<Vec<(f64, f64)>>,
}

/// Populated place (`places.tsv`), ordered by descending prominence.
#[derive(Debug, Clone)]
pub struct PlaceEntry {
    pub name: String,
    pub adm1: String,
    pub country: String,
    pub iso2: String,
    /// `(lon_deg, lat_deg)`.
    pub center: (f64, f64),
}

/// Pre-indexed bundled Natural Earth dataset.
#[derive(Debug)]
pub struct GeoDataset {
    pub countries: Vec<RegionFeature>,
    pub us_states: Vec<RegionFeature>,
    pub places: Vec<PlaceEntry>,
    country_index: HashMap<String, usize>,
    state_index: HashMap<String, usize>,
    place_index: HashMap<String, Vec<usize>>,
}

impl GeoDataset {
    pub fn global() -> &'static Self {
        static DATA: OnceLock<GeoDataset> = OnceLock::new();
        DATA.get_or_init(Self::load)
    }

    fn load() -> Self {
        let mut countries = Vec::with_capacity(180);
        let mut country_index = HashMap::with_capacity(720);
        let mut alias_keys: Vec<(String, usize)> = Vec::new();
        for line in COUNTRIES_TSV.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let mut cols = line.split('\t');
            let (
                Some(iso2),
                Some(iso3),
                Some(name),
                Some(cx),
                Some(cy),
                Some(aliases),
                Some(rings_str),
            ) = (
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
            )
            else {
                continue;
            };
            let rings = parse_rings(rings_str);
            if rings.is_empty() {
                continue;
            }
            let center = parse_center(cx, cy, &rings);
            let lonlat_bounds = rings_bounds(&rings);
            let idx = countries.len();
            countries.push(RegionFeature {
                name: name.to_owned(),
                code: iso3.to_owned(),
                iso2: iso2.to_owned(),
                center,
                lonlat_bounds,
                rings,
            });
            for key in [name, iso2, iso3]
                .into_iter()
                .map(norm_key)
                .filter(|k| !k.is_empty())
            {
                country_index.entry(key).or_insert(idx);
            }
            alias_keys.extend(
                aliases
                    .split('|')
                    .map(norm_key)
                    .filter(|k| !k.is_empty())
                    .map(|k| (k, idx)),
            );
        }
        // Names and ISO codes win over another country's alias ("S.K." must not take "SK").
        for (key, idx) in alias_keys {
            country_index.entry(key).or_insert(idx);
        }

        let mut us_states = Vec::with_capacity(56);
        let mut state_index = HashMap::with_capacity(200);
        for line in US_STATES_TSV.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let mut cols = line.split('\t');
            let (Some(postal), Some(iso), Some(name), Some(cx), Some(cy), Some(rings_str)) = (
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
            ) else {
                continue;
            };
            let rings = parse_rings(rings_str);
            if rings.is_empty() {
                continue;
            }
            let center = parse_center(cx, cy, &rings);
            let lonlat_bounds = rings_bounds(&rings);
            let idx = us_states.len();
            us_states.push(RegionFeature {
                name: name.to_owned(),
                code: postal.to_owned(),
                iso2: "US".to_owned(),
                center,
                lonlat_bounds,
                rings,
            });
            for key in [postal, iso, name]
                .into_iter()
                .map(norm_key)
                .filter(|k| !k.is_empty())
            {
                state_index.entry(key).or_insert(idx);
            }
        }

        let mut places = Vec::with_capacity(7500);
        let mut place_index: HashMap<String, Vec<usize>> = HashMap::with_capacity(8000);
        for line in PLACES_TSV.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let mut cols = line.split('\t');
            let (
                Some(name),
                Some(ascii_name),
                Some(adm1),
                Some(country),
                Some(iso2),
                Some(cx),
                Some(cy),
            ) = (
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
                cols.next(),
            )
            else {
                continue;
            };
            let (Ok(lon_cdeg), Ok(lat_cdeg)) = (cx.parse::<f64>(), cy.parse::<f64>()) else {
                continue;
            };
            let (lon, lat) = (lon_cdeg / 100.0, lat_cdeg / 100.0);
            if !(-180.0..=180.0).contains(&lon) || !(-90.0..=90.0).contains(&lat) {
                continue;
            }
            let idx = places.len();
            places.push(PlaceEntry {
                name: name.to_owned(),
                adm1: adm1.to_owned(),
                country: country.to_owned(),
                iso2: iso2.to_owned(),
                center: (lon, lat),
            });
            let k_main = norm_key(name);
            if !k_main.is_empty() {
                place_index.entry(k_main.clone()).or_default().push(idx);
            }
            if !ascii_name.is_empty() {
                let k_ascii = norm_key(ascii_name);
                if !k_ascii.is_empty() && k_ascii != k_main {
                    place_index.entry(k_ascii).or_default().push(idx);
                }
            }
        }

        Self {
            countries,
            us_states,
            places,
            country_index,
            state_index,
            place_index,
        }
    }

    pub fn lookup_country(&self, token: &str) -> Option<usize> {
        let key = norm_key(token);
        if key.is_empty() {
            return None;
        }
        self.country_index.get(&key).copied().or_else(|| {
            key.strip_suffix(" sar")
                .and_then(|s| self.country_index.get(s.trim()).copied())
        })
    }

    pub fn lookup_us_state(&self, token: &str) -> Option<usize> {
        let key = norm_key(token);
        if key.is_empty() {
            return None;
        }
        self.state_index.get(&key).copied().or_else(|| {
            key.strip_prefix("us ")
                .and_then(|s| self.state_index.get(s.trim()).copied())
        })
    }

    fn lookup_place(&self, city: &str, qualifier: Option<&str>) -> Option<usize> {
        let key = norm_key(city);
        let candidates = self.place_index.get(&key).or_else(|| {
            key.strip_suffix(" sar")
                .and_then(|s| self.place_index.get(s.trim()))
        })?;
        let Some(qual) = qualifier.map(norm_key).filter(|q| !q.is_empty()) else {
            return candidates.first().copied();
        };
        let state_full = self
            .lookup_us_state(&qual)
            .map(|i| norm_key(&self.us_states[i].name));
        candidates
            .iter()
            .copied()
            .find(|&idx| {
                let p = &self.places[idx];
                let adm1 = norm_key(&p.adm1);
                let country = norm_key(&p.country);
                let iso2 = norm_key(&p.iso2);
                qual == adm1
                    || qual == country
                    || qual == iso2
                    || state_full.as_deref() == Some(adm1.as_str())
                    || (p.iso2 == "US" && qual == "usa")
            })
            .or_else(|| candidates.first().copied())
    }
}

fn parse_center(cx: &str, cy: &str, rings: &[Vec<(f64, f64)>]) -> (f64, f64) {
    if let (Ok(x), Ok(y)) = (cx.parse::<f64>(), cy.parse::<f64>()) {
        let (lon, lat) = (x / 100.0, y / 100.0);
        if (-180.0..=180.0).contains(&lon) && (-90.0..=90.0).contains(&lat) {
            return (lon, lat);
        }
    }
    let b = rings_bounds(rings);
    ((b.min_x + b.max_x) * 0.5, (b.min_y + b.max_y) * 0.5)
}

fn parse_rings(rings_str: &str) -> Vec<Vec<(f64, f64)>> {
    let mut rings = Vec::new();
    for ring_part in rings_str.split('|').take(MAX_RINGS_PER_FEATURE) {
        let mut pts = Vec::new();
        for pair in ring_part.split(';').take(MAX_POINTS_PER_RING) {
            let Some((xs, ys)) = pair.split_once(',') else {
                continue;
            };
            let (Ok(xi), Ok(yi)) = (xs.parse::<f64>(), ys.parse::<f64>()) else {
                continue;
            };
            let (lon, lat) = (xi / 100.0, yi / 100.0);
            if lon.is_finite() && lat.is_finite() {
                pts.push((lon, lat));
            }
        }
        if pts.len() >= 3 {
            rings.push(pts);
        }
    }
    rings
}

fn rings_bounds(rings: &[Vec<(f64, f64)>]) -> Bounds {
    let mut b = Bounds::empty();
    for r in rings {
        for &(lon, lat) in r {
            b.extend_point(lon, lat);
        }
    }
    b
}

/// Normalizes a location label for lookup: ASCII-lowercase, strips apostrophes
/// and punctuation, collapses whitespace.
pub fn norm_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.trim().chars() {
        if matches!(ch, '\'' | '’' | '.') {
            continue;
        }
        if matches!(ch, '-' | '_' | '/' | ',') || ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        }
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Hint inferred from field/column names or `shapeMap` settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeoHint {
    Auto,
    ShapeUsaStates,
    CountryColumn,
    StateColumn,
    CityColumn,
}

impl GeoHint {
    pub fn from_column_names(names: &[&str], shape_usa_hint: bool) -> Self {
        if shape_usa_hint {
            return Self::ShapeUsaStates;
        }
        for name in names {
            let low = name.to_ascii_lowercase();
            if low.contains("city") || low.contains("town") || low.contains("airport") {
                return Self::CityColumn;
            }
            if low.contains("country") || low.contains("nation") {
                return Self::CountryColumn;
            }
            if low.contains("state") || low.contains("province") {
                return Self::StateColumn;
            }
        }
        Self::Auto
    }
}

/// Dominant geographic layer resolved for a batch of locations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedScope {
    WorldCountries,
    UsStates,
    Places,
}

/// Input row for geocoding.
#[derive(Debug, Clone)]
pub struct LocationQuery<'a> {
    pub cells: Vec<&'a str>,
    pub lat_lon: Option<(f64, f64)>,
}

/// Resolved geometry handle pointing into [`GeoDataset`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ResolvedLocation {
    Country(usize),
    UsState(usize),
    Place(usize),
    LatLon(f64, f64),
}

impl ResolvedLocation {
    pub fn center(self, ds: &GeoDataset) -> (f64, f64) {
        match self {
            Self::Country(i) => ds.countries[i].center,
            Self::UsState(i) => ds.us_states[i].center,
            Self::Place(i) => ds.places[i].center,
            Self::LatLon(lon, lat) => (lon, lat),
        }
    }

    pub fn polygon(self, ds: &GeoDataset) -> Option<&RegionFeature> {
        match self {
            Self::Country(i) => ds.countries.get(i),
            Self::UsState(i) => ds.us_states.get(i),
            Self::Place(_) | Self::LatLon(..) => None,
        }
    }
}

/// Geocodes a batch of map rows cleanly using dataset-level voting so ambiguous
/// codes (`CA`, `IN`, `ID`, `Georgia`) resolve consistently across the layer.
pub fn resolve_batch(
    queries: &[LocationQuery<'_>],
    hint: GeoHint,
) -> (Vec<Option<ResolvedLocation>>, ResolvedScope) {
    let ds = GeoDataset::global();
    let scope = choose_scope(ds, queries, hint);
    let out = queries
        .iter()
        .map(|q| resolve_one(ds, q, scope, hint))
        .collect();
    (out, scope)
}

fn choose_scope(ds: &GeoDataset, queries: &[LocationQuery<'_>], hint: GeoHint) -> ResolvedScope {
    if hint == GeoHint::ShapeUsaStates {
        return ResolvedScope::UsStates;
    }
    let mut country_score: usize = 0;
    let mut state_score: usize = 0;
    let mut place_score: usize = 0;

    for q in queries {
        let Some(primary) = primary_token(&q.cells) else {
            continue;
        };
        let norm = norm_key(primary);
        if norm.is_empty() || norm == "(blank)" {
            continue;
        }
        let is_short = norm.len() == 2;
        if ds.lookup_country(primary).is_some() {
            country_score += if is_short { 1 } else { 3 };
        }
        if ds.lookup_us_state(primary).is_some() {
            // Unambiguous state postal codes (not matching an ISO country) or full names vote strongly.
            let unique_state = is_short && ds.lookup_country(primary).is_none();
            state_score += if unique_state || !is_short { 3 } else { 1 };
        }
        if ds.lookup_place(primary, None).is_some() {
            place_score += 2;
        }
    }

    match hint {
        GeoHint::StateColumn if state_score > 0 => ResolvedScope::UsStates,
        GeoHint::CountryColumn if country_score > 0 => ResolvedScope::WorldCountries,
        GeoHint::CityColumn if place_score > 0 => ResolvedScope::Places,
        _ if state_score > country_score && state_score >= place_score && state_score > 0 => {
            ResolvedScope::UsStates
        }
        _ if country_score > 0 && country_score >= place_score => ResolvedScope::WorldCountries,
        _ if place_score > 0 => ResolvedScope::Places,
        _ if state_score > 0 => ResolvedScope::UsStates,
        _ => ResolvedScope::WorldCountries,
    }
}

fn primary_token<'a>(cells: &'a [&'a str]) -> Option<&'a str> {
    let raw = cells
        .iter()
        .rev()
        .map(|s| s.trim())
        .find(|s| !s.is_empty() && !s.eq_ignore_ascii_case("(Blank)"))?;
    Some(raw.split(',').next().unwrap_or(raw).trim())
}

fn resolve_one(
    ds: &GeoDataset,
    q: &LocationQuery<'_>,
    scope: ResolvedScope,
    hint: GeoHint,
) -> Option<ResolvedLocation> {
    if let Some((lat, lon)) = q.lat_lon
        && lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
    {
        return Some(ResolvedLocation::LatLon(lon, lat));
    }

    // Collect candidate parts from multi-column categories or `"City, State"`.
    let non_empty: Vec<&str> = q
        .cells
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("(Blank)"))
        .collect();
    if non_empty.is_empty() {
        return None;
    }

    let last = *non_empty.last()?;
    let (primary, comma_qual) = match last.split_once(',') {
        Some((left, right)) => (left.trim(), Some(right.trim())),
        None => (last, None),
    };
    let qualifier = comma_qual.or_else(|| non_empty.iter().rev().nth(1).copied());

    match scope {
        ResolvedScope::UsStates => ds
            .lookup_us_state(primary)
            .map(ResolvedLocation::UsState)
            .or_else(|| {
                (hint != GeoHint::ShapeUsaStates)
                    .then(|| {
                        ds.lookup_place(primary, qualifier)
                            .map(ResolvedLocation::Place)
                    })
                    .flatten()
            }),
        ResolvedScope::WorldCountries => ds
            .lookup_country(primary)
            .map(ResolvedLocation::Country)
            .or_else(|| {
                ds.lookup_place(primary, qualifier)
                    .map(ResolvedLocation::Place)
            }),
        ResolvedScope::Places => ds
            .lookup_place(primary, qualifier)
            .map(ResolvedLocation::Place)
            .or_else(|| ds.lookup_us_state(primary).map(ResolvedLocation::UsState))
            .or_else(|| ds.lookup_country(primary).map(ResolvedLocation::Country)),
    }
}

/// Supported map projections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Projection {
    Mercator,
    Equirectangular,
    AlbersUsa,
}

impl Projection {
    pub fn parse(name: Option<&str>) -> Option<Self> {
        let clean: String = name?
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        match clean.as_str() {
            "mercator" => Some(Self::Mercator),
            "equirectangular" => Some(Self::Equirectangular),
            "albersusa" => Some(Self::AlbersUsa),
            _ => None,
        }
    }

    /// Projects geographic `(lon_deg, lat_deg)` into intermediate planar `(x, y)`
    /// where `x` increases east and `y` increases south.
    pub fn project(self, lon_deg: f64, lat_deg: f64) -> Option<(f64, f64)> {
        if !lon_deg.is_finite() || !lat_deg.is_finite() {
            return None;
        }
        match self {
            Self::Mercator => {
                let lat = lat_deg.clamp(-82.0, 82.0).to_radians();
                Some((lon_deg.to_radians(), -lat.tan().asinh()))
            }
            Self::Equirectangular => Some((lon_deg.to_radians(), -lat_deg.to_radians())),
            Self::AlbersUsa => albers_usa(lon_deg, lat_deg),
        }
    }

    pub fn project_bounds(self, lonlat: Bounds) -> Bounds {
        let mut out = Bounds::empty();
        for &(lon, lat) in &[
            (lonlat.min_x, lonlat.min_y),
            (lonlat.min_x, lonlat.max_y),
            (lonlat.max_x, lonlat.min_y),
            (lonlat.max_x, lonlat.max_y),
        ] {
            if let Some((x, y)) = self.project(lon, lat) {
                out.extend_point(x, y);
            }
        }
        out
    }
}

/// Composite USGS-style Albers Equal-Area Conic projection for the United States
/// (contiguous 48 + DC, scaled Alaska inset bottom-left, Hawaii inset beside it).
fn albers_usa(lon_deg: f64, lat_deg: f64) -> Option<(f64, f64)> {
    // Alaska region.
    if lon_deg < -128.0 && lat_deg > 50.0 {
        let (ax, ay) = albers_conic(lon_deg, lat_deg, -154.0, 62.0, 55.0, 65.0)?;
        return Some((ax * 0.35 - 0.345, ay * 0.35 + 0.165));
    }
    // Hawaii region.
    if lon_deg < -150.0 && lat_deg < 28.0 {
        let (hx, hy) = albers_conic(lon_deg, lat_deg, -157.5, 20.5, 18.0, 22.0)?;
        return Some((hx - 0.22, hy + 0.168));
    }
    // Lower-48 + DC (drop out-of-frame outliers cleanly).
    if (-130.0..=-62.0).contains(&lon_deg) && (22.0..=52.0).contains(&lat_deg) {
        return albers_conic(lon_deg, lat_deg, -96.0, 37.5, 29.5, 45.5);
    }
    None
}

fn albers_conic(
    lon_deg: f64,
    lat_deg: f64,
    lon0_deg: f64,
    lat0_deg: f64,
    phi1_deg: f64,
    phi2_deg: f64,
) -> Option<(f64, f64)> {
    let (lon, lat) = (lon_deg.to_radians(), lat_deg.to_radians());
    let (lon0, lat0) = (lon0_deg.to_radians(), lat0_deg.to_radians());
    let (phi1, phi2) = (phi1_deg.to_radians(), phi2_deg.to_radians());
    let n = 0.5 * (phi1.sin() + phi2.sin());
    if n.abs() < 1e-12 {
        return None;
    }
    let c = phi1.cos().powi(2) + 2.0 * n * phi1.sin();
    let rho0 = (c - 2.0 * n * lat0.sin()).max(0.0).sqrt() / n;
    let rho = (c - 2.0 * n * lat.sin()).max(0.0).sqrt() / n;
    let theta = n * (lon - lon0);
    Some((rho * theta.sin(), -(rho0 - rho * theta.cos())))
}

/// Affine screen transform mapping projected `(x, y)` into `Rect`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub scale: f64,
    pub offset_x: f64,
    pub offset_y: f64,
    pub lonlat_bounds: Bounds,
}

impl Viewport {
    /// Fits projected bounds `projected` cleanly centered inside `rect` with aspect preservation.
    pub fn fit(projected: Bounds, lonlat_bounds: Bounds, rect: Rect) -> Option<Self> {
        if !projected.is_valid() || rect.width <= 0.0 || rect.height <= 0.0 {
            return None;
        }
        let pw = projected.width().max(1e-6);
        let ph = projected.height().max(1e-6);
        let scale = (rect.width / pw).min(rect.height / ph);
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let cx = (projected.min_x + projected.max_x) * 0.5;
        let cy = (projected.min_y + projected.max_y) * 0.5;
        let offset_x = rect.x + rect.width * 0.5 - cx * scale;
        let offset_y = rect.y + rect.height * 0.5 - cy * scale;
        Some(Self {
            scale,
            offset_x,
            offset_y,
            lonlat_bounds,
        })
    }

    pub fn map_xy(self, proj: Projection, lon_deg: f64, lat_deg: f64) -> Option<(f64, f64)> {
        let (x, y) = proj.project(lon_deg, lat_deg)?;
        Some((
            x * self.scale + self.offset_x,
            y * self.scale + self.offset_y,
        ))
    }

    pub fn feature_path(self, proj: Projection, feature: &RegionFeature) -> Option<PathData> {
        let mut pb = PathBuilder::new();
        let mut rings_drawn = 0usize;
        for ring in &feature.rings {
            let mut started = false;
            let mut count = 0usize;
            for &(lon, lat) in ring {
                let Some((sx, sy)) = self.map_xy(proj, lon, lat) else {
                    continue;
                };
                if !started {
                    pb.move_to(sx, sy);
                    started = true;
                } else {
                    pb.line_to(sx, sy);
                }
                count += 1;
            }
            if count >= 3 {
                pb.close();
                rings_drawn += 1;
            }
        }
        (rings_drawn > 0).then(|| pb.build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_acme_cities_states_and_countries() {
        let ds = GeoDataset::global();
        assert_eq!(ds.countries.len(), 177);
        assert_eq!(ds.us_states.len(), 51);
        assert!(ds.places.len() > 7000);

        let acme = [
            "Seattle",
            "Portland",
            "Boise",
            "Denver",
            "Minneapolis",
            "Kansas City",
            "Boston",
            "Burlington",
            "Philadelphia",
            "Asheville",
            "Austin",
            "Atlanta",
            "Salt Lake City",
        ];
        let qs: Vec<LocationQuery<'_>> = acme
            .iter()
            .map(|c| LocationQuery {
                cells: vec![c],
                lat_lon: None,
            })
            .collect();
        let (res, scope) = resolve_batch(&qs, GeoHint::CityColumn);
        assert_eq!(scope, ResolvedScope::Places);
        assert!(res.iter().all(Option::is_some));
        // Portland resolves to Oregon (~-122.68, 45.52), not Victoria AU.
        let portland = res[1].unwrap().center(ds);
        assert!(portland.0 < -100.0 && portland.1 > 40.0, "{portland:?}");

        // State postal codes win CA / IN / ID collisions when paired with TX.
        let state_qs = ["CA", "IN", "ID", "TX"]
            .iter()
            .map(|s| LocationQuery {
                cells: vec![s],
                lat_lon: None,
            })
            .collect::<Vec<_>>();
        let (state_res, state_scope) = resolve_batch(&state_qs, GeoHint::Auto);
        assert_eq!(state_scope, ResolvedScope::UsStates);
        assert!(matches!(state_res[0], Some(ResolvedLocation::UsState(_))));
        assert!(matches!(state_res[1], Some(ResolvedLocation::UsState(_))));

        // Countries win when paired with DE/FR or CountryColumn hint.
        let country_qs = [
            "Germany",
            "France",
            "USA",
            "South African Republic",
            "Czech Republic",
            "Hong Kong SAR",
        ]
        .iter()
        .map(|s| LocationQuery {
            cells: vec![s],
            lat_lon: None,
        })
        .collect::<Vec<_>>();
        let (c_res, c_scope) = resolve_batch(&country_qs, GeoHint::CountryColumn);
        assert_eq!(c_scope, ResolvedScope::WorldCountries);
        assert!(c_res.iter().all(Option::is_some));
    }

    #[test]
    fn iso_codes_win_over_another_countrys_abbreviation_alias() {
        let ds = GeoDataset::global();
        let code = |token: &str| {
            ds.lookup_country(token)
                .and_then(|i| ds.countries.get(i))
                .map(|c| c.code.clone())
        };
        // Natural Earth abbreviates South Korea as "S.K.", which normalizes to Slovakia's ISO code.
        assert_eq!(code("SK").as_deref(), Some("SVK"));
        assert_eq!(code("KR").as_deref(), Some("KOR"));
    }

    #[test]
    fn bundled_geodata_stays_within_the_adr_0021_size_budget() {
        let bytes = COUNTRIES_TSV.len() + US_STATES_TSV.len() + PLACES_TSV.len();
        assert!(bytes <= 512 * 1024, "{bytes} bytes of bundled geodata");
    }

    #[test]
    fn albers_usa_keeps_alaska_and_hawaii_disjoint_from_lower_48() {
        let ds = GeoDataset::global();
        let state = |postal: &str| {
            let i = ds.lookup_us_state(postal).unwrap();
            let b = Projection::AlbersUsa.project_bounds(ds.us_states[i].lonlat_bounds);
            assert!(b.is_valid(), "{postal}");
            b
        };
        let ca = state("CA");
        let tx = state("TX");
        let ak = state("AK");
        let hi = state("HI");
        assert!(
            !ak.intersects(ca) && !ak.intersects(tx) && !ak.intersects(hi),
            "ak={ak:?} ca={ca:?} tx={tx:?} hi={hi:?}"
        );
        assert!(
            !hi.intersects(tx) && !hi.intersects(ca),
            "hi={hi:?} tx={tx:?} ca={ca:?}"
        );
    }
}
