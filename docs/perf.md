# Performance budgets

`cargo xtask perf` measures a fixed set of scenarios in a release build and compares them
with numeric budgets (`perf/budgets.toml`) and with recorded numbers for the same machine
(`perf/baseline.json`), so a slowdown shows up as a number in review instead of as lag
reported by a user. The pattern (budgets file + per-machine baseline + `xtask` runner) comes
from the *Craft apps; see [photocraft-review.md](research/photocraft-review.md) §2
"Performance techniques" and §4, and
[craft-media-apps-review.md](research/craft-media-apps-review.md) recommendation 4.

## Quick start

```sh
cargo xtask perf --list                 # scenarios, budgets, data source
cargo xtask perf                        # all scenarios, full iteration counts (~3 min on an M4 Pro)
cargo xtask perf --quick                # fewer iterations (what CI runs)
cargo xtask perf --scenario P01         # one scenario (id or name; repeat or comma-separate)
cargo xtask perf --update-baseline      # record this machine's numbers in perf/baseline.json
cargo xtask perf --json > perf.json     # JSON report on stdout, table on stderr
cargo xtask perf --no-fail              # report, but exit 0
```

Other options: `--warmup N` and `--iterations N` override every scenario's counts,
`--reference DIR` points at another fixture root (default `$DASHCRAFT_REFERENCE`, else
`reference/`), `--locked` is passed to `cargo build`. Every run writes
`target/perf/report.json` (all statistics and the scenarios' `info`) and
`target/perf/report.md` (the table, used as the CI job summary).

Exit status: `0` when nothing failed, `1` when a scenario errored, exceeded its `max_ms` or
regressed, `2` for usage or build errors.

## How it works

1. **Scenarios** are listed in `perf/budgets.toml`. Each names the crate and the `perf_*`
   example that implements it, so a scenario lives next to the code it measures and only
   uses public APIs:

   | Example | Scenarios |
   |---|---|
   | `crates/pbi-render/examples/perf_render.rs` | P01, P02, P03, P07, P08 |
   | `crates/pbi-dax/examples/perf_dax.rs` | P04, P12, P18, P26 |
   | `crates/pbi-m/examples/perf_m.rs` | P05 |
   | `crates/pbi-vertipaq/examples/perf_vertipaq.rs` | P06 |
| `crates/pbi-ops/examples/perf_ops.rs` | P09, P10, P11, P13, P23, P24, P25 (through `Registry::execute`, like the app) |

2. **Build.** `xtask` builds all perf examples with one `cargo build --release` (same
   feature unification on every run; the shared `target/release`). `xtask` itself depends on
   no workspace crate, so `cargo xtask layers` stays fast.
3. **Run.** Each scenario runs as
   `<example> --scenario <ID> --warmup <N> --iterations <N> --reference <DIR>`. Setup (data
   generation, loading, the first query) is not timed. The example runs `warmup` untimed and
   `iterations` timed iterations and prints one JSON line with the samples and an `info`
   object (sizes, sub-timings; never data values). The loop and the line format are in
   `perf/harness.rs`, which every example includes with `#[path]`. Scenarios with
   `per_process = true` (P02, P11) run one process per sample, because the shaping and grid-layout
   caches are process-wide and a second render in the same process is no longer cold.
4. **Statistics.** Median and nearest-rank p95 (also min, max, mean) per scenario. `metric`
   selects which one is judged: p95 for scroll steps (a slow step is visible jank), median
   elsewhere.
5. **Verdict**, per scenario:

   | Status | When | Fails the run |
   |---|---|---|
   | `ok` | metric ≤ `target_ms` | no |
   | `over target` | `target_ms` < metric ≤ `max_ms` | no |
   | `FAIL (over max)` | metric > `max_ms` | yes |
   | `FAIL (regressed)` | metric > baseline × (1 + `regression_pct`/100) **and** metric − baseline > `regression_floor_ms` (20 % and 1 ms) | yes (not with `--update-baseline`) |
   | `skipped` | the scenario's data is missing (`SKIP: <path> missing`) | no |
   | `ERROR` | the example failed or printed no result | yes |

   `target_ms` is the goal (what a user should get); `max_ms` is the ceiling beyond which the
   feature counts as broken. The noise floor keeps sub-millisecond scenarios from "regressing"
   on scheduler jitter.
6. **Baseline.** `perf/baseline.json` holds results per machine, keyed by OS, architecture
   and CPU model (`macos-aarch64-apple-m4-pro`), with the OS version, core count, `rustc`
   version and date. Runs on a machine without an entry skip the regression check (CI runners).

## Scenarios

All synthetic data is generated in code with a fixed seed, so every run measures the same
input. "Committed" scenarios use the committed Acme Outfitters example or Microsoft sample reports
and run on a fresh clone; a "private" scenario would use gitignored local data and print `SKIP`
without it.

| ID | Name | What one iteration does | Data | Metric | Target / max (ms) |
|---|---|---|---|---|---|
| P01 | `table-scroll-step` | `render_interactive_page` + `to_svg` of a page holding one 50 000-row × 8-column table (6 columns + 2 summed; the query keeps the app's default 30 000-row cap), scrolled 40 px further each step; warm caches, as in the app | synthetic | p95 | 16 / 33 |
| P02 | `table-page-cold` | first render of the P01 page in a fresh process: `query_page_data` (`SUMMARIZECOLUMNS` over 50 000 rows) + render + SVG | synthetic | median | 1000 / 3000 |
| P03 | `example-page-no-data` | page 1 (Executive Summary, 14 visuals) of the Overview report of the committed Acme Outfitters example (`reference/examples/acme-outfitters/AcmeOutfitters.pbip`) without a refresh: query of empty tables + layout + render + SVG | committed | median | 16 / 50 |
| P04 | `dax-measures-1m` | 5 measures over a 1 000 000-row fact table related to a 1 000-row dimension, each once in an empty filter context: `COUNTROWS`, `SUM`, `CALCULATE` with a dimension filter, `CALCULATE` with two fact filters, `SUMX` | synthetic | median | 100 / 500 |
| P05 | `m-csv-100k` | M partition over a 100 000-row (7 MB) CSV from an in-memory `BlobResolver`: `Csv.Document`, `Table.PromoteHeaders`, `Table.TransformColumnTypes`, `Table.SelectRows`, `Table.AddColumn`, then Arrow | synthetic | median | 250 / 1000 |
| P06 | `pbix-data-open` | `open_pbix_data` on the `DataModel` of the committed Microsoft sample `reference/samples/microsoft/Revenue Opportunities.pbix` (MIT): XPress9 → ABF → `metadata.sqlitedb` → VertiPaq → Arrow | committed | median | 20 / 100 |
| P07 | `busy-page-svg` | `to_svg` of a rendered synthetic dashboard: 4 cards, a slicer, column, line (730 points) and pie charts, a matrix, a 5 000-row table | synthetic | median | 4 / 16 |
| P08 | `example-table-scroll-step` | P01 on the example's data: a 40 px scroll step (render + SVG) of the table (29 rows) on the Customer Detail page of the Acme Outfitters Online report, after an offline refresh from its committed CSVs (`blob-map.json`) | committed | p95 | 16 / 33 |
| P09 | `edit-measure-requery` | through `Registry::execute`: `model.measure.update` of the example's `Total Sales` (refreshed offline from its CSVs; the text alternates, so every step commits a revision), then `canvas.render` of the Overview report's Executive Summary page (14 visuals) | committed | median | 50 / 150 |
| P10 | `save-pbip-acme` | through `Registry::execute`: one `model.measure.update`, then `doc.save` into a copy of the example under `target/tmp/` (compares the saved and current state, writes the one changed TMDL file atomically) | committed | median | 100 / 300 |
| P11 | `refresh-acme-end-to-end` | in a fresh process, through `Registry::execute`: `doc.open` of the example, `data.refresh` of its 11 tables from the CSVs (M, calculated columns and tables), `canvas.render` of the first page | committed | median | 1000 / 3000 |
| P12 | `dax-complete` | `complete` (the language service behind `dax.complete`) at the end of one of six texts (a measure in brackets, a table argument, a variable in scope, a qualified column, a column argument, a query-defined measure), with the schema built from a model of 20 tables × 20 columns and 2 000 measures, at most 100 items | synthetic | p95 | 20 / 50 |
| P13 | `tooltip-page-render` | through `Registry::execute`: `canvas.tooltipPage` on the next segment of the Store Performance stacked column chart of the example (refreshed offline from its CSVs): the Store Tooltip page (320 × 240, one card) filtered by the point and the page's slicers, queried and rendered | committed | p95 | 16 / 33 |
| P18 | `dax-measures-10m` | 5 measures over a 10 000 000-row fact table related to a 1 000-row dimension, each once in an empty filter context (`COUNTROWS`, `SUM`, `CALCULATE` with dimension filter, `CALCULATE` with two fact filters, `SUMX`), exercising shared `Arc<VisibleRows>` memoization; budgets from [DESKTOP-PLAN.md](DESKTOP-PLAN.md) (M17) | synthetic | median | 200 / 400 |
| P23 | `relationship-validate-1m` | through `Registry::execute`: `model.relationship.validate` of a new relationship whose one side is a column of a synthetic 1 000 000-row calculated table (`model.bim` under `target/tmp/`), alternately unique (valid) and repeating (refused with the duplicate-key error `REL003`, as Desktop does since M10.6): a dry run of the edit on a copy of the document, the filter-path check and a scan of the one side's encoded column (M10.6) | synthetic | median | 100 / 500 |
| P24 | `format-property-rerender` | through `Registry::execute`: `report.visual.setProperty` of `title.fontColor` on the example's clustered column chart on Overview / Executive Summary (refreshed offline from its CSVs; the color alternates, so every step commits a revision and invalidates that visual's render cache), then `canvas.render` of the page (M19) | committed | median | 50 / 150 |
| P25 | `calc-column-1m` | through `Registry::execute`: `model.column.create` of the calculated column `Derived = Facts[Value] * 2 + Facts[Group]` on the P23 synthetic 1 000 000-row table (`model.bim` under `target/tmp/`, refreshed): the edit, its type inference and the evaluation of the 1M rows into the engine; an untimed `doc.undo` removes it before the next step (M10) | synthetic | median | 500 / 1500 |
| P26 | `dax-matrix-1m` | `SUMMARIZECOLUMNS` of 1 000 products by 6 regions with a subtotal per product over the P04 fact table (1 000 000 rows), for a ratio, a share of all regions, a `CALCULATE` with a fact filter and a `SUMX` that starts a filter context for every row | synthetic | median | 750 / 2000 |

Reproduce one scenario by hand (prints its JSON line; progress on stderr):

```sh
cargo run --release -p pbi-render   --example perf_render   -- --scenario P01 --iterations 60
cargo run --release -p pbi-render   --example perf_render   -- --scenario P02 --iterations 1
cargo run --release -p pbi-dax      --example perf_dax      -- --scenario P04
cargo run --release -p pbi-dax      --example perf_dax      -- --scenario P18
cargo run --release -p pbi-dax      --example perf_dax      -- --scenario P12 --iterations 60
cargo run --release -p pbi-dax      --example perf_dax      -- --scenario P26
cargo run --release -p pbi-m        --example perf_m        -- --scenario P05
cargo run --release -p pbi-vertipaq --example perf_vertipaq -- --scenario P06
cargo run --release -p pbi-ops      --example perf_ops      -- --scenario P09
cargo run --release -p pbi-ops      --example perf_ops      -- --scenario P23
cargo run --release -p pbi-ops      --example perf_ops      -- --scenario P24
cargo run --release -p pbi-ops      --example perf_ops      -- --scenario P25
```

`crates/pbi-render/examples/bench_scroll.rs` remains the ad-hoc tool for scrolling any PBIP
(`--report`, `--page`, `--steps`), e.g. the example:

```sh
E=reference/examples/acme-outfitters
cargo run --release -p pbi-render --example bench_scroll -- $E/AcmeOutfitters.pbip \
  --blob-map $E/blob-map.json --report Online --page "Customer Detail"
```

## Current numbers

Baseline on an Apple M4 Pro (14 cores), macOS 26.5, rustc 1.99.1, full iteration counts, all
eight scenarios recorded 2026-10-23 on an idle machine (`cargo xtask perf --update-baseline`),
after the render cache, the DAX fast paths and the move of P03, P06 and P08 to the committed
example and sample:

| ID | Result (ms) | Target / max | Status | What it measures |
|---|--:|---|---|---|
| P01 | 0.71 (p95) | 16 / 33 | ok | 50k-row table scroll step |
| P02 | 104 | 1000 / 3000 | ok | cold first render of a 50k-row table page (query + render + SVG) |
| P03 | 0.77 | 16 / 50 | ok | the example's Executive Summary page without data (14 visuals) |
| P04 | 26 | 100 / 500 | ok | five measures over 1M fact rows (`SUMX` is the largest share) |
| P05 | 149 | 250 / 1000 | ok | 100k-row CSV through an M pipeline (74 948 result rows) |
| P06 | 4.5 | 20 / 100 | ok | opening the Revenue Opportunities sample's `DataModel` (9 tables) |
| P07 | 1.6 | 4 / 16 | ok | busy page to SVG (186 KB of SVG, 866 hit regions) |
| P08 | 0.34 (p95) | 16 / 33 | ok | the example's Customer Detail table scroll step (29 rows) |

P09–P11 (M6 editing) have no baseline entry yet. A full run on a 12-core x86-64 Windows desktop,
about twice as slow as the baseline machine on P01–P08, measured 43.6 ms for P09 (edit 13 ms,
re-render 32 ms), 55 ms for P10 and 184 ms for P11 (open 42 ms, refresh 91 ms, first page
30 ms), all within target. The CI runner's quick run (Ubuntu, informational) measured 53 ms
for P09, just over its 50 ms target and well within its maximum, 33 ms for P10 and 209 ms for
P11. Record them on the baseline machine with
`cargo xtask perf --update-baseline --scenario P09 --scenario P10 --scenario P11`.

P12 (M7.1c completion) has no baseline entry yet either; on the same Windows desktop it measured
3.0 ms p95 (median 1.5 ms) for a completion over 2 000 measures and 400 columns, well within
its 20 ms target.

P18 (10M-row DAX tier) has no baseline entry yet; on the same Windows desktop it measured
44–48 ms (median), within its 200 ms target, after the parallel scans (see *Fixed misses*); it was
417–419 ms before. P04 measured 8.6–9.6 ms in the same runs. P18's maximum is 400 ms (was 1000),
below what the scans took on one core, so losing the gain fails the scenario.

P23 (M10.6 relationship validation) has no baseline entry yet; on the same Windows desktop it
measured 0.53 ms (median; 0.82 ms for the first call) for validating a relationship against a
1 000 000-row one side, far within its 100 ms target; with the duplicate key refused
(`REL003`, v0.6.0) a full run measured 2.13 ms.

P24 (M19 Format pane) has no baseline entry yet; on the same Windows desktop a full run measured
14.5 ms (median) for a title-color edit plus the page re-render, within its 50 ms target and
below P09's, so a format edit stays inside the measure-edit budget; P09 measured 55.3 ms in the
same run.

P25 (M10 calculated column) has no baseline entry yet; on the same Windows desktop, with other
builds keeping it busy, a full run measured 258 ms (median; min 219, p95 284) for adding a
calculated column over 1 000 000 rows, within its 500 ms target. Before, it was 498.6 ms,
because the new column was evaluated twice: once to infer its data type, then again in the
recalculation. After all the M10 structural edits, P09 measured 47.1 ms (median) on `dev`
03f478d with the machine mostly idle, within its 50 ms target; an earlier run under the same
build load as P25 measured 69.3 ms.

P26 (composed measures in one pass) has no baseline entry yet; on a 4-core Linux x86-64
cloud machine it measured 488 ms (median; min 478, max 504). Before, it did not finish within a
minute; the same query over 100 000 rows took 4.76 s, now 65 ms.

The per-scenario breakdowns (`info`) are in `target/perf/report.json` after a run.

### Fixed misses

The first baseline (same day) missed three budgets; the fixes are kept here because they show
what the scenarios catch.

- **P02 was quadratic in the row count** (13.6 s at 50 000 rows): each `SUMMARIZECOLUMNS`
  group built its own filter context over the whole fact table. Plain aggregations now group
  the fact table's visible rows in one pass (`pbi-dax` fast paths, `pbi-engine`
  `group_index`/`aggregate_groups`), and the general path uses per-column value indexes for
  `IN` filters. Differential tests compare both paths (`crates/pbi-dax/src/eval/fast/tests.rs`).
