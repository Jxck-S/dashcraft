# `metadata.sqlitedb` writer fixtures

Fixtures of the `metadata.sqlitedb` writer (`src/metadata/write/`). Every model, name and value
is synthetic, invented for these tests: no Microsoft asset and no real report or data.

## Provenance

Copied from BIcraft (<https://github.com/digorpeptra/BIcraft>, MIT OR Apache-2.0, used under MIT,
Copyright (c) 2026 BIcraft contributors) at commit `688fe948a6b41111b88e6b553aa31bd065201773`,
`crates/metadata/tests/engine/` and `crates/metadata/tests/fixtures/`. See
`THIRD_PARTY_NOTICES.md`.

| File | Origin |
|---|---|
| `<case>.sqlitedb` | Written by Microsoft's Analysis Services engine 17.0.87.18 (as shipped with Power BI Desktop 2.158.1304.0) for a synthetic TMSL model, then extracted from the saved image |
| `<case>.model.bim` | The writer's reading of `<case>.sqlitedb`, checked upstream equal to the model the engine scripts with TOM |
| `<case>.<edit>.request.bim` | An edited model (a metadata-only edit) |
| `<case>.<edit>.expected.bim` | The reading of what the writer wrote for the request (clock `134000000000000000`), checked upstream equal to what the engine scripted after loading the written file |
| `synthetic.sqlitedb` | A small database written by SQLite itself with the engine's table layout (not engine-written) |

The engine files were recorded on 2026-10-14 on Windows (machine locale fr-FR) from the upstream
maintainers' synthetic models. Upstream stored the models as JSON of its own model type; they are
converted here to TMSL database documents (`name`, `compatibilityLevel`, `model`) with the
upstream TMSL writer, and each conversion was checked to read back to the same model. The
original engine inputs (`<case>.bim`) are not copied.

## Cases

| Case | What it covers | Edits |
|---|---|---|
| `objects` | Cultures, translations, perspectives, a calculation group, a KPI, roles, calendars, a field parameter, annotations and extended properties | `add_and_change`, `remove`, `calendars` |
| `sources` | Data sources, query, M and policy-range partitions, a refresh policy, a function, changed properties | `sources` |
| `properties` | Model and column properties, `alternateOf`, an entity partition, a data coverage definition | `aggregations` |
| `variations` | An auto date/time variation | `variation_props`, `variation_rename` |
| `preview` | Compatibility level 1000000: sets and perspective sets, binding infos, analytics AI metadata, excluded artifacts, a metadata access policy, Direct Lake indexing behaviours, a DirectQuery entity partition over a shared expression | `preview_change`, `preview_remove` |

## Notes

- Role members are Windows principals given by well-known SID (`S-1-1-0`, `S-1-5-18`,
  `S-1-5-32-544`, `S-1-5-32-545`); the engine resolved their names in the machine's language,
  which is what the files hold.
- Data-source secrets (connection strings, passwords, credentials) are fake values, stored
  encrypted by the engine with a private instance key that no longer exists. The writer keeps them
  byte for byte and never shows them in the model.
- The `Provenance` annotation value of the `preview` case was edited in place, with the same byte
  length, in every `preview*` file (upstream once, and here to read `Fixture: synthetic model …`);
  nothing else in the recorded files changed.
