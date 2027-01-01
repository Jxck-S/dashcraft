# Visual support

How `pbi-render` draws each Power BI visual type, which formatting objects it honours, which Power BI service behaviours it reproduces, how it differs from the service, and what the app can do with it interactively. The summary matrix is in [FEATURES.md](FEATURES.md#supported-visuals); the implementation notes live in the module docs of `crates/pbi-render/src/visuals/`.

Contents: [pipeline](#pipeline) · [common behaviour](#common-behaviour) · [conditional formatting](#conditional-formatting) · [per visual](#per-visual) · [interaction](#interaction-summary) · [render verification](#render-verification) · [known gaps](#known-gaps)

## Pipeline

1. **Query** (`pbi_render::query`): the visual's `queryState` projections, report/page/visual filters, other slicers' selections and another visual's selected data points (per the page's `visualInteractions`) become `EVALUATE SUMMARIZECOLUMNS(…)` (or `ROW(…)`) run by `pbi-dax`. Inputs of [conditional formatting](#conditional-formatting) rules that are not in the visual are added as hidden values. The result is a Power BI-shaped **DataView** (`Single`, `Categorical`, `Table`, `Matrix`) with formatted cells (each with its [effective format string](#dynamic-format-strings)).
2. **Layout** (`pbi_render::layout`): page scaling (`FitToPage`, `FitToWidth`, `ActualSize`), paint order (z, then tab order), groups, and each visual's container (border, title, padding) → a content box.
3. **Draw** (`pbi_render::visuals`): `render_visual` dispatches on `visualType` and draws into a scene graph in page units, with theme lookups (`pbi_render::theme`) and text measured with the bundled fonts (`pbi_render::text`).
4. **Output**: deterministic SVG (`pbi_render::svg`, used by the app) or PNG (`pbi_render::png`, resvg; used by `dashcraft render` and the golden tests). Interactive elements carry hit ids (`data-hit` in SVG).

Support levels used below: **Full** — the common formatting objects are honoured and the layout follows the service; **Partial** — the common options render, gaps are listed; **Placeholder** — a light box with the visual type and its bound fields (`Role: field, field`).

Verification ([details](#render-verification)): every type is covered by synthetic tests (`crates/pbi-render/tests/visuals_*.rs`); every page of the Acme Outfitters example (`reference/examples/acme-outfitters/`, which uses most visual types) is rendered by deterministic snapshot tests and checked against the example's expected values; every page of the Microsoft sample reports renders without panicking, with the expected visual counts. No Power BI renders are committed: pages are compared with Power BI exports only when optional local golden images exist. The "service behaviour reproduced" notes below describe what the renderer implements; the scatter, funnel, gauge, treemap and waterfall layouts follow Microsoft Learn's documentation and screenshots of those visuals. `cargo run -p pbi-render --example render_more_visuals` renders them end to end on a synthetic model (`target/tmp/more-visuals/page.png`). Conditional formatting and dynamic format strings are covered by `crates/pbi-render/tests/conditional_format.rs`; `cargo run -p pbi-render --example render_cond_format` renders them (`target/tmp/cond-format/{tables,formats,charts}.png`). The decomposition tree, key influencers and Gantt are ported from BIcraft ([ADR-0031](adr/0031-bicraft-port-and-platform-expansion.md)); their layouts follow Desktop observed as a black box and are covered by `crates/pbi-render/tests/visuals_ported.rs`. [DashCraft's own visual types](#dashcrafts-own-visual-types--partial) (`dashcraft…`, which Power BI does not have) are ported the same way and covered by `crates/pbi-render/tests/visuals_extended.rs`.

## Common behaviour

### Container (`visualContainerObjects`)

| Object | Honoured properties |
|---|---|
| `background` | `show`, `color`, `transparency` (an invisible, hit-testable rectangle when hidden) |
| `border` | `show`, `color`, `width`, `radius` (rounded corners clip the content) |
| `dropShadow` | `show`, `color`, `transparency`, `position`, `preset`, `angle`, `shadowDistance`, `shadowBlur`, `shadowSpread` |
| `padding` | per side; default 5 px (none for shapes) |
| `title` | `show`, `text` (default: an auto title from the fields), font family/size/color/bold/italic/underline, `alignment`, `titleWrap`, `background`, `transparency` |
| `visualHeader` | read, never drawn (the service shows it only on hover) |
| `visualLink` | button actions (see `actionButton`) |

Container lookups fall back to `objects` for schema ≤ 2.2 files without `visualContainerObjects`. With a 1 px border and the default 5 px padding, a table's header starts 6 px inside the visual and a chart title's cap height sits about 5 px below the top edge, as in the service.

Page: `background` and `outspace` colours and transparency; display option; hidden pages are listed but greyed in the app. Groups paint their own container before their first child; visuals inside a hidden group are hidden. Hidden visuals (`isHidden`) are neither queried nor drawn.

### Theme and property precedence

`pbi_render::theme` deep-merges the built-in fallback theme ← the report's base theme ← its custom theme. A property `object.prop` resolves from the first source that has it: the visual's `objects` / `visualContainerObjects` (default selector) → theme `visualStyles[visualType][preset]` → `visualStyles[visualType]["*"]` → `visualStyles["*"]["*"]` → built-in defaults. Colours accept literals, `ThemeDataColor{ColorId, Percent}` (ColorId 0 white, 1 black, 2–9 `dataColors[0..8]`, shaded by `Percent`) and theme colour names. Text classes (`callout`, `title`, `header`, `label` and the derived `largeTitle`, `semiboldLabel`, `boldLabel`, `largeLabel`, `smallLabel`, `lightLabel`, `largeLightLabel`, `smallLightLabel`) follow Power BI's theme documentation. Values that do not decode (`fontSize: 'abc'`) fall through to the next source.

### Fonts and text

- Only bundled faces are loaded, for measurement and PNG output, so renders are identical on every OS: **Selawik** (Light 300, Semilight 350, Regular 400, Semibold 600, Bold 700; SIL OFL 1.1), which has Segoe UI's metrics, and **Carlito** 1.104 (Regular, Italic, Bold, Bold Italic; SIL OFL 1.1), which has Calibri's advance widths and vertical metrics.
- `Segoe UI*` and `wf_segoe-ui_*` map to Selawik by weight; `DIN`, `Arial`, `Helvetica` and unknown families to Selawik Regular; `* Semibold`/`* Bold` names to those weights. The first family of a CSS list decides.
- **Calibri** (`Calibri`, `Calibri Light`, `Calibri Bold`, CSS lists starting with Calibri) renders with Carlito: Regular below weight 600 (Calibri Light has no Carlito counterpart and uses Regular), Bold from 600, italic faces for italic text. Text is measured and drawn at its nominal size with Calibri's line box (1950/550 per 2048 em: `line-height: normal` 1.22 em), in textboxes, cards and grids alike (Carlito is metric-compatible with Calibri).
- **DIN** (used by some themes' `title` class and slicer headers) has no open metric-compatible font: it renders as Selawik Regular, about 4% narrower than the service's DIN. Grids still condense Arial Narrow horizontally (width factor 0.82).
- Font sizes are points (`px = pt × 96/72`); lines use the family's `line-height: normal` (Segoe UI: 2724/2048 em, baseline at 2210/2048 em; Calibri: 2500/2048 em, baseline at 1950/2048 em).
- The SVG uses `font-family="Selawik, 'Segoe UI', sans-serif"`, or `font-family="Carlito, Calibri, sans-serif"` for Calibri; the app declares the same bundled faces (`app/src/app.css`), so on-screen text matches what was measured.

### Places in a chart

Measured on pictures of the service with synthetic data, in px unless it says otherwise:

- Charts: the baseline of a value label is .32 of its size under the gridline; labels slant by 35 degrees when they don't fit side by side; charts less than 75 high drop the legend. The labels along the bottom need a visual of 100 high and the title under them 145; the labels on the side need 100 of width and their title 210. A date axis leaves room for half of its last label.
- Data labels: those of the columns are placed first, then those of the lines, from the ends, the extremes and the turns inwards; a label that finds no room is left out. Inside a bar the text is white unless the bar is light; in a combo chart it keeps its own color. Labels are drawn over the lines of a combo chart.
- Places inside a column (`labels.labelPosition`): a label at the end or the base stands 5.4 from it, 2.2 more with a background, and needs that room and its own height; one in the middle needs its own height. With such a position set, the text is cut to 10 less than the width of the column, and left out when it is still too wide with its background. A combo chart keeps room above its highest column wherever the label stands.
- The box behind labels and totals (`enableBackground`) is 8 wider than the text on both sides and black, 10% opaque and 70% in a combo chart, unless `backgroundColor` and `backgroundTransparency` say otherwise. A combo chart has one without being asked, in white. Beside a horizontal bar it starts 4 after the end, and that of a total passes a fixed `start` or `end` of the axis by 4 at most; inside a bar, a box that is higher than the bar is left out with its label.
- A value axis grows so that the label after the highest value fits, and with negative values also the one after the lowest, whatever the order of the bars. In a narrow chart that room is up to 5 less than the labels need: the label of the longest bar then stands inside it, in the middle when it just fits, or 8 or less after its end when it doesn't fit inside or `labelPosition` is `OutsideEnd`.
- When the labels of both sides take the whole width, the bars keep their own axis and a label without room is left out; Power BI draws those over the bars.
- The total of stacked bars stands 8 after the end of the bar, that of stacked columns above it, or under it when the total is below zero; a total of zero has no label. An axis with a fixed `start` or `end` keeps it: a total that no longer fits stands at the edge of the plot, a label inside its bar.
- The numbers on a value axis have thousands separators when the field has no format (`1,200`), and follow its format otherwise. The X axis of a scatter chart shows whole numbers under 10,000 bare (`8000`, not `8K`) when the field has no format or `0`. The first number under horizontal bars keeps room for its left half: with short names, or none, the bars start further right.
- Labels with automatic units: the unit (K, M, bn) follows the largest value; in a chart with an axis they have two decimals while the step of that axis is under 1 of the unit, one while it is under 10, and none above that; pies and donuts look at the largest value instead of the step. A label in the smaller unit of its axis keeps the decimals of its own unit: 3,061,000 beside an axis in thousands reads `3061.0K`. A format's own prefix (`€ `) stays in front. A label that shows another measure (`labels.dynamicLabelValue`) in a chosen unit keeps two decimals, zeros included.
- `labels` settings of one measure, its `labelPosition` too, hold for that measure only when a chart has several. An axis has the format of its first measure that has one, also when a measure's formula gives it.
- A label at the first or last point of a line stands above or below it, never beside it, and is left out where another label is in its place.
- Names under the columns are level when each takes at most the width of its category less 3.93; that is the length of the axis divided by the categories plus 0.8. Otherwise they wrap at spaces, unless a name without a space is too wide, or more than half of the names, rounded up, would show more letters when slanted; else they slant (upright in a chart that scrolls). A wrapped line may be 4.2 narrower than its category, and a word wider than that is cut. The first slanted name moves the plot to the right, by at most 35 from the edge, and is cut there.
- Slanted labels: with a title under them they are cut at a quarter of the visual's height, without one they may take 11 more. Names of the inner levels stand upright when they are wider than their group.
- Series names (`seriesLabels.show`) stand after the last point of each line, in the color of the labels; one that would cover another, or whose last point is outside a fixed axis, is left out; the title under the plot is centred over the plot and those names together. In the legend a line may show as a line through its marker (`legend.legendMarkerRendering` `lineAndMarker`).
- Zoom sliders (`zoom.show`, with the labels of the axis under or beside them with `showLabels`) stand between the title and the labels of their axis and are drawn at their full range.
- A stack of a single measure without a legend has its labels after its end, like a clustered bar. A color set for the only measure shows in the legend, not on the bars.
- Lines have round ends; a point on its own has a radius of 4.5, however wide the line. The steps of a value axis are 1, 2 or 5 times a power of ten, for 3, 5 or 8 ticks by the height of the plot.
- A second value axis follows the same rule; a line or area chart always draws it for its `Y2` fields, whatever `secShow` says, and reads its settings from `y2Axis` (`show`, `secTitleText` and the others), and its title follows `secShowAxisTitle` and else `valueAxis.showAxisTitle`. A chart with only `Y2` fields has no first value axis.
- Areas fill towards zero, up to the edge of the plot nearest to it when zero is outside the axis (the bottom for only positive values, the top for only negative ones); so does an area under a line (`areaShow`). All areas, of both axes, lie under all lines. The axis of a stacked area chart includes zero, except with a single series: that is an ordinary area chart. Stacked areas ignore `Y2`. A fixed `start` or `end` cuts lines and areas at the edge of the plot, at most 1 past it, markers too; a point outside it has a label only when that reaches into the plot.
- When the second axis of a combo chart is on automatic (`valueAxis.secShow` not set), both share one axis if their rounded ranges overlap by at least a tenth and neither has a fixed start or end (`start`, `end`, `secStart`, `secEnd`); when neither axis fills its ticks, both are drawn again with the count of the axis that has most, except next to a fixed start or end, and except that two axes with only lines keep their own range. The second value axis has short ticks, and a hidden value axis has no gridlines.
- An axis whose values are all the same runs a fifth of that value to both sides, rounded up to a whole number from 1, with at most one tick per whole number; one bar on a number or date axis is as wide as one of three.
- Axes: a bar chart cuts the names that need more than their column to 10 less than that column. Group names under the categories keep 4 free.
- Every value of the value axis is shown, also where they overlap; its numbers take at most a quarter of the inner width and are cut to 10 less than that. The numbers of a second value axis keep the room that the font of the first axis needs; larger ones run over the title and are cut at the edge of the visual.
- With several fields on the category axis the outer names stand in their own columns beside horizontal bars, with separators; one category has its separators too, except at the ends of the plot. The baseline of an upright title is its font size minus 3 from the edge, whatever the font.
- Pies and donuts: the radius is 80% of half the smaller side of the plot, and with labels that half shrinks towards a third as the plot gets taller than wide; a line runs from .82 to .9 of the outer radius and then 10 sideways.
- The labels are placed in the order of the slices, and each keeps clear of those before it, its own line included. A label stands at the middle of its slice, else at a quarter of it, on one line when there is room for all but its first part a second time, on two lines in the middle when 40 stay free beside them, and otherwise where there is most room, cut to fit. Labels stay within the height of the plot; one without room for a digit is left out but keeps its place. Labels at one height keep 0.7 free between them.
- Shares have at most two decimals, without zeros at the end. `labelStyle` `Data` shows the value and `Both` the category and the value; any other name that Power BI does not know (`Data value`, `Category, data value`, `All detail labels`) shows the category.
- A vertical legend is centred with a pitch of its line height plus 5/8 of its size; when it has more names than fit, its arrow takes 22, or 15 with a title.
- A category is at least 20 wide, or `preferredCategoryWidth` when that is 20 to 500; a chart without room for all of them scrolls. Bars out of view still count for the axis and for the room of the labels.
- Labels with a box keep 4 free at both sides of their text.
- The shorter side of a chart limits the size of its axis numbers, names, axis titles and data labels, whatever the report asks: at most 9 pt when the content is less than 240 wide or high, 12 under 320, 16 under 460 and 24 under 540. A legend is limited only under 240, and only when the report sets no size for it. Pies and donuts keep the size of their labels.
- Beside a marker the label above a point may reach 0.08 of the radius of that marker over the top of the plot.
- An empty title (`''`) leaves no room for a title.
- Not reproduced: the lines of a forecast (the service computes them on its own servers).

### Interactive re-render cost

The app re-renders the page on every interaction (`render_interactive_page`). Two caches keep that proportional to what changed:

- **Visual cache** (`pbi_render::visuals::cache`): each visual's content group, interactive geometry and dropdown popup are cached by a content fingerprint of its inputs: the visual definition (`objects`, position, …), its laid-out frame, the theme, its query result, its view state (scroll, expansion, dropdown, search) and the selections it reads (its own slicer selection; the point selection when it is the cross-filter source). Keys are content hashes, not revision counters: scrolling one table re-renders that table only, going back to an earlier state is a hit, and a cached group can never be stale. Output is byte-identical with or without the cache (tested on synthetic pages and on report pages). The cache is LRU-bounded (2048 renders, 250 000 scene nodes).
- **Scroll steps do no work proportional to the data.** `PageData::id` (set by `query_page_data`) lets renders remember each result's content hash instead of re-hashing it, and a table's or matrix's grid model, style and measured layout are kept per data, definition, frame and expansion ("prepared grids", up to 1 000 000 cells), so a scroll step only lays out and draws the visible rows. Interactive renders no longer copy every DataView into `RenderedPage::data` (only `render_report_page` fills it).

Measured with `cargo run --release -p pbi-render --example bench_scroll` on a 25-visual report page (Apple M4 Pro): a table scroll step renders in 0.19 ms instead of 0.75 ms (24 of 25 visuals reused; SVG 0.27 ms), an unchanged re-render takes 0.17 ms, and a slicer selection re-renders 16 of 25 visuals (0.46 ms instead of 0.54 ms, after its 1 ms query). On the 50 000-row synthetic table (`cargo xtask perf --scenario P01`) a scroll step (render + SVG) went from 25.6 ms to 0.75 ms at p95.

### States

| State | Drawing |
|---|---|
| Query error (unknown field, unsupported DAX function, cancelled, …) | ⚠ icon and "Can't display this visual"; the app tooltip shows the message and the failing measure's DAX. `dashcraft render` reports it and exits 2 |
| Filter that cannot be applied (relative date, …) | the visual renders without it; the warning is listed in `render --json` (`warnings[]`) |
| Data cut at the query limits (30,000 rows; 1,000 categories; 60 legend values of a line or area chart, of the others up to 10,000 or a million cells, but at least 60) | nothing is drawn for it, as in Power BI; every visual reports `truncated` in `render --json` |
| BLANK | empty in value cells; `(Blank)` in single-value cards and in category, slicer and matrix header cells |

### Queries per visual type

| Visual type | Roles → query | DataView |
|---|---|---|
| `textbox`, `shape`, `basicShape`, `actionButton`, `image`, navigators, groups | no query | `Empty` |
| `card`, `cardVisual` | every role → values | `Single` (one field) or a one-row `Table` |
| `slicer`, `advancedSlicerVisual`, `listSlicer`, `textSlicer` | `Values` → group columns, evaluated without the slicer's own selection | `Categorical` + slicer selection |
| `tableEx`, `table`, `multiRowCard` | `Values`: columns → group, measures and aggregations → values | `Table` (+ totals) |
| `pivotTable`, `matrix` | `Rows`, `Columns` → levels; `Values` → values | `Matrix` (subtotals at every level) |
| pie, donut, `funnel`, `treemap` | `Category` (treemap: `Group` and `Details`) → categories; `Series` → series; `Y`/`Values` and others → values | `Categorical` |
| `scatterChart` | `Category`/`Details` (and `Play`) → categories; `Series`/`Legend` → series; `X`, `Y`, `Size`, `Tooltips` → values: one row per Details × Legend value | `Categorical` |
| `waterfallChart` | `Category` → categories; `Breakdown` → series; `Y` → values | `Categorical` |
| `gauge` | `Y`, `MinValue`, `MaxValue`, `TargetValue` → values (no category: one row) | `Categorical` |
| bar, column, line, area, combo, other `*Chart`, `kpi`, `map`, `filledMap`, `shapeMap`, `azureMap` | `Category`/`Axis`/`Details`/`Group`/`Rows`/`Location`/`Play` → categories; `Series`/`Legend`/`ColorBy`/`Breakdown` → series; `Y`, `Y2`, `Tooltips`, `Size`, `X`, … → values | `Categorical` |
| `decompositionTreeVisual` | `Analyze` → the root value; one query per level shown: the value by that level's `ExplainBy` column under the selected members above | `Table` with `decomp` ([`DecompTree`](#decompositiontreevisual--partial)) |
| `keyDriversVisual` | no query (the analysis is not reproduced) | `Empty` |
| `ganttChart`, the MIT Gantt (`Gantt1448688115699…`) | columns → group, measures → values, one row per task | `Table` |
| [DashCraft's own types](#dashcrafts-own-visual-types--partial) (`dashcraft…`) | grouping wells → group columns (a numeric column too: a histogram's values), measure wells → values (a plain column summarized by its default aggregation); one row per combination of the grouping fields, at most 30,000 | `Table`, read by role |
| anything else | columns → group, measures → values | `Table` (placeholder data) |

- **Implicit measures**: a plain column in a value role uses the model's `summarizeBy` when it is an aggregation; otherwise `SUM` for numbers and `COUNTA` for other types; on cards a text column shows its first value. Explicit aggregations map to `SUM`, `AVERAGE`, `MIN`, `MAX`, `COUNTA`, `DISTINCTCOUNT`, `MEDIAN`, `STDEV.P`, `VAR.P`.
- **Sorting**: the visual's `sortDefinition` (honouring a column's `sortByColumn`); otherwise every chart by category ascending, as the service does for a report file without a saved sort, tables by the first column, slicers and matrix row and column levels ascending (by each column's `sortByColumn` when it has one). Text sorts case-insensitively, BLANK first, and signs before digits before letters (`> 90 days`, `1-30 days`, `Over`). A treemap always goes from the largest value to the smallest, whatever the saved sort.
- **Totals** are re-evaluations with fewer group columns (correct for non-additive measures). `ALLSELECTED` and `ISINSCOPE` work inside visuals.
- **Filters**: categorical and tuple `In`/`Not In`, advanced comparisons and `Between`, `And`/`Or`/`Not`, contains/starts-with, blank tests and Top N are applied at every level; measure conditions on the visual's rows; relative date/time filters against the session clock (skipped with a warning when none is set); auto date/time levels and a few rare forms are reported as not applied. Report filters do not affect visuals whose tables have no relationship path to the filtered table (a card over an unrelated table keeps its unfiltered value). `isHiddenInViewMode` and `isLockedInViewMode` only affect the Filters pane.

### Dynamic format strings

A measure's format string can depend on the cell: a calculation item's `formatStringDefinition` (a `YOY %` item formats as a percent whatever the measure's own format), or the measure's own `formatStringDefinition` (for example by magnitude). As Power BI's visual queries carry a format-string column next to such a measure, the semantic query evaluates the **effective format string** of every cell of a measure that may have one (a measure with a `formatStringDefinition`, or any measure while a calculation group with format strings is filtered or grouped by the visual, or has a formatted `noSelectionExpression`) in one batch per measure and result set (`pbi_dax::EvalContext::evaluate_measure_format_strings`), formats the cell with it and keeps it in the cell (`CellValue::format`) when it differs from the column's format string. Measures without dynamic format strings cost nothing extra.

- **Cards, tables, matrices**: the cell text uses the effective format string (`82.4%` under `YOY %`, `$960` without it; totals and subtotals without the item use the measure's own).
- **Chart data labels and tooltips**: each value is formatted with its own format string (percent values stay percents when display units apply to currency values). Value axes keep the field's format string. While another visual highlights the chart, labels show the highlighted value (none when it is blank) and tooltips add a "Highlighted" line.
- Implicit measures (aggregations) never have dynamic format strings (calculation items do not apply to them).

### Field parameters

A field parameter (M11.2; Modeling → New parameter → Fields) is a calculated table of `("Display name", NAMEOF('Table'[Field]), order)` rows. A visual role that uses one — Desktop's `queryState.<role>.fieldParameters` entry (the role keeps the fields resolved when the report was saved, and the entry's `index`/`length` say which come from the parameter), or the parameter's display column bound directly (`report.visual.addField`) — is queried with the fields the parameter's rows **visible in the visual's filter context** name: a slicer on the display column, or a report, page or visual filter on the parameter, picks them; nothing selected means every field. Fields come in the order column's order, each labelled with its display name and queried as if it were bound to that role itself; a field that is no longer in the model is skipped with a warning. Slicers on the display column list the parameter's rows (sorted by the order column) and are never expanded. The summarized and underlying data exports (`export.visualData`) use the same fields (`crates/pbi-render/tests/field_parameters.rs`; Acme's `fieldParameter` case in `expected.json`). Not yet: switching a drillable chart's hierarchy levels through a parameter, and authoring Desktop's resolved-projections shape (the editor binds the display column).

## Conditional formatting

`pbi_render::conditional` reads the conditional formats that Power BI stores in a visual's `objects` (semantic-query expressions instead of static values) and applies them per cell; the query adds the fields the rules are based on as hidden values (so a rule "based on" `[Margin]` works without `[Margin]` in the visual, with the summarization of the rule's input). As in Power BI, a hidden formatting measure that is never BLANK keeps rows of a table whose visible values are all BLANK. A chart draws no category or series for a measure that is only read by such a rule or only fills a tooltip.

| Format style | PBIR | Supported |
|---|---|---|
| Gradient (color scale) | `{"FillRule": {"Input", "FillRule": {"linearGradient2" \| "linearGradient3"}}}` | 2 or 3 colors; minimum/center/maximum from the data (lowest, mean of lowest and highest, highest over the formatted cells that are not totals) or numbers (`value`); values outside the range take the end colors; empty values (`nullColoringStrategy`) as zero (default), not colored or a specific color |
| Rules | `{"Conditional": {"Cases": [{"Condition", "Value"}], "DefaultValue"}}` | Comparisons (`=`, `>`, `>=`, `<`, `<=`), `And`, `Or`, `Not` over numbers, text (case-insensitive) and the input; first matching rule wins; "is blank" (`= null`) matches BLANK, which matches no numeric comparison; percent-of-range bounds written with `Arithmetic` over the visual-wide `Min`/`Max` (or `Percentile`) of the input, also inside a `ScopedEval` with an empty scope |
| Field value | a `Measure`, an `Aggregation` (First = `Min`, Last = `Max`, …) or a `Column` | CSS colors: `#RGB`, `#RRGGBB`, `#RRGGBBAA`, `rgb[a]()`, `hsl[a]()`, the CSS color names, `transparent` |
| Data bars | `dataBars: {positiveColor, negativeColor, axisColor, reverseDirection, hideText, minValue, maxValue}` | The cell's own value from the minimum (default: the lowest value, or 0 when all are positive) to the maximum (default: the highest, or 0 when all are negative); positive and negative colors (defaults: the first data color and `#D64554`), an axis line (default `#252423`) where the range crosses zero, right-to-left, "show bar only"; values only, never totals; drawn 2 px inside the cell under the text |
| Icons | `icon: {kind, layout, verticalAlignment, value}` with rules or a field value | Built-in icons drawn as simple vector shapes (circles, rimmed traffic lights, squares, diamonds, triangles up/down/dash, arrows in five directions, flags, check marks, crosses, exclamation marks, stars (empty to full), signal bars), from names such as `circle_green` or `ArrowUpGray` (word-based, case-insensitive); before or after the value or alone (`IconOnly`), top/middle/bottom aligned; they count in auto-sized column widths |

Where they apply:

| Visual | Objects | Cells |
|---|---|---|
| `tableEx`, `table` | `values` and `columnFormatting` entries with `selector.metadata` = the column's query ref: `backColor`, `fontColor`, `dataBars`, `icon` | `selector.data[].dataViewWildcard.matchingOption`: `1` values (default), `2` the totals row, `0` both |
| `pivotTable`, `matrix` | as tables, per value field | values = rows at the lowest visible level × non-total columns; totals = subtotal and grand-total rows and columns; expanded parents shown without subtotals are not formatted |
| All | every other color without a data selector, such as `title.fontColor`, `background.color`, `border.color`, `labels.color` or `columnHeaders.fontColor` | once per visual, under its own filters: gradients, rules and field values over measures and aggregations (CSS colors and names of the theme, such as `good`; alpha is ignored; without a matching rule the default color stays) |
| Charts without a legend field | `dataPoint.fill` for every point (`dataViewWildcard` or `roles: ["Category"]`, without `selector.metadata`) | per category (per point for scatter). Columns, bars and ribbons need one measure; a combo chart colors its columns, never its line; a line or area colors only its markers, which it then shows. A color set for one point (`scopeId`; the marker of a line) wins, and points no rule colors keep their usual color |
| Line and area charts with one measure, without a legend field | `lineStyles.strokeColor` and `lineStyles.markerColor` for every point | the line (and area), or its markers. The line changes color halfway two points (`segmentAlignment` `left`: at the start of the segment, `right`: at its end) or blends with `segmentGradient`; a marker rule shows only the markers that get a color |
| Charts with one or more legend fields | `dataPoint.fill` and `lineStyles.markerColor` with the selector Power BI writes for legend values (`roles: ["Series"]` with `hierarchyMatching`) | per legend value, evaluated for each value (each combination with several fields) over all categories; a color set for one value (`scopeId`) wins; the legend shows the same colors. The line of a combo chart keeps its default color |
| `pieChart`, `donutChart` and `treemap` with details | `dataPoint.fill` with `roles: ["Category"]` or `["Group"]` | per category or group; its details share the color |

Power BI ignores a chart rule with any other selector, and so does DashCraft, without a warning. A `dataPoint.fill` without `selector.data` is evaluated once for the visual; there a gradient gives the default color, and so do a color set for the only measure of a column or bar chart and a color of a line without a measure. A funnel ignores its legend field. Colors keep their alpha (`#RRGGBBAA`, `rgba()`), and `transparent` gives the default color.

Column, bar and scatter charts with a gradient for every point show its scale where the legend would stand (`legend.position`, `showTitle`, `titleText`, `labelColor`). At the left or right it takes at most half the width; a chart too narrow for that gets it at the top, with a shorter title. The scale also shows when the rule names a measure and so colors nothing. A fixed `lineStyles.strokeColor` or `markerColor` counts only in a chart with one line, and `dataViewWildcard.matchingOption` makes no difference in charts. These rules come from pictures of the Power BI service.

The conditional color replaces the column's background (`columnFormatting.backColor`), the row band and the text color, as in Power BI. Rendering stays deterministic (no images, no fonts other than the bundled ones), and the per-visual render cache keys on the formatting objects and on the query result, hidden values included, so changing a rule re-renders exactly the affected visual.

**Not supported** (the visual renders without that format and the query reports a `not applied` warning in `render --json`): fill rules other than the two linear gradients, `scopeId` (single data point) selectors, rules without a target column, gradients and rules over columns on colors that are the same for the whole visual (for titles, backgrounds and borders without a warning), `dataPoint.fill` on a waterfall (its colors are `sentimentColors`, which take gradients, rules and measures), rule inputs that are not in the model or fail to evaluate, web URL formatting and image (URL) icons (a field-value icon that is not a built-in icon name draws no icon).

## Values from a measure

A text, number or color that is bound to a measure or an aggregation (`{"expr": {"Measure": …}}`, the *fx* button), such as a title, a button text or the `start` of an axis, shows the value of that measure under the visual's own filters. When the measure fails, the property keeps its default and a `not applied` warning names it.

## Shared colors on a page

Charts that color by the same field give each value one color, as in Power BI: a team that is light blue in a donut is light blue in the treemap beside it. It holds for the categories of pies and donuts, the groups of treemaps, and the legend fields of column, bar, line, area, ribbon, scatter and combo charts.

Each field has its own row of theme colors, and a value takes the next one when a chart first uses it. The line of a combo chart has the first color of that row that is still free, without taking it, also when the line has a color of its own; when one color covers all its columns, the line has the first theme color. A value that the filters of the chart hide takes no color.

A color set for a value in one chart stays in that chart, and so does one color for every legend value or slice (`dataPoint.defaultColor`, or a `fill` for every point; a `fill` without a selector is ignored, also with one legend value left; the slices of a pie of only measures follow `defaultColor` and not the `fill` for every point). The measures of a pie or donut share the color and the legend entry of their category. Charts without a legend field, charts with a rule per legend value or category, and charts with several measures and a legend keep their own colors.

**Difference**: Power BI hands out the colors in the order in which its queries finish, over all pages opened so far, so the same page can have other colors the next time. DashCraft goes over the charts of one page from top to bottom and then from left to right.

## Per visual

### `textbox` — Full

- **Honoured**: `objects.general.paragraphs[].textRuns[]` (`value`, `url`, `textStyle`: `fontFamily`, `fontSize` in pt/px/number, `fontWeight`, `fontStyle`, `textDecoration`, `color`), `horizontalTextAlignment` (`justify` renders left), `listType` (bullets, numbers), `indentLevel`. Unstyled runs use Segoe UI 10 pt in the theme foreground; links use the theme `hyperlink` colour, underlined.
- **Service behaviour reproduced**: greedy word wrap across runs (long words break between glyphs), `\n` hard breaks, no paragraph spacing; each line box includes a Segoe UI 12 px strut (the editor's paragraph font), which reproduces the service's baselines (9 pt Calibri bullets on a 16 px pitch, a 22 pt spacer paragraph 39 px tall); list markers right-aligned in a 1.2 em box; text top-aligned (textboxes have no vertical alignment); an 8 px `#C8C8C8` scrollbar thumb when the text overflows.
- **Differences**: Calibri renders with Carlito (same advance widths and line metrics, slightly lighter strokes than the service's Calibri); a single-line title textbox can sit 1 px higher than the service's.
- **Interaction**: none; links are not clickable.

### `shape`, `basicShape` — Full

- **Honoured**: `shape.tileShape` (also `shapeType`): rectangle, rounded rectangle, oval, line, triangle, right triangle, pentagon, hexagon, octagon, parallelogram, trapezoid, diamond, arrows (four directions), chevron, pentagon arrow, heart, plus, star, and four tab shapes; unknown names draw a rectangle. `roundEdge`, `fill` (`show`, `fillColor`, `transparency`), `outline` (or legacy `line`: `show`, `lineColor`, `weight`, `transparency`; drawn inside the bounds), `rotation.shapeAngle`, `text` (font, horizontal and vertical alignment).
- **Service behaviour reproduced**: shapes cover the whole container inside its border (padding does not apply) and are clipped to it. Defaults: fill theme data colour 1, outline that colour darkened 50%.
- **Verified**: synthetic tests (`visuals_basics.rs`: full-container fills, outlines, rotation, lines, text) and the Acme Outfitters render snapshots.
- **Interaction**: none.

### `actionButton`, `pageNavigator`, `bookmarkNavigator` — Full

- **Honoured** (default state only): `shape.tileShape`, `roundEdge`; `fill`; `outline`; `icon` (`show`, `shapeType`: blank, back, forward, left/right arrow, information, help, Q&A, bookmark, reset, filter, clear, apply; `lineColor`, `lineWeight`, `lineTransparency`, `fillColor`, `padding`; `icon.image` replaces the shape); `fill.image` over the fill; `text` (font, alignment; the icon sits on its left).
- **Service behaviour reproduced**: the icon is a square of the content's shorter side; the Back icon is an arrow in a circle (10% strokes, `#605E5C`), as on the service's 40×40 button.
- **Actions** (`visualLink`): `Back`, `PageNavigation`, `Bookmark`, `Drillthrough`, `WebUrl`, `QnA`, `ApplyAllSlicers`, `ClearAllSlicers`; `show = false` disables it.
- **Interaction**: Back returns to the previous page in the app's navigation history; page navigation opens the target page; Clear all slicers clears both applied and pending selections; Apply all slicers applies the pending slicer selections (while a visible one is on the page, slicer selections wait for it; see the slicer section); Web URL shows the URL with Copy link (never opened); a bookmark button applies its bookmark (page, slicer selections, cross-filter; the status bar names the parts not applied yet); a drillthrough button drills through from the page's selected data points to its page (filtered on their values, keeping the source page's and visual's filters with "Keep all filters"; a cross-report drillthrough page of another report of the document is a target too; without a selection it says to select a data point); Q&A shows "not available".
- **Navigators**: one button per page (`pageNavigator`; hidden and tooltip pages only with `pages.showHiddenPages` / `showTooltipPages`) or per bookmark (`bookmarkNavigator`; the group `bookmarks.bookmarkGroup`, else every bookmark; `hideDeselectedBookmark`), laid out by `layout.orientation` (horizontal, vertical, grid with `rowCount` / `columnCount`) `cellPadding` apart, each with the button `shape`, `fill`, `outline` and `text`. The current page, or the bookmark applied last (else `bookmarks.selectedBookmark`), uses the `"$id": "selected"` fill, text and outline colours, by default the theme foreground with background-coloured text (an assumption: Desktop's default selected style is not verified). Clicking a button goes to its page or applies its bookmark; clicking the selected bookmark applies `deselectionBookmark` when `allowDeselectionBookmark` is on.
- **Verified**: synthetic tests (`visuals_basics.rs`: icons, text, actions; navigator items, selection, orientation, bookmark groups and deselection); the navigator click (`page_navigator_on_the_example_report`); the Acme render snapshots.
- **Gaps**: hover/pressed/disabled states are not drawn; navigators ignore per-page `pages.showPage`.

### `cardVisual` (new card) — Full

- **Honoured**: one tile per value field (or per category value) in a grid of up to `layout.maxTiles` per row (theme 3) `cellPadding` apart; `layout.paddingUniform`, `layout.alignment`; tile `padding`; `value.*` over the `callout` class and `label.*` over `label` (`position` `belowValue`/`aboveValue`), `spacing.verticalSpacing`; tile `border` and `outline`, `shapeCustomRectangle.tileShape` (rounded corners); `fillCustom`, `cardCalloutArea`; `accentBar`; reference labels (`*reference*` roles) with an optional `divider`.
- **Service quirks reproduced**:
  - **Inner tile border**: the tile draws its own border, narrower than the container, when `border.show` or `outline.show` (on by default, theme `backgroundLight`). Reports that turn both off usually draw the container border with padding 0 instead.
  - **Label clipping below ~100 px**: when value + label are taller than the tile, the block is top-aligned and clipped, so the label disappears first (with typical paddings, below about 100 px of card height). Values and labels clip at the tile edge without an ellipsis.
  - **Font sizes**: `value.fontSize` and `label.fontSize` are honoured.
- **Verified**: synthetic layout tests (`visuals_basics.rs`: value and label positions, clipping, tile borders) and every card value of the Acme Outfitters pages ([render verification](#render-verification)).
- **Interaction**: none (cards are not selectable data points).

### `card`, `multiRowCard` — Full; `kpi` — Partial

- **`card`**: the value (`labels.*` over `callout`) centred and shrunk to fit the width, with the category label below (`categoryLabels.*` over `largeLightLabel`, 12 pt `#605E5C`) when `categoryLabels.show`.
- **`multiRowCard`**: one block per row: an optional leading group column as the card title (`cardTitle.*`), then each field as value (`dataLabels.*`) over its name (`categoryLabels.*`), flowing left to right; accent bar (`card.barShow`, `barWeight`, `barColor`) and separator (`card.outlineColor`, `outlineWeight`).
- **`kpi`**: the last non-blank `Indicator` value (`indicator.*`), coloured by `Goal` with `status.direction` (theme `good`/`bad`), `Goal: … (±x%)` below, and the trend (the `Indicator` over the `TrendLine` axis) as a translucent area across the bottom (`trendline.show`, `transparency`). A basic layout, not checked against service renders.
- **Interaction**: none.

### `slicer` — Full (list, dropdown, tile, range, relative date); `advancedSlicerVisual` — Partial

- **Modes** from `objects.data.mode`: `Dropdown`; `Basic` (vertical list, or tiles when `general.orientation` is horizontal); `Between`/`Before`/`After`/`Single`/`Relative` (range). Without a mode, numeric and date fields default to a range and others to a list. `advancedSlicerVisual` (button slicer) renders tiles.
- **Honoured**: `header` (`show`, `text`, `fontColor`, `fontSize`, `fontFamily`, `bold`, `italic`, `underline`, `background`, `outline`); `items` (font, colour, `padding`); `general.selfFilterEnabled` (search box), `selection.selectAllCheckboxEnabled`, `selection.singleSelect` / `strictSingleSelect`; saved selections (`isInvertedSelectionMode`, filter conditions); range bounds from the saved `Between` / `>=` / `<=` condition, else the data's min and max.
- **Service behaviour reproduced**: header in DIN 10 pt `#252423`, one line starting 8 px inside, ellipsized before a 26 px reserve for the eraser icon; controls start 23 px below the content top; dropdown box inset 5 px, `#EAEAEA` border, summary "All" / the single value / "Multiple selections", chevron 6.5 px from the right; list rows `line height + padding + 3` tall with checkboxes (multi-select) or radio buttons (single select) and a scrollbar.
- **Verified**: synthetic tests (`visuals_grids.rs`: dropdown, list, search, inverted and single selection, tiles, ranges) and the saved selections of the Acme Outfitters slicers (`visuals_grids_reference.rs`). DIN headers render in Selawik ([fonts](#fonts-and-text)).
- **Interaction**: click selects (single select replaces; multi-select with Ctrl replaces on click and toggles on Ctrl/⌘+click; otherwise every click toggles); Select all toggles all/none; inverted mode unchecks to exclude; dropdowns open a popup drawn above the page; search box filters items; wheel scrolls the list; the eraser clears the selection. The CLI selects headlessly with `render --slicer`.
- **Apply buttons** (query reduction): when the report adds an Apply button to every slicer (`slowDataSourceSettings.isSlicerSelectionsButtonEnabled`) or a visible "Apply all slicers" button is on the page, selections are pending: the slicer shows them, the other visuals keep the applied ones until Apply (the app's Apply button on the slicer, the page's button or `canvas.applySlicers`). `isCrossHighlightingDisabled` stops selected data points from filtering other visuals unless the page sets that interaction explicitly.
- **Range and relative date**: `Between`/`Before`/`After` draw value boxes and a slider over the data's range; `Single` (a what-if parameter's single value slider, M11.3) draws one box and one handle at the selected value, the track filled up to it, filters `column = value` and steps by the gap between the column's values; `Relative`/`RelativeTime` (and `RelativeDatePicker` with a relative setting) draw the Last/Next/This, number and period boxes from the saved condition or `data.relativeRange`/`relativeDuration`/`relativePeriod`. `canvas.setRange` and `canvas.setRelativeDate` change them; relative conditions resolve against the session clock, and renders without a clock (`QueryEnv::new`) skip them with a warning.
- **Gaps**: no date-picker calendar popup; tiles of a button slicer select like list items. A `general.selfFilter` narrows the slicer's own items only. Synced slicers (`syncGroup`) share their selection: selecting, clearing or Clear all slicers in one copies it to the slicers of the same sync group and fields on every page, hidden ones included (not those with `filterChanges: false`).

### `tableEx`, `table` — Full

- **Honoured**: `columnHeaders` (font, colours, `alignment`, `wordWrap`, `outline`/`outlineStyle`), `columnHeaders.columnAdjustment` (`growToFit`), `values` (primary and alternate row colours, by default 8% of the foreground on every second row, font, `wordWrap`), `total` (font, colours, bold by default), `grid` (horizontal and vertical lines, colours, weights, `rowPadding`, `outlineColor` (theme `tableAccent`), `outlineWeight`, `textSize`, `imageWidth`, `imageHeight`), `columnWidth` per column, `columnFormatting` (`alignment`, `fontColor`, `backColor`, `labelPrecision`, and `styleHeader`, `styleValues`, `styleSubtotals`, `styleTotal` for the cells they apply to), a field's own `format`, `stylePreset` (`None`, `Minimal`, `Sparse`, `BoldHeader`, `Condensed`, default). Sort arrows under the headers of an explicit `sortDefinition`.
- **Service behaviour reproduced**: browser line metrics (17 px lines for 10 pt Segoe UI); 5 px cell padding; the last header row reserves a strip of two thirds of its font size for the sort arrow; auto-sized columns (widest of the header and the first 50 rows, rounded, plus 11 px; capped at the visible width when values wrap, then wrapped); tables narrower than the visual stay left-aligned unless the columns grow to fit; a 9 px scrollbar band with a 7 px `#AEADAC` thumb, sized by the first 200 rows; the header and the total row stay in view while the body scrolls; numbers right-aligned; a cell shows no spaces at its ends and one between words; a value that is a `data:image/…` URI is drawn as a picture, at most 75 px high unless `grid.imageHeight` says otherwise.
- **Conditional formatting**: background and font colors (gradients, rules, field values), data bars and icons per column, on values, totals or both ([above](#conditional-formatting)).
- **Verified**: synthetic tests (`visuals_grids.rs`: auto-sizing, wrapping, banding, totals, scrollbars; `grid_settings.rs`: settings from the definition to the drawn page) and the Acme Outfitters tables' rows, order and totals against `expected.json` (`visuals_grids_reference.rs`).
- **Interaction**: click a row to cross-filter by its group columns (Ctrl/⌘ adds rows); wheel and Shift+wheel scroll; hover shows the row's cells.
- **Gaps**: URL icons, images from web URLs, web URL formatting, header click-to-sort.

### `pivotTable`, `matrix` — Full

- **Honoured**: the table's objects (shared grid engine) plus `general.layout` (`Compact`, `Outline`, `Tabular`), `rowHeaders.stepped` (stepped layout with `steppedLayoutIndentation`, default 10 px; or one column per level), `subTotals` (`rowSubtotals`, `columnSubtotals`, `rowSubtotalsPosition`, and `perRowLevel` and `perColumnLevel` with `levelSubtotalEnabled` per level), `rowTotal` colours, `values.valuesOnRow`, `values.bandedRowHeaders`, `blankRows.showBlankRows`, `rowHeaders.showExpandCollapseButtons`, persisted `expansionStates`, and `columnWidth` per row level, value field and column header.
- **Behaviour**: the row levels marked `active` show; without a state saved for the rows (`expansionStates`) they are all open, and a matrix that marks none shows its first level. Expanded parents show their subtotals in bold (compact), or a bold "Total" row stands after the group (tabular) or before it (outline); the grand total row is pinned at the bottom (outline: it is the first row; tabular: the last row, scrolling with the others). A group with a value of its own stays when its details are blank; one header row per column level with cells spanning their leaf columns, a value-name row when there are several values, "Total" subtotal and grand-total columns.
- **Conditional formatting**: as tables, per value field; "values" are the cells of the lowest visible level, "totals" the subtotal and grand-total rows and columns ([above](#conditional-formatting)). Cells under a calculation item use the item's format string.
- **Interaction**: click a row to cross-filter by its row path; double-click or `+`/`−` to expand or collapse; scroll; hover shows the row path and cell.
- **Drill**: with several row fields, drill up, drill down on a row, show the next level or expand to the next level (`canvas.drill`, the visual header and right-click menu); drilling filters other visuals when the report says so.
- **Gaps**: drill on column fields, conditional formatting of row and column headers (not available in Power BI either).

### `pieChart`, `donutChart` — Full

- **Honoured**: `legend`; `dataPoint.fill` per category (selector scope ids) or [conditional](#conditional-formatting) (gradient, rules, field value), `defaultColor`; `labels` (`show`, `color`, `fontSize`, `fontFamily`, `labelDisplayUnits`, `labelPrecision`, `labelStyle` — category, data value, percent of total, combinations, all detail labels —, `labelPosition` `outside`/`inside`/`preferOutside`); `slices.innerRadiusRatio` (donut, default 50%).
- **Service behaviour reproduced**: slices in the order of the query from 12 o'clock clockwise; radius, leader lines and the places of the labels as measured ([above](#places-in-a-chart)); each label is tried at the middle of its arc and then at a quarter from either end, on one line (`1,234 (61.7%)`), then on two lines at the middle, otherwise it goes where there is most room, truncated inside the parentheses (`766 (38.3…)`). A donut's hole is 60% of its radius. Palette slots are consumed only by points without an explicit colour, so a pinned colour does not shift the others.
- **Differences**: Selawik's narrower digits can fit one more character in a truncated label, and DIN titles render in Selawik, about 4% narrower.
- **Interaction**: click a slice to cross-filter (Ctrl/⌘ adds); the source pie dims its other slices to 40%; hover shows category, value and tooltip fields.

### Bar and column charts — Full

Types: `clusteredBarChart`, `barChart`/`stackedBarChart`, `hundredPercentStackedBarChart`, `clusteredColumnChart`, `columnChart`/`stackedColumnChart`, `hundredPercentStackedColumnChart`.

- **Honoured**: `legend` (`show`, eight positions, title, colours, font); `categoryAxis` (`show`, title, colours, font, `gridlineShow`, `axisType`, `innerPadding`, `invertAxis`, `start` and `end` (numbers and dates), `preferredCategoryWidth`, `maxMarginFactor`); `valueAxis` (`show`, title, `start`, `end`, `labelDisplayUnits`, `labelPrecision`, gridline show/colour/thickness/style); `dataPoint` colours per category, series or measure, and [conditional](#conditional-formatting) colours; `labels` (`labelPosition` `OutsideEnd`/`InsideEnd`/`InsideCenter`/`InsideBase`/`Auto`, display units, precision; each value with its own format string).
- **Service behaviour reproduced**: horizontal bars with the category title rotated on the left, labels right-aligned 9 px left of the plot within 25% of the width, value axis at the bottom with dotted `#C8C6C4` gridlines; bands at least `max(preferredCategoryWidth, 1.4 × label line height)` with bars filling 70%; "nice" ticks (1, 2, 2.5, 5 × 10ⁿ); the value axis ends at the largest bar or stack so the longest bar reaches the plot edge; when categories do not fit, the first ones are drawn with a scrollbar. Column charts wrap category labels on two lines, then slant them −35° (−90° when scrolling).
- **Numbers and dates on the category axis**: one field of numbers or dates gives a continuous axis, also for horizontal bars (the lowest value at the bottom), unless `categoryAxis.axisType` is `Categorical`. Numbers start and end at a round number when neither `start` nor `end` is set; categories outside `start` and `end` are left out. An axis with only one number or date shows that value in the middle, with two decimals when it isn't whole; with a fixed `start` and `end` it has the ticks of that range with the decimals of their step, and with one of them it ends at the value, unless that end would hide the value: then the range is ignored.
- **Ticks of dates** follow the rule in Microsoft's `powerbi-visuals-utils-formattingutils` (`DateTimeSequence`): years, months, weeks from Sunday, days from the first day of the axis, hours, minutes or seconds, by the range and the 3, 5 or 8 ticks that fit the width; with room for only one tick, both ends have a label. One single date is named by the largest unit it starts (1 March is `Mar 2026`). The last label decides how far before the edge the axis ends, and a first label that would stick out moves the plot to the right. Labels in a chart too narrow for them are left out, where Power BI wraps them.
- **Bars on such an axis** are all drawn, so there is no scrollbar. Each series labels only its first and last category, its highest and lowest value and then its sharpest turns: 4 labels, and half of what fits more at one per 50 px of the visual's width. Between equally sharp turns Power BI sometimes picks another one.
- **Axes that are off**: an axis that is off keeps its title until `showAxisTitle` is off too, and has no gridlines. With both axes off, the bars run to the edges of the visual.
- **Differences**: DIN chart and axis titles render in Selawik (no open metric-compatible DIN exists).
- **Interaction**: click a bar to cross-filter by category and series; tooltips. Category scrollbars are drawn but not scrollable.

### Line, area and combo charts — Full

Types: `lineChart`, `areaChart`, `stackedAreaChart`, `lineClusteredColumnComboChart`, `lineStackedColumnComboChart`.

- **Honoured**: the bar/column options above; `lineStyles` (`strokeWidth` (theme 3), `lineStyle`, `lineChartType`, `showMarker`, `markerSize`); `y2Axis` for combo lines (`Y2` role, secondary axis on the right).
- **Behaviour**: one polyline per series through category centres, or a continuous x scale for dates and numbers (ticks from seconds to years) unless `categoryAxis.axisType` is `Categorical`; a line outside `start` and `end` of the category axis is cut at the edge of the plot; lines break at BLANK; areas fill to 0, stacked areas to the running total of the series below (a negative value lowers it; there is no separate negative stack). `lineChartType` `smooth` draws a curve through the points that never goes past them (monotone cubic), `step` changes halfway two points; areas, dashes, markers and the lines of combo charts follow. In a stacked area each edge has its own curve, so between two points a series of 0 can run just under the one below it, as in Power BI.
- **Interaction**: click a point (invisible hit circles over the markers) or a column to cross-filter; tooltips.
- **Analytics pane**: trend, constant, average and other lines are drawn; on bars, columns and scatter charts only reference lines (`xAxisReferenceLine` and `y1AxisReferenceLine`, at 0 without a value; `referenceLine`). A line outside the data makes the axis longer, of scatter charts too; a trend line stays within `start` and `end`.
- **Gaps**: forecasts, the shading beside a reference line and its value label.

### Small multiples — Partial

- **Roles**: a field in `Rows` of a bar, column, line, area or combo chart gives a chart per value, in a grid.
- **Honoured**: `smallMultiplesLayout` (`rowCount` and `columnCount`, 2 by 2 by default and at most 6; `gridPadding`), `subheader` (the text above each panel).
- **Behaviour**: the panels share their value axes, categories and legend. The labels of the value axis stand beside the first panel of a row and those of the categories under the last row. Panels have whole-unit widths and heights. The panels and the categories each keep the sorted order of their own field, whichever of the two comes first.
- **Gaps**: rows of panels that do not fit are left out and a scrollbar is drawn, but it does not scroll.

### `scatterChart` — Partial

- **Roles**: `Category`/`Details` (one point per value), `Series`/`Legend` (one color per value; all of them are drawn, up to 10,000 points together or a million cells: past that the points of the first details stay, those without a numeric X and Y or past the first value of `Play` left out first, and a warning says how many), `X`, `Y`, `Size` (bubbles), `Play`, `Tooltips`. A point needs a numeric X and Y; BLANK, text, NaN and ±∞ are skipped; negative values are plotted.
- **Honoured**: `categoryAxis` (the X axis) and `valueAxis` (the Y axis): `show`, title (default: the X / Y field names), `start`, `end`, `labelDisplayUnits`, `labelPrecision`, fonts and colors, gridlines (on for both axes, dotted `#C8C6C4`); `legend` (shown with a legend field); `dataPoint.fill` per legend value or per point, `defaultColor`; `bubbles.bubbleSize` (radius × 2^(size/10)), `bubbles.markerShape` (`circle`, `square`, `diamond`, `triangle`), `bubbles.markerRangeType` (`auto`, `magnitude`, `dataRange`); `fillPoint.show` (hollow markers when off); `categoryLabels` (`show`, off by default: the Details value above the marker; font, color); `labels` (`show`, off by default: the Y value beside the marker; display units, precision, font, color).
- **Service behaviour reproduced**: numeric axes over the data extent (zero is not forced) with "nice" ticks, padded so markers stay inside the plot; 8 px markers; bubble areas proportional to the size — "magnitude" (0 to the largest magnitude) for single-sign sizes and "data range" (smallest to largest) when signs are mixed, as Power BI's Auto range scaling — from 2 px to 7.5% of the plot's shorter side; larger bubbles drawn first so small ones stay visible; at most 10,000 points.
- **Differences**: a play axis is not animated (only the first frame, the smallest play value, is drawn; the other frames are queried but not shown); labels that would overlap or leave the plot try the other sides of the marker, then are dropped.
- **Conditional colors**: `dataPoint.fill` by gradient, rules or field value, per point, or per legend value ([above](#conditional-formatting)).
- **Ignored**: symmetry shading and the ratio line of the Analytics pane, `colorBorder`, the `Gradient` role (color saturation), log-scale axes (`axisScale`), auto-fit markers (markers always fit), plot-area images, high-density sampling (a plain 10,000-point cap).
- **Interaction**: click a marker to cross-filter by its Details and legend values (Ctrl/⌘ adds); hover shows the Details, legend, X, Y and Size values, then any Tooltips fields.

### `funnel` — Full

- **Roles**: `Category` + the first `Y`/`Values` measure, or several measures without a category (one stage per measure).
- **Honoured**: `categoryAxis` (`show`, label font and color); `dataPoint` (`defaultColor`, `fill` per category); `labels` (`show` (default on), `color`, font, `labelDisplayUnits`, `labelPrecision`, `labelPosition` `outside`, contents in `funnelLabelStyle` or `labelStyle`: data value (default), percent of first, percent of previous, combinations, all detail labels); `percentBarLabel` (`show` (default on), font, color).
- **Service behaviour reproduced**: stages keep the query order, top to bottom; bars centred and as wide as their value relative to the largest; category labels at the left, cut to a quarter of the width; one color for every bar (`dataColors[0]`); data labels centred inside the bar in a contrasting color, else right of it, and left out where they would leave the visual or cover the label before; the conversion-rate labels `100%` above a line over the first bar and the last stage as a percent of the first (`5.2%`) under a line below the last bar. All stages share the height, so there is no scrollbar; texts are left out when a stage is lower than 12.5.
- **Differences**: a negative stage has no bar, only its label in the middle; BLANK and zero stages keep their row and label without a bar.
- **Conditional colors**: `dataPoint.fill` by gradient, rules or field value, per stage ([above](#conditional-formatting)).
- **Ignored**: `labelPosition` `insideEnd`/`insideBase` (drawn centred), small multiples.
- **Interaction**: click a bar to cross-filter (Ctrl/⌘ adds); the source dims the other bars; tooltips.

### `gauge` — Full

- **Roles**: `Y` (value), `MinValue`, `MaxValue`, `TargetValue`.
- **Honoured**: `axis` (`min`, `max`, `target` when the matching field is not bound); `dataPoint` (`fill`, `target`); `labels` (minimum/maximum labels: `show`, color, font, display units, precision); `target` (`show`, color, font, display units, precision); `calloutValue` (`show`, `color`, `fontSize`, `fontFamily`, display units, precision).
- **Service behaviour reproduced**: by default the minimum is 0 and the maximum is double the value (Microsoft Learn: the value sits half-way), or 100% for a percentage up to that; a 180° arc, inner radius 70% of the outer one, grey track `#E9E9E9`, filled from the minimum to the value in `dataColors[0]`; the target as a needle across the arc with its label outside, for which the arc makes room; the minimum and maximum under the arc ends, or beside them where that leaves room for a larger arc; whole numbers under 10,000 in full; the callout value in the hole, sized to the inner radius and shrunk to fit. All numbers share one display unit (Auto from the largest of value, bounds and target) and the decimals of the value's format string (`184.21K`, `0.00K`, `368.41K`).
- **Differences**: a negative value without bounds uses `[2 × value, 0]`; a BLANK value shows `(Blank)` over an empty track; the DIN callout renders in Selawik.
- **Conditional colors**: `dataPoint.fill` and `dataPoint.target` by gradient, rules or field value, once per visual ([above](#conditional-formatting)).
- **Ignored**: callout and label positions.
- **Interaction**: hover shows the value; no cross-filtering (a gauge has no category).

### `treemap` — Full

- **Roles**: `Group` (or `Category`) → branches, `Details` → leaves inside them, `Values` → sizes, `Legend`/`Series` → leaves per series value colored by series.
- **Honoured**: `dataPoint.fill` per group value; `categoryLabels` (`show` (default on), and the font of the branch names); `labels` (`show` (default off), display units, precision, and the font of the values and the leaf names); `legend` (off by default).
- **Service behaviour reproduced**: rectangles arranged by size, largest branch at the top left, with the squarified algorithm (Bruls, Huizing & van Wijk 2000; deterministic, input order sorted by value) aiming at the golden ratio; leaves inside each branch the same way; branches take palette colors in the order of the data (in size order when the rows of a branch are apart) and leaves share their branch's color; a white line of 1.5 between branches and a faint one of 1 between leaves; the branch name at the top left, its value at the bottom left, or with details the name and value of each leaf on one line there, truncated with `…` or dropped when the rectangle is too small. Zero, negative, BLANK and NaN values get no area.
- **Conditional colors**: `dataPoint.fill` by gradient, rules or field value, per leaf, or per legend value ([above](#conditional-formatting)).
- **Ignored**: the color saturation (`Gradient`) well, drill-down, label positions. Power BI also ignores one color for all groups (`defaultColor`, or `fill` without a selector) and the colors of the texts, which stay white.
- **Interaction**: click a leaf to cross-filter by its group and details values (Ctrl/⌘ adds); the source dims the other leaves; tooltips.

### `waterfallChart` — Full

- **Roles**: `Category`, `Breakdown` (optional), `Y`.
- **Honoured**: `sentimentColors` (`increaseFill`, `decreaseFill`, `totalFill`, `otherFill`; defaults from the theme: `good`, `bad`, `dataColors[0]`, `neutral`, as Microsoft Learn's theme documentation says waterfalls use the status colors); `breakdown.maxBreakdowns` (default 5); `legend` (Increase, Decrease, Total, Other; on by default); `categoryAxis`, `valueAxis` and `labels` as the column charts (data labels off by default: the change, or the total).
- **Service behaviour reproduced**: categories in ascending order by default; each category floats from the running total before it to the one after it, and a final "Total" column goes from 0 to the sum. With a breakdown, the first category is a total column, then each later category shows the change from the previous one per breakdown value — the largest `maxBreakdowns` changes by magnitude plus "Other" for the rest, from the largest increase to the largest decrease — followed by its own total column. Thin grey connectors run over each column's end and the next column. With a breakdown the value axis starts near the lowest total instead of at 0. Category labels wrap, slant and scroll like column charts.
- **Differences**: with a breakdown, category totals are the sum of the breakdown values (the service shows the same for additive measures); there is no extra grand-total column after the last category.
- **Conditional colors**: `sentimentColors` by gradient, rules or field value, once per visual ([above](#conditional-formatting)).
- **Ignored**: Analytics pane lines, log-scale axes.
- **Interaction**: click a column to cross-filter by its category (and breakdown value for a breakdown change); totals and "Other" select the category only; tooltips.

### `ribbonChart` — Full

- **Roles**: `Category`, `Series` (optional), `Y`.
- **Honoured**: `ribbon` (`transparency`, `showBorder`, `borderColor`, `matchSeriesColor`, `fill`), `legend`, `categoryAxis`, `valueAxis`, `labels` (data labels inside the segments), `dataPoint` (`fill` per series).
- **Service behaviour reproduced**: categories along the X axis stack series segments by descending value so the highest-ranked series sits on top in each category; smooth cubic Bézier ribbons at 30% transparency connect matching series blocks across adjacent categories; columns take 40% of their step; number and date categories get a continuous axis; cross-filter highlights draw full-height dimmed stacks behind highlighted parts and fade non-matching ribbons.
- **Differences / Ignored**: negative values stack downward from zero; labels that do not fit inside a segment are dropped (no outside labels); Analytics pane lines and small multiples are ignored.
- **Interaction**: click a stacked segment to cross-filter by category and series (Ctrl/⌘ adds; ribbons are not click targets); source dims unselected items; tooltips.

### `map`, `filledMap`, `shapeMap`, `azureMap` — Partial

- **Roles**: `Category`/`Location`/`Details` (location names), `Latitude`/`Y`, `Longitude`/`X`, `Size`, `Legend`/`Series`, `Color` (choropleth saturation).
- **Honoured**: `mapStyles.mapTheme` (theme palette for ocean/land/borders), `dataPoint` (`defaultColor`, `fill` per category/series, and gradient/rules/field conditional fills via `FillRule`), `bubbles` (bubble size scale), `categoryLabels` (collision-checked location labels), `legend`; on `azureMap` the saved centre and zoom (`mapControls`) and style.
- **Offline vectors (`crates/pbi-render/assets/geo/`)**: bundled public-domain Natural Earth datasets (`countries.tsv`: 177 countries, `us_states.tsv`: 50 US states + DC, `places.tsv`: 7,341 worldwide populated places) compiled offline with zero network calls and a subtle `Natural Earth` attribution. Supports city/state/country scope disambiguation, country/state aliases, comma-qualified location names, Mercator/Equirectangular projections, and composite Albers USA with Alaska/Hawaii insets for `shapeMap` / US-state choropleths.
- **Differences / Ignored**: offline vector basemap only (no live web map tiles, 3D extruded buildings, heatmaps, or non-US admin-1/postal boundaries); custom TopoJSON shape maps draw the bundled US states or countries instead; no zoom or pan; unknown location names without coordinates are omitted (not yet listed as warnings). Decision: [ADR-0021](adr/0021-offline-geodata.md).
- **Interaction**: click a bubble or filled polygon to cross-filter by its category (and series when a legend is bound); source dims unselected points; tooltips.

### `image` — Partial

- **Honoured**: `general.imageUrl` (a `RegisteredResources` item or a `data:` URI), else `image.sourceFile`; `imageScaling.imageScalingType` (`Normal`: natural size, centred and clipped; `Fit`: contained, the default; `Fill`: covers the area, clipped; `Tile`: repeated from the top left, at most 400 tiles, else `Normal`).
- **Images** (`pbi_render::images`, also used for page backgrounds, wallpapers and buttons): PNG and JPEG are embedded as they are after a full decode; GIF (first frame) and BMP are converted to PNG; SVG is parsed and written back without scripts, external references or foreign content. Files over 8 MiB, sides over 16,384 px or images over 48 megapixels are refused.
- **Not drawn**: images from web URLs (never fetched) and data-bound images (`imageData`) show the placeholder; so do missing and refused files.
- **Page images**: `background.image` is drawn over the page at the background's transparency (Desktop's default page transparency is 100 %, so set it lower to see the image) and `outspace.image` over the wallpaper; buttons draw `fill.image` over their fill and `icon.image` in place of the icon shape. The scaling names are Desktop's; how each one positions the image is an approximation, not checked against Desktop.

### `decompositionTreeVisual` — Partial

- **Roles**: `Analyze` (the value at the root), `ExplainBy` (the fields levels split by).
- **Levels drawn as saved**: the visual's `expansionStates` (the `ExplainBy` entry) say which fields are levels and which member of each is selected (`root.children[…].isToggled`); every level is the analysed value by its field under the visual's filters and the selected members above. The tree stops at a level with no selected member or one naming a field the visual no longer has, as in Power BI. Members sort by `sortDefinition` (member or value), by value descending without one; members whose value is BLANK are not shown; a level holds at most 1,000 members.
- **Honoured**: `tree` (`density`, `accentColor`, `connectorDefaultColor`, `connectorType`), `dataBars` (positive, negative and background colours, width percent, `dataBarScalingType` parent node or top node, axis start and end), `categoryLabels` and `dataLabels` fonts, display units and precision, `levelHeader` (titles, subtitles, background).
- **Service behaviour reproduced** (Desktop observed as a black box): 130 × 10 px bars 180 px apart, scaled within the level; the selected path's connectors in the accent colour, the others grey; each level centred on its parent with the selected member in view and scroll arrows when the bars don't fit; level headers with the field, the selected member, the remove cross and the "+" while Explain-by fields are left; a level with negative values grows its bars both ways.
- **AI splits** (`AIInformation.method` `MaxSplit`/`MinSplit`, "High value"/"Low value"): Power BI saves no field for them, so DashCraft picks the unused Explain-by field with the highest (lowest) member value, or ratio to the level mean with `analysis.aiMode = 'relative'`, and selects that member when the saved path ends. The header shows the lightbulb and the connector is dotted, as in Desktop, and the DataView carries a warning that Power BI's choice may differ.
- **Not drawn**: hover, tooltips, the expand menu, a reader's scroll position; interaction (cross-filtering, expanding) is not wired yet.

### `keyDriversVisual` (key influencers) — Partial (frame only)

Power BI computes key influencers and top segments with its own statistical models; DashCraft does not reproduce them and never shows an influencer, segment or number it did not compute. The visual is drawn as Desktop lays it out: the "Key influencers" and "Top segments" tabs (the saved `keyDrivers.selectedAnalysis` underlined), the question "What drives *Target* to" with the goal (Increase or Decrease from `numericTargetSelectedKind`, or the saved `targetValue` of a categorical target) in a dropdown box, and the grey analysis panel listing the Analyze, Explain by and Expand by fields and the target, with a white card that says the analysis is computed by Power BI. The model's column type is not available to the renderer, so a target counts as categorical when `selectedNumericAnalysis` is `Categorical` or a `targetValue` is saved.

### `ganttChart` and Microsoft's Gantt custom visual — Partial

- **Recognised**: Power BI's `ganttChart` and Microsoft's MIT-licensed Gantt custom visual (types starting with `Gantt1448688115699`), drawn natively in the same look; the custom visual's packaged code is never run or bundled.
- **Roles**: `ganttChart`: `Task`, `StartDate`, `EndDate`, `Progress`, `Category` (up to three levels), `Columns` (up to twenty detail columns). The MIT Gantt: `Task`, `StartDate`, `EndDate`, `Duration` (without an end: the start plus the duration in `general.durationUnit`, days unless `hour`, `minute` or `second`), `Completion`, `Parent` (one category level).
- **Drawn**: the task list (task and detail columns, bold category rows with expand/collapse icons, lighter at each level) and the time line: a bar per task (at least 2 px), the progress as a white veil over the bar's start, a milestone (diamond by default) for a task with a start and no later end, axis labels in one auto-scaled unit or the two units `axis` fixes, gridlines at the finest unit, row dividers and optional shaded week days. At most 1,000 rows are read; rows that don't fit are cut and a static scroll bar shows the visible share. Row height follows Desktop's rule (bar height + 7, at least 1.9 × the value font and 22 px).
- **Honoured** (`ganttChart`): `bar`, `milestone`, `progress` (show, colour, transparency, height, corner radius, milestone shape and size, borders), `row` (colours, dividers, icon, `isCollapsed`, stepped indentation), `axis` (`autoScale`, `start`, `end`, day/month/year formats, `primaryUnit`, `secondaryUnit`, `position`, `invertAxis`, gridlines, shading), `axisTick`, `columnHeaders`, `columnValue`, `columnPanel.width`. MIT Gantt: `general.durationUnit`, `taskLabels` (`show`, `width`, `fontSize`, `fill`), `taskConfig.fill`, `daysOff`; its other options draw in the built-in look.
- **Not drawn**: per-member `row` formatting, category subtotals in the detail columns, a today line (rendering never reads the clock), zoom and scrolling, tooltips; the MIT Gantt's `Legend`, `Resource`, `ExtraInformation` and `Milestones` roles.

### DashCraft's own visual types — Partial

Fourteen visual types that Power BI does not have, drawn natively by `pbi-render`
(`src/visuals/extended/`). Their drawing and data shaping are ported from BIcraft's native drawers
([ADR-0031](adr/0031-bicraft-port-and-platform-expansion.md)); no custom-visual (`.pbiviz`) code
is packaged, embedded or run. **Power BI Desktop does not know these types**: a report saved with
one opens in Desktop with its missing-visual placeholder in the visual's place (the visual, its
fields and formatting stay in the file and round-trip).

- **Authoring**: `report.visual.add` with the type id, `report.visual.addField` into the wells
  below, `report.visual.setProperty` (and the Format pane) for the options listed by
  `report.visual.formatCatalog`, with their types, ranges and defaults; the container families
  (title, subtitle, background, border, visual header, padding) apply as to every visual. An
  unknown option or well is refused. The auto title names the bound fields by role
  ("Total Sales by Region").
- **Query**: one table query per visual (see [queries](#queries-per-visual-type)), at most 30,000
  rows; each type reads its columns by role, so the order of the fields in the wells does not
  matter. A type without its required fields shows the no-data note.
- **Look**: Power BI Desktop's: colours from the report theme (`dataColors`, foreground,
  background), bundled fonts, light dotted gridlines, the theme's text classes; the types with
  a legend use Power BI's `legend` card (`show`, `position`, fonts, colour, title). Every colour
  option left unset takes its theme colour.
- **Bounded and deterministic**: each type caps what it reads (rows, bins, boxes, nodes, sets,
  links, points, series, bars, multiples; below), skips BLANK and non-finite values (the gauge,
  waterfall, line and area and spec charts also values beyond ±10¹⁵), and never panics on its
  data or formatting; the output depends only on the data and the formatting (no clock, no
  randomness).

| Type: display name | Wells (role ids; *measure wells* in italics) | Drawn and options (format objects) | Limits |
|---|---|---|---|
| `dashcraftSpec`: Spec chart | `category`; *`values`* (up to 16) | A declarative JSON spec in `spec.json` ("Spec (JSON)"), [below](#the-spec-chart); without one, a bar per measure. Power BI's legend | 1,000 rows; spec 32 KiB, nesting 16, 16 marks |
| `dashcraftHistogram`: Histogram | `values` (a numeric column, one row per distinct value); *`frequency`* (each value's weight; without it each distinct value counts once) | Bins of equal width; `bins` (`count` 1–200, `size`, `cumulative`, `density`: areas adding up to 1, `curve`: a kernel density curve), `colors` (`fill`, `curve`, `grid`), `labels.show`, `axis` (`start`, `end` of the count axis, `gridlines`, `title`: the values' name under the axis) | 200 bins |
| `dashcraftBulletChart`: Bullet chart | `category`; *`value`*, *`target`*, *`bands`* (up to 4 thresholds), *`maximum`* | One bullet per category on a shared scale: bands lighter band by band, the value as a bar, the target as a tick. Without `bands` fields the thresholds are `bands.first`/`second`/`third` % of the target (60, 80, 100). `bands` (`color`, `opacity`), `bar.thickness`, `target` (`length`, `width`), `colors` (`value`, `target`), `labels.show`, `style.vertical` | 100 rows |
| `dashcraftBoxPlot`: Box plot | `category` (one box per value); `sample` (the members whose values make the distribution); *`value`* | Quartiles (linear interpolation), whiskers to the furthest values within 1.5 IQR, outliers beyond, the mean; `box` (`mean`, `outliers`, `horizontal`, `notch`, `violin`: a kernel density behind each box), `colors` (`fill`, `median`, `mean`, `outliers`, `grid`), `axis` (`start`, `end`, `gridlines`, `title`) | 100 boxes, 500 outliers per box |
| `dashcraftDumbbellChart`: Dumbbell chart | `category`; *`start`*, *`end`* | A row per category with a dot at each value joined by a line, or a slope chart (`style.slope`: start on the left axis, end on the right); `colors` (`start`, `end`, `line`, `grid`), `labels.show`, `axis` (`start`, `end`, `gridlines`), Power BI's legend | 200 rows |
| `dashcraftOrgChart`: Organization chart | `id`, `parent`, `label`; *`value`* | A compact tidy tree (or leaves in equal slots), top-down or left to right, each node a box with its label and value, elbow connectors; a node whose parent is unknown or itself is a root, a cycle is broken at its first node read. `tree` (`levels`: the depth shown, `compact`, `leftToRight`), `nodes` (`fill`, `fontColor`, `fontSize`, `showValues`), `links` (`color`, `width`) | 1,000 nodes |
| `dashcraftVennDiagram`: Venn diagram | `item`, `set` (one row per item and set it belongs to) | One to three overlapping circles (two sets optionally area-proportional) or four ellipses, with the count of items in each region; `colors` (`set1`–`set4`), `layout.proportional`, `labels` (`show`, `fontSize`), Power BI's legend | 5,000 rows, 50 sets; with five sets or more the four largest are drawn and a note says how many are not |
| `dashcraftMarimekkoChart`: Marimekko chart | `category`, `series`; *`value`* (positive values only) | 100 % stacked columns whose widths are the categories' shares of the total; `colors` (`default`, `series1`–`series6`), `labels` (`show`, `fontSize`), `columns` (`sort`: widest first, `widthAxis`: the width shares along the top), `valueAxis` (`gridlines`, `grid`), Power BI's legend | 3,000 rows, 50 categories, 20 series |
| `dashcraftCalendarHeatmap`: Calendar heatmap | `date` (a date column); *`value`* | A cell per day (weeks as columns, weekdays as rows), coloured from low to high by the day's total; months and weekdays named in the model's culture; `colors` (`low`, `high`, `empty`), `legend.show` (the colour scale), `range` (`monthsOnly`, `weeksOnly`: with data only, `sundayFirst`, `fiscalStart`: the first month of the year) | 4,000 rows, the latest 4 years |
| `dashcraftSankeyDiagram`: Sankey diagram | `source`, `destination`, `steps` (up to 4: each consecutive pair a link); *`weight`* | Nodes in columns by their longest path, heights by the larger of their in- and outflows, ribbons between Bézier edges, the order from barycentre sweeps; a link that skips columns runs through waypoints between the nodes. A link that closes a cycle (the cycle's lightest) is left out and counted in a note. `nodes` (`width`, `padding`), `links` (`colorBy`: source, destination or fixed; `fill`, `opacity`), `labels` (`show`, `fontSize`, `color`) | 3,000 rows, 100 nodes, 1,000 links, 5,000 waypoints |
| `dashcraftScatterChart`: Scatter chart (extended) | `details` (one point per value), `legend` (the point's colour); *`x`*, *`y`*, *`size`* | Markers sized by area, the largest drawn first; a least-squares trend line with its R²; quadrant lines at the averages or given values, each quadrant's share of the points and its name; labels on the top points by y, kept clear of the shares. `markers` (`size`, `border`, `color`, `opacity`), `trend` (`show`, `color`), `quadrants` (`show`, `at`, `x`, `y`, `lineColor`, `topRight`, `topLeft`, `bottomLeft`, `bottomRight`), `labels` (`show`, `count`, `fontSize`, `color`), `categoryAxis` and `valueAxis` (`title`, `start`, `end`, `gridlines`, `grid`), Power BI's legend | 10,000 points (a note counts the rest), 12 legend colours, 50 labels |
| `dashcraftLineAreaChart`: Line and area chart (extended) | `axis` (a date, number or text column), `series`; *`value`*, *`value2`* | Lines or areas by series over a continuous date axis (or a numeric or category one): a band between `value` and `value2` coloured by which is above, shading beyond up to three thresholds, stacked or 100 % stacked areas, labels on the last, the lowest and highest or every point, series named at their line ends. `axes` (`type`, `zero`), `valueAxis` (`start`, `end`, `gridlines`, `grid`), `lines` (`width`, `markers`, `color`), `area` (`show`, `stacked`, `percent`, `fill`, `opacity`), `seriesColors` (`series1`–`series12`), `labels` (`mode`, `endLabels`, `fontSize`, `color`), `band` (`show`, `up`, `down`, `opacity`), `threshold`, `threshold2`, `threshold3` (`show`, `value`, `side`, `color`), `forecast.color`, Power BI's legend | 20,000 rows, 12 series, 2,000 points per series |
| `dashcraftWaterfallChart`: Waterfall chart (extended) | `category`, `group` (a subtotal after each group), `subtotal` (a flag column: a subtotal after the row); *`target`*, *`values`* (up to 8) | A running total step by step, subtotals (by group, flag or every N steps) and a total, vertical or horizontal, coloured by sign or by category, connectors, value and percent labels, a target across the total with the variance above the plot; several measures are the steps (each measure's total) or, broken down, a step per category of each measure. `waterfall` (`orientation`, `barWidth`, `connectors`, `showTotal`, `subtotalEvery`, `breakdown`, `colorBy`), `colors` (`increase`, `decrease`, `total`, `subtotal`, `connector`, `target`), `labels` (`show`, `mode`, `fontSize`, `color`), `valueAxis` (`start`, `end`, `gridlines`, `grid`) | 1,000 rows, 200 bars, 8 measures |
| `dashcraftGaugeKpi`: Gauge and KPI (extended) | `trend`, `multiples`; *`value`*, *`target`*, *`min`*, *`max`*, *`threshold1`*–*`threshold3`*, *`previous`* | One value against its range drawn as colour bands, a target marker and the variance from the target or the previous value, as an arc, a bullet or a KPI card; with `trend`, the latest point's value and a sparkline of every point; with `multiples`, a grid of gauges. `gauge` (`style`, `compareTo`, `lowerIsBetter`, `showTrend`, `needle`, `ticks`), `range` (`min`, `max`, `target`, `threshold1`–`threshold3`: used when the role is empty), `colors` (`value`, `target`, `band1`–`band4`, `good`, `bad`, `trend`), `labels.fontSize` | 1,000 rows, 36 multiples |

Two options are honoured when the file has them but are not in the format catalog (the Format pane
does not offer them yet): the line and area chart's `lines.emphasize` (a series name: that line drawn thicker, the others
thinner and faded) and `forecast.from` (an ISO date on a date axis: the lines are dashed from it
on, marked "Forecast").

**Not ported** (all types): the original visuals' own look (style presets, palettes, rounded
corners, gradients, shadows, cards, value chips, animation; DashCraft keeps Desktop's look), their
Tooltips wells and tooltips, highlights from other visuals and cross-filtering (clicking selects the
visual), colours set row by row from a measure, their French labels. Per type: the organization
chart's node images (`image` role) and expanding or collapsing nodes; the Venn diagram's
combination matrix for five sets or more; the calendar's line between months; the Sankey's
per-node colours (nodes take the theme's data colours in order); the Marimekko's plot area,
segment outlines and gridline style; the scatter chart's hexagonal density cells, marginal
histograms and boxes, selected-point labels and marker border colour; the gauge's needle, scale
and tick colours, target width and value coloured by its band; the waterfall's label
backgrounds, colour rule above or below a value, target line style and width, and variance
colour.

#### The spec chart

`spec.json` holds a JSON object (`version` 1): `marks` (up to 16), the `x`, `y` and `y2` scales and
axes, `legend`, `palette` (up to 32 colours) and `padding`. A mark has a `type` (`bar`, `line`,
`point`, `area`, `text`, `rule`, `rect`) and encodings: `x`, `y`, `x2`, `y2`, `color`, `size`,
`label`, each a field (`category`, `value` for the first measure, `value.N` for the others) or
`{"value": …}`, plus `name` (in the legend), `opacity`, `decimals` and, for bars, `stack` (`true`
or `"percent"`). `y: {"field": …, "axis": "right"}` draws a mark against the right axis, which the
top-level `y2` sets up. Colours are fixed, by category or by value over a range; sizes fixed or
by value. Scales: `x` band (sortable by a field or by the stack's total), linear or time (OLE
serial days, as dates are stored; ISO dates in constants); `y` linear; each with `axis`, `title`,
`grid`, `min`, `max`, `zero` and `padding`. A spec that draws only the first measure as a plain series is drawn once per bound
measure, named after the measures in the legend; otherwise a note says how many measures the spec
does not read.

The spec is untrusted input: its text is capped at 32 KiB and its nesting at 16 levels, every list
and string is capped (200 characters), unknown keys are refused with their place, and the layout
bounds its loops. A spec that does not parse draws "Can't display this spec" with the reason and
the place (`marks[0].type: …`). Not supported: the top-level `text` settings and `facet` (refused),
`style` (ignored), tooltips, highlights and look presets; labels use Auto display units.

### Placeholders

Every other type renders as a placeholder box with the type and bound fields: `qnaVisual`, R and Python visuals, Power Apps and Power Automate visuals, and custom visuals other than Microsoft's Gantt (`.pbiviz` packages are never executed). The query still runs, so a broken field reference in a placeholder visual is still reported.

## Format pane properties (M19 slice 1)

The editable Format pane and the `report.visual.formatCatalog`, `report.visual.setProperty` and
`report.visual.resetProperty` commands use one property catalog (`pbi_pbir::format_catalog`, read
through `pbi_render::formatting`): 321 descriptors, **321 implemented (100 %)**, 0 planned: 101 for
the Power BI types of the table below and 220 for [DashCraft's own types](#dashcrafts-own-visual-types--partial). Each
records its object, property, value type, built-in default, selector (`none` or per measure) and
the visual types it applies to. `crates/pbi-render/tests/format_catalog.rs` renders every
descriptor on the Acme Outfitters visuals of each type (DashCraft's own types, which the example
does not use, on the synthetic model of `tests/extended_support`): an *implemented* one must change the SVG
of the type (a few data-dependent cases, listed in the test with their reason, must change another
type with the same renderer instead), a *planned* one must change nothing. The visual header is
the one *app-drawn* family: static renders (SVG, PNG, PDF) never draw Desktop's hover header, so
its properties reach the app's hover toolbar through the `header` field of `canvas.render`
(`crates/pbi-ops/tests/format.rs` checks it); `visualHeader.show` = off hides that toolbar in
reading view, while authoring keeps it so the visual stays editable. A planned property would be
saved and round-tripped but not drawn (the pane would mark it "Not drawn yet"); none is left. No
descriptor is a non-goal in this slice.

| Family | Visual types | Properties (object.property) | Status |
|---|---|---|---|
| Title | all 27 | `title.show`, `text`, `fontFamily`, `fontSize`, `bold`, `fontColor`, `background`, `alignment`, `titleWrap` | implemented |
| Subtitle | all 27 | `subTitle.show`, `text` | implemented (one line under the title in the theme's `label` text class, the title's alignment; the content moves down) |
| Background | all 27 | `background.show`, `color`, `transparency` | implemented |
| Border | all 27 | `border.show`, `color`, `width`, `radius` | implemented |
| Visual header | all 27 | `visualHeader.show`, `background`, `foreground` | implemented, app-drawn (the hover toolbar; not drawn in static renders) |
| Padding | all 27 | `padding.top`, `right`, `bottom`, `left` (`top` applies when the title is hidden: the title band replaces it) | implemented |
| Axes | bar, column, line | `categoryAxis.*` and `valueAxis.*`: `show`, `labelColor`, `fontFamily`, `fontSize`, `showAxisTitle`, `titleText`, `titleColor`, `titleFontSize`; `valueAxis.start`, `end` | implemented |
| Gridlines | bar, column, line | `valueAxis.gridlineShow`, `gridlineColor`, `gridlineThickness`, `gridlineStyle` | implemented |
| Colors | bar, column, line | `dataPoint.defaultColor` (single series), `dataPoint.fill` per measure (`{"metadata": queryRef}`) | implemented |
| Legend | bar, column, line, pie, donut | `legend.show`, `position` (all eight positions, `LeftCenter` and `RightCenter` included), `fontFamily`, `fontSize`, `labelColor`, `showTitle`, `titleText` | implemented |
| Data labels | bar, column, line, pie, donut | `labels.show`, `color`, `fontFamily`, `fontSize`, `labelDisplayUnits`, `labelPrecision` (an explicit color now also applies to labels inside bars) | implemented |
| Card text | `card` | `labels.fontFamily`, `fontSize`, `color`; `categoryLabels.show`, `fontFamily`, `fontSize`, `color` | implemented |
| Card text | `card` | `labels.labelDisplayUnits` | implemented (Auto keeps the measure's formatted text; a fixed unit scales the value) |
| Card text | `cardVisual` | `value.fontFamily`, `fontSize`, `fontColor`; `label.show`, `fontFamily`, `fontSize`, `fontColor` | implemented |
| Card text | `cardVisual` | `value.labelDisplayUnits` | implemented (as for `card`) |
| Table grid | `tableEx`, `pivotTable` | `grid.gridHorizontal`, `gridHorizontalColor`, `gridVertical`, `gridVerticalColor`, `rowPadding`, `textSize` | implemented |
| Column headers | `tableEx`, `pivotTable` | `columnHeaders.fontFamily`, `fontSize`, `fontColor`, `backColor` | implemented |
| Values | `tableEx`, `pivotTable` | `values.fontFamily`, `fontSize`, `fontColorPrimary`, `backColorPrimary` | implemented |
| Totals | `tableEx`; `pivotTable` | `total.totals`; `subTotals.rowSubtotals`, `columnSubtotals` | implemented |

Bar, column and line are `clusteredBarChart`, `clusteredColumnChart`, `stackedBarChart`,
`stackedColumnChart`, `hundredPercentStackedBarChart`, `hundredPercentStackedColumnChart` and
`lineChart`. *All 27* are these, pie, donut, `card`, `cardVisual`, `tableEx`, `pivotTable` and
DashCraft's 14 own types. Values are written as Power BI Desktop writes them: `{"expr": {"Literal": {"Value":
"12D"}}}` (`true`, `2L`, `'text'`), colors as `{"solid": {"color": {"expr": {"Literal": {"Value":
"'#RRGGBB'"}}}}}` or `ThemeDataColor{ColorId, Percent}`. Values the pane does not edit (a
conditional-formatting expression) are reported as unrecognized and kept. Font pickers offer the
families drawn with a matching bundled font (Segoe UI and its weights with Selawik, Calibri with
Carlito); other families stay in the file and are flagged as rendered with a substitute.

## Interaction summary

The interactive canvas is in the app ([app/README.md](../app/README.md#the-interactive-report-canvas-m4-interactive)); the CLI renders the saved state or `--slicer` selections.

| Visual | Select | Cross-filter source | Scroll | Other |
|---|---|---|---|---|
| Slicers (list, dropdown, tiles) | items (single, multi, Ctrl/⌘, Select all), search | filters other visuals per `visualInteractions` | list, popup | eraser clears; Reset to default restores the saved selection |
| Pie, donut, bar, column, line, area, combo, ribbon, scatter, funnel, treemap, waterfall, maps | data points (Ctrl/⌘ for several) | yes | no | tooltips; source dims unselected points |
| Gauge | — | no (no category) | no | tooltip |
| Table | rows | yes (group columns) | both axes | row tooltips |
| Matrix | rows | yes (row path) | both axes | expand/collapse, tooltips |
| Action buttons | — | — | — | Back, page navigation, clear all slicers; Web URL shown only |
| Page and bookmark navigators | one button per page or bookmark | — | — | goes to the page or applies the bookmark |
| Cards, textbox, shape, decomposition tree, key influencers, Gantt, DashCraft's own types, placeholders | — | — | — | clicking selects the visual for the panes |

`visualInteractions`: `NoFilter` skips a target; `DataFilter` filters; `HighlightFilter` and the default highlight bar, column and combo charts (the full bars dimmed, the selection's part solid; stacked parts start at their segment's base), pies and donuts (the slice dimmed, the highlighted share a slice of the same angle with its radius in proportion), funnels (a centred bar on the same scale) and treemaps (the tile's bottom part, its height in proportion), and filter the other visuals, as Power BI does, unless the report sets "selections filter other visuals" (`defaultFilterActionIsDataFilter`). An explicit `HighlightFilter` on a visual that cannot draw highlights (tables, lines, …) filters it, with a warning; slicers always filter. Clicking the selected point again, the visual background, the empty canvas or Esc clears the cross-filter.

## Render verification

Every check below runs on committed fixtures, except the golden-image comparison, which needs optional local files. All renders use the bundled fonts and a fixed clock, so they are the same bytes on every OS.

**Render snapshots** (`crates/pbi-render/tests/render_snapshots.rs`): every page of the three Acme Outfitters reports, refreshed offline and rendered with its saved slicer selections, is summarised per visual (type, layout box, data points, warnings, every drawn text and a hash of the visual's SVG) plus a hash of the whole page's SVG, and compared with the `insta` snapshots in `crates/pbi-render/tests/snapshots/`. Each page is rendered twice and must give the same SVG. Any rendering change shows up as a snapshot diff naming the visuals that changed: review it with `cargo insta review` and accept it only when the change is intended.

**Expected-value assertions**: all 39 card values of the example's `expected.json` ([EXPECTED.md](../reference/examples/acme-outfitters/EXPECTED.md)) must be drawn above their labels on the rendered pages and appear in the SVG (`visuals_basics_reference.rs`), and must match in the visuals' DataViews (`query_reference.rs`), including a card over a table with no relationship path to a report filter, which keeps its unfiltered value. The tables, matrices, KPI, gauge and pie recorded in `expected.json` are checked in their DataViews (`query_reference.rs`: totals, rows, the KPI's last trend point) and several on the rendered pages (`visuals_grids_reference.rs`, `visuals_charts_reference.rs`: the Top N table's order, the calculation-group matrix's columns, the store tables, saved slicer selections, the KPI's indicator and goal). These asserts are never weakened (AGENTS.md rule 11).

**Microsoft samples** (`samples_reference.rs`): each sample report's structure matches its `expected.json` (pages, sizes, visibility, visual counts by type) and every page renders without panicking, with one render entry per visual; the larger fetched samples are checked when present ([README](../reference/samples/microsoft/README.md)).

**Synthetic tests** (`visuals_basics.rs`, `visuals_grids.rs`, `visuals_charts.rs`, `visuals_more.rs`, `conditional_format.rs`): each visual's layout rules on hand-built DataViews.

**Decomposition tree, key influencers and Gantt** (`visuals_ported.rs`, plus unit tests in `src/visuals/{decomp,key_influencers,gantt}.rs` and `src/query/exec/decomp.rs`): end-to-end on a synthetic model (query, DataView values, the saved path, the AI split and its warning, the MIT Gantt's roles and colours), each render checked for determinism and summarised node by node in an `insta` snapshot (`decomposition_tree`, `decomposition_tree_ai`, `key_influencers`, `gantt`, `gantt_mit`). The committed Microsoft samples `Corporate Spend.pbix` (one decomposition tree) and `Regional Sales Sample.pbix` (three key influencers, one decomposition tree) must draw these visuals without errors. The layouts follow Desktop observed as a black box; no golden image of them exists yet.

**DashCraft's own visual types** (`visuals_extended.rs`, its synthetic model in `tests/extended_support/`, plus unit tests in `src/visuals/extended/*.rs` and `src/query/plan.rs`): each of the 14 types is queried from an in-memory synthetic model (no fixture files), rendered twice (the same SVG) and summarised node by node in 25 `insta` snapshots (`histogram`, `bullet`, `bullet_vertical`, `box_plot`, `box_plot_violin`, `dumbbell`, `dumbbell_slope`, `org_chart`, `org_chart_left_to_right`, `venn`, `marimekko`, `calendar`, `sankey`, `sankey_by_destination`, `waterfall`, `waterfall_grouped_horizontal`, `gauge_arc`, `gauge_kpi`, `gauge_multiples`, `scatter`, `line_area`, `line_area_stacked`, `spec_default`, `spec_combo`, `spec_time`), with asserts of what is drawn (the histogram's counts adding up to the rows, every category, node and set named, the org chart's levels, the Sankey's cycle note, the gauge's variance, the trend's R², the spec's refusal and its place). Every type is also drawn on hostile data and formatting (no rows, BLANKs, huge and negative values, out-of-range options with every switch on, a hostile spec) at sizes from 0 × 0 to a sliver: no panic, no NaN or infinity in the SVG, the same SVG twice. The 47 unit tests of the layouts (binning, quartiles and densities, bullet thresholds, calendar weeks, label spreading, the tidy tree, Venn regions, Marimekko sums, Sankey columns, cycles and waypoints, least squares and quadrants, stacking and shading, the forecast split, waterfall steps, gauge readings and grids, spec parsing, scales, stacking and limits) are adapted from the original drawers' tests. `crates/pbi-ops/tests/visuals_extended.rs` adds every type through `Registry::execute` (`report.visual.add`, `addField` to its wells, `setProperty` of an option, `render.visual`) and checks that unknown options and wells are refused. `pbi_render::fuzz_spec_visual(&[u8])` (the spec parser and layout at hostile sizes) is the entry point for fuzzing it. Desktop cannot draw these types, so they have no Desktop reference.

**Desktop ground truth** ([reference/groundtruth](../reference/groundtruth/README.md), ADR-0011): the values behind the visuals come from DAX that is compared with Power BI Desktop's engine: every Acme measure per page and slicer filter and grouped by the visuals' dimensions, `SUMMARIZECOLUMNS` queries shaped like the report's visuals (`acme-visuals`) and every `FORMAT` string the model uses. This checks the numbers, not the drawing; the queries Desktop's own visuals send (Performance analyzer) are not recorded yet.

### Golden-image comparison

`crates/pbi-render/tests/golden.rs` renders each Acme Outfitters page at scale 2 and compares it with a PNG export of the same page made by Power BI (Desktop or the service), wherever one exists at `reference/golden/<example>/<report>/<page>.png`: the report's short name (`--report`) and the page's display name, for example `reference/golden/acme-outfitters/Overview/Executive Summary.png`. Golden images are optional local files: `reference/golden/` is gitignored, none are committed, and a page without one prints `SKIP: <file> missing`.

`pbi_render::golden` aligns the export with the render (the page scale from the page bounds, so any export scale works; the page at the top left, padding allowed: a 2560×1460 export of a 1280×720 page has the page in the top 2560×1440 px), then computes **SSIM** (Wang et al. 2004: 11×11 Gaussian window, σ = 1.5, K1 = 0.01, K2 = 0.03) on BT.601 luminance at one sample per page unit, per visual layout box and for the whole page. Each comparison writes the render, the aligned golden, a diff heatmap (regions outlined green or red) and the scores to `target/tmp/golden/` (never commit them).

Every visual region and the whole page must reach the default threshold, SSIM ≥ 0.85 (`pbi_render::golden::DEFAULT_THRESHOLD`); there are no per-page or per-region exceptions. A lower threshold needs the heatmaps inspected and the cause documented in `golden.rs` and here (AGENTS.md rule 11). Without golden images the same test still runs the pipeline on a render compared with itself (directly and inside export-like padding at another scale) and checks that renders through the visual cache match uncached ones. Run it with the scores printed: `cargo test -p pbi-render --test golden -- --nocapture`.

**Known differences from the service**:

- Text in DIN: no open metric-compatible DIN exists, so DIN text renders in Selawik; glyph shapes, advance widths and line metrics differ, so titles are about 4% narrower and text lands a few pixels off. Segoe UI text (Selawik) and Calibri text (Carlito) use metric-compatible fonts: same metrics, slightly different glyph shapes and stroke weights.
- Pie labels: truncation can keep one more digit.
- DashCraft never draws visual headers (the service shows them only on hover).

## Known gaps

- The lines of combo charts are not highlighted (their data labels and tooltips show the full values). How Desktop sizes a highlighted pie slice and treemap tile (radius or area, which edge) is not documented: DashCraft scales the radius and fills the tile from the bottom.
- A bookmark's changed Top N filters and cross-highlights, Q&A, and the visual header's and right-click menu's Analyze, Include and Exclude items are not available; focus mode, show as a table, spotlight, sort, copy and export data (CSV) are; drill works on chart axes and matrix rows, not on matrix columns. A bookmark's spotlight fades the other visuals to 20 % opacity (Desktop's exact fade is not documented).
- Range slicers have no date-picker calendar popup.
- Conditional formatting: web URLs and image icons, rules over columns on colors that a visual has once ([details](#conditional-formatting)); forecasts and the value labels of analytics lines; small multiples of other charts than bar, column, line, area and combo.
- Scatter play axes are not animated (the first frame is drawn). Maps use bundled offline Natural Earth vectors (`countries.tsv`, `us_states.tsv`, `places.tsv`) rather than live map tiles or sub-country divisions outside US states.
- Button hover/press states are not drawn. Images from web URLs and data-bound images are not drawn; image scaling is not checked against Desktop.
- Report-level measures (`reportExtensions.json`) evaluate in visuals but not in `dax.query`.
- Data reduction is a plain cap, not Power BI's sampling algorithms.
- Key influencers show only their frame (no statistics); a decomposition tree's AI split may pick a different field than Power BI; neither the tree nor the Gantt is interactive yet, and the Gantt has no per-member row formatting, category subtotals, today line or tooltips.
- DashCraft's own visual types have no tooltips, highlights or cross-filtering, and two of their options (`lines.emphasize`, `forecast.from`) are not in the Format pane yet; Power BI Desktop cannot draw them ([details](#dashcrafts-own-visual-types--partial)).
- No DIN metric-compatible font is bundled (no open one exists); Calibri uses Carlito.
