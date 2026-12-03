# Natural Earth Offline Geodata

- **Source**: [Natural Earth](https://www.naturalearthdata.com/) (`nvkelso/natural-earth-vector`, `110m_cultural` and `10m_populated_places_simple`)
- **License**: Public Domain (no restrictions on use, modification, or redistribution)
- **Files**:
  - `countries.tsv` — 177 Admin-0 countries & territories (`110m_admin_0_countries`), coordinates quantized to `0.01` degrees
  - `us_states.tsv` — 51 US states & District of Columbia (`110m_admin_1_states_provinces`), coordinates quantized to `0.01` degrees
  - `places.tsv` — Worldwide populated places (`10m_populated_places_simple`), ordered by prominence (`scalerank`, `pop_max`) at `0.01` degree precision
- **Regenerate**: `python3 scripts/geo/build_natural_earth.py --src <dir> --dst crates/pbi-render/assets/geo`
