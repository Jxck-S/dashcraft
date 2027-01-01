# Dev log

What changed, why, and the numbers, per wave or merged change. Newest first. Add an entry for
every wave or merged change ([AGENTS.md §9](../AGENTS.md#9-dev-log)); details live in the commits,
the [CHANGELOG](../CHANGELOG.md) and the docs. New entries name their commit by short hash
(`git show <hash>`) once it is known; the entries below predate the current history and carry none.

## 2026-12-30

### `SUMMARIZECOLUMNS`: composed measures in one pass, two lost-group fixes

- **What**: four `pbi-dax` modules beside `eval/fast.rs`. `grouped.rs` walks an expression once and
  keeps a value per group: an aggregation scans its table once and groups the rows, arithmetic and
  scalar functions are applied by the interpreter itself, and `CALCULATE` changes the context of all
  groups when its filters do not depend on the group. `occurring.rs` proves for which tables an
  expression is BLANK without visible rows, and then only the combinations that occur there are
  evaluated. `rowwise.rs` rewrites an iterator whose body starts a filter context per row to read
  the row. `axes.rs` numbers the group values, so that rows and groups are matched on integers.
  Everything else falls back to the general path, per expression; memory counts towards the
  query's cap and a pass that does not fit falls back too. `pbi-engine`: `group_index_within`,
  `FilterContext::expanded_to`.
- **Fixed on the way**: the group values now come only from the filters that reach each group table
  through its expanded table, so a filter on another table that the measure removes hides no group;
  and the blank row of a table gives the
  tables beyond it a blank row too (snowflake), so that rows without a match no longer disappear
  there. `random_star` in `tests/engine.rs` expected the old behaviour and is adjusted.
- **Why**: plain aggregations were already grouped in one pass, but one `DIVIDE` or `CALCULATE`
  sent the whole visual to the general path, whose cost is groups × rows.
- **Numbers**: P26 `dax-matrix-1m` (new; 7,000 result rows, four measures) on a 4-core Linux x86-64
  cloud machine: 488 ms (median) over 1 M rows, where the general path did not finish within a
  minute; over 100 000 rows 4.76 s → 65 ms. P04 and P18 unchanged. Differential tests compare the
  one pass with the general path on random models (`eval/fast/tests.rs`). Ground truth: every
  recorded case still matches, and the new `acme-filters` suite covers the two fixes.
- **Review fixes** (maintainer, before merge): the PR listed group values under each group table's
  own filters only, so a filter on the fact table (outer, `FILTER(Orders, …)` argument or context
  transition) no longer restricted a dimension's groups. Power BI Desktop 2.161, recorded in the
  new `acme-filters` ground-truth suite (11 cases), uses one rule with and without expressions:
  outer filters and filter arguments restrict a group table's values only when they reach it
  through its expanded table, never by cross-filtering over a bidirectional relationship.
  `FilterContext::expanded_to` replaces `only_on`; the differential test checks every filter
  argument on every group column, and `model_features.rs` has three tests of the rule. The
  pre-existing no-expression path also cross-filtered over bidirectional relationships; it now
  follows the same rule. Slicers still cross-filter each other over bidirectional relationships:
  Desktop's slicer query is `CALCULATETABLE(VALUES(col), filters…)` (captured with a server trace),
  so `pbi-render` lists a slicer's values with `VALUES` (one column) or `SUMMARIZE(VALUES(table), …)`
  (several columns of one table, such as a sort-by column; the blank row stays) instead of
  `SUMMARIZECOLUMNS` (`exec::values_dax`). P18 52 ms and P26 336 ms on a
  Windows x86-64 desktop.

### Tables and matrices: layouts, column formatting and places closer to the service

- **What** (`pbi-render`):
  - `visuals::matrix`: the outline and tabular layouts (`general.layout`), values on rows (`values.valuesOnRow`), subtotals per level and above or below their group, blank rows between groups, saved column widths per header (`columnWidth` with `scopeId` and `total` selectors), expand buttons in column headers.
  - `visuals::table::grid`: `columnAdjustment` `growToFit`, the `columnFormatting` switches (`styleHeader`, `styleValues`, `styleSubtotals`, `styleTotal`), pictures from values that hold an image data URI, bands and text colours from the theme; new padding, column widths, sort strip, expand boxes and scrollbar thumbs. The total row of a table stays in view while its rows scroll.
  - `query`: a matrix without `active` levels and without a saved `expansionStates` entry queries its first row level only; per-level totals (`perRowLevel`, `perColumnLevel`, `levelSubtotalEnabled`); `columnFormatting.labelPrecision` and a field's own `format`; column headers stay when the grand total is blank, and so does a group whose details are all blank.
  - `conditional::icons`: arrows are drawn as rimmed strokes.
- **Why**: several `pivotTable` settings were read but not drawn, or not read at all, and text in wide tables drifted by a few pixels per column, so that columns and line breaks ended up elsewhere than in the service.
- **Numbers**: 20 new tests in `tests/grid_settings.rs` run a visual's definition through query and drawing on a synthetic model, 15 more in `tests/visuals_grids.rs`. Five Acme render snapshots changed, all in their table or matrix only. Scroll steps take as long as before (P01, P08); the first render of a 50 000-row table (P02) takes 5% longer, 321 ms against 306 ms (target 1,000).
- **Review fixes** (maintainer, before merge): with values on rows, each cell keeps its own value's `columnFormatting`, and widths, sort and the total flag come from the right column; expanding a row of a matrix that queries only its first level now queries the level below (`matrix::query_drill`, `PageViewState::query_state`, used by `pbi-ops` canvas jobs); tooltips and copy read the cell the grid drew (`MatrixRowRef::cell`, for every layout and values on rows), and blank separator rows have no hit or tooltip; the visual render cache keys matrices by their drill state, so "Expand all" after opening one row redraws even when the query returns the same data. Tests: 4 in `visuals_grids.rs`, 1 in `grid_settings.rs`, and 3 through `Registry::execute` in `pbi-ops/tests/canvas.rs`.

### Charts: closer to the service, small multiples, analytics lines, colors per legend value

- **What** (`pbi-render`):
  - `charts::cartesian`, `axis`, `scale`, `labels`, `bar`, `line`: the ends and steps of the axes, two axes of a combo that merge, continuous axes for horizontal bars, `start`, `end` and `invertAxis`, places and units of data labels, totals of stacks, wrapping and slanting of names, smooth and stepped lines.
  - New modules: `charts::panels` (small multiples), `analytics` (reference and trend lines), `zoom` (sliders), `color_scale` (the legend of a gradient) and `shared` (one color per field value over the page).
  - `pie`, `funnel`, `gauge`, `treemap`, `waterfall`, `ribbon`, `scatter`: sizes and label places.
  - `conditional::scope` and `legend`: which points a rule colors, and colors per legend value, for which `query` evaluates the rule once per value over all categories. `query::bound` evaluates properties that are bound to a measure once per visual.
  - `query::exec`: charts sort by category without a saved sort; a measure filter judges each series of a category; `QueryLimits` has `max_points` (scatter charts) and `max_cells`, and only line and area charts stop at `max_series`. `Categorical::places` has the place of each value in the sorted order of its field, by which small multiples and their categories are put in order.
  - The shared colors and the legend colors are part of the render cache key, so a chart is drawn again when another chart takes a color.
- **Why**: charts had the right numbers but not the axes, labels and colors of the service, and a few lost data: legend values past the sixtieth, and every point of a chart with a measure filter and a legend when a category had one series that failed it.
- **How the places were found**: by drawing pages with synthetic data in the service and measuring the pictures ([VISUALS.md](VISUALS.md#places-in-a-chart)). DashCraft's own visual types keep three digits in their labels.
- **Numbers**: P01, P02, P03, P07 and P08 take as long as before (4-core Linux x86-64 cloud machine, two runs each: P02 378 and 392 ms against 391 and 387 ms, P07 3.36 and 3.43 ms against 3.58 and 3.52 ms). Seven Acme snapshots and fourteen of the own visual types changed.
- **Open**: forecasts, scrolling to rows of small multiples that do not fit, rules over columns on colors a visual has once.

### CodeQL: ABF storage-name counter renamed

- **What**: `pbi-vertipaq` `abf/writer.rs` and `abf/fresh.rs`: the collision counter passed to
  `storage_name` is now `attempt` (was `salt`), and its doc says the hash is not cryptographic.
  No behaviour change; storage names are byte-identical.
- **Why**: CodeQL's `rust/hard-coded-cryptographic-value` reported 4 critical false positives on
  the `dev` → `main` pull request for v0.8.0 because of the parameter name.
- **Numbers**: `cargo test -p pbi-vertipaq` unchanged and green.

## 2026-12-29

### Release v0.8.0

- **What**: version 0.8.0 (`scripts/set-version.sh`: `Cargo.toml`, `Cargo.lock`, `fuzz/Cargo.lock`,
  `app/package.json`, `app/package-lock.json`). CHANGELOG `[Unreleased]` moved under `[0.8.0] —
  PBIX writing, analysis and new visuals (BIcraft port)` with a summary; new empty `[Unreleased]`.
  The 5 new commands already say `since 0.8.0`, so `docs/COMMANDS.md` is unchanged;
  `THIRD_PARTY_NOTICES.md` regenerated after the dependency updates. Release status in README,
  AGENTS.md §1, ROADMAP (v0.8.0 row, an "In v0.8.0" table, Phase 2 marked released), DESKTOP-PLAN
  (baseline through v0.8.0, the registry count, PBIX writing and the new visuals in the status
  table, its averages synced with the GAPS summary), a GAPS update line and the MCP example's
  `serverInfo.version`.
- **Why**: Phases 1 and 2 of the BIcraft port (ADR-0031) are merged (#201–#215), with ADR-0032 and
  the PBIX fixes found by checking the writer's output in Power BI Desktop (#213, #214). A
  release review of `v0.7.0..dev` (untrusted-input panics and allocation caps in the new readers
  and writers, path policy of `convert.pbix`, `merge.file` and `template.apply`, network and
  credentials, committed data) found no issue.
- **Numbers**: 188 `pbi-ops` commands (183 in v0.7.0) plus 9 `ai.*` commands; `cargo test --locked
  --no-fail-fast` 2,681 passed, 0 failed, 3 ignored in 174 suites (Windows); `cargo test -p
  dashcraft-app` 32 passed; app `npm test` 242 passed; `cargo deny check` clean;
  `cargo xtask perf --quick`: 16 ok, 1 over target (P05 389 ms, a known miss), 0 over max,
  P18 46 ms (target 200).

### Dependencies: quick-xml 0.43 and RustSec fixes

- **What**: Dependabot updates #216 (taiki-e/install-action), #217 (Svelte 5.63, svelte-check 4.8.1,
  Vite 8.4.5) and #218 (thiserror, uuid 1.30, zip 9.10.1). #220 (f740c58) replaces Dependabot's
  #219: quick-xml 0.43 (plist 1.11.1 shares it) and `fuzz/Cargo.lock`. Because quick-xml 0.43's error
  message is only a summary ("ill-formed XML"), `pbi-m` adds `merror::error_chain`, so that
  `Xml.Document`, `Xml.Tables` and the XLSX reader keep the detail from `source()`. #221 (7b4b80c):
  zbus and zbus_macros 5.19.2, zvariant 5.15.2, zvariant_utils 4.2.1, field-offset 0.3.8.
- **Why**: #219 failed `pbi-m`'s `xml_document` test and the fuzz `--locked` check.
  `cargo-deny (advisories)` was red on `dev` and every PR: RUSTSEC-2026-0724 and -0740 (zbus),
  RUSTSEC-2026-0741 (zvariant), all through `keyring`'s Linux secret-service store, plus a yanked
  field-offset (through Tauri's GTK stack).
- **Numbers**: `cargo deny check` is clean again (advisories, bans, licenses, sources); `pbi-m`
  tests pass unchanged.

## 2026-12-24

### BIcraft port, wave 6b: DashCraft's own visual types

- **What**:
  - `pbi-render` `visuals::extended`: 14 visual types Power BI does not have, drawn natively in Power BI's look: `dashcraftSpec` (a chart from a declarative JSON spec: marks, encodings, layers, scales, aggregation, time units, `lines.emphasize`, `forecast.from`; the top-level `text` and `facet` keys are refused with a message, `style` is ignored), `dashcraftHistogram`, `dashcraftBulletChart`, `dashcraftBoxPlot` (and violin), `dashcraftDumbbellChart` (and slope), `dashcraftOrgChart`, `dashcraftVennDiagram` (up to four sets), `dashcraftMarimekkoChart`, `dashcraftCalendarHeatmap`, `dashcraftSankeyDiagram`, `dashcraftScatterChart` (quadrants, trend line), `dashcraftLineAreaChart`, `dashcraftWaterfallChart` and `dashcraftGaugeKpi`. Power BI Desktop shows its missing-visual placeholder for them; BIcraft's `bicraft…` type ids are not read.
  - Authoring: `pbi-model` `report_wells` gives each type its wells, so `report.visual.add`, `report.visual.addField` and `report.visual.setProperty` work on them; `pbi-render` `query::plan` decides which fields are values; the Format pane catalog (`pbi_pbir::format_catalog`, `DASHCRAFT_TYPES`) grows from 101 properties of 13 types to 321 of 27, and `tests/format_catalog.rs` checks that every catalog property changes the render of a synthetic visual of each new type.
  - Changes from BIcraft: a Sankey cycle drops its lightest link and the visual notes how many; the waterfall gathers rows by group; scatter labels stay clear of the quadrant shares; the gauge arc is centred; the spec's default colours come from the report theme.
  - Fuzz target `spec_visual` (29 targets; seeds: the tests' specs) on `pbi_render::fuzz_spec_visual`.
  - Ported from BIcraft `crates/render/src/{bvis,chart_pack,spec}.rs`, `bvis_{histogram,bullet,box,dumbbell}.rs`, `chart_pack/*.rs` and the matching `crates/engine` and test files at `688fe94` (MIT); provenance headers; `THIRD_PARTY_NOTICES.md` §4; [VISUALS.md](VISUALS.md#dashcrafts-own-visual-types--partial) gains a section per type. Not ported: BIcraft's own look, tooltips, highlights and cross-filtering, colours per row from a measure, French labels, the Tooltips and image wells; org chart images and expand/collapse; Venn with five sets or more; the calendar's month edge; Sankey per-node colours; the Marimekko plot area; scatter density cells, marginals and selected-point labels; some gauge and waterfall options.
- **Why**: ADR-0031 Phase 2 wave 6b, the last open wave; it waited on a decision on the visual ids, which the owner left to us (`dashcraft*`, distinct from Power BI's built-in type names). GAPS §13.3.
- **Numbers**: 47 unit tests in `visuals::extended`, 15 in `crates/pbi-render/tests/visuals_extended.rs` with 25 render snapshots, 2 through `Registry::execute` (`crates/pbi-ops/tests/visuals_extended.rs`), one each in `report_wells` and `plan`; format catalog 321 properties of 27 types (220 for the 14 new ones). GAPS §13.3 own-visuals row ❌ 0 → 🟡 3 (§13 average 1.95 → 2.0); fuzzing row 29 targets.
- **Open**: none of the types is checked against another renderer (Power BI has none); tooltips and interactions on them; the items not ported above.

### Fix: edited PBIX repacks and thin PBIX connections, checked in Power BI Desktop

- **What**:
  - `pbi-vertipaq` `datamodel`: a table whose calculated column changed its expression or data type (or a data column its `sourceColumn`) is replaced with new data instead of reaching the metadata-only writer, which refuses those changes; `Changes::replace_table` drops the column and hierarchy changes a replacement already covers.
  - `pbi-core` repack: an edit that can change calculated values (anything but descriptions, formats, display folders, visibility, annotations, hierarchies, roles, cultures, perspectives and report objects) rechecks the tables with stored calculated values (calculated tables, and import tables with calculated columns) against the session's values and writes those whose stored values differ (`pbix_tables_needing_data` includes them; `pbix_output_with_data` returns the tables written, `convert.pbix` `dataTables`); only stale tables' values are kept in memory; a calculated column the session could not calculate, or whose stored values cannot be read back, is an error naming it; untyped calculation groups (as read from a PBIX's metadata, `calculationItem`) are typed before the TMSL goes to the writer.
  - `pbi-session`: the embedded VertiPaq data of a PBIX is decoded under the names stored in the backup (matched by object id against the model as read), so a table or column renamed before its data was first loaded keeps its values instead of loading as BLANK. Edits made before the first load are compared with the model as read (`recalc::stale_since`): the load recalculates the calculated columns and tables they made stale instead of reading the stored values, computes calculated columns created since the read, and drops a stale calculated column whose new DAX fails.
  - `pbi-pbix` thin PBIX: the `Connections` part is an Analysis Services live connection (`analysisServicesDatabaseLive`, `Data Source=<server>;Initial Catalog=<model>`) instead of `pbiServiceXmlaStyleLive`; the server is a `powerbi://` workspace, an `asazure://` server or a server name (`--thin-connection`, `convert.pbix` `connection`).
- **Why**: the two open Desktop checks of the PBIX writer (GT-6, ADR-0032) failed. The edited repack: renaming `Orders[Line Amount]` rewrote the DAX of two calculated columns and the repack refused it; fixing that exposed the calculation group and lazy-load bugs. The thin PBIX: Desktop 2.161 (signed out) refuses any `pbiServiceXmlaStyleLive` connection as "encrypted or corrupted" (Connections version 3 or 4, with or without the service model ids), while `analysisServicesDatabaseLive` opens.
- **Numbers**: Desktop 2.161 opens the edited repack of `AcmeFull.pbix` (rename, two measure edits, a new measure and calculated column; `Orders` and `Customers` rewritten) without repair: compared with Desktop's own results for the same edits (the `doc.save` recordings) acme-measures is equivalent on 601 of 601 (309 identical, 273 last-digit float, 19 group order), acme-calcgroup-rls on 26 of 26, acme-tables and acme-metadata differ only in the new column and description, and `GT Margin` is `Line Total - Line Cost` on all 3,900 rows. A thin PBIX opens live-connected to Desktop's Analysis Services model with the five Overview cards of `EXPECTED.md`, and a `powerbi://` one shows Desktop's Analysis Services sign-in. GAPS §13.1 thin PBIX 🟡 3 → ✅ 4. Tests: new `pbi-ops` test `convert_pbix_repack_rewrites_the_calculated_values_an_edit_changes` (rename, then a measure edit that doubles a measure-based calculated column, both reopened and checked; then, in fresh sessions before any load, a measure edit and a new calculated column, which fail without the load's recalculation); `structural_edits_repack_with_the_data_supplied` now also checks that no table is rewritten when the stored calculated values match; `pbi-pbix` `thin_pbix_connects_to_an_analysis_services_server`.
- **Open**: a thin PBIX against a workspace signed in (needs a published model).

### ADR-0032: owner's risk acceptance for PBIX data paths and the name

- **What**: new [ADR-0032](adr/0032-legal-risk-acceptance.md): the owner accepts the legal risk of shipping PBIX data reading and writing (the VertiPaq and XPress9 decoders and encoders, the ABF, `metadata.sqlitedb` and PBIX writers) without a legal answer on ADR-0003's UNVERIFIED questions, and waives the pre-release trademark search for the name. It meets ADR-0003 decision 5 through the written risk acceptance it allows and supersedes the gates built on it (ADR-0031 decision 6, DESKTOP-PLAN M27.8 and the legal half of M31.10). The clean-room rules, attribution, the no-real-data rules and the reversible name stay. AGENTS.md, the Copilot instructions, README, ROADMAP (open items), DESKTOP-PLAN, GAPS, `crates/pbi-vertipaq/REFERENCES.md` and the ADR index now point to it.
- **Why**: the owner's decision to accept the risk rather than wait; the legal review was the open human decision blocking a release with the PBIX data paths.
- **Numbers**: docs only; no code, test or score changes besides the GAPS notes that the gate is lifted.

### BIcraft port, wave 2b part 2: a PBIX with data (`DataModel` builder and editor)

- **What**:
  - `pbi-vertipaq` gains `datamodel`: `build_data_model` (a `DataModel` from scratch: a TMSL model plus the values of every table, encoded with the part 1 writers and checked by reading it back) and `DataModelEditor` (an existing `DataModel` with metadata edits, or structural ones: tables, columns, relationships and hierarchies added, removed, renamed or repartitioned, new data only where needed).
  - `vertipaq::system::word_sort`: attribute-hierarchy text order follows Power BI Desktop's observed word sort (black-box probes of 584 characters in Desktop 2.161, ADR-0011; DashCraft's own code), replacing the case-insensitive ordinal order, which put `Customers[Email]` in a different order than Desktop.
  - `pbi-core`: `PbixMode::Full`, `ModelData`, `pbix_bytes_with_data`, `pbix_tables_needing_data`; a repack writes model edits instead of refusing them.
  - `convert.pbix`: mode `full` (refreshes first, refused during "View as"), repack with edits, output `dataTables`; `dashcraft convert --to pbix` builds a full PBIX from a non-PBIX input or with `--full` (`--source`, `--blob-map`).
  - Fuzz target `datamodel_edit` (28 targets; seed: the synthetic test model's `DataModel`).
  - Ported from BIcraft `crates/pbix/src/{fresh,structural}.rs` and `crates/pbix/tests/{fresh,structural_synthetic}.rs` at `688fe94` (MIT); provenance headers; `THIRD_PARTY_NOTICES.md` §4, `crates/pbi-vertipaq/REFERENCES.md` #17. Not ported: BIcraft's parallel table encoding, its tests over 1M rows and its Desktop-JSON-language tests.
- **Why**: ADR-0031 Phase 2 wave 2b (a PBIX with new data), completing ROADMAP BIcraft item 2; GAPS §1 PBIX write and §13.1. Builds on part 1 (`1822af0`).
- **Numbers**: Desktop 2.161 opens the full Acme Outfitters PBIX built from the PBIP without repair; GT-6 (recorded without refresh) is equivalent on all 649 cases: acme-metadata 5/5 identical, acme-tables 6/11 (5 row order only), acme-measures 309/601 (273 last-digit float, 19 group order only), acme-calcgroup-rls 20/32 (12 last-digit float); 188 of 190 scratch `ORDER BY` queries identical to Desktop's own load (2 last-digit sums). 1,035 tests across `pbi-vertipaq`, `pbi-core`, `pbi-ops` and `dashcraft-cli` (19 new datamodel tests, 4 in `pbi-core`, 2 in `pbi-ops`, 2 in the CLI, plus a damaged-input test); a code review found that reading a stored column back (in a structural write, `column_values` or the fuzz target) had no memory cap, so a few bytes of run-length segment could declare millions of rows of one long text: values read back are now bounded by `DecodeLimits::max_column_bytes` (`DataModelEditor::with_decode_limits`; `DecodeLimits::SMALL` in the fuzz target), with two regression tests. GAPS §1 PBIX write 🟡 2 → ✅ 4 (§1 3.5 → 3.6); §13.1 ABF, VertiPaq and `metadata.sqlitedb` writers 🟡 3 → ✅ 4 and a new ✅ 4 `DataModel` row (§13 1.8 → 1.9).
- **Open**: segment rows stay in source order (Desktop reorders them for compression, hence last-digit float differences); the word sort is approximated outside the probed ranges and for culture tailorings; hashed storage names and SQLite pages differ from Desktop's; binary values sort by their base64 text; backups with `ApplyCompression` or CRCs are not edited; calculation items cannot be added or removed in a repack; a thin PBIX and an edited repack are not yet checked in Desktop.

### BIcraft port, wave 2b part 1: VertiPaq, ABF and `metadata.sqlitedb` writers

- **What**:
  - `pbi-vertipaq` gains `vertipaq::encode` (column encoders: dictionaries with Huffman-compressed strings, value and hash encodings, bit-packed and run-length segments, `.idf`/`.idfmeta`/`.hidx` files, row numbers) and `vertipaq::system` (`H$` attribute, `R$` relationship and `U$` user-hierarchy system tables, case-insensitive ordinal collation).
  - `abf`: an ABF backup writer (`AbfWriter`) and the layout of a new backup (`new_backup`, database key, `\\?\C:\DashCraft\Data` server root).
  - `metadata::write`: a `metadata.sqlitedb` writer on `rusqlite` (the dependency the reader already uses): a fresh database from a TMSL model (`fresh`, `fresh_with_data`), metadata edits of an existing database (`apply`), and structural edits that add, remove and rename tables, columns, relationships and hierarchies with their storage rows and files (`structural`); every write is read back and compared with the intended model. Fixtures: synthetic models written by the Analysis Services engine (no paths or hosts).
  - Fuzz target `metadata_write` (27 targets); `*.sqlitedb` is binary in `.gitattributes`.
  - Ported from BIcraft `crates/vertipaq/src/{encode/*,system/*,bitpack,huffman,idfmeta,column}.rs` (the writing halves), `crates/abf/src/{writer,text,fresh}.rs`, `crates/metadata/src/**` and their tests at `688fe94` (MIT; `lcid.rs` and `calendar.rs` only from its locale crate, none of its CLDR data); provenance headers; `THIRD_PARTY_NOTICES.md` §4, `crates/pbi-vertipaq/REFERENCES.md` #17.
- **Why**: ADR-0031 Phase 2 wave 2b (a PBIX with new data); GAPS §13.1. Split in two: these writers, then the `DataModel` builder and `convert.pbix` (part 2).
- **Numbers**: 182 new tests in `pbi-vertipaq` (245 unit tests in all, plus integration tests `abf_writer`, `system_tables` and `metadata_write`), including the engine-written fixtures and mutation smoke tests; a code review found an unbounded load of a hostile database (now bounded to 1 GiB, column names to 1,024 bytes) and an overflow on an extreme `Locale`, both fixed with regression tests; GAPS §13.1 ABF writer, VertiPaq encoders and `metadata.sqlitedb` writer ❌ 0 → 🟡 3, §13 average 1.8.
- **Open**: collation is case-insensitive ordinal only (BIcraft's linguistic collation needs CLDR data); SQLite pages are not byte-identical to Desktop's; binary columns are stored as base64 text; backups with `ApplyCompression` are refused for edits; adding or removing calculation items is refused; measure data types are inferred only for literals; no PBIX is written with new data until part 2.

## 2026-12-23

### BIcraft port, wave 8: engine scale

- **What**:
  - `pbi-engine` gains `scan`: morsel-driven parallel scans (morsels of 65,536 rows, 262,144 selected rows or more on scoped threads, worker count by the rows selected and the state size, so a sparse scan of a large table stays serial (a code-review finding: starting threads costs about 0.3 ms), results in row order, a panicking worker falls back to the serial path; `DASHCRAFT_SCAN_THREADS` caps the threads). Per-key counts (`storage.rs`) and column-filter masks (`filter.rs`) use it; `RowSet` gains range iteration and word-wise building.
  - `pbi-dax` gains a typed `SUMX`/`AVERAGEX` kernel over morsels (`eval/fast.rs`), falling back to the general path on text, Boolean results, integer overflow or a worker panic and checking cancellation per morsel; the aggregate accumulator moves to `eval/ops.rs`, whose arithmetic rules are now one generic set for the per-row path and the kernel.
  - Ported from BIcraft `crates/scan/src/{lib,pool}.rs` at `688fe94` (MIT; provenance header, `THIRD_PARTY_NOTICES.md` §4); the kernels on top are DashCraft's own.
- **Why**: ADR-0031 Phase 2 wave 8; GAPS §13.2 and §8 (P18 was a known miss in `docs/perf.md`).
- **Numbers** (Windows x86-64 desktop, 12 cores, `cargo xtask perf` medians): P18 417 → 44–48 ms (`SUMX` 394 → 33 ms; target 200, maximum lowered 1000 → 400), P04 42 → 9 ms, P02 258–278 ms (one process per sample), P23 1.6–2.1 ms and P25 204–208 ms unchanged; Desktop ground truth unchanged; tests: 8 scan and 2 `RowSet` tests in `pbi-engine`, 13 in `pbi-dax` (typed against general path, sums with the same bits on 1, 2, 3 and 8 threads, cancellation); GAPS §8 P18 🟡 3 → ✅ 5, §13.2 engine scale 🟡 2 → 🟡 3.
- **Open**: BIcraft's compressed (bit-packed) columns, disk-spilled aggregations and process-wide memory limit are not ported (no measured gain on the current scenarios; P18's remaining time is mostly setup); `CALCULATE` with a dimension filter is about 0.8 ms slower over 10M rows (2.4 → 3.2 ms); a `SUMX` of decimals over more than 65,536 rows can differ from the serial sum in the last bits; P18 is not in the baseline yet.

### BIcraft port, wave 5: Best Practice Analyzer

- **What**:
  - `pbi-core` gains `lint::bpa`: a Dynamic LINQ parser and interpreter over the model's Tabular Object Model properties (read from its TMSL form, unknown fields included), `DependsOn`/`ReferencedBy` and `Tokenize()` from `pbi-dax`, and a non-backtracking regular-expression matcher for `RegEx.IsMatch`. Microsoft's 71 rules (`BPARules.json` of `microsoft/Analysis-Services` at `50e8ce5`, MIT) are embedded unmodified; rule files in the same format add to or replace them.
  - Registry command `model.analyze` (agent-safe, read-only, cancellable; 188 commands) and `dashcraft analyze` (exit 2 on findings at `--fail-on`); fuzz target `bpa_rules` (26 targets).
  - Ported from BIcraft `crates/bpa/src/{lib,linq,tokens,eval,objects}.rs`, `crates/pbir/src/regex.rs` and the bpa tests at `688fe94` (MIT), with limits added for untrusted rule files (expression depth 256; step and byte budgets per object and per rule that every builtin, comparison and regular expression draws on; a compiled-pattern cache capped at 32 MiB; a 16 MiB analysis stack); `model.analyze` is cancellable and reports `cancelled`; provenance headers; `THIRD_PARTY_NOTICES.md` §4.
- **Why**: ADR-0031 Phase 2 wave 5; GAPS §13.4.
- **Numbers**: all 71 rules evaluate fully on Acme (185 findings) and the four committed Microsoft samples; tests: 43 unit and 2 integration tests in `pbi-core`, 6 through `Registry::execute`, 3 CLI; three code reviews (hangs, quadratic builtins, regex memory) fixed; GAPS §13.4 BPA row 🟡 1 → ✅ 4.
- **Open**: a measure's `DataType` comes from static DAX types, which differ from Desktop's engine for `INT` and `AVERAGEX` of a currency; five rules read statistics annotations that VertiPaq Analyzer writes, which DashCraft does not produce (they find nothing without them); budgets are per rule, not per analysis, so a file of many heavy rules can run for minutes in the CLI (the registry command can be cancelled).

### BIcraft port, wave 4: report templates

- **What**:
  - `reference/templates/`: BIcraft's 13 templates as PBIP projects (1,041 files, 3.9 MB embedded), replayed with BIcraft's CLI and post-processed by `scripts/templates/port_bicraft.py`: English only, BIcraft's names removed, its own visuals replaced by built-in ones (heatmaps → matrices with a colour scale, bullet and dumbbell charts → clustered bar charts), deterministic `.platform` ids; a manifest, row and measure counts decoded from the entered data independently of DashCraft, and thumbnails rendered by DashCraft.
  - Registry commands `template.list` and `template.apply` (agent-safe; 187 commands; every written project gets fresh `.platform` logical ids); `pbi-ops/build.rs` embeds the projects, so nothing is read from the repository at run time; it skips Desktop's `.pbi/` caches and fails the build on any file type a template does not use.
  - Ported from BIcraft `assets/templates/`, `crates/templates/src/lib.rs` and `crates/engine/src/template.rs` at `688fe94` (MIT); provenance header; `THIRD_PARTY_NOTICES.md` §4.
- **Why**: ADR-0031 Phase 2 wave 4; GAPS §13.
- **Numbers**: 16 tests in `crates/pbi-ops/tests/templates.rs` through `Registry::execute` (each template written byte for byte, opened without errors, refreshed to the expected rows, every measure evaluated, every page rendered; overwrite and path policy); GAPS §13 templates row ❌ 0 → 🟡 3.
- **Open**: the app's File › New gallery; shifting the data to the last complete month; DashCraft's renderer leaves text boxes with dynamic values blank and draws no reference lines, so the KPI tiles are empty in its renders; the bundled fonts lack ▲ ▼ ■ ━ ╍.

### BIcraft port, wave 7 (DAX): 69 functions

- **What**: `pbi-dax` gains 69 functions (299 → 368 registered; 337 supported, 31 partial): 47 Excel financial and securities functions (depreciation, cash flows with `XIRR`/`XNPV`, `IPMT`/`PPMT`/`CUMIPMT`, coupons, bonds, Treasury bills, `EFFECT`/`NOMINAL`), 9 `IS*` type tests, `ALLCROSSFILTERED` (a `CALCULATE` modifier), `NONVISUAL` (a `SUMMARIZECOLUMNS` filter that `ALLSELECTED` ignores), `DETAILROWS` (the measure's detail rows definition), `ROLLUP`/`ISSUBTOTAL` in `SUMMARIZE`, and the eight week time-intelligence functions (parsed and checked; a calendar argument is `Unsupported`). Written from Microsoft's documentation; BIcraft (`688fe94`) only lists most of them, so no code is copied and no notice is added. FUNCTIONS.md, the language-service catalog and `gen_corpus.py` cover each one.
- **Why**: ROADMAP BIcraft port, item 7; GAPS §13.2.
- **Numbers**: ground truth `dax-functions` 574 → 717 cases, 717 of 717 equal to Power BI Desktop 2.161 with no ledger entry (`XIRR` reproduces Desktop's bracketing search to a few ulps, `EFFECT`/`NOMINAL` round `npery` half away from zero, `DDB` rounds its period, `NONVISUAL` on a non-group-by column is Desktop's error; NaN and infinite arguments are refused as Desktop refuses them, checked with about 630 probes); the long-running loops (`CUMIPMT`, `CUMPRINC`, `VDB`, `AMORDEGRC`) are bounded and cancellable; `dax-arity` 929 → 1,171 probes, all equal; pbi-dax 222 tests. Open: visual calculations, `INFO.VIEW.*`, calendar-based time intelligence.

### BIcraft port, wave 7 (M): 102 library functions

- **What**:
  - `pbi-m` gains 102 of the 152 library functions BIcraft has and DashCraft lacked outside data access: `BinaryFormat.*` (21, new `stdlib/binary_format.rs`), `Type.*` (19), `Number.*` (16), table keys, partitions and `Table.Profile` (8), `Value.*` (6), `Function.*` (5), `Uri.*` (4), `Combiner.*` and `Text.*` (3 each), `Xml.Document`/`Xml.Tables` (quick-xml; a DTD is refused, nodes and depth capped), Well-Known Text geography and geometry (`stdlib/spatial.rs`), `Guid.From`, `Binary.Compress` and others. `Number.Random`, `Number.RandomBetween` and `List.Random` are seeded, deterministic.
  - `binary_format.rs`, the XML table shapes, the spatial record structure, the `Uri.*` helpers and the text combiners are ported from BIcraft `crates/data/src/m/lib/{binfmt,xmldoc,spatial,uri,extra,infer}.rs` at `688fe94` (MIT; provenance headers, `THIRD_PARTY_NOTICES.md` §4); the rest is written from Microsoft's M documentation. Messages and edge cases follow Desktop (probed): Z/M WKT tags refused as Desktop does, `Type.Union` of different kinds is `any`, `Table.Profile` statistics by column type, `List.Average` of dates and durations, `Value.FromText` `null` case-sensitive.
  - Fuzz target `m_xml` (`Xml.Document`/`Xml.Tables` on arbitrary bytes; 25 targets).
- **Why**: ADR-0031 Phase 2 wave 7; GAPS §2 standard library and §13.
- **Numbers**: library 526 → 637 names (388 → 493 of Desktop's 941 functions, 53 types, 91 constants); `m-functions` 268 → 330 cases, recorded with Desktop 2.161: 329 identical, 1 by design (ledger unchanged); 36 new tests in `crates/pbi-m/tests/stdlib.rs` (77 there; two of them for `Xml.Tables` cost caps after review); pbi-m 233 tests.
- **Open**: the other 50 (`Cube.*`, view functions, fuzzy matching, host and source metadata, expression trees, connector internals) stay typed unsupported; `Table.Profile` on a number column holding text (Desktop raises an error, DashCraft returns null).

### BIcraft port, wave 2a: PBIX and PBIT package writer (`b1907b0`)

- **What**:
  - New L2 crate `pbi-pbix` (dependencies: `zip`, `serde_json`, `thiserror`): writes PBIT and PBIX packages (OPC parts, `[Content_Types].xml`, `Version`, `Settings`, `Metadata`, `DiagramLayout`, `Report/Layout`, `DataModelSchema` or `DataModel` or `Connections`; never `SecurityBindings`) and checks Desktop's loader rules before writing (`check_package`, `check_bytes`).
  - `pbi-core::export_pbit` now writes through it; new `export_pbix` with two modes: *repack* (a PBIX source only: its `DataModel` bytes, or a thin PBIX's `Connections`, kept as is and the report rewritten; refused after model edits, since no VertiPaq writer exists yet) and *thin* (report only, live connection to a published model).
  - Registry command `convert.pbix` (185 commands) and `dashcraft convert --to pbix [--thin-connection <url> --thin-model <name>]`; fuzz target `pbix_check` (24 targets).
  - Ported from BIcraft `crates/pbixwriter` and `crates/opc/src/package.rs` at `688fe94` (MIT); provenance headers; `THIRD_PARTY_NOTICES.md` §4.
- **Why**: ADR-0031 Phase 2 wave 2; GAPS §1 *PBIX write* and §13.1.
- **Numbers**:
  - Tests: pbi-pbix 34 (writer, checker, BIcraft's verified loader facts), pbi-core 7 (`tests/pbix.rs`), pbi-ops 2 through `Registry::execute`, CLI 1.
  - Desktop 2.161 (GT-6): the Acme PBIT written by `pbi-pbix` is identical on 648 of 649 cases (the other is `Targets[Month]`'s format string, which Desktop's template import resets, as before); the three committed Microsoft samples repacked with `dashcraft convert --to pbix` open without a repair or error and are identical on 268 of 268 non-volatile cases (Corporate Spend 79, Revenue Opportunities 97, Regional Sales 92; 18 cases that depend on today's date differ between any two days).
  - GAPS §1 *PBIX write* ❌ 0 → 🟡 2; §13.1 package writer ❌ 0 → ✅ 4, thin PBIX ❌ 0 → 🟡 3.
- **Open**: wave 2b (ABF, VertiPaq and `metadata.sqlitedb` writers: a PBIX with new or edited data); a thin PBIX is not yet checked in Desktop (it needs a model published in the service; ROADMAP *Open items*).

### BIcraft port, wave 6a: decomposition tree, Gantt and a key influencers frame (`993f9f6`)

- **What**:
  - `pbi-render`: `decompositionTreeVisual` (query in `query/exec/decomp.rs`: the saved levels and selected path of `expansionStates`, each level the analysed value by one Explain-by column under the selected members above; drawing in `visuals/decomp.rs` with bars, values, connectors, level headers, scroll arrows; an AI split's field is DashCraft's own pick, drawn with the lightbulb and a warning, as Power BI doesn't save it).
  - The Gantt (`visuals/gantt.rs`) for `ganttChart` and Microsoft's MIT Gantt custom visual (its roles and `durationUnit`, `taskLabels`, `taskConfig.fill`, `daysOff`; its packaged code never runs).
  - `keyDriversVisual` (`visuals/key_influencers.rs`) as a frame with no statistics.
  - Ported from BIcraft `crates/render/src/{decomp,gantt,keyinf}.rs` and `crates/engine/src/preview_decomp.rs` at `688fe94` (MIT); provenance headers; `THIRD_PARTY_NOTICES.md` §4.
- **Why**: ADR-0031 Phase 2 wave 6; GAPS §5 and §13.3.
- **Numbers**: 23 unit tests and 7 end-to-end tests (`tests/visuals_ported.rs`), 5 render snapshots; pbi-render 367 tests pass, the Acme render snapshots are unchanged; the Microsoft Corporate Spend and Regional Sales samples draw their decomposition trees and key influencers without errors. GAPS §5: decomposition tree 3, Gantt 3, key influencers 1 (§5 average 2.5); §13.3 three rows ❌ 0 → 🟡 (§13 1.3 → 1.4).
- **Open**: BIcraft's own 14 visuals (6b); the Gantt's 23 px row height is BIcraft's rule, not checked against Desktop; no golden images for these visuals.

### BIcraft port, wave 3: three-way merge and a git merge driver (`b76c918`)

- **What**:
  - `pbi-tmdl::merge` (TMDL merged by object on our lossless syntax tree; repeated unnamed properties matched by value), `pbi-core::merge_file` (TMSL and PBIR JSON: arrays matched by name, `queryRef` or `selector`, then `lineageTag`, never by position; `pageOrder` as a set; 64 MiB and depth-64 caps), a rename on one side to a name the other side added is a `name` conflict (no duplicates), registry `merge.file` (path policy; writes only with `out`/`report`), `dashcraft merge` and `dashcraft merge-driver` (exit 0 clean, 1 conflicts, 2 errors; falls back to `git merge-file`).
  - Ported from BIcraft `crates/tmdl/src/merge.rs`, `crates/diff/src/merge.rs`, `crates/engine/src/merge.rs` and `apps/bicraft-cli/src/merge_cmd.rs` at `688fe94` (MIT); provenance headers; `THIRD_PARTY_NOTICES.md` §4.
  - A conflict keeps ours (with git markers around a TMDL expression); a merge equal to ours returns ours' bytes unchanged.
- **Why**: ADR-0031 Phase 2 wave 3; GAPS §13.4.
- **Numbers**: 46 new tests (pbi-tmdl 14, pbi-core 15 + 5 on the Acme files, pbi-ops 7 through `Registry::execute`, CLI 5); 184 registry commands (+1); GAPS §13.4 merge row ❌ 0 → ✅ 4 (§13 1.2 → 1.3).
- **Open**: no fuzz target (no new parser; size, depth and parse-error tests cover hostile input); the git textconv diff stays a gap.

### BIcraft port, wave 1: XPress9 encoder and `DataModel` writer (`daae09a`)

- **What**:
  - `pbi-vertipaq::xpress9` gains the encoder (`encoder.rs`, `huffman_encoder.rs`, `bitwriter.rs`, `zobrist.rs`) and the `DataModel` writer (`writer.rs`: `compress_datamodel`, `FramingPlan`, `CompressionMode` Exact/Balanced/Fast, `EncoderParams::power_bi_desktop()`), ported from BIcraft `crates/xpress9` at `688fe94` (MIT) and through it from Microsoft's MIT XPress9 encoder at `7030fe74`. Our decoder stays.
  - BIcraft's 30 vectors (`tests/data/xpress9_vectors/`, the two `DataModel` banners rewritten to Desktop's signatures) and its vector, writer and encoder tests; new `fixture_reencodes_like_desktop`.
  - Fix over the original: an MTF match could run past the end of the input (e.g. 65,537 zero bytes at window 2^16), which does not decode; it is no longer emitted (`mtf_matches_stop_at_the_end_of_the_data`). Elsewhere the output is identical.
  - Fuzz target `xpress9_encode` (23 targets). Attribution: `THIRD_PARTY_NOTICES.md` gains §4 *Ported code* (BIcraft, with Microsoft XPress9 as a transitive item); `crates/pbi-vertipaq/REFERENCES.md` #15–#16; provenance headers on every ported file.
- **Why**: ADR-0031 Phase 2 wave 1; the PBIX writer (wave 2) needs it.
- **Numbers**:
  - Byte-identical to the C encoder on 30/30 vectors; the three committed samples re-encode to Desktop's exact bytes apart from signature and CRC fields (210,698, 669,460 and 673,169 bytes).
  - Release throughput on 8 MiB synthetic inputs (Ryzen 5 7600): Desktop preset 30–60 MB/s on one core; Fast 43–76 MB/s single-threaded, 135–180 MB/s with automatic threads; decoding 290–1,300 MB/s.
  - `pbi-vertipaq`: 98 unit tests plus the integration suites (vectors 5, encoder 14 + 1 ignored throughput, writer 11, fixture 4).
  - GAPS §13.1 XPress9 row ❌ 0 → ✅ 4 (§13 1.1 → 1.2).
- **Open**: Desktop opening a PBIX written with it (wave 2); the ADR-0003 legal review now covers the encoder too.

### BIcraft port, Phase 1: inventory and parity scorecard

- **What**:
  - Pinned BIcraft at `688fe948a6b41111b88e6b553aa31bd065201773` (v0.13.0, the playbook baseline) and read every crate at that commit.
  - New [GAPS.md §13 "BIcraft parity"](GAPS.md#13-bicraft-parity): 61 rows in seven groups (formats and writers, engines, report and visuals, tools, connectors, server and cloud, app and packaging). Each row has DashCraft's 0–5 score, the target crate, the validation level and the phase. §1 *PBIX write* moves from n/a to 0, since it is now in scope.
  - [PORTING-BICRAFT.md](PORTING-BICRAFT.md) §4:
    - The † rows now say what each crate does:
      - `rdata` is a read-only R XDR parser;
      - `access`, `sqlite` and `duckdb` are pure-Rust local-file readers;
      - `env` covers app settings and portable mode, not server configuration;
      - `controller` is a Kubernetes controller;
      - `tsbuild` is excluded.
    - Wrong rows are corrected:
      - `scan` holds storage-engine kernels, not detection;
      - `view` and `parts` belong to the browser app;
      - BIcraft's `dax` is a validator; its evaluator is in `engine`.
  - [ROADMAP](ROADMAP.md#bicraft-port-and-platform-expansion-adr-0031): Phase 1 is ticked and the eight Phase 2 waves are listed. New open item: CLDR-derived culture data.
- **Why**: Phase 1 of ADR-0031; later waves need exact gap lists.
- **Numbers**:
  - DAX: BIcraft's catalog has 92 names DashCraft lacks. BIcraft evaluates about 30 of them (week time intelligence, visual calculations, `INFO.VIEW.*`); the other 59 are signatures only (mostly Excel financial functions).
  - M: BIcraft registers 170 functions DashCraft lacks; 152 are outside data access.
  - §13 averages 1.1 (4 ✅, 22 🟡, 33 ❌, 2 n/a). §1 goes from 3.5 to 3.4.
  - Docs only; no code ported.

### Screen-reader runs paused

- **What**:
  - `.github/workflows/screen-reader.yml` now runs only on **Run workflow**. The pull-request and weekly triggers are removed.
  - `docs/ci.md`, AGENTS.md §4, ADR-0031 and the porting playbook say the runs are paused and that nothing waits on A6.
- **Why**: Orca (16 cases) and VoiceOver (4–8) started failing after a runner-image change; rerunning a commit that had passed gave the same failures. The owner chose to stop screen-reader work for now. NVDA still passed.
- **Open**: to resume, restore the triggers (see `docs/ci.md`) and fix or re-baseline the Orca and VoiceOver steps.

### BIcraft port guideline (ADR-0031)

- **What**:
  - New [ADR-0031](adr/0031-bicraft-port-and-platform-expansion.md):
    - port BIcraft where it is ahead, under MIT with attribution from the first copied commit;
    - the app moves to egui, superseding ADR-0001; Tauri stays until the parity checklist passes, accessibility included;
    - PBIX writing and encoders are in scope;
    - four modes from one registry: local, own `dashcraft-server`, Microsoft Fabric, and the Power BI service and Microsoft services;
    - network only opt-in and user-initiated; embedded scripts still never run.
  - New playbook [PORTING-BICRAFT.md](PORTING-BICRAFT.md): non-negotiables, the wave workflow with a pinned BIcraft SHA (baseline `688fe94`, v0.13.0), attribution mechanics, a map of all 76 BIcraft crates to DashCraft targets, phases 0–6, and a per-wave checklist.
  - Related updates:
    - AGENTS.md: rules 1, 5 and 9, §1 and §4;
    - Copilot instructions;
    - ADR index;
    - DESKTOP-PLAN: non-goals, M27 and M30;
    - ROADMAP: M27, M30 and the new phase list.
- **Why**: the owner wants DashCraft to be a superset of BIcraft that runs everywhere a Power BI user works; future agents need one guide for the port.
- **Numbers**: docs only; no code ported yet.

## 2026-12-22

### Release v0.7.0

- **What**: version 0.7.0 (`scripts/set-version.sh`: `Cargo.toml`, `Cargo.lock`, `fuzz/Cargo.lock`,
  `app/package.json`, `app/package-lock.json`). CHANGELOG `[Unreleased]` moved under `[0.7.0] —
  Advanced modeling and security` with a summary; new empty `[Unreleased]`. The 34 new commands
  already say `since 0.7.0`, so `docs/COMMANDS.md` is unchanged; `THIRD_PARTY_NOTICES.md`
  regenerated after the Dependabot bumps (#191–#196). Release status in README, AGENTS.md §1,
  ROADMAP (v0.7.0 row, an "In v0.7.0" table, M11 marked released), DESKTOP-PLAN (baseline
  through v0.7.0, registry count, M11 status), the GAPS §9 registry row and the MCP example's
  `serverInfo.version`.
- **Why**: DESKTOP-PLAN M11, advanced modeling and security, is complete (#179–#190). A release
  review of `v0.6.0..dev` found no critical or high issue; its one medium finding (a table
  definition change that drops a column kept the roles' OLS `columnPermission` entries for it)
  is fixed in this release: `SetTableDefinition` removes them like `DeleteColumn`, in the same
  undo step (`redefining_a_table_drops_the_column_permissions_of_removed_columns`).
- **Numbers**: 183 `pbi-ops` commands (149 in v0.6.0) plus 9 `ai.*` commands; `cargo test --locked
  --no-fail-fast` 2,118 passed, 0 failed, 2 ignored (Windows); `cargo test -p dashcraft-app` 32
  passed; app `npm test` 242 passed; `cargo xtask perf --quick`: 14 ok, 3 over target (P05 373 ms,
  P18 476 ms, known misses; P09 55.6 ms, 48.2 ms within target in a full run), 0 over max; the
  release workflow dry run built all 14 targets.

## 2026-12-19

### M11 acceptance: advanced modeling and security complete

- **What**: the Acme generator (`scripts/examples/gen_acme.py`) adds the OLS role
  `Customer Privacy` (Customers[Email] `metadataPermission: none`) and the culture `de-DE`
  (captions of the Orders objects on the Overview page), with `objectLevelSecurity` and `culture`
  in `expected.json`/`EXPECTED.md` and checks in `check_acme.py`. Tests:
  `acme_customer_privacy_role_hides_only_the_email_column` (`roles.rs`),
  `acme_second_culture_relabels_and_is_recreated_byte_identical` (`translations.rs`) and the
  table-driven `acme_files_stay_byte_identical_after_adding_and_removing_each_m11_object`
  (`save.rs`, nine object kinds; perspectives, cultures, synonyms and functions have their own). The model doc lists each role's hidden tables and columns.
  Ground truth: `acme-calcgroup-rls` gains 6 OLS cases (including the OLS and RLS mix that
  Desktop refuses too); the groundtruth test turns a refused View as into an error outcome.
  `GENERATESERIES` over doubles now adds the step repeatedly, as Desktop does (it had rounded
  `start + k × step`; `GENERATESERIES(0, 0.3, 0.1)` has 3 rows in Desktop). App: Manage roles,
  Perspectives, Translations and the calculation items stay focusable while an edit applies,
  offset focus rings on primary buttons, 24 px targets, `aria-controls` only when expanded; new
  `scripts/app-checks/advanced-modeling-a11y.mjs` and
  [accessibility/m11-advanced-modeling.md](accessibility/m11-advanced-modeling.md).
- **Why**: DESKTOP-PLAN M11 acceptance criteria 1–7; M11 ticked in DESKTOP-PLAN and ROADMAP.
- **Numbers**: `acme-calcgroup-rls` 32 of 32 and `dax-functions` 574 of 574 identical to Power BI
  Desktop 2.161; `check_acme.py` all checks pass; A1–A5 audit 94 passed, 0 failed. Open: A6
  (screen-reader journeys through the M11 editors); `format-cultures` and `tmdl-modeling` are
  still unrecorded. Commits a7bfce6 (example and tests), d29ef9c (ground truth,
  `GENERATESERIES`), 4b35793 (app accessibility) and the docs commit after them.

### Self-referencing relationships decided from Desktop (M11.11)

- **What**: new ground-truth suite `model-edits` (`"language": "edit"`, `gen_corpus.py`
  `model_edits_suite`) and recorder `scripts/groundtruth/Record-ModelEdits.ps1`: each case is a
  model edit made with TOM on the dax-lab model open in Desktop and saved to its engine; the
  recording keeps `ok` or `refused` and the engine's message (GT-4 session s26, Desktop 2.161).
  Desktop refuses a relationship from a table to itself (active, inactive, one column): *The table
  'Emp' has a relationship to itself … This is not supported.*, and does not open a project whose
  TMDL has one. So `ENG007` stays: its message (`pbi-engine`) and the `CreateRelationship`
  refusal (`pbi-model`) cite Desktop and point to `PATH`. `pbi-session`'s groundtruth test
  `model_edits_match_power_bi_desktop` checks `validate_relationship_edit` against the recording;
  `xtask groundtruth` and `Record-GroundTruth.ps1` know the new language.
- **Why**: DESKTOP-PLAN M11.11 (acceptance 7); GAPS §4 *Self-referencing relationships* ❌ 0 → ✅ 4
  (§4 average 3.9 → 4.1).
- **Numbers**: 4 recorded cases (3 refused, 1 control accepted), all matching; 1 new engine unit
  test. Open: DashCraft opens a file with such a relationship (with the warning) where Desktop
  stops with "Issues were found"; `tmdl-modeling` (whose `relationship/same-table` case TOM's
  reader loads: the reader does not check it) and `format-cultures` are still unrecorded.

### Model settings (M11.10)

- **What**: `pbi-model`: `SetModelSettings` (discourage implicit measures, compatibility level,
  culture, `sourceQueryCulture`; the inverse restores the old values) and `compatibility.rs`
  (the known levels and a table of the minimum level per feature DashCraft models, verified
  against the TOM keyword catalog or marked GT-4 unverified); `well_summarizes_columns` in
  `report_wells.rs`. `pbi-ops` `commands/model_settings.rs`: `model.settings.get` and
  `model.settings.update` (raise only, to a known level not below what the model uses; exact
  `pbi-locale` cultures; auto date/time through the M10.9 plan shared with
  `model.autoDateTime.set`; one `CommandGroup`, one undo step). `report.visual.addField` and
  `moveField` refuse a column in a summarizing well when implicit measures are discouraged
  (field parameters allowed). New edge `pbi-ops → pbi-locale` (L5 → L0). App: Options →
  CURRENT FILE → **Regional settings** and **Model** (`ModelSettingsOptionsPage.svelte`,
  `app/src/lib/modelSettings.ts`).
- **Why**: DESKTOP-PLAN M11.10. Default summarization is each column's `summarizeBy`
  (`model.column.update`), not a TOM model property, so it gets no model-level setting.
- **Numbers**: 2 new commands (181 → 183). `crates/pbi-ops/tests/model_settings.rs` 5 tests
  (one undo step, refusals without an edit, the feature check on a 1500 copy, every Acme TMDL
  file byte-identical after set and revert, discouraged implicit measures in the wells);
  5 unit tests in `pbi-model` and `pbi-ops`; `app/tests/modelSettings.test.ts` 5 tests. Open:
  `report.visual.changeType` and the Data pane's Σ; GT-4 for the unverified levels and the
  locale-for-import mapping; GT-2 for Desktop's refusal of implicit measures.

### User-defined model functions (M11.9)

- **What**: `pbi-model` types model functions (`semantic/function.rs`; `CreateFunction`,
  `UpdateFunction`, `DeleteFunction` in `command/function.rs`); `pbi-tmdl` reads and writes
  `function` objects (`functions.tmdl`, `///` descriptions, quoted dotted names) and `pbi-tmsl`
  `model.functions[]`, unknown properties kept. `pbi-dax` evaluates model functions through the
  query UDF machinery (`Model::functions`, a query `DEFINE FUNCTION` shadows them) and tracks
  `Dependency::Function`; `pbi-session` recalculates calculated columns that call a changed
  function and lists a function's callers (`dependents.rs`); renames of tables, columns and
  measures rewrite function bodies (`Snapshot::Function`, `pbi_dax::rename_function_references`),
  and deletes list the functions that use the object and their callers. `pbi-ops` `model.function.create`,
  `.update`, `.delete` (`dryRun`, callers listed); the Model explorer lists typed functions with
  their parameters. App: Functions section **New function** / **Edit function** / Delete
  (`FunctionDialog.svelte`, `app/src/lib/functions.ts`).
- **Why**: DESKTOP-PLAN M11.9 and the GAPS §3 *User-defined functions* row (2).
- **Numbers**: 3 new commands (178 → 181). `crates/pbi-ops/tests/functions.rs` 4 tests (create,
  call from a measure, a calculated column and a query, update with recalculation, rename callers,
  dry-run and delete with undo; validation; measure, column and table renames rewriting a
  function body with undo, and a measure delete listing the function and its caller; every Acme
  TMDL file byte-identical after adding and removing a function); `pbi-model` +2, `pbi-tmdl` +1,
  `pbi-tmsl` +1, `pbi-dax` +2, `pbi-session` +4; app unit tests 223 (+5 in `app/tests/functions.test.ts`). GAPS §3 UDF row 2 → 3 (§3 average
  3.8 → 3.9).
- **Open**: `EXPR` parameters bound by value and `DEFINE COLUMN` (M13.2); renames do not rewrite
  callers; PBIX metadata functions not read. GT-4: the layout Desktop or TOM writes for a new
  function (property order, `ref function` lines, TOM JSON key order, accepted names).

### Q&A linguistic schema: synonyms (M11.8)

- **What**: `pbi-model` reads a culture's `linguisticMetadata` (Desktop's Q&A JSON schema) into a
  typed synonyms view (`semantic/linguistic.rs`) and edits it in the text (`json_text.rs`, a
  bounded formatting-preserving JSON rewrite: only the touched entity's `Terms` change, key
  order, unknown keys, number spellings and other entities stay byte for byte); generated terms
  no longer wanted become `Deleted`, new terms and entities `Authored`; XML metadata is
  read-only. `SetCulture` carries the edit; renames of tables, columns and measures rewrite the
  entity bindings (keys kept) and deletes remove the bound entities, undo restores them;
  clearing the leftover synonyms of an object the model no longer has removes its entities and
  their relationships. Rewrites and culture checks use hashed lookups (linear: 50k entities edited,
  renamed and deleted in 9 s in a debug build, 43 s before).
  `pbi-ops` `model.synonyms` and `model.synonyms.set` (adds the default culture, else
  en-US, in the same undo step when the model has none). App: a **Synonyms** field per culture in
  the Properties pane for tables, columns and measures (`app/src/lib/synonyms.ts`; a read-only
  field is described by its reason). New fuzz target `linguistic`.
- **Why**: DESKTOP-PLAN M11.8 (the base of M23.5 Q&A and M23.6 Q&A setup); GAPS §4 gains a
  *Q&A linguistic schema* row (3).
- **Numbers**: 2 new commands (176 → 178). `crates/pbi-ops/tests/synonyms.rs` 6 tests (set,
  undo, redo, renames and deletes, errors, save and reopen; every Acme TMDL file byte-identical
  after adding and removing synonyms; a Desktop-shaped schema edited losslessly, generated term
  → `Deleted`, `Weight` spellings kept, table delete and undo; XML read-only; PBIT round
  trip; leftovers of a missing column cleared); `pbi-model` +14 unit tests; app unit tests 223 (+5 in `app/tests/synonyms.test.ts`);
  `scripts/app-checks/synonyms.mjs` 19/19 and `translations.mjs` 33/33 on Windows / WebView2;
  fuzz targets 21 → 22 (200k mutations of `linguistic` clean in a local harness).
- **Open against Desktop**: GT-4 for the JSON Desktop writes for authored terms and new entities
  (entity key form and collisions, `Weight`), whether it re-keys entities on rename and how it
  cleans up relationships and phrasings on delete; hierarchy and level synonyms and the rest of
  Q&A setup are M23.6.

### Numeric range (what-if) parameters (M11.3)

- **What**: `pbi-core` `what_if.rs`: a what-if parameter's definition (whole, decimal or fixed
  decimal; minimum, maximum, increment, default), validation, Desktop's shape (calculated
  table `GENERATESERIES(…)`, column `<Name>` `[Value]` with `ParameterMetadata`, measure
  `<Name> Value = SELECTEDVALUE(…)` on the table), read back and redefinition. `pbi-ops`
  `commands/what_if.rs`: `model.whatIf.create` (table, measure and an optional single value
  slider on a page in one `CommandGroup`, one undo step), `model.whatIf.update`,
  `model.whatIf.get`. `pbi-dax`: `GENERATESERIES` computes `start + k × increment` (exact
  decimals, the end kept). `pbi-render`: slicer mode `Single` (one box and handle, a step from
  the values). `pbi-ops` canvas: `canvas.setRange` filters single sliders with `column =
  value`; a page's newly saved slicer selection becomes the canvas state (an added slider
  starts at its default). App: Modeling → **New parameter → Numeric range**
  (`NumericRangeDialog.svelte`, `app/src/lib/whatIf.ts`), single sliders snap to the step;
  `scripts/app-checks/what-if.mjs`.
- **Why**: DESKTOP-PLAN M11.3 and the M11 outcome "add a what-if parameter".
- **Numbers**: 3 new commands (173 → 176). `crates/pbi-ops/tests/what_if.rs` 3 tests (slider
  0 / 25 / 50 / cleared drive a measure: 1830 / 1372.5 / 915 / default; exact TMDL with and
  without lineage tags; validation, naming, update, undo/redo); 5 new `GENERATESERIES` cases;
  `app/tests/whatIf.test.ts` 6 tests; `what-if.mjs` 24 checks and `field-parameters.mjs` 24
  checks pass on Windows. Open against Desktop (GT-4): `ParameterMetadata`,
  partition and measure placement, `CURRENCY` arguments, slider geometry and mode literal,
  Desktop's value cap; GT-2 for decimal `GENERATESERIES`. Open: before the first refresh the
  new table has no rows (calculated tables are computed with the data), so the slider is empty
  until a refresh; Desktop fills it at once.

### Translations and cultures (M11.7)

- **What**: `pbi-model` types a culture's translations (`semantic/translation.rs`: caption,
  description and display folder of the model, tables, columns, measures, hierarchies and levels)
  over the file's TMDL or TMSL shape (converted by `pbi-core` save; annotations, linguistic
  metadata and other translations kept), with `CreateCulture`, `DeleteCulture` and
  `SetCulture` commands (`command/culture.rs`); renames and deletes of tables, columns,
  measures, hierarchies and levels update the translations (undo restores them). `pbi-ops`
  `model.cultures`, `model.culture.create`/`delete`, `model.translation.set`; `security.viewAs`
  takes a `culture` and reports `culture` and `translations` (`pbi-session` `ViewAs.culture`; not
  security, queries unchanged); canvas, `render` and PDF relabel display names with the captions
  (headers, axes, legends, card labels, auto titles, slicer headers; the aggregation prefix such
  as *Sum of* stays English). App: Modeling → **Translations** (`TranslationsDialog.svelte`, an
  editor grid, a DashCraft addition), View as offers a culture and the Data pane shows captions
  and translated display folders (`app/src/lib/translations.ts`).
- **Why**: DESKTOP-PLAN M11.7 and the GAPS §4 *Translations* row (1).
- **Numbers**: 4 new commands (169 → 173). `crates/pbi-ops/tests/translations.rs` 4 tests (edits
  with undo, validation and the saved TMDL; translations follow renames and deletes; every Acme
  TMDL file byte-identical after adding and removing a culture; View as a culture reports its
  captions and restricts nothing; canvas and `render.page` label fields with the captions); `pbi-model` +10 unit tests, `pbi-tmdl` +3
  (`tests/translations.rs`), `pbi-session` +1, `pbi-tmsl` test extended; app unit tests 212 (+6
  in `app/tests/translations.test.ts`); `scripts/app-checks/translations.mjs` 33/33,
  `perspectives.mjs` 39/39 and `roles.mjs` 44/44 on Windows / WebView2. GAPS §4 Translations
  1 → 4, §10 +1 row.
- **Open against Desktop**: GT-4 (the TMDL Desktop's TMDL view or TOM writes for a new culture:
  the `cultures/<name>.tmdl` layout, `ref cultureInfo` order in `model.tmdl`, blank lines); GT-2
  (how the Desktop-hosted engine applies a culture's captions to clients). PBIX files'
  translations are not read from the metadata tables yet; the Acme generator's second culture
  (M11.7 acceptance 2) is still to come; synonyms are M11.8.

### Field parameters (M11.2)

- **What**: `pbi-core` `field_parameter.rs`: read a field parameter (a calculated table whose
  display column's `relatedColumnDetails` groups by a column of the same table; fields from the
  partition's `NAMEOF` rows), build one in Desktop's shape (display `[Value1]`, hidden
  `<Name> Fields` `[Value2]` with `ParameterMetadata`, hidden int64 `<Name> Order` `[Value3]`,
  `= calculated` partition, injectable lineage tags) and redefine its rows keeping columns and
  lineage tags. `pbi-ops` `commands/field_parameter.rs`: `model.fieldParameter.create`, `get`,
  `update` over the generic `CreateTable` / `ReplaceObjects` document commands (one undo step,
  journaled, recalculated without a refresh, saved in place; delete with `model.table.delete`).
  `pbi-render` `query/field_param.rs`: a role using a parameter (Desktop's
  `queryState.<role>.fieldParameters`, or the display column bound directly) is replaced by the
  fields of the parameter rows visible in the visual's filter context, in order, with display
  names; also in `export.visualData`. `pbi-dax` needed nothing (`NAMEOF` and table constructors
  were there). Acme generator `fieldParameter` case (*Sales Metric*: Total Sales / Units Sold by
  region, per selection) in `expected.json`, `EXPECTED.md` and `check_acme.py`. App: Modeling →
  **New parameter → Fields** / **Edit fields** (`FieldParameterDialog.svelte`,
  `app/src/lib/fieldParameters.ts`), `scripts/app-checks/field-parameters.mjs`.
- **Why**: DESKTOP-PLAN M11.2 and acceptance criterion 2 (field parameter part).
- **Numbers**: 3 new commands (166 → 169). `crates/pbi-ops/tests/field_parameters.rs` 2
  tests (Acme case end to end: create, slicer per selection, `export.visualData` values equal to
  `expected.json`, exact TMDL, PBIT round trip; default names, validation, update/undo/redo,
  delete), `crates/pbi-render/tests/field_parameters.rs` 4, `pbi-core` unit tests 6;
  `check_acme.py` 462 passed, 0 failed; app node tests 201 (6 new).
- **Open**: GT-4 items listed under M11.2 in DESKTOP-PLAN (column names, `ParameterMetadata`,
  `PBI_Id`, default name, undo labels, slicer column, matrix `active`); authoring Desktop's
  resolved projections; *Add slicer to this page*; GT-2 cases.

### Perspectives (M11.6)

- **What**: `pbi-model` types perspective membership (`semantic/perspective.rs`:
  `PerspectiveTable` with `includeAll` and column, measure and hierarchy members) over the file's
  TMDL or TMSL shape (converted by `pbi-core` save), with `CreatePerspective`,
  `DeletePerspective` and `SetPerspective` commands; table, column, measure and hierarchy
  renames and deletes update the members (undo restores them). `pbi-vertipaq` reads the PBIX
  `Perspective*` metadata tables. `pbi-ops` `model.perspectives` and
  `model.perspective.create`/`update`/`delete`; `security.viewAs` takes a `perspective` and
  reports `perspectiveObjects` (`pbi-session` `ViewAs.perspective`; not security, queries
  unchanged). App: Modeling → **Perspectives** (`PerspectivesDialog.svelte`, a DashCraft
  addition), View as offers a perspective and the Data pane lists only its objects
  (`app/src/lib/perspectives.ts`).
- **Why**: DESKTOP-PLAN M11.6 and the GAPS §4 *Translations, perspectives* row (1).
- **Numbers**: 4 new commands (162 → 166). `crates/pbi-ops/tests/perspectives.rs` 3 tests (edits
  with undo and validation; members follow renames and deletes with the exact saved TMDL; every
  Acme TMDL file byte-identical after adding and removing a perspective; View as a perspective
  keeps row counts, measures and DAX unchanged, combines with Region West and follows a rename);
  `pbi-model` +9 unit tests; `pbi-tmdl`, `pbi-tmsl`, `pbi-core`, `pbi-session` +1 each,
  `pbi-vertipaq` metadata test extended; app unit tests 205 (+6 in
  `app/tests/perspectives.test.ts`); `scripts/app-checks/perspectives.mjs` 39/39 on Windows /
  WebView2. GAPS §4 Perspectives 1 → 4 (split from Translations; §4 average 3.7), §10 +1 row.
- **Open against Desktop**: GT-4 (the TMDL Desktop's TMDL view or TOM writes for a new
  perspective: member order, blank lines, `includeAll` with listed members); GT-2 (how the
  engine Desktop hosts exposes a perspective to clients). `roles.mjs` (M11.5) fails its
  *Ctrl+Z brings it back* step: its expected undo labels miss *Edit object security …*.

### Object-level security (M11.5)

- **What**: `pbi-model` types object-level security on `TablePermission` (`MetadataPermission`,
  `ColumnPermission`; read and written over the file's TMDL or TMSL shape, converted by
  `pbi-core` save) and `check_role` validates column names. `pbi-ops`
  `security.role.setObjectPermission` (table and column `metadataPermission`, one undo step,
  relationship-chain check); `security.viewAs` reports `hiddenObjects`; `model.inspect` lists
  `metadataPermission` and `columnPermissions`. `pbi-engine` `with_object_security` drops hidden
  tables and columns from the restricted copy (`Relationships::without_tables`); `pbi-session`
  computes the hidden objects of the viewed roles (`HiddenObjects`: tables, columns and the
  measures reading them), queries run against a model without them, and object security of one
  role with row filters of another fails with `ObjectSecurityMix`. App: Manage roles →
  **Object security** (`app/src/lib/ols.ts`), the Data pane hides secured objects under View as.
- **Why**: DESKTOP-PLAN M11.5 and the GAPS §4 object-level security row (0).
- **Numbers**: 1 new command (161 → 162). `crates/pbi-ops/tests/roles.rs` +2 (edit, validate,
  save in both formats with undo/redo; Acme with `Customers[Email]` and `Web Sessions` hidden:
  queries and session visuals fail, the other `expected.json` measures and Executive Summary
  cards unchanged, an `Orders` chain refused); `pbi-session` `tests/security.rs` +1; `pbi-engine`
  `m2m_security.rs` +1; `pbi-model` +2 unit tests; app unit tests 199 (+4 in
  `app/tests/ols.test.ts`); `roles.mjs` extended with OLS steps (not run here). GAPS §4 OLS row
  0 → 4 (§4 average 3.4 → 3.7).
- **Open against Desktop**: GT-2 (an object hidden by one viewed role and granted by another, we
  show it; calculated columns and tables reading secured columns keep their values; sort-by and
  hierarchies on secured columns; the exact error text and relationship-chain rule; View as with
  RLS and OLS roles mixed) and GT-4 (the saved shape of new permissions).
- **Review fixes** (follow-up commit): renaming a column renames the roles' columnPermission
  entries (RenameColumn), deleting one removes them (DeleteColumn, undo restores them
  byte-identical), role edits keep entries whose column is gone and setObjectPermission with
  default clears them; the PBIX reader reads the ColumnPermission metadata table
  (MetadataPermission 1 None, 2 Read). Tests: pbi-ops roles +1, pbi-model +1,
  pbi-vertipaq metadata test extended.

## 2026-12-18

### Roles and RLS editor (M11.4)

- **What**: `pbi-model` role commands (`command/role.rs`: create, rename, set description,
  model permission and members, set or clear a table permission, delete, each with an exact
  inverse and its undo label) and typed member helpers on `Role` (members stay in `extra`, TMDL
  `member` objects and TMSL `members` keep their other properties). `pbi-ops`
  `commands/roles.rs`: `security.role.create`, `security.role.update`, `security.role.delete`,
  `security.role.setTablePermission` (DAX or simple rules compiled to DAX: comparisons, `IN`,
  `NOT IN`, `CONTAINSSTRING`, `ISBLANK`, and/or); a DAX parse error is kept with a warning,
  every edit is journaled, an active View as follows renames, deletes and filter edits without a
  refresh, and `security.roles` lists `memberNames`. `pbi-core` save converts member shapes
  between TMDL and TMSL. Cross-table RLS: `pbi-engine` `security_sources` and
  `with_row_security_except`; `pbi-session` evaluates each role's filters in dependency order
  against the rows the same role allows in the tables they read, and refuses a cycle with
  `RoleFilterCycle` (a `query` error naming the role and tables). App: Modeling → **Manage roles**
  (`ManageRolesDialog.svelte`, helpers in `app/src/lib/roles.ts`), `scripts/app-checks/roles.mjs`.
- **Why**: DESKTOP-PLAN M11.4 and the GAPS RLS row ("Role filters that read another secured
  table see all of its rows").
- **Numbers**: 4 new commands (157 → 161). `crates/pbi-ops/tests/roles.rs` 6 tests (create,
  update, delete with undo/redo; validation; View as without refresh; save in place and round
  trip with untouched files byte-identical; TMSL member properties; Acme `Region West` deleted
  and recreated from a rule saves byte for byte with the `expected.json` RLS values); `pbi-model`
  7 unit tests; `pbi-session` `tests/security.rs` +1 (cross-table filters and the cycle error);
  app unit tests 194 (+7 in `app/tests/roles.test.ts`); `roles.mjs` (port 9355) 35/35 checks.
- **Open against Desktop**: GT-4 (Desktop-saved roles: default names, the rule builder's DAX,
  member shapes, undo labels) and GT-2 (cross-table and multi-role results: each role sees only
  its own security in the tables it reads, then roles are united); Desktop stages the dialog's
  edits until Save, ours apply one by one; object-level security is M11.5.
- **Review fixes**: rule values are typed by the column's data type on the server: dates
  (`YYYY-MM-DD`, optionally with a time) compile to `DATE(…)` (`+ TIME(…)`), numbers and
  booleans are checked, and a value that does not fit its column is refused with
  `invalidParams` instead of compiling to a text comparison that fails every View as;
  `contains` compares text. The dialog checks dates the same way (`roles.rs` unit test,
  `date_rules_filter_by_date`, `app/tests/roles.test.ts` +1).

### Calculation groups editor (M11.1)

- **What**: `pbi-model` `SetCalculationGroup` (a group's precedence, description, selection
  expressions and items as one undoable command with its label; `check_group` refuses duplicate
  item names) and `SetDiscourageImplicitMeasures`; `CreateTable` accepts calculation-group tables.
  `pbi-session` recalculation rebuilds a calculation-group table's rows (`calculation_group_batch`)
  when its items change, so measures under its items change without a refresh. `pbi-ops`
  `commands/calc_group.rs`: `model.calcGroup.create` (Desktop's shape: a `Name` column with
  `sourceColumn: Name` sorted by a hidden int64 `Ordinal`, partition `= calculationGroup`, lineage
  tags from the injectable generator, the next free precedence, a first item; turns on
  `discourageImplicitMeasures` in the same undo step), `model.calcGroup.get`/`update`
  (precedence, description, multiple-or-empty and no-selection expressions with their format
  string expressions, set or cleared) and `model.calcItem.create`/`update`/`delete`/`move`
  (ordinals renumbered on create, delete and move); a precedence another group has is refused,
  DAX parse errors are kept with a warning, every edit is journaled and saved in place (TMDL and
  `model.bim`); groups are deleted with `model.table.delete`. App: Modeling and Model view Home →
  **Calculation group**, calculation items selectable in the Model explorer and edited in the
  formula bar (`Name = expression`), the Properties pane's group editor (precedence, selection
  expressions, items: add, move, delete, name, expression, format string expression,
  description); helpers in `app/src/lib/calcGroups.ts`; `scripts/app-checks/calc-groups.mjs`.
- **Why**: DESKTOP-PLAN M11.1, the first step of M11 (advanced modeling), and the GAPS §10
  modeling rows.
- **Numbers**: 8 new commands (149 → 157). `crates/pbi-ops/tests/calc_groups.rs` 3 tests:
  acceptance criterion 1 (Acme `Time Calc` deleted and recreated through the commands saves
  `Time Calc.tmdl` byte for byte, the `expected.json` calculation-group values pass before and
  after a reopen), Desktop's shape with *Discourage implicit measures* and its undo, and items
  created, changed, moved and deleted without a refresh with undo/redo, refusals, PBIP save and
  reopen and a PBIT (`model.bim`) round trip; unit tests in `pbi-model` (2) and `pbi-ops` (1);
  `cargo test -p pbi-ops` all pass; app unit tests 180 → 186 (`app/tests/calcGroups.test.ts`);
  `calc-groups.mjs` (port 9354) 29/29 checks, `new-measure-table.mjs` 37/37, `model-view.mjs`
  42/42, `date-table.mjs` 40/40.
- **Open against Desktop (GT-4)**: Desktop 2.159 saves items without `ordinal` and the group
  without a partition (the commands follow the committed example's shape); the default names,
  the default precedence (highest + 1), the undo labels and whether Desktop refuses a duplicate
  precedence are unverified; item renames do not follow into report filters or DAX string
  literals; *Discourage implicit measures* stays on after the group is deleted; GT-2 differential
  tests of edited groups.
- **Review fixes**: items are put in `ordinal` order (none last, stable) before an add at an
  index, a delete or a move, and listed in that order by `model.calcGroup.get`, the Model explorer
  and the Properties pane (`orderedItems`), so a file listing items out of ordinal order is no
  longer reordered by an edit; `model.calcGroup.update` changes an existing selection expression
  in place, keeping its annotations and unknown properties. +2 `calc_groups.rs` tests (5), app
  unit tests 186 → 187.

### Release v0.6.0

- **What**: version 0.6.0 (`scripts/set-version.sh`: `Cargo.toml`, `Cargo.lock`, `fuzz/Cargo.lock`,
  `app/package.json`, `app/package-lock.json`). CHANGELOG `[Unreleased]` moved under `[0.6.0] —
  Modeling core` with a summary; new empty `[Unreleased]`. The 19 new commands already say
  `since 0.6.0`, so `docs/COMMANDS.md` is unchanged and `THIRD_PARTY_NOTICES.md` is up to date.
  Release status in README, AGENTS.md §1, ROADMAP (v0.6.0 row, an "In v0.6.0" table, M10 marked
  released), DESKTOP-PLAN (baseline through v0.6.0, registry count, M10 status), the GAPS §9
  registry row and the MCP example's `serverInfo.version`. Perf scenario P23 expected the
  pre-M10.6 behaviour (a duplicate one-side key as a warning); since #167 Desktop's `REL003`
  refuses it, so `perf_ops.rs`, `perf/budgets.toml` and `docs/perf.md` now expect the error.
- **Why**: 15 first-parent commits since v0.5.0 (#161–#175): DESKTOP-PLAN M10, the modeling core,
  is complete. A release review of `v0.5.0..dev` found no critical or high issue; its one medium
  finding (a date column retyped away from date kept its auto date/time table) is fixed by #175
  before the release.
- **Numbers**: 149 `pbi-ops` commands (130 in v0.5.0) plus 9 `ai.*` commands; `cargo test --locked
  --no-fail-fast` 1,977 passed, 0 failed, 2 ignored (Windows); `cargo test -p dashcraft-app` 32
  passed; `cargo xtask perf --quick`: 14 ok, 2 over target (P05 353 ms, P18 420 ms; known misses),
  0 over max, P23 an error before the fix (full run after it: 2.13 ms, target 100); P09 42.6 ms
  and P25 211 ms, both within target.

### Fix: a date column's type change away from date removes its auto date/time table (#175, 49a8dbb)

- **What**: `SetColumnProperties` (`model.column.update`) and `SetTableDefinition`
  (`model.table.update`, `model.enterData.update`) now remove a column's own local date tables,
  their `datePartOnly` relationships and its variations to them when its type stops being a date
  or date/time (`Model::local_date_tables_lost`), in the same undo step as the type change (undo
  and redo exact, the local table's data kept for undo). Date → date edits, non-date columns and
  local tables shared with another column's variation are untouched; a change to date still adds
  no table until the option is toggled.
- **Why**: release review: the hidden `LocalDateTable_`, relationship and variation stayed
  behind, so the hierarchy returned one blank year and saves wrote the dangling structure.
- **Numbers**: tests: `pbi-model` 3
  (`a_date_column_retyped_to_text_loses_its_local_date_table`,
  `a_date_column_kept_a_date_keeps_its_local_date_table`,
  `a_table_definition_retyping_a_date_column_deletes_its_local_date_table`; the first and third
  fail without the fix, the second guards date → date) and `pbi-ops`
  `retyping_a_date_column_away_from_date_deletes_its_local_date_table` (Acme
  `Customers[Join Date]` → text, undo, redo; fails without the fix); `pbi-model` 138, `pbi-ops`
  auto_date_time 7, e2e 43.

## 2026-12-17

### M10 complete: modeling core acceptance, rebuild test, P25

- **What**: M10 (modeling core) is done: #161–#172 and #174 (New column, New measure and New
  table, type inference, Mark as date table, hierarchies and folders, relationships, Table view
  editing, Enter data, Model view editing, dependency-aware delete and the linter after edits,
  groups and bins, auto date/time, format controls, dynamic format strings and KPIs) and this
  acceptance change, #173. `crates/pbi-ops/tests/rebuild.rs`
  (`acme_model_rebuilds_through_registry_commands`) strips a copy of the Acme Outfitters example
  of its 32 measures, 10 calculated columns, 2 calculated tables, 2 hierarchies and 8
  relationships through the delete commands, recreates them through 76 registry commands (lineage
  tags and relationship names injected, as ADR-0014 allows; the 5 currency formats through
  `model.format.describe` and `model.measure.update {format}`, Sales (Scaled)'s dynamic format
  string through `formatStringDefinition`) and checks the model value for value, the saved TMDL
  byte for byte and every `expected.json` value that follows from the model (measures unfiltered
  and per report, the 39 page cards through `canvas.render`, roles through `security.viewAs`, the
  drill steps, row counts after a reopen). The command count per command id is pinned, and only
  what a create cannot set is updated after it. New perf scenario P25 `calc-column-1m`
  (`model.column.create` over 1M rows, 500 / 1500 ms). `pbi-session`: `model.column.create`
  without a data type evaluated the new column twice (type inference, then the recalculation);
  the inferred values are now kept (`created::PendingColumn`, weak references to the snapshot and
  model it was computed on) and reused when the edit only adds that column. Regression in
  `calculated_column_create_through_the_registry` (`e2e.rs`): a batch that changes a measure the
  new column uses must not reuse the stale values. M10 and its items are ticked in DESKTOP-PLAN
  and ROADMAP; the GAPS §10 modeling row goes from 🟡 2 to ✅ 4 (§10 average 2.1 → 2.3).
- **Why**: DESKTOP-PLAN M10 acceptance criteria 1–6; the plan's acceptance section maps each
  criterion to its test or status.
- **Numbers**: registry 149 commands. P25 median 498.6 → 258 ms (min 219, p95 284; target 500)
  on the 12-core Windows desktop while other builds ran; P09 47.1 ms on dev 03f478d with the
  machine mostly idle (target 50, max 150; an earlier 69.3 ms reading was taken under load). The
  rebuild test runs its 76 commands in about 12 s in a debug build. `cargo test -p pbi-session -p pbi-ops`: 372 tests in 32 binaries pass.
- **Deviations** (asserted, with counts), all where the example's generator writes what the
  commands and Desktop do not: created tables are appended (`ref table` order),
  `isDataTypeInferred` on calculated-table columns (accepted GT-4 deviation),
  `SummarizationSetBy = User` on 4 columns (no command records `Automatic` with summarize by
  none, and Desktop's default for those numeric columns is sum), one relationship's explicit
  `toCardinality: one`. The format-string and `PBI_FormatHint` deviations are gone.
- **Open**: criterion 7 (accessibility A1–A6) deferred by the owner; criterion 8 waits on the
  GT-4 recordings of Enter data, groups and auto date tables and on GT-6 (Desktop).
### M10.3, M10.4: Measure and column formats, dynamic format strings, KPIs

- **What**: `pbi-ops` gains `number_format` (`model.format.catalog`, `model.format.describe` and
  a `format` parameter of `model.measure.update` and `model.column.update`): Desktop's
  Formatting presets (General, Whole number, Decimal number, Currency, Percentage, Scientific,
  date/time for date columns), 39 currencies, the thousands separator and 0 to 15 decimal places
  turned into the format string Desktop writes plus its `PBI_FormatHint` annotation
  (`\$#,0.00;(\$#,0.00);\$#,0.00`, de-DE `#,0 \€;-#,0 \€;#,0 \€`, `0.00%`, `0.00E+000`), and any
  format string (with its hint) read back into those controls, else Custom. Dynamic format
  strings: `model.measure.update` `formatStringDefinition` sets (replacing the static format
  string; a definition that does not parse is kept with a warning) or clears (`""`) a
  measure's `formatStringDefinition`, which the existing per-cell evaluation already applies
  to cards and visuals; `model.measures` lists it and `hasKpi`. KPIs: `pbi-model` `Kpi` (TOM's members,
  read from and written back into the measure's untyped `kpi` value, TMDL object or TMSL JSON,
  keeping annotations, unknown members and layout; `Measure::kpi`), `SetMeasureProperties`
  gains `format_string_definition`, `kpi` and `annotations` (one undo step, static and dynamic
  format strings exclusive), `pbi-tmsl` writes KPIs in TOM's member order; the new
  `model.measure.kpi.get` and `model.measure.kpi.set` (a target measure or value, two
  thresholds of the value-to-target ratio with a direction or a status expression, the status
  graphic, an optional trend, descriptions; `remove`; undo labels "Change/Remove the KPI of
  measure 'X'"; journaled for recovery). App: Measure tools and Column tools → **Formatting**
  as in Desktop (Format list, an icon row of Currency `$` menu, `%`, `,`, increase and decrease
  decimals, Decimal places; new ribbon `row()` stacks of icon-only buttons), the Properties
  pane's Format section with the same controls and **Dynamic** for measures, the formula bar's
  Measure / Format mode for the format string expression, and `KpiDialog` (Measure tools →
  DashCraft → **KPI**, Properties pane); `lib/formatString.ts`, `lib/kpi.ts`;
  `ColumnDto`/`MeasureDto` carry the parsed controls. Five Fluent icons added (unmodified).
- **Why**: DESKTOP-PLAN M10.4 (format presets, dynamic format strings, KPI settings) and
  M10.3's open "richer format controls".
- **Desktop shape**: currency strings, `PBI_FormatHint` and the percent and whole-number forms
  follow Desktop-saved models; not yet checked against Desktop (GT-4): Scientific as
  `0.00E+000`, the escaping of non-`$` symbols, the 39 currency cultures and 20 date/time
  formats chosen, General writing `{"isGeneralNumber":true}`, Whole number keeping the
  thousands-separator state, and "Auto" decimals (read, never written). A new dynamic format
  starts from the quoted static string. Desktop has no KPI editor: the dialog follows Visual
  Studio's (defaults: Three Circles Colored, thresholds 40% and 80%), its description is a
  TMDL `///` comment on the `kpi` block. TOM JSON has arrays of lines only for the KPI's
  description and expressions; a multi-line target, status or trend description is one line in
  TMDL (TMDL text has no line feeds), and the writer never writes TOM JSON lines as a JSON
  array.
- **Numbers**: registry 145 → 149 commands; new Rust tests `pbi-model` 3, `pbi-tmdl` 3
  (`tests/measure_kpi.rs` 2, writer 1), `pbi-tmsl` 1, `pbi-ops` 6 (`tests/measure_props.rs` 5:
  Desktop strings and read-back, undo/redo/save/reopen with the other files byte-identical,
  dynamic formats on a rendered card, KPI set/remove/undo/save/reopen and PBIT, multi-line KPI
  descriptions saved as TMDL and reopened; `recovery.rs` 1); app
  unit tests +10 (`app/tests/formatString.test.ts`); `scripts/app-checks/measure-props.mjs`
  (port 9353) 63/63 checks, `new-measure-table.mjs` 37/37. The shared `cdp.mjs`
  `selectTotalSales` now expands the Sales display folder (collapsed by default since #165), and
  `editing-a11y.mjs` (21/21) and `modeling-a11y.mjs` (51/51) follow the current Properties pane
  Tab order (Home table, Key column, editable data column types).
- **Open**: GT-4 comparison of the choices above; Desktop's KPI visuals of a model KPI.

### M10.9: Auto date/time

- **What**: `pbi-model` gains `semantic::auto_date` (finding Desktop's `LocalDateTable_`/
  `DateTableTemplate_` tables and column variations, the eligibility rules and the planner that
  builds or removes them in Desktop's shape from injected identifiers) and the exactly reversible
  `ReplaceModelStructure` command (one undo step, journaled for recovery); `pbi-tmdl` and
  `pbi-tmsl` write variations, `showAsVariationsOnly`, `isPrivate` and `joinOnDateBehavior` as
  TOM writes them; `pbi-engine` joins `datePartOnly` relationships on the date part;
  `pbi-session` gains `Session::new_identifier` (GUIDs, sequential in tests); `pbi-render` and the
  canvas resolve variation hierarchy levels (`HierarchyLevel` with a `variation`) to the local
  date table's columns. `pbi-ops` gains `model.autoDateTime.get` and `model.autoDateTime.set`
  (`identifiers` injectable, refused unless GUIDs). App: Options → Current file → **Data Load**
  (`DataLoadOptionsPage`, `lib/autoDate.ts`) and the Data pane's Date Hierarchy under a date
  column (`ColumnDto.variation`); the hidden auto tables and their relationships are left out of
  the model tree, `model.explorer` and the related tables a layout adds, as in Desktop.
- **Why**: DESKTOP-PLAN M10.9 and the GAPS §10 modeling row: Desktop files with auto date/time
  showed the hidden tables and could not use date hierarchy levels in visuals, and the option
  could not be changed.
- **Numbers**: registry 143 → 145 commands; new Rust tests in `pbi-model` (6), `pbi-engine` (1),
  `pbi-ops` (1 unit; `crates/pbi-ops/tests/auto_date_time.rs`: 4, incl. Acme's expected values
  with the option on), `pbi-tmdl` (1), `pbi-tmsl` (1) and `pbi-core` (the COVID-19 template's
  auto date tables to TMDL and back); app unit tests 151 → 154;
  `scripts/app-checks/auto-date-time.mjs` 36 of 36 checks pass (6 date hierarchies for Acme,
  undo/redo, saved files, off restores `model.tmdl`, `relationships.tmdl` and `Customers.tmdl`
  byte for byte); `date-table.mjs` 40/40, `relationships.mjs` 31/31, `hierarchies.mjs` 54/54,
  `table-view-edit.mjs` 44/44, `enter-data.mjs` 35/35, `model-view.mjs` 42/42.
  Open: a GT-4 comparison with a file Desktop saves after toggling the option, date columns
  created later, marking a table as date table removing its local tables, variation levels from
  the Data pane into visuals, DAX's `[Column].[Year]` syntax.
- **Review fixes** (#171, on top of #172's cascade): `DeleteTable` and `DeleteColumn` also
  delete the table's or calculated date column's local date tables and their relationships in
  the same undo step (`Model::owned_local_date_tables`), so no calculated table is left naming
  the deleted table; `DeleteColumnCascade` leaves those to `DeleteColumn`, `model.column.delete`
  lists them in `removed` without `requiresCascade`, and `delete_dependents` no longer lists
  their DAX as breaking. The relationship and local date table of a live variation are refused
  alone (they are hidden), and turning the option on again replaces a local date table whose
  relationship or table went missing instead of adding a second variation. Tests: `pbi-model` 4
  and `pbi-ops` `deleting_a_date_column_or_table_deletes_its_local_date_tables` (each fails
  without the fixes); `pbi-ops` 211, `pbi-model` 131, `pbi-session` 141, `pbi-core` 191,
  `dashcraft-app` 32, app unit tests 160; `auto-date-time.mjs` 36/36, `delete-lint.mjs` 43/43,
  `date-table.mjs` 40/40.
- **Review fixes, second round** (#171): `model.table.update` and `model.enterData.update`
  (`SetTableDefinition`) delete a removed date column's local date tables in the same undo step
  instead of refusing the update. Only genuine auto date tables count as auto date/time's
  (`Model::is_genuine_local_date_table`: named or annotated `LocalDateTable_` with two of the
  `__PBI_LocalDateTable` annotation, a `datePartOnly` relationship and a variation showing it;
  the template likewise by two of its name, annotation and private flag): a user's table named
  `LocalDateTable_…` is listed, gets its own local date table, keeps its relationships and is
  not deleted with a related table or column nor removed when the option is turned off. The
  refresh planner (`pbi-dax` dependencies) no longer resolves a bare `[Date]` to the local date
  tables' `Date` columns, which made `SELECTCOLUMNS(CALENDAR(…), "Day", [Date])` tables circular
  once auto date/time was on. Tests (each fails without its fix): `pbi-model` 2, `pbi-dax` 1,
  `pbi-ops` `table_updates_take_local_date_tables_along_and_look_alikes_stay`; `pbi-model` 136,
  `pbi-dax` 214, `pbi-core` 201, `pbi-session` 141 (groundtruth 13), `pbi-ops` 221,
  `dashcraft-app` 32, app unit tests 170; `auto-date-time.mjs` 36/36, `delete-lint.mjs` 43/43,
  `date-table.mjs` 40/40. Open: a date column's type change keeps its local date table; turning
  off leaves variations whose table is already missing and orphaned local date tables with only
  the annotation.

### M10.8: Groups and bins

- **What**: `pbi-core` gains `grouping`: group columns as Power BI Desktop stores them — a
  calculated column whose DAX puts each value of the grouped column in a list group
  (`SWITCH(TRUE, x IN {…}, "Group", …, "Other")`; without Other the value itself, `CONVERT`ed to
  text for non-text columns) or a bin (`IF(ISBLANK(x), BLANK(), INT(x / size) * size)`; dates by
  year and month through `DATE`, by day to second through the date's serial number), plus the
  `GroupingMetadata` extended property (TOM JSON: the grouped column and, for bins, the size and
  unit), `relatedColumnDetails` / `groupByColumn` for list groups and the `GroupingDesignState`
  annotation (Floor or Discretize) for bins, read back from those (`is_group_column`, `read`).
  `pbi-model` gains JSON extended property helpers; `pbi-tmdl` and `pbi-tmsl` convert extended
  properties between TMDL's `extendedProperty` and TMSL's `extendedProperties` and write
  `relatedColumnDetails` as Desktop does (a block after a blank line). `pbi-ops` gains
  `model.group.create`, `model.group.update` (also renames; delete is `model.column.delete`) and
  `model.group.get` (the definition, the grouped column's distinct values, range and a suggested
  bin size of about ten bins): one undo step each, computed over the loaded data like a
  calculated column, journaled for recovery (bins by count keep the computed size, so a replay
  gives the same bins), saved in place. App: the Data pane and Table view column menus
  (**New group** / **Edit groups**) and Column tools → **Data groups** open the new
  `GroupDialog` (list: Group / Ungroup / rename, Include Other group; bins: size or count, date
  units, Reset to default; helpers in `lib/groups.ts`); `ColumnDto.isGroup`.
- **Why**: DESKTOP-PLAN M10.8 and the GAPS §10 modeling row.
- **Desktop shape (GT-4)**: the bin column of the MIT *Regional Sales Sample* converted to PBIP
  gave the bin expression, property order (`dataType`, `formatString`, `lineageTag`,
  `summarizeBy`, `isDataTypeInferred`), `GroupingDesignState` before `SummarizationSetBy` and the
  Json.NET doubles (`"Size":5.0`), which DashCraft now writes. Not compared with a Desktop-saved
  file yet (no UI automation of the New group dialog): the list-group expression layout and the
  `CONVERT` fallback, the date-bin expressions and `GroupingMetadata` unit codes, by-count bins
  stored as Discretize plus the computed size, `isDataTypeInferred` on list groups, the default
  names `<column> (groups)` / `(bins)` and the app's "A & B" names for new groups.
- **Numbers**: new Rust tests in `pbi-model` (2), `pbi-tmdl` (2, `tests/groups.rs`), `pbi-tmsl`
  (1), `pbi-core` (8 unit) and `pbi-ops` (7 in `tests/groups.rs`: list groups with and without
  Other, number and date bins by size and count, refusals, update/rename/undo/redo/delete, save
  in place with the other files byte-identical and reopen, journal replay, Acme Products);
  app unit tests 157 → 167 (`app/tests/groups.test.ts`); `scripts/app-checks/groups.mjs` (port
  9350) 53/53 checks pass, `new-column.mjs` 24/24, `table-view-edit.mjs` 44/44. Registry 140 → 143 commands.
  Open: bins start at multiples of the size from 0 rather than at the minimum; GT-4 comparison
  of the shapes above.
- **Review fixes**: renaming a group's source column or its table (`model.object.rename`) now
  rewrites the `GroupingMetadata` (`Entity`, `Property`), the `GroupingDesignState` annotation
  and `groupByColumn` in the same undo step (`pbi-model` `Rename::apply_to_column_metadata`,
  called by `RenameColumn` and `RenameTable` on every table's columns, TMDL and TMSL shapes);
  `grouping::source_in` falls back to the column the expression names when the metadata's
  column is missing (files renamed elsewhere). `grouping::validate` checks names and values with
  hash sets (text by case-insensitive key, `1` and `1.0` the same number): 100,000 values went
  from minutes (20,000 took 241 s) to well under a second. Tests: `pbi-model` +1, `pbi-core`
  +2 (100,000 values, the fallback), `pbi-ops` `groups.rs` 7 → 8 (column and table renames of a
  list group and a bin by count: get, update, values, save, reopen, undo to the original files).
- **With M10.1 delete**: a group column is a dependent of its grouped column (its DAX names it):
  `model.dependencies` and `model.column.delete` (`dryRun`) list it as a calculated column, the
  delete needs no cascade, and undo brings the source back with its groups. Tests: `pbi-ops`
  `groups.rs` 8 → 9, and the Acme groups pass `doc.lint` without DAX findings (LINT007/008).

### M10.1 dependency-aware delete, M10.11 linter after edits

- **What**: deletes list what they break and what goes with them. `pbi-session`
  `delete_dependents` gives each dependent a kind (measure, calculated column, visual, filter,
  role, relationship, level, sort by, …); relationships also list the visuals that combine
  fields of their two tables and lose their only filter path, and hierarchies their levels'
  report uses. `model.column.delete` takes `cascade` (new `pbi-model` command
  `DeleteColumnCascade`: the relationships, hierarchy levels, hierarchies left empty and sort-by
  settings on the column go with it, one undo step) and reports `removed` and
  `requiresCascade`; `model.dependencies` accepts hierarchies and levels. Three lint rules
  (`pbi-core`, `RULES.md`): LINT021 a second active filter path between two tables (on the
  shared `pbi_model::filter_paths`), LINT022 a sort-by column with several values per value on
  the loaded data (`Session::lint`), LINT023 a visible measure in a hidden table (info).
  `doc.lint` lints the session's in-memory document plus its data. App: one delete dialog
  (`DeleteDialog`, `DependentsList`, `lib/deletion.ts`) for the Data pane, Table view, Model
  view, Properties pane and Delete key, with the dependents grouped by kind; Manage
  relationships lists a relationship's dependents before Delete; the app re-runs `doc.lint`
  400 ms after each edit, undo, redo and refresh (latest request wins) into a **Problems** tab
  of the diagnostics panel and a status-bar count (`lib/problems.ts`).
- **Why**: [DESKTOP-PLAN](DESKTOP-PLAN.md) M10.1 and M10.11.
- **Numbers**: lint rules 20 → 23; new tests `pbi-model` 3, `pbi-core` 3 (lint), `pbi-session` 3
  (dependents), `pbi-ops` 2 (`column_delete_cascade_through_the_registry`,
  `lint_follows_edits_through_the_registry`), app 7 (`deletion.test.ts`; 157 in all); new
  WebView2 check `scripts/app-checks/delete-lint.mjs`.
- **Open**: deleting a data column (it comes from the query, so it needs a Power Query step);
  report uses (visuals, filters) are listed, not rewritten; the commit hash once merged.

### M10.7: Model view editing

- **What**: `pbi-model` gains `diagram` (`DiagramLayout`, `Diagram`, `DiagramNode`: typed known
  keys in source order, the rest kept with their number spellings) on `Document::diagram_layout`
  and the undoable `SetDiagramLayout` command; renaming a table renames its layout cards.
  `pbi-core` reads `diagramLayout.json` and the PBIX/PBIT `DiagramLayout` part into it (a file
  that is not JSON, or whose layouts or nodes are not all objects or a modelled property has
  another type, is kept verbatim, read-only, and reported), and writes it in Desktop's shape (UTF-8 without
  BOM, CRLF, 2-space indent, Desktop's key order; UTF-16LE in PBIT), byte-identical when unchanged,
  through save-as and save in place (a layout added by an edit is created, one removed by undo is
  deleted). `pbi-ops` gains `model.diagram` (layouts, cards with ids, sizes, collapsed), `model.diagram.update`
  (`placeTables`, `removeTables`, `createLayout`, `renameLayout`, `deleteLayout`, `related` adds
  related tables; one undo step; the "All tables" layout is fixed) and `model.explorer` (9
  sections). App: the app-only `model_diagram` IPC and its DTOs are gone; `ModelView` drags cards,
  edits layout tabs (+, rename, delete, menus), adds and removes tables and turns a column dropped
  on a column into a prefilled Create relationship (`RelationshipsDialog`'s `initial`); the Data
  pane's Model tab is the new `ModelExplorer`; pure helpers in `lib/diagram.ts`.
- **Why**: DESKTOP-PLAN M10.7 and the GAPS `diagramLayout.json` and Model view rows.
- **Numbers**: 13 new Rust tests (7 `pbi-model`, 3 `pbi-core`, 3 `pbi-ops` through
  `Registry::execute`; `pbi-model`, `pbi-core`, `pbi-ops` 507 passed), 9 app unit tests
  (`diagram.test.ts`; 151 in all), `dashcraft-app` 32; `scripts/app-checks/model-view.mjs` 42/42,
  `relationships.mjs` 31/31.
- **Open**: table colours, pin key fields, explorer actions (new role, perspective), dragging a
  table from the Data pane onto a layout.

### M10.3 follow-up: exact undo of type conversions, refresh semantics, memory

- **What**: the arrays `pbi-session` (`convert.rs`) keeps to undo and redo a data column's type
  change are keyed by history state (`pbi-model` `History::current_state`, `state_after_edit`,
  `state_after_undo`, `state_after_redo`, `reachable_states`) instead of a chain rebuilt on undo,
  so two lossy conversions undone in a row restore the original values (the second undo
  re-converted the rounded ones). The conversion now runs the refresh's coercion (`pbi-m`
  `coerce_values`, which `build_array` wraps): half-to-even rounding, en-US parsing of text,
  `Text.From` text, whole numbers to text with every digit (beyond 2^53 an M number merged
  distinct keys), so an edit gives what the next `data.refresh` loads (it rounded half away
  from zero and parsed in the model's culture; `pbi-session` no longer depends on
  `pbi-locale`). A refresh keeps the arrays of the columns it did not replace (it cleared them
  all). The arrays go with the undo and redo steps that reach them (redo discarded, history
  trimmed, oldest undo evicted) and are converted Arrow to Arrow without whole-column value
  copies; the checked conversion is dropped when the edit fails (`model.column.update` now
  checks it last). An edit that converts runs the refresh's undo eviction too: past
  `max_memory_bytes` (kept arrays with the loaded data) or past 32 arrays kept for one column
  it drops the oldest undo steps, and a conversion whose data alone exceeds the cap is refused.
- **Why**: code review of #166 (one high, three medium findings; then two medium).
- **Numbers**: new tests `pbi-model` 1 (`history_states_are_stable_across_undo_and_redo`),
  `pbi-session` 8 (refresh-equal conversion in en-GB, double undo / redo and a refresh of
  another table, conversion arrays in the refresh's and the edit's memory cap, a conversion
  over the cap refused, spent arrays released, the per-column bound) and the `convert.rs` unit
  tests rewritten (8, with whole numbers beyond 2^53 to text); the `pbi-ops` e2e checks the
  Discount rounding against `data.refresh`. After the rebase onto M10.5, M10.6 and M10.2
  (Enter data): `pbi-m` 197, `pbi-model` 110, `pbi-engine` 64, `pbi-session` 138, `pbi-ops`
  200, `pbi-ai` registry 18 and `dashcraft-app` 33 pass, app unit tests 142, 137 registry
  commands (the `model.column.update` `dataType` description now states the refresh's
  semantics); `table-view-edit.mjs` 44 of 44, `enter-data.mjs` 35 of 35, `relationships.mjs`
  31 of 31, `hierarchies.mjs` 54 of 54, `new-measure-table.mjs` 37 of 37 and `new-column.mjs`
  24 of 24 checks pass.
  Open: Desktop turns dates into whole numbers (day serials), refused here as a refresh refuses
  them; the refresh reads text as en-US, which may differ from Desktop for other model
  cultures.

### M10.10, M10.3: Table view editing, source-column type conversion

- **What**: `model.column.update` with `dataType` on a data column of an import table now
  converts its loaded values (`pbi-session` `convert.rs`: Desktop-like rules, → whole number
  rounds half away from zero, text parses with the model culture, → text formats like DAX). A
  value that does not convert refuses the edit with Desktop's "Cannot convert value 'x' of type
  Text to type Number." (error data names the table, column, row and value) and nothing changes;
  dependants recalculate, and undo / redo restore the exact arrays (a bounded per-session cache).
  Calculated-table columns stay refused. `data.columnStats` gains an optional `filter` (the
  grid's SQL filter; `pbi-session` `column_stats_filtered`, `pbi-engine` `filtered_rows`). App:
  the Table view column header menu (sort ascending / descending, Clear sort, Clear filter,
  Copy, Copy table, New measure, New column, Refresh data, Rename in place through
  `model.object.rename`, Delete through `model.column.delete` with the dependants listed and a
  confirmation, Hide in report view / Unhide, Unhide all, Sort by column); Column tools edits
  Name, Data type (data columns too), Format, Summarization, Data category and Sort by column,
  Table tools edits Name; the status bar counts the filtered rows ("Table: Stores (4 of 15
  rows)") and the selected column's distinct values among them (`lib/tableview.ts`). The grid
  now picks up hidden and type changes of its columns. New WebView2 check
  `scripts/app-checks/table-view-edit.mjs`.
- **Why**: DESKTOP-PLAN M10.10 (Table view editing) and the M10.3 open item (source-column
  conversion); the GAPS §10 Table view and modeling rows.
- **Numbers**: app unit tests +12 (`app/tests/tableview.test.ts`; 142 after the rebases);
  `table-view-edit.mjs` 44 of 44 checks pass;
  `editing-smoke.mjs` 23 of 23, `new-column.mjs` 24 of 24, `new-measure-table.mjs` 37 of 37 and
  `date-table.mjs` 40 of 40 still pass; 8 new Rust tests (`pbi-model` 1, `pbi-session` 6,
  `pbi-ops` e2e 1, plus filtered statistics in `expected_values_through_the_registry`);
  `pbi-model` 103, `pbi-engine` 64, `pbi-session` 124 and `pbi-ops` 191 tests pass,
  `dashcraft-app` 33, `pbi-ai` registry 18.
  Open: the conversion cache is not counted by undo memory eviction; Data groups; Clear filter
  clears the grid's single SQL filter when it names the column; Copy table is capped at 100,000
  rows.

### M10.2: Enter data

- **What**: `pbi-m` gains `Binary.Decompress` (raw Deflate as .NET writes it, and GZip; output
  capped by `max_binary_bytes`; corrupt input is a `DataFormat.Error`; other `Compression.*` kinds
  are typed unsupported), the 7 `Compression.*` constants and `Compression.Type`. `pbi-core` gains
  `enter_data`: Desktop's Create Table M (`Table.FromRows(Json.Document(Binary.Decompress(
  Binary.FromText(…), Compression.Deflate)), let _t = … in type table […])` plus `Changed Type`)
  built from columns, types and text cells (`EnterData::to_m`) and parsed back (`parse`; any other
  shape, such as later merge steps, is not Enter data), type inference and value checks.
  `pbi-model`'s `CreateTable`/`SetTableDefinition` carry M import partitions (one undo step with
  their columns; a new M table's name must not be a shared expression's, as queries share one
  namespace); `pbi-session` loads such a table right after the edit. `pbi-ops` gains
  `model.enterData`, `model.enterData.update` (kept columns keep identity and lineage tags;
  dropping a column used by relationships, hierarchies or sort-by is refused with the
  dependents) and `model.enterData.get` (since 0.6.0); TMDL and `model.bim` save the table in
  Desktop's shape. App: Home → **Enter data** and the Data pane's **Edit data** open the new
  `EnterDataDialog` (grid editing, Tab/Enter, `*` row and column, rename, context menus,
  tab-separated paste, inferred types with an override; pure helpers in `lib/enterData.ts`).
  Fuzzing: a new `enter_data` target (`EnterData::parse`, `check_values`, `to_m` read back the
  same), an Enter-data seed for `m_eval` and dictionary entries; `fuzz/Cargo.lock` gains the
  `flate2`/`base64` edges.
- **Why**: DESKTOP-PLAN M10.2 (Enter data) and the GAPS §10 modeling row; the samples' Enter-data
  tables stopped at `Binary.Decompress` on refresh.
- **Numbers**: the 7 Enter-data tables of Revenue Opportunities and the editable 1 of the COVID-19
  template's 3 parse and evaluate to their rows (`crates/pbi-core/tests/readers.rs`); new Rust
  tests in `pbi-m` (3), `pbi-core` (9 unit + 1), `pbi-model` (1), `pbi-ops` (2 unit, e2e
  `enter_data_tables_through_the_registry`, save
  `enter_data_tables_save_like_power_bi_desktop_and_reopen`); app unit tests 120 → 130
  (`app/tests/enterData.test.ts`); `scripts/app-checks/enter-data.mjs` 35 of 35 checks pass
  (create, Table view rows, Edit data, undo/redo, Ctrl+S, saved TMDL, relaunch and refresh).
  M library 517 → 526 names (388 functions, 51 types, 87 constants). Registry 134 → 137 commands;
  fuzz targets 20 → 21.
  Open: Edit data from the Power Query Source step; DEFLATE bytes differ from Desktop's (decoded
  content is equal; ADR-0014).

### M10.6: Relationship autodetect, data cardinality checks, security filter option

- **What**: `pbi-session` gains `Session::detect_relationships` (`detect.rs`: Desktop's
  Autodetect over the loaded data: same-named columns, ignoring case and spaces, of regular
  tables with comparable types; one side unique and non-blank; at least half of the many side's
  distinct values found on the one side; key columns and `…ID`/`…Key`/`…Code` names first; pairs
  of tables already related and candidates that would add a second active filter path are
  skipped with the reason; only columns with a same-named column of a comparable type in another
  table are read, so no other column's encoding is cached, and a pair whose values cannot be
  read is skipped), `KeyProfile` and `SuggestedRelationship` (both sides unique →
  one-to-one both directions, one → many-to-one / one-to-many single, none → many-to-many
  single). Relationship validation now refuses a one side with duplicate values (`REL003`, an
  error naming the first repeated value, Desktop's "The cardinality you selected isn't valid for
  this relationship") or blank values (new `REL004`) in the loaded data, and keeps `REL003` a
  warning when the data is not loaded; one-to-one needs both sides clean. `pbi-model`
  refuses a security filter both ways unless filters go both ways. `pbi-ops`: new
  `model.relationship.detect` (`tables` to limit it, `apply` creates all as one undo step
  "Autodetect N relationships" through `doc.applyEdits` and is journaled for recovery as those
  explicit `createRelationship` edits (new `Ctx::journal_as`), so a restore does not re-run
  detection on whatever data is loaded then; output: proposals with matched values, skipped pairs, unloaded
  tables), `model.relationship.validate` returns `suggested`, `model.relationship.create` (and
  the `createRelationship` edit) takes `securityFilteringBehavior`, and create, update and
  `doc.applyEdits` refuse every validation error. App: Manage relationships → **Autodetect**
  ("Found N new relationships", one undo step); Create/Edit relationship checks the change as
  the fields change (errors before OK), preselects the data's cardinality and direction for a
  new column pair, and adds **Apply security filter in both directions** (enabled only with
  Both; `RelationshipDto.securityFilterBoth`). New WebView2 check
  `scripts/app-checks/relationships.mjs` (port 9348).
- **Why**: DESKTOP-PLAN M10.6 open items (security-filter option, auto-detect, cardinality
  against the data); GAPS §10 modeling row. On Acme, with its four key relationships deleted,
  detect finds the same four (`Orders` to `Customers`, `Products` and `Stores` many-to-one
  single, `Returns` to `Orders` one-to-one both); the committed `Orders → Customers` filters both
  ways and `Returns → Orders` also has the security filter both ways, which detect does not
  guess. The date relationships are not found (different column names, and `Date` is a
  calculated table, which detect leaves out); `Stores[City]` and `[State]` (two blank online
  stores), `[Region]` and the cities are skipped.
- **Numbers**: `pbi-session` `tests/relationships.rs` 7 new tests (duplicates, blanks, one-to-one,
  suggestions, detect heuristics on synthetic models, only same-named columns read, Acme
  re-detected), `pbi-model` 97 (+1), `pbi-ops` 196 (e2e 37 with the new
  `relationship_autodetect_through_the_registry`, which also saves the detected relationships to
  TMDL; recovery 5 with `autodetected_relationships_replay_as_created`; save 25, GT-6 green), Desktop ground truth 13
  green, `dashcraft-app` 33, app unit tests 107 (+3); `relationships.mjs` 31/31,
  `modeling-a11y.mjs` 51/51. 134 registry commands.
- **Open**: the option "Autodetect new relationships after data is loaded" (needs a new
  backend-stored app setting); Desktop's exact autodetect thresholds and its default
  cross-filter direction for many-to-many are not recorded as ground truth.

### M10.5: hierarchies and folders, multi-select property edits

- **What**: `pbi-model` gains `Command::UpdateHierarchy` (name, description, display folder,
  visibility and levels in one command with an exact inverse; kept levels keep their ids, new
  ones get fresh ids, omitted ones are removed) and follows hierarchy and level renames into
  report fields (`rewrite.rs`). The command is a set of changes (`LevelUpdate`, `LevelColumn`)
  resolved against the hierarchy as it is when it runs, so an earlier edit of the same
  `doc.applyEdits` group (a description, a rename, another level edit) is kept (review fix). `pbi-core::save_in_place` follows those renames into report JSON.
  `pbi-ops` adds `model.hierarchy.update` and the `updateHierarchy` edit of `doc.applyEdits`:
  `levels` as `{ levelId, name? }` (keep, rename) or `{ column, name? }` (add from a column of the
  table), with typed errors for unknown and foreign columns, duplicate columns and level names
  and an empty list; the inspect outputs list a hierarchy's display folder. The app's
  `HierarchyDto` carries description, display folder and levels. Data pane: `A\B` display
  folders nest for columns, measures and hierarchies (`;` lists several), hierarchies expand to
  their levels, column menu **Create hierarchy** (`<Column> Hierarchy`, `… 2` when taken) and
  **Add to hierarchy**, level menu Rename (inline), Remove from hierarchy (the last level deletes
  the hierarchy) and Move up/down, hierarchy menu Rename and Delete from model (confirmed); Ctrl+click and Shift+click
  select several columns, measures and hierarchies of any tables. Properties pane: a hierarchy's
  name, description, display folder, hidden and levels (rename, reorder, remove, add); for a
  multi-selection, the shared description, display folder, format string and hidden, each change
  one `doc.applyEdits` undo step (no new batch command needed). `docs/COMMANDS.md`,
  `app/src/lib/ops.gen.ts` and `bindings.ts` regenerated.
- **Why**: DESKTOP-PLAN M10.5 and the editing row's open "hierarchy level edits" (GAPS §9).
- **Save fix**: rebased on the M10.4 measure move, the property test found a save refused after a
  measure moved out of a table that was then deleted: `save_in_place` read the measure's report
  fields (`Orders.Sales YTD` → `Date.Sales YTD`) as a rename of the deleted table. Moved
  measures (also moved and then deleted) are now all found before any table rename is read and
  never count as evidence about their old table, and a deleted table that a field still names
  unchanged (a name no surviving table has taken) is not taken as renamed
  (`deleted_tables_keep_their_fields_through_moves_and_renames`: ten move, delete, rename and
  name-reuse sequences, among them a measure moved and deleted before `Stores` takes the deleted
  table's name, and a measures-only table renamed then deleted).
- **Numbers**: pbi-model 102, pbi-core 172, pbi-ops 192 tests pass (new: the UpdateHierarchy
  command tests, `hierarchy_and_level_renames_follow_into_the_report`,
  `hierarchy_update_through_the_registry` with the `doc.applyEdits` batch repros,
  `updated_hierarchies_save_reopen_and_convert`, the property test's random hierarchy updates);
  app unit tests 104 → 117 (`app/tests/dataTree.test.ts` new); `scripts/app-checks/hierarchies.mjs`
  54 of 54 checks, `new-measure-table.mjs` 37 of 37 after the rebase. Open: drag and drop onto
  hierarchies and of levels, "Add to hierarchy" as a true submenu, and a hierarchy renamed and
  then deleted before a save is not followed into report JSON.

### M10.2: Mark as date table and Date table settings

- **What**: `pbi-model` gains the undoable `Command::MarkAsDateTable` (inverse
  `RestoreDateTable`, which puts back the previous category and every key flag exactly) and
  `Table::is_date_table`: marking sets `dataCategory: Time` (an existing spelling kept) and
  `isKey` on the date column only, so changing the date column moves the key; unmarking clears
  the category and the key of the date columns. `pbi-session` gains
  `Session::validate_date_table` (`DateTableCheck`, `DateTableIssue`): Desktop's checks over
  the loaded data (date or date/time column, no blanks, unique dates naming a repeated one, no
  missing days naming the first, one time of day) and refusals for calculation groups, remote
  tables and tables without loaded data. `pbi-ops` adds `model.table.markAsDate` (`table` or
  `tableId`, `dateColumn` or null to unmark, `dryRun` to validate only; output: the validation,
  the previous date column, `changed`, revision), `docs/COMMANDS.md` and `app/src/lib/ops.gen.ts`
  follow. App: Table tools → Calendars → **Mark as date table** (dropdown: Mark as date table,
  checked on the date table, and Date table settings) and the Data pane's table menu open
  `DateTableDialog.svelte` (toggle, date column, inline validation over `dryRun` before OK, one
  undo step); `lib/modeling.ts` gains the date-table helpers (`dateTableBlocker`,
  `dateTableDraft`, `dateTableChange`, `dateTableSummary`, `dateTableMenu`); new WebView2 check
  `scripts/app-checks/date-table.mjs`. CALCULATE already treats a filter on a `Time` table's
  date column as a filter on the whole table (`pbi-dax` `is_date_key`), so marking changes
  values: `pbi-session`'s `Changes` now records the tables whose date-table status changed
  (`date_tables`), and marking, unmarking, undo and redo recalculate the calculated columns,
  calculated tables and derived columns that use them (listed in `recalculated`). No new DAX
  semantics and no ground-truth cases; auto date/time local tables are left to M10.9.
- **Why**: DESKTOP-PLAN M10.2 open item "Mark as date table with Desktop's validation"; GAPS §9
  editing and §10 modeling rows. Marking without loaded data is refused ("refresh it so its
  dates can be validated") because the checks need the rows, as in Desktop; unmarking works
  without data.
- **Numbers**: new tests `mark_as_date_table_sets_the_category_and_moves_the_key`,
  `unmarking_keeps_other_keys_and_the_category_spelling`,
  `mark_as_date_table_needs_a_date_column_of_the_table` (pbi-model 97),
  `date_table_checks_follow_desktop`, `date_tables_must_be_imported_tables` (pbi-session
  robustness 18), `mark_as_date_table_through_the_registry`,
  `marking_a_date_table_recalculates_its_users` (a calculated column over a calendar joined on its
  key changes value on mark, unmark, undo and redo; fails without the fix; pbi-ops e2e 36),
  `date_table_marking_saves_and_reopens` (pbi-ops save 25; unmark and mark again saves Acme's
  `Date.tmdl` byte-identical), `date_table_marking_writes_the_desktop_shape` (pbi-tmsl 23); app
  unit tests 99 → 104; `date-table.mjs` 40 of 40 checks (refresh, validate, unmark, mark again,
  blanks and duplicates refused, calculation group disabled, undo and redo, saved TMDL).

### M10.4 fix: a moved measure keeps its value

- **What**: `pbi-session`'s `MoveMeasureObject` also rewrites the moved measure's own DAX
  (expression, format string, detail rows, KPI): an unqualified `[Column]` of the old home table
  becomes `'Old'[Column]` and `COUNTROWS()` becomes `COUNTROWS('Old')` (`qualify_home_references`),
  listed in `rewrites` and undone with the move; a `[Column]` that a row context over another
  table (or a variable or generated table) may provide, or that is also a measure, is left and
  reported in `warnings`. `model.measure.move`'s summary and output docs say so.
- **Why**: code review of the M10.4 change: DAX resolves a measure's unqualified columns and
  argument-less `COUNTROWS()` against its home table, so `MAX([Date])` and `COUNTROWS()` silently
  changed value after a move.
- **Numbers**: 3 new tests (`pbi-session` 2, `pbi-ops` e2e `moving_a_measure_keeps_its_value`:
  `MAX([Amount])`, `COUNTROWS()` and an iterator keep 60, 60 and 1365 after the move and undo).

### M10.2, M10.4: New measure, New table, measure home table

- **What**: `pbi-model` gains the undoable `MoveMeasure` command (`PlaceMeasure` puts it back on
  undo) and `Rename::MeasureTable`, which moves Measure fields in report JSON to the new table
  (through an alias of the new table when other fields share the old one's `From` alias);
  `pbi-session` gains `MoveMeasureObject`
  (DAX that qualifies the measure with its old table is rewritten) and `preview_move_measure`;
  `pbi-ops` gains `model.measure.move` (by id or table and name, `dryRun`, since 0.6.0) and the
  `moveMeasure` operation of `doc.applyEdits`; `pbi-core`'s `save_in_place` writes a moved
  measure into the target table's TMDL file (or `model.bim`). App: a pending "new object"
  (column, measure or table) replaces the New column state; Home, Modeling and Table tools →
  **New measure** and the Data pane's table, column and measure menus open the formula bar on
  `Measure = ` (`lib/modeling.ts`: `newMeasureName` unique across the model,
  `newMeasureTable`, `newMeasureBlocker`); Modeling and Table tools → **New table** on
  `Table = ` (`newTableName`, `newTableBlocker`); Enter runs `model.measure.create` or
  `model.table.create`. The Properties pane and Measure tools → **Home table** lists
  (`homeTableOptions`, no calculation groups; `RibbonField` options) move the measure. New
  WebView2 check `scripts/app-checks/new-measure-table.mjs`.
- **Why**: DESKTOP-PLAN M10.2 (new calculated table) and M10.4 (measure home table); the GAPS
  §10 modeling row listed the new measure and table editors as open.
- **Numbers**: app unit tests 94 → 99; `new-measure-table.mjs` 37 of 37 checks pass (ribbon and
  Data pane entry points, `Measure 2`, Esc, create, QAT Undo labels, refresh then
  `DISTINCT(Stores[Region])`, the Home table list without the calculation group, move, undo,
  redo, saved `Targets.tmdl` / `Orders.tmdl` / `Table.tmdl`); `new-column.mjs` 23 of 23 and
  `editing-smoke.mjs` 23 of 23 still pass; 8 new Rust tests (`pbi-model` 3, `pbi-session` 2,
  `pbi-core` 1, `pbi-ops` e2e 2) and `model.measure.move` in the seeded random edit sequences of
  `crates/pbi-ops/tests/property.rs`; the four crates pass 572 tests. Registry catalog
  130 → 131 commands.
  Open: Enter data, Mark as date table, measure format presets, dynamic format strings, KPI
  settings, Quick measure.

### M10.3: static DAX type inference for new calculated columns and tables

- **What**: `pbi-dax` gains `typing` (`static_scalar_type`, `static_table_columns`,
  `StaticColumn`): the result type of a DAX expression over the model without evaluating it.
  Literals; column references (the model's type); measures (their expression, with a recursion
  guard and memo); `VAR`/`RETURN`; operators as DAX types them (`int64` for `+ - *` of integers,
  `/` and `^` `double`, currency kept by `+ -` and scaled by `*` or `/` with a number, dates
  shifted by numbers, `&` text, comparisons and logic boolean, BLANK the other side's type);
  functions from the catalog's return types plus argument-dependent rules (IF, SWITCH, COALESCE,
  IFERROR, DIVIDE: the common type of the results; SUM, MIN, MAX, the X iterators, CALCULATE,
  RELATED, LOOKUPVALUE, SELECTEDVALUE: the argument's type; AVERAGE and ROUND*: `double`, or
  currency for currency; INT `int64`; CONVERT the named type); table functions give their
  columns (VALUES, DISTINCT, ALL, FILTER, ADDCOLUMNS, SELECTCOLUMNS, SUMMARIZE(COLUMNS),
  CALENDAR, GENERATESERIES, DATATABLE, ROW, UNION, TOPN, …). Unknown → `None`, never a guess;
  depth-limited, no panics. `pbi-session::created` uses it when the values cannot decide (no
  rows loaded, every value blank; without rows the formula must also pass the language
  service's error diagnostics, since conditions are not evaluated), and lets the formula win
  when it is wider than the values (`int64` values of a `double` or currency formula, currency
  values of a `double` formula); values otherwise stay first, as the ground truth of what was
  computed. Error text, command docs, `docs/COMMANDS.md` and `app/src/lib/ops.gen.ts` follow;
  the app's no-type hint and `scripts/app-checks/new-column.mjs` now create
  `Column = Orders[Quantity] * 2` before any refresh (`int64`) and refuse `BLANK()`.
- **Why**: DESKTOP-PLAN M10.3 open item: a PBIP without a data cache opens with no rows, so
  New column asked for a refresh, while Desktop types the formula statically. Desktop's
  recordings hold values, not types (GT-4 s24), so the operator rules follow the documented
  DAX/Analysis Services result types; less certain: ROUND/TRUNC of integers (`double`), AVERAGE
  of currency (currency), date × number (`double`), integer ÷ currency (currency).
- **Numbers**: `crates/pbi-dax/tests/typing.rs` 16 tests (every Acme calculated column and the
  Date and Products Never Sold tables type as declared, except `Orders[Line Cost]`, which the
  fixture declares `double` and the formula types currency); pbi-dax 213, pbi-session 112
  (ground truth included), pbi-ops 184 tests pass (e2e column and table creates without data,
  new `columns_typed_from_their_formula_save_without_data` in `save.rs`); app unit tests 94;
  `new-column.mjs` 24 of 24 checks.

## 2026-12-14

### M10.3: New column in the app

- **What**: app only (`app/`), on the existing `model.column.create`. Modeling, Table tools and
  Column tools → **New column** and the Data pane's table and column menus open the formula bar
  on `Column = ` (`Column 2`, … when taken, case-insensitive over the table's columns and
  measures) with the caret at the end. Enter creates the calculated column (computed at once,
  type inferred, one undo step) and selects it, Esc or selecting anything else drops it.
  `lib/modeling.ts` gains `newColumnName`, `newColumnBlocker` (no local model, calculation
  group, remote table) and `newColumnError`; `FormulaBar.svelte` gains a `pending` mode
  (commit and cancel enabled before any change, focus on open); `DaxEditor.svelte`'s
  `focus('end')`; `lib/ribbon.ts` enables the button with the blocker as the tooltip; new
  WebView2 check `scripts/app-checks/new-column.mjs`.
- **Why**: DESKTOP-PLAN M10.3 listed "a calculated-column creation UI" as open; GAPS §10
  modeling row.
- **Numbers**: app unit tests 91 → 94 (`app/tests/modeling.test.ts`); `new-column.mjs` 23 of 23
  checks pass (context menu, focus, empty and taken names refused, no-data hint, refresh,
  create, select, QAT Undo, `Column 2`, Esc, calculation group refused, saved TMDL typed
  `int64`). Open: a PBIP without a data cache opens with no rows and the type is inferred from
  values, so the bar asks for a refresh first; Desktop types the formula statically.

### Release v0.5.0

- **What**: version 0.5.0 (`scripts/set-version.sh`: `Cargo.toml`, `Cargo.lock`, `fuzz/Cargo.lock`,
  `app/package.json`, `app/package-lock.json`). CHANGELOG `[Unreleased]` moved under `[0.5.0]`
  with a summary and a line for the ureq, walkdir, read-fonts and Svelte bumps; new empty
  `[Unreleased]`. The three Format pane commands already say `since 0.5.0`, so
  `docs/COMMANDS.md` is unchanged. Release status in README, AGENTS.md §1, ROADMAP (v0.5.0 row,
  an "In v0.5.0" table, and the "In v0.4.0" table back to resvg 0.50, which #155 had bumped) and
  the MCP example's `serverInfo.version`; the npm section of `THIRD_PARTY_NOTICES.md` picks up
  Svelte 5.60.2.
- **Why**: 8 first-parent commits since v0.4.0 (#149–#158): the M19 Format pane slice 1, the
  M10.3 column editor, the milestone docs reconciliation and dependency updates.
- **Numbers**: 130 `pbi-ops` commands (127 in v0.4.0) plus the `ai.*` commands; `cargo test
  --locked --no-fail-fast` 1,796 passed, 0 failed (Windows); `cargo xtask perf --quick`: 13 ok,
  3 over target (P05, P09, P18), 0 over max.

### Dependabot PR #155: resvg and usvg 0.51.0

- **What:** The `resvg` and `usvg` requirements go from 0.50.0 to 0.51.0. usvg 0.51 drops the
  lifetime, `fontdb` and `image_href_resolver` from `Options` and takes a third `&Resolvers`
  argument in `Tree::from_str`/`from_data`; image string resolvers get the resolvers as a third
  argument. `pbi-render`'s `png` module now keeps a shared `FontdbResolver` over the bundled-only
  database and exposes `usvg_resolvers()` (data-URI images only) next to `usvg_options()`, used by
  PNG rasterization, SVG image decoding and PDF SVG-image rasterization; tests pass
  `Resolvers::default()`. `Cargo.lock` keeps `read-fonts` 0.46 (now a direct dependency on
  `dev`) beside usvg's 0.47 and adds `filtra`; the Rust section of `THIRD_PARTY_NOTICES.md` is
  regenerated (it also picks up `dev`'s `ureq` 3.6 and `walkdir` 3.1 bumps).
- **Why:** Keep up with upstream rendering fixes (Dependabot).
- **Numbers:** The 8 Acme Outfitters pages render to byte-identical PNGs before and after;
  `pbi-render` tests and the 9 render snapshots pass unchanged; goldens SKIP (no local images).

## 2026-12-13

### M19 slice 1 completion: review fixes, remaining descriptors, accessibility, perf (58cda4f, 9903991, 6aa9980, 1d1d65a)

- **What**: review fixes (legend positions `LeftCenter`/`RightCenter`; enum selects show a
  placeholder for an unlisted value; read-only cards filtered per `object.property` and selector,
  not per object; coverage reset when the selected visual changes); subtitle drawing
  (`layout/mod.rs`), card and new-card `labelDisplayUnits` (`card.rs`), visual header formatting
  through `canvas.render`'s new `header` (`VisualHeaderOut`, app hover toolbar); a test that a
  format edit re-renders a cached visual; Format pane focus, label, group-name and target-size
  fixes found by the new `scripts/app-checks/format-pane-a11y.mjs` (edits made while one is in
  flight are queued in order, `createEditQueue`, rather than dropped); an informational M19
  screen-reader journey; perf scenario P24 `format-property-rerender`.
- **Why**: PR #152 review and issue #151 acceptance criteria.
- **Numbers**: 101 of 101 descriptors implemented (was 94); a11y check 38 passed, 0 failed
  (Windows 11, WebView2 158); P24 median 14.5 ms (target 50), P09 55.3 ms in the same run
  (over its 50 ms target, under max 150; no Windows baseline); render snapshots unchanged.
- **Open**: A6 screen-reader run (NVDA/Guidepup not installed here), GT-6 Desktop-open check and
  ground truth (need Power BI Desktop), the pane reloads the catalog twice per edit.

### M19 slice 1: Format pane for core visual properties (e1707b3)

- **What**: `pbi_pbir::format_catalog` (101 hand-written descriptors: object, property, value
  type, default, selector, requires, status, visual types) and `objects::{set_property,
  remove_property, property_for}` plus Desktop literal encoders; `pbi_render::formatting`
  (effective values through the theme, bundled-font check, theme swatches); registry commands
  `report.visual.formatCatalog`, `report.visual.setProperty`, `report.visual.resetProperty`
  (`pbi-ops` `commands/format.rs`, `since 0.5.0`, one `ReplaceObjects` undo step per edit);
  `save_in_place` now writes `visualContainerObjects` (it refused visuals whose container
  formatting changed); explicit data-label colors now apply inside bars (`bar.rs`); app
  `FormatPane.svelte` + `lib/formatPane.ts` inside the Format visual tab (read-only cards stay
  for objects outside the catalog).
- **Why**: DESKTOP-PLAN M19 (slice 1 of M19.1/M19.2/M19.3/M19.6); GAPS §10 "visual formatting
  object editors".
- **Numbers**: 94 of 101 descriptors implemented (93 %), 7 planned (subtitle 2, visual header 3,
  card display units 2); `format_catalog.rs` renders every descriptor on up to 4 Acme visuals per
  type (14 families verified, 5 data-dependent exemptions listed in the test), 2 tests, about
  42 s; `pbi-ops` `tests/format.rs` 3 tests, among them more than 300 property values set on all
  13 Acme visual types, saved, reopened and read back equal; `pbi-pbir` 4 and `pbi-render` 2 new
  unit tests; app `tests/formatPane.test.ts` 3 tests.
- **Open**: accessibility run (`docs/accessibility/m19-format-pane.md`, not run), Desktop-open
  check (GT-6, Windows), perf scenario for setProperty + re-render, other visual types, page and
  report formatting.

## 2026-12-11

### M10.3 column Properties pane

- **What:** Added calculated-column type selection, format presets alongside custom strings, and
  hidden state via existing undoable column edits. Unsupported source types remain read-only.
- **Why:** Complete the bounded M10.3 Properties pane slice without changing engine semantics.
- **Numbers:** Six type choices and ten format choices; app unit tests 83 pass, `dashcraft-app`
  tests 33 pass, `scripts/app-checks/modeling-a11y.mjs` 51 passed, 0 failed (Windows, WebView2).
  Source-column conversion and richer formatting controls remain open.

### Milestone status and documentation refresh

- **What**: Updated the roadmap and plan to mark M8 complete, record M9.1–M9.11 as shipped while
  leaving M9 acceptance open for its missing screen-reader journey, and align the baseline and gap
  summaries with v0.4.0. Refreshed M8 A6 notes from hosted run 46584858520.
- **Why**: M8/M9 completion and the M10 baseline were stale or inconsistent across the roadmap, plan and scorecard.
- **Numbers**: M8 NVDA 47 passed; VoiceOver 33 passed, 7 missed and 4 notes; Orca 27 passed, 16
  missed and 1 note. The VoiceOver and Orca misses are informational under ADR-0030. M9 A6 remains
  unimplemented.

### Release v0.4.0

- **What**: version 0.4.0 (`scripts/set-version.sh`: `Cargo.toml`, `Cargo.lock`, `fuzz/Cargo.lock`,
  `app/package.json`, `app/package-lock.json`); the script now also refreshes `fuzz/Cargo.lock`,
  whose path entries CI's `fuzz-check` reads with `--locked`. CHANGELOG `[Unreleased]` moved
  under `[0.4.0]` with a summary (no repeated sections or duplicates to merge); new empty
  `[Unreleased]`. The 15 commands added after v0.3.0 (`data.inspectXlsx`, `data.loadXlsx`,
  `m.preview`, `export.pdf`, `model.relationship.validate`, `report.visual.{wells,add,delete,
  changeType,addField,removeField,moveField}`, `report.page.{add,rename,delete}`) say
  `since 0.4.0` (`pbi-ops` `SINCE_0_4_0`; they inherited 0.3.0) and `docs/COMMANDS.md` is
  regenerated. Release status in README, AGENTS.md §1, ROADMAP (v0.4.0 row and an "In v0.4.0"
  table) and the MCP example's `serverInfo.version`.
- **Why**: 28 first-parent commits since v0.3.0: Excel ingestion and the Applied Steps preview,
  report canvas authoring and field wells, the first M10 modeling editors, PDF export, maps and
  ribbon charts, `pbi-locale`, memory caps, Parquet hardening, dependency updates and CI
  hardening with the `dev` branch.
- **Numbers**: 127 `pbi-ops` commands (112 in v0.3.0) plus the `ai.*` commands; 26 changelog
  entries in the 0.4.0 section; `cargo test --locked --no-fail-fast` 1,777 passed, 0 failed.

## 2026-12-10

### PR #143: CI hardening, `dashcraft-app` tests, fuzz pre-check, CI gate

- **What:** `.github/workflows/{ci,fuzz,release,screen-reader}.yml` pin every action to a commit
  SHA with its exact release tag as comment (each SHA checked against its tag; Dependabot's
  github-actions entry updates them). `ci.yml`: `main` and `dev` triggers (PRs into `dev` run
  `rust`/`app` on Ubuntu only via `os_matrix`; `rust-cache` also saves on `dev`); `actionlint` on
  all workflows; no `paths` filter,
  `.github/scripts/ci_scope.py` skips the build jobs for docs and release/fuzz/Dependabot
  configuration; `app` runs `npm audit --audit-level=high` (non-blocking) and, on Linux for Rust
  changes, `cargo test -p dashcraft-app` plus a `bindings.ts` drift check; new `fuzz-check`
  (`cargo check --manifest-path fuzz/Cargo.toml --locked --all-targets`) and `ci-gate` (`CI gate`)
  jobs; `cancel-in-progress` only for pull requests. `docs/ci.md` updated.
- **Why:** the app tests ran nowhere in CI (`dashcraft-app` is not a default member), stale
  bindings and fuzz-target breakage surfaced late, `release.yml`/`fuzz.yml` were never linted, and
  a ruleset needs one check that always reports (a path-filtered workflow never does); `dev`
  prepares a cheaper integration branch (none exists yet).
- **Numbers:** `App` job on `main` 1m35–2m40 per OS; with the app tests on all three OSes
  17m42 (Ubuntu), 17m58 (macOS), 31m48 (Windows); tests now run on Ubuntu only. `ci_scope` tests
  9/9; `actionlint` clean on the four workflows.

## 2026-12-09

### M10 slice 1: column properties and relationship editors (#115, PR #142)

- **What:** `pbi-model` `SetColumnProperties` (sort by column, summarize by with
  `SummarizationSetBy = User`, data category, key; one undo step) with the sort-by checks (same
  table, no circular chain: the LINT019 rule, now shared) and one key per table; renames follow
  `sortByColumn` and deleting a sort-by target is refused. `pbi-session` `validate.rs`:
  relationship checks REL001 (what the model refuses: same table, duplicate), REL002 (a second
  active filter path, naming the existing path and the new one), REL003 (duplicate or blank
  one-side keys in the loaded data, a warning). `pbi-ops`:
  `model.column.update` takes `sortByColumn`, `summarizeBy`, `dataCategory` and `isKey` (sort
  column one value per row over the loaded data), new `model.relationship.validate`, and
  relationship create and update refuse REL002. App: `modeling.ts`, the Properties pane's
  column fields (`PropertyField` select and checkbox modes) and an editable Manage relationships
  dialog (New relationship, Edit, Delete; validate first, errors block, warnings need *Apply
  anyway*). Ground truth: `tmdl-modeling` corpus (11 cases, unrecorded, SKIP). Perf: `P23`
  (`relationship-validate-1m`). A11y: `scripts/app-checks/modeling-a11y.mjs`,
  `docs/accessibility/m10-modeling.md`.
- **Why:** M10.3 and M10.6 ([DESKTOP-PLAN](DESKTOP-PLAN.md#m10-modeling-core)), issue #115.
- **Numbers:** registry 136 commands (127 core). `P23` validation over 1M rows 0.53 ms median,
  0.82 ms first call (budget 500 ms). App node tests 81 (11 new in `modeling.test.ts`),
  `dashcraft-app` tests 33, `modeling-a11y.mjs` 48 of 48 on Windows / WebView2. Commits 68d6faf
  (registry), 47eefb1 (perf, ground truth), 2e8c0e5 (app).
- **Open:** the security-filter option and Autodetect in the dialog, data type and format presets
  in the Properties pane, recording the `tmdl-modeling` cases on Windows (GT-4, GT-6).

### Dependabot PR #140: Tauri 2.13 on both sides, Svelte 5.60, Vite 8.4

- **What:** `app/package.json` and `app/package-lock.json` bump `@tauri-apps/api` and
  `@tauri-apps/cli` 2.13.0, `@tauri-apps/plugin-dialog` 2.9.0, `@types/node` 26.6.11, `svelte`
  5.60.0, `svelte-check` 4.7.9 and `vite` 8.4.1. The Tauri CLI rejects a JS/Rust minor-version
  mismatch, so `app/src-tauri/Cargo.toml` moves to `tauri` 2.13, `tauri-build` 2.8 and
  `tauri-plugin-dialog` 2.9 (`rfd` 0.18, the gtk-rs 0.19 line that `tauri` 2.13 needs).
  `Cargo.lock` changes only the app's Tauri tree (gtk-rs 0.19/0.22, `wry` 0.58, `tao` 0.38,
  `webkit2gtk` 3.1, `soup3` 0.9, `muda` 0.22); no default-member dependency changes and the Linux
  system libraries stay `webkit2gtk-4.1`, `libsoup-3.0` and `gtk+-3.0`. `THIRD_PARTY_NOTICES.md`
  regenerated (also fixes the `@tauri-apps/api` and `svelte` rows that were stale on `main`);
  `app/README.md` and `docs/packaging.md` say Tauri 2.13 (still no deb package-name option).
- **Release notes:** no breaking change for us: capabilities (`core:default`, `dialog:allow-open`,
  `dialog:allow-save`), `tauri.conf.json` and the `open`/`save` dialog calls are unchanged; Tauri's
  MSRV is 1.92 and the dialog plugin's 1.94 (ours 1.94). The new `pacman` bundle target is part of
  `"all"` only, our targets are explicit. The deb and rpm bundlers now always add Tauri's
  `asset://` GStreamer plugin, downloaded hash-pinned at bundle time; unused because the asset
  protocol is off (documented in `docs/packaging.md`). On macOS and Linux the app URL gains a
  trailing slash (`tauri://localhost/`).
- **Why:** Dependabot group update; without the Rust side `tauri build` (release, screen-reader
  workflow) fails the version check.
- **Numbers:** `npm run check` (svelte-check 0 errors, 70 node tests), `npm run build`,
  `cargo clippy -p dashcraft-app`, `cargo test -p dashcraft-app` (32 passed, bindings unchanged),
  `tauri build --debug --no-bundle` and `cargo deny check` pass on Windows.

### Report canvas authoring and visual field wells

- **What**: Added `pbi-model::report_wells` and reversible page/visual/well commands (`AddPage`, `RenamePage`, `DeletePage`, `AddVisual`, `DeleteVisual`, `ChangeVisualType`, `AddVisualField`, `RemoveVisualField`, `MoveVisualField`); added AST-to-PBIR conversion in `pbi-pbir` and lossless `save_in_place` persistence for page and visual creation, deletion, renames, `visualType`, `queryState`, `sortDefinition`, and `visualInteractions`; registered 10 typed commands in `pbi-ops` (`report.visual.{wells,add,delete,changeType,addField,removeField,moveField}`, `report.page.{add,rename,delete}`) and updated `docs/COMMANDS.md` and `app/src/lib/ops.gen.ts`; wired canvas pointer drag/resize/nudge, backend-driven field wells, and page tabs in `app/`.
- **Why**: Close the report authoring gap (`docs/GAPS.md` §10 row `Report editing`, score 1 → 3) while keeping `pbi-ops` as the single source of truth for both CLI/MCP callers and the UI.
- **Review fixes** (rebased on `main` 90479fc): added pages and visuals get fresh, distinct object ids (an added page shared its id with its first visual) and names that are safe PBIR folder names (`is_valid_pbir_name`); a save that changes no page order leaves `pages.json` as it is (ADR-0014); a page or visual written from the model alone (added, or deleted, saved and restored by undo) keeps its filters, groups, annotations and unknown keys, and rewriting a visual's `queryState` keeps the source JSON of unchanged projections (golden rule 14); `report.visual.resize` takes optional `x`/`y`, so a resize from the left or top edge is one undo step; keyboard resize (Alt+arrows) and F2 page rename with focus return (ADR-0015).
- **Numbers**: `pbi-ops` `report_authoring` 2 passed, `pbi-core` `save_in_place` 19 passed, `pbi-pbir` `roundtrip` 5 passed (81 Acme visuals written from the model equal their files), app Node tests 70 passed (`canvasEdit.test.ts` 7); `svelte-check` 0 errors, 0 warnings.

### Hardened `.xlsx` workbook ingestion & Power Query Applied Steps preview

- **What**: Added a pure-Rust streaming OOXML reader (`pbi-m::xlsx`) and `Excel.Workbook` standard-library function alongside `Session::inspect_xlsx` / `Session::load_xlsx` (`data.inspectXlsx`, `data.loadXlsx`), plus AST-prefix `let` step extraction and bounded preview evaluation (`pbi-m::preview`, `m.preview`) and an Applied Steps / Data Preview workbench in `app/`.
- **Why**: Support unencrypted `.xlsx` workbooks without external C/unsafe dependencies while hardening against zip bombs, XML event bombs, `sharedStrings` allocation bombs, inverted/out-of-bounds `tableN.xml` definitions, and relationship traversal; enable step-by-step M debugging over arbitrary `let` lengths with per-cell error reporting.
- **Review fixes**: XML character and entity references decoded in cell text, date-formatted serials returned as dates (1900 leap-year bug kept), `quick-xml` from the workspace dependencies, a `fuzz_xlsx` target (20 targets), the ZIP entry-count (10,000) and compression-ratio (1000:1 above 1 MiB) caps, a test that XLSX loads hit the session memory cap, accessible names for the step preview grid, and `FORMATS.md` / `docs/CLI.md` entries.
- **Numbers**: `517` M library names (`387` functions, `50` types, `80` constants); the earlier docs count of 515 was one short. `pbi-m` (`xlsx` + `preview`), `pbi-session`, `pbi-ops`, `pbi-ai` registry and `app/` unit test suites pass.

### Dependabot PR #139: sha2 0.11.3, flate2 1.1.11, bytes 1.12.2

- **What:** `Cargo.lock` only (manifest requirements unchanged): `sha2` 0.11.1 → 0.11.3,
  `flate2` 1.1.10 → 1.1.11, `bytes` 1.12.1 → 1.12.2, re-applied on current `main` with
  `cargo update --precise` and none of the original lockfile's unrelated churn. The PR's
  `tauri-build` 2.8 and `tauri-plugin-dialog` 2.9 bumps are dropped: the Tauri CLI refuses to
  build when the Rust and JS Tauri packages differ in minor version, so they move with the
  `@tauri-apps/*` packages in #140. `THIRD_PARTY_NOTICES.md` Rust rows updated.
- **Why:** Upstream bug fixes: `sha2` aarch64/RISC-V backend fixes (0.11.2 was yanked);
  `flate2` gzip header error handling and sync flushes across output buffer boundaries (the
  PNG and ZIP paths); `bytes` sign extension in `try_get_int` (used through `pbi-m`).
- **Numbers:** No code changes; workspace gates pass unchanged.

### Dependabot PR #134: resvg and usvg 0.50.0

- **What:** The `resvg` and `usvg` requirements in the root `Cargo.toml` go from 0.49.0 to 0.50.0;
  `Cargo.lock` brings `harfrust` 0.15, `skrifa` 0.49, `read-fonts` 0.46 and `svgtypes` 0.16.2 with
  them, re-resolved on `main` so `swash` keeps `skrifa` 0.44 (the original lockfile moved it to
  0.40) and without the unrelated `syn` edge churn. `THIRD_PARTY_NOTICES.md` regenerated (Rust
  section).
- **Why:** Upstream fixes used by PNG rasterization: `currentColor` inheritance, filter primitive
  subregions, CSS `style` parsing, fractional pattern tiles, recursive-reference and `xlink:href`
  loop detection, and a default parsing depth limit.
- **Numbers:** No API changes needed. The 8 Acme Outfitters pages render to byte-identical PNGs
  before and after; workspace tests and the 9 render snapshots pass unchanged; goldens SKIP (no
  local images). Render perf scenarios (P01–P03, P07–P09, P11, P13) on Windows: 8 ok on both,
  medians within noise.

## 2026-12-08

### Dependabot PR #132: DataFusion 55.3.0

- **What:** `Cargo.lock` updates the 30 `datafusion*` crates from 55.2.0 to 55.3.0 (manifest
  requirement `55.2` unchanged), re-applied on current `main` without the unrelated `syn` and
  `windows-sys` edge churn of the original lockfile; `THIRD_PARTY_NOTICES.md` rows and the living
  DataFusion version in `AGENTS.md` and `.github/dependabot.yml` updated.
- **Why:** Upstream patch release with fixes for unsafe integer interval and cast-constraint
  propagation (filter predicates as used by `Session::sql` and grid filters), sort-merge and
  outer-join edge cases, `LEAD`/`LAG IGNORE NULLS`, and spill-file memory pinning.
- **Numbers:** Arrow/Parquet stay at 59.3.3. Workspace tests, Desktop ground truth (all recorded
  cases match or are listed) and the 9 render snapshots pass unchanged; quick perf on Windows has
  the same 12 ok / 2 over target (P05, P18) as `main`, with medians within noise.

### Live memory caps, oldest-undo eviction, shared page-filter memoization, and 10M-row DAX tier

- **What**:
  - `pbi-engine` (`memory.rs`, `storage.rs`, `rowset.rs`, `engine.rs`): added distinct allocation
    byte accounting (`HeldBuffers`, `EngineSnapshot::memory_bytes`, `Detached::memory_bytes`,
    `RowSet::memory_bytes`, `default_memory_cap` from `/proc/meminfo` `MemTotal / 2` on Linux and
    no cap where host RAM is unknown), and switched `VisibleCache` to return `Arc<VisibleRows>` from
    `visible_shared` across both empty and filtered contexts with bounded FIFO eviction and
    `Arc::ptr_eq` short-circuits in `FilterKind` and `TableFilter` equality.
  - `pbi-dax` (`budget.rs`, `context.rs`, `error.rs`, `interp.rs`, `fast.rs`, `functions/`): added
    live intermediate allocation tracking (`EvalContext::with_memory_cap`, fatal
    `DaxError::MemoryLimit`, `try_to_record_batch`), lexical temporary refunds per iterator row
    and call/variable scope, streaming scalar accumulation in `SUMX`/`AVERAGEX`, and `visible_shared`
    adoption in hot callers.
  - `pbi-model` + `pbi-session` + `pbi-ops`: added `Command::retained_ids`, `History` inspection/drop
    helpers (`undo_retained_ids`, `redo_retained_ids`, `drop_oldest_undo`),
    `SessionLimits::max_memory_bytes`, `RefreshReport::undo_dropped`, `SessionError::MemoryLimit`,
    and atomic oldest-undo eviction inside `Session::try_commit` (preserving live state and undo
    history if shedding cannot fit the candidate refresh).
  - `pbi-render` (`query/{context,exec,mod}.rs`): extracted `PageFilterBase` once per
    `QueryEnv::query_page` call and propagated fatal `DaxError::MemoryLimit` errors.
  - `perf/` + `crates/pbi-dax/examples/perf_dax.rs`: added scenario `P18` (`dax-measures-10m`).
- **Why**: cap intermediate DAX memory without breaking row-by-row iterators, evict oldest
  detached undo buffers automatically under session memory pressure instead of failing on stale
  history, and eliminate 1.25 MB bitset clones and redundant report/page filter planning at 10M rows.
- **Numbers**: new tests (`memory_and_memo` 2, `pbi-dax/memory_cap` 2, `pbi-session/memory_cap` 2,
  `query_visuals::page_query_matches_individual_visuals_with_shared_page_filter_base` 1, plus
  `memory::tests` and `budget::tests` unit tests) and full suites (`pbi-model`, `pbi-engine`,
  `pbi-dax`, `pbi-session`, `pbi-render`, `pbi-ops`, `pbi-ai`, `xtask`, `dashcraft-cli --test ops`)
  pass offline `--locked` with zero warnings under `clippy --all-targets -- -D warnings`,
  `xtask layers`, and `cargo deny`. Quick release perf (`xtask perf --quick --scenario P04 --scenario P18`
  on Linux x86-64 Ryzen 5 7535HS): `P04` 51.0 ms median (target 100), `P18` 471 ms median (target 200, max 1000;
  the M17 goal from `docs/DESKTOP-PLAN.md`, a known miss until compressed storage).
- **Review fixes** (maintainer, on rebase onto `main`): table-snapshot undo steps now retain their
  columns' ids (a table redefinition's removed column kept its data for undo); streaming
  `SUMX`/`AVERAGEX` again let a later evaluation error win over an earlier wrong-typed value; no
  default memory cap where host RAM is unknown (was a 1 GiB fallback that refused larger loads on
  Windows and macOS); the scenario renumbered `P14` → `P18` with the DESKTOP-PLAN budgets
  (P14 is reserved for `query-step-preview`). Windows x86-64 desktop, full runs: `P04` 42.7 ms
  (main 42.6), `P02` 269 ms (main 265), `P09` 45.0 ms (main 44.7), `P18` 419 ms.

### Hostile Parquet pre-validation (`Parquet.Document`) and OS-safe PBIP/TMDL filenames

- **What**: `pbi-m` adds `Parquet.Document(binary, [options])` guarded by a bounded Thrift Compact
  Protocol pre-validator (`crates/pbi-m/src/stdlib/parquet/{thrift.rs,mod.rs}`), catching
  truncated footers, deep nesting (`MAX_THRIFT_DEPTH = 32`), container length bombs, bad schema
  trees, out-of-range chunk offsets, missing dictionary pages, V2 level-length mismatches, and
  oversized page buffers (`256 MiB`/page, `1 GiB` cumulative) before `parquet`/`arrow` decode,
  wrapped in `catch_unwind`; adds fuzz target `fuzz/fuzz_targets/parquet.rs`. `pbi-tmdl` and
  `pbi-core` (`filename.rs`, `writer.rs`, `save.rs`, `save_in_place.rs`) escape Windows reserved
  device names (`CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9`, `LPT0`–`LPT9`, `COM¹..³`, `LPT¹..³`),
  leading dots/spaces, and overlong components with deterministic SHA-256 stem truncation, and keep
  atomic `.tmp` filenames bounded.
- **Why**: malicious Parquet footers/page headers must fail cleanly as `DataFormat.Error` instead of
  OOMing or panicking third-party decoders, and table/project names such as `CON`, `..`, `LPT²`, or
  >200-byte names must save cleanly on Windows, macOS, and Linux (`os error 36`).
- **Numbers**: `Parquet.Document` passes `m-library`/`m-arity` Desktop parity checks and 6 Parquet
  integration tests; `pbi-tmdl`, `pbi-core`, and `pbi-session` save/export suites pass cleanly.
- **Review fixes** (cc56191, 6d52274, 82f1f89): a preserving TMDL write keeps the previous file
  name of each table, role, culture and perspective (an edited `.Notes` table no longer gains a
  duplicate `%2ENotes.tmdl`); reserved names percent-encode their first character (`CON` →
  `%43ON`) so they cannot collide with a real `_CON`; folder names keep the earlier 120-character
  cut; out-of-range Parquet durations and times read as null instead of panicking; a zero
  `dictionary_page_offset` means no dictionary; the hand-built footer tests now reach the checks
  they name. Open: Power BI Desktop's own TMDL file naming for reserved and dot-leading names is
  unverified, and `Parquet.Document` has no Desktop ground-truth case yet.

### Clean-room culture engine (`pbi-locale`) across DAX, M, Session, and Render

- **What**: added the std-only L0 crate [`crates/pbi-locale`](../crates/pbi-locale) (39 bundled
  cultures, invariant culture, language-tag fallback, standard and South Asian `min_grouping` digit
  grouping, DAX and Power Query currency/percent layouts, localized number/date/time parsing, and
  Unicode/Turkish casing and collation); replaced `pbi-m`'s duplicated `date_names` table and
  wired `pbi-locale` into `pbi-dax` (`FORMAT`, `FIXED`, `VALUE`, `USERCULTURE()`,
  `EvalContext::with_culture`), `pbi-m` (`Number.*`, `Int*.From`, `Currency.From`, `Date*/Time.*`,
  `Text.From/Format/Upper/Lower/Proper`, `Comparer.FromCulture`, `Table.TransformColumnTypes`),
  `pbi-session` (`Session::eval_context`), and `pbi-render` (`DataView.culture`, render-cache
  fingerprinting, compact display units, axis ticks, continuous date ticks, currency styles, and KPI
  deltas).
- **Why**: replace `en-US`-only formatting/parsing/sorting with clean-room, zero-external-dep
  locale support while keeping `en-US` ground-truth output unchanged.
- **Numbers**: `cargo xtask layers` reports 16 layered crates and 53 internal edges; tests pass
  across `pbi-locale` (6), `pbi-dax` (192 + 2 doctests), `pbi-m` (175 + 3 doctests), `pbi-session`
  (105 + 1 doctest), `pbi-render` (309), `pbi-ops` (173 + 1 doctest), and `xtask` (29).
- **Review fixes**: rebased on the maps and ribbon charts (ribbon labels take the culture too);
  M's `"t"`/`"g"` in `en-US` print .NET's 12-hour short time again (`2:07 PM`, not `14:07`) while
  DAX `Short Time` stays 24-hour in every culture; [ADR-0017](adr/0017-cultures-and-regional-settings.md)
  records the decisions (layer-0 crate, `pbi-m`'s only dependency, never the OS locale, data
  provenance); new `locale_parse` fuzz target (17 → 18) and an unrecorded `format-cultures`
  ground-truth corpus (168 `FORMAT` cases in eight cultures, `SKIP` until recorded on Windows).

## 2026-12-03

- **Offline maps (`map`, `filledMap`, `shapeMap`, `azureMap`) & `ribbonChart` (`crates/pbi-render`)**:
  - Replaced placeholder boxes with full clean-room SVG/PNG renderers (`geo.rs`, `map.rs`, `ribbon.rs`) without adding crate dependencies or any runtime network calls.
  - Bundled distilled public-domain Natural Earth vectors in `crates/pbi-render/assets/geo/` (`177` countries, `51` US states + DC, `7,341` populated places; `461.7 KiB` total, generated via `scripts/geo/build_natural_earth.py`) supporting city/state/country disambiguation, `Latitude`/`Longitude`, Mercator/Equirectangular/Albers USA projections (with disjoint AK/HI insets), gradient & conditional choropleth fills, bubble sizing, collision-checked labels, and `"Natural Earth"` attribution.
  - Added `ribbonChart` ranking series by descending value within each category and connecting corresponding blocks with smooth cubic Bézier ribbons alongside highlights, inside data labels, and `HitId::data_point` hit areas on the stacked segments.
  - Verified with `123` unit tests, `23` `visuals_more` tests, `7` `samples_reference` tests, `9` `render_snapshots` tests, `3` `visuals_charts_reference` tests, plus rendered PNG inspection on the Acme Store Performance page and the Microsoft samples' Pipeline Trends (Regional Sales), Regional Sales Overview and Corporate Spend pages.
  - Review follow-up: [ADR-0021](adr/0021-offline-geodata.md) records the decision (Natural Earth, 512 KiB budget checked by a test, offline geocoding only, no tiles); ISO codes and names now win over another country's alias (`SK` was South Korea through its `S.K.` abbreviation); the Acme store map's title drops "(not rendered offline)"; docs no longer claim outside ribbon labels or clickable ribbons. GAPS Visuals 2.3 → 2.5.

## 2026-12-02

### Vector PDF export (`pbi-render::pdf`, `export.pdf`, `dashcraft render --pdf`)

- **What**: Added clean-room vector PDF 1.7 generation in `pbi-render::pdf` (`mod.rs`, `emit.rs`, `ttf_subset.rs`), registered the `export.pdf` command in `pbi-ops` (`commands/pdf.rs`, syncing `docs/COMMANDS.md` and `app/src/lib/ops.gen.ts`), and added `--pdf <FILE>` plus `--out-dir --format pdf|all` to `dashcraft render` (`crates/dashcraft-cli/src/cmd/render.rs`). Documented in `docs/CLI.md`, `docs/ARCHITECTURE.md`, `docs/GAPS.md`, and `CHANGELOG.md`.
- **Why**: Close the deterministic, text-selectable vector PDF export item (`M24.9`).
- **Numbers**: `cargo fmt --all -- --check`, `cargo xtask layers`, `cargo deny --offline check bans licenses sources`, `cargo clippy -p pbi-render -p pbi-ops --all-targets --locked -- -D warnings`, and 611 tests across `pbi-render`, `pbi-ops`, `pbi-ai`, and `dashcraft-cli` passed (`0` failed; includes 6 new PDF tests covering all 9 bundled fonts, xref/stream/ToUnicode/FontFile2 structure, multi-page determinism, registry `export.pdf`, and CLI flags).

## 2026-12-01

### Restricted output overwrite safety

- **What**: `pbi-ops` checks nonempty capability roots, honors `overwrite` for each PBIP file,
  and fails safely when atomic no-clobber creation is unavailable.
- **Why**: avoid replacing existing files during restricted project conversion or a concurrent write.
- **Numbers**: 2 regression cases cover a nonempty root and a file created after the directory check.

### CodeQL code-scanning alerts

- **What**: `scripts/app-checks/cdp.mjs` gains `js(value)`: `JSON.stringify` with `<`, `>`, `/`,
  U+2028 and U+2029 escaped as `\uXXXX`; `bookmarks`, `editing-smoke`, `external-changes`,
  `formula-keys` and `recovery` use it where a value is spliced into an evaluated function
  expression. `screen-reader.mjs` escapes backslashes before pipes in report cells.
  `app/tests/daxEditor.test.ts` removes the caret marker by index instead of a first-match
  `replace`; `pbi-core/tests/formats.rs` `assert_no_leak` no longer prints the hidden value and
  reports the caller's line (`#[track_caller]`).
- **Why**: alerts 1 to 11 (`js/bad-code-sanitization`, `js/incomplete-sanitization`,
  `rust/cleartext-logging`).
- **Numbers**: 11 open alerts → 0 expected after the next scan; app `npm run check` 59 tests pass,
  `pbi-core --test formats` 17 tests pass; evaluated values are identical (checked by evaluating
  `js` output).

## 2026-11-30

### Nightly fuzz and property-test findings

- **What**: `pbi-session` (`edit.rs`, `recalc.rs`): a column rename leaves its own calculated
  table's expression alone, and recalculation normalizes that expression the same way.
  `pbi-tmdl`: the formatter puts a leading one-level block two levels deep when indenting with
  spaces, so the indent width it detects on re-reading is the same (`service/format.rs`); the
  preserving writer quotes untyped `ref` object names (`writer.rs`). Tests:
  `renaming_a_calculated_table_column_keeps_its_expression` (`pbi-ops` e2e), a formatter unit
  test and a `fuzz_findings_round_trip` case; four crash inputs added as
  `fuzz/seeds/{tmdl,tmdl_service}/regression-*`.
- **Why**: nightly fuzz failed intermittently on `tmdl_service.rs:119` (format not idempotent)
  and `tmdl.rs:63` (preserving writer changed the model); the registry property test (seed 40)
  left time-intelligence measures BLANK after undoing everything. Renaming `Date[Date]` rewrote
  `YEAR([Date])` in Date's `ADDCOLUMNS(CALENDAR(…))` to the new name, which CALENDAR does not
  return; the next recompute (here, undoing an expression change) failed and emptied the table.
- **Numbers**: the property test on seeds 40–43 at 10,000 steps passes (seed 40 failed at step
  68); all four crash inputs pass the fuzz invariants.

### CI: new RustSec advisories

- **What**: `Cargo.lock` takes Arrow and Parquet 59.3.3, `url` 2.5.9, `cookie` 0.18.3, `zstd`
  0.13.6 and `zstd-safe` 7.4.2;
  `deny.toml` drops the three zstd ignores (fixed in the 0.13 line now) and ignores
  RUSTSEC-2026-0543 (chrono unmaintained, no safe upgrade, required by Arrow and DataFusion);
  `THIRD_PARTY_NOTICES.md` regenerated (zstd-sys 2.2.0 adds BSD-2-Clause, already allowed).
- **Why**: `cargo deny check advisories` failed on every PR from 2026-11-30 (RUSTSEC-2026-0543,
  -0592, -0594, -0595).
- **Numbers**: 21 crates updated; advisory ignores 3 → 1.

## 2026-11-24

### M10.11 linter rule LINT020: multiple active relationships between the same pair of tables

- **What**: `pbi-core` linter rule `LINT020` (`MULTIPLE_ACTIVE_RELATIONSHIPS`) flags models where more
  than one active relationship joins the same pair of tables (regardless of endpoint direction),
  reporting origin, object id, and actionable suggestions to deactivate conflicting paths.
- **Why**: DESKTOP-PLAN M10.11 ambiguous relationships. Power BI Desktop rejects models with
  ambiguous active direct filter paths between two tables; DashCraft previously guarded against this
  only during interactive mutation commands (`structure.rs`), allowing multiple active paths from
  raw TMDL/TMSL loads or external project edits to pass unflagged.
- **Numbers**: 1 new lint rule (19 → 20); 4 new unit tests covering duplicate active paths, reversed
  endpoints, inactive relationships, and independent table pairs; 0 new dependencies.

## 2026-11-20

### M8 Compare announcements and accessibility checks

- **What**: Compare shows the meaning of the line markers and announces the result through a
  persistent live region. The screen-reader journey keeps speech from the step that opens the
  dialog. Windows also checks the UI Automation tree for the bar, Compare and Document recovery.
- **Why**: M8's A6 comparison result went unrecorded in the latest scheduled run. The old step
  cleared the speech log after Compare had opened.
- **Numbers**: One announcement promoted to a required check and three Windows UI Automation
  checks added. The 59 frontend tests and 32 Rust app tests pass. The updated hosted A6 evidence
  remains open.

## 2026-11-13

### M10.11 linter rule LINT019: circular and self-referencing sortByColumn dependencies

- **What**: `pbi-core` linter rule `LINT019` (`CIRCULAR_SORT_BY`) flags columns where `sortByColumn`
  references the column itself or forms a multi-hop circular dependency chain (`A → B → A`),
  reporting origin, cycle path, and actionable suggestion.
- **Why**: DESKTOP-PLAN M10.11 sort-by violations. Power BI Desktop rejects models with circular
  sort-by dependencies during processing; DashCraft previously only verified target existence
  (`LINT017`), allowing circular chains to pass unflagged and requiring ad-hoc guards in
  downstream query execution.
- **Numbers**: 1 new lint rule (18 → 19); 3 new unit tests covering self-sort, 2-hop cycles, and
  acyclic sort chains; 0 new dependencies.

## 2026-11-12

### Release v0.3.0

- **What**: version 0.3.0 (`scripts/set-version.sh`: `Cargo.toml`, `Cargo.lock`, `app/package.json`,
  `app/package-lock.json`); CHANGELOG `[Unreleased]` moved under `[0.3.0]` with a summary, its
  repeated `Changed` and `Documentation` sections merged and one duplicate entry dropped; the
  registry catalog's `since` corrected from 0.2.0 to 0.3.0 (`pbi-ops` `SINCE`; the registry
  first ships in 0.3.0, as `pbi-ai` already said) and `docs/COMMANDS.md` regenerated; README,
  AGENTS.md and ROADMAP release status; THIRD_PARTY_NOTICES says MIT OR Apache-2.0.
- **Why**: DESKTOP-PLAN M6, M7 and M9 are complete and M8's features have shipped (its A6
  screen-reader steps for the bar and Compare are still open); 183 commits since v0.2.0.
- **Numbers**: 161 changelog entries; 112 command `since` lines updated.

### Reliable external-change announcement (screen-reader CI)

- **What**: the app sets the "Files changed on disk" status message `ANNOUNCE_DELAY_MS` after the
  notification bar appears (and only while that change is still shown);
  `scripts/app-checks/external-changes.mjs` waits for the message.
- **Why**: the gating NVDA job failed S33 ("a change on disk is announced", heard nothing) on 5
  of the last 10 completed runs, though the bar was shown each time: the live-region change made
  in the same frame as the bar's insertion was dropped. VoiceOver and Orca stay informational.
- **Numbers**: local app checks all pass on Windows (external-changes 51, editing-smoke 23,
  editing-a11y 21, formula-intellisense 22, formula-keys 44, recovery 31, bookmarks 28).

### M9.11 save the reading state into the report

- **What**: `pbi-render` `query::persist` (`filter_definition`, `slicer_objects`, `filter_with`:
  conditions back to PBIR filter JSON); `pbi-model` commands `SetVisualObjects` and
  `SetFilterDefinition`; `pbi-core` save in place patches visual `objects` and filter
  definitions of PBIR reports; `pbi-ops` `report.state.persist` (one "Save reading state" undo
  group, `CanvasStore::persist_plan`, canvas state follows the saved selections); the app runs
  it before Save and Save as.
- **Why**: DESKTOP-PLAN M9.11 (ADR-0006's step from view state to document edits); GAPS §6
  persisting selections.
- **Numbers**: 3 writer unit tests, 1 model, 1 save-in-place and 1 registry test; 1 new
  registry command. Refused for `isPersistentUserStateDisabled` and legacy layouts.

### M9.10 measure filters at every level, query reduction and Apply slicers

- **What**: `pbi-render` `query::reduction::QueryReduction` (report `slowDataSourceSettings`,
  PBIR and legacy), `InteractionState::pending_slicers` with `stage`, `apply_pending` and
  `shown_selection` (slicers draw what they show); report and page measure conditions filter each
  visual's rows; cross-highlighting disabled ignores default interactions. `pbi-ops`
  `canvas.applySlicers`, pending slicer selections when the report or a visible "Apply all
  slicers" button asks for them, `pending` and `applyButton` on slicer interactions. App: an Apply
  button on slicers with a pending selection.
- **Why**: DESKTOP-PLAN M9.10; GAPS relative-date and measure filters row 3 → 4.
- **Numbers**: 2 new `pbi-ops` canvas tests; no render snapshot changes. Not checked against
  Desktop: report/page measure filters (Desktop adds them on visuals only), pending selections
  not syncing across pages until applied.

### M9.9 report-level measures, images and legacy themes

- **What**: `pbi-render` `QueryEnv::for_report` and `ReportModels` (report measures in the query
  model), `images` (decode, sanitize, place; image visual, page background and wallpaper images,
  button `icon.image` / `fill.image`), `ThemeResolver::with_images`; `pbi-ops` `ReportImages`
  (resource-package files read from the container, decoded once) attached by
  `canvas::report_theme`, now used by `render.*` and the CLI too (legacy themes); resvg's
  `raster-images` feature (new crates gif, zune-jpeg, image-webp).
- **Why**: DESKTOP-PLAN M9.9; GAPS `reportExtensions.json` 2 → 4, images 1 → 3, `image` 0 → 3,
  legacy reports 3 → 4.
- **Numbers**: 3 new integration tests and 7 image unit tests; no render snapshot changes; the
  COVID-19 sample now draws its 3 images and page backgrounds (a 7890 × 4434 PNG, ~2 s for a
  PNG page render including the decode).

### M9.8 visual header and context menus

- **What**: `pbi-render` focus mode (`InteractionState.focus`, the visual fills the page within
  `FOCUS_MARGIN`, "Show as a table" adds a `<name>~table` table visual of its data below it;
  bookmarks in focus mode set it), `query::export` (summarized data from the visual's query,
  underlying rows of its base table with related columns, row-capped); `pbi-ops` commands
  `canvas.focus`, `canvas.showAsTable`, `canvas.setSpotlight`, `canvas.sortVisual`,
  `canvas.contextMenu`, `export.visualData`, and `sort` / `focus` / `spotlight` in
  `canvas.render`; the app's visual header (Focus mode, More options) and right-click copy items.
- **Why**: DESKTOP-PLAN M9.8, GAPS "Visual header menus" (0 → 3).
- **Numbers**: 3 new tests (`visual_header_focus_sort_spotlight_copy_and_export`,
  `maximize_bookmarks_and_focus_mode_fill_the_page`, `export_summarized_and_underlying_data`);
  no render snapshot changes. Open: Include / Exclude, XLSX export, the base-table heuristic of
  underlying data.

- **M9.7 range and relative slicers.** `pbi_render::query::relative` reads, resolves (against the
  session clock: `RevisionSnapshot::local_now`, `QueryEnv.now`) and writes Power BI's relative
  date/time conditions; `FilterBuilder` applies them at every level (no clock: skipped with a
  warning, so `render` stays deterministic). The slicer draws relative controls and exposes the range
  slider, boxes and pickers; `canvas.setRange` and `canvas.setRelativeDate` (pbi-ops) set them, with
  filter pane summaries ("is between 1 and 10", "is in the last 3 months (calendar)"). App: draggable
  handles (mouse, arrows, Home/End), editable bounds, Last/Next/This pickers (`lib/slicerRange.ts`).
  Tests: 2 pbi-ops canvas tests, 3 relative unit tests, 4 app tests; the Acme time-intelligence
  snapshot loses its "RelativeDate not supported" warning and draws "Last 10 Years".

### M9.4 done: cross-report drillthrough and the source visual's filters

- **What**: `pbi_render::query::drillthrough` carries the source visual's own filters with "Keep
  all filters" (the tooltip page's own loop moved there) and finds cross-report targets
  (`cross_report_targets`, `allows_cross_report_drillthrough`); `drill_through` takes the target
  report and carries the source report's filters across reports. `canvas.drillthroughTargets`
  lists the other reports' pages, `canvas.drillthrough` takes `targetReport`, the Filters pane
  card says "Drillthrough from the X report"; the app labels them "Page (Report)" and Back
  switches report.
- **Why**: DESKTOP-PLAN M9.4 (the service-only cross-report drillthrough, extended to the open
  document until several documents open, M24.8); GAPS Interactions.
- **Numbers**: pbi-render lib 106 tests, pbi-ops canvas 11, app vitest +1.

### M9.5: drill state and spotlight in bookmarks

- **What:** `pbi-render` `query::bookmark` restores a captured visual's drill levels (`singleVisual.activeProjections` of its drill role) and drill path (its `howCreated` Drill filters) into `InteractionState::drill`, and the `spotlight` display mode into the new `InteractionState::spotlight`; the page render fades the other visuals (`SPOTLIGHT_FADE`). Closes M9.5.
- **Why:** M9.5 in `docs/DESKTOP-PLAN.md`; GAPS bookmarks and drill rows.
- **Numbers:** 2 new tests (`bookmark` unit test, `visuals_basics`); render snapshots unchanged.

### M9.1: highlighted values in labels and tooltips

- **What:** `pbi-render` charts (bar, column, pie, donut, funnel, treemap) label the highlighted value while another visual highlights them (`SeriesData::label_value`, `format::shown_value`; a blank highlight gets no label); `pbi-ops` `canvas.tooltip` adds a "Highlighted" line. Closes M9.1.
- **Why:** M9.1 in `docs/DESKTOP-PLAN.md`; GAPS Interactions row.
- **Numbers:** 2 new tests (`visuals_charts`, `pbi-ops` `canvas`); render snapshots unchanged.

### M9.6: slicer `selfFilter`

- **What:** `pbi-render` `query::context` applies a visual's `general.selfFilter` filter
  definition to its own query only (warnings when it cannot be read or applied).
- **Why:** the last open part of M9.6 and the GAPS "Synced slicers" row (🟡 3 → ✅ 4).
- **Numbers:** 1 new query test (`a_self_filter_narrows_only_its_own_visual`).

### M9.2: drill down and up

- **What:** `pbi-render` `query::drill` (drill levels, saved `active` level, drill state in
  `InteractionState.drill`, the drilled visual and its path filters on itself and on visuals
  that drill-filter); `pbi-ops` `canvas.drill` and `CanvasVisualOut.drill`; the app's drill
  header buttons, drill mode and right-click items. The generator makes the Online report's
  membership-tiers axis a Calendar hierarchy (Year, Quarter active, Month) and records six drill
  steps with their categories and card values (`expected.json` `drill`).
- **Why:** M9.2 and the GAPS "Drill-down/up on hierarchies" row (❌ 0 → 🟡 3).
- **Numbers:** 3 unit tests, 1 e2e test, 2 app tests; `check_acme.py` 449 checks pass.

### M9.3: report-page tooltips

- **What:** `pbi-render` `query::tooltip` (tooltip pages, the page of a hovered point through
  `visualTooltip` or the field match, its filter state on top of the drillthrough context);
  `pbi-ops` `canvas.tooltipPage` (stateless query + render); the app's hover card shows the page's
  SVG at its size. The generator records the Seattle Flagship × Camping hover
  (`expected.json` `tooltipPages`). Fix in `query/filter.rs`: a single tuple across tables filters
  per column (TREATAS-like) instead of the common fact table's rows, which also narrowed Date and
  changed Target Attainment (43.6 % instead of 10.0 %).
- **Why:** M9.3 and the GAPS "Report-page tooltips" row (❌ 0 → 🟡 3).
- **Numbers:** 2 unit tests, 1 e2e test; new perf scenario P13 `tooltip-page-render`: p95
  1.55 ms (target 16 ms) on the Windows desktop.

### M9.1: highlights on pies, donuts, treemaps, funnels and combos

- **What:** `pbi-render`'s filter context now highlights (instead of filtering) combo, pie,
  donut, treemap and funnel targets of a selection; the query already computed
  `ValueColumn::highlights` for any categorical shape, so the work is in drawing: pies and
  donuts draw the dimmed slice plus a slice of the same angle with its radius in proportion,
  funnels a centred bar on the same scale, treemaps the tile's bottom part; combos reuse the
  column path. An explicit `HighlightFilter` on a visual that cannot draw highlights still
  filters it, with the warning.
- **Why:** the M9.1 "Next" item and the GAPS Interactions row.
- **Numbers:** one query test reworked (pie highlighted, table filtered with a note), one render
  test for the four chart kinds. Desktop's pie and treemap geometry is undocumented (radius or
  area, which edge): assumption noted in `docs/VISUALS.md`.

### M9.4: a drillthrough page in the Acme example

- **What:** `scripts/examples/gen_acme.py`: Store Detail's `Region = East` page filter is a
  drillthrough filter (`howCreated: Drillthrough`, `pageBinding` of type Drillthrough, Keep all
  filters), with a Back button; Store Performance's Stores table gains a Region column so its rows
  drill through. `expected.json` gets a `drillthrough` entry (from the Seattle Flagship row: West
  stores and returns under the source's 2025 slicer), also in `EXPECTED.md`.
  `drillthrough_on_the_example_report` (`crates/pbi-ops/tests/e2e.rs`) checks the targets and the
  drilled page's texts; render snapshots of both Stores pages and the `inspect` snapshot updated.
- **Why:** M9 acceptance criterion 1 (a drillthrough binding on the Store Detail page); GAPS
  Drillthrough row.
- **Numbers:** visuals 80 → 81; `check_acme.py` 449 passed; 1 new test.

### M9.4: right-click Drill through

- **What:** the app's report canvas opens a context menu on a right-clicked data point: a
  **Drill through** header and one item per page from `canvas.drillthroughTargets` (disabled
  when there is none); choosing one runs `canvas.drillthrough` and follows the page
  (`app/src/lib/drillthrough.ts`, `ReportCanvas.svelte`, `backend.ts`).
- **Why:** M9.4; GAPS Interactions "Drillthrough" row (next step done).
- **Numbers:** 2 new app unit tests (`app/tests/drillthrough.test.ts`); no Rust change.

### M9.4: drillthrough

- **What:** new `pbi_render::query::drillthrough`: `drillthrough_page` (page filters created by
  drillthrough or bound by `pageBinding.parameters[].boundFilter`; tooltip pages excluded; "Keep
  all filters" from `acceptsFilterContext`), `drillthrough_targets` (pages whose drillthrough
  fields a point all has) and `drill_through` (the target's state: the drilled values as
  `InteractionState::drillthrough`, applied by `context` as an exact page-level tuple filter; the
  saved drill value neutralised; the source's page filters, slicers and cross-filter carried as
  `Condition`s, Top N listed as not kept). `pbi-ops` adds `canvas.drillthroughTargets`,
  `canvas.drillthrough` (from a hit or the page's selection), drillthrough buttons in
  `canvas.click`, a Drillthrough card in `selections`; the app follows the `drillthrough` action.
- **Why:** M9.4; GAPS Interactions "Drillthrough" row (❌ 0 → 🟡 3, area 2.1 → 2.2).
- **Numbers:** 4 new tests (3 in `pbi_render::query::drillthrough`, 1 end to end in
  `crates/pbi-ops/tests/canvas.rs`); 2 new commands; render snapshots unchanged. Desktop's rule
  for pages with several drillthrough fields is undocumented: a point must have all of them.

### M9.6: synced slicers

- **What:** `pbi_render::query::sync_group` reads `syncGroup` (PBIR) and
  `singleVisual.syncGroup` (PBIX layouts); `synced_slicers` lists the other slicers of the
  group over the same fields on every page (`filterChanges: false` opts out). `pbi-ops` canvas
  copies the selection after a slicer click, `canvas.setSlicer`, `canvas.clearSelections` and
  Clear all slicers to those pages' interaction state, so hidden synced slicers filter their page.
- **Why:** M9.6; GAPS Interactions "Synced slicers" row (❌ 0 → 🟡 3, area 1.9 → 2.1).
- **Numbers:** 2 new tests (group, legacy key, fields and `filterChanges`; click, set, clear and
  Clear all across two pages); render snapshots unchanged.

### M9.1: highlight interactions on bar and column charts

- **What:** `context::visual_filters` no longer filters a bar or column chart (clustered,
  stacked, 100%) by points selected in another visual when the interaction is the default or
  `HighlightFilter` and the report does not set `defaultFilterActionIsDataFilter`: it keeps the
  visual's context and adds `VisualFilters::highlight` (that context plus the selection, after
  Top N). `exec::chart` reruns its category (or category × series) query under it, without the
  measure filter, and fills `ValueColumn::highlights` aligned by keys (BLANK where nothing is
  highlighted). `SeriesData::highlights` and `bar::Segment::highlight` carry them to the
  renderer, which draws the full bar dimmed (`DIMMED_OPACITY`) and the highlighted part solid
  (stacked parts from their segment's base, clamped to it). Pies, donuts, treemaps, funnels and
  combos still filter, now with a warning also for the default interaction.
- **Why:** M9.1; GAPS Interactions "Highlight interactions" row (❌ 1 → 🟡 3, area 1.8 → 1.9).
- **Numbers:** 2 new tests (DataView highlights incl. `DataFilter` and the report setting;
  dimmed and highlighted bars, stacked clamping); render snapshots and Acme expected values
  unchanged (no selection).

## 2026-11-11

### M9.5: bookmarks set filter cards

- **What:** `InteractionState::filters` (`FilterOverrides`: report, page and per-visual filter
  name → condition, kept only where it differs from the saved card; `set_filter`,
  `FilterLevel`); `context::visual_filters` plans each card with its override, so every query
  path follows it. `apply_bookmark`'s data part reads the `FiltersState` of
  `explorationState.filters`, `sections.<page>.filters` and `visualContainers.<visual>.filters`:
  `byName` containers match cards by name, `byExpr` ones by name or field, and their `filter`
  (none: not filtering) replaces the card's condition. "All visuals" starts from the saved
  cards; "Selected visuals" resets and sets only its targets' visual cards. Changed Top N
  filters, `byType`/`byTransientState` and unmatched containers are listed as not applied.
  `pbi-ops` renames the overridden conditions with the model.
- **Why:** M9.5 data part; GAPS Bookmarks rows (next steps drill state, spotlight,
  cross-highlights).
- **Numbers:** 1 new query test (report clear, visual set, page by field, target reset, notes);
  the Acme bookmark tests are unchanged (no filter state).

### M9.5: bookmarks sort visuals

- **What:** `InteractionState::sort` (visual → sort order replacing its `sortDefinition`, kept
  only where it differs; `set_sort`); `QueryEnv::query_visual` queries with it, so every query
  path (page data, single visual, exports) follows it and the DataView metadata carries the new
  sort indicators. `apply_bookmark`'s display part reads `singleVisual.orderBy` (semantic-query
  sort clauses, direction 1 ascending, 2 descending; `semantic::sort_clauses`): a readable order
  is set, a missing one resets the saved order, an unreadable one is listed as not applied.
  `pbi-ops` renames the sort fields with the model like slicer selections.
- **Why:** M9.5 display parts; GAPS Bookmarks row (next step now the filter parts).
- **Numbers:** 1 new query test (set, saved-order and reset bookmarks, unreadable clause).

### M9.5: bookmarks show and hide visuals

- **What:** `InteractionState::visibility` (visual or group → hidden, only where it differs
  from the saved `isHidden`; `set_hidden`, `page_with_visibility`); `query_page_data` and the
  page render use the page with it applied, so hidden visuals are neither queried nor drawn and
  a hidden group hides its children. `pbi_render::query::apply_bookmark` now applies the data
  and display parts independently: the display part sets visibility from each captured
  visual's `singleVisual.display.mode` and each group's `visualContainerGroups.*.isHidden`
  (nested `children` too; shapes from Microsoft's MIT bookmark schema 2.1.0), from the saved
  state for "All visuals" and from the current state for "Selected visuals"; with Display
  unchecked the current visibility stays. Other display modes (spotlight, maximize, elevation)
  are listed as not applied.
- **Why:** M9.5 "apply data, display and current-page parts"; GAPS Bookmarks rows (next steps
  now filter and sort).
- **Numbers:** 1 new render test (all, target-only and Display-off bookmarks; query and scene
  checks); the Acme bookmark tests are unchanged.

### M9.5: page and bookmark navigators as lists

- **What:** `pbi-render/src/visuals/navigator.rs`: `Navigation` (pages with hidden/tooltip
  flags, bookmarks with their group, the current page, the bookmark applied last) is built per
  page render and passed to visuals in `VisualCtx::nav` (and the cache key of navigators);
  `items` lists the buttons per `pages.*` / `bookmarks.*`, `render` lays them out
  (`layout.orientation`, `rowCount`/`columnCount`, `cellPadding`) with the button shape and the
  `"$id": "selected"` colours, and `item_action` resolves a click (deselection bookmark
  included). New hit kind `NavItem` (`<visual>|navItem|<i>`); `pbi-ops` `canvas.click` handles
  it and `CanvasStore` remembers each report's applied bookmark (`PageRenderOptions::
  active_bookmark`). Property names come from Microsoft's MIT report-theme JSON schema; the
  orientation codes (2 horizontal, 1 vertical, 0 grid) are from it, the default selected style
  is an assumption.
- **Why:** M9.5 "navigators drawn as lists"; GAPS Visuals row 🟡 2 → ✅ 3 (§5 15/6/8 → 16/5/8).
- **Numbers:** 2 new render tests, 1 e2e test; the Acme Executive Summary snapshot now lists
  the three Overview pages instead of "Page navigator" (reviewed, intended).

### M9.5: the Bookmarks pane and slideshow

- **What:** `app/src/components/panes/BookmarksPane.svelte` (View → Bookmarks, now enabled):
  bookmarks in pane order, consecutive members of a group as a collapsible section, the one
  applied last marked `aria-current`; a click calls `canvas.applyBookmark` (backend
  `applyBookmark`) and follows it to the bookmark's page. **View** starts the slideshow: a
  `role="group"` bar above the page tabs (Previous, name, "n of N", Next, Exit / Esc) that keeps
  the focus inside and returns it to View. `scripts/app-checks/bookmarks.mjs` drives it on the
  Acme Stores report after a refresh.
- **Why:** M9.5 and the GAPS Interactions row "Bookmarks" (2 → 3; §6 average 1.7 → 1.8).
- **Numbers:** `bookmarks.mjs` 28 checks pass (both bookmarks' 10 card values via the button,
  the pane and the slideshow; A1–A5, IBM checker with no violation on the pane and the bar).

### M9.5: bookmarks, headless part

- **What:** `pbi-model` gains `Bookmark` and `Report::bookmarks` (groups as children);
  `pbi-pbir` reads PBIR `bookmarks/bookmarks.json` and `*.bookmark.json` (files the list
  omits too; missing or broken files are warnings) and PBIR-Legacy/PBIX `config.bookmarks`.
  `pbi_render::query::apply_bookmark` turns a bookmark into per-page interaction state: the
  active section, slicer selections from the visuals' `objects` diff (remove, then merge),
  the cross-filter cleared or kept for "selected visuals only", `suppressData` and
  `suppressDisplay`; everything else is listed as not applied. `pbi-ops` adds
  `report.bookmarks` and `canvas.applyBookmark`; `canvas.click` on a bookmark button applies
  it and returns a `bookmark` action, which the app follows to the bookmark's page. The Acme
  generator records both Stores bookmarks' card values (`expected.json` `bookmarks`).
- **Why:** M9.5 and the GAPS Interactions row "Bookmarks" (0 → 2); PBIR bookmarks (1 → 3).
- **Numbers:** 2 new registry commands (12 `canvas.*`); 10 card values checked across the two
  bookmarks; new tests in `pbi-pbir` (3), `pbi-render` (2), `pbi-ops` (1).

### M8: A6 screen-reader steps; Open saved in Document recovery

- **What:** `scripts/app-checks/screen-reader.mjs` walks the M8 journeys after M6 and M7 (S33 to
  S44): an external TMDL edit is announced, Tab reaches the bar's Compare, the dialog says its
  name, the changed measure's TMDL is reachable, Esc returns to Compare, Reload says so; then an
  unsaved edit outlives a killed app and Document recovery's Restore says what it restored.
  Writing them showed the bar's `role="status"` is not announced when it appears with its text,
  so the app also says the change in the status bar's live region. The first run showed
  VoiceOver and Orca dropping "Reloaded" and "Restored" when the focus moved right after: the
  app now moves the focus first (to the ribbon tab, not the page) and says the outcome 0.5 s
  later. Document recovery gets
  **Open saved** per file: the file as last saved, its edits kept for the next start.
- **Why:** M8 acceptance 4 (A1–A6 for the recovery prompt, the bar and Compare) and the "open
  saved" choice of M8.1.
- **Numbers:** `external-changes.mjs` 49 → 52 checks, `recovery.mjs` 16 → 31 (with A1–A5 and the IBM checker for Document recovery, which found the Open saved name missing its visible label), all pass on
  Windows; the screen-reader run is in PR #80.

### M8.3: report objects in the diff as their PBIR files

- **What:** `pbi_core::diff_projects` diffs two opened documents like `diff_documents`, then
  replaces each report, page and visual snippet with its PBIR file (`report.json`, `page.json`,
  `visual.json`) from `pbi_pbir::write_pbir`, in the source's own formatting, when every side the
  object is on has one (legacy layouts keep the JSON of the properties). `Session::read_opened`
  reads a file with its report sources; `doc.diff` compares `edited_opened()` (unsaved edits
  written as files) with disk, a path or another open document, and falls back to the plain diff
  when a side's report edits cannot be written yet.
- **Why:** the last headless gap of M8.3 ("report snippets in the PBIR file's form").
- **Numbers:** `crates/pbi-core/tests/diff.rs` (a renamed page shows its edited `page.json`; a
  removed 219-line `visual.json` is cut after 200 lines) and `crates/pbi-ops/tests/save.rs` (an
  unsaved visual move shows `visual.json` on disk and as saved); `ops.gen.ts` regenerated.

### M8.2: external changes pushed to serve and MCP clients

- **What:** `pbi-ops` gets a `watch` module: every `external_poll` (default 1.5 s, new in
  `RpcOptions` and `McpOptions`) each open document's project is scanned as `doc.externalChanges`
  does, and a change of its set of changed files is pushed: `doc/externalChanged {docId,
  changes}` in `serve`, a `notice` log message (`data.event: "doc/externalChanged"`) in `mcp`,
  resent later when the client's log level drops it. Each scan enters the per-document queue of
  mutating requests (now an `Arc<DocQueue>` shared by the watcher), at most one pending per
  document, so a save, reload or refresh of the server is never scanned halfway and its own
  writes are not reported. At end of input the watcher stops before the writer closes.
- **Why:** the last headless part of M8.2; clients no longer have to poll `doc.externalChanges`.
- **Numbers:** two new tests (`rpc.rs`: pushed once per set, empty after `doc.reload`; `mcp.rs`:
  held back below `notice`, sent after `logging/setLevel`), each under a second; `pbi-ops` and
  `dashcraft-cli` suites pass; `docs/COMMANDS.md` regenerated.

### M8.3: File → Compare with another file or folder

- **What:** a File → Compare page (`Backstage.svelte`) compares the document, unsaved edits
  included, with its files on disk, a Power BI file or a PBIP / TMDL folder picked in the native
  dialog (`backend.diffWithPath`: `doc.diff` with `againstPath`). `CompareDialog.svelte` is now
  generic: the other side is labelled with its name (its folder too when it has the document's
  file name), and the changed-files list, Reload and Keep mine show only for external changes on
  disk. `scripts/app-checks/pick.ps1` answers a native open dialog (UI Automation finds it; the
  path and the click go as Win32 messages, since the classic edit box and button expose no
  patterns and the Tauri invoke bridge cannot be stubbed from the page).
- **Why:** the last app part of M8.3 ("compare two versions of a project").
- **Numbers:** `external-changes.mjs` 34 → 49 checks on Windows, all pass, the IBM checker clean on
  the bar, Compare and File → Compare; `npm run check` 0 errors, 51 tests. M8.3 stays open for
  report snippets in PBIR form and the A6 screen-reader steps.

### M8.3: TMDL and JSON snippets in doc.diff and Compare

- **What:** `pbi_core::diff_documents` gives each object a `Snippet` (before and after text):
  model objects as TMDL, written by `pbi_tmdl::write_model` from each side's model and cut out
  of the CST (descriptions kept, de-indented; a changed table without its columns, measures,
  partitions, hierarchies and calculation items), report objects as their JSON properties; at
  most 200 lines per side. `doc.diff` returns it as `snippet` (`ops.gen.ts` regenerated). The
  app's Compare shows it with a line diff (`app/src/lib/lineDiff.ts`, a read-only text box with
  `-`/`+` lines).
- **Why:** M8.3 scope ("with TMDL and PBIR snippets"). The JSON is DashCraft's view of the
  report object, not the PBIR file's text: in-memory report objects have no PBIR text until saved.
- **Numbers:** `crates/pbi-core/tests/diff.rs` asserts the snippets of the six scripted Acme
  changes; a 150-column table is cut at 200 lines; `npm run check` 48 → 51 tests;
  `external-changes.mjs` 32 → 34 checks, all passing (IBM checker and contrast included).
- **Open:** comparing two documents or folders from the app.

### M8.2 and M8.3 app: external-changes bar, Compare

- **What:** `App.svelte` polls `doc.externalChanges` every 1.5 s while the window is visible
  (not for documents that do not track their files; checks that straddle a save are dropped)
  and shows a notification bar with Reload (`doc.reload`, asking before it discards unsaved
  edits), Keep mine (hidden until another set of files changes; Save keeps asking) and Compare
  (`CompareDialog.svelte` over `doc.diff` against disk). When the bar closes under the focus,
  focus goes to the ribbon tab before it. New `backend.ts` wrappers `externalChanges`,
  `reloadDocument`, `diffWithDisk`; new `scripts/app-checks/external-changes.mjs`.
- **Why:** M8.2 and M8.3 (ROADMAP "Next"); the commands existed headless only.
- **Numbers:** `external-changes.mjs` 32 of 32 on Windows (bar about 1 s after an external TMDL
  edit, acceptance limit 2 s; IBM checker WCAG 2.2: no violation on the bar or Compare; lowest
  text contrast ≥ 4.5:1); `recovery.mjs` 16 of 16 and `editing-smoke.mjs` 23 of 23 unchanged.
- **Open:** the A6 screen-reader steps for the bar; TMDL/PBIR snippets in Compare and comparing
  two projects; push notifications of external changes for `serve` and MCP clients.

### M8.1 app: Auto recovery, Document recovery

- **What:** `app/src-tauri/src/auto_recovery.rs` turns recovery on at startup (journals in
  `RecoveryStore::default_location()`, the choice in the config folder's `auto-recovery.json`, on
  by default as in Desktop) and the `auto_recovery` / `set_auto_recovery` app commands. The UI
  lists the journals after startup (`RecoveryDialog.svelte`: Restore, Discard after a question,
  Decide later) and has an Options → Auto recovery page. `build.rs` embeds the Common Controls v6
  manifest through linker arguments instead of tauri-build, so the app's test binary runs on
  Windows (it died at load with `STATUS_ENTRYPOINT_NOT_FOUND`, tauri-apps/tauri#13419); the
  shipped binary's manifest is unchanged. The app checks use a fresh `DASHCRAFT_DATA_DIR`.
- **Why:** M8.1 (ROADMAP "Next"); the headless part had no host turning it on.
- **Numbers:** `cargo test -p dashcraft-app` 31 → 32, now passing on Windows too;
  `scripts/app-checks/recovery.mjs` 16 of 16 (edit, crash, restore with undo, crash, discard);
  `editing-smoke.mjs` 23 of 23.
- **Open:** a per-file Auto recovery switch (Current file) and an "open saved" choice beyond
  Discard; M8.2's notification bar and M8.3's Compare view.

### M8.1 headless: recovery journals, doc.recovery.*

- **What:** `pbi_ops::recovery` (`RecoveryStore`: versioned JSON-lines journals in the per-user
  data folder, created `0600`, a cut-short last line tolerated, foreign or newer formats refused).
  `Registry::execute` journals each mutating command that changed the revision, under the
  document's lock, and deletes the journal on `doc.save`, `doc.saveAs`, `doc.reload` and
  `doc.close`; journal errors only log. A journal starts only from a saved document and tracks its
  undo/redo depth: an undo past its start, or edits made while recovery was off, stop journaling
  until the next save, so every journal replays from disk. `doc.recovery.list`, `doc.recovery.restore` (reopen with
  the header's `doc.open` parameters and replay through the registry; replay relies on the
  per-document deterministic object ids) and `doc.recovery.discard`. Off unless the host calls
  `Workspace::set_recovery` (ADR-0013 §5). The journal holds commands, not the undo stack; the
  replay makes the restored edits undoable again.
- **Why:** M8.1, after M8.2 and M8.3 (ROADMAP "Next").
- **Numbers:** 3 unit tests, `crates/pbi-ops/tests/recovery.rs` (4 tests: seven edits survive a
  dropped workspace and replay to the same measures, a failed replay keeps the journal, untracked
  edits and undos past the start drop it, off by default); catalog +3 commands.
- **Open:** the app's opt-in, startup prompt and Options page (done above).

### M8.3 headless: semantic diff, doc.diff

- **What:** `pbi-core::diff` (`diff_documents`): matches model and report objects by name
  (case-insensitive; relationships by name, pages and visuals by their PBIR name) and compares
  their serialized properties without ids, origins or child collections, so formatting never
  counts. `doc.diff` (pbi-ops) runs it between the current revision and the files on disk
  (`Session::read_path`), another open document or a path.
- **Why:** M8.3, the next step of M8 (ROADMAP "Next"); the Compare view and Keep mine/Compare of
  M8.2 build on it.
- **Numbers:** 4 unit tests, `crates/pbi-core/tests/diff.rs` (an Acme copy with six scripted
  changes and one reformatted visual: exactly six objects), 1 test in `crates/pbi-ops/tests/save.rs`;
  catalog +1 command.
- **Open:** TMDL/PBIR text snippets per change and the app's Compare view.

### M8.2 headless: doc.status, doc.externalChanges, doc.reload

- **What:** three `pbi-ops` workspace commands over new `pbi-session` methods.
  `Session::external_changes` rescans the PBIP fingerprint against the open/saved baseline;
  `Session::reload` rereads the document in place (same resolver, clock, reader options) and
  publishes it only after the read succeeds. `History::reset` (pbi-model) starts a clean history at
  the next revision, so a reload never rewinds it (ADR-0012). `DocEntry::reload` also forgets the
  loaded data and the canvas state; `doc/changed` gains `reloaded`. `doc.reload` is not
  agent-safe (ADR-0012 §6) and refuses unsaved edits without `discardChanges` (ADR-0013 §3).
- **Why:** M8.2, the first step of M8 (ROADMAP "Next"); `doc.status`/`doc.reload` moved there from M6.
- **Numbers:** 2 new tests in `crates/pbi-ops/tests/save.rs` and 1 in pbi-model; catalog +3
  commands.
- **Open:** the file watcher with notifications, the app's notification bar, the Compare view
  (M8.3) and recovery (M8.1).

### M evaluator: free values that contain their own slot

- **What:** `pbi-m` registers every thunk (as a `Weak`, pruned like frames) and
  `Interp::release` releases them: a released thunk drops its memoized value and reads as
  "released". Values that contain their own lazy slot (`let r = [a = @r] in r`, `{@r}`, a shared
  query that refers to itself in a record or list, or returns `#shared`) formed a thunk → value →
  thunk `Arc` cycle that clearing frames never broke. A `cfg(test)` count of live thunks and frames
  backs a new test over these shapes (`leak_tests` in `crates/pbi-m/src/eval/mod.rs`); two
  `regression-*` seeds under `fuzz/seeds/m_eval/`.
- **Why:** the nightly Fuzz job failed on 2026-11-10 and 11-11 with `m_eval` leaks (a shared
  query `#shared`); a red `main` comes first (AGENTS.md §8).
- **Numbers:** the test finds 7 leaks across 9 cases without the fix and 0 with it; `pbi-m` and
  `pbi-session` tests pass. P05 357 ms with the fix against 359 ms without it, and P11 184 ms, on
  the same Windows machine (AMD, 12 cores).
- **Open:** P05 is over its 250 ms target on that machine both with and without the fix. The
  only committed baseline is a macOS M4 Pro at 149 ms, so this is the hardware, not a
  regression; a Windows baseline would make that visible.

### M6 acceptance 6: the PBIT half

- **What:** `save_as_template_keeps_the_expected_values` in `crates/pbi-ops/tests/e2e.rs`: Acme
  with `Orders[Line Amount]` renamed, written as a PBIT (`convert.pbit`, the Stores report),
  opened in a fresh workspace, refreshed from its CSVs through the blob map; every row count and
  measure of `expected.json` and the Stores page's Total Sales card match. DESKTOP-PLAN: M6's
  command list drops `doc.status` and `doc.reload`, which were never built and belong to M8.2
  (external changes, Reload), and M8's list gains them.
- **Why:** a check of every M6 item after A6 found that only the PBIP half of acceptance 6 had a
  test, and that the plan still listed the two commands under M6.
- **Numbers:** the new test passed against the code already on `main`, so it adds coverage
  without a fix. Both criterion 6 tests pass in 1.6 s.
- **Open:** P09 is 53 ms on the CI runner's quick run, against a 50 ms target. It is within
  target on a Windows desktop (acceptance 12).

### A6: screen readers in CI

- **What:** `.github/workflows/screen-reader.yml` builds `dashcraft-app` on hosted runners and
  runs `scripts/app-checks/screen-reader.mjs` through Guidepup with NVDA (Windows), VoiceOver
  (macOS) and Orca (Linux, Xvfb). The script walks the M6 editing journey and
  the M7 formula bar journey (S6 and S12–S22), records what the reader says at each step, and uploads the
  spoken log, a report written after every step, and screenshots. NVDA gates; VoiceOver and Orca
  are informational ([ADR-0030](adr/0030-screen-readers-in-ci.md), which supersedes ADR-0015
  decision 3). The app fixes it found: the File backstage traps focus (`use:modal`), Option+Q
  reaches the formula bar on macOS, the Ctrl+K Ctrl+I chord survives a released Ctrl and is
  announced, and Esc clears a cancelled draft's problems (`DaxEditor.svelte`).
- **Why:** A6 was the last open criterion of M6 and M7; it needed a person on each OS until
  Guidepup could drive the readers on CI runners. Narrator stays by hand before the 1.0 audit
  (M31.8): its evidence in CI is the UI Automation tree the A1–A5 checks already cover.
- **Numbers:** NVDA passes all 27 required steps of 32 (about 4.5 minutes); VoiceOver 24 to 26 of 32
  in about 13 minutes; Orca 20 of 32 (runs 4 and 5 on PR #66). `formula-keys.mjs` 44 checks (one new, the Esc case), `editing-a11y.mjs` 21.
  Commit `633faa8` (PR #66, squashed).
- **Open:** VoiceOver doesn't read the active suggestion (S14, `aria-activedescendant` on a
  text area), and only sometimes reads the suggestion count (S13) or announces a description's
  apply (S25, likely the `readonly` toggle while saving). No VoiceOver command reads the window title
  (S1). Orca under Xvfb doesn't voice polite live regions. Narrator still needs a person
  before M31.8.

## 2026-11-07

### TMDL writer: case variants of `calculationGroup`

- **What:** `pbi-tmdl`'s writer (`Writer::table`) writes every spelling of `calculationGroup`
  left in a table's untyped properties (the reader takes the first unnamed one as the
  calculation group and keeps the others) after the typed group. It matched only the exact
  spelling, so `calculationgroup` was written among the scalar properties, before the group, and
  became the group on reading back. Regression test `fuzz_findings_round_trip` in
  `crates/pbi-tmdl/tests/robustness.rs` (both writers, the fuzz target's invariants) and the seed
  `fuzz/seeds/tmdl/regression-calc-group-keyword-case.tmdl`.
- **Why:** M7 acceptance 4: a manual run of the `Fuzz` workflow on `main` (`f7afc32`, 60 s per
  target) to cover the language-service targets added in M7. `dax_service`, `m_service` and
  `tmdl_service` had no findings; the `tmdl` round-trip target found this one (a 353-byte input,
  minimized by hand to 6 lines).
- **Numbers:** the test fails without the fix and passes with it; `pbi-tmdl`, `pbi-core` and
  `pbi-ops` tests pass unchanged (canonical output changes only for tables with such a property).
- **Open:** A6 for M7.

### M7.6 `dashcraft lsp`

- **What:** a Language Server Protocol 3.17 server, `dashcraft lsp [--stdio] [--model PATH]`
  (`crates/dashcraft-cli/src/cmd/lsp.rs`, `src/lsp/`): `transport.rs` (`Content-Length`
  framing, 64 MiB cap), `text.rs` (UTF-16 positions, incremental changes, language by id or
  extension, `file:` URIs), `files.rs` (a TMDL file's `definition` folder, read from disk with a
  size and mtime cache, capped at 10,000 files and 256 MiB), `mod.rs` (lifecycle, document sync,
  the model from `--model` or `initializationOptions`, reopened when a file under it is saved;
  diagnostics pushed once the incoming queue is empty; `$/cancelRequest` even before the request
  arrives) and `features.rs` (completion, hover, signature help, definition, references,
  highlights, formatting, quick fixes, semantic tokens). Every answer comes from a registry
  command (`dax.*`, `m.*`, `tmdl.*`, `doc.open`) run through `Registry::execute`, so no new
  command and no new crate edge. "Did you mean" suggestions become quick fixes: DAX's are mapped
  onto the flagged range (a bracketed column or measure, a quoted or plain table); M's and TMDL's
  carry their replacement. TMDL formatting keeps Desktop's tabs unless the file already uses
  spaces. Setup for Neovim, Helix and VS Code in `docs/CLI.md`.
- **Why:** M7.6 (DESKTOP-PLAN), the last M7 step: the language services of M7.1–M7.4 in
  external editors. M7 is complete apart from A6.
- **Desktop check:** the server adds no language logic; its diagnostics, completion and
  formatting are the commands checked against Power BI Desktop (DAX arity, M library and
  messages, the 2,507 DAX queries) and Microsoft's TMDL reader and writer in M7.1–M7.4. A manual
  `Fuzz` run on `main` covers the `dax_service`, `m_service` and `tmdl_service` targets
  (acceptance 4).
- **Numbers:** 7 protocol tests with a scripted client (`tests/lsp.rs`: lifecycle and errors
  `-32002`, `-32600`, `-32601`, `-32700`, `-32800`; DAX, M and TMDL features with exact ranges;
  a TMDL folder on disk with a cross-file definition and diagnostics; names from a model opened by
  `initializationOptions` and again on save; Acme from `--model`; exit codes), 13 unit tests;
  dashcraft-cli lib tests 7 → 20. About 2,450 lines of Rust (including 706 of tests). The 7
  protocol tests take 0.1 s in a debug build.
- **Open:** A6 for M7 (a person); DAX-only navigation and tokens (M has no references or tokens
  service yet); no VS Code extension is shipped.
- **Commit:** `3f872e3` (PR #64).

### M7.5b Formula editor keys and accessibility

- **What:** the formula bar's DAX editor gets the keys of Microsoft's table for Power BI Desktop's
  formula editor that one caret can do: Tab and Shift+Tab, Ctrl+] and Ctrl+[ indent and outdent;
  Ctrl+M makes Tab move focus (shared by every formula editor in the window, in the editor's
  accessible description and announced); Shift+Enter breaks the line keeping its indentation and
  Ctrl+Shift+Enter inserts one above; Alt+↑ ↓ move, Shift+Alt+↑ ↓ copy and Ctrl+Shift+K
  delete the lines; Ctrl+L selects the line (again: the next); Ctrl+X and Ctrl+C without a
  selection take the line (the line is selected on keydown so the browser's own cut and copy run,
  and the clipboard handler writes the line); Ctrl+Shift+\\ jumps to the matching bracket
  (strings and comments skipped); Shift+Alt+→ ← expand and shrink the selection (word,
  bracket contents, brackets, line, all); Ctrl+↑ ↓ and Alt+PgUp PgDn scroll. Pure helpers in
  `app/src/lib/daxEditor.ts`, each edit applied with `insertText` so the editor's undo keeps it.
  `scripts/app-checks/formula-keys.mjs` runs the keys and A1–A5 with the suggestion list,
  parameter info, a description and a squiggle open; the checker helpers moved from
  `editing-a11y.mjs` to a shared `a11y.mjs`. Results in `docs/accessibility/m7-formula-bar.md`.
- **Why:** M7.5 (DESKTOP-PLAN), its acceptance criterion 5 (A1–A6 for the formula bar with
  completion lists and squiggles); keys from Microsoft's *Formula editor in Power BI Desktop*.
- **Numbers:** app node tests 35 → 45 (`daxEditor.test.ts` 15 → 25); `formula-keys.mjs` 43
  of 43, `formula-intellisense.mjs` 20 of 20, `editing-a11y.mjs` 17 of 17 and `editing-smoke.mjs`
  23 of 23 on Windows / WebView2. Contrast: suggestions at least 5.4:1, the selected
  suggestion's outline 5.39:1, squiggles 5.86:1 (error) and 5.73:1 (warning), parameter info
  6.19:1, descriptions 6.07:1; focus ring 2 px at 5.21:1. Main chunk 445 kB → 453 kB. Found by the tests: moving the last
  lines down left the selection past the end of the text.
- **Commit:** `f7afc32` (PR #63).
- **Open:** A6 (screen-reader runs) needs a person; extra cursors, column selection, Ctrl+G and
  Ctrl+U are not supported; M7.6 (`dashcraft lsp`).

### M7.5a Formula bar IntelliSense

- **What:** a reusable DAX editor, `app/src/components/DaxEditor.svelte`, now in the formula bar
  (`FormulaBar.svelte`) for measures, calculated columns and calculated tables. A transparent
  textarea over a coloured overlay keeps native editing, selection, IME and undo; the overlay
  draws `dax.tokens` colours and `dax.diagnostics` squiggles, realigned while typing until the
  next answer (150 ms debounce, late answers dropped). A suggestion list from `dax.complete`
  opens on a name, `[` or `'` and on Ctrl+Space (↑ ↓ PgUp PgDn, Enter or Tab insert without
  doubling a function's `(`, Esc closes; a listbox with `aria-activedescendant`, a side panel with
  the item's description and a polite status); parameter info from `dax.signatureHelp` after `(`
  and `,` and on Ctrl+Shift+Space (active parameter bold); descriptions from `dax.hover` and the
  problems under the pointer or on Ctrl+K Ctrl+I; Shift+Alt+F formats the expression after
  `Name =` with `dax.format`. The editor's accessible description carries the problem at the
  caret, else the first error. Pure helpers in `app/src/lib/daxEditor.ts` (overlay segments, range
  shifting, caret geometry, completion edits, keys); `backend.daxService` sends the requests for
  the open document. The bundle's dependencies go to a `vendor` chunk (Vite's 500 kB warning).
  `editing-a11y.mjs` now measures the contrast of the coloured overlay, since the textarea's
  own text is transparent.
- **Why:** M7.5 (DESKTOP-PLAN), the editor the M7.1 and M7.2 commands were built for; the keys
  follow Microsoft's documentation of Power BI Desktop's formula editor. The calculation item,
  format string and RLS editors (M10, M11) reuse the component.
- **Numbers:** app node tests 19 → 35 (`daxEditor.test.ts` 15, one in `editing.test.ts`; token
  colours at least 4.5:1 on the editor background); `formula-intellisense.mjs` 20 of 20 checks,
  `editing-smoke.mjs` 23 of 23 and `editing-a11y.mjs` 17 of 17 (lowest text contrast 5.98:1) on
  Windows / WebView2. Main chunk 486.65 kB → 445 kB plus a 64 kB vendor chunk. Found live: the
  input handler ran before Svelte's `bind:value` updated, so requests used the previous text; the
  editor now reads the textarea itself.
- **Commit:** `3d4ff95` (PR #62).
- **Open:** M7.5b (Desktop's line-editing keys, Ctrl+M, A1–A6 for the completion list and
  squiggles), M7.6 (`dashcraft lsp`).

### M7.4c TMDL formatter

- **What:** `pbi_tmdl::service::format` (`service/format.rs`) with `FormatOptions` (tabs or
  1–16 spaces, kept or chosen line ending) and `FormatError::{Syntax, Unstable}`; the service
  re-exports `IndentStyle` and `LineEnding`. It re-emits the CST: each structural line indented
  by its depth and spaced as the writer spaces it, indented expression blocks two levels below
  their line (one for a shallow nameless property, as Desktop writes KPI expressions) with the
  common prefix replaced and relative indentation and inner trailing white space kept, fenced
  blocks moved with their closing fence, comments and `///` lines at the node's level. Blank
  lines: one before named objects and the first `ref` line, none before `keyword: value`
  properties, flags and same-type `ref` lines; kept as written before nameless objects, `ref`
  runs of another type and perspective members, where Desktop and TOM disagree or vary. The
  output is parsed again and its shape (keywords, names, operators, values, expressions,
  descriptions, comments, children) must equal the input's, else `Unstable`. New command
  `tmdl.format` (`indentWidth`, `lineEnding`; `ok: false` with the TMDL110 diagnostic on a
  syntax error). The `tmdl_service` fuzz target and the mutation test also format (idempotent;
  the mutation test also requires the same model).
- **Why:** M7.4 (DESKTOP-PLAN): "formatting that matches the writer"; the TMDL view and external
  editors need a formatter that leaves Desktop's files alone.
- **Numbers:** 88 → 89 registry commands. Ground truth: all 58 files saved by Desktop and the
  TOM library (Acme, `tmdl-probe`, dax-lab, GT-4 s24 before and after, CRLF kept) and all 53
  files `write_model` writes for those models format to themselves; each of the 58 with its
  layout damaged (every structural line respaced with trailing white space, blank lines doubled
  or removed, deep blocks indented two more levels, LF for CRLF) formats back to the saved
  bytes, and each goes to four spaces (stable) and back to the original. The first run found
  the two places where TOM and Desktop differ (blank lines between `ref` types, before
  perspective members). Mutation test (3,000 cases): 1,733 of 1,735 parsing files formatted, the
  2 others declined (a header value continued by a block as the first indented line, which
  space indentation cannot express); 20,000 release cases (seed 11): 11,666 of 11,686 formatted,
  20 declined, no other failure. Tests: `format.rs` 7 unit
  tests, `groundtruth.rs` 9 (3 new), `tmdl_language.rs` 10 (3 new).
- **Commit:** `d414523` (PR #61).
- **Open:** M7.5 (formula bar IntelliSense), M7.6 (`dashcraft lsp`).

### M7.4b TMDL completion and hover

- **What:** `pbi_tmdl::service::{complete, hover}` (`service/complete.rs`) over a tolerant
  outline of the text (`service/outline.rs`: structural lines, parents and expression blocks of
  half-typed TMDL, and what the cursor is on: a keyword, a value, a name, a `ref` object type).
  The other files of the folder are passed as `FileText`s: their tables (with columns,
  measures, hierarchies and whether a partition is calculated), other objects and `database`
  compatibility level are indexed as the diagnostics index them. Completion: the keywords of
  the line's context from the catalog, at the compatibility level, without properties already
  set by a sibling, properties after a child object, objects before a property, or a second
  `model`/`database`, plus `ref` and the opaque `translations`; values of `bool` and enum
  properties; references (`sortByColumn`, `fromColumn`, `defaultHierarchy`, `queryGroup`,
  `tablePermission`, `perspectiveColumn`, `ref table`, …) resolved as `check_reference`
  resolves them; ranked exact, prefix, word start, contains. Hover: keyword forms, value type
  and level against the database's; enum and boolean values; a referenced object's `///`
  description, declaration line and file. New commands `tmdl.complete` and `tmdl.hover`
  (`path` + `files` for the folder, positions in UTF-8, UTF-16 or line/column). The fuzz
  target `tmdl_service` and the robustness mutation test also complete and hover at several
  cursors.
- **Why:** M7.4 (DESKTOP-PLAN): the TMDL view and external editors need completion of
  properties and object references.
- **Numbers:** 86 → 88 registry commands. Recall over the Acme, `tmdl-probe`, dax-lab and GT-4
  models (written by Desktop and TOM): 1,936 of 1,936 keywords, 497 of 497 values and 48 of 48
  references offered at their end and hovered; precision: 841 completions written into the
  first and last child position of each kind of object in Acme and dax-lab, in every offered
  form, give no keyword error from the diagnostics; both tests take about 6 s (debug). Found and
  fixed on the way: `ref culture` (TOM's spelling) was not offered, a second `model` or
  `database` was, and booleans had no hover. Tests: `complete.rs` 8 unit tests, `outline.rs` 3,
  `groundtruth.rs` 6 (2 new), `tmdl_language.rs` 7 (3 new); a 20,000-case mutation run found no
  completion or hover outside its file.
- **Commit:** `387188e` (PR #60).
- **Open:** M7.4c (`tmdl.format`), M7.5, M7.6.

### M7.4a TMDL diagnostics

- **What:** `pbi_tmdl::service` (new module): `catalog` (`catalog.txt`, generated from the
  recording: per context the keywords, their forms, value types and compatibility levels, and
  the names and integers of each enumeration) and `diagnostics` over a set of `Source` files
  (codes TMDL101–113 errors, TMDL120 warning, plus the parser's TMDL006/007), with "did you mean"
  suggestions; references are resolved when the files form a model folder, compatibility levels
  when a `database` declares one. New registry command `tmdl.diagnostics` (category `tmdl`; UTF-8,
  UTF-16 and line/column positions). The oracle is Microsoft's TMDL reader (TOM's
  `TmdlSerializer` from NuGet, black box; ADR-0029): `scripts/groundtruth/Record-Tmdl.ps1`
  records the corpora `tmdl-catalog` (73 cases over the new `reference/groundtruth/tmdl-probe`
  model) and `tmdl-validity` (54 edits of Acme), generated by `gen_corpus.py`;
  `cargo xtask groundtruth` lists them. `crates/pbi-tmdl/tests/groundtruth.rs` regenerates the
  catalog and compares every verdict. New fuzz target `tmdl_service`; the mutation test of
  `crates/pbi-tmdl/tests/robustness.rs` also checks the diagnostics.
- **Why:** M7.4 (DESKTOP-PLAN): the TMDL view and external editors need to underline what Desktop
  will refuse to open, before the model is saved.
- **Numbers:** 85 → 86 registry commands; 16 → 17 fuzz targets. Catalog: 43 contexts, 160
  keywords, 30 enumerations. 4,106 of 4,109 catalog checks match the reader (3 ledgered: a
  `bindingInfo` without `type`, twice, is lenient; an empty `translations` block, which crashes
  the reader, is by design); 78 of 78 `tmdl-validity` checks match (verdict and line); no error
  on the Acme, `tmdl-probe`, dax-lab and GT-4 models. The whole comparison takes about 0.5 s.
  Tests: `diagnostics.rs` 7 unit tests, `groundtruth.rs` 4, `tmdl_language.rs` 4 (pbi-ops); a
  20,000-case mutation run of the robustness test found no diagnostic outside its file.
- **Open:** M7.4b (completion and hover from the catalog), M7.4c (`tmdl.format`), M7.5, M7.6.
- **Commit:** `ebbf24e` (PR #59).

### M7.3d M formatter

- **What:** `pbi_m::service::format` (`service/format.rs`) and the registry command `m.format`
  (category `m`; `text`, `maxWidth` default 100, `indentWidth` default 4 up to 16, `useTabs`;
  returns `ok`, `text`, `changed` and a syntax `diagnostic`). Comments attach to the tokens
  they precede or follow; each construct becomes a group that breaks only when it does not fit
  (Wadler-style): one `let` step per line with blank lines between steps kept, operators leading
  continuation lines, `else if` chains at one level, `try … otherwise`/`catch`, records, lists,
  calls, record and table types, function bodies on the next line. Generalized identifiers and
  literals are kept verbatim. The output is re-parsed and its tree (spans cleared), tokens and
  comments must equal the input's, else the call fails rather than change the query. The fuzz
  target `m_service` also formats with the default options and with options from its first byte.
- **Why:** M7.3d (DESKTOP-PLAN), M7 acceptance 1 for M, GAPS §2 language service. Closes M7.3.
- **Numbers:** 84 → 85 registry commands. 6 unit tests; 42 of the 44 queries of Acme and the
  samples change at the default width, and all 44 are stable at width 100 and at width 40 with
  2-space indents (`crates/pbi-session/tests/m_service.rs`); registry tests 6 → 8
  (`crates/pbi-ops/tests/m_language.rs`); the 268 `m-functions` expressions formatted at the
  default width and at width 20 with tabs give Desktop's recorded results (267 match, the same 1
  by-design ledger entry; unknown-name errors compared without their moved line and column). A
  replay of the fuzz target (about 3 million byte mutations of the seeds, then 320,000 comment
  and whitespace insertions into 17 parseable seeds including the Acme queries) found no unstable
  or non-idempotent output. Seeds 12 → 14.
- **Commit:** `9d5e438` (PR #58).
- **Open:** M7.4 (TMDL language service), M7.5 (formula bar), M7.6 (`dashcraft lsp`); semantic
  tokens and references for M. A line comment between `)` and the `,` on the next line leaves
  the comma on its own line (stable, cosmetic).

### M7.3c M hover, signature help and completion

- **What:** `pbi-m` gains a tolerant lexer (`tokenize_tolerant`: an unterminated text, quoted
  identifier or comment runs to the end of the text) and a scanner (`service/scan.rs`) that reads incomplete
  text: the scopes visible at a cursor (let steps, record fields, function parameters, `each`'s
  `_`, section members, `@` self-references; Desktop's scoping), the call and argument around it
  and the kind of position (declaration, field name, type after `as`/`is`, field type of a record
  or table type, expression). `service/help.rs` gives hover (steps, parameters, model names
  with their kind, type and description, library functions with their signature, types, constants,
  unsupported functions) and signature help (label, UTF-8 parameter ranges, active parameter);
  `service/complete.rs` ranks steps and locals, model names, keywords and the library by match and
  by kind, quotes names that need `#"…"`, completes inside `#"…` and after `@`, and offers
  primitive types after `as` and any expression in a field type (`type table [X = Int64.Type]`).
  `Environment` entries carry the kind, M text, type and description of each model name
  (`pbi_session::m_environment`: queries, parameters with their type, functions, tables). New
  registry commands `m.hover`, `m.signatureHelp` and `m.complete` (category `m`, UTF-8, UTF-16 or
  line and column positions, with or without a document). New fuzz target `m_service`.
- **Why:** M7.3c (DESKTOP-PLAN), GAPS §2 language service: the M editor needs help at the cursor.
- **Numbers:** 81 → 84 registry commands; 15 → 16 fuzz targets. Over Acme and the four committed
  samples, every one of 418 free names hovers to a model or library name and completes first at
  its end, and signature help names each of 285 library calls (`crates/pbi-session/tests/m_service.rs`);
  no panic at any cursor of the Acme queries. Unit tests: `scan.rs` 6, `help.rs` 4,
  `complete.rs` 6, `names.rs` 3, `environment.rs` 1, `lexer.rs` +2; registry tests in
  `crates/pbi-ops/tests/m_language.rs` 3 → 6. A mutation replay of the fuzz target found an
  empty completion label for the valid step name `#""` (fixed, seed added). GAPS §2 language
  service 2 → 3.
- **Commit:** `657df86` (PR #57).
- **Open:** M7.3d (`m.format`), semantic tokens and references for M.

### M7.3b M diagnostics and Desktop's name binding

- **What:** `pbi-m` binds names when a query is compiled, as Power BI Desktop does: `refs.rs` scopes
  let and record initializers exclusively (a step does not see itself), lists calls of free names
  and the free names of a section; the new `binding.rs` decides what is unknown (library names,
  custom-connector names) and holds Desktop's messages; `eval_source` and shared-query compilation
  reject an unknown name before evaluating anything, and the `SelfOnly` lookup fallback is gone.
  `Expression.Evaluate` joins the library; `#shared` lists the whole catalog; the arity error drops
  the function name. `pbi_m::service::diagnostics` (syntax, `unknownName` with a suggestion,
  `argumentCount`, `unsupported` and `extensionName` warnings, an `Environment` of model names)
  backs the new `m.diagnostics` command (category `m`; `pbi_session::{m_service, m_environment}`).
- **Why:** M7.3b (DESKTOP-PLAN), GAPS §2: the M editor needs diagnostics, and the evaluator was
  more lenient than Desktop (it ran queries Desktop refuses).
- **Desktop check:** partition queries of a temporary table, refreshed through TMSL, showed that an
  unknown name anywhere (unused step, `try`, function body, untaken branch, type) fails the whole
  query with "The name 'X' wasn't recognized.  Make sure it's spelled correctly." (two spaces),
  that a misspelled library name gives the same message, and that the arity message never names
  the function. The M recorder evaluates cases with `Expression.Evaluate(case, Library)`, whose
  message differs ("[l,c-l,c] The name 'X' doesn't exist in the current context."); the M
  ground-truth test now evaluates its cases the same way. 29 new `m-functions` cases (`names/*`,
  `arity/*`) and the suite `m-arity` (`scripts/groundtruth/m-arity.m`: one argument too few and
  too many for each of the 941 functions).
- **Numbers:** `m-functions` 239 → 268 expressions, 267 match, 1 by design; `m-arity`: 941
  functions, the language service's messages all match and so do the evaluator's 761 calls of
  implemented functions; `m.diagnostics` finds no false error in the 44 queries of Acme and the
  committed samples; 6 unit tests in `service/diagnostics.rs`, 3 in `refs.rs`, 3 registry tests in
  `crates/pbi-ops/tests/m_language.rs`.
- **Commit:** `e4b7e72` (PR #56).
- **Open:** M7.3c (`m.hover`, `m.signatureHelp`, `m.complete`), M7.3d (`m.format`).

### M7.3 M library growth, part 2

- **What:** `pbi-m` gains 49 `Table.*` functions in two new modules. `stdlib/table_ops.rs` has the
  reshaping functions (joins with every `JoinKind`, `NestedJoin`, `AddJoinColumn`, `Group` with
  `GroupKind.Local` and comparers, `Pivot`, `Unpivot`, `UnpivotOtherColumns`, the three expansions,
  `AggregateTableColumn`, `SplitColumn`, `CombineColumns`, `CombineColumnsToRecord`,
  `Transpose`); `stdlib/table_rows.rs` has the row functions (`Max`/`Min`/`MaxN`/`MinN`,
  `AddRankColumn`, `Schema`, `ColumnsOfType`, `FromValue`, `ToList`, `Partition`, `Split`,
  `Repeat`, `AlternateRows`, row insertion, removal and replacement, `Contains*`, `PositionOf*`,
  `*MatchingRows`, `FindText`, …). `table.rs` shares its helpers and sorts with a panic-free stable
  merge sort (an inconsistent comparer cannot panic it). Conversion errors take Desktop's wording
  for structured values ("a value of type List", "We cannot convert Type to Table type").
- **Why:** M7.3 (DESKTOP-PLAN), GAPS §2 "Standard library": the 10 table functions ledgered in
  part 1 and the rest of the commonly generated table steps.
- **Desktop check:** 37 new `m-functions` cases, recorded in several rounds against Power BI Desktop
  2.159, settled the edge cases: column placement after unpivot and combine (the last listed
  column's place), pivot types (the value column's, nullable), `ExtraValues.List`, the ordering of
  `AddRankColumn` and of ties in `Max`/`Min`, `Number.Mod` semantics in `Partition` hashes,
  `Contains` (record fields only) versus `PositionOf` (whole row), out-of-range argument messages,
  and `Table.FindText` looking into lists and records. A record missing a column makes its row an
  error rather than the table (`InsertRows`, `ReplaceMatchingRows`, `FromRecords`); such errors
  escaped `try` in Desktop until the corpus read every cell through `x{i}` inside its own `try`.
  Desktop's join row order is not specified; the corpus sorts join results.
- **Numbers:** library 461 → 514 names (335 → 384 functions, 49 → 50 types, 77 → 80 constants;
  `Table.*` functions 45 → 94 of Desktop's 114); `m-functions` 202 → 239 expressions, 238 match,
  1 by design; ledger 12 → 2 entries (one M, one DAX format); 6 new tests in `stdlib.rs`.
- **Commit:** `210c667` (PR #55).
- **Open:** the 20 `Table.*` functions left out (fuzzy matching, keys, partition keys,
  `Table.View`, `Table.Profile`, connector internals); M7.3b–d (M diagnostics, hover, completion,
  formatting).

### M7.3 M library growth, part 1

- **What:** `pbi-m`'s library gains 69 functions, the missing enum constants and 18 enum `*.Type`
  values. `stdlib/text.rs`: seven `Splitter.SplitTextBy*` functions, `Text.NewGuid` (version-4
  GUIDs from a generator seeded by the evaluation clock, so a `FixedClock` repeats them),
  `Text.PositionOfAny`; `number.rs`: `Number.Bitwise*`; `list.rs`: statistics (`Median`, `Mode`,
  `Modes`, `StandardDeviation`, `Covariance`, `Product`, `Percentile` with `PercentileMode`) and
  editing (`Split`, `Alternate`, `InsertRange`, `ReplaceRange`, `RemoveRange`, `MaxN`, `MinN`,
  `TransformMany`, …); `datetime.rs`: week, quarter, day and hour boundaries, `AddWeeks`,
  `AddQuarters`, `*.ToRecord`, `MonthName`/`DayOfWeekName` (names for 18 languages from Desktop in
  the new `date_names.rs`), Desktop's 0001–9999 date range and its overflow and `Day` errors;
  `record.rs`: `TransformFields`, `ReorderFields`; new `binary.rs`: `Binary.*`, `BinaryEncoding`,
  `Json.FromValue` (Desktop's escaping, durations as `P1DT2H3M4S`, NaN as `null`).
- **Why:** M7.3 (DESKTOP-PLAN), GAPS §2 "Standard library": the ledgered functions of M7.3a.
- **Desktop check:** 11 probe batches against Power BI Desktop 2.159 settled the edge cases
  (splitter quoting, percentile interpolation, week numbering, culture names, overflow messages,
  strict base64, JSON escaping). Suite `m-functions` grows from 177 to 202 expressions: 191 match,
  10 table functions ledgered `unsupported` (part 2), 1 by design. Desktop evaluates `Binary` values
  lazily, so an error inside `try Binary.FromList(…)` escapes the `try`; the corpus forces such
  values with `Binary.Length`.
- **Numbers:** library 351 → 461 names (266 → 335 functions, 31 → 49 types, 54 → 77 constants);
  ledger 29 → 12 entries; new tests in `stdlib.rs` (GUIDs, date range, JSON, base64) and
  `binary.rs`.
- **Commit:** `dfad70a` (PR #54).
- **Open:** part 2, the table functions (`Table.Group`, `Pivot`, `Unpivot`, `Join`, `NestedJoin`,
  `Transpose`, `SplitColumn`, `Max`, `Schema`, expansions).

### M7.3a M library catalog and Desktop conformance

- **What:** the ground-truth recorder evaluates M: a corpus with `"language": "m"` runs each
  expression in Desktop's mashup engine through a temporary hidden table
  (`Invoke-GtMCases`, an M probe that encodes values as typed JSON, in
  `scripts/groundtruth/GroundTruth.psm1`). Two suites: `m-library` (`scripts/groundtruth/m-library.m`:
  every dotted name of `#shared` with kind, parameters, return type, type or constant value) and
  `m-functions` (177 expressions from `gen_corpus.py`). `pbi_m::service::{catalog, catalog_entry}`
  read `src/service/library.txt`, generated from the `m-library` recording by
  `tests/library.rs`, which also checks every implemented name against it. `tests/groundtruth.rs`
  compares the `m-functions` recording with DashCraft (the DAX side's ledger, report and rules).
  `value/digits.rs` (decimal digit buffers) gives .NET's number text (R and G layouts, E, F, N, P,
  D, X and custom formats) and decimal rounding to `Text.From`, `Number.ToText`, `Number.Round*`
  and error messages. Fixes: error records (`Message.Format` placeholders, `ErrorCode`), splitter
  quoting (`csvStyle`, `startAtEnd`), `#datetimezone` offsets, text ranges, parameter names,
  `Number.MaxValue`/`MinValue` removed (not in Desktop). `pbi-ops`' DAX-language test skips M
  corpora.
- **Why:** M7.3 (DESKTOP-PLAN): M hover, signature help and completion need Desktop's library, and
  ADR-0011's ground truth did not cover M yet (GAPS §2).
- **Desktop check:** Power BI Desktop 2.159. Library: 1,142 names (941 functions, 69 types, 132
  constants and values); DashCraft's 351 names (266 functions) all match their kind, parameter
  names and counts, types and constants. `m-functions`: the first comparison had 36 mismatches;
  now 149 of 177 match, 27 call functions DashCraft lacks
  (ledgered `unsupported`), 1 by design (Desktop keeps number literals as decimals until
  arithmetic). Desktop probes settled the number rules: G15 when it round-trips else G17, numbers
  below 7.9e28 written out from 15 digits, `E` with a signed 3-digit exponent, F/N/P/custom
  rounded half away from 15 digits, `Number.Round` in decimal with `RoundingMode` breaking ties
  only.
- **Numbers:** new tests: `library.rs` 3, `groundtruth.rs` 3, `digits.rs` 2, regression cases in
  `stdlib.rs` and `eval.rs`; GAPS §2 3.1 → 3.3. Ground truth: 14 suites, 3,366 cases, 29 ledger
  entries.
- **Commit:** `5868808` (PR #53).
- **Open:** the 27 ledgered functions (`Table.Group`, `Table.Pivot`, `Table.Join`,
  `Splitter.SplitTextBy*`, `List.Median`, `Date.WeekOfYear`, …), then M7.3b–d (diagnostics, hover
  and completion, formatter).

### M7.2 DAX formatter

- **What:** `pbi_dax::service::format` (`formatter.rs`) with `FormatOptions` (line width, indent
  width or tabs, keyword and built-in function casing) and the `dax.format` command. Comments are
  attached to the nearest syntax node and kept, single blank lines between `VAR`s and `DEFINE`s
  are kept, user names and literals keep their spelling. The layout is a group-based pretty
  printer: a call, table constructor or operator chain stays on one line when it fits, else
  breaks one argument per line or before each operator, nested by precedence. A safety net
  re-tokenizes and re-parses the output: if its tokens or syntax tree differ from the input's,
  `format` returns `Unstable` (the command reports an internal error) instead of text. The
  generator of `roundtrip.rs` moved to `tests/common/generate.rs` to be shared. The `dax_service`
  fuzz target also formats every input with the defaults and with a narrow width taken from the
  first byte, checking for no `Unstable` and idempotence (new seed `format_comments.dax`).
- **Why:** M7.2 (DESKTOP-PLAN), the formatter the DAX query view and the formula bar (M7.5) need;
  acceptance 1 for DAX.
- **Desktop check:** the 2,902 queries of the `acme-*`, `format`, `dax-arity`, `dax-functions`
  and `dax-lab-tables` corpora, formatted at width 40 with tabs and lower-case keywords and
  functions (all but 2 syntax-error probes change), were run on Power BI Desktop 2.159 next to the
  originals on the same models: 2,902 of 2,902 give the same result (2,180 identical values, 722
  errors in both). Not committed as recordings (they repeat the corpora).
- **Numbers:** `format.rs` 19 tests (pbi-dax): layout cases, comments, casing, indentation, CRLF,
  syntax errors, and properties (idempotent, same significant tokens, same tree, comments kept,
  stable under four widths, tabs and casings) over every test-data file, 1,500 generated
  expressions and 300 queries with injected comments, and token soup. `dax_language.rs` 9 → 10
  (pbi-ops): all 136 Acme and sample expressions and all 2,507 queries Desktop ran without error
  format idempotently with no errors after. 79 → 80 registry commands.
- **Commit:** `e56319a` (PR #52).
- **Open:** M7.3 (M language service and formatter).

### M7.1d DAX semantic tokens and references

- **What:** `pbi_dax::service::{semantic_tokens, references}` (`symbols.rs`) over a scope analysis
  shared with completion (`scope.rs`: `VAR`/`RETURN` scopes, function parameters, query
  `DEFINE`s). Tokens carry 14 kinds, a declaration flag and an unresolved flag (never without a
  model); references find the symbol at a cursor (variable, parameter, query definition, table,
  column, measure, function) and every occurrence, named as the model spells it. The registry
  gains `dax.tokens` and `dax.references` (positions as UTF-8, UTF-16 and line/column through an
  incremental mapper; the model object's `objectId`). The `dax_service` fuzz target also runs
  both (tokens ordered and disjoint, the cursor's name among the references, the definition a
  declaring site).
- **Why:** M7.1d (DESKTOP-PLAN), the highlighting, go to definition and find references the
  formula bar (M7.5) and `dashcraft lsp` (M7.6) need.
- **Desktop check:** a new test runs `dax.diagnostics` and `dax.tokens` on every query of the
  ground-truth corpora that Power BI Desktop ran without error, against its fixture model: 2,507
  queries. It found 32 cases: `INFO.*` functions and `NAMEOF` components shown as unknown, and a
  false `unknownMeasure` error on `FILTER(INFO.VIEW.COLUMNS(), [Type] <> ...)`. Fixed: `INFO.*`
  names are functions, `NAMEOF`'s component is a keyword, and a bare `[name]` is not flagged once
  the text calls an `INFO` or user-defined function (whose columns are unknown). Now 0 of 2,507.
- **Numbers:** tests `language_service.rs` 25 → 28 (pbi-dax), `dax_language.rs` 7 → 9 and one
  unit test (pbi-ops). 77 → 79 registry commands. Commit `dc01508` (PR #51).
- **Open:** M7.2 (formatter), M7.3 (M language service).

### M7.1c DAX completion

- **What:** `pbi_dax::service::complete` (`complete.rs`): completion at a cursor from the tokens
  around it, so it works while the text does not parse. The context decides what fits: an
  expression start (functions, tables, qualified columns, measures, variables in scope, `VAR`,
  `RETURN`, `DEFINE`/`EVALUATE` at the start of a query), after an operand (`IN`, `VAR`, `RETURN`
  and the query keywords), inside `[` (the table's or every column and measure), inside `'`
  (tables and qualified columns), after `DEFINE`, `ORDER`, `START`, query `MEASURE`/`COLUMN`;
  nothing in comments, literals or after `VAR`. Variables follow `VAR`/`RETURN` scopes and
  parentheses; a query's `DEFINE`s count. Ranking: exact, prefix, word start, contains; the active
  parameter's kind (`table`, `column`) first; then variables, functions and keywords, tables,
  columns, measures. The registry gains `dax.complete` (`maxItems` default 100, at most 1,000,
  `incomplete` when cut). P12 `dax-complete` (`perf_dax.rs`, `perf/budgets.toml`). Fuzz target
  `dax_service` (diagnostics, signature help, hover and completion at every offset; 20 seeds from
  the `dax_parse` seeds and the service tests).
- **Why:** M7.1c (DESKTOP-PLAN), the completion list the formula bar (M7.5) needs; acceptance 3
  (completion p95 within P12's target) and 4 (a language-service fuzz target in the nightly job).
- **Numbers:** P12 3.0 ms p95 (median 1.5 ms) over 20 tables × 20 columns and 2,000 measures on a
  12-core Windows desktop (target 20, max 50). The fuzz target ran 72,362 mutated inputs through a
  stable-toolchain harness without a finding (nightly runs it under libFuzzer). Tests:
  `language_service.rs` 18 → 25 (pbi-dax; one runs every service at every offset of awkward
  texts), `dax_language.rs` 6 → 7 (pbi-ops). 76 → 77 registry commands; 14 → 15 fuzz targets.
  Commit `1b77856` (PR #50).
- **Open:** M7.1d (semantic tokens, go to definition, find references), M7.2 (formatter).

### M7.1b DAX function catalog, argument counts, signature help and hover

- **What:** `pbi_dax::service` gains a function catalog (`catalog.txt`, parsed once by
  `catalog.rs`: signature, parameters, argument count, return type, category and a DashCraft-written
  description for each of the 299 functions), argument-count diagnostics (`argumentCount`),
  `signature_help` and `hover` (functions, user-defined functions, tables, columns, measures with
  their expression and format string, variables with their expression, keywords; the `DEFINE`s of
  a query count). Both work on tokens, so they answer on text that does not parse yet. The
  registry gains `dax.signatureHelp` and `dax.hover` (cursor as UTF-8 or UTF-16 offset or line and
  column); `dax.diagnostics` and `dax.hover` share the document schema, which now carries the
  report-level measures' details. Ground truth gains a `dax-arity` suite (`gen_corpus.py`): each
  catalog function called with too few, the fewest, the most and too many arguments; suites can
  set `recordValues: false` (`Record-GroundTruth.ps1` then records only columns, row count or
  error).
- **Why:** M7.1b (DESKTOP-PLAN), the next language-service step for the formula bar (M7.5).
  Arity errors are only worth showing when they match Desktop, so the catalog's counts are
  checked against it rather than written from memory.
- **Numbers:** 929 arity probes recorded from Power BI Desktop 2.159: 285 accepted, 530 rejected
  with an argument-count message, 114 inconclusive (another error first); DashCraft's catalog and
  `diagnostics()` agree on all 815 conclusive ones, and no recorded query of any suite gets an
  `argumentCount` error. Desktop's answers set counts the signatures alone got wrong
  (`USERNAME` takes any number of arguments, `WINDOW` up to 10). Tests: `language_service.rs`
  10 → 18 (pbi-dax), 6 catalog unit tests, `catalog_argument_counts_accept_every_tested_expression`
  (every `functions.rs` expression), `dax_language.rs` 3 → 6 (pbi-ops). Ground truth: 2,259 →
  3,188 recorded queries. 74 → 76 registry commands. Commit `70e77c5` (PR #49).
- **Open:** M7.1c (completion, P12, a language-service fuzz target), M7.1d (semantic tokens, go to
  definition, find references).

### M7.1a DAX diagnostics and `NAMEOF`

- **What:** `pbi-dax` gains a language service (`pbi_dax::service`): `Schema` (tables, columns,
  measures and user-defined functions from a model, or `Schema::unknown()` for syntax and
  function checks only) and `diagnostics` (syntax errors, unknown tables, columns and measures with
  "did you mean" suggestions, functions DashCraft cannot evaluate as warnings; sorted, capped at
  1000). The registry command `dax.diagnostics` (`pbi-ops`, through `pbi_session::dax_service`)
  checks a text against a document's model and report-level measures, with UTF-8, UTF-16 and
  line/column positions. The name matching of the linter's suggestions moved to `pbi-model`
  (`closest_name`) and is shared. The evaluator gains `NAMEOF` (components `TABLE`, `COLUMN`,
  `MEASURE`, `FULL`, `SELF`, `PARENT`, Desktop's quoting and error messages).
- **Why:** M7.1 (DESKTOP-PLAN), the first step of the language foundation; acceptance 2 asks for
  no false errors on every Acme and sample expression. The only warning left there was `NAMEOF`
  in Corporate Spend's field parameters, so it was implemented rather than accepted.
- **Numbers:** 136 DAX expressions (Acme 54, Corporate Spend 23, COVID-19 US Tracking 28, Regional
  Sales 23, Revenue Opportunities 8): no errors, no warnings. Tests: `language_service.rs` (10,
  pbi-dax), `dax_language.rs` (3, pbi-ops), `nameof_quoting_query_tables_and_errors` and 17
  `NAMEOF` cases in `functions.rs`. Ground truth: `dax-functions` 552 → 569 cases, all equal to
  Power BI Desktop 2.159 (2,259 recorded queries). 298 → 299 DAX functions (24 partial); 73 → 74
  registry commands.
- **Open:** M7.1b (completion, signature help, hover, arity checks, P12), M7.1c (tokens,
  references), a fuzz target for diagnostics (acceptance 4).
- **Commits:** `6185a50`, `d8339c6` (PR #48).

### M6 complete (docs)

- **What:** M6 ticked in the ROADMAP; the plan, ROADMAP and GAPS say where the last open items
  went: deleting a data column edits its query's M and comes with the Power Query editor (M14.7,
  M14.9), editing a hierarchy's levels with the hierarchy editor (M10.5). The screen-reader runs of
  acceptance 13 (A6) need a person and are listed under *Open items needing a human decision*.
- **Why:** every M6 scope item (M6.1–M6.11) and acceptance criterion except A6 is done and
  checked; M7 (language foundation) is next.
- **Numbers:** docs only.
- **Open:** A6 with VoiceOver, Narrator, NVDA and Orca
  ([task](accessibility/m6-editing.md#a6-task-for-each-screen-reader)).

### M6 renames rewrite KPI and detail-rows DAX (M6.7, GT-6 s25)

- **What:** `pbi-session`'s rename plan rewrites, besides a measure's expression and format
  string, its `detailRowsDefinition` and the target, status and trend expressions of its `kpi`
  (TMDL objects, VertiPaq metadata and TMSL JSON, line arrays included), and a table's
  `defaultDetailRowsDefinition`; `dryRun` lists them (`kpi.statusExpression`, …), and
  `model.dependencies` and deletes list a measure whose KPI or detail rows use the object (a
  measure's own KPI is not its dependent). `pbi-tmdl`'s writer emits them in Desktop's form: after
  the scalars, each after a blank line, in the order KPI, detail rows, dynamic format string, then
  annotations; KPI properties in TOM's order with a multi-line expression one level below its
  property; a table's default detail rows after its scalars. TMSL `{"expression": …}` and KPI
  objects are converted to that form instead of being written as JSON text.
- **Why:** M6 open item "KPI and detail-rows expressions" (DESKTOP-PLAN M6 progress): a rename left
  them on the old name, which Desktop reports as an error in the KPI or the detail rows.
- **Numbers:** new tests `renames_rewrite_kpi_and_detail_rows_expressions` (pbi-session),
  `renames_rewrite_kpi_and_detail_rows_and_save_them` (pbi-ops save, fails without the fix; undo
  saves the original bytes) and `kpi_and_detail_rows_are_written_in_desktop_form` (pbi-tmdl:
  Desktop's text round-trips byte for byte, a scrambled file and TMSL JSON are written in it).
  GT-6 s25 in Power BI Desktop 2.159: a Desktop variant of the example with a table default detail
  rows, a measure's detail rows and a KPI measure (multi-line status expression), renamed by
  DashCraft (`Total Sales` → `GT6 Revenue`, `Orders[Line Amount]` → `GT6 Amount`) and saved, opens
  without errors: every measure, KPI and detail rows in state 1 (`INFO.KPIS`,
  `INFO.DETAILROWSDEFINITIONS`), the revenue 894300.5 as in `expected.json`, and
  `DETAILROWS` returns the 3,900 order lines through the measure's definition and the table
  default. Desktop's own save of that model equals DashCraft's `Orders.tmdl` byte for byte apart
  from line ends and the blank last line the source file did not have.
- **Open:** report-level measures of PBIR-Legacy and PBIX layouts (not read yet); KPI settings
  editors (M10.4).
- **Commit:** `7143b52` (PR #46).

### M6 canvas selections follow renames

- **What:** `pbi_model::renames_between(old, new)` lists the table, column and measure renames
  between two models, matched by `ObjectId` and ordered through placeholders so swaps and a table
  renamed with its columns come out right. `pbi-ops` canvas pages remember the model their view
  state names (`PageEntry::names`) and rewrite selected points and slicer conditions, saved and
  current, when the page is next used under a newer model (`follow_renames`); a click on a render
  made before the rename maps its point to the current names. `Target::update` reads the page and
  the model from one revision.
- **Why:** M6 open item "canvas state remapping after renames" (DESKTOP-PLAN M6 progress): a
  rename silently dropped a cross-filter ("cross-filter not applied") and `canvas.reset` restored
  stale names.
- **Numbers:** new tests `canvas_selections_follow_renames` (column and table rename, undo, redo,
  click on a stale render), `saved_and_current_selections_follow_model_renames` and
  `renames_between_models_follow_ids_through_swaps`; the integration test fails without the fix,
  and with either the click remap or `follow_renames` turned off. View state is not saved, so
  there is no Desktop ground-truth comparison.
- **Commit:** `4bd8669` (PR #45).

### M6 saves in Power BI Desktop's TMDL form (GT-4 s24, acceptance 14)

- **What:** `pbi-tmdl`'s writer emits Desktop's property order (columns, measures, relationships;
  a blank line before a measure's or calculation item's `formatStringDefinition`), and the
  source-preserving save keeps each edited file's line ends and blank last line (`FileStyle`; a
  new file takes the project's prevailing style, a conversion stays LF). `pbi-session` numbers
  calculation items without an `ordinal` by position, as Desktop does (was -1).
  `model.column.create` sets `isDataTypeInferred` when it infers the type. New fixtures
  `reference/groundtruth/gt4/s24/` (Desktop-saved `before/` and `after/`, `edits.json`) and the
  deviation list `reference/groundtruth/gt4/deviations.json`; test
  `crates/pbi-ops/tests/save.rs::edits_save_like_power_bi_desktop`. `gen_acme.py` writes the
  Desktop order and the Acme example is regenerated (five files).
- **Why:** M6 acceptance 14 (new-object TMDL matches Desktop's under the output contract,
  ADR-0014), the GAPS TMDL-writer row ("compare the writer with Desktop-saved TMDL").
- **Numbers:** after four measures, a calculated column and table, a hierarchy and a relationship,
  DashCraft writes the same 5 files as Desktop 2.159, equal byte for byte apart from new GUIDs and
  2 deviations (inferred data types). GT-6 s24: Desktop opens DashCraft's save with no dialog;
  after a refresh its values for the new objects equal DashCraft's (6 totals, 5 regions, 9
  channel-region shares) and `'Time Calc'` ordinals are 0–3 in both. Mutation checks: an empty
  deviation list and the old -1 ordinal each fail the test. `check_acme.py` 445/445; ground truth
  12/12 suites unchanged; perf P09, P10, P11 45.6, 55.2, 187 ms (ok); lint line numbers in 4
  tests and one CLI snapshot moved by one line.
- **Open:** Desktop's form of constructs no edit creates yet (roles, partitions, calculation
  items, perspectives; M26.1); TMDL with explicit ordinals out of document order still uses the
  explicit values (Desktop ignores them; Desktop never writes such files).
- **Commit:** `53bcb1c` (PR #44).

### M6 app editing (M6.8)

- **What:** the desktop app edits through the registry. The formula bar edits `Name = expression`
  of measures, calculated columns and calculated tables (rename + expression as one
  `doc.applyEdits` step); the Properties pane edits description, display folder and format string
  (`PropertyField.svelte`); Quick Access Toolbar Save, Undo and Redo name the step from
  `doc.history`; Ctrl/⌘+S, Ctrl/⌘+Shift+S, Ctrl/⌘+Z, Ctrl/⌘+Y; a `*` marker in the title; File →
  Save and Save as; an *Unsaved changes* question on close, window close and open
  (`lib/editing.ts`, `App.svelte`, `app/src-tauri`). `doc.applyEdits` gains an optional `label`
  (≤ 200 characters) and a `warnings` result, so a measure kept with DAX that does not parse is
  reported (a warning toast) instead of silently accepted. New scripts in `scripts/app-checks/`
  drive the built app over the WebView2 DevTools protocol (smoke and A1–A5 accessibility, with the
  IBM Equal Access checker and the UI Automation tree).
- **Why:** M6.8 (DESKTOP-PLAN), the GAPS §10 Save, Undo and Modeling rows.
- **Numbers:** 19 Node tests (`app/tests/editing.test.ts`), app test
  `edits_save_and_close_through_the_registry`, e2e assertions for the label and the warnings;
  smoke 23/23, accessibility 17/17 (A1–A5 pass; lowest contrast 5.98:1 text, 6.19:1 icons and
  input borders; 2 px focus rings), three contrast and focus failures fixed
  ([accessibility/m6-editing.md](accessibility/m6-editing.md)). GAPS §10: 2.0.
- **Open:** A6 (screen readers) not run; GT-4 (a Desktop save comparison of an app edit) not run;
  macOS Cmd+Q is not intercepted (Tauri); Ctrl+S saves without an uncommitted field draft.

### M6 visual groups move and resize (M6.5)

- **What:** `pbi-model` gains `Page::page_rect`, `parent_group` and `is_group_relative`
  (`PageRect`; groups nested up to 32 levels) and `placement_of`, which places a visual and, for a
  group, its members: children stored relative to the group keep their offsets on a move and scale
  on a resize in scale mode; children stored in page units are moved or scaled with it. The new
  `MoveVisual` command is evaluated when applied, so a move and a resize of the same visual in one
  `doc.applyEdits` compose; its inverse restores every old position. `pbi-render` resolves
  positions through `page_rect`. `report.visual.move`/`resize` and the `setVisualPosition` edit
  use it; results gain `members`. Tests: four group tests in `crates/pbi-model/src/report.rs`,
  `move_visual_takes_a_groups_members_along_and_undoes_exactly` and `batched_moves_compose`
  (`command/tests.rs`), `visual_groups_move_and_resize_with_their_members`
  (`crates/pbi-ops/tests/save.rs`: move, resize, batch, save of three files, reopen, render, undo).
- **Why:** the last open part of M6.5 (moving visual groups; DESKTOP-PLAN).
- **Numbers:** GT-6 s23: Desktop and DashCraft save the same positions for a group resize
  (1232 → 616 wide) and move (x 24 → 100) in 5 of 5 files; Desktop shows DashCraft's output at the
  expected page rectangles within 1 px. Render snapshots unchanged. M6.5 ticked.
- **Open:** a child stored in page units is told apart from a relative one by whether it lies
  inside the group, as the renderer did before; data column delete and hierarchy level edits come
  with the editors (M10).

## 2026-11-06

### M6 queries capture one revision, also with "View as" (M6.2, acceptance 8)

- **What:** `pbi-session` gains `Session::revision_snapshot` (`RevisionSnapshot`: revision,
  document, session model and query snapshot under one lock). Edits, undo and redo build the
  "View as" engine for the edited engine and model before publishing and install it in the same
  write lock as the model and revision. `pbi-render`'s `QueryEnv::from_revision`; the canvas
  (`canvas.*`) and `render.page` take the report, the page and the data from one capture, and
  canvas results gain `documentRevision`. Tests: `queries_return_the_revision_they_started_at`
  (queries polled once to capture their revision, edits committed while they are pending; values
  from the edited column and measure prove which revision was read; with and without "View as")
  and `concurrent_queries_never_mix_revisions` (three reader tasks against 60 seeded edit, undo
  and redo steps: no value, document, model or engine snapshot of two revisions) in
  `crates/pbi-session/tests/robustness.rs`; `canvas_renders_carry_their_revision_under_view_as`
  in `crates/pbi-ops/tests/security.rs`.
- **Why:** M6 acceptance 8 and the last open part of M6.2 (DESKTOP-PLAN).
- **Numbers:** the threaded test failed on every run before the fix (East view, revision 1:
  engine rows of revision 0); it passes on every run after it. The new session tests take about
  10 s in debug. M6.2 ticked.
- **Open:** derived-column changes (not revisioned) still rebuild the "View as" engine after
  publishing.

### M6 performance scenarios P09–P11 (acceptance 12)

- **What:** `crates/pbi-ops/examples/perf_ops.rs` runs three new `perf/budgets.toml` scenarios
  through `Registry::execute`, the path the app and agents take: P09 `edit-measure-requery`
  (`model.measure.update` of Acme's `Total Sales`, alternating text so every step commits, then
  `canvas.render` of the Executive Summary page), P10 `save-pbip-acme` (one edit, then `doc.save`
  into a copy of the project under `target/tmp/`) and P11 `refresh-acme-end-to-end` (`doc.open`,
  `data.refresh`, `canvas.render` of the first page, one process per sample).
- **Why:** M6 acceptance 12 (DESKTOP-PLAN); GAPS §8 had no end-to-end refresh scenario.
- **Numbers:** full `cargo xtask perf` on a 12-core x86-64 Windows desktop (no baseline entry, so
  no regression check there): P09 43.6 ms (target 50; edit 13 ms, re-render 32 ms), P10 55 ms
  (target 100; one file written), P11 184 ms (target 1000; open 42 ms, refresh of 11 tables
  91 ms, first page 30 ms). No code outside the new example changed, so P01–P08 cannot regress;
  on this machine they are all within target except P05 (365 ms against 250; 149 ms on the
  baseline machine). The CI runner's quick run: P09 53 ms (over its 50 ms target, within the
  150 ms maximum), P10 33 ms, P11 209 ms. GAPS §8 4.9 → 4.7 (three new rows, the end-to-end
  refresh gap closed).
- **Open:** record P09–P11 on the baseline machine; app open (P22) and webview canvas latency
  (P21) remain.

### M6 report-level measures follow renames (M6.7, part 3)

- **What:** `pbi-pbir` types `reportExtensions.json` (entities and measures, unknown keys kept);
  the report AST gains `Report::measures` (`ReportMeasure`, `MeasureReference`). Renames move the
  measures of a renamed table, rewrite their DAX at token level and their `references`;
  `model.dependencies` and deletes list them (`report-level measure 'T'[Name] of report 'R'`);
  a rename onto one of their names is refused (also in the model command). `doc.save` patches only
  the changed strings of `reportExtensions.json`, and the linter reads them from the AST. A report
  field whose name contains parentheses (`Orders.Sales (Scaled)`) was treated as a function call,
  so a table rename left it behind (LINT003); only a name before `(` makes a call now.
- **Why:** M6.7 (DESKTOP-PLAN), now ticked. GAPS `reportExtensions.json` row (1 → 2, File formats
  3.1 → 3.2) and "Editing commands" row.
- **Numbers:** new tests `report_extensions_are_report_measures` (pbir round-trip),
  `renames_follow_report_level_measures_whose_names_are_taken` (model),
  `renames_rewrite_report_level_measures` and `report_level_measures_are_dependents` (session),
  `renames_follow_into_report_level_measures` (core save), `renames_rewrite_report_level_measures_and_save_them`
  (ops save), linter and queryRef cases.

  GT-6 s22 (Desktop 2.159): three report-level measures on a card of the Desktop copy of Acme's
  Stores report, then DashCraft renamed a measure, a column and the table they use and saved.
  Desktop loaded the renamed report without an error; its own card query (read from
  `DISCOVER_SESSIONS` during a refresh) used the rewritten DAX and equals the one before the
  renames once names are mapped; the card values with the page filters are equal before and
  after, and so are the four unfiltered values. Negative control: a `dataType` outside the
  schema (`Int64`) makes Desktop refuse the report, so it validates the file at load.
- **Open:** report-level measures are not evaluated (M9.9) and not read from PBIR-Legacy or PBIX
  layouts (`modelExtensions`); a report-level measure cannot itself be renamed yet.

### M6 M-aware rename (M6.7, part 2)

- **What:** `model.object.rename` takes `expression` and renames an M query, parameter or
  function. `pbi-model` gains `RenameExpression`: Entity partitions that read the expression and
  the `PBI_QueryOrder` annotation follow (new `Snapshot::ModelAnnotations`), and query names are
  unique among expressions and M tables, ignoring case. A table rename does the same when the
  table is an M query. `pbi-m` gains `refs` (`free_names`, `rename_query`): a scope-aware walk
  rewrites free identifiers and `Section!member` names by span, quoting as `#"…"` when needed;
  the M lint now uses it. `pbi-session` rewrites the M of table partitions and shared
  expressions in the same undoable edit and reports `mRewrites`. A name the M cannot follow is
  refused: a step, parameter or field in scope where the old name is used, or a library function.
  M that does not parse is left as it is, with a warning.
- **Why:** M6.7 (DESKTOP-PLAN). GAPS "Editing commands" row ("M-aware rename").
- **Numbers:** new tests:
  - `e2e` `query_renames_rewrite_m_and_keep_the_expected_values`;
  - `save` `renamed_queries_save_and_reopen` (exact TMDL diff, reopen and refresh, undo restores
    the bytes);
  - session units `query_renames_rewrite_m_references` and
    `query_renames_the_m_cannot_follow_are_refused`;
  - model units `rename_expression_updates_the_query_order_and_undoes_exactly` and
    `queries_share_one_namespace`;
  - three `pbi-m` `refs` units;
  - expression renames and M-hostile names in the property test.

  GT-6 s21 (Desktop 2.159): DashCraft renamed five queries and parameters of the Desktop copy of
  Acme (15 references in seven tables and one expression). Desktop opened and refreshed the saved
  project, `INFO.EXPRESSIONS` and `INFO.PARTITIONS` show the new names and the rewritten M, and
  all 643 recorded cases equal the committed recordings. The same renames on the example refresh
  in DashCraft to the expected values.
- **Open:** report-level measures (`reportExtensions.json`) are not renamed or rewritten, so
  M6.7 stays unticked. Descriptions that mention the old name are left unchanged.

### M6 calculated table updates (M6.4, part 2)

- **What:** `model.table.update` and the `updateTable` edit operation (`pbi-ops`): a calculated
  table's expression, or any table's description and visibility. The new expression's columns are
  inferred over the loaded data (`Session::infer_changed_table_columns`) and merged at apply time
  (`UpdateTable`, so earlier edits in a `doc.applyEdits` group are kept): columns with the same
  source column, else name, keep their ids and properties; new ones are added like a created
  table's; the rest are removed through `pbi-model`'s new `SetTableDefinition` (exact inverse).
  Self-references are circular now: `pbi_dax::refers_to_table` (new) and the refresh plan keeps a
  column's or table's edge to itself.
- **Why:** completes M6.4 (DESKTOP-PLAN); GAPS "Editing commands" row ("calculated table expression
  edits").
- **Numbers:** registry 72 → 73 commands. New tests: `e2e`
  `calculated_table_update_through_the_registry`, `save` `updated_table_saves_and_reopens`, model
  unit `table_definitions_change_columns_with_exact_inverses`, plan unit
  `objects_naming_themselves_are_circular`, `refers_to_table` asserts in `pbi-dax` `eval`, a
  self-referencing column refusal and an `updateTable` property case. GT-6 s20 (Desktop 2.159):
  two column updates and one table update; values recomputed in the session equal Desktop's after
  its refresh; 38 recorded cases changed and all 643 match.
- **Open:** changes to calculation items are not tracked; page queries still run again after any
  model edit.
- **Commit:** `5193c24` (PR #37).

### M6 recalculation (M6.4, part 1)

- **What:** `pbi-session::recalc` (new): after every edit, undo and redo the session compares the
  old and new model and recomputes, in the same publication and in dependency order, the
  calculated tables and columns the change reaches (created or changed expressions and types,
  users of a measure whose expression changed, readers of other tables when relationships
  change, references that resolve differently after a create or delete, then everything
  downstream and the derived columns). A failure of the edited object refuses the edit; any other
  failure drops the stale values (`Engine::remove_column`, `Engine::unload_table`, new) and
  reports the error. `pbi-model`: `SetColumnProperties`. `pbi-ops`: `model.column.update` and the
  `updateColumn` edit operation; edit outputs carry `recalculated`. `created.rs` lost its own
  compute path to `recalc.rs`.
- **Why:** M6.4 and DESKTOP-PLAN acceptance criterion 3 (a measure edit is visible without a
  refresh); GAPS "Model editing" row.
- **Numbers:** registry 71 → 72 commands. 4 new tests (`e2e`
  `edits_recalculate_dependants_without_a_refresh`, `save` `updated_columns_save_and_reopen`,
  engine `stale_columns_and_tables_can_be_dropped`, model unit
  `set_column_properties_patches_calculated_columns_only`) and a `model.column.update` case in
  the property generator. On Acme a relationship change recomputes 7 calculated objects; a
  measure edit recomputes only the columns that use it, and `measures.values` after it emits no M
  progress event.
- **Commit:** `3b6a017` (PR #36).
- **Open:** `model.table.update` (calculated table expression edits) completes M6.4; changes to
  calculation items are not tracked; page queries still run again after any model edit.

### M6 CLI as registry wrappers (M6.10)

- **What:** `dashcraft detect`, `inspect` and `lint` run `doc.detect`, `doc.open` + `doc.inspect`
  and `doc.lint` through a small registry (`crates/dashcraft-cli/src/ops.rs`, current-thread
  runtime) and only print the result; the text writers deserialize the command outputs.
  `dashcraft run --save` saves the `--doc` project after a successful command or batch.
  `pbi-ops`: `open_error` names a missing input once, `doc.lint` findings carry `object` (the
  object id), the output types derive `Deserialize`. `pbi-core`: the PBIP fingerprint scan
  checks its caps from the directory listing before reading and stamps files on up to 8 threads.
  Paths that are not valid Unicode are now refused by these subcommands (parameters are JSON).
- **Why:** M6.10, the ADR-0007 migration plan; GAPS §9 "CLI over the registry" 3.2 → 3.4.
- **Numbers:** outputs and exit codes byte-identical before and after on 374 runs (17 inputs,
  from Acme in five shapes to broken, junk and missing files, × 22 flag sets). Release, median
  of 21: Acme `inspect` 45 → 58 ms, `lint` 45 → 58 ms, `detect` 13 → 15 ms; Regional Sales
  `inspect` 63 → 78 ms. The extra time is `doc.open` itself (session document clone 1–5 ms,
  project fingerprint, runtime); the scan went 8.8 → 5.8 ms on Acme, which also speeds up the
  save conflict check. 4 new tests (2 `e2e`, 1 `error` unit, 1 CLI `run --save`).
- **Open:** `refresh`, `measures`, `export`, `render` and `convert` as wrappers; sharing the
  opened document (`Arc`) to drop the clone in `Session::from_opened`.
### M6 registry fuzzing (M6.11)

- **What:** `crates/pbi-ops/tests/property.rs`: every catalog command called through
  `Registry::execute` with its examples, with parameters derived from its JSON Schema and with
  40 random mutations each (no `internal` error, no hang); seeded random edit, undo and redo
  sequences on Acme (refused and no-op steps change nothing, `undo` back to a document equal to
  the original) and on loaded data (save as PBIP, reopen with the same shape, undo all, same
  measure values). `DASHCRAFT_PROPERTY_STEPS` / `DASHCRAFT_PROPERTY_SEED` set length and seed;
  a nightly `property` job in `fuzz.yml` runs 10,000 steps with the run number as seed
  ([docs/ci.md](ci.md#registry-property-tests)). Fix found by it: `pbi-core` save refused a
  report whose field was renamed and then deleted (`net_renames` only followed surviving
  objects); `deleted_renames` now infers those renames from the report fields, chains and swaps
  included, and `check_reports` still verifies the result. GAPS §9 2.9 → 3.2, §12 3.1 → 3.3.
- **Why:** M6.11 and M6 acceptance 10; GAPS §9 and §12 "parameter fuzzing".
- **Numbers:** parameter test 8,688 calls over 71 commands; random edits 10,000 steps (5,118
  committed, 182 no-ops, 4,700 refused) in 85.7 s release, 231.5 s debug; loaded data 1,000
  steps per seed, seeds 3 to 7 all green in 10–14 s release (debug default 250 steps, about 9 s).
  2 new save tests in `pbi-core` (unit and integration).
### M6 agent editing over MCP (M6.9)

- **What:** `crates/pbi-ops/tests/mcp.rs::agents_edit_and_save_only_inside_write_roots`: an MCP
  server limited to `--allow edit --allow workspace` lists the edit, undo and save tools (not
  `render_page`); an agent edits a project under a read root and one under a write root, saving
  the first fails with `pathDenied` (bytes unchanged, still dirty) and the second writes only
  `tables/Sales.tmdl`. `docs/MCP.md` gains an Editing section (the `edit` tools) and the
  `doc_saveAs` write-root rule; DESKTOP-PLAN M6.9 ticked.
- **Why:** M6.9 and M6 acceptance 11; the commands were already agent-safe in the `edit` category
  (ADR-0012), the end-to-end confinement through MCP was untested.
- **Numbers:** 1 new test; `pbi-ops` MCP tests 10 → 11. No code change.
### M6 calculated table create (M6.5)

- **What:** `pbi-model` gets `CreateTable` (calculated tables only: one calculated partition, no
  measures or hierarchies, a free name, distinct valid column names of the calculated kinds; fresh
  ids for the table, its columns and partition; the inverse is `DeleteTable`, so redo keeps the
  ids). `pbi-session` infers the columns from the expression's result
  (`Session::infer_table_columns`: types from the values, else from the source column) and computes
  a created table in the edit's publication when the data is loaded (`compute_created_tables`,
  recorded as a calculated refresh; restored tables keep their data and record). `pbi-ops` adds
  `model.table.create` and the `createTable` edit: random `lineageTag`s, `isNameInferred`,
  `isDataTypeInferred`, `sourceColumn` from the result as Desktop names it (`Stores[Region]`,
  `Web Sessions[Device]` unquoted, `[Pages]`), sum for
  numeric columns, a calculated partition named after the table.
- **Why:** M6.5 core editing commands: calculated table create (a "Still open" item).
- **Numbers:** 3 new tests (`pbi-model`
  `calculated_tables_are_created_with_fresh_ids_and_deleted_by_undo`;
  `e2e.rs::calculated_table_create_through_the_registry`: typed from the source columns before a
  refresh and computed by it, an `ADDCOLUMNS` table over `'Web Sessions'` typed from its values and
  computed at once, a calculated column on a created table, eight refusals, undo/redo, a group;
  `save.rs::created_table_saves_and_reopens`: the exact new table file, `ref table` appended to
  `model.tmdl`, reopen and refresh, undo saves the original project). Registry 70 → 71 commands.
  GT-6 with Desktop 2.159 (s19: `Regions`, `'Device Pages'`, `'Store Places'`): the first run
  wrote `'Web Sessions'[Device]` quoted and Desktop replaced that column (the one metadata
  difference, caught by the ground-truth test); with Desktop's unquoted form it keeps every column
  as written, its rows equal DashCraft's, and DashCraft matches all 643 cases on the edited model.

### M6 hierarchy create and delete (M6.5)

- **What:** `pbi-model` gets `CreateHierarchy` and `DeleteHierarchy` (exact inverses that keep
  the hierarchy's and levels' ids; refuses names taken by a column, measure or hierarchy of the
  table, no levels, duplicate level names, missing or row-number columns and a column used
  twice). `pbi-session::object_dependents` lists the report filters and visual fields on a
  hierarchy's levels. `pbi-ops` adds `model.hierarchy.create` and `model.hierarchy.delete` and
  the `createHierarchy` and `deleteHierarchy` edits: random `lineageTag`s on the hierarchy and
  each level, saved in place with levels in order and no ordinals, as Desktop writes them.
- **Why:** M6.5 core editing commands: hierarchy create and delete (a "Still open" item; no data
  recomputation needed, hierarchies do not change the engine).
- **Numbers:** 4 new tests (`pbi-model`
  `hierarchies_are_created_and_deleted_with_exact_inverses`; `pbi-session`
  `hierarchy_dependents_are_the_report_fields_on_its_levels`: the Product Detail matrix on
  `Products[Product Hierarchy]`; `e2e.rs::hierarchy_create_and_delete_through_the_registry`;
  `save.rs::created_and_deleted_hierarchies_save_and_reopen`: only `Stores.tmdl` written, the
  exact block where Geography was, reopen). Registry 68 → 70 commands. GT-6 with Desktop 2.159
  (s18: Geography deleted, three hierarchies created, one on a table without any and one with a
  calculated-column level): Desktop opens and refreshes the saved project and lists the
  hierarchies with their levels in order on the right columns; its 643 answers equal the
  committed recordings and DashCraft matches all of them.
### M6 calculated column create (M6.5)

- **What:** `pbi-model` gets `CreateColumn` (calculated columns only; refuses calculation groups,
  invalid names and names taken by a column or measure of the table; inverse `DeleteColumn`).
  `pbi-session` computes a created column at once over the loaded data in the same publication
  as the edit (`created.rs`; redo re-attaches the kept data instead, a table without rows gets
  it at the next refresh) and infers a new column's data type from its values
  (`Session::infer_column_type`). `pbi-ops` adds `model.column.create` and the `createColumn`
  edit: data type inferred unless `dataType` is given, Desktop's defaults (random `lineageTag`,
  sum for numeric columns, `SummarizationSetBy` annotation).
- **Why:** M6.5 core editing commands: column create (the next "Still open" item after deletes).
- **Numbers:** 3 new tests (`pbi-model` `create_column_round_trips_and_checks`;
  `e2e.rs::calculated_column_create_through_the_registry`: typed create before a refresh and the
  refresh computes it, inferred `string` and `int64`, 8 refusals, a blank column with a given
  type, undo/redo, a group of two dependent columns and a measure, refresh after the group;
  `save.rs::created_column_saves_and_reopens`: only `Orders.tmdl` written, the exact block
  before the partition, reopen, undo saves the original project; a document opened with
  `autoRefresh` loads its data before inferring). Registry 67 → 68 commands. GT-6 with Desktop
  2.159 (s17: three created columns, types inferred on the example, saved on a Desktop copy):
  Desktop refreshes the project without an error and lists the same types and summarization,
  and DashCraft's results on the edited example match Desktop's on all 643 recorded cases,
  including every row of the new columns in the `Orders` and `Customers` tables.
- **Still open:** calculated table create, data column delete with M editing, hierarchy create
  and delete; a created column is refused when its DAX fails on a row (Desktop keeps it with an
  error).
### M6 calculated column and table delete (M6.5)

- **What:** `pbi-model` gets `DeleteColumn` (calculated columns only; refuses data, calculated
  table and row-number columns and columns used by a relationship, hierarchy level or sort-by
  column) and `DeleteTable` (cascades the table's relationships and the roles' table permissions
  on it), both with exact inverses that restore everything in place with the same ids.
  `pbi-engine` can detach a stored table or column and attach it again with its data and cached
  encodings (`Storage::detach`/`attach`, `Engine::sync_model_with_edits`). `pbi-session` takes a
  deleted object's data out of the engine and keeps it by object id (`removed.rs`), so the object
  can no longer be queried and undo restores its data without a refresh; refresh results follow;
  `delete_dependents` leaves out the DAX of a deleted table itself. `pbi-ops` adds
  `model.column.delete`, `model.table.delete` and the `deleteColumn`/`deleteTable` edits
  (`dryRun`, dependents, `removed`, warnings).
- **Why:** M6.5 core editing commands: column and table delete. Before the fix in the session,
  a deleted column stayed queryable because the engine kept its stored data.
- **Numbers:** 8 new tests (3 `pbi-model` commands; `pbi-engine` detach/attach; `pbi-session`
  delete dependents and `robustness.rs::deletes_take_the_data_out_and_undo_puts_it_back`;
  `e2e.rs::column_and_table_delete_through_the_registry`: refusals, a deleted column fails in
  DAX and undo gives the same values, a column with its two measures in one group, Stores with
  its 2 relationships and 2 role filters; `save.rs::column_and_table_deletes_save_and_reopen`:
  5 files written, `Stores.tmdl` deleted, reopen without them, undo saves the original project
  byte for byte). Registry 65 → 67 commands. GT-6 with Desktop 2.159 (s16, the same deletes
  saved on a Desktop copy and on the example): Desktop opens the project with 10 tables, and
  DashCraft's results on the edited example match Desktop's on all 643 recorded cases, including
  the 226 measure and 12 RLS cases that now fail in both because Stores is gone.
- **Still open:** table and column create (type inference, recalculation of the new object only),
  data column delete with M editing, hierarchy create and delete; Desktop's own refusals of a
  delete (it may allow deleting a column a relationship uses) not checked.

### M6 relationship update (M6.5) and GT-6 relationship checks

- **What:** `pbi-model` gets `SetRelationshipProperties` (cardinalities, cross-filter and security
  filter directions, active flag; patches only the given properties, exact unchecked inverse) and
  shares the "one active path between two tables" check with creation. `pbi-ops` adds
  `model.relationship.update` and the `updateRelationship` edit; relationship edit results gain
  the relationship's properties. No session change: any relationship change already rebuilds the
  engine's relationship graph.
- **Why:** M6.5 core editing commands, the last relationship part; GT-6 had not yet checked a
  saved relationship edit in Desktop.
- **Numbers:** 3 new tests (`pbi-model` round trip and refusals;
  `e2e.rs::relationship_update_through_the_registry`: Customers one-direction changes a
  cross-filtered count, activation refused alone and accepted as a swap in one group, which gives
  `Shipped Sales` through the active Ship Date, 4 refusals, undo restores everything;
  `save.rs::relationship_updates_save_and_reopen`: only `relationships.tmdl`, only the changed
  properties written, reopen equal, undo saves the original bytes). Registry 64 → 65 commands.
  GT-6 with Desktop 2.159 ([reference/groundtruth](../reference/groundtruth/README.md#writer-checks-gt-6-desktop-opens-dashcrafts-output)):
  delete and recreate (s13) identical on 642 of 643 recorded cases, the last one the same
  relationship rows in another order; four updates (s14) change 196 of 601 measure cases in Desktop, and
  DashCraft's results on the edited example match Desktop's on all 643 cases; security filtering
  in both directions with a one-direction cross filter (s15) is refused by Desktop with the rule
  DashCraft applies.
- **Still open:** table, column and hierarchy create and delete; a committed edited-model ground
  truth suite (s14 ran from a scratch reference root).

### M6 relationship create and delete (M6.5)

- **What:** `pbi-model` gets `CreateRelationship` and `DeleteRelationship` (exact inverses; a
  deleted relationship is restored in place with its id; checks for names, columns, one table,
  duplicate column pairs and a second active path between two tables). `pbi-session` finds a
  relationship's dependents (DAX naming both ends in `USERELATIONSHIP`/`CROSSFILTER`; unparsable
  DAX mentioning both is a warning) and names new relationships with the identifier generator.
  `pbi-ops` adds `model.relationship.create`/`delete`, the `createRelationship`/
  `deleteRelationship` edits, relationship ids in `model.relationships` and
  `model.dependencies`. `pbi-tmdl::write_model_preserving` keeps the text of every unchanged
  top-level object in an edited file (relationships, expressions, …), checked by a reparse.
- **Why:** M6.5 core editing commands, the relationship part; the save test showed that the
  first edit to `relationships.tmdl` rewrote every other relationship canonically (Acme's
  spelled-out `toCardinality: one` was dropped).
- **Numbers:** 6 new tests (3 `pbi-model` command tests, 1 `pbi-session` dependents test,
  `e2e.rs::relationship_create_and_delete_through_the_registry`: Store filtering off and on
  through delete, undo, recreate and a grouped edit, the Ship Date dependent, 9 refusals, a
  failing group and the `ENG002` warning; `save.rs::relationship_edits_save_and_reopen`: only
  `relationships.tmdl` written, GUID name, reopen, undo saves the original bytes; plus a
  `pbi-tmdl` writer unit test). Registry 62 → 64 commands.
- **Still open:** relationship update (cardinality, direction, activation), table, column and
  hierarchy create and delete; a GT-6 Desktop check of a saved relationship edit.

### M6 `doc/changed` notifications (M6.3, ADR-0012 §5)

- **What:** `pbi-ops` gets `DocChangedEvent` (document, command, revision, dirty flag,
  `ObjectChange`s of kind added, changed, renamed or removed, the new path after Save As) and a
  per-request sink on `Ctx` (`with_doc_changed`), inherited by `commands.batch` steps. Every
  committed edit command, `doc.undo`/`doc.redo`, a save that clears the dirty flag and
  `doc.saveAs` publish one; no-op, failed and dry-run edits publish none. `serve` sends them as
  `doc/changed` notifications through the response outbox before the response (also for
  requests without an id); `mcp` sends them as `notifications/message` at level `info` with
  `data.event: "doc/changed"` (MCP has no document-change notification, and custom methods
  break strict clients), subject to the client's log level.
- **Why:** the last open part of M6.3; editors, agents and the app (M6.8) need to know what an
  edit changed without polling `doc.history`.
- **Numbers:** 2 new tests (`rpc.rs::committed_edits_send_doc_changed_before_the_response`:
  create, no-op, failure, rename, a batch with a failing step, an undo notification, two saves;
  `mcp.rs::committed_edits_are_logged_as_doc_changed`); `pbi-ops` tests 78 passed, 0 failed.
  M6.3 is ticked.
- **Still open:** the app's `ops_execute` adapter does not forward the events yet (M6.8).

### M6 lineage tags for new objects (ADR-0014 §5)

- **What:** `pbi-session` gets an injectable `IdentifierGenerator` (`SessionOptions::identifiers`):
  `RandomIdentifiers` (version 4 GUIDs through `uuid`, already in the tree through DataFusion;
  now a workspace dependency) by default, `SequentialIdentifiers` for tests.
  `Session::new_lineage_tag` returns a tag not in use in the model, or none when the model has no
  lineage tags at all (no format upgrade). `model.measure.create` and the `createMeasure` edit of
  `doc.applyEdits` put it in the new measure before the command is built, so undo, redo, saves and
  a reopen keep it.
- **Why:** M6.6 remainder and ADR-0014 §5: Desktop gives every object a `lineageTag`; DashCraft's
  new measures had none.
- **Numbers:** 4 new tests (`pbi-session` unit tests for both generators; `pbi-ops/tests/save.rs`
  `new_measures_get_lineage_tags_from_the_injected_generator` and
  `lineage_tags_are_random_and_only_where_the_model_uses_them`); `pbi-ops` and `pbi-session`
  tests: 165 passed, 0 failed. GT-6 with Desktop 2.159: Desktop reads both generated tags back
  unchanged (`INFO.MEASURES()`), `acme-measures` 601/601 and `acme-calcgroup-rls` 26/26 identical
  to the committed recordings, `acme-metadata` differs only by the two added measures.
- **Still open:** tags for tables, columns, hierarchies and relationships come with their create
  commands (M6.5).

### M6 Save As: `doc.saveAs` writes a new PBIP project from any source

- **What:**
  - `pbi-core::save_as_project` writes the current document (`edited_document`: the last saved
    state with the edits, renames checked against the reports) with the full PBIP writer into a
    new folder (`safe_path`, atomic writes, `PartialSave` on a failure part-way), reads it back
    and makes that the new save baseline with the session's document, so object ids, undo
    history and later in-place saves all carry on. TMSL shadow properties are stripped from a
    PBIT or `model.bim` source's model (otherwise a no-op save afterwards would rewrite files).
  - `pbi-session::Session::save_as` and `edited_opened`; `pbi-ops` adds `doc.saveAs` (write
    root, empty folder unless `overwrite`, warnings for data not carried over) and moves the
    workspace entry to the new `.pbip`. `convert.pbip` and `convert.pbit` write the edited
    document instead of refusing a dirty one.
- **Why:** M6.6 (ADR-0013): a PBIX, PBIT or `model.bim` could be edited but not saved.
- **Still open:** `lineageTag` for new objects (ADR-0014), Save As PBIT keeps going through
  `convert.pbit` (no re-association), object origins keep the old source locations.
- **Numbers:**
  - The catalog grows from 61 to 62 core commands.
  - New tests: `pbi-core` 3 (`save_as_writes_the_edited_project_and_later_saves_go_there`,
    `samples_save_as_pbip_with_an_equal_structure` on all 4 committed samples,
    `legacy_layout_report_changes_are_refused`), `pbi-ops` 3 (`save.rs`: the synthetic Mini project and
    the Revenue Opportunities PBIX; `e2e.rs::save_as_project_keeps_the_expected_values`),
    and Save As cases added to the model-folder, path-policy, conversion and `Send` tests.
  - Acceptance criteria 5 (structure of every sample after Save As) and the PBIP half of 6
    (Acme saved as, refreshed through the blob map: every `expected.json` value) pass.
  - GT-6 with Desktop 2.159: Acme as a PBIT, edited and saved as a PBIP, opens and refreshes in
    Desktop and records identically to the edited PBIP saved in place (643 of 643 cases;
    `reference/groundtruth/README.md`).

### M6 save: `doc.save` writes edits into the opened PBIP project

- **What:**
  - `pbi-core::save_in_place` compares the PBIP files written for the last saved state with those
    for the current document and writes only the files that differ, each through a temporary
    file and a rename. A `ProjectFingerprint` of every project file (taken at open and after each
    save) turns files changed on disk into `CoreError::Conflict`; `overwrite` saves anyway. A
    failure part-way is `CoreError::PartialSave` with the written and failed files.
  - Renames move a table's `.tmdl` file (case-only renames too) and are applied to the report
    JSON (`queryRef`, `nativeQueryRef`, filters, bookmarks) by editing the JSON values, not by
    re-serializing; visual moves patch only the `position` numbers. Report changes it cannot
    write (and any change to a legacy `report.json` report) refuse the save.
  - `pbi-session::Session::save` runs it off the async runtime and advances the saved revision
    only when every write succeeded. `pbi-ops` adds `doc.save` (`overwrite`, write-root check)
    and the `conflict` error code (JSON-RPC -32008, exit code 1); the app shows it as "Changed on
    disk".
  - Two fixes found by the save tests: the source-preserving TMDL writer dropped a single `ref
    table` line (so a one-table rename could not reach `model.tmdl`), and a column rename left
    the default aggregation label (`Sum of Amount`) behind, which LINT003 reported.
- **Why:** M6.6 (ADR-0013, ADR-0014): edits could not leave the process.
- **Still open:** `doc.saveAs` (PBIP from PBIX, PBIT and `model.bim`; conversions still refuse
  dirty documents), `lineageTag` generation for new objects, report-level measures
  (`reportExtensions.json`) in renames, the `PBI_QueryOrder` annotation after a table rename,
  non-English aggregation labels.
- **Numbers:**
  - The catalog grows from 60 to 61 core commands.
  - New tests: `pbi-core` 8 integration (`tests/save_in_place.rs`, on a copy of Acme Outfitters)
    and 2 unit, `pbi-ops` 3 end-to-end (`tests/save.rs`) plus a `pathDenied` case, one each in
    `pbi-tmdl` and `pbi-model`.
  - Acceptance criteria 1 (a no-op save of Acme writes nothing), 2 (a measure edit changes only
    its line in `Orders.tmdl`; undo and save restore the bytes) and the save half of 7 (edit,
    save, reopen in a second workspace, undo, save the original bytes) pass.
  - Desktop ground truth unchanged: 2,241 of 2,242 equal, 1 ledger entry.
  - Desktop writer check (GT-6, Desktop 2.159, `reference/groundtruth/README.md`): a batch that
    renames `Orders[Line Amount]`, updates and creates measures, sets a description and moves a
    visual, then saves, wrote 3 files; Desktop opened the result without a repair, and its
    recordings match the committed ones on all 601 measure and 26 calculation-group/RLS cases.
    The 5 differing metadata and table cases differ only by the edits (same 3,900 Orders rows).
- **Commits:** `a8d0411` (feature), plus the GT-6 notes.

### CI: macOS jobs on `macos-15`

- **What:** `ci.yml` (`rust`, `app`) and `release.yml` (`bundle`, CLI archives) run on `macos-15`
  instead of `macos-14`; `docs/ci.md` and `docs/packaging.md` follow.
- **Why:** GitHub retired the macOS 14 runner image on 2026-11-02. Since then the macOS jobs were
  cancelled before their first step (`The configuration 'macos-14-arm64-us-default' is not
  supported`), so CI on `main` reported "cancelled" from #19 onwards. Binaries keep rustc's
  default deployment targets (none is pinned), so the minimum macOS version does not change.

## 2026-11-05

### M6 measure create, update and delete, and object dependents

- **What:**
  - `pbi-model` gains `CreateMeasure`, `DeleteMeasure` (its inverse restores the measure in place
    with its id) and `SetMeasureProperties` (patches only the given fields). Measure names are
    checked by one shared `check_measure_name`. Undo never rewinds the id generator, so ids are
    never reused.
  - `pbi-session::object_dependents` lists what refers to a table, column or measure: DAX
    (through the rename planner in probe mode), relationships, hierarchy levels, sort-by
    columns, role permissions, and report, page and visual fields and filters.
    `dax_syntax_error` checks an expression.
  - `pbi-ops` adds `model.measure.create`, `model.measure.update` and `model.measure.delete`
    (`dryRun` lists the dependents only), plus the `doc.applyEdits` variants `createMeasure`,
    `updateMeasure` and `deleteMeasure`. DAX that does not parse is kept, with a warning.
  - `model.dependencies` (read-only, agent-safe) lists the dependents of any table, column or
    measure.
- **Why:** M6.5 progress: measure create and delete were the first create/delete gap in
  [GAPS](GAPS.md).
- **Still open:** table, column, hierarchy and relationship create and delete; `lineageTag` for
  new measures (assigned at save, ADR-0014); save; notifications; recalculation.
- **Numbers:**
  - The catalog grows from 56 to 60 core commands.
  - `cargo test -p pbi-ops`: 68 tests, including 10 end-to-end.
  - `pbi-model`: 63 library tests. `pbi-session`: 43 library tests.
  - Full workspace gate (branch `feat/m6-editing`): `cargo clippy --all-targets --locked -D
    warnings` clean; `cargo test --locked`: 1,289 passed, 0 failed, 2 ignored. `Session::document()`
    now returns an `Arc` snapshot, so pbi-render test helpers and the `perf_render` example hold
    the snapshot instead of borrowing from it.
  - Desktop ground truth unchanged: 2,242 recorded queries in 11 corpora, 2,241 equal, 1 in the
    ledger, 0 new. The edit commands themselves are not compared with Desktop yet (that needs save,
    M6.6).
  - The `docs/CLI.md` editing example (create, query, rename dry run, undo, history) runs on the
    Acme Outfitters example.

### M6 rename, description and visual position commands

- **What:**
  - `pbi-dax::rename` rewrites table, column and measure references at token level and keeps
    formatting and comments.
  - `pbi-engine` renames stored tables and columns without reloading them.
  - `pbi-model::History` gains checked edits (`CommandError::Rejected`).
  - `pbi-session::edit` (`RenameObject`, `preview_rename`) rewrites every DAX location of the
    model and its derived columns. It prepares the new model and engine, then commits both in one
    step.
  - Report-only edits (visual moves) keep the engine, the session model and the canvas cache.
  - `pbi-ops` adds four commands: `model.object.rename` (with `dryRun`),
    `model.object.setDescription`, `report.visual.move` and `report.visual.resize`. It also adds
    the `doc.applyEdits` variants `renameObject` and `setVisualPosition`.
- **Why:** M6.5 and M6.7 progress. Acceptance criterion 4 passes: renaming
  `Orders[Line Amount]` rewrites every DAX reference, and all values of `expected.json` still hold
  before and after a refresh.
- **Still open:**
  - M references are warned about, not rewritten.
  - KPI and detail-rows expressions and report-level measures are not rewritten.
  - Measure edits do not recompute dependent columns.
  - Visual groups cannot be moved.
  - There is no save or writer sync yet.
- **Numbers:**
  - The catalog grows from 52 to 56 core commands.
  - `cargo test -p pbi-ops`: 67 tests, including 9 end-to-end.
  - `pbi-session`: 41 library tests and 12 robustness tests.

### M6 session and registry edit slice

- **What:** `pbi-session` now publishes command, undo and redo changes into its opened document,
  engine model and session model while preserving active derived columns; `pbi-ops` exposes
  `model.setMeasureExpression`, atomic grouped `doc.applyEdits` and document history commands.
  Measure inspection returns stable object IDs, and the generated command catalog is current.
  DAX query, single-measure and all-measures outputs include the revision captured alongside
  their engine snapshot and model. Dirty documents require explicit discard to close, and
  conversion commands refuse unsaved edits while their writer sources remain unsynchronized.
- **Why:** Establishes the first M6.2/M6.3 runtime path and the first M6.5 editing command. The
  writer-source revision, remaining edit commands, save path, app UI and change notifications are
  still open.
- **Numbers:** `cargo test -p pbi-session` (79 tests), `cargo test -p pbi-ops` (65 tests);
  registry integration covers edit, no-op, one-step grouped undo/redo and query revision
  reporting. The catalog now has 52 core commands.

### M6 transactional history foundation

- **What:** `pbi-model::History` now applies commands against a staged document copy, so failed
  grouped edits cannot publish partial changes. Changed edits, undo and redo advance a monotonic
  revision; no-ops preserve redo and return `changed: false`; dirty state follows the current
  content identity. Added status-bearing operation results.
- **Why:** First runtime increment toward M6.2–M6.3, following the accepted revision and
  transaction contract in ADR-0012. Registry ownership, a unified session/writer revision and
  the rest of M6 remain open.
- **Numbers:** `cargo test -p pbi-model` (58 tests) and crate clippy pass.

### M6.1 architecture decisions

- **What:** Accepted ADR-0012 through ADR-0015 for revisioned document state, save conflicts and
  recovery, the serialization contract and identifiers, and accessibility verification.
  Corrected the Desktop plan's provisional ADR numbering so it no longer collides with accepted
  ADR-0010 (DashCraft naming) and ADR-0011 (Desktop ground truth).
- **Why:** M6 is the next Roadmap milestone and addresses the 0-scored GAPS rows for registry
  editing and app editing; M6.1 must settle the state, save and verification contracts before
  implementation.
- **Numbers:** Four decision records.

### Field-parameter composite keys

- **What:** `pbi-model` `Column::group_by_columns()` reads `relatedColumnDetails` (TMDL
  `groupByColumn`, TOM JSON `groupByColumns`); `pbi-vertipaq` fills it from the
  `RelatedColumnDetails`/`GroupByColumn` metadata tables; the TMDL and TMSL writers convert
  between the two shapes; `pbi-dax` raises Desktop's "part of composite key" error when such a
  column is aggregated alone (and the storage-engine fast path falls back to that error).
- **Why:** The last fixable deviation-ledger entry (`samples-corporate-spend`
  `column/toggle-for-*`).
- **Numbers:** `samples-corporate-spend` 79/79 equal to Desktop without a ledger entry; ledger
  2 → 1. The remaining entry (`format` `measure/sales-scaled`, by design) is the 15th digit of a
  double sum: adding Orders[Line Amount] in Desktop's own storage row order reproduces its
  …003 exactly, the CSV order gives …4999999986 and DashCraft's per-dictionary-value sum …001, so
  matching would mean reproducing VertiPaq's row-reordering heuristic.

### DAX context semantics from the ground-truth ledger

- **What:** `pbi-dax` gains per-iteration `ALLSELECTED` shadow contexts (`context::Shadow`,
  resolved lazily; `SUMMARIZECOLUMNS` rows and `EvalContext::with_allselected` set fixed ones), the
  table form of `ALLSELECTED` and the implied relation of the window functions keep only the
  shadow's filters on their scope, `KEEPFILTERS` on an iterator's table (context transition
  intersects), and Desktop's errors for `KEEPFILTERS`/`IGNORE` outside their valid positions and
  for a many-to-one-side-only `CROSSFILTER`. 30 new `functions.rs` cases, recorded in Desktop.
- **Why:** The 4 non-trivial entries of the deviation ledger (1 bug, 3 lenient) and the GAPS DAX
  row "`ALLSELECTED` shadow contexts".
- **Numbers:** `dax-functions` 522 → 552 cases, all equal to Desktop; ledger 6 → 2 entries (left:
  float summation order in one `FORMAT` case, by design; the field-parameter composite key of one
  MIT sample). GAPS DAX 3.8 → 3.9.

### Power BI Desktop ground truth (ADR-0011)

- **What:** A one-to-one oracle for computed values. `scripts/groundtruth/` records DAX query
  corpora (`gen_corpus.py`) against Power BI Desktop 2.159's local engine over ADOMD.NET
  (`Record-GroundTruth.ps1`, black-box); `reference/groundtruth/` commits corpora, recordings,
  the deviation ledger and the generated `dax-lab` fixture (`gen_dax_lab.py`, the models of
  `functions.rs`); `crates/pbi-session/tests/groundtruth.rs` compares value by value;
  `cargo xtask groundtruth [--check]` reports status. Writer check (GT-6): DashCraft's PBIP and
  PBIT opened in Desktop, re-recorded and compared (`compare_recordings.py`). New lint rule
  `LINT018`; M `List.Dates` and siblings.
- **Why:** Every test so far encoded our own reading of Power BI; ROADMAP
  `m4-windows-groundtruth` (GT-2, GT-6), DESKTOP-PLAN M13.5, the GAPS "differential testing" row
  (score 0). Done before new features, at the owner's request.
- **Numbers:** 11 suites, 2,212 cases (601 Acme measures, 747 `FORMAT`, 522 DAX function
  cases, 286 on three MIT samples, …), all equal or ledgered: 6 ledger entries (1 bug: the
  implied `ALLSELECTED` of `OFFSET`/`WINDOW`; 4 lenient; 1 float summation order), 29 volatile
  cases. 22 findings: 9 DashCraft bug classes fixed (BLANK logic, `FORMAT` rules, `MEDIAN` over
  dates, `List.Dates`, blank rows of inactive relationships, Text↔Number keys,
  `COUNTBLANK`/`DISTINCTCOUNT` and the blank row, text case variants, out-of-range `FORMAT`
  dates), 2 PBIT writer bugs fixed (`QueriesSettings` without `Version`, missing level ordinals:
  Desktop could not open our PBIT), 2 Acme model errors fixed (static plus dynamic format string,
  now `LINT018`; the reserved name `Catalog`), 6 ledger entries, 1 adapter difference
  (`INFO.VIEW.RELATIONSHIPS` lists one-to-one relationships twice), `TODAY()` calculated columns
  marked volatile, and 1 Desktop behaviour documented (template import resets a custom date
  format).
  PBIP written by DashCraft: 643/643 equal in Desktop; PBIT: 642/643. Two Acme render snapshots
  gain the "(Blank)" member Desktop shows. GAPS DAX 3.3 → 3.8.
- **Open:** Desktop's own visual queries (Performance analyzer export) and golden images need
  manual GUI steps ([reference/groundtruth/README.md](../reference/groundtruth/README.md#manual-sessions-not-yet-recorded));
  the `ALLSELECTED` shadow-context bug; GT-1, GT-4 and GT-5.

## 2026-11-04

### CI build reuse, Windows linking and test scheduling

- **What:** Added tested conservative frontend-only job selection, workspace-only compiler
  caching alongside existing dependency caches, trusted-PR dependency-cache saves, bundled
  Windows LLD with debug symbols disabled, and nextest with separate doctests. App checks
  remain on all three platforms; Rust changes still run the complete matrix and perf jobs.
- **Why:** PR #16 took about 34 minutes versus 11 for its identical merged tree with warmer
  caches. Windows spent 24m16s compiling/linking tests and about four minutes executing them.
- **Numbers:** Six change-selection regression tests; existing assertions, ignored-test policy,
  performance budgets and golden thresholds are unchanged. CI run `41927081220`, attempts 1/2
  on `d71dcc1`, passed all ten jobs both times: workflow 37m28s → 7m02s; Windows Rust
  37m14s → 6m46s, test compilation 25m46s → 1m45s. All 1,228 Windows tests and twelve
  doctests passed; two doctests remain ignored. APT was uncached and varied 10m12s → 23s:
  slow package downloads remain open. Initial cache migration can still require a full build;
  these runs demonstrate warm reuse, not a controlled old/new benchmark. Commits `b1c69b0`,
  `d71dcc1`; details and all-platform timings in [CI](ci.md#build-reuse-and-test-execution).

### Dependabot PR #16: SQLite serialization compatibility

- **What:** The two synthetic SQLite fixture builders in `pbi-vertipaq` use mutable
  connections for rusqlite 0.41.1's `serialize` API. Regenerated `THIRD_PARTY_NOTICES.md`
  for rusqlite 0.41.1 and libsqlite3-sys 0.39.1, retaining the other dependency updates.
- **Why:** All three Rust CI jobs failed with E0596 at these helpers after the dependency
  update. Production readers and existing metadata/VertiPaq assertions are unchanged.
- **Numbers:** Two binding changes fix the two compiler errors; existing tests exercise both
  fixture builders. Full cross-platform CI validates the combined head before any merge.

### Dependabot PR #14: paired SVG renderer update

- **What:** Updated resvg and usvg together from 0.48.1 to 0.49.0 and regenerated
  `THIRD_PARTY_NOTICES.md`, retaining merged PRs #13, #15 and #17.
- **Why:** Upstream clipping and text-layout fixes; the existing bundled-font, offline image
  resolver, deterministic PNG and snapshot checks stay unchanged.
- **Numbers:** Two renderer versions updated. The original PR passed all 10 CI jobs; the
  refreshed combined head is checked before merging. Optional image-level review is deferred;
  CI has no optional Power BI golden images, so it cannot establish golden SSIM.

### Dependabot PR #15: XML, ZIP and dialog maintenance updates

- **What:** `Cargo.lock` updates roxmltree 0.21.1 to 0.21.2, zip 9.0.5 to 9.2.2 and
  tauri-plugin-dialog 2.8.3 to 2.8.4, including their transitive changes; regenerated
  `THIRD_PARTY_NOTICES.md`. Based on the refreshed PR #13 head so both CI runs can run
  concurrently while checking the combined dependency graph.
- **Why:** The XML patch avoids stack overflow on deeply nested elements; the ZIP and dialog
  updates include upstream maintenance fixes. Existing container limits and tests stay unchanged.
- **Numbers:** Three direct updates; Arrow/Parquet 59.3.2 and DataFusion 55.2.0 are retained.
  The original PR passed all 10 CI jobs; the combined head is checked again before merging.

### Dependabot PR #13: Arrow and Parquet maintenance update

- **What:** `Cargo.lock` updates the Arrow/Parquet family from 59.3.1 to 59.3.2; regenerated
  `THIRD_PARTY_NOTICES.md`. Integrated current `main`, retaining the financial-function fixes,
  dual licensing and non-yanked executor dependency.
- **Why:** Upstream maintenance fixes cover IPC validity buffers, array offsets, buffer handling
  and Parquet decoding without crossing the Arrow major supported by DataFusion.
- **Numbers:** 15 crate versions updated; DataFusion stays at 55.2.0. The original PR passed all
  10 CI jobs; the refreshed head is checked again before merging.

### PR #17 CI: unsupported-function fixture and yanked dependency

- **What:** The session robustness fixture uses `UNSUPPORTED_TEST_FUNCTION()` instead of
  the now-supported `PMT`, preserving the typed-error and skipped-dependant assertions.
  `Cargo.lock` updates only `async-executor` 1.14.0 → 1.14.1; regenerated `THIRD_PARTY_NOTICES.md`.
- **Why:** The first approved full CI run exposed the stale fixture and a dependency yanked
  on November 2. Neither check is weakened or suppressed.
- **Numbers:** The session test fails before the fixture update; all four `cargo deny` checks
  pass with the patched lockfile. No other dependency version changes.

### PR #17 second review: DAX compatibility and financial numerical stability

- **Commit:** `87cc931`.
- **What:** `pbi-dax` rounds payment types before validating 0/1 and rejects non-finite or
  below-one `nper` in `PMT`/`PV`/`FV`, matching the documented DAX bounds. `PMT`/`PV`
  discount positive-rate cash flows rather than overflowing an intermediate growth factor.
  `NPER` uses separate logarithms away from a ratio of 1, preserving valid small positive
  ratios that the earlier `ln_1p`-only fix rounded to zero.
- **Why:** Second review reproduced four failures, including an `NPER` regression from
  `6fd1f3b`; the DAX reference specifies rounding and period bounds that differ from Excel.
- **Numbers:** Four new regression tests fail before the fixes and pass afterward; they cover
  rounding boundaries, invalid periods, small growth ratios, long horizons and nonzero future values.

### DAX financial functions; MIT OR Apache-2.0 (PR #17)

- **What:** `pbi-dax` `eval/functions/financial.rs`: `PMT`, `PV`, `FV`, `NPER` (`type` 0/1, `rate = 0`
  limits, `rate <= -1` and `type` validation). `(1 + rate)^nper` and the annuity factor go through
  `ln_1p`/`exp_m1`, and `NPER` through `ln_1p` of the ratio's offset from 1, so tiny non-zero rates
  (`1.0 + rate == 1.0`) match the zero-rate limits instead of failing or returning 0. Licence: `MIT OR
  Apache-2.0` (`LICENSE` → `LICENSE-MIT`, new `LICENSE-APACHE`, workspace and fuzz manifests, NOTICE,
  README, About page); the app bundles both files under `licenses/` (`tauri.conf.json` still pointed
  at the removed `LICENSE`, which broke the `dashcraft-app` build script).
- **Why:** GAPS "Function library breadth" (financial functions missing).
- **Numbers:** 294 → 298 DAX functions (275 supported, 23 partial); `financial_functions` covers
  mortgage, savings, annuity due, zero and tiny (±1e-20, 1e-12) rates and invalid arguments; the
  never-panic sweep includes the four functions. Open: `XIRR`, `XNPV` and the other financial functions.

## 2026-10-26

### App: load data on open as Power BI Desktop does

- **What:** `dashcraft-app` `DocumentSummary.onOpen` (`none` / `embedded` / `cache` / `query`,
  computed in `document_views`); `App.svelte` starts `data.refresh` from it: PBIX/ABF/Power Pivot
  embedded data (source `cache`, quiet, no cache banner), PBIP `.pbi/cache.abf` (unchanged), PBIT
  refresh from the source with a banner about the saved parameter values. PBIP without a cache,
  `.bim`, TMDL folders and remote models stay empty until Refresh. Test
  `on_open_loads_what_desktop_loads` (PBIX, PBIT, semantic model with and without a cache).
- **Why:** a PBIX opened empty until Refresh, unlike Desktop, which shows the data saved in it.
- **Numbers:** `dashcraft-app` tests 29 → 30; Revenue Opportunities.pbix loads 8 tables on open.
  Open: Desktop's "Enter parameters" prompt for templates (no parameter-editing command yet).
- **CI:** `cargo deny check advisories` failed on main for RUSTSEC-2026-0391, -0398 and -0403
  (zstd 0.13.3 / zstd-safe 7.3.0 via arrow-ipc and parquet 59.3; fixes only in zstd 0.14.3 /
  zstd-safe 8.2, out of reach under DataFusion 55.2). None is reachable (bulk API only, no
  `seekable` or `legacy` feature): ignored in `deny.toml` with reasons, to drop when Arrow
  accepts zstd 0.14.

## 2026-10-25

### DashCraft everywhere: `pbiview` removed from code and current docs

- **What:** [ADR-0010](adr/0010-dashcraft-everywhere.md) supersedes ADR-0009 §2/§4/§5. Removed the
  `pbiview` alias binary (`src/bin/pbiview.rs`, its test, the release smoke test and archive
  copy) and the `PBIVIEW_APP`, `PBIVIEW_BLOB_MAP`, `PBIVIEW_CONFIG_DIR` and `PBIVIEW_AI_API_KEY`
  fallbacks (CLI `open`, app blob map and AI settings, `pbi-ai` settings and key lookup), plus the
  legacy `pbiview-app` / `pbiview.app` lookup in `dashcraft open`. Renamed `crates/pbiview-cli` →
  `crates/dashcraft-cli` (`dashcraft_cli`), `pbiview-app` → `dashcraft-app` (`dashcraft_app_lib`),
  `pbiview-fuzz` → `dashcraft-fuzz`; `PBIVIEW_REFERENCE`/`BLESS`/`TEST_RECORD`/`ATTEST` →
  `DASHCRAFT_*`; `pbiview.*` export metadata keys and annotations → `dashcraft.*`; test helpers,
  temp-folder prefixes and the release heredoc marker. Current docs, `NOTICE`, AGENTS.md and the
  Copilot notes updated; CHANGELOG history, this log, ADR-0001 to 0009 and research notes keep
  the old name.
- **Why:** the owner asked to drop the old name: v0.2.0 is the first public release, so no user
  depends on the aliases.
- **Numbers:** 705 `pbiview` mentions in 121 files → 0 outside history files.

## 2026-10-24

### CI fix: app clippy on Linux and Windows; Dependabot majors

- **What:** `PendingOpen::set` (`app/src-tauri/src/lib.rs`) is compiled only on macOS/iOS and in
  tests, its only callers, so `dead_code` no longer fails `cargo clippy -p pbiview-app` on Linux and
  Windows. `.github/dependabot.yml` ignores arrow/parquet majors (DataFusion 55.2 is on arrow 59;
  the arrow 60 PR could not build) and TypeScript majors (`svelte-check` 4.7 peers on TS ≤ 6).
  `DirContainer` sorts its skipped entries by path like its entries: they came in `readdir`
  order, so `dir_symlinks_are_skipped_and_swaps_are_refused` failed at random on ext4.
  A root `.gitattributes` (`* text=auto eol=lf`; the CRLF fuzz seed and Microsoft's sample
  licence kept as committed; binary formats marked) gives Windows checkouts LF: the Windows
  runner checked out CRLF, which failed 13 tests in 8 targets (byte-identical TMDL/TMSL
  round-trips, the `COMMANDS.md`/`AI.md`/`ops.gen.ts` freshness checks, fixture-text edits).
- **Why:** `main` CI was red (App jobs on ubuntu-latest and windows-latest; the symlink test at
  random on Rust ubuntu-latest; Rust windows-latest from CRLF checkouts), and so was every
  Dependabot PR.

### MIT License and publication

- **What:** the project is licensed under MIT (`LICENSE`; `license = "MIT"` in the workspace and
  fuzz manifests; NOTICE, README, the About page and the installed `licenses/LICENSE`); the
  repository URL is `https://github.com/Jxck-S/dashcraft`; golden rule 17 now says the repository is
  public and every push is reviewed for internal data.
- **Why:** the owner chose MIT (the *Craft projects use MIT OR Apache-2.0) and publishes the source.

### README restructure with app screenshots

- **What:** `README.md` rewritten to a short front page (336 → 205 lines): icon, tagline, badges,
  a hero screenshot, four highlights, a screenshot grid (report interaction, Table, Model and DAX
  query views), agents, internals, get started, status, a documentation index. Five screenshots
  of the app on the synthetic Acme Outfitters example in `docs/images/` (PNG, about 600 KB in all).
  The detail moved: features, the format and visual matrices and DAX/M coverage to the new
  `docs/FEATURES.md`; build, gates and test-data rules to the new `docs/DEVELOPMENT.md`; the
  security posture to the new `docs/SECURITY.md`; releases and the v1 acceptance criteria to
  `docs/ROADMAP.md`. The gaps, milestone, performance, CLI and architecture tables were
  duplicates of `GAPS.md`, `DESKTOP-PLAN.md`, `perf.md`, `CLI.md` and `ARCHITECTURE.md` and are
  now links. Links into the old README sections (`GAPS.md`, `VISUALS.md`, `AGENTS.md`) updated.
- **Why:** the README had grown into a reference manual; the owner asked for a shorter front page
  organized like the PhotoCraft README, with a screenshot of the app.

### Release: arm64 installers, rpm, manual release with version override

- **What:** `.github/workflows/release.yml`: a manual run (`workflow_dispatch`) now releases
  the version in `Cargo.toml` or a `version` override (e.g. `0.3.0-rc.1`, marked pre-release),
  creates the tag `v<version>` on the selected commit and the draft release; `dry_run` keeps
  the old build-only behaviour. New targets on native Arm64 runners: Windows arm64 (NSIS) on
  `windows-11-arm`, Linux arm64 (AppImage, deb, rpm) on `ubuntu-22.04-arm`; rpm for Linux x64;
  CLI archives and SBOMs for both arm64 targets (bundle and CLI matrices 4 → 6).
  New `scripts/set-version.sh` sets the version in `Cargo.toml`, `Cargo.lock` and the npm
  manifests (byte-identical when the version is unchanged); the workflow uses it for an override.
  `docs/packaging.md`, `docs/ci.md` updated.
- **Why:** the owner asked for installers on the platforms PhotoCraft ships (its shared release
  workflow builds Windows x64/x86/arm64, Linux x86_64/aarch64 with rpm, Flatpak and more) and for
  a manual release trigger with a version override for release candidates. Kept: two thin macOS
  builds instead of a universal one (documented choice). Not added: Windows x86, riscv64,
  Flatpak, Arch, FreeBSD.
- **Numbers:** `actionlint` clean. Not yet run on GitHub: the first dry run will confirm the
  Arm64 runners, the arm64 AppImage and the rpm file names.

### Desktop milestone plan and README refresh

- **What:** new [DESKTOP-PLAN.md](DESKTOP-PLAN.md): 26 milestones (M6 to M31; M27 to M30
  optional) from the viewer to a full Power BI Desktop equivalent, each with numbered steps,
  crates and registry commands, acceptance criteria on the Acme Outfitters example and the
  Microsoft samples, tests, dependencies, blockers and size; a Mermaid dependency graph, a
  summary table, 18 proposed ADRs (0010 to 0027), cross-cutting workstreams (ground truth,
  performance, security, accessibility), an output contract for canonical writers and explicit
  non-goals. ROADMAP "Next" items point at their plan steps. README rewritten for the current
  state, without emoji, with a milestone summary.
- **Why:** the owner asked for the full flow to a Power BI Desktop copy as a plan before more
  implementation.
- **Numbers:** a first draft (17 milestones) was reviewed (8 high, 8 medium, 2 low findings: one
  revisioned document state for edits, queries and saves; the Power Query track no longer waits
  for DAX engine parity; file-format verification depends on report authoring; broad milestones
  split; measurable coverage against pinned inventories; accessibility criteria in every UI
  milestone; sandbox, network and PBIX-writing gates tightened). Docs synced: 47 registry
  commands, 349 M library names, 294 DAX functions, perf numbers from `perf/baseline.json`.
- **Open:** the plan's open questions for the owner (committing Desktop-produced output from the
  synthetic example, the Windows ground-truth machine, PBIX writing, optional milestones,
  network exceptions for update checks and local files, versioning, pilot locale, map data).

## 2026-10-23

### Render verification without goldens, fixes and docs alignment

- **What:** fixtures are the synthetic Acme Outfitters example (generator
  `scripts/examples/gen_acme.py`, checker `scripts/examples/check_acme.py`) and MIT Microsoft
  sample reports (larger ones through `scripts/fetch-samples.sh`). No golden images are committed:
  `crates/pbi-render/tests/golden.rs` compares a page only when
  `reference/golden/<example>/<report>/<page>.png` exists locally (default SSIM threshold 0.85 per
  region and page, no exceptions). Rendering regressions are caught by `insta` render snapshots of
  every Acme page (`render_snapshots.rs`) and the card values of `expected.json` on rendered
  pages; the Microsoft samples render every page with the expected visual counts. Fixes: TMDL ↔
  TMSL dynamic format strings (`formatStringDefinition` object form both ways), one-to-one
  relationships relate unmatched rows to the blank row, the people transform accepts plain name
  lists, `kpi` uses `TrendLine` as the trend axis, matrix rows and columns follow sort-by columns.
  Perf scenarios P03, P06 and P08 run on the example and samples; the app bundle identifier is
  `io.github.jxck-s.dashcraft`; `.gitignore` refuses `*.pbix`/`*.pbit`/`*.abf` outside the
  committed samples and fuzz seeds. Docs: VISUALS "Render verification", GAPS, README,
  `reference/README.md`, AGENTS (rule 11, §7), CHANGELOG.
- **Why:** the repository holds only synthetic and licensed public test data, and the docs must
  describe the verification that actually runs.
- **Numbers:** `check_acme.py` 445/445 checks pass; 39 card values asserted on rendered pages; 8
  render snapshots. GAPS: visuals 2.4 → 2.1 (eight rows 4 → 3: no Power BI render to compare
  with), rendering fidelity 3.4 → 3.2 (4 / 0 / 2; the golden images row is ❌ 0).
- **Open:** export the Acme pages from Power BI Desktop or the service into
  `reference/golden/acme-outfitters/<report>/<page>.png` to verify fidelity.

### Synthetic example and public samples replace the previous fixtures

- **What:** tests, docs and examples move to the synthetic **Acme Outfitters** example
  (`reference/examples/acme-outfitters/`: PBIP with a TMDL model and three PBIR reports, CSV data,
  `blob-map.json`, expected values in `EXPECTED.md` / `expected.json`, generated by
  `scripts/examples/gen_acme.py`) and MIT-licensed Microsoft sample reports
  (`reference/samples/microsoft/`, larger ones through `scripts/fetch-samples.sh` into the
  gitignored `reference/samples/downloads/`); docs describe features generically. AGENTS.md
  gains golden rule 2 (never commit or describe real or internal reports or data) and
  a new fixture table (§7).
- **Why:** the repository must hold only synthetic and licensed public test data.
- **Open:** the crate test migrations run in the same wave (formats, engine and session, render
  and perf, front ends); the P03, P06 and P08 perf baselines need re-recording on the new data.

### Docs pass, rename leftovers and scatter tooltips (uncommitted at the time of writing)

- **What:** the last user-facing "pbiview" strings say DashCraft: the unsupported-DAX hint of
  refresh and derived-column statuses (one `DAX_UNSUPPORTED_HINT` in `pbi-session`), the
  derived-column description, the lint rules title, the CLI and `pbi-ops` temporary-file prefixes
  (`.dashcraft-*.tmp`) and worker thread name, `CallerKind` docs. `canvas.tooltip` on a scatter
  point adds the X and Size values around Y (after Details and Legend). Docs: GAPS re-scored,
  README visual matrix and features, the `pbiview-app → pbi-ai` edge in ARCHITECTURE and AGENTS
  §2 (`cargo xtask layers`: 15 crates, 50 edges, ok), ROADMAP "Next" follow-ups, the Linux package
  name decision in [packaging.md](packaging.md#linux-package-name-dash-craft-decided) (`dash-craft`
  stays: Tauri 2.12 derives it from `productName` and has no option for it).
- **Why:** rename follow-up (ADR-0009) and `docs-sync` after the visuals, engine, DAX, AI-in-app
  and conditional-formatting commits.
- **Numbers:** GAPS averages: DAX 2.8 → 3.3, engine 2.6 → 3.4, visuals 2.3 → 2.4 (28 rows),
  registry/MCP/AI 2.6 → 2.7, app UX 1.2 → 1.4. Registry: 47 core commands (all agent-safe, with
  `security.roles`/`security.viewAs`) plus 9 `ai.*`. New tests: scatter tooltip lines (pbi-ops
  `canvas`), the DAX hint text (pbi-session). No snapshot changed.
- **Open:** `docs/VISUALS.md` still says scatter tooltips lack X and Size (owned by the render
  wave); doc comments that mention `pbiview run`/`serve` in `pbi-ops`, `pbi-m`, `pbi-engine`,
  `pbi-model`, `pbi-pbir` and the app icon's SVG comment are developer-facing and left.

### Conditional formatting and dynamic format strings

- **What:** `pbi_render::conditional`: table and matrix background/font colors (2- or 3-color
  gradients, rules with ranges, percent-of-range and blanks, field values), data bars, built-in
  icons as vector shapes, values vs totals; conditional `dataPoint.fill` for bar, column, pie,
  donut, treemap, scatter and funnel without a legend field. Rule inputs outside the visual are
  queried as hidden fields; unsupported variants render plain with a warning. Dynamic format
  strings per cell through `EvalContext::evaluate_measure_format_strings` (one batch per measure
  and result set) in cards, tables, matrices, chart labels and tooltips.
- **Why:** GAPS §5 (conditional formatting was 0) and the calculation-group format strings that
  visuals still formatted statically.
- **Numbers:** 11 end-to-end tests (`crates/pbi-render/tests/conditional_format.rs`) plus 12 unit
  tests; golden SSIM unchanged; P02 and P07 flat.

### Network outage and restart

- A network outage stopped the running agents mid-wave. They were restarted from the tree and
  this log; nothing on disk was lost. Two agents that had not written anything yet started over.

### Opt-in AI in the desktop app

- **What:** the app installs `pbi_ai::AiHost` (`ai.json` in its configuration folder or
  `DASHCRAFT_CONFIG_DIR`) and runs `pbi_ai::catalog()`; File → Options → AI (on/off, providers,
  write-only keychain keys, default provider, sample rows, consents with Revoke); a consent dialog
  showing the exact `ai.preview` request; Explain with AI (Data pane, formula bar, Properties,
  ribbon) and Suggest a measure (never applied). The typed-client generator moved to
  `crates/pbi-ai/tests/ops_ts/` (covers `ai.*`); debug-only `DASHCRAFT_AI_MOCK=1` demo provider.
- **Why:** ROADMAP `ai-layer` (the app UI was the open part); GAPS §9.
- **Numbers:** 8 hostile-input tests for the Markdown renderer (`app/tests/markdown.test.ts`).

### DAX library 218 → 294 functions

- **What:** logarithms, exponentials, trigonometry and hyperbolics, `FACT`/`COMBIN`/`PERMUT`/`GCD`/
  `LCM`/`QUOTIENT`, rounding to multiples, deterministic `RAND`/`RANDBETWEEN`, bit functions,
  `GEOMEAN(X)`, `MAXA`/`MINA`/`AVERAGEA`, the `NORM`/`EXPON`/`POISSON`/`BETA`/`CHISQ`/`T`/
  `CONFIDENCE` distributions, `YEARFRAC`, `NETWORKDAYS`, `IF.EAGER`, `ERROR`, `EVALUATEANDLOG`,
  `USERCULTURE`, `ISAFTER`/`ISONORAFTER`; fixes for `EDATE` and `QUARTER(BLANK())`.
- **Why:** GAPS §3 "function library breadth" (the missing math/stat functions).
- **Numbers:** 294 functions (271 supported, 23 partial); distributions within 1.2e-13 relative
  error of 122 SciPy references; a 31,600-call random-argument sweep with no panic or non-finite
  result.

## 2026-10-22

### Calculation groups, many-to-many relationships, RLS "View as"

- **What:** typed `CalculationGroup`/`CalculationItem` (lossless TMDL and TMSL) with
  `SELECTEDMEASURE`, `SELECTEDMEASURENAME`, `ISSELECTEDMEASURE`, `SELECTEDMEASUREFORMATSTRING`,
  precedence, selection expressions and dynamic format strings (fast paths fall back when an item
  could apply); many-to-many as limited relationships (`ENG003` now informational);
  `Session::set_view_as` / `set_effective_roles` apply role filters on a restricted engine copy
  with `USERPRINCIPALNAME`/`USERNAME`/`USEROBJECTID`/`CUSTOMDATA`, failing closed.
- **Why:** GAPS §4 rows at 0–1 (calculation groups, M:M, RLS).
- **Numbers:** new tests: `pbi-tmdl` `calc_groups` (4), `pbi-dax` `model_features` (10),
  `pbi-engine` `m2m_security` (5), `pbi-session` `security` (5). The registry commands and the app
  dialog for "View as" followed on 2026-10-23.

### Scatter, funnel, gauge, treemap and waterfall visuals

- **What:** `scatterChart` (Details × Legend points, numeric axes, area-proportional bubbles,
  labels, first play-axis frame), `funnel` (conversion-rate labels), `gauge` (min 0 / max 2 ×
  value defaults, target needle, callout), `treemap` (squarified, nested details), `waterfallChart`
  (sentiment colors, connectors, total, breakdown top N + Other; sorted by category), with hit ids
  on every mark.
- **Why:** GAPS §5 and the ROADMAP "more visual types" item.
- **Numbers:** 19 tests in `crates/pbi-render/tests/visuals_more.rs` (edge cases, determinism,
  the per-visual cache); golden SSIM unchanged.

### Rebrand to DashCraft and docs sync

- **What:** product name **DashCraft** ([ADR-0009](adr/0009-naming-dashcraft.md), root
  [`NOTICE`](../NOTICE)). `pbiview-cli` is now a library (`run_main`) plus two binaries,
  `dashcraft` and the alias `pbiview` (usage, `--version` and messages use the invoked name). The
  app is `DashCraft` / `dashcraft-app` with identifier `io.github.jxck-s.dashcraft`.
  `DASHCRAFT_APP` / `DASHCRAFT_BLOB_MAP` with the `PBIVIEW_*` names as aliases; MCP
  `serverInfo.name` and `_meta` prefix `dashcraft`; Linux MIME types, packaging files, release
  artifact names and the license-inventory titles renamed. `CommandMeta::invokes_other_commands`
  (set on `commands.batch`) replaces the MCP special-case list. `roxmltree`, `sha2` and `toml`
  moved to `[workspace.dependencies]`. Docs synced: v0.2.0 released, golden SSIM results, 336 M names, `pbi-ops`/`pbi-ai` and ADR-0007–0009 in the README and crate graphs (the
  app depends on `pbi-ops`, not on `pbi-render`/`pbi-engine`), ADR-0007 status, `COMMANDS.md`
  links `MCP.md`, `inspect_model.rs` paths, macOS Finder opens, GAPS re-scored,
  `THIRD_PARTY_NOTICES.md` regenerated (it predated the `pbi-ai` dependencies).
- **Why:** the owner chose a public name without Microsoft's mark; `docs-sync` after the
  registry, MCP, AI and app waves.
- **Numbers:** JSON outputs, schemas and `inspect --json` snapshots unchanged (no snapshot
  updates); new tests: the `pbiview` alias, `DASHCRAFT_APP` precedence, blob-map variable
  precedence, five migration tests, the invokes-others hint test. GAPS: registry/MCP/AI 1.4 → 2.6,
  performance 4.1 → 4.9, DAX 2.6 → 2.8, engine 2.4 → 2.6. Registry: 45 core commands (all
  agent-safe) plus 9 `ai.*` (4 agent-safe).
- **Open:** the deb package name becomes `dash-craft` (Tauri kebab-cases the product name);
  NSIS/macOS/Linux installs of pbiview are not replaced; a trademark search before the first
  public release; user-facing "pbiview" strings left in crates other agents own this wave (see
  the wave report).

### Perf baseline after the render cache and DAX fast paths

- `perf/baseline.json` re-recorded on an idle M4 Pro: all 8 scenarios `ok`. P01 25.6 → 0.68 ms
  (p95), P02 13 567 → 97 ms, P04 114 → 22 ms, P08 1.61 → 0.50 ms ([perf.md](perf.md)).

### CLI wiring of the AI commands

- `run`, `serve` and `mcp` build their registry with `pbi_ai::catalog()` (`mcp` exposes only the
  agent-safe AI commands; `commands --markdown` stays the core catalog); `pbiview ai login|logout`
  stores or deletes a provider key in the OS keychain (no echo, `--stdin`, never argv).

### The app on the command registry

- **What:** `AppState` holds the `Registry` and one `Workspace`; every domain operation runs
  through `ops_execute` → `Registry::execute` with progress and cancel; typed TS client
  `app/src/lib/ops.gen.ts` generated from the JSON Schemas (staleness test). The app's canvas,
  grid, refresh and DTO copies are gone; render ordering and legacy report themes moved into
  `pbi_ops::canvas`. New commands `report.filters`, `text.previewPeople`; File → Export writes
  PBIP/PBIT.
- **Numbers:** about 4,450 lines of app code removed (net, 52 files).

### Opt-in AI layer (`pbi-ai`)

- **What:** capability contract (`dax.explain`, `dax.generate` implemented; others
  `unsupported`), OpenAI-compatible / Azure OpenAI / Ollama providers (`ureq` + rustls) and a
  scripted mock, consent per provider endpoint, capability and data class, `ai.preview`, keys
  only in the keychain or `DASHCRAFT_AI_API_KEY`; consent/settings/key commands not agent-safe;
  `cargo xtask layers` contains HTTP/TLS/keychain crates. ADR-0008, docs/AI.md.

### MCP server

- **What:** `pbi_ops::mcp` generated from the agent catalog (no per-tool code): tools with input
  and output schemas and hints, structured content, PNG renders as images, progress,
  cancellation, logging; protocol 2024-11-05 to 2025-11-25 and stateless 2026-07-28; read/write
  roots (default read root the current folder), `--allow`/`--deny`. Also AGENTS.md, GAPS.md and
  this dev log.

### One-pass grouped `SUMMARIZECOLUMNS`, columnar iterators

- **What:** plain aggregations group the visible fact rows in one pass (bit-identical results);
  `SUMX`/`AVERAGEX`/`MINX`/`MAXX`/`COUNTX`/`COUNTAX` compile simple row expressions over column
  dictionaries; general path: per-column value indexes for `IN`, relationship-index propagation;
  engine `GroupIndex`, `aggregate_groups` (additive). Differential tests fast vs general.
- **Numbers:** P02 13.6 s → 0.1 s, P04 114 → 22 ms.

### Agent guide, gaps scorecard and this dev log (uncommitted at the time of writing)

- **What:** `AGENTS.md` becomes the canonical guide for people and AI agents (layer map, golden
  rules, parallel-agent protocol, validation cheat-sheet, picking work, definition of done,
  naming and trademark policy); `.github/copilot-instructions.md` now points to it.
  [GAPS.md](GAPS.md) scores 12 areas against Power BI Desktop; this file seeds the history.
- **Why:** many agents work in parallel; the *Craft research
  ([artcraft-infra-review.md](research/artcraft-infra-review.md),
  [photocraft-review.md](research/photocraft-review.md)) recommends golden rules, a "picking work"
  order, a dev log and a gaps scorecard.
- **Numbers (counted from the code):** 210 DAX functions (187 supported, 23 partial); 336 M
  library names (268 native functions); 43 registry commands, all agent-safe; 14 fuzz targets;
  1 038 `#[test]`/`#[tokio::test]` functions (grep) across the workspace and the app.
- **Open:** `cargo xtask layers` fails because `pbi-ai` (added in this wave) is in no layer;
  `perf/baseline.json` still holds the pre-cache P01/P08 numbers; P02 is over its `max_ms` in the
  baseline (an uncommitted DAX fast-path change reports 13.6 s → 0.1 s).

### Workspace dependencies for `pbi-ops`, `pbi-ai` stub, `ureq`, `keyring`

- `pbi-ops` and `pbi-ai` in the root `[workspace.dependencies]` (`pbiview-cli` now takes `pbi-ops`
  from there); `pbi-ai` is an empty stub for the opt-in AI layer; `ureq` (rustls) and `keyring`
  reserved for it.

### Command registry (`pbi-ops`, ADR-0007)

- **What:** 43 typed, JSON-Schema-described commands with a `Workspace`, cancellation, progress,
  caller kinds and a `PathPolicy` sandbox; `pbiview commands`, `pbiview run` (incl. `--batch`),
  `pbiview serve --stdio` (JSON-RPC 2.0, `$/cancel`); `docs/COMMANDS.md` generated with a
  staleness test.
- **Why:** one contract for the CLI, RPC, the app and agents (MCP next) instead of per-surface
  copies.
- **Numbers:** CLI snapshot output unchanged; `inspect`/`detect` DTOs moved into `pbi-ops`.

### Per-visual render cache, O(1) scroll steps, Carlito for Calibri

- **What:** content-hashed per-visual render cache (LRU); grid model and layout reused across
  scroll steps; Carlito (OFL) bundled as the Calibri substitute.
- **Numbers:** P01 (50k-row scroll step, p95) 25.6 → 0.75 ms; P08 (report-page scroll step)
  1.61 → 0.49 ms; golden page SSIM up, a Calibri textbox back to the standard 0.85 threshold.
  `perf/baseline.json` was not re-recorded.

### Performance budgets and layer checks

- **What:** `cargo xtask perf` (P01–P08 in `perf/budgets.toml`, per-machine baseline, 20 % / 1 ms
  regression rule) and `cargo xtask layers` (7-layer crate map, UI toolkit only in the app); CI
  gates layers, perf is informational.
- **Numbers (M4 Pro baseline):** P02 first render of a 50k-row table 13.6 s (quadratic group +
  sum), P01 scroll 25.6 ms, P04 `SUMX` over 1M rows 114 ms; fixes queued
  ([perf.md](perf.md#fixed-misses)).
- Added the `xtask` crate (`cargo xtask` alias) and the `schemars`/`base64` deps.

### Research reviews of the *Craft apps

- PhotoCraft and the *Craft family, the ArtCraft umbrella and shared infrastructure, office-style
  and media apps ([docs/research/](research/)). Inputs to ADR-0007, the perf budgets, the layer
  check and this guide.

### 14× faster table scrolling

- **What:** shaping cache keyed by (text, size, family, weight, italic, wrap width); grid layout
  memoized by a content fingerprint; `bench_scroll` example.
- **Numbers:** small-table scroll step ~86 ms → ~6 ms (debug build); first render unchanged.

### Phase 2 and M5 → `v0.2.0`

- Formats: VPAX, Power Pivot model **and data** (MS-XCA Plain LZ77), RDL outline,
  `.pq`/`.pqt`, dataflows, `.pbiviz`/`.mez`/`.pqx` metadata (never executed).
- Visuals: textbox, shapes, buttons, cards, slicers, table, matrix, pie/donut, bar,
  column, line, area, combos.
- Power BI Desktop-style shell (read-only); notices (Fluent icons, Selawik).
- `pbiview render` and golden-image tests: per-region SSIM ≥ 0.85 with documented lower
  thresholds for font-limited regions; card values asserted on the rendered output.
- Interactive canvas: slicers, cross-filter per `visualInteractions`, tooltips,
  scrolling, matrix expand/collapse, navigation buttons, cancellable renders (ADR-0006).
- Packaging: app icon, dmg/msi/nsis/AppImage/deb, file associations, release workflow,
  SBOMs, signing gated on secrets.
- Docs: README, FORMATS, VISUALS, USER-GUIDE, ARCHITECTURE, CLI, ADR-0006.
- macOS Finder opens reach the running app; version 0.2.0, tag `v0.2.0`.

## 2026-10-21

### Phase 2 start (renderer and DAX expansion)

- `pbi-render` module skeleton for parallel work; visuals framework;
  the `render_page` example (output under `target/tmp`).
- Theme, layout, text (Selawik), scene → SVG → PNG, visual query engine
  (`SUMMARIZECOLUMNS` → DataViews); card values match the expected values.
- DAX grows by ~100 functions (`ALLSELECTED`, time intelligence, window functions,
  `USERELATIONSHIP`/`CROSSFILTER`, statistics; `FUNCTIONS.md`); engine relationship overrides;
  session derived columns; PBIP `.pbi/cache.abf` data; CSV formula-injection guard.

### Phase 1 → `v0.1.0`

- **Gate:** fmt clean; clippy `-D warnings` on the whole workspace including the app; 696 tests
  pass (59 suites); a clean clone without the optional data passes 676 (those tests skip);
  cargo-deny licences/bans/sources clean; app `svelte-check` and build clean.
- App data grid, refresh with progress, measures strip, "Load CSV manually…", people
  transform; exports (CSV, Parquet, model JSON/Markdown) and headless `refresh`,
  `measures`, `export` (`measures --report` applies a report's filters).
- Fuzzing: 14 `cargo-fuzz` targets; 4 bugs fixed (a drive-letter zip-slip bypass, TMSL
  UTF-16 detection and key placement, M escape spans).
- `pbi-session` refresh pipeline and query API; the Phase 1 acceptance values (row
  counts, measures under each report's filters) pass.
- App explorer wired to `pbi-core`; linter (17 rules, including stale
  `queryRef`s); CLI `inspect`/`detect`/`open`/`convert` with `insta`
  snapshots.
- DAX evaluator (~120 functions, filter/row context, context transition) and the people
  field transform.

### M1 and M3 foundations

- `pbi-core` safe containers, detection and readers into one `Document`, secret
  redaction, `save_as_pbip` + `export_pbit`; `pbi-vertipaq` ABF + `metadata.sqlitedb` + VertiPaq
  decoding: every decoded table matches pbixray (hash-verified).
- M evaluator, value model, ~200 library functions, offline `BlobResolver`; the fixture's
  CSV-backed partitions load with the expected row counts.
- Wave 2: lossless TMDL (byte-identical), TMSL, PBIR (every fixture file written
  byte-identical), Arrow storage engine with filter propagation and DataFusion SQL; dev profile
  without dependency debuginfo (`target/` had reached 18 GB).
- Wave 1: `pbi-model` (model, report AST, commands with undo/redo), M and DAX parsers,
  clean-room XPress9 decoder (output SHA-256 matches pbixray), Tauri 2 + Svelte 5 app scaffold,
  CI (3-OS matrix, cargo-deny, release, fuzz), ADRs 0001–0005.

### M0

- Cargo workspace with 12 crates (`pbi-session` added to break the dax/engine/refresh cycle),
  Rust 1.99.1, workspace lints, Arrow 59.2 / DataFusion 55.2; `reference/` fixture root with
  optional data gitignored; offline `blob-map.json`.
