# Features

What DashCraft does today, by area, with the format and visual matrices. The [README](../README.md)
has the short version; the gaps against Power BI Desktop are scored in [GAPS.md](GAPS.md) and the
plan to close them is in [DESKTOP-PLAN.md](DESKTOP-PLAN.md).

## By area

**Data Explorer**

- Content-based format detection; safe readers for PBIP (TMDL or `model.bim`, PBIR or PBIR-Legacy), PBIX (PBIR or legacy `Layout`, embedded VertiPaq data), PBIT and the other formats below.
- Model tree: tables, columns (display and source names), measures, calculated columns and tables, relationships, M partitions and parameters, hierarchies, roles, calculation groups, `///` descriptions.
- Data offline: M partitions run in DashCraft's own M engine (`AzureStorage.Blobs` through a local blob map); PBIX, ABF and Power Pivot data is decoded from VertiPaq; a PBIP's `.pbi/cache.abf` loads without M; "Load CSV manually…" as a fallback.
- DAX engine for measures, calculated columns and tables, and `EVALUATE` queries, with calculation groups, many-to-many relationships and row-level security ("View as" roles and a user).
- Virtualized data grid with sort, SQL filter and column statistics; session-derived columns ("Parse people field", DAX expressions).
- Exports: table to CSV (optional formula-injection guard) or Parquet; model to JSON or a Markdown data dictionary. Conversion to a PBIP project or PBIT template.
- Report templates: 13 ready-made reports on synthetic data (retail, sales pipeline, marketing, finance, SaaS, supply chain, plant, energy, project portfolio, support, people, hospital, charity) written as PBIP projects by `template.apply` ([list](../reference/templates/README.md)).
- Broken-reference and model linter ([23 rules](../crates/pbi-core/src/lint/RULES.md)), including stale `queryRef`s, ambiguous relationship paths and sort-by violations; the app re-runs it after each edit (Problems tab).
- Best Practice Analyzer: Microsoft's 71 rules, or your own rule files in the same format, checked on the semantic model (`dashcraft analyze`, `model.analyze`), with severity, category and rule filters and a CI exit code ([rules](../crates/pbi-core/src/lint/RULES.md#best-practice-analyzer)).

**Report Renderer**

- Each visual's `queryState`, report/page/visual filters, slicer selections and cross-filter selections become a DAX `SUMMARIZECOLUMNS` query (a slicer's list is `VALUES`, as in Power BI's slicer queries); results are Power BI-shaped DataViews.
- Built-in Rust visuals draw into a scene graph, serialized to deterministic SVG (app) and PNG (CLI, tests) with bundled fonts only (Selawik for Segoe UI, Carlito for Calibri).
- Themes (base and custom, `ThemeDataColor`, `visualStyles`, text classes), page display options, z-order, groups and container chrome; conditional formatting and dynamic format strings.
- Service rendering quirks emulated ([docs/VISUALS.md](VISUALS.md)); verified by render snapshots and expected values of the example, and by SSIM only where optional local golden images exist.

**Command registry, automation and MCP**