- **P01, a scroll step was O(rows)** (25.6 ms at 50 000 rows): every render rebuilt the grid
  model and hashed every row. Visuals are now cached by a content hash, page data carries an
  id so its hash is computed once per query, and the grid model and layout are reused across
  scroll steps (`pbi-render` `visuals/cache.rs`, `fingerprint.rs`).
- **P04, `SUMX` was interpreted row by row** (111 of the scenario's 114 ms over 1 M rows): simple column arithmetic
  inside the iterators is compiled once and evaluated over the column dictionaries
  (about 19 ns/row).
- **P18 (later; BIcraft port, wave 8), scans used one core** (417 ms over 10 M rows, over its
  200 ms target; `SUMX` took 394 ms of it): tables of 262 144 rows or more are scanned in
  morsels of 65 536 rows on several threads (`pbi-engine` `scan.rs`, ported from BIcraft's
  `scan`): per-key counts, column-filter masks and a typed `SUMX`/`AVERAGEX` kernel in `pbi-dax`.
  Morsel results are merged in row order, so a sum of doubles has the same bits on any number
  of threads; `DASHCRAFT_SCAN_THREADS` caps the threads (`1` scans on the calling thread, to
  compare). P18 417 → 44–48 ms, P04 42 → 9 ms; P02, P23 and P25 unchanged.

## Changing scenarios and budgets

- **New scenario:** add a `[[scenario]]` (next free `Pxx` id, unique kebab-case name, a
  description that says exactly what is timed) and implement it in the `perf_*` example of
  the crate it measures (create `crates/<crate>/examples/perf_<crate>.rs` with
  `#[path = "../../../perf/harness.rs"] mod harness;` if there is none). Prefer synthetic
  data or the committed example so CI runs it; a scenario that needs optional data returns
  `Outcome::missing(path)` when the data is absent. Then record its baseline.
- **Budgets** describe what users should get, not what the code does today: don't raise a
  `target_ms` to turn a scenario green. Lower `max_ms` when a fix lands, so the gain is kept.
- **Baseline:** record with a full run (`cargo xtask perf --update-baseline`) on an otherwise
  idle machine, after a change that is meant to move the numbers (or when adding a scenario or
  a machine), and commit `perf/baseline.json` with that change. `--scenario` limits the update
  to those scenarios. The file holds timings only.
- **Data:** never commit data or reports derived from private data (AGENTS.md rules 2 and 3). `info`
  carries sizes and sub-timings only; `target/perf/` is not committed.

## CI

The `perf` job of `.github/workflows/ci.yml` runs `cargo xtask perf --quick --no-fail
--locked` on `ubuntu-latest`, appends `report.md` to the job summary and uploads
`target/perf/` as the `perf-report` artifact. It is informational (`continue-on-error`):
shared runners are slower and noisier than the baseline machine and have no baseline entry;
scenarios marked `private` would be skipped there. Gate locally against the baseline before merging
performance-sensitive changes. See [ci.md](ci.md).
