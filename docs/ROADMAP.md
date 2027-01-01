# Roadmap

Milestones M0–M5 and their work items. Fixtures and their expected values are described in [AGENTS.md §7](../AGENTS.md#fixtures-and-expected-values). Architecture decisions are in [`docs/adr/`](adr/).

**Gate:** Phase 1 (Data Explorer) is tagged `v0.1.0` after M2, before Phase 2 (Report Renderer) work is merged. Phase 2 (M3–M4 plus M5 formats and docs) ships as `v0.2.0`, the work after it through DESKTOP-PLAN M6–M9 as `v0.3.0`, the next wave (Excel data, report authoring, the first M10 modeling editors) as `v0.4.0`, the first Format pane slice with the M10.3 column editor as `v0.5.0`, the completed M10 modeling core as `v0.6.0`, the completed M11 advanced modeling and security as `v0.7.0`, and Phases 1 and 2 of the BIcraft port (PBIX writing, merge, templates, Best Practice Analyzer, visuals, functions, engine scale) as `v0.8.0` ([CHANGELOG](../CHANGELOG.md)).

Legend: `[x]` done, `[ ]` not done. Item IDs match the work-tracking IDs used in sessions.

## Releases

| Release | Scope | State |
|---|---|---|
| v0.1.0 (2026-10-21) | Phase 1, Data Explorer: readers, model tree, M and DAX engines, data grid, exports, linter, CLI | Released |
| v0.2.0 (2026-10-22) | Phase 2, Report Renderer: visual queries, built-in visuals, SVG/PNG output, `render`, golden-image tooling, interactive canvas in a Power BI Desktop-style app. M5: the remaining [FORMATS.md](../FORMATS.md) formats, docs, installers and the release workflow ([docs/packaging.md](packaging.md)) | Released; installers are unsigned until signing certificates exist |
| v0.3.0 (2026-11-12) | The work below: command registry, automation and MCP, opt-in AI, the app on the registry, more visuals and engine features; [DESKTOP-PLAN](DESKTOP-PLAN.md) M6 (editable document state and save), M7 (language services, formula bar, `dashcraft lsp`), M8 (recovery, external changes, semantic diff) and M9 (reading-view parity) | Released; installers unsigned; M8's [A6 evidence](accessibility/m8-recovery-and-compare.md) is tracked separately |
| v0.4.0 (2026-12-11) | Excel (`.xlsx`) ingestion and the Power Query Applied Steps preview; report canvas authoring and Build Visual field wells; the column properties and relationship editors (first [M10](DESKTOP-PLAN.md#m10-modeling-core) slice); vector PDF export; offline maps and ribbon charts; cultures (`pbi-locale`); memory caps and undo eviction; Parquet and PBIP file-name hardening; DataFusion 55.3 and Tauri 2.13; hardened CI and the `dev` branch | Released; installers unsigned |
| v0.5.0 (2026-12-14) | The first [M19](DESKTOP-PLAN.md#m19-format-pane-and-visual-property-descriptors) Format pane slice (101 formatting properties for 13 visual types, editable Visual and General tabs); the M10.3 column editor (calculated-column data types, format presets, hidden); resvg/usvg 0.51, ureq 3.6, walkdir 3, read-fonts 0.46 | Released; installers unsigned |
| v0.6.0 (2026-12-18) | [M10](DESKTOP-PLAN.md#m10-modeling-core) modeling core, complete: new columns, measures and tables from the formula bar, Enter data, Mark as date table, formats, dynamic format strings and KPIs, hierarchies and folders, the relationships editor with Autodetect, Model view layouts, groups and bins, auto date/time, Table view editing, dependency-aware delete and the linter after edits; 149 registry commands | Released; installers unsigned; M10's accessibility criterion deferred, GT-4/GT-6 recordings pending |
| v0.7.0 (2026-12-22) | [M11](DESKTOP-PLAN.md#m11-advanced-modeling-and-security) advanced modeling and security, complete: calculation groups and items, field and what-if parameters, roles with DAX or rule filters, cross-table RLS and object-level security, perspectives, translations and cultures, Q&A synonyms, user-defined functions, model settings, self-referencing relationships decided from Desktop; 183 registry commands; Tauri 2.13.1, read-fonts 0.47, rusqlite 0.44 | Released; installers unsigned; M11's A6 screen-reader journeys are a follow-up |
| v0.8.0 (2026-12-29) | [BIcraft port](#bicraft-port-and-platform-expansion-adr-0031) Phases 1 and 2 ([ADR-0031](adr/0031-bicraft-port-and-platform-expansion.md)): PBIX and PBIT writing with data (XPress9 and VertiPaq encoders, ABF and `metadata.sqlitedb` writers; Desktop 2.161 opens the results), three-way merge and a git merge driver, 13 report templates, Microsoft's 71 Best Practice Analyzer rules, decomposition tree, Gantt, key influencers and 14 DashCraft visual types, 368 DAX and 493 M functions, parallel DAX scans; 188 registry commands; quick-xml 0.43, zbus 5.19.2 (RustSec fixes) | Released; installers unsigned; PBIX data paths ship under the owner's risk acceptance ([ADR-0032](adr/0032-legal-risk-acceptance.md)) |
| Unreleased | Work in `dev` after v0.8.0 ([CHANGELOG.md](../CHANGELOG.md) `[Unreleased]`) | Not tagged yet |

### In v0.8.0

| Theme | What landed |
|---|---|
| PBIX and PBIT writing (waves 1, 2a, 2b) | XPress9 encoder and `DataModel` writer (Desktop's bytes on the committed samples); new `pbi-pbix`: PBIT, a PBIX repacked around its own `DataModel` (model edits and stale calculated values written again), a thin PBIX as an Analysis Services live connection; `convert.pbix` mode `full` builds a PBIX with new data (VertiPaq encoders, ABF and `metadata.sqlitedb` writers); Desktop 2.161 opens the full Acme Outfitters PBIX with all 649 ground-truth cases equivalent |
| Merge and templates (waves 3, 4) | `merge.file` three-way merges TMDL, `model.bim` and PBIR files by object, `dashcraft merge-driver` for git; `template.list`/`template.apply` write 13 PBIP report templates on synthetic data |
| Best Practice Analyzer (wave 5) | `model.analyze` and `dashcraft analyze`: Microsoft's 71 rules (bundled unmodified, MIT) and rule files in the same format, with severity, category and rule filters |
| Visuals (waves 6a, 6b) | Decomposition tree, Gantt and a key influencers frame; 14 DashCraft visual types (`dashcraftSpec`, histogram, bullet, box and violin, dumbbell and slope, …) drawn natively, which Desktop shows as placeholders |
| Functions (wave 7) | 69 DAX functions (299 → 368; 717 of 717 `dax-functions` cases equal to Desktop 2.161) and 102 M library functions (388 → 493) |
| Engine scale (wave 8) | Parallel scans and a typed `SUMX`/`AVERAGEX` kernel for tables of 262,144 rows or more (P18, 10M rows: 417 → about 45 ms) |
### In v0.7.0

| Theme | What landed |
|---|---|
| Calculation groups (M11.1) | `model.calcGroup.create`/`get`/`update`/`delete`, `model.calcItem.create`/`update`/`delete`/`move`: groups in Desktop's shape, precedence, selection expressions, items and their format string expressions, recalculated without a refresh |
| Parameters (M11.2, M11.3) | Field parameters (`model.fieldParameter.create`/`get`/`update`): visuals query the selected fields; numeric range parameters (`model.whatIf.create`/`get`/`update`) with single value sliders (`canvas.setRange`); `GENERATESERIES` steps as Desktop adds them |
| Security (M11.4, M11.5) | Roles (`security.role.create`/`update`/`delete`/`setTablePermission`) with DAX or rule-built filters, cross-table RLS that sees only the rows each role allows; object-level security (`security.role.setObjectPermission`) hiding tables and columns under View as |
| Perspectives, translations, synonyms (M11.6, M11.7, M11.8) | `model.perspectives`, `model.perspective.create`/`update`/`delete`; `model.cultures`, `model.culture.create`/`delete`, `model.translation.set` with translated captions in the Data pane and visuals; `model.synonyms`/`model.synonyms.set` edit Q&A linguistic metadata losslessly |
| Functions and settings (M11.9, M11.10, M11.11) | User-defined model functions (`model.function.create`/`update`/`delete`, `functions.tmdl`); model settings (`model.settings.get`/`update`: discourage implicit measures, compatibility level, culture, locale for import); self-referencing relationships refused as in Desktop (ground truth `model-edits`) |
| Acceptance | Acme gains the OLS role `Customer Privacy` and the culture `de-DE`; byte-identical TMDL after adding and removing each new object kind; calculation groups, RLS and OLS match Power BI Desktop 2.161 (`acme-calcgroup-rls`, 32 cases); accessibility A1–A5 of the new editors |

### In v0.6.0

| Theme | What landed |
|---|---|
| Create (M10.2, M10.3, M10.4) | **New column**, **New measure** and **New table** from the formula bar (`model.column.create`, `model.measure.create`, `model.table.create`), typed from their DAX when no data is loaded (`pbi_dax::static_scalar_type`); **Enter data** and **Edit data** (`model.enterData`, `.get`, `.update`; M `Binary.Decompress`); **Mark as date table** with Desktop's checks (`model.table.markAsDate`); a measure's home table (`model.measure.move`) |
| Properties and formats (M10.3, M10.4, M10.5) | Desktop's Formatting controls for measures and columns (`model.format.catalog`, `model.format.describe`, `format` of the update commands), dynamic format strings in the formula bar, KPIs (`model.measure.kpi.get`/`set`); source-column type conversion; hierarchy and level edits (`model.hierarchy.update`), nested `A\B` display folders, multi-select edits |
| Relationships and Model view (M10.6, M10.7) | Autodetect (`model.relationship.detect`), cardinality checked against the loaded data, *Apply security filter in both directions*; Model view layouts saved to `diagramLayout.json` in Desktop's shape (`model.diagram`, `model.diagram.update`), dragging, layout tabs, relationships by dropping a column on a column, the Model explorer (`model.explorer`) |
| Groups, dates and Table view (M10.8, M10.9, M10.10) | List groups and bins as Desktop stores them (`model.group.create`, `update`, `get`); auto date/time local date tables (`model.autoDateTime.get`/`set`); Table view column menus, Column and Table tools, filtered-row statistics (`data.columnStats` `filter`) |
| Delete and lint (M10.1, M10.11) | Dry runs list every dependent by kind, cascading calculated-column delete, one confirmation in the app; LINT021–LINT023 and `doc.lint` re-run after each edit (Problems tab) |
| Acceptance | `crates/pbi-ops/tests/rebuild.rs` recreates the Acme Outfitters model through 76 registry commands (values, `expected.json`, TMDL byte for byte apart from 4 listed differences); perf scenario `P25` (calculated column over 1M rows, 258 ms of 500) |

### In v0.5.0

| Theme | What landed |
|---|---|
| Format pane (M19 slice 1) | A catalog of 101 formatting property descriptors for 13 visual types (`pbi_pbir::format_catalog`, `pbi_render::formatting`), all drawn by the renderer; `report.visual.{formatCatalog,setProperty,resetProperty}` as undoable edits saved into PBIR (including `visualContainerObjects`); editable Visual and General tabs with search, typed editors, theme colors, bundled fonts and per-property Reset; perf scenario `P24` |
| Column editor (M10.3) | The Properties pane edits calculated-column data types, format presets and the hidden state through undoable registry edits |
| Dependencies | resvg and usvg 0.51 (PNGs byte-identical), ureq 3.6 (rustls on aws-lc-rs), walkdir 3, read-fonts 0.46, Svelte 5.60 |

### In v0.4.0

| Theme | What landed |
|---|---|
| Excel and Power Query | A hardened pure-Rust `.xlsx` reader, `Excel.Workbook` in M and `data.inspectXlsx` / `data.loadXlsx`; `m.preview` and the Power Query Editor's **Applied Steps** with a bounded data preview per step (parts of [M14](DESKTOP-PLAN.md#m14-power-query-editor-core) and [M16](DESKTOP-PLAN.md#m16-get-data-local-connectors-and-m-library)) |
| Report authoring | Add, delete, retype, move and resize visuals on the canvas (keyboard included), Build Visual field wells, page add, rename and delete, saved into PBIR (`report.visual.*`, `report.page.*`; part of [M18](DESKTOP-PLAN.md#m18-report-authoring-canvas-pages-and-pbir-creation)) |
| Modeling editors (M10 slice) | Column properties (sort by column, summarize by, data category, key) and Manage relationships with `model.relationship.validate`, with Power BI Desktop's checks; lint rules `LINT019` and `LINT020` |
| Export and visuals | Deterministic, searchable vector PDF export (`export.pdf`, `render --pdf`); offline Natural Earth maps (`map`, `filledMap`, `shapeMap`, `azureMap`, [ADR-0021](adr/0021-offline-geodata.md)) and `ribbonChart` |
| Cultures | The layer-0 `pbi-locale` crate: 39 cultures for formatting, parsing, casing and collation in DAX, M and the renderer ([ADR-0017](adr/0017-cultures-and-regional-settings.md)) |
| Engine | Live memory accounting, DAX memory budgets and oldest-undo eviction under a session memory cap; shared visibility memo; `P18` (10M-row DAX) and `P23` perf scenarios; hardened `Parquet.Document`; OS-safe PBIP/TMDL file names |
| Dependencies and CI | DataFusion 55.3, Arrow 59.3, resvg 0.50, Tauri 2.13; actions pinned by SHA, `actionlint`, a fuzz-target check, the `CI gate` and the `dev` integration branch ([ci.md](ci.md)) |

### In v0.3.0

| Theme | What landed |
|---|---|
| Editing and save (M6) | One revisioned document state, atomic undoable edits through the registry (CLI, RPC, MCP, app), Save and Save As PBIP in Power BI Desktop's TMDL form ([ADR-0012](adr/0012-revisioned-document-state.md) to [ADR-0015](adr/0015-accessibility-target.md)) |
| Language foundation (M7) | DAX, M and TMDL language services and formatters, the formula bar with IntelliSense and Desktop's editor keys, `dashcraft lsp` |
| Recovery and external changes (M8) | Auto recovery journals, external-change detection with Reload, Keep mine and Compare, `doc.diff` and File → Compare |
| Reading-view parity (M9) | Highlighting, drill, report-page tooltips, drillthrough, bookmarks, synced, range and relative-date slicers, visual header and context menus, report measures and images, query reduction, saving the reading state |
| Command registry | `pbi-ops` ([ADR-0007](adr/0007-command-registry.md)): 60 typed commands (including measure create, update and delete, object dependents, measure editing, DAX-aware rename, descriptions, visual move and resize, grouped document edits and history) plus 9 opt-in `ai.*` commands, with JSON Schemas for parameters and results, a workspace of open documents, cancellation, progress events and a path policy; catalog in [docs/COMMANDS.md](COMMANDS.md) |
| Automation | `dashcraft commands`, `run` (one command or a `--batch` file), `serve --stdio` (JSON-RPC 2.0 lines) and `mcp`, a Model Context Protocol server that offers the agent-safe commands as tools inside read/write roots ([docs/MCP.md](MCP.md)) |
| Opt-in AI | `pbi-ai` ([ADR-0008](adr/0008-ai-layer.md), [docs/AI.md](AI.md)), off by default: explain a measure, and suggest a measure (parsed and optionally evaluated locally, never applied), through OpenAI-compatible, Azure OpenAI or Ollama providers, only after a recorded consent per provider, capability and data class; `ai.preview` shows the exact request; keys only in the OS keychain (or `DASHCRAFT_AI_API_KEY`). CLI: `ai login`/`logout`. App: Options → AI, a consent dialog showing the exact request, **Explain with AI**, **Suggest a measure** |
| App on the registry | The desktop app runs every domain operation through one `ops_execute` IPC command → `Registry::execute`, the same commands as `run`, `serve` and MCP, with a TypeScript client generated from the schemas; File → Export writes a PBIP project or PBIT template |
| Performance | `cargo xtask perf`: 8 scenarios with budgets and a per-machine baseline, all within target ([perf.md](perf.md)). A per-visual render cache and DAX fast paths took a 50,000-row table scroll step from 25.6 ms to under 1 ms and its cold first render from 13.6 s to about 0.1 s |
| Name | DashCraft ([ADR-0009](adr/0009-naming-dashcraft.md)): `dashcraft` binary, app `dashcraft-app` (identifier `io.github.jxck-s.dashcraft`), `DASHCRAFT_*` variables, [NOTICE](../NOTICE); no aliases under the former name ([ADR-0010](adr/0010-dashcraft-everywhere.md)) |
| Visuals | `scatterChart`, `funnel`, `gauge`, `treemap` and `waterfallChart` replace their placeholders; conditional formatting of tables, matrices and chart colors; dynamic format strings per cell |
| Engine | Calculation groups; many-to-many (limited) relationships; row-level security "View as" (roles and user) with the `security.roles` / `security.viewAs` commands and the app's Modeling → View as dialog |
| DAX | Library grown from 218 to 294 functions (logarithms, trigonometry, statistical distributions, `YEARFRAC`, `NETWORKDAYS`, bit functions, …) |
| Fixes | `kpi` uses `TrendLine` as its trend axis; matrix levels follow sort-by columns; one-to-one relationships relate unmatched rows to the blank row; TMDL ↔ TMSL conversion keeps dynamic format strings; the people transform accepts plain name lists |
| Fixtures | The synthetic Acme Outfitters example (PBIP, CSVs, blob map, expected values computed independently in Python) and MIT-licensed Microsoft sample reports replace the previous fixtures; render snapshots of every example page ([DEVELOPMENT.md](DEVELOPMENT.md#test-data)) |
| Repository guards | `.gitignore` refuses `*.pbix`, `*.pbit` and `*.abf` outside the committed samples and fuzz seeds; `cargo xtask layers` enforces the crate layers in CI |

Where each area stands against Power BI Desktop, scored 0–5: [GAPS.md](GAPS.md#summary). The milestones after M5 (M6 to M31): [DESKTOP-PLAN.md](DESKTOP-PLAN.md#summary-table).

## M0: Foundation

- [x] `m0-scaffold`: git repository; Cargo workspace with all crate stubs; pre-declared `[workspace.dependencies]`; `rust-toolchain.toml` (1.99.1, with rustfmt and clippy); `.gitignore`; `cargo build` is green.
- [x] `m0-fixtures`: `reference/` fixture root (now the synthetic Acme Outfitters example with its CSVs, `blob-map.json` and expected values, and MIT-licensed Microsoft sample reports); optional data gitignored; `reference/README.md`; `DASHCRAFT_REFERENCE` override.
- [x] `m0-docs`: ADR-0001 to ADR-0005 (including license research), `FORMATS.md`, `README.md`, `THIRD_PARTY_NOTICES.md`, `.github/copilot-instructions.md`, this roadmap.
- [x] `m0-ci`: GitHub Actions matrix (macOS arm64, Windows x64, Ubuntu): `cargo fmt --check`, `clippy -D warnings`, `cargo test`; app build job; `cargo-deny`; a release job stub with signing gated on secrets.

## M1: Readers, model, CLI inspect, explorer shell

- [x] `m1-model`: `pbi-model` TOM-like semantic model (tables, columns, measures, calculated columns and tables, M or calculated partitions, relationships, expressions and parameters, annotations, `lineageTag`, descriptions, unknown properties); report AST; `Document` with `Command` apply/undo and change events.
- [x] `m1-tmdl`: lossless TMDL lexer → CST → model, and a writer; byte-identical round-trip on every fixture `.tmdl`; multi-line M and DAX, `///` descriptions, `ref`, `meta`.
- [x] `m1-tmsl`: TMSL (`model.bim`, PBIT `DataModelSchema` UTF-16LE) ↔ model, with unknown-field preservation.
- [x] `m1-pbir`: PBIR serde types with `extra` for unknown fields; semantic-query expression types; JSON value-equality round-trip on every fixture JSON; PBIR-Legacy and PBIX `Layout` readers; optional validation against vendored Microsoft schemas.
- [x] `m1-containers`: `Container` trait (folder, ZIP) with zip-slip and symlink guards and caps on size, entry count and compression ratio; content-based detection for every supported format; tests with malicious ZIPs.
- [x] `m1-core`: content-based detection; safe containers (caps on size, entry count and compression ratio; zip-slip guard); readers for PBIP (`byPath`, and `byConnection` shown as remote), `.platform`, `.pbism`, `.pbi/localSettings.json`, `diagramLayout.json`, PBIT, PBIX phase 1a (listing, report, theme, `Version`), `.pbids`, `.bim`, standalone TMDL folder. Done in `pbi-core::reader` (`open_path`/`open_bytes` → `OpenedDocument`), plus PBIX/`.abf` schema through `pbi-vertipaq`, secret redaction, and the save groundwork `save_as_pbip` / `export_pbit` (the "PBIT exported from them" acceptance fixture is produced in `crates/pbi-core/tests/readers.rs`).
- [x] `m1-cli`: `dashcraft inspect <path> [--json]` lists every table, column, measure, relationship, page and visual; `dashcraft open <path>`; `insta` snapshot tests over all fixtures.
- [x] `m1-app-scaffold`: `app/` Tauri 2 + Svelte 5 + TypeScript + Vite; `dashcraft-app` in workspace members (not default-members); `tauri-specta` typed IPC; dialog plugin; drag-drop and CLI-argument plumbing; three-pane layout shell.
- [x] `m1-app`: open by dialog, drag-drop or CLI; model tree; report outline; properties pane (display name, with the source name in a tooltip); `byConnection` shown as remote.

## M2: Engines, grid, exports, linter → `v0.1.0`

- [x] `m2-m-parser`: full M grammar (`let`/`in`, `each`, typed function literals, records, lists, field and item access including `{[Name=…]}`, `??`, `meta`, `#table`, `#"quoted"` identifiers, operators, comments); spans and error recovery.
- [x] `m2-m-eval`: lazy evaluator and value model (Arrow-backed tables); the stdlib subset used by the fixtures (`Text.*`, `List.*`, `Table.*`, `Csv.Document`, `AzureStorage.Blobs` through a local `BlobResolver`, `DateTimeZone.*`); parameters; clear unsupported-function errors with a "Load CSV manually…" fallback.
- [x] `m2-dax-parser`: full DAX grammar (`VAR`/`RETURN`, table constructors, operators and precedence, quoted table refs, column and measure refs); spans and errors.
- [x] `m2-engine`: Arrow columnar store; relationship index (single and both directions); filter-context propagation; DataFusion registration; async + cancellation API.
- [x] `m2-dax-eval`: filter context, row context, context transition, `BLANK` semantics; `IF`, `ISEMPTY`, `RELATEDTABLE`, `COUNTROWS`, `SELECTCOLUMNS`, `FILTER`, `SUMMARIZE`, `ALL`, `EXCEPT`, `DISTINCTCOUNTNOBLANK`, `CALCULATE`, `DIVIDE`, `MAX`; unsupported functions produce a warning with the DAX text and never panic.
- [x] `m2-refresh`: `pbi-session` refresh in dependency order (M partitions → calculated columns → calculated tables). Acceptance: the example's row counts and measure values ([acceptance values](#acceptance-values)).
- [x] `m2-grid`: virtualized, sortable grid with column stats; backend paging over Arrow.
- [x] `m2-export`: table → CSV/Parquet; model → JSON/Markdown (including `///` descriptions); `dashcraft export`.
- [x] `m2-lint`: broken-reference linter (projections, `queryRef`, filters, `sortDefinition` vs model); `dashcraft lint` exits non-zero on errors.
- [x] `m2-people`: "parse people field" transform for Python-repr lists of names (`'` or `"` quoting).
- [x] `m2-release`: all of M2 green on CI; README and FORMATS updated; tag `v0.1.0`.

## M3: PBIX data (VertiPaq), hardening

- [x] `m3-xpress9`: clean-room XPress9 decoder ([ADR-0003](adr/0003-vertipaq-xpress9-cleanroom.md)); known-good blob tests (synthetic vectors and a real PBIX `DataModel`).
- [x] `m3-abf`: ABF header, backup log and virtual directory; extract `metadata.sqlitedb` (`rusqlite`, bundled); schema → model.
- [x] `m3-vertipaq`: IDF bit-pack/RLE segments, dictionaries (including compressed string dictionaries), HIDX → Arrow; cross-checked against independently produced tables (pbixray output) by hash.
- [x] `m3-pbix-data`: PBIX `DataModel` → engine; `.abf`; PBIP `.pbi/cache.abf`; `.vpax` stats; Power Pivot `.xlsx` (stretch).
- [x] `m3-fuzz`: `cargo-fuzz` targets (TMDL, PBIR, M, DAX, ZIP container, XPress9, ABF); scheduled nightly CI job.

## M4: Report renderer

- [x] `m4-theme-layout`: base and custom themes, `ThemeDataColor` ColorId/Percent, FitToPage/FitToWidth, z-order and tab order, `visualContainerObjects`; `cosmic-text` with bundled Selawik.
- [x] `m4-semantic-query`: `queryState`, report/page/visual filters, slicer state and cross-filter → DAX → PBI-shaped DataView; report filters skip visuals with no relationship path. (`pbi_render::query`, `pbi_render::dataview`; role mapping, filter matrix and gaps in the `query` module docs.)
- [x] `m4-dax-expand`: every function the acceptance criteria name (`SUM`, `COUNTROWS`, `DISTINCTCOUNT`, `CALCULATE`, `DIVIDE`, `FILTER`, `RELATEDTABLE`, `COUNTBLANK`, `IF`, `FORMAT`, `MAX`, `ISBLANK`, `ALL`, `EXCEPT`), each with a unit test; `FORMAT` strings from `formatString`.
- [x] `m4-visuals`: textbox, shape, actionButton, cardVisual and card, slicer, tableEx, pivotTable, pie/donut, clustered bar/column, line, and a placeholder → scene graph → SVG; cardVisual inner-border and label-clipping quirks. Split into:
  - [x] `m4-visuals-basics`: textbox, shapes, buttons and navigators, cards (new, legacy, multi-row, KPI), error and placeholder states, page orchestration.
  - [x] `m4-visuals-grids`: slicers (dropdown, list, tiles, range) with the popup API, table, matrix.
  - [x] `m4-visuals-charts`: pie/donut, clustered/stacked/100% bar and column, line/area, combos; axes, legends, labels, scrolling, hit ids.
- [x] `m4-png`: `dashcraft render <file> --page <name> --png out.png` through `resvg`; optional golden SSIM against local service exports in `reference/golden/` (per-region SSIM ≥ 0.85; [VISUALS.md](VISUALS.md#golden-image-comparison)); render snapshots and card values asserted on the rendered example pages.
- [x] `m4-derived-columns`: `pbi-session` derived-column API (people parsing, DAX expressions, arrays) visible to DAX, SQL, the grid and exports, re-applied after refresh; the app uses it.
- [x] `m4-desktop-shell`: app shell matching Power BI Desktop's layout, ribbon, view rail (Report, Table, Model, DAX query, TMDL), panes and status bar, read-only; Fluent UI icons and Selawik.
- [x] `m4-interactive`: app canvas with SVG display, hit-testing, slicers, `visualInteractions` cross-filter, filter pane hidden/locked flags, page navigation, action buttons ([ADR-0006](adr/0006-interaction-state.md)).

## M5: Polish and ship

- [x] `m5-formats-ext`: `.rdl` outline, `.pq`/`.pqt`, dataflow `model.json`, `.pbiviz` metadata (never executed), `.mez`/`.pqx` listing.
- [x] `m5-csv-safe`: opt-in CSV formula-injection guard (`--excel-safe`, `CsvExportOptions::escape_formulas`).
- [x] `m5-packaging`: Tauri bundles (dmg/msi/AppImage) and a release workflow. Signing is blocked until certificates and secrets are provided.
- [x] `m5-docs`: final README (format notes, supported-visuals matrix, DAX and M coverage), `FORMATS.md`, [CLI.md](CLI.md), [USER-GUIDE.md](USER-GUIDE.md), [VISUALS.md](VISUALS.md), [ARCHITECTURE.md](ARCHITECTURE.md), changelog for `v0.2.0`.

## After v0.2.0 (released in v0.3.0)

- [x] `perf-budgets`: `cargo xtask perf` (P01–P08) and `cargo xtask layers`; all eight scenarios within target after the render cache and the DAX fast paths ([perf.md](perf.md)).
- [x] `ops-registry`: command registry `pbi-ops` ([ADR-0007](adr/0007-command-registry.md)) with `commands`, `run`, `serve`.
- [x] `mcp`: `dashcraft mcp`, the agent-safe commands as MCP tools ([MCP.md](MCP.md)).
- [x] `ai-layer`: opt-in `pbi-ai` ([ADR-0008](adr/0008-ai-layer.md), [AI.md](AI.md)) and its CLI wiring.
- [x] `app-on-registry`: the app runs every domain operation through the registry.
- [x] `rebrand-dashcraft`: product name DashCraft, `dashcraft` binary, `DASHCRAFT_*` variables, identifier `io.github.jxck-s.dashcraft`, `NOTICE` ([ADR-0009](adr/0009-naming-dashcraft.md)).
- [x] `visuals-more`: `scatterChart`, `funnel`, `gauge`, `treemap` and `waterfallChart` instead of placeholders, with hit ids and tooltips ([VISUALS.md](VISUALS.md)).
- [x] `engine-model-features`: calculation groups, many-to-many (limited) relationships and row-level security "View as" in `pbi-session`; the `security.roles` / `security.viewAs` commands and the app's Modeling → View as dialog.
- [x] `dax-library`: 218 → 294 DAX functions ([FUNCTIONS.md](../crates/pbi-dax/FUNCTIONS.md)).
- [x] `ai-in-app`: Options → AI, the consent dialog, Explain with AI and Suggest a measure in the desktop app ([AI.md](AI.md#in-the-desktop-app)).
- [x] `conditional-formatting`: conditional formatting of tables, matrices and chart colors, and dynamic format strings per cell ([VISUALS.md](VISUALS.md#conditional-formatting)).

## Next

The work after M5 is planned as milestones M6 to M31 in [DESKTOP-PLAN.md](DESKTOP-PLAN.md): the
end-to-end plan to a Power BI Desktop equivalent, with steps, acceptance criteria, dependencies,
the ADRs to write first and what is blocked on a human. M27 to M30 are optional and not needed
for 1.0.

- [x] [M6](DESKTOP-PLAN.md#m6-editable-document-state-and-save): editable document state and save (one revisioned state, atomic undoable edits through the registry and MCP, Save/Save As PBIP). Complete; the screen-reader runs (A6) run in CI ([ADR-0030](adr/0030-screen-readers-in-ci.md)).
- [x] [M7](DESKTOP-PLAN.md#m7-language-foundation): language foundation. DAX language service (`dax.diagnostics`, `dax.signatureHelp`, `dax.hover`, `dax.complete`, `dax.tokens`, `dax.references`, M7.1) and formatter (`dax.format`, M7.2); M language service and formatter on Power BI Desktop's M library catalog, with the library grown to 384 of Desktop's 941 functions and checked against its mashup engine (`m.diagnostics`, `m.hover`, `m.signatureHelp`, `m.complete`, `m.format`, M7.3); TMDL language service and formatter checked against Microsoft's TMDL reader (`tmdl.diagnostics`, `tmdl.complete`, `tmdl.hover`, `tmdl.format`, M7.4); formula bar IntelliSense with Desktop's formula editor keys (M7.5); `dashcraft lsp` for external editors (M7.6). Complete; the screen-reader runs (A6) run in CI ([ADR-0030](adr/0030-screen-readers-in-ci.md)).
- [x] [M8](DESKTOP-PLAN.md#m8-recovery-external-changes-and-semantic-diff): recovery, external changes and semantic diff. Complete; the per-edit recovery journal replaces the planned interval-based journal, and A6 passes under [ADR-0030](adr/0030-screen-readers-in-ci.md).
- [ ] [M9](DESKTOP-PLAN.md#m9-reading-view-parity): M9.1–M9.11 feature work shipped (highlight, drill, drillthrough, bookmarks, tooltip pages, synced and range slicers, header menus, images); milestone acceptance remains open for the M9-specific A6 screen-reader journey (DESKTOP-PLAN acceptance criterion 6).
- [x] [M10](DESKTOP-PLAN.md#m10-modeling-core): modeling core. Complete and released in `v0.6.0` (#115, #150, #161–#174): calculated tables, columns and measures from the formula bar, Enter data and Edit data, Mark as date table, column and measure properties with format presets, dynamic format strings and KPIs, a measure's home table, hierarchies and nested display folders, the relationships editor with ambiguity and cardinality checks and autodetect, Model view layouts and the Model explorer, groups and bins, auto date/time, Table view editing, dependency-aware delete and the linter after edits. Acceptance: the rebuild test recreates the Acme model through 76 registry commands (`crates/pbi-ops/tests/rebuild.rs`); P25 (calculated column over 1M rows) 258 ms of its 500 ms target, P09 47.1 ms of 50. The accessibility checklist (criterion 7; [A1–A5 of the first slice](accessibility/m10-modeling.md)) is deferred, and the GT-4 and GT-6 checks of criterion 8 wait on Desktop recordings.
- [x] [M11](DESKTOP-PLAN.md#m11-advanced-modeling-and-security): advanced modeling and security. Complete and released in `v0.7.0` (#179–#190): calculation groups and items, field and what-if parameters, roles with DAX or rule filters, cross-table RLS and object-level security, perspectives, cultures and translations, Q&A synonyms, user-defined functions, model settings, and self-referencing relationships decided from Desktop (still refused). Acceptance: `Time Calc` recreated byte-identical through commands; the Acme example gains the OLS role `Customer Privacy` and the culture `de-DE` next to the `Sales Metric` field parameter; every Acme TMDL file stays byte-identical after adding and removing each new object kind (`crates/pbi-ops/tests/save.rs`); calculation groups, RLS and OLS match Power BI Desktop 2.161 (ground truth `acme-calcgroup-rls`, 32 cases); A1–A5 pass for the new editors ([m11-advanced-modeling.md](accessibility/m11-advanced-modeling.md)), A6 (screen-reader journeys through them) is a follow-up.
- [ ] [M12](DESKTOP-PLAN.md#m12-dax-and-tmdl-authoring-views): DAX and TMDL authoring views (DAX query view and TMDL view editing, dependency views, quick measures).
- [ ] [M13](DESKTOP-PLAN.md#m13-dax-engine-parity): DAX engine parity (pinned DAX inventory, remaining functions, visual calculations, differential testing; independent).
- [ ] [M14](DESKTOP-PLAN.md#m14-power-query-editor-core): Power Query Editor core (feature matrix, applied steps, preview, profiling, core transforms, Close & Apply).
- [ ] [M15](DESKTOP-PLAN.md#m15-power-query-transform-parity): Power Query transform parity (all transforms, fuzzy merge and grouping, Column from Examples, query diagnostics).
- [ ] [M16](DESKTOP-PLAN.md#m16-get-data-local-connectors-and-m-library): Get Data, local connectors and M library (CSV, Excel, JSON, XML, Parquet, folders; privacy levels; cultures).
- [ ] [M17](DESKTOP-PLAN.md#m17-data-engine-at-scale): data engine at scale (compressed multithreaded storage, 10M+ rows, data cache, incremental refresh, aggregations).
- [ ] [M18](DESKTOP-PLAN.md#m18-report-authoring-canvas-pages-and-pbir-creation): report authoring: canvas, pages and PBIR creation.
- [ ] [M19](DESKTOP-PLAN.md#m19-format-pane-and-visual-property-descriptors): Format pane and visual property descriptors.
  - Slice 1 (in progress, not ticked): property catalog of 101 descriptors for 13 visual types (all 101 implemented; 321 for 27 types with DashCraft's own visual types, BIcraft port wave 6b; the visual header app-drawn; part of M19.1/M19.2), `report.visual.{formatCatalog,setProperty,resetProperty}`, editable Visual and General tabs (part of M19.3, no page or report formatting yet), behaviour tests per family (part of M19.6). Accessibility A1–A5 checked on Windows (`scripts/app-checks/format-pane-a11y.mjs`, [m19-format-pane.md](accessibility/m19-format-pane.md)); perf P24 `format-property-rerender`. Open: other visual types, page and report formatting, per-category colors, `fx` dialogs, format painter, the A6 screen-reader run, the Desktop-open check (GT-6).
- [ ] [M20](DESKTOP-PLAN.md#m20-report-authoring-filters-interactions-bookmarks-themes-mobile): report authoring: filters, interactions, bookmarks, themes, mobile layout, visual calculations.
- [ ] [M21](DESKTOP-PLAN.md#m21-standard-visuals-completeness): standard visuals completeness (ribbon chart, Analytics pane, small multiples, newer slicers, conditional formatting).
- [ ] [M22](DESKTOP-PLAN.md#m22-maps-and-geodata): maps and geodata (offline).
- [ ] [M23](DESKTOP-PLAN.md#m23-statistical-visuals-qa-and-insights): statistical visuals, offline Q&A and Analyze insights (local).
- [ ] [M24](DESKTOP-PLAN.md#m24-desktop-shell-ribbon-settings-performance-analyzer-and-documents): Desktop shell (ribbon, Options, Performance analyzer, Optimize, documents, export, opt-in update checks).
- [ ] [M25](DESKTOP-PLAN.md#m25-accessibility-and-localization): accessibility and localization.
- [ ] [M26](DESKTOP-PLAN.md#m26-file-formats-and-desktop-interoperability): file formats and Desktop interoperability (output contract verified, PBIT parity, upgrades, sensitivity-label preservation).
- [ ] [M27](DESKTOP-PLAN.md#m27-pbix-writing-optional): PBIX writing (in scope under [ADR-0031](adr/0031-bicraft-port-and-platform-expansion.md): ported from BIcraft; the owner accepts the risk of ADR-0003's legal questions in [ADR-0032](adr/0032-legal-risk-acceptance.md)).
- [ ] [M28](DESKTOP-PLAN.md#m28-ai-assisted-editing-optional): AI-assisted editing (optional).
- [ ] [M29](DESKTOP-PLAN.md#m29-custom-visuals-sandbox-optional): custom visuals sandbox (optional, ADR-gated).
- [ ] [M30](DESKTOP-PLAN.md#m30-online-integration-optional): online integration: network connectors and the service (in scope under ADR-0031, extended with an own server and Microsoft Fabric).
- [ ] [M31](DESKTOP-PLAN.md#m31-verification-and-10): verification and 1.0 (ground truth, goldens, differential suites, accessibility audit, signing, update installs).

### BIcraft port and platform expansion ([ADR-0031](adr/0031-bicraft-port-and-platform-expansion.md))

Playbook: [PORTING-BICRAFT.md](PORTING-BICRAFT.md). Each phase runs in waves of one subsystem, with
attribution from the first copied commit.

- [x] Phase 0: ADR-0031 and the playbook.
- [x] Phase 1: inventory at BIcraft `688fe94` (the baseline); the crate map's † rows confirmed or corrected; a "BIcraft parity" section in [GAPS.md](GAPS.md#13-bicraft-parity) (§13).
- [x] Phase 2: formats and engines, in waves (released in `v0.8.0`):
  - [x] 1. XPress9 encoder and `DataModel` writer in `pbi-vertipaq` (byte-identical to Microsoft's C encoder; Desktop's bytes on the committed samples).
  - [x] 2. PBIX writer. Done (2a): new `pbi-pbix` (PBIT, a PBIX repacked around its own `DataModel`, thin PBIX; `convert.pbix`, `dashcraft convert --to pbix`). Done (2b, part 1): the VertiPaq encoders, the ABF writer and the `metadata.sqlitedb` writer in `pbi-vertipaq`. Done (2b, part 2): a PBIX built with new data (`pbi_vertipaq::datamodel` builder and editor; `convert.pbix` mode `full`, a repack writes model edits; `dashcraft convert --to pbix --full`); Desktop 2.161 opens the full Acme Outfitters PBIX with all 649 ground-truth cases equivalent. Desktop 2.161 also opens an edited repack and a thin PBIX (2026-12-24). Left open: rows in Desktop's compression order; adding or removing calculation items in a repack.
  - [x] 3. Three-way merge (`merge.file`) and a git merge driver (`dashcraft merge-driver`).
  - [x] 4. Report templates: 13 PBIP projects on synthetic data (`template.list`, `template.apply`). The app's File › New gallery comes with the egui app (Phase 3).
  - [x] 5. Best Practice Analyzer: Microsoft's 71 rules and rule files in the same format (`model.analyze`, `dashcraft analyze`).
  - [x] 6. Missing visuals: decomposition tree, key influencers, Gantt and BIcraft's own visuals as built-ins. Done (6a): the decomposition tree, the Gantt and a key influencers frame. Done (6b): BIcraft's own 14 visuals as DashCraft visual types (`dashcraftSpec`, `dashcraftHistogram`, …), which Power BI Desktop shows as placeholders; BIcraft's `bicraft…` ids are not read. Left: tooltips, highlights and cross-filtering on them.
  - [x] 7. DAX and M function gaps. Done (M): 102 M library functions (493 of Desktop's 941), checked against Desktop 2.161. Done (DAX): 69 functions (299 → 368: Excel financial and securities functions, `IS*` tests, `ALLCROSSFILTERED`, `NONVISUAL`, `DETAILROWS`, `ROLLUP`/`ISSUBTOTAL`), 717 of 717 `dax-functions` cases equal to Desktop 2.161. Left: visual calculations, `INFO.VIEW.*`, calendar-based time intelligence (week functions).
  - [x] 8. Engine scale, only with a measured gain: parallel scans and a typed `SUMX`/`AVERAGEX` kernel (P18, 10M rows: 417 → 44–48 ms, within its 200 ms target). Not ported, no measured gain yet: BIcraft's compressed columns, disk-spilled aggregations and process-wide memory limit (with M17 and its scenarios).
- [ ] Phase 3: connectors (`pbi-net`, `pbi-auth`, `pbi-connect` and families), opt-in and user-initiated.
- [ ] Phase 4: `dashcraft-server` (sign-in, access levels, embedding, Docker/Helm) and `pbi-cloud` (Fabric, Power BI service, OneLake, Microsoft Graph).
- [ ] Phase 5: the egui app beside Tauri, a browser build, Tauri retired at the parity checklist (accessibility included).
- [ ] Phase 6: packaging cleanup (same installers without Tauri, portable archives, server images).

The items below predate the plan; each is annotated with the plan step that now owns it.

- [ ] `m4-windows-groundtruth` (→ M31.1, ground-truth sessions GT-1 to GT-6): ground-truth sessions on a Windows machine with Power BI Desktop (**unblocked** 2026-11-05: Desktop 2.159; [ADR-0011](adr/0011-desktop-ground-truth.md), [reference/groundtruth](../reference/groundtruth/README.md)). Black-box only: no decompiling or debugging of Desktop binaries; screenshots and icons are never committed.
  - UI Automation dump of the ribbon tabs, groups, buttons, tooltips and positions, to check the Desktop-style shell (→ GT-1, M24.1).
  - [x] DAX differential testing: curated and generated queries over the example model, the `functions.rs` cases and three MIT samples, compared between DashCraft and Desktop's local Analysis Services instance: 2,419 cases, 1 ledger entry (→ M13.5, GT-2). Still manual: the queries Desktop's visuals send (Performance analyzer export).
  - More golden images: Desktop-rendered pages of the example's reports and of the visual types that only have synthetic tests (→ GT-3, M31.3; manual export steps in the ground-truth README).
  - More Desktop-saved fixtures (synthetic content only): a PBIR-Legacy PBIP, a real `.pbi/cache.abf`, a Power Pivot workbook, a DAX Studio VPAX, a Report Builder RDL (→ GT-4, M26.5, M31.4).
  - Desktop-canonical TMDL and PBIR output to validate the writers byte for byte (→ M26.1, GT-4).
  - [x] Desktop opens DashCraft's PBIP and PBIT output and computes the same values: PBIP 643/643 cases, PBIT 642/643 (Desktop resets one custom date format on template import); two PBIT writer bugs fixed (→ GT-6).
- [x] Editing and saving PBIP (→ M6.2–M6.8; editors in M10): the command layer (`pbi-model::command`, undo/redo, change events) and the PBIP writers exist; the registry now edits measure expressions, creates, updates and deletes measures (deletes list their dependents first; `model.dependencies` lists them for any table, column, measure, hierarchy or relationship), creates, updates and deletes relationships (filters follow at once; saved updates match Power BI Desktop), creates and updates calculated columns (computed at once, data type inferred) and calculated tables (columns and types from the result), recalculates what an edit reaches without a refresh, creates and deletes hierarchies, and deletes calculated columns and tables (a table with its relationships and role filters; undo restores the loaded data), renames tables, columns, measures and M queries with DAX and M rewriting, report-level measures included (`model.object.rename`), sets descriptions and moves or resizes visuals, all undoable on a revisioned session document, `doc.save` writes the edits into the opened PBIP project (only changed files; conflicts with external changes), and `doc.saveAs` writes a new PBIP project from any source and continues there; new measures get a random `lineageTag` where the model uses lineage tags; committed edits send `doc/changed` notifications over `serve` and MCP; the app edits through them (M6.8: formula bar, Properties pane, Save, Undo and Redo in the Quick Access Toolbar, Ctrl+S/Z/Y, unsaved marker and close prompt). After the same edits, the saved TMDL equals Power BI Desktop's byte for byte apart from new identifiers and two listed deviations (GT-4 s24). Moved on: data column delete (with M editing, M14.7 and M14.9) and hierarchy level edits (M10.5); the screen-reader runs (A6) run in CI (ADR-0030); the full editors come in M10.
- [x] Highlight interactions (`HighlightFilter` and default highlighting; highlight values in DataViews) (→ M9.1; supported chart types are implemented, with remaining geometry and combo-line fidelity tracked in [GAPS.md](GAPS.md#6-interactions)).
- [x] Bookmarks and drillthrough (read and apply bookmark state, drillthrough pages and filters); report-page tooltips (→ M9.5, M9.4, M9.3; remaining unsupported bookmark states are documented in [GAPS.md](GAPS.md#6-interactions)).
- [ ] Pie and donut slice separators: adjacent slices with the same color (a conditional color, or repeated `dataPoint` colors) merge into one wedge; draw the service's thin separators between slices (→ M21.8).
- [x] Conditional formats of column headers, totals, titles, card callouts, gauges and KPIs, over measures and aggregations; rules over columns are left ([VISUALS.md](VISUALS.md#conditional-formatting)) (→ M21.7).
- [x] Per-legend conditional chart colors (a measure colors each legend value) and conditional colors of line, area, combo, waterfall and gauge charts (→ M21.7).
- [x] Expression-based titles and other `fx` text properties (titles, subtitles, button text from a measure) (→ M21.7).
- [x] Synced slicers (`syncGroup`): selections copied across the sync group (→ M9.6).
- [x] Draggable range / relative-date slicers (→ M9.7; Desktop's exact relative-time rounding and calendar popup remain in GAPS).
- [ ] DIN- and Calibri-metric fonts under a permissive license, to close the remaining golden-image gaps (→ M31.6).
- [x] Report-level measures (`reportExtensions.json`), `image` visuals, offline maps and `ribbonChart` (→ M9.9, M22, M21.1).
- [ ] AI visuals and scatter play-axis animation (→ M23.2–M23.5, M21.8).
- [x] Object-level security; RLS role filters that read other secured tables (→ M11.5, M11.4).
- [ ] Fabric remote mode for `byConnection` reports (optional; device-code auth, credentials in the OS keychain) (→ M30.4).
- Out of scope: executing custom visuals, R/Python visuals or custom connectors (→ [non-goals](DESKTOP-PLAN.md#explicit-non-goals); custom visuals only in the optional, ADR-gated M29). DirectQuery, publishing to the Power BI service and writing PBIX moved into scope with [ADR-0031](adr/0031-bicraft-port-and-platform-expansion.md).

## v1 acceptance criteria

| # | Criterion | Result |
|---|---|---|
| 1 | Opens PBIX, PBIP (one semantic model with several `*.Report` folders) and PBIT files on macOS, Windows and Linux | Met: tests on the CI matrix (macOS arm64, Windows x64, Ubuntu) with the synthetic example and the public Microsoft samples |
| 2 | `inspect --json` lists every object; CSV-backed partitions load with the expected row counts | Met: `insta` snapshots; `pbi-session` acceptance tests against the example's expected values |
| 3 | `render --png` within SSIM tolerance of Power BI exports; card values match the expected values | Card values met: all 39 card values of the example's `expected.json` are asserted on the rendered pages. SSIM not verified yet: the per-region comparison (threshold 0.85, no exceptions) runs only against optional local golden images, and none are committed; render snapshots of every example page catch regressions ([details](VISUALS.md#render-verification)) |
| 4 | TMDL and PBIR round-trips, XPress9 known-good blob, one test per DAX function | Met |
| 5 | CI matrix with fmt, clippy `-D warnings`, tests; signed release artifacts | CI met ([docs/ci.md](ci.md)); release artifacts are unsigned until signing certificates exist |
| 6 | No script execution, untrusted-input hardening, fuzzing, no telemetry | Met (29 `cargo-fuzz` targets, nightly) |

## Acceptance values

The acceptance values (row counts after the M steps, card and measure values per report page under
its filters and slicers, calculation-group, RLS and "no relationship path" cases) are those of the
synthetic Acme Outfitters example, computed independently of DashCraft's engines:
[EXPECTED.md](../reference/examples/acme-outfitters/EXPECTED.md) and `expected.json` in
`reference/examples/acme-outfitters/`.

## Open items needing a human decision

Decided 2026-12-24 ([ADR-0032](adr/0032-legal-risk-acceptance.md)): the legal review of the ADR-0003 UNVERIFIED rows and the trademark search are no longer open; the owner accepts their risk, and no clearance is claimed.

- Code-signing material (Apple Developer ID, Windows code-signing certificate) for `m5-packaging`.
- Listening by hand before the 1.0 audit (M31.8; [ADR-0030](adr/0030-screen-readers-in-ci.md)): CI runs the A6 journeys with NVDA (required), VoiceOver and Orca (informational), but Narrator has no automation interface, so a person runs them with all four screen readers before 1.0. No milestone waits for it.
- Thin PBIX against the Power BI service: Desktop 2.161 opens a thin PBIX (`convert.pbix` with `mode: "thin"`) live-connected to an Analysis Services model with the same values, and for a `powerbi://` workspace asks for a Microsoft account; querying a model published in the service signed in is not checked. Needs someone with a service workspace (synthetic model only) to publish the Acme model and open a thin PBIX against it.
- BIcraft's culture data (`locale`) is generated from Unicode CLDR 48 (Unicode License v3). Copying it into `pbi-locale`, whose tables are clean-room (ADR-0017), needs a decision; until then cultures are added clean-room only ([GAPS.md §13.2](GAPS.md#132-engines)).