- Every capability is a registry command with a dotted id (`doc.open`, `measures.values`, `dax.query`, `render.page`, `canvas.click`, `security.viewAs`, `export.table`, …), typed parameters and results with JSON Schemas, and metadata (agent-safe, mutates the document, long-running, writes files).
- Front ends are thin adapters: `dashcraft run` (and `--batch` with `${step.field}` references), `dashcraft serve` (JSON-RPC 2.0 over stdio with progress and `$/cancel`), `dashcraft mcp` and the app.
- `dashcraft mcp` serves the agent-safe commands as MCP tools (PNG renders as images), with read/write roots, `--allow`/`--deny` filters and protocol revisions 2024-11-05 to 2025-11-25 plus the stateless 2026-07-28 ([docs/MCP.md](MCP.md)).
- `dashcraft lsp` is a Language Server Protocol server for `.dax`, `.m` and `.tmdl` files in external editors (Neovim, Helix, VS Code through a generic client): diagnostics with quick fixes, completion, hover, signature help, navigation, semantic tokens and formatting from the same language commands as the app's formula bar, TMDL checked across its `definition` folder, names checked against `--model` ([docs/CLI.md](CLI.md#lsp)).
- Editing (M6, through the registry): create, update and delete measures, rename tables, columns, measures and M queries (DAX, M, report fields and report-level measures follow, data is kept), set descriptions, move and resize visuals, grouped edits, undo/redo with document revisions and dirty tracking, `model.dependencies` (what refers to an object), `doc.save` into the opened PBIP project (only changed files, untouched bytes kept, external changes reported as conflicts) and `doc.saveAs` to a new PBIP project from any source — through `run`, `serve` and MCP ([docs/CLI.md](CLI.md#commands-run-serve)).

**AI (opt-in)**

- Off by default; with AI off DashCraft makes no network requests at all ([docs/AI.md](AI.md)).
- `ai.explainMeasure` and `ai.generateMeasure` (suggestions are parsed, checked against the model and optionally evaluated locally, never written to it); `ai.preview` shows the exact request with keys redacted; consents per provider, capability and data class (model metadata by default, never whole tables).
- Providers: OpenAI-compatible, Azure OpenAI, Ollama (local). Keys live only in the OS keychain (`dashcraft ai login`) or `DASHCRAFT_AI_API_KEY`; settings files never hold keys.

**Desktop app** ([app/README.md](../app/README.md))

- Power BI Desktop's layout: ribbon, view rail (Report, Table, Model, DAX query, TMDL), Filters / Visualizations / Data / Selection / Properties panes, page tabs, status bar, recent files. Commands DashCraft does not support yet are shown disabled.
- Interactive report canvas: slicers (single and multi-select, dropdowns, search), cross-filtering per `visualInteractions`, tooltips, table and matrix scrolling, matrix expand/collapse, Back and page-navigation buttons.
- Modeling (M10): new calculated tables, columns and measures, Enter data tables, column and measure properties (data type with the loaded data converted, format presets and dynamic format strings, KPIs, sort by column, summarize by, display folders), hierarchies, the relationships editor with ambiguity checks, groups and bins, auto date/time, Model view editing (drag to relate, layout tabs) and Table view editing, all undoable and saved to PBIP.
- DAX query view, read-only Transform data editor, Model view diagram, local data cache banner with Refresh from source, Modeling → View as, File → Export (PBIP or PBIT), Options → AI.
- Open by dialog, drag and drop, command line or file association (`.pbix`, `.pbit`, `.pbip`, `.bim`, `.vpax`).

## Supported formats

Detection uses content (ZIP entries, JSON keys, `$schema`, encodings), not just the extension. Full matrix with detection signals, readers, fixtures and gaps: [FORMATS.md](../FORMATS.md).

| Format | Model | Data | Report rendering |
|---|---|---|---|
| PBIP project (TMDL or `model.bim`; PBIR or PBIR-Legacy) | Full | M refresh (offline subset), or `.pbi/cache.abf` | Full (`byPath`); `byConnection` shown as remote |
| PBIX | Full (from `DataModel`) | Embedded VertiPaq data | Full (PBIR or legacy `Layout`) |
| PBIT | Full (`DataModelSchema`) | M refresh | Full |
| Standalone `.bim`, TMDL folder | Full | M refresh | n/a |
| `.abf` backup | Full | Embedded VertiPaq data | n/a |
| Excel workbook with Power Pivot (`.xlsx`/`.xlsm`) | Full | Embedded VertiPaq data | n/a |
| `.vpax` (VertiPaq Analyzer) | Model and size/cardinality statistics | None | n/a |
| `.pq`/`.m`, `.pqt`, dataflow `model.json`, Dataflow Gen2 | M queries (CDM entities as tables) | M refresh where sources are offline-capable | n/a |
| `.rdl` paginated report | Outline (data sources, datasets, parameters, items) | None | Not rendered |
| `.pbids` | Connection details | None | n/a |
| `.pbiviz`, `.mez`/`.pqx` | Metadata or listing only, **never executed** | None | `.pbiviz` visuals: placeholder |

## Supported visuals

Levels: **Supported** (called Full in VISUALS.md): the common formatting objects are honoured and the layout follows the service; **Partial**: the common options render, notable gaps listed; **Placeholder**: a box with the visual type and its bound fields (the query still runs). Details and differences from the service: [docs/VISUALS.md](VISUALS.md).

| Visual type | Level | Notable options and limits | Interaction (app) |
|---|---|---|---|
| `textbox` | Supported | Text runs (font, size, weight, style, decoration, color, links), alignment, lists, scrollbar on overflow | None |
| `shape`, `basicShape` | Supported | 22 shape kinds, fill, outline, rotation, text | None |
| `actionButton` | Supported | Shape, vector icon, text; actions Back, page navigation, bookmark, drillthrough, Web URL, Q&A, apply/clear all slicers | Back, page navigation, bookmark (page, slicers, cross-filter) and Clear all slicers run; Web URL shown with Copy link, never opened; drillthrough, Q&A "not available" |
| `pageNavigator`, `bookmarkNavigator` | Supported | One button per page or bookmark (horizontal, vertical, grid; hidden/tooltip pages and bookmark groups per the formatting), the current one selected | Goes to the page or applies the bookmark |
| `cardVisual` (new card) | Supported | Tiles grid, value/label styles, inner tile border, label clipping below ~100 px, reference labels, accent bar | None |
| `card`, `multiRowCard` | Supported | Legacy card value and category label; multi-row card blocks with accent bar | None |
| `kpi` | Partial | Indicator, goal and status color, trend area on the `TrendLine` axis | None |
| `slicer` | Supported (list, dropdown, tile); Partial (range, relative date) | Header, search box, Select all, single/multi-select, scrollbar | Select, Ctrl+click, Select all, dropdown, search, scroll, clear; range sliders not interactive |
| `advancedSlicerVisual` (button slicer) | Partial | Drawn as tiles | Tile selection |
| `tableEx`, `table` | Supported | Auto-sized columns, word wrap, banding, grid lines, totals, per-column formatting, sort arrows; conditional formatting | Row click cross-filters; scroll; tooltips |
| `pivotTable`, `matrix` | Supported | Compact, outline or tabular rows, values on rows, subtotals per level, grand total, column hierarchies, `+`/`−` buttons, sort-by columns; conditional formatting | Row click cross-filters (row path); expand/collapse; scroll; tooltips |
| `pieChart`, `donutChart` | Supported | Leader-line labels with the service's placement and truncation, legend, `dataPoint` colors, inner radius | Slice click cross-filters; tooltips |
| Bar and column charts (clustered, stacked, 100% stacked) | Supported | Axes with nice ticks (continuous for numbers and dates), gridlines, titles, data labels and totals, legend, category scrolling, reference lines, zoom sliders, small multiples | Bar click cross-filters; tooltips |
| `lineChart`, `areaChart`, `stackedAreaChart` | Supported | Categorical or continuous (date/number) axis, second value axis, markers, line styles (straight, smooth, stepped), names after the lines, trend and reference lines, zoom sliders, small multiples | Point click cross-filters; tooltips |
| `lineClusteredColumnComboChart`, `lineStackedColumnComboChart` | Supported | Columns on `Y`, lines on `Y2` with a secondary axis that merges with the first as in Power BI; small multiples | Bar and point clicks cross-filter |
| `scatterChart` | Partial | Points per Details × Legend value, numeric axes, bubbles sized by `Size`, marker shapes, labels, trend and reference lines, zoom sliders; first play-axis frame only | Point click cross-filters; tooltips (Details, Legend, X, Y, Size) |
| `funnel` | Supported | Centred bars in query order, data labels, conversion-rate labels | Bar click cross-filters; tooltips |
| `gauge` | Supported | 180° arc, minimum/maximum (default maximum = 2 × value), target needle, callout value | Tooltip |
| `treemap` | Supported | Squarified groups and details, theme colors, labels | Tile click cross-filters; tooltips |
| `waterfallChart` | Supported | Increase/decrease/total colors, connectors, total column, breakdown top N + Other | Column click cross-filters; tooltips |
| `ribbonChart` | Supported | Value-ranked stacked columns per category connected by smooth cubic Bézier ribbons, series legend, highlights, data labels | Segment click cross-filters; tooltips |
| `map`, `filledMap`, `shapeMap`, `azureMap` | Partial | Offline Natural Earth countries, US states (including Albers USA AK/HI insets), 7,341 populated places, lat/lon coordinates, bubble sizing, gradient & conditional fills | Point/region click cross-filters; tooltips |
| `decompositionTreeVisual` | Partial | The saved levels and selected path: bars, values, connectors, level headers; an AI split's field is DashCraft's own pick, drawn with the lightbulb and a warning | None |
| Gantt (`ganttChart` and Microsoft's Gantt custom visual, drawn natively) | Partial | Task list with up to three category levels, bars, progress, milestones, time axis, gridlines, days off | None |
| `keyDriversVisual` (key influencers) | Frame | Tabs, the question and the analysed fields; no influencers are computed | None |
| DashCraft's own types (not in Power BI): `dashcraftSpec` (declarative JSON), `dashcraftHistogram`, `dashcraftBulletChart`, `dashcraftBoxPlot`, `dashcraftDumbbellChart`, `dashcraftOrgChart`, `dashcraftVennDiagram`, `dashcraftMarimekkoChart`, `dashcraftCalendarHeatmap`, `dashcraftSankeyDiagram`, `dashcraftScatterChart`, `dashcraftLineAreaChart`, `dashcraftWaterfallChart`, `dashcraftGaugeKpi` | Partial | Power BI's look from the report theme, Format pane options and wells per type ([details](VISUALS.md#dashcrafts-own-visual-types--partial)); Power BI Desktop shows its missing-visual placeholder for them | None |
| Anything else (Q&A, smart narrative, R/Python, custom `.pbiviz`, …) | Placeholder | Visual type and bound fields | None |

**Conditional formatting** (tables, matrices, chart colors per category, legend value, line or marker, and the colors a visual has once, such as titles, backgrounds and card values): color scales with 2 or 3 colors, rules, field values, data bars and built-in icons. Unsupported variants (rules over columns on titles and cards, URL icons, …) render unformatted with a warning ([details](VISUALS.md#conditional-formatting)). Measures with dynamic format strings (calculation items, `formatStringDefinition`) format each value with its own format string. A visual whose query fails draws "Can't display this visual" with a warning icon; the app's tooltip shows the message and the failing measure's DAX. Rendering never panics.

## DAX and M coverage

- **DAX** (`pbi-dax`): 368 functions in thirteen families (logical and information, math and statistics, statistical distributions, financial, text, date and time, time intelligence, aggregation and iterators, filter and context, table manipulation, window functions, parent-child, calculation groups and security); 337 supported, 31 partial. `DEFINE`/`EVALUATE` queries, calculated columns and tables, `FORMAT` strings (en-US), `CALCULATE` modifiers, `ALLSELECTED`, `USERELATIONSHIP`/`CROSSFILTER`, `SUMMARIZECOLUMNS` with rollups, calculation groups (precedence, selection expressions, dynamic format strings), many-to-many (limited) relationships, row-level security (`USERPRINCIPALNAME`, `CUSTOMDATA`). Not supported: `INFO.*`, `LINEST` and visual-calculation functions, calendar-based time intelligence, object-level security, DirectQuery. An unsupported function returns a typed error, shown with a warning and the DAX text. List and semantic gaps: [crates/pbi-dax/FUNCTIONS.md](../crates/pbi-dax/FUNCTIONS.md).
- **Power Query M** (`pbi-m`): full grammar; lazy evaluator with closures, `each`, `try`/`otherwise`, `meta`, sections. 637 library names (`pbi_m::library_names()`): 493 functions (`Table.*` 102, `List.*` 71, `Number.*` 49, `Text.*` 42, `Date.*` 32, `BinaryFormat.*`, `Type.*`, `Xml.Document`, Well-Known Text geography and geometry, `Uri.*`, `Csv.Document`, `Json.Document`, …), 53 `*.Type` values and 91 constants, plus the `#date`/`#table`-style intrinsics. `AzureStorage.Blobs` resolves through the offline blob map only; every other data-access function (`Sql.*`, `Web.*`, `File.*`, `SharePoint.*`, …) returns "unsupported" and the table offers "Load CSV manually…". Deviations (numbers are `f64`, no query folding, cultures ignored) are listed in the `pbi_m::eval` module docs.
- **Visual filters** (`pbi-render`): categorical and tuple `In`/`Not In`, advanced comparisons and `Between`, contains/starts-with, blank tests and Top N are applied; relative-date filters and a few rare forms are reported as "not applied" (matrix in the `pbi_render::query` module docs).
