# DashCraft vs. Power BI Desktop: UI reference

The app shell (`app/src`) mirrors Power BI Desktop's layout, ribbon and panes so the viewer can
grow into an editor without moving things around. This file records **where each element lives
in Desktop** (from the Microsoft Learn pages below, current as of 2026) and **what DashCraft does
with it**. Status: ✅ implemented (read-only where Desktop edits), ⛔ shown disabled
("Not available in DashCraft (yet)"), ✚ DashCraft-only extra.

Assets: icons are [Fluent UI System Icons](https://github.com/microsoft/fluentui-system-icons)
(MIT, `src/assets/icons/LICENSE`), the font stack is `"Segoe UI", Selawik, system-ui,
sans-serif` with Selawik bundled (SIL OFL 1.1, `src/assets/fonts/`). No Power BI icons, images,
logos or CSS are used; the app is named "DashCraft" everywhere.

## Sources (Microsoft Learn)

1. [Use the ribbon in Power BI Desktop](https://learn.microsoft.com/power-bi/create-reports/desktop-ribbon) — search bar, collapsible ribbon, keytips, contextual Measure / Column tools tabs, Ctrl+F6.
2. [Use the Design ribbon](https://learn.microsoft.com/power-bi/create-reports/power-bi-design-ribbon) and [Report themes](https://learn.microsoft.com/power-bi/create-reports/desktop-report-themes) — Themes gallery, Customize / Download / Import theme, Customize page (Page size, Page background, Wallpaper), Help.
3. [Optimize ribbon](https://learn.microsoft.com/power-bi/create-reports/desktop-optimize-ribbon) and [Performance analyzer](https://learn.microsoft.com/power-bi/create-reports/desktop-performance-analyzer) — Queries (Pause / Refresh visuals), Report (Optimization presets), Review (Performance analyzer), Apply (Apply all slicers button).
4. [Page view and page size](https://learn.microsoft.com/power-bi/create-reports/power-bi-report-display-settings) — View tab: Fit to page (default), Fit to width, Actual size; gridlines, snap to grid.
5. [Filters pane](https://learn.microsoft.com/power-bi/create-reports/power-bi-report-filter) — filter cards per visual / page / all pages, search, hide and lock, View → Filters toggles the pane.
6. [Bookmarks](https://learn.microsoft.com/power-bi/create-reports/desktop-bookmarks) — View tab: Bookmarks and Selection panes.
7. [Report view](https://learn.microsoft.com/power-bi/create-reports/desktop-report-view) — canvas, page tabs with New page "+", Visualizations pane (Build visual), Data pane.
8. [Table view](https://learn.microsoft.com/power-bi/transform-model/desktop-data-view) — grid, formula bar, Data pane, Table tools / Column tools, status bar "Table: … Column: … distinct values".
9. [Model view](https://learn.microsoft.com/power-bi/transform-model/desktop-relationship-view) — diagram of table cards and relationships, layout tabs, Properties and Data panes.
10. [DAX query view](https://learn.microsoft.com/power-bi/transform-model/dax-query-view) — Home: Clipboard, Editing (Format, Comment, Uncomment, Find, Replace, Command palette); command bar Run ↔ Cancel; Results grid with a Result dropdown and Copy (tab-delimited); query tabs with status; quick queries from the Data pane.
11. [TMDL view](https://learn.microsoft.com/power-bi/transform-model/desktop-tmdl-view) — fifth view in the left rail; script editor with Apply.

## Layout

| Element | Desktop location | DashCraft |
|---|---|---|
| Save / Undo / Redo | Quick Access Toolbar, title bar left | ✅ Save (Ctrl+S; a PBIX, PBIT or BIM is saved as a new PBIP project), Undo and Redo of the document's edits, their tooltips naming the step (Ctrl+Z / Ctrl+Y) |
| File name | title bar centre, `<file> - Power BI Desktop` | ✅ `<file> - DashCraft` (also the native window title), `*` in front while there are unsaved edits |
| Search (Alt+Q) | title bar centre [1] | ✅ ribbon commands of the current view, the views, Open, and model fields |
| Account / Share | title bar right | omitted |
| Ribbon tabs, Report view | File, Home, Insert, Modeling, Design, View, Optimize, Help, External tools [1][2][3] | ✅ all but External tools |
| Ribbon tabs, Table / Model view | File, Home, Help (+ Table tools, Column tools) [8][9] | ✅ Table tools always in Table view, Column tools with a grid column selected |
| Ribbon tabs, DAX query / TMDL view | File, Home (Clipboard, Editing), Help [10][11] | ✅ |
| Contextual tabs | Measure / Column / Table tools on selection [1] | ✅ read-only fields (Name, Data type, Format, Summarization, Data category); Measure tools → **Home table** (a list that moves the measure, one undo step; read-only for a remote model) and **New measure**; Column tools and Table tools → **New column**, Table tools → **New measure** and **New table** (see Formula bar); Table tools → Calendars → **Mark as date table** (dropdown: Mark as date table, checked for the date table, and Date table settings): a dialog with the *Mark as date table* toggle and *Choose a date column* (the table's date/time columns) that validates the column over the loaded data before OK (*Validated successfully*, or the problem: not a date column, blanks, repeated dates, missing days, mixed times, no data loaded), then marks, changes or unmarks the date table as one undo step; disabled with the reason for a calculation group, a remote table, a table without a date column or a read-only model |
| Ribbon collapse | chevron at the ribbon's bottom right, Ctrl+F1, double-click a tab [1] | ✅ collapsed, a tab click shows the ribbon floating |
| File (backstage) | Home, New, Open, Save, Save as, Get data, Import, Export, Publish, Options and settings, Get help | ✅ Home, Open (browse, folder, **Recent** persisted in the app config folder), Export (PBIP, PBIT), ✚ **Compare** (the document, unsaved edits included, object by object with its files on disk, another Power BI file or a PBIP / TMDL folder), Options and settings → **Options** (a Desktop-style Options dialog: pages on the left under Global / Current file, **Auto recovery** (Global: on or off, the recovery folder shown; DashCraft journals each edit, so there is no interval) and ✚ **AI** implemented, the rest ⛔) and Data source settings (**Blob map…**), Get help → About, **Save** and **Save as** (a new PBIP project folder; Ctrl+Shift+S); ⛔ New, Get data, Import, Export to PDF, Publish; ✚ Close (closes the document). Closing the document or the window, or opening another file, with unsaved edits asks *Save*, *Don't save* or *Cancel*. After DashCraft stops without saving, the next start shows **Document recovery** (per file: Restore, Open saved (the file as saved; the edits are offered again next start), Discard; Decide later). When another program changes the open project's files, a ✚ notification bar (Desktop shows none for PBIP) offers **Reload**, **Keep mine** and **Compare** (the objects that differ from the files on disk) |
| View rail | left: Report, Table, Model, DAX query, TMDL [11] | ✅ same order |
| Formula bar | under the ribbon when a measure, calculated column or calculated table is selected | ✅ edits `Name = expression` (Enter or ✓ commits, Shift+Enter new line, Esc or ✕ cancels; a rename and the new DAX are one undo step; errors under the editor), expandable; IntelliSense (M7.5a): token colours, squiggles, suggestion list (typing or Ctrl+Space; ↑ ↓, Enter or Tab, Esc), parameter info (`(` `,` or Ctrl+Shift+Space), descriptions (pointer or Ctrl+K Ctrl+I), Shift+Alt+F format; Desktop's formula editor keys (M7.5b; see Keyboard); read-only for a remote model; ✚ ✦ **Explain with AI** for measures (opt-in AI); **New column** (Modeling, Table tools and Column tools → Calculations, the Data pane's table, column and measure menus) opens it on `Column = ` (`Column 2`, … when taken) for the table, Enter creates the calculated column (one undo step) and selects it, Esc or selecting something else drops it; disabled with the reason for a calculation group, a remote table or a read-only model; **New measure** (Home, Modeling and Table tools → Calculations, the Data pane's table, column and measure menus) opens it on `Measure = ` (`Measure 2`, …: measure names are unique across the model) for the selected table, else the home table of the selected column or measure, else the first table that can hold measures, and **New table** (Modeling and Table tools → Calculations) on `Table = ` (`Table 2`, … past tables and queries); Enter creates the measure or calculated table the same way, errors stay under the editor |
| Notification bar | yellow bar under the ribbon | ✅ remote model, missing model, cached data (+ **Refresh from source**) |
| Right panes, Report view | Filters, Visualizations, Data; Selection / Bookmarks open to their left [5][6][7] | ✅ same order; each collapses to a vertical strip with « and its title |
| Page tabs | under the canvas: layout switch, ‹ ›, page tabs, "+" [7] | ✅ desktop / mobile switch (mobile ⛔), previous / next page (Ctrl+Page Up / Down), tabs (hidden pages greyed with the hidden icon); with a local PBIP model: "+" adds a page, double-click or F2 renames the tab (Enter commits, Esc cancels), ✕ on the active tab deletes it (not the last page; each an undoable edit), otherwise "+" ⛔; ✚ report picker when a PBIP holds several reports |
| Status bar | "Page X of Y" left; zoom slider, percentage, Fit to page right | ✅ plus ✚ status message, data state (cached / loaded / refreshing / errors → refresh panel), diagnostics counters |

## Home tab (Report view, Desktop order)

| Group | Buttons | DashCraft |
|---|---|---|
| Clipboard | Paste, Cut, Copy, Format painter | ⛔ |
| Data | Get data, Excel workbook, OneLake catalog, SQL Server, Dataverse, Recent sources | ⛔ |
| Data | Enter data: the Create Table dialog (grid, types, paste) → `model.enterData`; Data pane → Edit data → `model.enterData.update` | ✅ |
| Queries | **Transform data** (split button), **Refresh** | ✅ Transform data opens a read-only *Power Query Editor* (M queries, parameters, DAX expressions — the old Queries tab); an M query shows the step's formula (fx), the **Applied Steps** rail (one button per `let` step, the current one marked) and the step's **data preview** (first 100 rows, column types, ⚠ Error cells with the reason in the tooltip and for screen readers; a focusable, labelled grid region) evaluated offline through `m.preview`, and **M Script** switches to the code; step authoring, the step gear and the column-quality bars are not there yet; its arrow menu has **Data source settings → Blob map…** (plus "Stop using the blob map"), **Edit parameters** (read-only) and ✚ **Load CSV manually…** per table; ✅ Refresh (all tables, offline; progress and Cancel in the refresh panel) |
| Insert | New visual, Text box, More visuals | ⛔ |
| Calculations | New measure, Quick measure | ✅ **New measure** (see Formula bar); ⛔ Quick measure |
| ✚ AI (DashCraft) | — | ✚ **Suggest a measure**, **Explain measure**, **AI options**: DashCraft's opt-in AI features ([docs/AI.md](../../docs/AI.md)), right after Calculations; visible but disabled ("Turn on AI in Options") until AI is turned on with a provider. Also in the Report view's Modeling tab and Measure tools (**Explain with AI**), and in the Table and Model views' Home tab |
| Sensitivity | Sensitivity | ⛔ |
| Share | Publish | ⛔ |
| Copilot | Copilot | replaced by the neutral ✚ AI group above (Fluent "Sparkle" icon); DashCraft does not use the Microsoft Copilot name or logo |

Table view Home: Clipboard, Data, Queries, Calculations, Sensitivity, Share. Model view Home:
Clipboard, Data, Queries, Relationships (**Manage relationships** ✅ list with New relationship, Edit, Delete and Autodetect),
Calculations, Security (**View as** ✅, Manage roles ⛔), Sensitivity, Share.

## Other Report view tabs

| Tab | Groups (Desktop) | DashCraft |
|---|---|---|
| Insert | Pages, Visuals, AI visuals, Power Platform, Elements, Sparklines | ⛔ |
| Modeling | Relationships, Calculations, Parameters, Page refresh, Security, Q&A | ✅ Manage relationships: the list (from, to, cardinality, cross-filter, active) with **New relationship**, **Edit**, **Delete** and **Autodetect** ("Found N new relationships", one undo step); the editor picks the tables and columns (new relationships only, as in Desktop) and preselects the cardinality and cross-filter direction the data suggests, then cardinality, cross-filter direction, *Make this relationship active* and *Apply security filter in both directions* (enabled with Both only); it checks the change as it is edited and lists its errors (blocking, e.g. "The cardinality you selected isn't valid for this relationship") and warnings (OK then shows **Apply anyway**); each change is one undo step; ✅ Security → **View as** (the *View as roles* dialog: role checkboxes and Other user, OK / Cancel; then a yellow "Now viewing as" bar with **Stop viewing**; disabled without roles); ✅ Calculations → **New measure**, **New column** and **New table** (see Formula bar); ✚ AI (Suggest a measure, Explain measure, AI options) after Calculations; ⛔ the rest (Manage roles and Quick measure included) |
| Design [2] | Themes (gallery, Theme gallery, Customize / Download / Import theme), Customize page, Help | ✅ the gallery shows the report's current theme (name, data colors, background) read-only; ⛔ the rest. Older Desktop builds had the Themes gallery on the View tab; current builds moved it to Design |
| View [4][5][6] | Scale to fit (Page view ▾: Fit to page, Fit to width, Actual size), Mobile, Page options (Gridlines, Snap to grid, Lock objects), Show panes (Filters, Bookmarks, Selection, Performance analyzer, Sync slicers) | ✅ Page view (drives the canvas zoom), Filters, Bookmarks and Selection toggles; ⛔ Mobile layout, Page options, Performance analyzer, Sync slicers; ✚ group "DashCraft": **Properties** pane, **Reset to default** (the report's saved slicer selections, no cross-filter; the Power BI service has it in its action bar) and **Outline** (the page as a table of visuals) |
| Optimize [3] | Queries, Report, Review, Apply | ⛔ |
| Help | Help (Guided learning, Documentation, Training videos, Support, About), Community | ✅ About (version, licenses); ⛔ links (no network) |

## Panes

| Pane | Desktop | DashCraft |
|---|---|---|
| Filters [5] | search; "Filters on this visual" (with a visual selected), "on this page", "on all pages"; cards with hide / lock icons; "Add data fields here" | ✅ read-only cards as in reading view (`is X or Y` / `is not …`; expand for type, field and DAX-like condition): cards hidden in view mode left out (✚ "Show n hidden filter cards"), locked cards with a lock, search; ✚ the canvas's slicer selections and cross-filter as "Slicer: …" / "Selection: …" cards with a clear button; drop zones disabled |
| Visualizations [7] | Build visual (gallery + field wells), Format visual (Visual / General cards), Analytics | ✅ gallery with the selected visual's type highlighted, field wells (role → fields; click selects the field); with a local PBIP model the gallery (arrow keys, Home / End) changes the selected visual's type (fields a well of the new type cannot take are dropped) or, in **New visual** mode or with nothing selected, adds a visual; each well binds the field selected in the Data pane with a "+" button (instead of drag and drop) and its fields get ↑ ↓ (reorder) and ✕ (remove) buttons; **Delete** removes the visual; every change is one undoable edit; Format: `visual.objects` (Visual) and `visualContainerObjects` + position / size / layer (General) as read-only cards (`visual_format`), Format page without a selection; ⛔ Analytics, drag and drop into wells, Get more visuals |
| Data [7][8] | search, tables → measures / columns / hierarchies, field icons (Σ, calculator, calculated column, date, geography, hierarchy), hidden fields greyed, checkboxes for the selected visual, context menu | ✅ all; "View hidden" in the ⋯ menu (the Model view starts with hidden objects shown); ✚ table data chips; context menu: Properties, ✅ **New measure** and **New column** (tables, columns and measures; see Formula bar), ✅ **Mark as date table** and **Date table settings** (tables; see Contextual tabs), Refresh data, Load CSV manually…, View data, ✚ **Explain with AI** (measures; opt-in AI), **Quick queries** (Show top 100 rows, Evaluate, Define and evaluate, Show data preview); ✅ display folders as folders, `A\B` nested (`;` lists a field in several); ✅ hierarchies expand to their levels; ✅ columns: **Create hierarchy** (`<Column> Hierarchy`, unique) and **Add to hierarchy** (a header with the table's hierarchies: Desktop shows a submenu); hierarchies: **Rename** (in place), **Delete from model** (confirmed); levels: **Rename**, **Remove from hierarchy** (the last level deletes the hierarchy), **Move up** / **Move down**; ✅ Ctrl+click and Shift+click select several columns, measures and hierarchies of any tables; ✗ dragging a column onto a hierarchy or levels to reorder |
| ✚ Explain with AI | — | ✚ opened from a measure (Data pane menu, formula bar, Properties, ribbon): the measure's DAX, progress and Cancel, then the AI's summary, explanation (Markdown, rendered safely), filter context, dependencies, caveats and the locally computed references; left of the other right panes, collapsible, closable |
| Selection [6] | layer order / tab order, visibility | ✅ read-only, click selects |
| Properties [9] | Model view, the selected object | ✅ the existing Properties pane (properties, DAX / M / JSON, annotations, unmodelled properties, source file); edits the **Description** of tables, columns and measures and the **Display folder** and **Format string** of columns and measures (Enter, Ctrl+Enter in Description, or leaving the field commits; Esc cancels); for columns also **Sort by column** (the table's other columns or none), **Summarize by**, **Data category** (lists apply on change) and **Key column** (a checkbox); for measures **Home table** (the model's tables but calculation groups; the measure moves, report fields follow), with a refusal (sort column not one value per row, a circular chain, a second key) shown under the field; for hierarchies **Name**, **Description**, **Display folder**, **Hidden** and the **Levels** (rename, move up / down, remove, **Add level** from the table's other columns), each change one undo step; for several fields selected in the Data pane, their shared **Description**, **Display folder**, **Format string** (not with hierarchies) and **Hidden**, blank when they differ, each change applied to all as one undo step; ✚ also in the other views (View → Properties, or Properties in the Data pane menu) |
| Bookmarks | View → Show panes | 🟡 `BookmarksPane`: bookmarks and groups in pane order, a click applies one (page, slicer selections, cross-filter; the status bar names what is not applied), **View** starts the slideshow (bar above the page tabs: Previous, n of N, Next, Exit / Esc); ⛔ Add, Update, Rename, Delete, Group (authoring, M20.3) |
| Performance analyzer, Sync slicers | View → Show panes | ⛔ |

## Views

| View | Desktop | DashCraft |
|---|---|---|
| Report [7] | canvas on a gray surround, page tabs, zoom | ✅ `ReportCanvas`: the page rendered by pbi-render (SVG), interactive as in reading view — slicer selection (Ctrl+click multi-select, Select all, dropdown popups, search, Clear selections), cross-filtering per `visualInteractions`, table / matrix / list scrolling, matrix expand / collapse, data point tooltips, ⚠ error tooltips with the DAX, Back / page navigation / bookmark buttons (Web URL shown, never opened; drillthrough, Q&A not available), Esc; Page view / zoom slider / Ctrl+wheel, selection outline; with a local PBIP model the selected visual moves by dragging its edges and resizes by its eight handles, and from the keyboard arrows move it, Alt+arrows resize it (Shift: 10 px steps) and Delete removes it (each one undoable edit); ✚ View → **Reset to default**; ✚ Measures panel docked under the canvas (collapsed by default): every measure as on the canvas (filters + slicers + cross-filter) or under no / report / report + page filters; the values also show in the Data pane's measure tooltips |
| Table [8] | grid with column header menus, formula bar, Data pane, status bar | ✅ virtualized grid (sort, column menu, resize), column statistics, status bar `Table: … (n rows) Column: … (n distinct values)`; ✚ SQL filter bar, **Parse people field…** (column menu, Column tools, statistics panel), Rows / Schema (Table tools) |
| Model [9] | cards with fields, relationship lines with cardinality and cross-filter arrows, layout tabs, zoom / fit | ✅ positions from `diagramLayout.json`, else a layered auto-layout; cardinality marks, single / both arrows, inactive dashed; drag to pan, Ctrl+wheel and status bar zoom, Fit to screen, card collapse, layout tabs ("+" ⛔) |
| DAX query [10] | editor, Run ↔ Cancel, results (Result dropdown, Copy), query tabs with status, quick queries | ✅ editor (line numbers, Ctrl+/ comment, F5 / Ctrl+Enter, runs the selected lines if any), Run ↔ Cancel, results (≤ 1000 rows per EVALUATE, "Result n of m", Copy as TSV), query tabs with success / error / cancelled marks kept across view switches, quick queries; queries never change the model |
| TMDL [11] | script editor, Apply | ✅ read-only: the project's `.tmdl` files verbatim, or TMDL generated from TMSL / PBIX models; script list with filter; selecting a table opens its script; ⛔ Apply |

## Keyboard

Ctrl/⌘+O open, Ctrl/⌘+Shift+O open folder, Ctrl/⌘+S save, Ctrl/⌘+Shift+S save as, Ctrl/⌘+Z
undo, Ctrl/⌘+Y or Ctrl/⌘+Shift+Z redo (in a text field these undo and redo its typing), Ctrl+F1
collapse / pin the ribbon, Alt+Q (⌥Q on macOS) search,
Ctrl/⌘+Page Up / Page Down previous / next page, Ctrl/⌘+wheel zoom (canvas, diagram), F5 or
Ctrl/⌘+Enter run a DAX query, Ctrl/⌘+/ comment lines, Esc closes menus, File and dialogs.

In the formula bar (M7.5, as Desktop's formula editor): Enter commits, Esc cancels, Shift+Enter
new line (keeps the indentation), Ctrl+Shift+Enter line above; Ctrl+Space suggestions,
Ctrl+Shift+Space parameter info, Ctrl+K Ctrl+I describe (the description is also announced),
Shift+Alt+F format; Tab and Shift+Tab,
Ctrl+] and Ctrl+[ indent and outdent, Ctrl+M makes Tab move focus (and back); Alt+↑ ↓ move
lines, Shift+Alt+↑ ↓ copy lines, Ctrl+Shift+K delete lines, Ctrl+L select line, Ctrl+X and
Ctrl+C without a selection cut and copy the line, Ctrl+Shift+\\ matching bracket, Shift+Alt+→ ←
expand and shrink the selection, Ctrl+↑ ↓ and Alt+PgUp PgDn scroll. Not supported: extra
cursors, column selection, Ctrl+G, Ctrl+U ([details](../../docs/accessibility/m7-formula-bar.md#desktops-formula-editor-keys)).
