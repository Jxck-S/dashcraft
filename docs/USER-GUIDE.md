# DashCraft user guide

DashCraft opens Power BI files offline. This guide covers the desktop app, then CLI recipes for scripts and CI. Every command and flag is in [CLI.md](CLI.md); supported formats are in [FORMATS.md](../FORMATS.md) and visuals in [VISUALS.md](VISUALS.md).

DashCraft is a **viewer**: nothing you do in it changes the file you opened. It never contacts the network (unless you turn on the opt-in [AI features](#ai-features-opt-in) and allow a request) and never runs scripts, custom visuals or connectors embedded in a file.

## Contents

- [Opening files](#opening-files)
- [The window](#the-window)
- [Views](#views)
- [Loading data](#loading-data)
- [Interacting with a report](#interacting-with-a-report)
- [View as roles](#view-as-roles)
- [Parse people field](#parse-people-field)
- [Diagnostics and linting](#diagnostics-and-linting)
- [AI features (opt-in)](#ai-features-opt-in)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [CLI recipes](#cli-recipes)

## Opening files

Open a file or folder with any of:

- **File → Open** (Browse this device, or Open a folder), the start page, Ctrl/⌘+O (file) or Ctrl/⌘+Shift+O (folder);
- **File → Recent**;
- drag and drop onto the window;
- the command line: `dashcraft open <path>` (from the CLI) or `dashcraft-app <path>`.

What you can open: a `.pbip` file or project folder, a `*.SemanticModel` or `*.Report` folder, a `.pbix` or unzipped PBIX folder, a `.pbit`, `model.bim`, a TMDL folder, `.abf`, `.vpax`, an Excel workbook with a Power Pivot model, `.pq`/`.pqt`, dataflow definitions, `.rdl`, `.pbids`, `.pbiviz`, `.mez`/`.pqx`. DashCraft recognises the format from the content, not the extension.

One document is open at a time; opening another replaces it. A report connected to a model in the Power BI service (`byConnection`, or a live-connected PBIX) shows the banner *Remote model — not available offline*: pages, visuals and fields are listed, but there is no data to show.

## The window

The layout follows Power BI Desktop ([details](../app/docs/desktop-ui-reference.md)). Commands DashCraft does not implement are present but disabled, with the tooltip "Not available in DashCraft (yet)".

- **Title bar**: the file name and **Search** (Alt+Q) over the ribbon's commands, the views and the model's tables, columns and measures.
- **Ribbon**: the tabs depend on the view. Working commands include Home → **Transform data** (read-only Power Query editor and its menu: Data source settings → **Blob map…**, Edit parameters, **Load CSV manually…**), **Refresh**, **Manage relationships**, Design → Themes (the report's theme, read-only), View → **Page view**, **Filters**, **Selection**, **Properties**, **Reset to default**, **Outline**.
- **View rail** (left): Report, Table, Model, DAX query, TMDL.
- **Right panes** (Report view): **Filters**, **Visualizations**, **Data**. Each collapses to a strip.
- **Formula bar**: the DAX of the selected measure, calculated column or calculated table as `Name = expression`. Edit it and press Enter or ✓ to apply (Shift+Enter starts a new line, Esc or ✕ cancels); read-only when the model is remote. **New column** (Modeling, Table tools or Column tools, or right-click a table or column in the Data pane) opens it on `Column = ` for that table: write the DAX and press Enter to add the calculated column (one undo step), or Esc to drop it. The column's data type comes from its values, so load the data first (Home → **Refresh**) when the table shows `—` rows. **New measure** (Home, Modeling or Table tools, or right-click a table, column or measure in the Data pane) opens it on `Measure = ` (`Measure 2`, … when the name is taken anywhere in the model) for the selected table, or the table of the selected column or measure; **New table** (Modeling or Table tools) opens it on `Table = ` for a calculated table such as `Table = DISTINCT(Stores[Region])`. Enter creates the measure or table (one undo step) and selects it; a DAX error stays under the editor until you fix it or press Esc. While you type, the DAX is coloured and problems are underlined; typing a name, `[` or `'` (or Ctrl+Space) lists suggestions (↑ ↓ to choose, Enter or Tab to insert, Esc to close), `(` and `,` (or Ctrl+Shift+Space) show the function's parameters, pointing at a name (or Ctrl+K Ctrl+I) describes it, and Shift+Alt+F formats the expression. Desktop's editing keys work too: Tab indents (Ctrl+M makes Tab move to the next control instead), Alt+↑ ↓ move lines, Shift+Alt+↑ ↓ copy them, Ctrl+Shift+K deletes them, Ctrl+L selects a line, Ctrl+Shift+\\ jumps to the matching bracket and Shift+Alt+→ ← widen and narrow the selection; the full list is in [the app's keyboard reference](../app/docs/desktop-ui-reference.md#keyboard).
- **Mark as date table**: select a table and use Table tools → **Mark as date table** (or right-click the table in the Data pane). Turn on *Mark as date table*, choose the date column, and the dialog checks it over the loaded data before OK: a date or date/time column with no blanks, one row per date, no missing days and, for date/time, the same time of day. *Validated successfully* enables OK; otherwise it names the problem (for example the first repeated or missing date). Load the data first (Home → **Refresh**). **Date table settings** reopens it on a marked table to change the date column or turn the marking off. Each change is one undo step and is saved as `dataCategory: Time` on the table and `isKey` on the column, as Power BI Desktop saves it.
- **Auto date/time**: File → **Options and settings** → **Options** → Current file → **Data Load** → *Auto date/time* gives every date column of an imported table (except on the marked date table and on the many side of a relationship) Power BI Desktop's hidden date table with a **Date Hierarchy** (Year, Quarter, Month, Day), shown under the column in the Data pane; files saved by Desktop with the option on show it too. Turning it off removes them, and visuals that use a date hierarchy stop working. Each change is one undo step and is saved as Desktop saves it (`LocalDateTable_…` and `DateTableTemplate_…` tables). Date columns added later get a date hierarchy when you turn the option off and on again.
- **Manage relationships** (Home or Modeling): the model's relationships with **New relationship**, **Edit**, **Delete** and **Autodetect**. Create relationship picks the two tables and columns, then preselects the cardinality and cross-filter direction their loaded data suggests (one to one with Both when both columns are unique, many to one towards the unique one, else many to many); Edit relationship changes the cardinality, the direction, *Make this relationship active* and *Apply security filter in both directions* (only with cross-filter direction Both, so row-level security filters also go both ways). The change is checked as you edit it: a one side with duplicate or blank values in the loaded data ("The cardinality you selected isn't valid for this relationship", naming a repeated value) or a second active path between two tables is shown before OK and cannot be applied; warnings (for example duplicate keys when the data is not loaded yet) need a second OK (**Apply anyway**). **Autodetect** creates the relationships the loaded data suggests between columns with the same name (one side unique and most values matching, skipping tables already related and ambiguous paths) and says how many it found. Load the data first (Home → **Refresh**). **Delete** first lists what uses the relationship: DAX that names it (`USERELATIONSHIP`, `CROSSFILTER`) and visuals that combine fields of its two tables and lose their filter path. Each change, and each Autodetect, is one undo step.
- **Groups** (right-click a column in the Data pane or its header in the Table view → **New group**, or Column tools → **Data groups** → **New data group**): the Groups dialog adds a group column to the table, as Power BI Desktop's does. *List* groups text (or any) values: select values under *Ungrouped values* (Ctrl/Shift+click) and press **Group** to make a group of them (rename it below the list), **Ungroup** to take values back out; tick *Include Other group* to put every ungrouped value in one group (`Other`), else they keep their own value. *Bin* (number, date and date/time columns) puts values in ranges of a *Bin size* (with a unit for dates, from years to seconds; **Reset to default** suggests about ten bins over the loaded values) or a *Count of bins*. OK adds the column (`<Column> (groups)` or `<Column> (bins)`), one undo step; on a group column the same menus offer **Edit groups** to change or rename it, and the Table view column menu's **Delete** removes it. Load the data first (Home → **Refresh**). Saving writes it as a calculated column with Desktop's grouping metadata, so Power BI Desktop shows it as a group.
- **Status bar**: the view's status (Page X of Y, table and column, query status), the data state (cached, loaded, refreshing, errors), diagnostic counters and the zoom slider.

## Views

### Report view

The page as the Power BI service draws it, on a gray surround. Page tabs are below the canvas (hidden pages greyed; Ctrl/⌘+Page Up / Page Down move between pages); a report picker appears when a project has several reports. Zoom with View → Page view (Fit to page, Fit to width, Actual size), the status bar slider or Ctrl/⌘+wheel.

When the project's model is local, the report can be edited, each change one step you can undo and File → Save writes it to the PBIR files: drag the selected visual by its edges or resize it by its handles (from the keyboard: arrows move it, Alt+arrows resize it, Shift for 10 px steps, Delete removes it); the "+" after the page tabs adds a page, double-click or F2 renames a tab and ✕ on the active tab deletes the page (not the last one).

Panes:

- **Filters**: filter cards on the selected visual, this page and all pages, as in reading view: cards hidden in view mode are left out unless you tick "Show n hidden filter cards", locked cards show a lock. Your slicer selections and cross-filter appear as "Slicer: …" and "Selection: …" cards with a clear button.
- **Visualizations**: *Build* shows the gallery with the selected visual's type and its field wells. With a local model a gallery tile changes the selected visual's type (fields the new type cannot hold are dropped) or, in *New visual* mode or with nothing selected, adds a visual; select a column or measure in the Data pane and press a well's "+" button to bind it, and use ↑ ↓ and ✕ to reorder and remove fields; *Format* shows the visual's formatting objects (Visual and General cards) read-only.
- **Data**: tables, measures, columns and hierarchies with Power BI's icons; the selected visual's fields are ticked. Tooltips show the source column name when it differs from the display name, the data type, the description and a measure's current value. Hidden objects are behind "View hidden" in the ⋯ menu. Each table shows its row count (`412`, `12.3K`, `—` when not loaded), coloured by the last refresh result. Display folders show as folders, and `Sales\Online` as a folder inside another. Right-click a column for **Create hierarchy** (`<Column> Hierarchy`) or to add it to a hierarchy of its table; expand a hierarchy to see its levels and right-click one to rename it, remove it from the hierarchy or move it up or down; right-click the hierarchy to rename or delete it. **Delete from model** on a table, calculated column, measure or hierarchy (also the Properties pane's button, a table card's menu in the Model view and the Delete key in the Data pane and the Model view) first lists what goes with it (a calculated column's relationships, hierarchy levels and sort-by settings) and what refers to it and will break (measures, calculated columns, visuals, filters, …, grouped by kind); **Delete** deletes it as one undo step, **Cancel** keeps it. Data columns come from the table's query and cannot be deleted yet. Select a hierarchy to edit its name, description, display folder, Hidden and levels in the Properties pane. Ctrl+click or Shift+click selects several columns, measures or hierarchies (of any tables): the Properties pane then edits their shared description, display folder, format string and Hidden, all as one undo step.
- **Selection**: the visuals in layer and tab order; click to select.
- **Properties** (View → Properties): every property of the selected table, column, measure, partition, relationship, expression, page, visual or filter, with its DAX, M or JSON, annotations, unmodelled properties and the source file and line or JSON pointer. With a local model, a measure's **Home table** list (also Measure tools → **Home table**) moves it to another table, one undo step; report visuals that use it follow, columns of the old table its own DAX used without a table name are qualified so its value stays the same, and saving writes it into that table's file.
- **Formats and KPIs**: Measure tools and Column tools → **Formatting**, and the Format section of the Properties pane, set a measure's or column's format as Desktop does: the **Format** list (General, Whole number, Decimal number, Currency, Percentage, Scientific, date/time formats for date columns), the **Currency** menu (`$`), **Percentage** (`%`), **Thousands separator** (`,`), the decimal buttons and **Decimal places** (0 to 15). DashCraft writes the same format strings as Desktop (`\$#,0.00;(\$#,0.00);\$#,0.00` for US dollars) and shows **Custom** for a format string the controls cannot express. For a measure, Format → **Dynamic** makes the format depend on a DAX expression, such as `IF([Total Sales] >= 1000000, "#,0.0,,\M", "#,0")`: the formula bar gets a **Measure** / **Format** list at its left, and Format edits that expression; visuals and cards then format each value with it. Measure tools → DashCraft → **KPI** (or **Add KPI…** in the Properties pane) gives a measure a KPI: a target (another measure, a value or a DAX expression), a status (two thresholds as percentages of the target, or your own DAX returning -1, 0 or 1) with its graphic, and an optional trend. Each change is one undo step and is saved with the model.

The **Measures** panel docked under the canvas (collapsed by default) lists every model measure. By default each value is computed as on the canvas (report and page filters, slicer selections, cross-filter); you can switch to no filters, the report's filters, or report and page filters. Measures that fail show ⚠ with the message and DAX in the tooltip. View → **Outline** shows the page as a table of visuals with positions and fields instead of the rendered page.

### Table view

A grid of the table chosen in the Data pane. Rows load as you scroll. Click a header to sort (ascending, descending, none). Right-click a header, press its ▾ or Shift+F10 for the column menu: **Sort ascending**, **Sort descending**, **Clear sort**, **Clear filter** (when the filter names the column) and **Clear all filters**, **Copy** (the column) and **Copy table** (tab-separated, the rows shown as sorted and filtered, at most 100,000), **New measure**, **New column**, **Refresh data** (this table), and with a local model **Rename** (also F2 on the header: type the name, Enter applies, Esc cancels; DAX and report fields follow), **Delete** (asks first and lists what uses the column; a column loaded by the query is refused with the reason), **Hide in report view** / **Unhide**, **Unhide all** and **Sort by column** (the other columns of the table); then column statistics, *Filter on this column*, *Parse people field…* and *Remove derived column*. Each edit is one step you can undo. The filter box takes a SQL `WHERE` expression (`"Status" = 'Shipped'`); Enter applies, Esc clears, ⓘ shows the syntax. Click a cell or use Column tools → **Column statistics** for rows, blanks, distinct values, min and max of the rows the filter keeps. The status bar shows the table's rows and the selected column's distinct values; with a filter, those of the filtered rows (`Table: Orders (1,234 of 5,000 rows)   Column: Region (3 distinct values)`).

Column tools edits the selected column: **Name**, **Data type**, **Format**, **Summarization**, **Data category** and **Sort by column**; Table tools edits the table's **Name** (Enter applies, Esc restores). Changing a loaded column's data type converts its values, as Desktop does: numbers become whole numbers rounded half to even (2.5 becomes 2), text is read as numbers or dates in the en-US format, and values become text as a refresh writes them (whole numbers with every digit), so the next refresh loads the same values. Undo restores the exact old values; to stay within the memory limit, a long series of type changes drops the oldest undo steps, and a change whose converted data alone exceeds the limit is refused. If one value does not convert, nothing changes and the status bar names it (`Cannot convert value 'West' of type Text to type Number.`). A column of a calculated table takes its type from the table's DAX. Data groups are not available yet; Table tools → **Mark as date table** is described [above](#the-window). Table tools → **Schema** shows columns, types, kinds, source columns and format strings.

### Model view

A diagram of table cards and relationship lines with cardinality and cross-filter arrows (inactive relationships dashed). Positions come from the project's `diagramLayout.json` when present, else an automatic layout. Drag to pan, Ctrl/⌘+wheel to zoom, Fit to screen. Home → **Manage relationships** lists every relationship.

With a local model you can edit the diagram: drag a table card by its header to move it, and drop a column on a column of another table to open **Create relationship** with that pair filled in. The **+** after the layout tabs creates an empty layout; double-click a tab to rename it, or right-click it to rename or delete it. Right-click a table card in **All tables** for **New layout with related tables**. In a custom layout, **Add a table…** places a table, and a card's menu adds its related tables or removes it from the layout. The **All tables** layout cannot be renamed or deleted. Each change is one undo step and is saved to the project's `diagramLayout.json`. The Data pane's **Model** tab lists the model's tables, relationships, roles, cultures, perspectives, calculation groups, functions and expressions; click an item to select it.

**Calculation groups** change how every measure is calculated by the item chosen in a slicer or a visual (time intelligence such as YTD or prior year, currency conversion). Modeling or Model view Home → **Calculation group** adds one, named `Calculation group` with a `Name` column and a first item `Calculation item = SELECTEDMEASURE()`, and turns on the model's *Discourage implicit measures* as Desktop does (one undo step). The item opens in the formula bar: write `Name = expression` and Enter renames it and sets its DAX. In the Model tab, expand a calculation group and click an item to edit it in the formula bar. With the group selected, the Properties pane edits its **Precedence** (each group needs its own; a higher precedence is applied first), the **Multiple or empty selection expression** and **No selection expression** with their format string expressions, and its items: **New calculation item**, move up and down, delete, and an item's name, expression, format string expression (a DAX expression returning the format, such as `"0.0%"`) and description. Each change is one undo step, visuals update without a refresh, and File → Save writes the group's table file. Delete a group with **Delete from model** like any table.

**Field parameters** let a report reader choose which measures or columns a visual shows. Modeling → **New parameter** → **Fields** opens the *Parameters* dialog: name the parameter, search the field list and add fields (Enter, double-click or **Add**), order them with **Move up** / **Move down** (or Alt+↑ / Alt+↓) and rename their display names. **Create** adds a table with one row per field (`("Total Sales", NAMEOF('Sales'[Total Sales]), 0)`), its display column and hidden *Fields* and *Order* columns, as Desktop does. Put its display column in a slicer, and the same column on a visual's axis or values: the visual shows the fields selected in the slicer (all of them when nothing is selected), labelled with their display names. Reports made in Desktop with field parameters render the same way. With the parameter's table selected, **New parameter** → **Edit fields** (or Table tools → **Edit fields**) changes its fields, order and display names; each change is one undo step, visuals update without a refresh, and File → Save writes the table. Delete a parameter with **Delete from model**.

**Numeric range (what-if) parameters** let a report reader pick a number, such as a discount or a growth rate, and use it in measures. Modeling → **New parameter** → **Numeric range** opens the *Parameters* dialog: a name, the data type (whole, decimal or fixed decimal number), the minimum, maximum and increment, an optional default and *Add slicer to this page* (in the Report view). **Create** adds, as one undo step, a table of the values (`GENERATESERIES(0, 50, 5)`), a measure `<Name> Value` that returns the value selected (the default when none or several are) and a single value slider on the page. Use `[Discount Value]` in your own measures, for example `[Total Sales] * (1 - [Discount Value] / 100)`: drag the slider, use the arrow keys (one increment per press) or type in its box, and visuals follow. Above 1,000 values DashCraft warns that Power BI Desktop's slicer samples them; more than 100,000 are refused.

### DAX query view

Run `EVALUATE` queries (with `DEFINE` and `ORDER BY`) over the loaded data. F5 or Ctrl/⌘+Enter runs the query, or only the selected lines; Ctrl/⌘+/ comments lines; Run turns into Cancel while a query runs. Results show up to 1,000 rows per `EVALUATE` ("Result n of m"), with **Copy** as tab-separated text. The Data pane's **Quick queries** (Show top 100 rows, Evaluate, Define and evaluate, Show data preview) write a query for you. Queries never change the model.

```dax
EVALUATE
SUMMARIZECOLUMNS ( Stores[Region], "Orders", [Order Count] )
ORDER BY [Orders] DESC
```

### TMDL view

The model as TMDL scripts, read-only: a project's own `.tmdl` files verbatim, or TMDL generated from a `model.bim`, PBIT or PBIX model. Selecting a table opens its script.

### Transform data

Home → **Transform data** opens a read-only Power Query editor with the M partitions, shared queries, parameters, measures, calculated columns and calculated tables, filterable by name or text.

## Loading data

Opening a file loads what Power BI Desktop shows when it opens it: a PBIX's saved data, a PBIP's
local data cache, and a template's refresh. A PBIP without a cache opens without data, as in
Desktop. Data comes from:

| Source | Used for | How |
|---|---|---|
| Embedded data | PBIX, `.abf`, Excel Power Pivot | Loaded automatically on open (decoded, no M runs); **Refresh** reloads it |
| Local data cache | PBIP with `<Model>.SemanticModel/.pbi/cache.abf` (saved by Power BI Desktop) | Loaded automatically on open; a banner says *Loaded cached data (as of …)* |
| M queries | PBIT (refreshed automatically on open), PBIP without a cache, `model.bim`, TMDL folders | **Refresh** runs the partitions in DashCraft's own M engine |
| A CSV you pick | any table whose refresh failed | **Load CSV manually…** |

**Refresh** (Home → Refresh, Table tools → Refresh table, or the Data pane menu) shows a panel with per-table progress and **Cancel**; cancelling keeps the previous data. Then it lists rows, source and duration per table, and for failures the message, a hint and **Load CSV manually…** when a CSV can stand in. Calculated columns and tables are computed after the tables they depend on; when a table fails, what depends on it is skipped with the reason.

**Templates.** Power BI Desktop asks for a template's parameter values before its first refresh.
DashCraft refreshes with the values saved in the template and says so in a banner, with **View
parameters**; it cannot edit parameters yet.

**Cached data.** The cache is Power BI Desktop's last refresh, so it can be older than the source. **Refresh from source** in the banner runs the M queries instead. Calculated objects missing from the cache are computed; a table missing from it fails with the CSV fallback.

**Blob map.** DashCraft never reads Azure Blob Storage. M queries that call `AzureStorage.Blobs(url)` read local files listed in a `blob-map.json` instead. Pick it with Transform data ▾ → Data source settings → **Blob map…** (or File → Options and settings), or start the app with `DASHCRAFT_BLOB_MAP=<path>`. It applies to the next refresh and lasts for the session; × stops using it. Without a map, those tables fail with an "offline" hint. Format (paths relative to the map; never put credentials in it):

```json
{
  "containers": {
    "https://<account>.blob.core.windows.net/<container>": {
      "folder/data.csv": "csv/data.csv"
    }
  }
}
```

**Load CSV manually…** (refresh panel, Transform data ▾, Data pane menu, Table tools, or the Table view's error banner) loads a CSV, TSV or TXT file into a table: choose the delimiter (comma, semicolon, tab, pipe, other), whether the first row is a header, and the encoding (detect, UTF-8, Windows-1252, UTF-16 LE). CSV columns are matched to the table's columns by name (source column, then display name, case-insensitive), or by position when there is no header row, and converted to the model's types. Missing columns and values that do not convert load as BLANK, with warnings in a toast. Dependent calculated objects are recomputed. Calculated tables cannot be loaded from CSV. A later refresh runs the table's query again and keeps the CSV data if it fails.

**Enter data** (Home) types a small table in by hand, as Power BI Desktop's Create Table dialog does: name the table (`Table`, `Table 2`, …), click a cell to edit it, Tab and Enter move to the next cell (past the last row they add one, as the `*` row does; the `*` header adds a column), double-click a header to rename it, right-click a cell or header to rename or delete its column or delete its row, paste tab-separated text copied from a spreadsheet, and **Use first row as headers** for pasted headers. Each column's type is inferred from its values (whole number, decimal, true/false, date, …, else text); the list under the header overrides it. **Load** creates the table with Desktop's query (the rows stored in it, then *Changed Type*), loads it at once and adds one undo step. Right-click the table in the Data pane → **Edit data** reopens the dialog with its content; Load changes it in one undo step, keeping its measures, relationships and the columns you kept (a column used by a relationship, hierarchy or sort-by cannot be removed). The query saves to TMDL or `model.bim` and refreshes like any other.

Other data-access functions (SQL, web, files, SharePoint, …) are never evaluated: their tables fail with "unsupported" and offer the CSV fallback.

## Interacting with a report

The Report view behaves like Power BI's reading view:

- **Slicers**: click an item to select it. With *Multi-select with Ctrl* (the default) a click replaces the selection and Ctrl/⌘+click adds or removes; *Single select* always replaces; without either, every click toggles. **Select all** switches between all and none. Click a dropdown to open its list, type in the search box when the slicer has one, scroll with the wheel. Hover the header and click the eraser to clear. Slicers synced across pages (Power BI's Sync slicers) share their selection: selecting or clearing in one changes the others, including hidden ones. Range slicers: drag a handle (or focus it and use the arrow keys, Home and End) or type a bound in a box (dates as `2025-03-01` or `3/1/2025`). Relative-date slicers: pick Last, Next or This, a number and a period; they count from the current date (`--now` on the CLI). When the report adds an Apply button to slicers, or the page has a visible *Apply all slicers* button, your selections wait: the slicer shows them, and the rest of the page changes when you click **Apply** on the slicer or the page's button.
- **Cross-filtering**: click a pie slice, bar, column, line point, table row or matrix row. The other visuals on the page filter per the page's interaction settings, and the source dims its other points. Ctrl/⌘+click adds or removes points. Click the point again, the visual's background, the empty canvas or press Esc to clear. Bar, column, combo, pie, donut, funnel and treemap charts highlight the selection instead (the full shape dimmed, the selected part solid), as in Power BI, unless the report's interaction settings say to filter.
- **Tooltips**: hover a data point for its category, series, value and tooltip fields, or, when the visual uses a report tooltip page (or a tooltip page matches the point's fields), that page filtered to the point; hover a visual with ⚠ for the error and the measure's DAX.
- **Tables and matrices**: scroll with the wheel (Shift+wheel horizontally); double-click a matrix row or click its +/− to expand or collapse.
- **Buttons**: Back returns to the previous page you visited; page navigation buttons go to their page; Clear all slicers clears them; Apply all slicers applies your pending slicer selections. Bookmark buttons apply their bookmark: its page, slicer selections, cross-filter, drill state and spotlight (the status bar names the parts DashCraft does not apply yet, such as filters or hidden visuals). Drillthrough buttons go to their drillthrough page filtered on the data point you selected (with *Keep all filters*, also on this page's filters, slicers and cross-filter and the visual's own filters; the status bar names the filters not kept), and Back returns. A report that allows cross-report drillthrough is a target from the other reports of the same file: its pages are listed as "Page (Report)", the report switches and Back returns to the source report. Right-click a bar, column, point or row that has drillthrough pages and choose its page under **Drill through** (the item is disabled when none applies). A chart whose axis (or a matrix whose rows) has several fields, such as a date hierarchy, shows drill buttons at the top right when you point at it: **Drill up**, **Drill mode** (then a click on a bar drills down into it), **Show next level** and **Expand to next level**; the same items are in its right-click menu. Drilling down also filters the page's other visuals when the report is set to. Every visual shows **Focus mode** and **More options** (…) at the top right when you point at it. Focus mode fills the page with the visual; **Back to report** returns. More options has **Show as a table** (the visual with a table of its data below it), **Spotlight** (fades the other visuals), **Sort axis** (sort descending or ascending, the field to sort by, and back to the saved sort) and **Export data** (the summarized data the visual shows, or the underlying rows, as a CSV file). Right-click a bar, point or cell for **Copy value** and **Copy selection** (tab-separated, pastes into a spreadsheet) as well. Web URL buttons show the address with **Copy link**; DashCraft never opens links. Q&A is not available.
- **Bookmarks pane** (View → Bookmarks): lists the report's bookmarks, in groups as in Power BI; click one to apply it (the one applied last is highlighted). **View** starts a slideshow: a bar above the page tabs shows the bookmark's name and position, with **Previous**, **Next** and **Exit** (or Esc). Adding, updating and renaming bookmarks is not available.
- **Selection**: click a visual to select it for the Filters, Visualizations, Data and Properties panes. Tab and Enter select visuals with the keyboard.
- **Reset to default** (View tab): back to the selections saved in the report, with no cross-filter.

File → **Save** (or Save as) keeps your applied slicer selections and the filters a bookmark changed in the report, as Power BI Desktop does, as one step you can undo; Reset to default then goes back to them. Reports that turn off persistent filters, and PBIX reports in the older layout, keep the saved selections. Cross-filters, drill state and selections waiting for **Apply** are not saved.

## View as roles

A model with row-level security roles can be viewed the way a member of those roles would see it, as with Power BI Desktop's **Modeling → View as** (also **Home → Security → View as** in the Model view). The button is disabled when the model has no roles, perspectives or cultures.

1. Click **View as**. The *View as roles* dialog lists every role with its table filters (DAX). Check one or more roles: a row is visible if any checked role allows it.
2. For roles that filter by user (marked *per user*: they call `USERPRINCIPALNAME()`, `USERNAME()`, `USEROBJECTID()` or `CUSTOMDATA()`), check **Other user** and type the user principal name, for example `ann@contoso.com`. Other user without a role only sets the user.
3. To see only a perspective's objects in the Data pane, pick it under **Perspective** (with or without roles; see [Perspectives](#perspectives)).
4. To see the model in another language, pick a culture under **Culture**: the Data pane and the visuals show its translated captions (see [Translations](#translations)).
5. Click **OK**. If a role's filter cannot be evaluated (a missing column, a DAX error), the dialog shows the error and nothing changes.

While a view is active, a yellow bar says **Now viewing as: <roles>** (and the other user). The report canvas, the Table view grid, the Measures panel, the Data pane values and DAX queries all show only the allowed rows; filters follow relationships in their security direction, and `ALL()` cannot see past them. Refreshes, CSV loads and derived columns keep the view (if its filters then fail, every table shows empty and the bar says why). **Stop viewing** shows all rows again; **View as…** changes the roles or the user.

The view is never saved to the file and ends when the document closes. Members listed in the model are shown in the dialog for information only: DashCraft does not look users up. Scripts and agents use `security.roles` and `security.viewAs` ([COMMANDS.md](COMMANDS.md)): `dashcraft run security.viewAs --doc model.pbip -p 'roles=["East"]'` prints the rows each table shows as East, and in a `dashcraft run --batch` file, `dashcraft serve` or `dashcraft mcp` session the following commands see only those rows.

When the viewed roles hide tables or columns (object-level security), the Data pane leaves them out, and queries, visuals and measures that use them fail with *Cannot find column …* instead of showing values; other values are unchanged. An object stays visible when one of the viewed roles grants it.

A role's filter can read another table that the role also filters, for example a filter on Regions that keeps the regions with sales (`CALCULATE(COUNTROWS(Sales)) > 0`) while the role also filters Sales: it sees only the Sales rows the role allows. Filters that read each other in a cycle are refused with an error.

### Manage roles

**Modeling → Manage roles** (also in the Model view's Home tab) creates and edits the roles, as Power BI Desktop's *Manage security roles* dialog does. It needs a document with a local model.

- **New** adds a role named *Untitled* (*Untitled 2*, … when taken); type its name in **Role name** and press Enter to rename it. **Delete** asks first, then removes the selected role.
- Pick a table to filter it for the selected role (a filter icon marks the filtered ones). **Rules** build the filter from a column, a condition (*Equals*, *Is one of*, *Contains*, *Is blank*, …) and a value (separate several values with commas); several rules combine with *And* or *Or*. **DAX editor** takes any DAX expression that is TRUE for the rows to keep (Ctrl+Enter applies). **Apply filter** sets it, **Clear filter** removes it; a filter whose DAX does not parse is kept with a warning, and View as with the role shows no rows until it is fixed.
- **Object security** hides the selected table, or some of its columns, from the role (Power BI's object-level security): set **Table** to *None* to hide the whole table, or a column to *None* to hide that column; *Read* shows it again (columns cannot be set while the table is *None*). A hidden-eye icon marks the tables that carry object security. A table that links other tables in a relationship chain cannot be hidden, as in Power BI. Object security and row filters of different roles cannot be combined in one View as (Power BI refuses users who belong to such roles); one role may have both.
- **Description** and **Members** (one per line) are kept in the file as text; members are usually assigned in the Power BI service, and DashCraft does not look them up.

Each change is one step you can undo (Ctrl+Z), and an active View as follows it at once: a renamed role stays viewed, a deleted one leaves the view. **Save** writes the roles to the project's `roles` folder (or `model.bim`). Scripts use `security.role.create`, `security.role.update`, `security.role.delete` and `security.role.setTablePermission` ([COMMANDS.md](COMMANDS.md)). `security.role.setObjectPermission` sets object-level security.

### Perspectives

A perspective is a named subset of the model's tables, columns, measures and hierarchies, for a simpler field list. **Modeling → Perspectives** (also in the Model view's Home tab) creates and edits them. Power BI Desktop has no perspective editor (perspectives are usually edited with Tabular Editor or in the TMDL view); this dialog is a DashCraft addition on the same file format.

- **New** adds a perspective named *Perspective* (*Perspective 2*, … when taken); type its name in **Name** and press Enter to rename it, and add a **Description** if you like. **Delete** asks first.
- Check a table to put all its objects in the perspective, also those added to the table later. Expand a table (the arrow before it, or Enter/Space on it) to check single columns, measures and hierarchies; the table's checkbox then shows a mixed state.
- Each change is one step you can undo. Renaming a table, column, measure or hierarchy renames it in every perspective, deleting it removes it there (undo puts it back). **Save** writes the perspectives to the project's `perspectives` folder (or `model.bim`).

**View as** with a perspective shows only its objects in the Data pane (the yellow bar names it); **Stop viewing** shows them all again. A perspective is not security, as in Analysis Services: visuals, measures and DAX queries still see the whole model, and fields outside the perspective keep working. Scripts use `model.perspectives`, `model.perspective.create`, `model.perspective.update`, `model.perspective.delete` and `security.viewAs` with `perspective` ([COMMANDS.md](COMMANDS.md)).

### Translations

A culture holds the translated captions, descriptions and display folders of the model's objects in one language (Power BI shows them to report readers whose language matches). **Modeling → Translations** (also in the Model view's Home tab) adds, edits and deletes them. Power BI Desktop has no translation editor (translations are usually edited with Tabular Editor or in the TMDL view); this dialog is a DashCraft addition on the same file format.

- Type a language tag such as `pt-PT` or `de-DE` under **Cultures** and press Enter or **Add**; an invalid or existing tag is refused under the field. **Delete** asks first, then removes the selected culture with its translations.
- The grid lists the model, its tables and their columns, measures, hierarchies and levels with a **Caption**, **Description** and **Display folder** cell each (display folders for columns, measures and hierarchies). Type a translation and press Enter or leave the cell; a blank cell clears it; Esc puts the saved text back. **Search** filters by name or translation, **Without caption only** shows what is left to translate, **Show hidden** adds hidden objects.
- Each change is one step you can undo. Renaming a table, column, measure, hierarchy or level renames its translations, deleting it removes them (undo puts them back). **Save** writes each culture to the project's `cultures` folder (or `model.bim`). Q&A linguistic metadata of a culture is kept as is (its synonyms are edited in the Properties pane; see [Synonyms](#synonyms)).

**View as** with a culture shows its captions in the Data pane (the name is in the tooltip; translated display folders group the fields) and in the visuals: table and matrix headers, axes, legends, card labels, automatic titles and slicer headers. The aggregation prefix (*Sum of*), titles and text typed in the report, and the automatic date hierarchy levels stay as they are. A culture is not security: values and queries are unchanged. Scripts use `model.cultures`, `model.culture.create`, `model.culture.delete`, `model.translation.set` and `security.viewAs` with `culture` ([COMMANDS.md](COMMANDS.md)).
### Synonyms

Q&A matches the words of a question to the model through each object's name and its **synonyms**, stored per culture in the culture's linguistic metadata (Power BI Desktop edits them in the Model view's Properties pane and in Q&A setup). Select a table, column or measure and open the **Properties** pane (View → Properties outside the Model view): the **Synonyms** field lists its synonyms separated by commas, one field per culture (*Synonyms (de-DE)* …) when the model has several.

- Type the terms, separated by commas, and press Enter or leave the field; Esc puts the saved text back. Repeats are dropped; a blank field removes the synonyms. Each change is one step you can undo.
- A model without cultures gets its default culture (else n-US) with the first synonym, in the same step. **Save** writes it to the project's cultures folder (or model.bim) as Power BI's Q&A JSON; everything else in the linguistic metadata (terms Power BI generated or suggested, weights, phrasings, other objects) is kept as written. A generated term you remove is marked deleted, as Power BI does, so it does not come back.
- Renaming a table, column or measure keeps its synonyms; deleting it removes them (undo puts them back). Older files with XML linguistic metadata show the synonyms read-only.
- DashCraft has no Q&A visual or Q&A setup yet; scripts use `model.synonyms` and `model.synonyms.set` ([COMMANDS.md](COMMANDS.md)).
## Parse people field

Some sources export people pickers as Python-style lists, for example `[{'firstName': 'Ada', 'lastName': 'Lovelace', …}]`, quoted with `'` or `"`. To turn such a text column into readable names, right-click its header in the Table view (or Column tools → **Parse people field…**). A preview shows how many cells parse into names, how many stay unparsed or empty, and samples (raw → parsed). **Add** creates `<column> (parsed)` with `First Last; First Last` values.

The new column behaves like any other column: it sorts and filters, has statistics, and DAX measures, DAX queries and SQL filters can use it. It is recomputed after each refresh or CSV load, removed with *Remove derived column*, and never saved to the model.

## Diagnostics and linting

- The status bar counts the **reader diagnostics** (errors, warnings, infos) found while opening the file: unreadable parts, unsupported properties, remote models, and so on. Click the counter for the list (severity, code, message, origin; clicking a message selects its object) and a **Detection** tab with the format, confidence, signals, models, reports and parts DashCraft found.
- **Broken references** (fields missing from the model, stale `queryRef`s, filters, sorts, interactions, DAX and M references, relationships, overlapping visuals) are checked by `dashcraft lint`; see [CI recipes](#lint-gate) and the [rule list](../crates/pbi-core/src/lint/RULES.md). The linter also checks the model: ambiguous relationship paths, sort-by columns with more than one value per value (on the loaded data), visible measures in hidden tables. With a local model the app runs it on the document as edited, shortly after each edit, undo, redo and refresh: the status bar shows **Problems (N)** (click it) and the diagnostics panel's **Problems** tab lists the findings with their rule, message (click to select the object) and origin.
- **Best practices**: `dashcraft analyze model.pbip` runs Microsoft's Best Practice Analyzer rules on the semantic model (performance, DAX, formatting, naming, maintenance and error prevention), or your own rule files in the same format with `--rules`; see the [CLI reference](CLI.md#analyze) and the [rule notes](../crates/pbi-core/src/lint/RULES.md#best-practice-analyzer).
- A visual whose data cannot be computed shows ⚠ "Can't display this visual"; hover it for the reason. Measures that fail show ⚠ in the Measures panel and the Data pane tooltip.

## AI features (opt-in)

DashCraft can ask a language model to **explain a measure** or **suggest a new measure**. It is **off by default**: until you turn it on, the AI buttons are visible but disabled ("Turn on AI in Options"), and DashCraft makes no network request at all. Details, providers and the threat model: [AI.md](AI.md).

1. **Turn it on**: File → Options and settings → **Options** → **AI** (or Home → AI → **AI options**). Tick **Turn on AI features**, then **Add provider**: OpenAI-compatible (OpenAI, GitHub Models, LM Studio, vLLM), Azure OpenAI (endpoint, deployment, API version) or Ollama (a model on this computer). For providers that need one, **Set key…** stores the API key in the OS keychain (Keychain on macOS, Credential Manager on Windows); the key field is write-only and the key is never shown again or written to the settings file. **Clear key** removes it. The page also sets the default provider and how many **sample rows** a request may include (0, the default, means none) and lists your **consents** with **Revoke**.
2. **Explain a measure**: right-click a measure in the Data pane → **Explain with AI**, or the ✦ button in the formula bar, **Explain with AI** in the Properties pane, Home → AI → **Explain measure**, or Measure tools → **Explain with AI**. A pane opens with progress and **Cancel**, then the summary, the explanation, filter-context notes, dependencies, caveats and what the measure references (computed locally). **Copy as Markdown** copies it.
3. **Suggest a measure**: Home (or Modeling) → AI → **Suggest a measure**. Describe the measure, pick its home table and press **Suggest**: you get the DAX (with **Copy**), the problems DashCraft's own DAX parser finds, an explanation and assumptions. **Evaluate locally** computes its value over the loaded data (no filters; nothing is sent) and **Open in DAX query view** opens it as a `DEFINE MEASURE … EVALUATE` query. Suggestions are **never written to the model**.

**Consent.** The first time a feature would send data to a provider, DashCraft stops and shows **Allow this AI request?**: the provider, its endpoint (labelled *local* when it is this computer, *remote* otherwise), the feature, the kind of data (model metadata — names, types, descriptions, relationships and DAX, never row values — or sample rows if you asked for them) and the exact JSON request, with keys shown as `[redacted]`. Only **Allow and send** records the consent and sends; **Cancel** sends nothing. The consent covers that provider endpoint, feature and kind of data until you revoke it in Options → AI; changing the provider's endpoint drops it.

## Keyboard shortcuts

| Keys | Action |
|---|---|
| Ctrl/⌘+O, Ctrl/⌘+Shift+O | Open a file, open a folder |
| Alt+Q | Search |
| Ctrl+F1 | Collapse or pin the ribbon |
| Ctrl/⌘+Page Up / Page Down | Previous / next page |
| Ctrl/⌘+wheel | Zoom the canvas or the diagram |
| F5, Ctrl/⌘+Enter | Run the DAX query (or the selected lines) |
| Ctrl/⌘+/ | Comment or uncomment DAX lines |
| Esc | Close menus, popups, dialogs; clear the cross-filter |

## Privacy

The app reads the files you open, the blob map and the CSVs you pick. It writes its recent-files list (`recent-files.json`, at most 20 paths) and, once you change an AI option, the AI settings (`ai.json`, never keys) in the OS app configuration folder. It sends no telemetry. It makes no network requests unless you turn on the [AI features](#ai-features-opt-in) and allow a request in the consent dialog; then the request goes only to the provider you configured.

## CLI recipes

The `dashcraft` CLI runs the same readers, engines and renderer headlessly. Build it with `cargo build --release -p dashcraft-cli`. Exit codes: 0 success, 1 fatal error, 2 the input has errors (see [CLI.md](CLI.md#exit-codes)), which makes most commands usable as CI gates as they are.

### Inspect in CI

`inspect --json` has a stable schema (`schemaVersion: 1`; fields are only ever added within a version):

```sh
dashcraft inspect --json report.pbip > inspect.json        # exit 2 on reader errors
jq -e '.counts.errors == 0' inspect.json
jq -e '[.reports[].pages[].visuals[]] | length == 86' inspect.json
jq -r '.reports[] | .name as $r | .pages[] | "\($r) / \(.displayName): \(.visuals | length) visuals"' inspect.json
dashcraft inspect --json --no-expressions report.pbix > outline.json   # no DAX or M: safe to share
```

### Lint gate

```sh
dashcraft lint report.pbip                         # fails (exit 2) on Error findings
dashcraft lint report.pbip --deny warnings         # also fails on warnings, e.g. stale queryRefs
dashcraft lint report.pbip --deny warnings --disable LINT016 --json > lint.json
jq -r '.findings[] | "\(.severity) \(.rule) \(.origin.path) \(.message)"' lint.json
```

`--no-layout` skips the layout rules (visuals outside the page, overlaps). Each finding has a file, a JSON pointer or line, and usually a suggested fix.

The same kind of gate for the model's best practices:

```sh
dashcraft analyze report.pbip                      # fails (exit 2) on error-severity rules
dashcraft analyze report.pbip --fail-on warning --rules team-rules.json --json > bpa.json
jq -r '.findings[] | "\(.severity) \(.ruleId) \(.object)"' bpa.json
```

### Check KPI values

```sh
dashcraft measures report.pbip --blob-map blob-map.json --report "Overview" --json \
  | jq -e '.measures[] | select(.name == "Total Sales") | .formatted == "$1,234,567"'
```

`--report` applies that report's report-level filters (a unique part of the name is enough). Untranslatable filters are listed in `unsupportedFilters`. Exit code 2 means a table or measure failed.

### Render pages and compare with a baseline

Renders are deterministic: the same inputs and DashCraft version give byte-identical PNGs on every OS (bundled fonts only, white background, no timestamps). Pin the clock with `--now` when the model computes "last refresh" values.

```sh
dashcraft render report.pbip --blob-map blob-map.json --report Overview --all-pages \
  --out-dir target/tmp/render --now 2026-01-01T00:00:00Z --force --json > render.json
jq -e '.ok' render.json                                       # false if a visual failed (exit 2 too)
jq -r '.pages[].visuals[] | select(.status != "ok") | "\(.name) \(.visualType) \(.status) \(.error // "")"' render.json
cmp target/tmp/render/01-Overview.png approved/01-Overview.png   # pixel-exact regression check
```

Select slicer values headlessly with `--slicer "Region=West"` (repeatable; `!=` inverts, `=` alone clears). Use `--scale 1` for smaller files.

Renders, like the app's canvas, use the report's theme (also for PBIX, PBIT and PBIR-Legacy reports), its report-level measures (`reportExtensions.json`) and its registered images: image visuals, page backgrounds, wallpapers and button images (PNG, JPEG, GIF and BMP first frame, sanitized SVG, up to 8 MiB and 48 megapixels each). Images from web URLs are never fetched: those visuals show a placeholder.

To compare against **Power BI service exports** (`ExportTo` PNGs) rather than a previous DashCraft render, use the SSIM comparison in `pbi_render::golden` (alignment, per-visual SSIM, heatmaps), as `crates/pbi-render/tests/golden.rs` does:

```sh
cargo test -p pbi-render --test golden -- --nocapture   # scores and heatmaps in target/tmp/golden/
```

Renders and goldens show the report's data: keep them out of version control.

### Exports

```sh
dashcraft export report.pbip --model --format md --out DATA-DICTIONARY.md --force     # model docs, no data
dashcraft export report.pbip --model --format json --no-expressions --out model.json
dashcraft export report.pbip --table Orders --out orders.csv --blob-map blob-map.json
dashcraft export report.pbip --table Orders --out orders.csv --formatted --bom --excel-safe --blob-map blob-map.json
dashcraft export report.pbix --table Sales --format parquet --out sales.parquet         # PBIX: embedded data
```

`--excel-safe` prefixes text cells that start with `=`, `+`, `-`, `@`, TAB or CR with `'`, so a spreadsheet does not run them as formulas. Parquet files carry the model metadata (types, descriptions, format strings).

### Convert for code review

```sh
dashcraft convert report.pbix --to pbip --out report-project     # TMDL + PBIR: diffable text
dashcraft convert project.pbip --to pbit --out template.pbit --report "Sales Report"
dashcraft convert report.pbix --to pbix --out copy.pbix         # same data, report rewritten
```

### Start from a template

DashCraft has 13 report templates on synthetic data ([list](../reference/templates/README.md)). Write one as a PBIP project, then open it in DashCraft or Power BI Desktop:

```sh
dashcraft run template.list -p category=finance --pretty
dashcraft run template.apply -p id=finance-pnl -p outDir=finance --pretty      # an empty or new folder
dashcraft render finance/Finance.pbip --all-pages --out-dir finance-pages --force
```

### Example GitHub Actions job

```yaml
- name: Check the Power BI project
  run: |
    dashcraft inspect --json reports/Sales.pbip > inspect.json
    dashcraft lint reports/Sales.pbip --deny warnings
    dashcraft render reports/Sales.pbip --all-pages --out-dir out/render --source m \
      --blob-map ci/blob-map.json --now 2026-01-01T00:00:00Z --json > render.json
```

Run it against fixtures you are allowed to store in that repository: inspect output, renders and exports contain the model and its data.
