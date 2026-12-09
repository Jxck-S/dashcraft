# ADR-0021: Offline maps and geodata

- Status: Accepted
- Date: 2026-12-08
- Deciders: the project owner
- Related: [ADR-0005](0005-rust-svg-renderer.md) (renderer), golden rule 5 (offline-first),
  [DESKTOP-PLAN M22](../DESKTOP-PLAN.md#m22-maps-and-geodata), [VISUALS.md](../VISUALS.md#map-filledmap-shapemap-azuremap--partial).

## Context

Power BI's map visuals (`map`, `filledMap`, `shapeMap`, `azureMap`) geocode location names and draw
basemap tiles through online services (Bing Maps, Azure Maps). DashCraft is offline-first: no
crate except `pbi-ai` may reach the network, and rendering must be deterministic on every OS. Until
now maps drew a labelled placeholder. Drawing them needs boundaries for countries and regions and a
gazetteer of populated places, under a licence that allows bundling them in the binary and the
installers, small enough not to bloat either.

## Decision

1. **Natural Earth, bundled.** The boundaries and places come from
   [Natural Earth](https://www.naturalearthdata.com/) (public domain), distilled by
   `scripts/geo/build_natural_earth.py` from `ne_110m_admin_0_countries`,
   `ne_110m_admin_1_states_provinces` (US states and DC) and `ne_10m_populated_places_simple` into
   three TSV files under `crates/pbi-render/assets/geo/` with coordinates quantized to 0.01°. They
   are compiled into `pbi-render` with `include_str!` and parsed once per process; the parser
   skips malformed rows and caps rings and points per feature. Credit: `THIRD_PARTY_NOTICES.md`
   and a small "Natural Earth" label on rendered maps (not required by the licence).
2. **Size budget: 512 KiB** for the bundled geodata (about 460 KiB today), checked by a test in
   `geo.rs`. Data beyond it (finer boundaries, admin-1 regions outside the US, postal codes) goes
   into the optional layer-1 geodata crate that DESKTOP-PLAN M22 foresees, behind a feature, with
   its own ADR amendment.
3. **Offline geocoding only.** Locations resolve from `Latitude`/`Longitude` when bound, else by
   name against the bundled countries, US states and places (aliases, ISO codes, `City, State`
   qualifiers, column-name hints and per-visual scope voting so `CA` is California next to `TX`).
   Nothing is ever looked up online. Unknown locations are omitted from the drawing without
   failing the visual; listing them (`geo.resolve`, M22.4) is later work.
4. **Vector basemap, no tiles.** The basemap is the bundled land and state polygons, projected
   with Mercator, equirectangular or a composite Albers USA (Alaska and Hawaii insets). Online
   tiles, aerial imagery and 3D layers would need a network exception and stay out of scope unless
   ADR-0025 grants one.
5. **Custom shapes.** Custom TopoJSON shape maps from the report's resources (M22.2) are not read
   yet; a `shapeMap` draws the bundled US states or countries instead.

## Alternatives considered

- **Keep the placeholder.** Leaves every map page empty, the most visible gap of the reading view.
- **Online geocoding and tiles.** Breaks golden rule 5 and determinism; at most a future opt-in.
- **A separate geodata crate now.** At this size an extra crate and feature add build surface for
  no benefit; the budget in decision 2 says when to split.
- **OpenStreetMap or GeoNames data.** OpenStreetMap's ODbL carries share-alike duties for a
  bundled database and GeoNames' CC BY attribution duties; Natural Earth is public domain.

## Consequences

- Maps render offline and deterministically in the app, the CLI and the golden tests; their
  positions differ from Bing or Azure geocoding where names are ambiguous (the most prominent place
  wins without a qualifier).
- The binary grows by about 460 KiB; regenerating the assets needs the Natural Earth GeoJSON files
  locally, never at build time.
- Still open for M22: custom TopoJSON, the unresolved-location list and `geo.resolve`, zoom and
  pan as view state, a fuzz target once report-supplied TopoJSON is parsed (the bundled TSV is
  trusted build input), and goldens.
