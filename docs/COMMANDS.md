<!-- Generated from the command registry (crates/pbi-ops). Do not edit by hand:
     cargo run -q -p dashcraft-cli --bin dashcraft -- commands --markdown > docs/COMMANDS.md
     (the pbi-ops test `commands_md_is_up_to_date` fails when this file is stale). -->

# Command catalog

Every DashCraft capability is a **command**: a stable dotted id, typed parameters and a typed result, both described by JSON Schema (draft 2020-12). The CLI (`dashcraft run`, `dashcraft serve`, `dashcraft mcp`), the desktop app and AI agents (MCP) all run the same commands through one registry (`pbi-ops`, [ADR-0007](adr/0007-command-registry.md)).

## Running commands

```sh
dashcraft commands                                   # the catalog (--json, --schemas, --markdown)
dashcraft run doc.detect -p path=model.pbip          # -p key=value (values parsed as JSON when they are JSON)
dashcraft run report.pages --doc model.pbip          # --doc opens the file first and passes its docId
dashcraft run measures.values --doc model.pbip --blob-map blob-map.json -p report=Stores --pretty
dashcraft run dax.query --doc model.pbip --params '{"query": "EVALUATE ROW(\"n\", [Total Sales])"}'
dashcraft run --batch steps.json                     # ordered steps sharing one workspace
dashcraft serve --stdio                              # JSON-lines RPC (below)
dashcraft mcp                                        # MCP server for AI agents (MCP.md)
```

- Parameters are camelCase JSON objects; unknown fields are rejected (`invalidParams`).
- Documents are opened with `doc.open`, which returns a `docId` (`d1`, `d2`, …) for the other commands. Data commands (`data.page`, `dax.query`, `dax.evaluateMeasure`, `measures.values`, `render.*`, `canvas.*`, `export.table`) load the data on first use unless the document was opened with `"autoRefresh": false`; `data.refresh` reloads it.
- `dashcraft run` prints the result as JSON. Exit codes: 0 success; 1 fatal or usage error; 2 the input was read but data or expressions have errors (`query` errors, or a result with `"ok": false` — failed tables, ⚠ measures, failed visuals, lint findings).

### Batches

`dashcraft run --batch FILE` (or `-` for stdin) and `commands.batch` run ordered steps on one workspace:

```json
[
  { "id": "doc.open", "params": { "path": "model.pbip", "blobMap": "blob-map.json" }, "as": "d" },
  { "id": "measures.values", "params": { "docId": "${d.docId}", "report": "Stores" } },
  { "id": "render.page", "params": { "docId": "${d.docId}", "format": "png", "outputPath": "page.png", "overwrite": true } }
]
```

A string that is exactly `${name.path}` is replaced by the referenced value of the step named `name` (any JSON type); inside a longer string the value's text is spliced in; `$${` is a literal `${`. Paths are dotted, array items by index (`${p.pages.0.name}`). Batches stop at the first error unless `"stopOnError": false` (`--stop-on-error false`); they are not atomic. The output is an array of `{ index, id, as?, ok, result?, error? }`.

### JSON-lines RPC (`dashcraft serve`)

One JSON-RPC 2.0 message per line on stdin/stdout (logs go to stderr):

```text
→ {"jsonrpc":"2.0","id":1,"method":"doc.open","params":{"path":"model.pbip"}}
← {"jsonrpc":"2.0","id":1,"result":{"docId":"d1", …}}
→ {"jsonrpc":"2.0","id":2,"method":"data.refresh","params":{"docId":"d1"}}
← {"jsonrpc":"2.0","method":"progress","params":{"id":2,"command":"data.refresh","message":"Orders: 3900 rows in 82 ms","fraction":0.25}}
→ {"jsonrpc":"2.0","method":"$/cancel","params":{"id":2}}
← {"jsonrpc":"2.0","id":2,"error":{"code":-32800,"message":"the operation was cancelled","data":{"code":"cancelled"}}}
```

- Methods are command ids; `params` is an object (absent = `{}`).
- Requests run concurrently (bounded); commands that mutate a document run one at a time per `docId`, in arrival order. Responses may arrive out of order: match them by `id`.
- Notifications (no `id`) run without a response. `$/cancel {"id": …}` cancels a running or queued request. Long-running requests send `progress` notifications (best effort).
- Every committed edit sends `{"method":"doc/changed","params":{"docId","command","revision","dirty","changes":[{"objectId","kind":"added|changed|renamed|removed","oldName"?,"newName"?}],"path"?}}` before its response: one per command, also per `commands.batch` step and for notifications. A save that clears the dirty flag sends one with no changes (`doc.saveAs` adds the new `path`); no-op and failed edits send none.
- Every 1.5 seconds the open PBIP projects are scanned for files another program changed (sizes and timestamps, what `doc.externalChanges` returns); when a document's set changes, `{"method":"doc/externalChanged","params":{"docId","changes":[{"path","change":"added|modified|removed"}]}}` is sent, with `changes: []` again after a save or `doc.reload`. A scan takes its turn among the document's mutating requests, so the server's own saves are never reported.
- Errors: `{ "code": <JSON-RPC integer>, "message", "data": { "code": "<string code>", "details"? } }`. Malformed lines get `-32700` (parse error) or `-32600` (invalid request).
- `--read-root DIR` / `--write-root DIR` restrict the files commands may read and write (agents); without them paths are unrestricted.

### Error codes

| Code | JSON-RPC | Exit | Meaning |
|---|---|---|---|
| `invalidParams` | -32602 | 1 | Parameters do not match the schema, or a value is out of range |
| `unknownCommand` | -32601 | 1 | No command with that id |
| `notFound` | -32001 | 1 | A file, table, column, measure, report, page or visual does not exist |
| `noDocument` | -32002 | 1 | The `docId` is not open, or the document has no model / report |
| `unsupported` | -32003 | 1 | Unsupported or refused input, or an operation DashCraft does not implement |
| `pathDenied` | -32004 | 1 | The path policy refused a path (outside the roots, symlink or `..` escape) |
| `io` | -32005 | 1 | A file could not be read or written (or already exists) |
| `query` | -32006 | 2 | A DAX, SQL, M or CSV evaluation failed |
| `cancelled` | -32800 | 1 | The command was cancelled |
| `busy` | -32007 | 1 | Too many requests in flight or documents open |
| `internal` | -32603 | 1 | A bug (a panic or an unexpected failure) |
| `conflict` | -32008 | 1 | Files changed on disk since the open or last save; nothing was written (`data.conflicts`) |

### Agents (MCP)

Commands marked **agent-safe** are offered to AI agents by `dashcraft mcp`, a thin adapter over this registry: `tools/list` = the agent-safe commands (`id` → tool name, `summary` → description, `paramsSchema` → `inputSchema`, `outputSchema` → `outputSchema`), `tools/call` = `Registry::execute` with an `Agent` caller and a restricted path policy; progress and cancellation map to MCP `notifications/progress` and `notifications/cancelled`. Setup, client configuration, roots and tool filters: [MCP.md](MCP.md).

## Catalog

Flags: **M** mutates an open document (ordered per document) · **L** long-running (progress, cancellable) · **A** agent-safe · **W** writes files (path policy).

| Command | Summary | Flags |
|---|---|---|
| [`commands.list`](#commandslist) | Lists every command with its metadata (and JSON Schemas with `schemas`). | A |
| [`commands.describe`](#commandsdescribe) | One command's metadata, examples and parameter/result JSON Schemas. | A |
| [`commands.batch`](#commandsbatch) | Runs ordered steps on the shared workspace; strings like "${d.docId}" reference earlier results named with "as". | A |
| [`doc.detect`](#docdetect) | Content-based format detection of a file or folder (signals, models, reports) without reading it fully. | A |
| [`doc.open`](#docopen) | Opens a Power BI file or folder into the workspace (no data loaded yet) and returns its docId and summary. | A |
| [`doc.close`](#docclose) | Closes an open document and frees its data; unsaved edits require explicit discardChanges. | M A |
| [`doc.list`](#doclist) | The open documents of the workspace with their summaries. | A |
| [`doc.status`](#docstatus) | Revision, unsaved edits, undo/redo, whether doc.save can save in place, and the project files changed on disk by other programs since the open or last save. | A |
| [`doc.externalChanges`](#docexternalchanges) | The project files added, changed or removed on disk by other programs (Git, editors, Power BI Desktop) since the open or last save. | A |
| [`doc.reload`](#docreload) | Rereads an open document from its files (e.g. after external changes), keeping its docId; drops its undo history, loaded data and canvas state. Unsaved edits require explicit discardChanges. | M |
| [`doc.diff`](#docdiff) | Semantic diff of a document against its files on disk, another open document or a path: the objects added, removed and changed, with the differing properties. | A |
| [`merge.file`](#mergefile) | Three-way merge of one PBIP file (.tmdl, model.bim, PBIR JSON) by object, as a git merge driver; lists the conflicts. | A W |
| [`doc.recovery.list`](#docrecoverylist) | The recovery journals of unsaved edits left by documents that were not saved or closed (e.g. after a crash). |  |
| [`doc.recovery.restore`](#docrecoveryrestore) | Reopens the document of a recovery journal and replays its unsaved edits; the result is unsaved until doc.save. |  |
| [`doc.recovery.discard`](#docrecoverydiscard) | Deletes a recovery journal and the unsaved edits it holds. | W |
| [`template.list`](#templatelist) | Lists the built-in report templates (ready-made PBIP projects on synthetic data) with their category, description and pages. | A |
| [`template.apply`](#templateapply) | Writes a built-in report template as a PBIP project (TMDL model with synthetic data, PBIR report, theme) into a folder, and optionally opens it. | A W |
| [`doc.inspect`](#docinspect) | The full model, reports and reader diagnostics: the `dashcraft inspect --json` schema (schemaVersion 1). | A |
| [`model.tables`](#modeltables) | Every model table with its columns, measure names, partitions, hierarchies and loaded row count. | A |
| [`model.measures`](#modelmeasures) | Every measure with its table, DAX, format string, description and display folder. | A |
| [`model.relationships`](#modelrelationships) | Every relationship: id, from/to columns, cardinalities, cross-filter direction, active flag. | A |
| [`model.diagram`](#modeldiagram) | Lists the Model view layouts of the semantic model (diagramLayout.json): each layout's table cards with their position, size and collapsed state, the default and the selected layout. | A |
| [`model.explorer`](#modelexplorer) | The model's objects in the Model explorer's sections: calculation groups, cultures, expressions, functions, measures, perspectives, relationships, roles, tables. | A |
| [`report.list`](#reportlist) | The document's reports: name, dataset reference, theme, page and visual counts, report filters. | A |
| [`report.pages`](#reportpages) | The pages of a report: names, size, visibility, visual and filter counts. | A |
| [`report.bookmarks`](#reportbookmarks) | The bookmarks of a report in pane order: group, page shown, Data/Display/Current page options and target visuals. | A |
| [`report.visuals`](#reportvisuals) | The visuals of a page: type, title, position, bound fields and visual filters. | A |
| [`report.filters`](#reportfilters) | A report's filters (plus a page's) translated to column filters, with the ones that cannot be applied (Top N, relative date…). | A |
| [`security.roles`](#securityroles) | The model's row-level security roles (permission, DAX table filters, members, dynamic or not) and the current "View as" state. | A |
| [`model.perspectives`](#modelperspectives) | The model's perspectives with their tables, columns, measures and hierarchies (a perspective lists objects; it is not security). | A |
| [`model.cultures`](#modelcultures) | The model's cultures with their translated captions, descriptions and display folders, and the objects that can be translated. | A |
| [`model.synonyms`](#modelsynonyms) | The Q&A synonyms of tables, columns and measures per culture: the entities of each culture's linguistic schema with their terms and states. | A |
| [`model.setMeasureExpression`](#modelsetmeasureexpression) | Replaces a measure's DAX expression as one undoable document edit. | M A |
| [`model.object.rename`](#modelobjectrename) | Renames a table, column, measure or M query/parameter as one undoable edit; DAX, M and report references follow and loaded data is kept. dryRun previews it. | M A |
| [`model.object.setDescription`](#modelobjectsetdescription) | Sets or clears the description of a table, column, measure or other model object as one undoable edit. | M A |
| [`model.measure.create`](#modelmeasurecreate) | Adds a DAX measure to a table as one undoable edit and returns its id. | M A |
| [`model.measure.update`](#modelmeasureupdate) | Changes a measure's expression, format (a format string, Desktop's format presets and currencies, or a dynamic format string), display folder, description or visibility as one undoable edit. | M A |
| [`model.measure.delete`](#modelmeasuredelete) | Deletes a measure as one undoable edit and lists what referred to it (DAX, report fields); dryRun only lists them. | M A |
| [`model.measure.move`](#modelmeasuremove) | Moves a measure to another home table as one undoable edit; DAX and report fields naming it with its old table follow, and its own DAX keeps its value. dryRun previews it. | M A |
| [`model.measure.kpi.get`](#modelmeasurekpiget) | A measure's KPI: target, status (expression, thresholds, graphic) and trend. | A |
| [`model.measure.kpi.set`](#modelmeasurekpiset) | Sets (replaces) or removes a measure's KPI as one undoable edit: a target (a measure, a value or DAX), a status from thresholds of the value-to-target ratio or from DAX with its graphic, and a trend. | M A |
| [`model.format.catalog`](#modelformatcatalog) | Lists the presets, currencies and date/time formats of Desktop's Format controls for measures and columns. | A |
| [`model.format.describe`](#modelformatdescribe) | Reads a format string into Desktop's Format controls (preset, currency, thousands separator, decimal places), or builds the format string and PBI_FormatHint of such controls. | A |
| [`model.relationship.create`](#modelrelationshipcreate) | Adds a relationship as one undoable edit; refuses a second active filter path and one-side keys with duplicates or blanks in the loaded data. Filters follow it at once. | M A |
| [`model.relationship.update`](#modelrelationshipupdate) | Changes a relationship's cardinality, cross-filter direction, security filtering or active state as one undoable edit; filters follow it at once. | M A |
| [`model.relationship.delete`](#modelrelationshipdelete) | Deletes a relationship as one undoable edit and lists the DAX that names it and the visuals that lose their only filter path; dryRun only lists them. | M A |
| [`model.relationship.validate`](#modelrelationshipvalidate) | Checks a relationship create, update or delete without applying it (model rules, ambiguous paths, duplicate or blank one-side keys); suggests a cardinality from the data. | A |
| [`model.relationship.detect`](#modelrelationshipdetect) | Finds relationships as Desktop's Autodetect: same-named columns, one side unique and non-blank in the loaded data, no ambiguous path; apply creates them as one undo step. | M A |
| [`model.column.create`](#modelcolumncreate) | Adds a DAX calculated column to a table as one undoable edit, computes it over the loaded data and infers its data type unless dataType is given. | M A |
| [`model.column.update`](#modelcolumnupdate) | Changes a column's expression, type (converting loaded data), format, folder, description, visibility, sort-by column, summarization, category or key flag; dependants are recomputed. | M A |
| [`model.column.delete`](#modelcolumndelete) | Deletes a calculated column as one undoable edit and lists what referred to it; refuses data columns, and ones relationships, levels or sort orders use unless cascade deletes those too. | M A |
| [`model.table.create`](#modeltablecreate) | Adds a DAX calculated table as one undoable edit: its columns and their data types come from the expression's result over the loaded data (else its formula), and it is computed at once. | M A |
| [`model.table.update`](#modeltableupdate) | Changes a calculated table's DAX expression, its columns following the result, or a table's description or visibility; the table and what depends on it are recomputed. | M A |
| [`model.table.markAsDate`](#modeltablemarkasdate) | Marks a table as the date table with its date column after Desktop's checks over the loaded data, changes the date column, or unmarks it; one undo step. | M A |
| [`model.autoDateTime.get`](#modelautodatetimeget) | The file's auto date/time option, the hidden local date table of each date column and the date columns turning it on would cover. | A |
| [`model.autoDateTime.set`](#modelautodatetimeset) | Turns the file's auto date/time option on or off as one undoable edit: on adds a hidden local date table, relationship and variation for every eligible date column; off removes them. | M A |
| [`model.settings.get`](#modelsettingsget) | The model's settings: discourage implicit measures, compatibility level (needed and raisable levels), culture, locale for import and auto date/time. | A |
| [`model.settings.update`](#modelsettingsupdate) | Sets model settings as one undo step: discourage implicit measures, compatibility level (raise only), culture, locale for import and auto date/time; others are kept. | M A |
| [`model.table.delete`](#modeltabledelete) | Deletes a table with its columns, measures, relationships and role row filters as one undoable edit and lists what referred to it (DAX, report fields); dryRun only lists them. | M A |
| [`model.enterData`](#modelenterdata) | Creates a static import table from typed-in rows as one undoable edit, with the M query of Power BI Desktop's Create Table dialog (compressed rows, Changed Type), and loads it. | M A |
| [`model.enterData.update`](#modelenterdataupdate) | Replaces the columns and rows of a table created with Enter data as one undoable edit; kept columns keep their identity, lineage tags, measures and relationships, and the table is loaded again. | M A |
| [`model.enterData.get`](#modelenterdataget) | Returns the columns, types and rows stored in the query of a table created with Enter data (to edit them again), or says that the table is not one. | A |
| [`model.group.create`](#modelgroupcreate) | Adds a group column: named lists of values (with an optional Other group) or bins by size or count of a number or date column; one undoable edit. | M A |
| [`model.group.update`](#modelgroupupdate) | Redefines a group or bin column (its groups, Other group, bin size or count) and optionally renames it, as one undoable edit. | M A |
| [`model.group.get`](#modelgroupget) | Returns a group or bin column's definition, or a column's distinct values, range and suggested bin size for a new group. | A |
| [`model.calcGroup.create`](#modelcalcgroupcreate) | Adds a calculation group in Power BI Desktop's shape (Name column sorted by a hidden Ordinal) with its items; turns on discourage implicit measures in the same undo step. | M A |
| [`model.calcGroup.update`](#modelcalcgroupupdate) | Sets a calculation group's precedence, description and selection expressions (multiple or empty, no selection; null clears) as one undoable edit. | M A |
| [`model.calcGroup.get`](#modelcalcgroupget) | A calculation group's column, precedence, items (with their expressions, ordinals and format string expressions) and selection expressions. | A |
| [`model.calcGroup.delete`](#modelcalcgroupdelete) | Deletes a calculation group with its items as one undoable edit and lists what referred to it; dryRun only lists them. Discourage implicit measures stays on, as in Desktop. | M A |
| [`model.calcItem.create`](#modelcalcitemcreate) | Adds a calculation item as one undoable edit and renumbers the items; the group's column has the row at once. DAX that does not parse is kept with a warning. | M A |
| [`model.calcItem.update`](#modelcalcitemupdate) | Renames a calculation item or sets its expression, description or format string expression ("" clears) as one undoable edit; DAX that does not parse is kept with a warning. | M A |
| [`model.calcItem.delete`](#modelcalcitemdelete) | Deletes a calculation item as one undoable edit and numbers the others again in order; the group's column loses the row at once. | M A |
| [`model.calcItem.move`](#modelcalcitemmove) | Moves a calculation item to another position as one undoable edit and numbers the items again in order (the group's column sorts by them). | M A |
| [`model.fieldParameter.create`](#modelfieldparametercreate) | Adds a field parameter (Modeling → New parameter → Fields) in Power BI Desktop's shape: a calculated table of NAMEOF references with display names and an order, computed at once; one undo step. | M A |
| [`model.fieldParameter.update`](#modelfieldparameterupdate) | Sets a field parameter's fields (which, their order and display names) and description as one undoable edit; the table is computed again at once, its columns and lineage tags kept. | M A |
| [`model.fieldParameter.get`](#modelfieldparameterget) | A field parameter's columns and fields in order: display name, table, measure or column, and order. | A |
| [`model.whatIf.create`](#modelwhatifcreate) | Adds a what-if parameter in Power BI Desktop's shape: a GENERATESERIES table, a `<Name> Value` measure and optionally a single value slider on a page; one undo step. | M A |
| [`model.whatIf.update`](#modelwhatifupdate) | Sets a what-if parameter's data type, range, increment, default and description as one undo step; the table is computed again, columns and lineage tags kept. | M A |
| [`model.whatIf.get`](#modelwhatifget) | A what-if parameter's column, measure, data type, range, increment, default and value count. | A |
| [`security.role.create`](#securityrolecreate) | Adds a row-level security role (Modeling → Manage roles → New) with its table filters (DAX or simple rules) and members as text. | M A |
| [`security.role.update`](#securityroleupdate) | Renames a row-level security role or changes its description, model permission or members (as text) in one undo step; "View as" follows a rename. | M A |
| [`security.role.delete`](#securityroledelete) | Deletes a row-level security role with its table filters (undoable); it leaves an active "View as". | M A |
| [`security.role.setTablePermission`](#securityrolesettablepermission) | Sets or clears a role's DAX row filter on one table, given as DAX or as simple rules (column, operator, values) compiled to DAX; object-level security on the table is kept. | M A |
| [`security.role.setObjectPermission`](#securityrolesetobjectpermission) | Hides a table or columns from a role's users (object-level security, metadataPermission none) or shows them again (read or default); the table's row filter is kept. | M A |
| [`model.perspective.create`](#modelperspectivecreate) | Adds a perspective: tables with all or selected columns, measures and hierarchies (a DashCraft addition; Desktop has no perspective editor). | M A |
| [`model.perspective.update`](#modelperspectiveupdate) | Renames a perspective, changes its description or sets its tables, columns, measures and hierarchies in one undo step; "View as" follows a rename. | M A |
| [`model.perspective.delete`](#modelperspectivedelete) | Deletes a perspective (undoable); it leaves an active "View as". | M A |
| [`model.culture.create`](#modelculturecreate) | Adds a culture (a language such as pt-PT) to translate captions, descriptions and display folders into (a DashCraft addition; Desktop has no translation editor). | M A |
| [`model.culture.delete`](#modelculturedelete) | Deletes a culture with its translations (undoable); it leaves an active "View as". | M A |
| [`model.translation.set`](#modeltranslationset) | Sets or clears the translated caption, description and/or display folder of the model, a table, column, measure, hierarchy or level in a culture, in one undo step. | M A |
| [`model.synonyms.set`](#modelsynonymsset) | Sets the Q&A synonyms of a table, column or measure in a culture's linguistic schema (the default culture when none is named), in one undo step; other terms and the rest of the schema are kept. | M A |
| [`model.function.create`](#modelfunctioncreate) | Adds a user-defined DAX function to the model, `(params) => body`, that measures, calculated columns and queries call by name. | M A |
| [`model.function.update`](#modelfunctionupdate) | Renames a user-defined function or changes its definition or description in one undo step; the calculated columns that call it are recomputed. | M A |
| [`model.function.delete`](#modelfunctiondelete) | Deletes a user-defined function (undoable) and lists the measures, columns, tables and functions that call it, which fail until they are changed; `dryRun` only lists them. | M A |
| [`model.hierarchy.create`](#modelhierarchycreate) | Adds a user hierarchy over columns of a table as one undoable edit; levels are listed top first and named after their columns unless named. | M A |
| [`model.hierarchy.delete`](#modelhierarchydelete) | Deletes a user hierarchy with its levels as one undoable edit and lists the report fields that used it; dryRun only lists them. | M A |
| [`model.hierarchy.update`](#modelhierarchyupdate) | Renames a user hierarchy, sets its description, display folder or hidden flag, and adds, removes, reorders or renames its levels as one undoable edit; report fields follow renamed levels. | M A |
| [`model.dependencies`](#modeldependencies) | Lists what refers to a table, column, measure, hierarchy, level or relationship: DAX, relationships, hierarchies, sort-by columns, roles and report fields. | A |
| [`model.diagram.update`](#modeldiagramupdate) | Moves table cards, adds and removes tables (with their related tables), and creates, renames and deletes Model view layouts, as one undo step; saved in diagramLayout.json. | M A |
| [`report.visual.move`](#reportvisualmove) | Moves a visual or a visual group (with the visuals in it) on its page as one undoable edit. | M A |
| [`report.visual.resize`](#reportvisualresize) | Resizes a visual or a visual group (top-left corner fixed unless x or y is given; the visuals in a group scale with it unless it scrolls) as one undoable edit. | M A |
| [`report.visual.wells`](#reportvisualwells) | Returns the data roles, limits and measure support of a visual type. | A |
| [`report.visual.add`](#reportvisualadd) | Adds a new visual container to a report page as one undoable edit. | M A |
| [`report.visual.delete`](#reportvisualdelete) | Removes a visual from a report page as one undoable edit. | M A |
| [`report.visual.changeType`](#reportvisualchangetype) | Switches a visual's visualType and prunes incompatible wells as one undoable edit. | M A |
| [`report.visual.addField`](#reportvisualaddfield) | Adds a model column or measure to a visual's data well as one undoable edit. | M A |
| [`report.visual.removeField`](#reportvisualremovefield) | Unbinds a field from a visual's data well as one undoable edit. | M A |
| [`report.visual.moveField`](#reportvisualmovefield) | Reorders a bound field within its well or moves it across wells as one undoable edit. | M A |
| [`report.visual.formatCatalog`](#reportvisualformatcatalog) | Returns the Format pane properties of a visual (or visual type): type, default, selector, renderer status, and the visual's current and effective values. | A |
| [`report.visual.setProperty`](#reportvisualsetproperty) | Sets one Format pane property of a visual (in objects or visualContainerObjects, as Desktop encodes it) as one undoable edit. | M A |
| [`report.visual.resetProperty`](#reportvisualresetproperty) | Removes one Format pane property from a visual so the theme or built-in default applies, as one undoable edit. | M A |
| [`report.page.add`](#reportpageadd) | Adds a new blank page to a report as one undoable edit. | M A |
| [`report.page.rename`](#reportpagerename) | Changes a report page's display name as one undoable edit. | M A |
| [`report.page.delete`](#reportpagedelete) | Removes a page from a report as one undoable edit. | M A |
| [`report.state.persist`](#reportstatepersist) | Writes the applied slicer selections and changed filters into the report as one undoable edit, so a save keeps them; refused when persistent filters are off. | M A |
| [`doc.applyEdits`](#docapplyedits) | Applies a group of document edits atomically as one undoable history step. | M A |
| [`doc.undo`](#docundo) | Undoes the latest document edit. | M A |
| [`doc.redo`](#docredo) | Reapplies the latest undone document edit. | M A |
| [`doc.history`](#dochistory) | Returns the document revision, dirty state and undo/redo availability. | A |
| [`doc.save`](#docsave) | Saves the edits into the opened PBIP project, writing only changed files; files changed on disk since the open are a conflict unless overwrite. | M A W |
| [`doc.saveAs`](#docsaveas) | Saves the document, edits included, as a new PBIP project from any format and continues editing there: later doc.save writes to it; imported data is not carried over. | M L A W |
| [`doc.lint`](#doclint) | Broken-reference and model checks (visual fields, queryRefs, filters, DAX/M, relationships and filter paths, sort-by columns, layout) of the document as edited, as the `lint --json` report. | A |
| [`model.analyze`](#modelanalyze) | Runs Best Practice Analyzer rules (the 71 built-in rules and rule files) on the model as edited; rules the interpreter cannot evaluate are reported, not skipped. | A |
| [`data.refresh`](#datarefresh) | Loads the data offline (PBIP cache, M partitions with the blob map, embedded PBIX data, calculated objects); per-table rows, time and status. | M L A |
| [`data.tables`](#datatables) | Loaded rows, columns and last refresh status of every table, the derived columns and the local data cache. | A |
| [`data.page`](#datapage) | One page of a table's rows (sorted, SQL-filtered), raw or formatted; loads the data on first use. | A |
| [`data.columnStats`](#datacolumnstats) | Rows, blanks, distinct count, min and max of one column, optionally of the rows passing a SQL filter; loads the data on first use. | A |
| [`data.loadCsv`](#dataloadcsv) | Replaces a table's data with a CSV ("Load CSV manually…") and recomputes what depends on it. | M L A |
| [`data.inspectXlsx`](#datainspectxlsx) | Lists worksheets, defined Excel tables, columns and row estimates inside an .xlsx workbook. | A |
| [`data.loadXlsx`](#dataloadxlsx) | Replaces a table's data with a sheet or table from an .xlsx workbook and recomputes what depends on it. | M L A |
| [`data.addDerivedColumn`](#dataaddderivedcolumn) | Adds a session-only column (people parsing or a DAX expression), re-applied after every refresh; never saved to the model. | M A |
| [`data.removeDerivedColumn`](#dataremovederivedcolumn) | Removes a session derived column from the table data and the session model. | M A |
| [`security.viewAs`](#securityviewas) | Views the data as roles and/or a user (row-level security), a perspective or a culture (translated captions; neither is security). None stops it. | M A |
| [`dax.query`](#daxquery) | Evaluates a DAX query (EVALUATE …) and returns columns and rows per result table; loads the data on first use. | L A |
| [`dax.evaluateMeasure`](#daxevaluatemeasure) | One measure's value (raw and formatted, or ⚠ error with its DAX) under report/page and column filters. | A |
| [`measures.values`](#measuresvalues) | Every measure's formatted value under optional report/page filters; failed measures show ⚠ and their DAX. | L A |
| [`dax.diagnostics`](#daxdiagnostics) | Syntax errors, unknown tables, columns and measures (with a did-you-mean suggestion), wrong argument counts and functions DashCraft cannot evaluate, for a DAX expression or query; no data is loaded. | A |
| [`dax.signatureHelp`](#daxsignaturehelp) | The DAX function call around a cursor: its signature, parameters, return type, description and the parameter the cursor is in; works on text that does not parse yet. | A |
| [`dax.hover`](#daxhover) | Describes the DAX function, table, column, measure, variable or keyword at a cursor: signature and description, data type, expression, format string; no data is loaded. | A |
| [`dax.complete`](#daxcomplete) | The DAX functions, tables, columns, measures, variables and keywords that fit at a cursor, best match first, with the text to insert; works on text that does not parse yet. | A |
| [`dax.tokens`](#daxtokens) | What every token of a DAX text is (keyword, function, table, column, measure, variable, parameter, literal, comment) for highlighting, with declarations and unknown names marked. | A |
| [`dax.references`](#daxreferences) | The symbol at a cursor in a DAX text, where the text declares it and every place it occurs (go to definition, find references); model objects carry their objectId. | A |
| [`dax.format`](#daxformat) | Lays out a DAX expression or query within a line width, keeping comments and meaning (only whitespace and keyword/function case change); idempotent, no data is loaded. | A |
| [`m.diagnostics`](#mdiagnostics) | Syntax errors, unknown names, wrong argument counts and unsupported names in an M query or section, with Power BI Desktop's messages. | A |
| [`m.hover`](#mhover) | Describes the M name at a cursor as Power BI Desktop binds it: step, parameter or field of the text, query, parameter or table of the model, library name or keyword. | A |
| [`m.signatureHelp`](#msignaturehelp) | The M function call around a cursor: library function, #date-style constructor, function step or function query, its parameters and the one the cursor is in; works on unparsed text. | A |
| [`m.complete`](#mcomplete) | The M names that fit at a cursor, best match first, with the text to insert: steps and parameters in scope, the model's queries, keywords, library names, or types after as. | A |
| [`m.format`](#mformat) | Lays out an M query or section within a line width, one let step per line, keeping comments and meaning (only whitespace changes); idempotent, nothing is evaluated. | A |
| [`m.preview`](#mpreview) | Extracts ordered let steps from an M query and evaluates the selected step to a bounded table or value preview. | L A |
| [`tmdl.diagnostics`](#tmdldiagnostics) | What Microsoft's TMDL reader rejects in TMDL files: unknown keywords, wrong forms and values, levels, duplicates and unresolved references, with the closest name. | A |
| [`tmdl.complete`](#tmdlcomplete) | The TMDL keywords, values and object names that fit at a cursor, as Microsoft's TMDL reader accepts them there, best match first, with the text to insert. | A |
| [`tmdl.hover`](#tmdlhover) | Describes the TMDL word at a cursor: a keyword's forms, value and level, an enumeration value, or the object a reference names and where it is declared. | A |
| [`tmdl.format`](#tmdlformat) | Lays out a TMDL file as Power BI Desktop writes it: indentation, spacing, blank lines, expression blocks; only white space changes, checked by reading the result back. | A |
| [`render.page`](#renderpage) | Renders a report page to SVG or PNG (inline, base64 for PNG, or to outputPath) with per-visual status; loads the data on first use. | L A W |
| [`render.visual`](#rendervisual) | Renders one visual of a page, cropped to its container, to SVG or PNG (with the page's filters, slicers and interactions). | L A W |
| [`canvas.render`](#canvasrender) | Renders a page with its current interaction state: SVG, hit regions, visuals, slicer/cross-filter selections and effective filters. | M L A |
| [`canvas.click`](#canvasclick) | Applies a click on a hit region (slicer item, data point, button, dropdown) and returns the re-rendered page and any button action. | M L A |
| [`canvas.scroll`](#canvasscroll) | Scrolls a table, matrix, slicer or card by a delta (clamped to its range) and returns the re-rendered page. | M A |
| [`canvas.setSlicer`](#canvassetslicer) | Replaces a slicer's selection by value (no hit ids needed) and returns the re-rendered page. | M L A |
| [`canvas.setRange`](#canvassetrange) | Filters a numeric or date range slicer to a lower and/or upper bound (a date includes the whole day), or a single value slider to the value `low`, and returns the re-rendered page. | M L A |
| [`canvas.setRelativeDate`](#canvassetrelativedate) | Filters a date slicer to a relative period ("Last 3 months", "This year", "Next 2 hours") of the session clock and returns the re-rendered page. | M L A |
| [`canvas.focus`](#canvasfocus) | Shows one visual filling the page (focus mode), optionally with its data as a table below it; without a visual goes back to the report. | M L A |
| [`canvas.showAsTable`](#canvasshowastable) | Shows a visual with its data as a table below it, filling the page (focus mode); without a visual goes back to the report. | M L A |
| [`canvas.setSpotlight`](#canvassetspotlight) | Spotlights a visual (the other visuals fade); without a visual ends the spotlight. | M L A |
| [`canvas.sortVisual`](#canvassortvisual) | Sorts a visual by one of its fields (the header's "Sort axis"), changes the sort direction or restores the saved sort. | M L A |
| [`canvas.clearSelections`](#canvasclearselections) | Clears a slicer's selection ("Clear selections") or the page's cross-filter, and returns the re-rendered page. | M L A |
| [`canvas.applySlicers`](#canvasapplyslicers) | Applies pending slicer selections (made while the page has an "Apply all slicers" button or the report adds an Apply button to slicers), and returns the re-rendered page. | M L A |
| [`canvas.setSlicerSearch`](#canvassetslicersearch) | Filters a slicer's list (or open dropdown) by a search text and returns the re-rendered page. | M L A |
| [`canvas.toggleMatrixRow`](#canvastogglematrixrow) | Expands or collapses the matrix row of a cell hit, or the row of a slicer over several fields, and returns the re-rendered page. | M L A |
| [`canvas.closePopups`](#canvasclosepopups) | Closes the open slicer dropdowns of a page. | M A |
| [`canvas.reset`](#canvasreset) | Back to the report's saved slicer selections, no cross-filter, scroll and dropdowns reset; returns the re-rendered page. | M L A |
| [`canvas.applyBookmark`](#canvasapplybookmark) | Applies a report bookmark to the canvas (page, slicers, filters, visibility, sort, drill and spotlight; all or only its target visuals) and renders the page it shows; lists the parts not applied yet. | M L A |
| [`canvas.tooltip`](#canvastooltip) | The hover tooltip (category, series, values) of a data point hit, from the last render. | A |
| [`canvas.tooltipPage`](#canvastooltippage) | Renders the report-page tooltip of a data point hit, filtered by the point and the page's filters and slicers. | A |
| [`canvas.contextMenu`](#canvascontextmenu) | What a data point's context menu can copy ("Copy value", "Copy selection"), from the last render. | A |
| [`canvas.drill`](#canvasdrill) | Drills a visual with several axis (or matrix row) fields: down on a data point, up, to the next level or expanded one level; returns the re-rendered page. | M L A |
| [`canvas.drillthroughTargets`](#canvasdrillthroughtargets) | The drillthrough pages a data point hit can drill through to (the "Drill through" menu). | A |
| [`canvas.drillthrough`](#canvasdrillthrough) | Drills through from a data point (or the page's selection) to a drillthrough page (also of another report): filters it on the point's values, keeps the source's filters if set and renders it. | M L A |
| [`canvas.state`](#canvasstate) | The page's current interaction state (slicer selections, cross-filter) and view state, as JSON. | A |
| [`export.table`](#exporttable) | Writes one table's data as CSV or Parquet (with model metadata); loads the data on first use. | L A W |
| [`export.visualData`](#exportvisualdata) | Exports a visual's summarized data or its underlying rows as CSV, with the page's filters, slicers and selections applied. | L A W |
| [`export.model`](#exportmodel) | The model documentation as JSON (model doc) or a Markdown data dictionary, inline or to a file; no data needed. | A W |
| [`export.pdf`](#exportpdf) | Exports one, selected, or all report pages to a deterministic vector PDF (inline base64 or to outputPath); loads data on first use. | L A W |
| [`convert.pbip`](#convertpbip) | Writes the document, unsaved edits included, as a PBIP project (TMDL + PBIR) into a folder; the open document keeps its source (doc.saveAs moves it). | L A W |
| [`convert.pbit`](#convertpbit) | Writes a PBIT template (model schema and one report, no data), unsaved edits included. | L A W |
| [`convert.pbix`](#convertpbix) | Writes a PBIX: an opened PBIX repacked with its edits, a PBIX built from scratch with the model and its loaded data (mode full), or a thin report live-connected to a model. | L A W |
| [`text.parsePeople`](#textparsepeople) | Parses one people-picker cell (a Python-style list of dicts) into `First Last` names (the "Parse people field" transform). | A |
| [`text.previewPeople`](#textpreviewpeople) | Parses every cell of a text column as a people list: outcome counts and distinct samples with their parsed form (before data.addDerivedColumn). | A |

## Meta

### `commands.list`

**List commands.** Lists every command with its metadata (and JSON Schemas with `schemas`).

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `schemas` (optional) | boolean | Include each command's parameter and result JSON Schemas. |
| `category` (optional) | `"meta"` \| `"workspace"` \| `"inspect"` \| `"lint"` \| `"data"` \| `"dax"` \| `"m"` \| `"tmdl"` \| `"render"` \| `"canvas"` \| `"export"` \| `"convert"` \| `"transform"` \| `"edit"` \| `"ai"` \| null | Only this category. |
| `agentSafe` (optional) | boolean | Only the commands offered to agents. |

Result:

| Field | Type | Description |
|---|---|---|
| `count` | integer |  |
| `commands` | CommandInfo[] |  |

Examples:

- All commands: `{}`
- Agent tools with schemas: `{"schemas":true,"agentSafe":true}`

### `commands.describe`

**Describe a command.** One command's metadata, examples and parameter/result JSON Schemas.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `id` | string | Command id, e.g. `doc.open`. |

Result:

| Field | Type | Description |
|---|---|---|
| `id` | string | Stable dotted id (`doc.open`); the JSON-RPC method name. |
| `title` | string |  |
| `summary` | string | One line: what it does and returns. |
| `category` | `"meta"` \| `"workspace"` \| `"inspect"` \| `"lint"` \| `"data"` \| `"dax"` \| `"m"` \| `"tmdl"` \| `"render"` \| `"canvas"` \| `"export"` \| `"convert"` \| `"transform"` \| `"edit"` \| `"ai"` | What a command is about; groups the catalog. |
| `mutatesDocument` | boolean | Changes the in-memory state of an open document (ordered per document). |
| `longRunning` | boolean | Reports progress and can take a while. |
| `agentSafe` | boolean | Offered to AI agents (MCP) by default. |
| `writesFiles` | boolean | Writes files (checked by the path policy). |
| `since` | string | Version that added it. |
| `examples` | ExampleInfo[] |  |
| `paramsSchema`? | any | JSON Schema of the parameters (with `schemas`). |
| `outputSchema`? | any | JSON Schema of the result (with `schemas`). |

Examples:

- Describe doc.open: `{"id":"doc.open"}`

### `commands.batch`

**Run a batch.** Runs ordered steps on the shared workspace; strings like "${d.docId}" reference earlier results named with "as".

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `steps` | BatchStep[] | Steps, run in order on the same workspace. |
| `stopOnError` (optional) | boolean | Stop at the first failing step (default `true`). Batches are not atomic: earlier steps stay applied. |

Result:

| Field | Type | Description |
|---|---|---|
| `ok` | boolean | Every step ran and succeeded. |
| `results` | BatchStepResult[] | One entry per step that ran, in order. |

Examples:

- Open, then list pages: `{"steps":[{"id":"doc.open","params":{"path":"examples/acme-outfitters/AcmeOutfitters.pbip"},"as":"d"},{"id":"report.pages","params":{"docId":"${d.docId}"}}]}`

## Workspace

### `doc.detect`

**Detect format.** Content-based format detection of a file or folder (signals, models, reports) without reading it fully.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `path` | string | File or folder. |

Result:

| Field | Type | Description |
|---|---|---|
| `schemaVersion` | integer |  |
| `path` | string | The path as given. |
| `sourceFormat` | string | The `source.format` `inspect` reports for this input. |
| `detection` | DetectionOut |  |
| `items` | ItemsOut | Structure found while detecting (paths relative to the input folder, the `.pbip` folder or the archive root). |

Examples:

- A PBIP project: `{"path":"examples/acme-outfitters/AcmeOutfitters.pbip"}`

### `doc.open`

**Open a document.** Opens a Power BI file or folder into the workspace (no data loaded yet) and returns its docId and summary.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `path` | string | File or folder: `.pbip`, `.pbix`, `.pbit`, `*.SemanticModel`, `model.bim`, a TMDL folder, … (see FORMATS.md). |
| `blobMap` (optional) | string \| null | Offline `AzureStorage.Blobs` mapping (`blob-map.json`: blob URLs → local files). Default: the workspace's blob map. |
| `source` (optional) | `"auto"` \| `"query"` \| `"cache"` \| null | Default data source of refreshes (default `auto`). |
| `loadPbixSchema` (optional) | boolean \| null | Decompress the PBIX `DataModel` / PBIP cache to read the model schema (default `true`). |
| `includeSystemTables` (optional) | boolean | Keep internal VertiPaq tables (`H$`, `R$`, `U$`) (default `false`). |
| `autoRefresh` (optional) | boolean \| null | Data commands load the data on first use when nothing was loaded (default `true`). Turn off to see empty tables until `data.refresh`. |
| `now` (optional) | string \| null | The time M sees as "now" (RFC 3339), for reproducible "last refreshed" values. Default: the system clock. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The id to pass to other commands. |
| `path` | string | The path as given. |
| `format` | string | Source format (`pbip`, `pbix`, `pbit`, `bim`, `tmdl`, …). |
| `formatLabel` | string | Detected format, for people. |
| `hasModel` | boolean |  |
| `modelName`? | string \| null |  |
| `embeddedData` | boolean | Data comes from embedded VertiPaq storage (PBIX, ABF). |
| `hasCache` | boolean | A PBIP local data cache (`.pbi/cache.abf`) is available. |
| `blobMap` | boolean | A blob map is configured. |
| `source` | string | Default refresh source: `auto`, `query` or `cache`. |
| `autoRefresh` | boolean |  |
| `loaded` | boolean | Data was loaded. |
| `generation` | integer | Data generation (changes after every data change). |
| `tables` | integer |  |
| `measures` | integer |  |
| `relationships` | integer |  |
| `reports` | ReportBrief[] |  |
| `diagnostics` | DiagnosticCounts | Reader diagnostics. |

Examples:

- A PBIP project: `{"path":"examples/acme-outfitters/AcmeOutfitters.pbip"}`
- With a blob map and a pinned clock: `{"path":"examples/acme-outfitters/AcmeOutfitters.pbip","blobMap":"examples/acme-outfitters/blob-map.json","now":"2026-10-21T21:35:00Z"}`

### `doc.close`

**Close a document.** Closes an open document and frees its data; unsaved edits require explicit discardChanges.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `discardChanges` (optional) | boolean | Explicitly discard unsaved in-memory edits. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id. |
| `closed` | boolean |  |

Examples:

- Close d1: `{"docId":"d1"}`

### `doc.list`

**List open documents.** The open documents of the workspace with their summaries.

_agent-safe; since 0.3.0._

Parameters:

object

Result:

| Field | Type | Description |
|---|---|---|
| `documents` | DocSummary[] |  |

Examples:

- All open documents: `{}`

### `doc.status`

**Document status.** Revision, unsaved edits, undo/redo, whether doc.save can save in place, and the project files changed on disk by other programs since the open or last save.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id returned by `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id. |
| `path` | string | The path as given (moved by a Save As). |
| `format` | string | Source format (`pbip`, `pbix`, …). |
| `revision` | integer | The document revision. |
| `dirty` | boolean | The document has unsaved edits. |
| `canUndo` | boolean |  |
| `canRedo` | boolean |  |
| `canSave` | boolean | `doc.save` can save in place (a PBIP project opened from a folder); otherwise use `doc.saveAs`. |
| `tracksExternalChanges` | boolean | Project files are tracked for external changes (PBIP projects). |
| `externalChanges` | FileChangeOut[] | Project files added, changed or removed on disk by another program since the open or last save: `doc.save` refuses them as a conflict without `overwrite`; `doc.reload` rereads them. |
| `loaded` | boolean | Data was loaded. |
| `generation` | integer | Data generation (changes after every data change and reload). |

Examples:

- Status of d1: `{"docId":"d1"}`

### `doc.externalChanges`

**External changes.** The project files added, changed or removed on disk by other programs (Git, editors, Power BI Desktop) since the open or last save.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id returned by `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id. |
| `tracked` | boolean | Project files are tracked (PBIP projects); other documents report no changes. |
| `changes` | FileChangeOut[] | Files added, changed or removed on disk by another program since the open or last save, by path. |
| `conflict` | boolean | `doc.save` without `overwrite` would refuse these changes as a conflict. |

Examples:

- Changes under d1: `{"docId":"d1"}`

### `doc.reload`

**Reload from disk.** Rereads an open document from its files (e.g. after external changes), keeping its docId; drops its undo history, loaded data and canvas state. Unsaved edits require explicit discardChanges.

_mutates the document, not offered to agents; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `discardChanges` (optional) | boolean | Explicitly discard unsaved in-memory edits. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id (unchanged). |
| `revision` | integer | The new revision: a saved state, newer than any before. |
| `discardedEdits` | boolean | Unsaved edits were discarded. |
| `dataUnloaded` | boolean | Loaded data was dropped: data commands load it again on first use (`autoRefresh`), or refresh with `data.refresh`. |
| `summary` | DocSummary | The reloaded document. |

Examples:

- Reload d1: `{"docId":"d1"}`
- Discard unsaved edits: `{"docId":"d1","discardChanges":true}`

### `doc.diff`

**Compare documents.** Semantic diff of a document against its files on disk, another open document or a path: the objects added, removed and changed, with the differing properties.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id (`d1`, …): its current revision, unsaved edits included, is the "after" side. |
| `againstDocId` (optional) | string \| null | Compare with another open document's current revision instead of the document's own files on disk. |
| `againstPath` (optional) | string \| null | Compare with a file or folder instead of the document's own files on disk (read with the document's reader options). |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id. |
| `revision` | integer | The compared revision of the document. |
| `against` | `"disk"` \| `"document"` \| `"path"` | What a document was compared with. |
| `againstName` | string | The other document's id or the path compared with (for `disk`, the document's path). |
| `identical` | boolean | No object differs. |
| `added` | integer |  |
| `removed` | integer |  |
| `changed` | integer |  |
| `objects` | ObjectDiffOut[] | The objects that differ, in document order (model, tables with their columns, measures, hierarchies, partitions and calculation items, relationships, expressions, …, then reports with their measures, pages and visuals). |

Examples:

- Unsaved and external changes of d1: `{"docId":"d1"}`
- Against another open document: `{"docId":"d2","againstDocId":"d1"}`
- Against another copy of the project: `{"docId":"d1","againstPath":"examples/acme-outfitters/AcmeOutfitters.pbip"}`

### `merge.file`

**Merge a project file by object.** Three-way merge of one PBIP file (.tmdl, model.bim, PBIR JSON) by object, as a git merge driver; lists the conflicts.

_agent-safe, writes files; since 0.8.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `base` | string | The common ancestor's version (git's `%O`). |
| `ours` | string | Our version (git's `%A`): the result keeps its order and layout. |
| `theirs` | string | Their version (git's `%B`). |
| `path` (optional) | string \| null | The file's name in the project (git's `%P`), which picks the format: `*.tmdl`, `*.bim`, PBIR `report.json`, `pages.json`, `page.json`, `visual.json`, `bookmarks.json`, `*.bookmark.json`. Default: `ours`. |
| `out` (optional) | string \| null | Write the merged file here (conflicts included); without it the merged text is returned in `text`. |
| `report` (optional) | string \| null | Write a JSON report of the merge and its conflicts here. |
| `overwrite` (optional) | boolean | Replace an existing `out` or `report` file (a merge driver writes over `ours`). |

Result:

| Field | Type | Description |
|---|---|---|
| `kind` | `"tmdl"` \| `"tmsl"` \| `"pbir"` | How the file was merged. |
| `clean` | boolean | No conflicts: the merged file is final. |
| `conflicts` | MergeConflictOut[] | The values both sides changed differently. The merged file keeps ours' value, with git's conflict markers around a TMDL expression or description. |
| `equalsOurs` | boolean | The merged file is ours' byte for byte. |
| `text`? | string \| null | The merged text, when no `out` was given. |
| `out`? | string \| null | The written merged file. |
| `report`? | string \| null | The written report. |

Examples:

- Merged text and conflicts, inline: `{"base":"target/tmp/merge/base.tmdl","ours":"target/tmp/merge/ours.tmdl","theirs":"target/tmp/merge/theirs.tmdl","path":"AcmeOutfitters.SemanticModel/definition/tables/Orders.tmdl"}`
- As git's merge driver: over ours, with a report: `{"base":"target/tmp/merge/base.json","ours":"target/tmp/merge/ours.json","theirs":"target/tmp/merge/theirs.json","path":"Acme Outfitters - Overview.Report/definition/pages/pages.json","out":"target/tmp/merge/ours.json","report":"target/tmp/merge/report.json","overwrite":true}`

### `doc.recovery.list`

**List recoverable edits.** The recovery journals of unsaved edits left by documents that were not saved or closed (e.g. after a crash).

_not offered to agents; since 0.3.0._

Parameters:

object

Result:

| Field | Type | Description |
|---|---|---|
| `enabled` | boolean | Recovery is on in this workspace. |
| `location`? | string \| null | The journal folder (in the per-user data folder, never in a project). |
| `journals` | RecoveryJournalOut[] | Journals not held by an open document, oldest first. |

Examples:

- Recoverable edits: `{}`

### `doc.recovery.restore`

**Restore recoverable edits.** Reopens the document of a recovery journal and replays its unsaved edits; the result is unsaved until doc.save.

_not offered to agents; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `recoveryId` | string | A recovery id from `doc.recovery.list`. |

Result:

| Field | Type | Description |
|---|---|---|
| `recoveryId` | string |  |
| `docId` | string | The reopened document with the recovered edits (unsaved). |
| `document` | DocSummary | Summary of an open document. |
| `edits` | integer | Journaled commands. |
| `replayed` | integer | Commands replayed; fewer than `edits` when one failed. |
| `failed`? | ReplayFailureOut \| null | The command that failed; the document keeps the edits before it and the journal is kept (discard it explicitly). |
| `revision` | integer | The document revision after the replay. |
| `dirty` | boolean | The document has unsaved edits. |

Examples:

- Restore a journal: `{"recoveryId":"4f1c2a9e0b7d3e65-4242-1762898400000-0"}`

### `doc.recovery.discard`

**Discard recoverable edits.** Deletes a recovery journal and the unsaved edits it holds.

_not offered to agents, writes files; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `recoveryId` | string | A recovery id from `doc.recovery.list`. |

Result:

| Field | Type | Description |
|---|---|---|
| `recoveryId` | string |  |
| `discarded` | boolean | `false` when there was no such journal. |

Examples:

- Discard a journal: `{"recoveryId":"4f1c2a9e0b7d3e65-4242-1762898400000-0"}`

### `template.list`

**List report templates.** Lists the built-in report templates (ready-made PBIP projects on synthetic data) with their category, description and pages.

_agent-safe; since 0.8.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `category` (optional) | string \| null | Only this category (`sales`, `finance`, `operations`, `people`, `public`; case-insensitive). |

Result:

| Field | Type | Description |
|---|---|---|
| `source` | TemplateSource | Where the templates come from. |
| `templates` | TemplateInfo[] | Templates in gallery order. |

Examples:

- Every template: `{}`
- One category: `{"category":"finance"}`

### `template.apply`

**New report from a template.** Writes a built-in report template as a PBIP project (TMDL model with synthetic data, PBIR report, theme) into a folder, and optionally opens it.

_agent-safe, writes files; since 0.8.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `id` | string | The template id from `template.list` (case-insensitive). |
| `outDir` | string | Output folder (created if missing; must be empty unless `overwrite`). |
| `overwrite` (optional) | boolean | Write into a non-empty folder (files with the same paths are replaced). |
| `open` (optional) | boolean | Open the written project (as `doc.open` with its defaults) and return its summary in `document`. |

Result:

| Field | Type | Description |
|---|---|---|
| `id` | string | The template written. |
| `outDir` | string | The output folder. |
| `pbip` | string | The project's `.pbip` file, relative to `outDir`. |
| `files` | string[] | Files written, relative to `outDir`. |
| `bytes` | integer | Bytes written. |
| `document`? | DocSummary \| null | The opened document, with `open`. |

Examples:

- To a new folder: `{"id":"retail","outDir":"target/tmp/retail"}`
- Write and open: `{"id":"finance-pnl","outDir":"target/tmp/finance","open":true}`

## Inspect

### `doc.inspect`

**Inspect a document.** The full model, reports and reader diagnostics: the `dashcraft inspect --json` schema (schemaVersion 1).

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `includeExpressions` (optional) | boolean \| null | Include DAX, M and query text (default `true`); `false` gives an outline that is safe to share. |

Result:

| Field | Type | Description |
|---|---|---|
| `schemaVersion` | integer |  |
| `source` | SourceOut |  |
| `modelStatus` | ModelStatusOut |  |
| `model` | ModelOut \| null | The document's semantic model; `null` if none is available locally. |
| `extraModels` | ModelOut[] | Other semantic models of a multi-model project. |
| `reports` | ReportOut[] |  |
| `diagnostics` | DiagnosticOut[] |  |
| `counts` | Counts | Totals over `model`, `extraModels` and `reports`. |
| `vpaxStats`? | VpaxStatsOut \| null | VertiPaq Analyzer statistics (`.vpax`). |
| `paginatedReport`? | PaginatedReportOut \| null | Paginated report outline (`.rdl`). |
| `mashup`? | MashupOut \| null | Power Query details (`.pq`, `.pqt`, dataflows). |
| `customVisual`? | CustomVisualOut \| null | Custom visual metadata (`.pbiviz`; never executed). |
| `connector`? | ConnectorOut \| null | Custom connector listing (`.mez`/`.pqx`; never executed). |

Examples:

- Everything: `{"docId":"d1"}`
- Without DAX/M: `{"docId":"d1","includeExpressions":false}`

### `model.tables`

**Model tables.** Every model table with its columns, measure names, partitions, hierarchies and loaded row count.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `includeExpressions` (optional) | boolean \| null | Include DAX and M text (default `true`). |

Result:

| Field | Type | Description |
|---|---|---|
| `tables` | ModelTableOut[] |  |

Examples:

- Tables of d1: `{"docId":"d1"}`

### `model.measures`

**Model measures.** Every measure with its table, DAX, format string, description and display folder.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` (optional) | string \| null | Only the measures of this table. |

Result:

| Field | Type | Description |
|---|---|---|
| `measures` | MeasureDefOut[] |  |

Examples:

- All measures: `{"docId":"d1"}`
- One table: `{"docId":"d1","table":"Orders"}`

### `model.relationships`

**Model relationships.** Every relationship: id, from/to columns, cardinalities, cross-filter direction, active flag.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id returned by `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `relationships` | ModelRelationshipOut[] |  |

Examples:

- Relationships of d1: `{"docId":"d1"}`

### `model.diagram`

**Model view layouts.** Lists the Model view layouts of the semantic model (diagramLayout.json): each layout's table cards with their position, size and collapsed state, the default and the selected layout.

_agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id returned by `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `exists` | boolean | The model has layouts (`diagramLayout.json`, a PBIX/PBIT `DiagramLayout` part, or layouts created by edits). |
| `editable` | boolean | Layout edits are possible: the document has a local model and no layout file DashCraft could not read. |
| `error`? | string \| null | Why an existing layout file could not be read (it is kept as is). |
| `defaultLayout` | string | The layout that shows every table. |
| `selectedLayout`? | string \| null | The layout the file selects (absent when it names none). |
| `layouts` | DiagramOut[] | The layouts in file order. |

Examples:

- Layouts: `{"docId":"d1"}`

### `model.explorer`

**Model explorer.** The model's objects in the Model explorer's sections: calculation groups, cultures, expressions, functions, measures, perspectives, relationships, roles, tables.

_agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id returned by `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `id` | integer | The model's id and name. |
| `name` | string |  |
| `sections` | ExplorerSectionOut[] | The sections in Power BI Desktop's order, empty ones included. |

Examples:

- Model explorer: `{"docId":"d1"}`

### `report.list`

**Reports.** The document's reports: name, dataset reference, theme, page and visual counts, report filters.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id returned by `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `reports` | ReportInfoOut[] |  |

Examples:

- Reports of d1: `{"docId":"d1"}`

### `report.pages`

**Report pages.** The pages of a report: names, size, visibility, visual and filter counts.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report name (exact, case-insensitive, or a unique part; or 1-based index). Default: the first report. |

Result:

| Field | Type | Description |
|---|---|---|
| `report` | string |  |
| `pages` | PageInfoOut[] |  |

Examples:

- Pages of the first report: `{"docId":"d1"}`
- Pages of a report by partial name: `{"docId":"d1","report":"Stores"}`

### `report.bookmarks`

**Report bookmarks.** The bookmarks of a report in pane order: group, page shown, Data/Display/Current page options and target visuals.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report name (exact, case-insensitive, or a unique part; or 1-based index). Default: the first report. |

Result:

| Field | Type | Description |
|---|---|---|
| `report` | string |  |
| `bookmarks` | BookmarkOut[] | Bookmarks in the Bookmarks pane's order, groups flattened. |

Examples:

- Bookmarks of a report: `{"docId":"d1","report":"Stores"}`

### `report.visuals`

**Page visuals.** The visuals of a page: type, title, position, bound fields and visual filters.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report (default: the first). |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |

Result:

| Field | Type | Description |
|---|---|---|
| `report` | string |  |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `visuals` | VisualOut[] | Visuals in page order: type, position, bound fields, filters. |

Examples:

- Active page of the first report: `{"docId":"d1"}`
- A page by number: `{"docId":"d1","report":"Overview","page":"1"}`

### `report.filters`

**Report filters.** A report's filters (plus a page's) translated to column filters, with the ones that cannot be applied (Top N, relative date…).

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report (default: the first). |
| `page` (optional) | string \| null | Also translate this page's filters: internal name, display name, 1-based index or a unique part of the display name. Default: report filters only. |

Result:

| Field | Type | Description |
|---|---|---|
| `report` | string |  |
| `page`? | string \| null | Page internal name, when a page was given. |
| `filters` | FilterSpecOut | The filters as column filters (pass them to `measures.values` or `dax.query`), and those that cannot be translated. |

Examples:

- Report-level filters: `{"docId":"d1","report":"Stores"}`
- Report and page filters: `{"docId":"d1","report":"Stores","page":"1"}`

### `security.roles`

**Security roles.** The model's row-level security roles (permission, DAX table filters, members, dynamic or not) and the current "View as" state.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id returned by `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `roles` | SecurityRoleOut[] | The model's roles, in model order (empty without row-level security). |
| `viewAs` | ViewAsOut | The current "View as" state. |

Examples:

- Roles of d1: `{"docId":"d1"}`

### `model.perspectives`

**Perspectives.** The model's perspectives with their tables, columns, measures and hierarchies (a perspective lists objects; it is not security).

_agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id returned by `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `perspectives` | PerspectiveOut[] | The model's perspectives, in model order. |

Examples:

- Perspectives of d1: `{"docId":"d1"}`

### `model.cultures`

**Cultures and translations.** The model's cultures with their translated captions, descriptions and display folders, and the objects that can be translated.

_agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id returned by `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `defaultCulture`? | string \| null | The model's default culture (`culture` of the model), if set. |
| `cultures` | CultureOut[] | The model's cultures with their translations, in model order. |
| `objects` | TranslatableObjectOut[] | The objects that can be translated, in model order: the model, then each table with its columns, measures, hierarchies and levels. |

Examples:

- Cultures of d1: `{"docId":"d1"}`

### `model.synonyms`

**Q&A synonyms.** The Q&A synonyms of tables, columns and measures per culture: the entities of each culture's linguistic schema with their terms and states.

_agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `culture` (optional) | string \| null | Only this culture (its name, case-insensitive); absent: every culture. |

Result:

| Field | Type | Description |
|---|---|---|
| `defaultCulture`? | string \| null | The model's default culture (`culture` of the model), if set; the one `model.synonyms.set` edits when none is named. |
| `cultures` | SynonymCultureOut[] | The cultures' linguistic schemas, in model order. |

Examples:

- Synonyms of d1: `{"docId":"d1"}`
- One culture: `{"docId":"d1","culture":"en-US"}`

### `model.measure.kpi.get`

**Get a measure's KPI.** A measure's KPI: target, status (expression, thresholds, graphic) and trend.

_agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `measureId` (optional) | integer \| null | The measure's id (instead of `table` and `measure`). |
| `table` (optional) | string \| null | The measure's table. |
| `measure` (optional) | string \| null | The measure's name. |

Result:

| Field | Type | Description |
|---|---|---|
| `measureId` | integer |  |
| `table` | string |  |
| `name` | string |  |
| `kpi`? | KpiOut \| null | The KPI (absent when the measure has none). |
| `statusGraphics` | string[] | The known status graphics. |

Examples:

- KPI of a measure: `{"docId":"d1","table":"Orders","measure":"Total Sales"}`

### `model.format.catalog`

**List format presets.** Lists the presets, currencies and date/time formats of Desktop's Format controls for measures and columns.

_agent-safe; since 0.6.0._

Parameters:

object

Result:

| Field | Type | Description |
|---|---|---|
| `kinds` | FormatKindOut[] |  |
| `currencies` | CurrencyOut[] |  |
| `dateTimeFormats` | DateTimeFormatOut[] |  |
| `maxDecimals` | integer | The most decimal places a format takes. |

Examples:

- All presets: `{}`

### `model.format.describe`

**Describe a format string.** Reads a format string into Desktop's Format controls (preset, currency, thousands separator, decimal places), or builds the format string and PBI_FormatHint of such controls.

_agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `formatString` (optional) | string \| null | A format string to read back into the controls. |
| `formatHint` (optional) | string \| null | Its `PBI_FormatHint` annotation (`{"currencyCulture":"de-DE"}`). |
| `format` (optional) | FormatSpec \| null | Controls to build the format string of (instead of `formatString`). |

Result:

| Field | Type | Description |
|---|---|---|
| `kind` | `"general"` \| `"wholeNumber"` \| `"decimalNumber"` \| `"currency"` \| `"percentage"` \| `"scientific"` \| `"dateTime"` \| `"custom"` | A preset of Desktop's Format dropdown. |
| `decimals`? | integer \| null | Decimal places of a number format; absent for `general`, `dateTime` and `custom`, and for a currency with Desktop's automatic decimals (`#,0.###############`). |
| `thousands` | boolean | Whether a number format has the thousands separator. |
| `currency`? | string \| null | The culture of a currency format. |
| `formatString`? | string \| null | The format string (absent for no format string). |
| `formatHint`? | string \| null | The `PBI_FormatHint` annotation's JSON. |

Examples:

- Read a format string: `{"formatString":"\\$#,0.00;(\\$#,0.00);\\$#,0.00"}`
- Build a euro format: `{"format":{"kind":"currency","currency":"de-DE","decimals":0}}`

### `model.autoDateTime.get`

**Auto date/time.** The file's auto date/time option, the hidden local date table of each date column and the date columns turning it on would cover.

_agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `enabled` | boolean | The option for this file: the model annotation `__PBI_TimeIntelligenceEnabled`, else whether local date tables exist. |
| `annotation`? | boolean \| null | The annotation's value (absent when the model has none). |
| `template`? | string \| null | The `DateTableTemplate_<guid>` table, if any. |
| `localDateTables` | LocalDateTableOut[] | The date columns with a local date table. |
| `eligibleColumns` | AutoDateColumnOut[] | Date columns turning the option on would give a local date table (Desktop's rules: import tables not marked as date table, date or date/time columns not on the many side of a relationship). |

Examples:

- The option and the local date tables: `{"docId":"d1"}`

### `model.settings.get`

**Model settings.** The model's settings: discourage implicit measures, compatibility level (needed and raisable levels), culture, locale for import and auto date/time.

_agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `discourageImplicitMeasures` | boolean | `discourageImplicitMeasures`: report authoring refuses to summarize a column (only measures in value wells). |
| `hasCalculationGroups` | boolean | Whether the model has a calculation group, which needs `discourageImplicitMeasures` on. |
| `compatibilityLevel`? | integer \| null | The database's `compatibilityLevel` (absent when the file has none). |
| `requiredCompatibilityLevel`? | integer \| null | The lowest level the model's features need (absent when none of the features DashCraft checks is in use). |
| `compatibilityFeatures` | CompatibilityFeatureOut[] | The features that set `requiredCompatibilityLevel`. |
| `raisableCompatibilityLevels` | integer[] | The levels `model.settings.update` accepts: known levels above the current one and not below the required one (empty when the model has no database). |
| `culture`? | string \| null | The model's `culture` (absent when the file has none). |
| `sourceQueryCulture`? | string \| null | The model's `sourceQueryCulture` (Desktop's locale for import). |
| `supportedCultures` | string[] | The culture tags accepted for `culture` and `sourceQueryCulture`. |
| `autoDateTime` | boolean | The auto date/time option (`model.autoDateTime.get`). |

Examples:

- The model's settings: `{"docId":"d1"}`

### `model.enterData.get`

**Read an Enter data table.** Returns the columns, types and rows stored in the query of a table created with Enter data (to edit them again), or says that the table is not one.

_agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The table's name. |

Result:

| Field | Type | Description |
|---|---|---|
| `tableId` | integer |  |
| `name` | string |  |
| `enterData` | boolean | `false` when the table was not created with Enter data (`columns` and `rows` are then empty). |
| `columns` | EnterDataColumnOut[] |  |
| `rows` | string \| null[][] | The rows as stored: one value per column, as text (`null`: blank). |

Examples:

- Read a table: `{"docId":"d1","table":"Targets"}`

### `model.group.get`

**Read a group.** Returns a group or bin column's definition, or a column's distinct values, range and suggested bin size for a new group.

_agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `columnId` (optional) | integer \| null | The column's id (instead of `table` and `column`). |
| `table` (optional) | string \| null | The column's table. |
| `column` (optional) | string \| null | A group column (to edit it) or the column to group. |
| `limit` (optional) | integer \| null | The most distinct values to return (default and maximum 1000). |

Result:

| Field | Type | Description |
|---|---|---|
| `columnId` | integer |  |
| `table` | string |  |
| `name` | string |  |
| `isGroup` | boolean | Whether the column is a group or bin column (then `definition` is set and the values are its grouped column's). |
| `definition`? | GroupDefinitionOut \| null |  |
| `sourceColumn` | string | The column grouped: the group's grouped column, else the column. |
| `sourceDataType` | string | The grouped column's type (`string`, `int64`, `double`, `decimal`, `dateTime`, `boolean`). |
| `canBin` | boolean | Whether the grouped column can have bins (numbers and dates). |
| `loaded` | boolean | Whether the column's data is loaded (`values`, `min`, `max` and the suggested bin size need it). |
| `values` | any[] | The grouped column's distinct values, sorted (BLANK first, as `null`). |
| `truncated` | boolean | Whether there are more distinct values than `values` holds. |
| `min` | any |  |
| `max` | any |  |
| `suggestedBinSize`? | number \| null | The bin size (in `suggestedUnit`) that splits the values into about ten bins (bins only, with loaded data). |
| `suggestedUnit`? | `"year"` \| `"month"` \| `"day"` \| `"hour"` \| `"minute"` \| `"second"` \| `"number"` \| null |  |

Examples:

- Read a group: `{"docId":"d1","table":"Products","column":"Category (groups)"}`
- Values of a column to group: `{"docId":"d1","table":"Products","column":"Category"}`

### `model.calcGroup.get`

**Calculation group.** A calculation group's column, precedence, items (with their expressions, ordinals and format string expressions) and selection expressions.

_agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The calculation group's table name. |

Result:

| Field | Type | Description |
|---|---|---|
| `tableId` | integer |  |
| `name` | string | The table's name. |
| `description`? | string \| null | The table's description. |
| `column`? | string \| null | The column holding the items' names. |
| `precedence` | integer | Higher applies first (outermost) when several groups apply to a measure; unique in the model. |
| `items` | CalcItemOut[] | The items in ordinal order (the group's column sort order; items without an ordinal last). |
| `multipleOrEmptySelectionExpression`? | SelectionExpressionParam \| null | Applied when several items, or none that exists, are selected. |
| `noSelectionExpression`? | SelectionExpressionParam \| null | Applied when the group's column is not filtered. |
| `discourageImplicitMeasures` | boolean | The model's "discourage implicit measures" option (on with a calculation group). |

Examples:

- Time calculations: `{"docId":"d1","table":"Time Calc"}`

### `model.fieldParameter.get`

**Field parameter.** A field parameter's columns and fields in order: display name, table, measure or column, and order.

_agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The field parameter's table name. |

Result:

| Field | Type | Description |
|---|---|---|
| `tableId` | integer |  |
| `name` | string | The table's name. |
| `description`? | string \| null |  |
| `displayColumn` | string | The display column (the one to put on visuals and slicers). |
| `fieldsColumn` | string | The hidden column holding the fields' `NAMEOF` references. |
| `orderColumn`? | string \| null | The hidden order column (absent when the table has none). |
| `fields` | FieldParameterFieldOut[] | The fields in order. |

Examples:

- Sales metric: `{"docId":"d1","table":"Sales Metric"}`

### `model.whatIf.get`

**What-if parameter.** A what-if parameter's column, measure, data type, range, increment, default and value count.

_agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The what-if parameter's table name. |

Result:

| Field | Type | Description |
|---|---|---|
| `tableId` | integer |  |
| `name` | string | The table's name. |
| `description`? | string \| null |  |
| `column` | string | The value column (the one to put on a slicer). |
| `measure`? | string \| null | The measure returning the selected value (absent when the model has none). |
| `measureTable`? | string \| null | The measure's home table. |
| `dataType` | `"whole"` \| `"decimal"` \| `"fixed"` | The data type of a what-if parameter. |
| `minimum` | number |  |
| `maximum` | number |  |
| `increment` | number |  |
| `default`? | number \| null | The measure's value when no single value is selected (absent: blank). |
| `valueCount` | integer | How many values the table holds. |

Examples:

- Discount: `{"docId":"d1","table":"Discount"}`

### `model.dependencies`

**Object dependents.** Lists what refers to a table, column, measure, hierarchy, level or relationship: DAX, relationships, hierarchies, sort-by columns, roles and report fields.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `objectId` (optional) | integer \| null | The object's id (instead of `table`): also a relationship's id from `model.relationships`, or a hierarchy's or level's id. |
| `table` (optional) | string \| null | The table, or the table of `column` / `measure`. |
| `column` (optional) | string \| null | A column of `table`. |
| `measure` (optional) | string \| null | A measure of `table`. |

Result:

| Field | Type | Description |
|---|---|---|
| `objectId` | integer |  |
| `kind` | string | `table`, `column`, `measure`, `hierarchy`, `level` or `relationship`. |
| `table` | string | The table, or the table of the column, measure, hierarchy or level (the from table of a relationship). |
| `name` | string |  |
| `revision` | integer | The document revision the list was computed on. |
| `dependents` | DependentOut[] | What refers to the object: DAX expressions, relationships, hierarchy levels, sort-by columns, role permissions, report, page and visual fields and filters; for a relationship, also the visuals that lose their only filter path without it. |
| `warnings` | string[] | References that cannot be confirmed (DAX that does not parse, ambiguous unqualified names, M queries naming a table). |

Examples:

- What uses a measure: `{"docId":"d1","table":"Orders","measure":"Total Sales"}`
- What uses a column: `{"docId":"d1","table":"Orders","column":"Line Amount"}`

### `report.visual.wells`

**List visual field wells.** Returns the data roles, limits and measure support of a visual type.

_agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `visualType` | string | PBIR `visualType` (e.g. `clusteredColumnChart`, `card`, `slicer`). |

Result:

| Field | Type | Description |
|---|---|---|
| `visualType` | string |  |
| `hasSeriesYExclusion` | boolean |  |
| `wells` | VisualWellOut[] |  |

Examples:

- Clustered column chart wells: `{"visualType":"clusteredColumnChart"}`

### `report.visual.formatCatalog`

**List visual formatting properties.** Returns the Format pane properties of a visual (or visual type): type, default, selector, renderer status, and the visual's current and effective values.

_agent-safe; since 0.5.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | The document; required with `visual`. |
| `report` (optional) | string \| null |  |
| `page` (optional) | string \| null |  |
| `visual` (optional) | string \| null | The visual's name: adds its values, the effective values and the report theme's colors. |
| `visualType` (optional) | string \| null | A PBIR visual type, when no visual is given. |

Result:

| Field | Type | Description |
|---|---|---|
| `visualType` | string |  |
| `visual`? | string \| null | The visual (absent when only `visualType` was given). |
| `supported` | boolean | `false` for visual types outside this slice (no properties). |
| `fonts` | string[] | Font families drawn with a matching bundled font. |
| `themeColors` | ThemeColorOut[] | Theme color swatches (ids for `{"themeColor": id}`). |
| `properties` | FormatPropertyOut[] |  |

Examples:

- Properties of a visual: `{"docId":"d1","page":"1","visual":"f7a9c9413fef68532313"}`
- Properties of a visual type: `{"visualType":"clusteredColumnChart"}`

## Lint

### `doc.lint`

**Lint a document.** Broken-reference and model checks (visual fields, queryRefs, filters, DAX/M, relationships and filter paths, sort-by columns, layout) of the document as edited, as the `lint --json` report.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `minSeverity` (optional) | `"error"` \| `"warning"` \| `"info"` \| null | Leave out findings below this severity (default `info`: all). |
| `disable` (optional) | string[] | Rules to skip, e.g. `["LINT016"]`. |
| `layout` (optional) | boolean \| null | Run the layout rules LINT015/LINT016 (default `true`). |
| `deny` (optional) | `"error"` \| `"warning"` \| `"info"` \| null | `ok` is `false` for findings at or above this severity (default `error`), as `dashcraft lint --deny`. |

Result:

| Field | Type | Description |
|---|---|---|
| `schemaVersion` | integer |  |
| `path` | string | The document path as given. |
| `ok` | boolean | No finding at or above `deny` and no reader error. |
| `summary` | LintSummaryOut | Counts per severity and rule. |
| `findings` | FindingOut[] | Findings sorted by file, location and rule. |
| `readerErrors` | DiagnosticOut[] | Reader errors (checks that could not run). |

Examples:

- All rules: `{"docId":"d1"}`
- Warnings and worse, no overlap rule: `{"docId":"d1","minSeverity":"warning","disable":["LINT016"]}`

### `model.analyze`

**Best Practice Analyzer.** Runs Best Practice Analyzer rules (the 71 built-in rules and rule files) on the model as edited; rules the interpreter cannot evaluate are reported, not skipped.

_agent-safe; since 0.8.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `rules` (optional) | string[] | Rule files (Best Practice Analyzer JSON) to run, read under the path policy. A rule replaces an earlier one (built-in or from an earlier file) with the same id. |
| `includeBuiltIn` (optional) | boolean \| null | Run the 71 built-in rules (default `true`). |
| `minSeverity` (optional) | `"error"` \| `"warning"` \| `"info"` \| null | Run only rules of at least this severity (default `info`: all; rule severities 1, 2 and 3 and above are `info`, `warning` and `error`). |
| `categories` (optional) | string[] | Run only rules of these categories (case-insensitive), e.g. `["Performance"]`. |
| `ruleIds` (optional) | string[] | Run only these rule ids (case-insensitive). |
| `maxFindings` (optional) | integer \| null | Most findings returned (default 10000, at most 100000); the rest are counted in `findingsOmitted`. |
| `failOn` (optional) | `"error"` \| `"warning"` \| `"info"` \| null | `ok` is `false` for findings at or above this severity (default `error`), as `dashcraft analyze --fail-on`. |

Result:

| Field | Type | Description |
|---|---|---|
| `schemaVersion` | integer |  |
| `path` | string | The document path as given. |
| `ok` | boolean | No finding at or above `failOn`. |
| `summary` | AnalyzeSummaryOut | Counts of the analysis. |
| `findings` | BpaFindingOut[] | Findings in rule order, then object order. |
| `findingsOmitted` | integer | Findings left out by `maxFindings`. |
| `rules` | RuleOutcomeOut[] | Every rule run, with its status. |
| `invalidRules` | InvalidRuleOut[] | Rule file entries that could not be read (no ID, too long, not an object). |

Examples:

- Built-in rules: `{"docId":"d1"}`
- Warnings and worse, performance rules only: `{"docId":"d1","minSeverity":"warning","categories":["Performance"]}`
- Own rules instead of the built-in ones: `{"docId":"d1","rules":["rules/team-rules.json"],"includeBuiltIn":false,"failOn":"warning"}`

## Data

### `data.refresh`

**Refresh data.** Loads the data offline (PBIP cache, M partitions with the blob map, embedded PBIX data, calculated objects); per-table rows, time and status.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tables` (optional) | string[] \| null | Tables to refresh (what depends on them is recomputed too). Default: every table. |
| `source` (optional) | `"auto"` \| `"query"` \| `"cache"` \| null | Data source (default: the one given to `doc.open`). |

Result:

| Field | Type | Description |
|---|---|---|
| `ok` | boolean | Every table and calculated column in scope succeeded. |
| `source` | string | The data source used: `auto`, `query` or `cache` (`manual` for CSV loads). |
| `durationMs` | integer |  |
| `summary` | RefreshCounts | Table counts of a refresh (or of the data loaded so far). |
| `tables` | TableRefreshOut[] | Tables in scope, in model order. |
| `derived` | DerivedColumnOut[] | Session derived columns after the run, with their status. |
| `diagnostics` | DiagnosticOut[] | Refresh diagnostics (cycles, decoder notes, CSV conversion warnings). |
| `generation` | integer | The data generation after the run. |

Examples:

- Every table: `{"docId":"d1"}`
- Evaluate the M queries of one table: `{"docId":"d1","tables":["Orders"],"source":"query"}`

### `data.tables`

**Data status.** Loaded rows, columns and last refresh status of every table, the derived columns and the local data cache.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id returned by `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `tables` | DataTableOut[] |  |
| `derived` | DerivedColumnOut[] | Session derived columns. |
| `cache`? | CacheOut \| null |  |
| `generation` | integer | Data generation. |

Examples:

- Status of d1: `{"docId":"d1"}`

### `data.page`

**Table rows.** One page of a table's rows (sorted, SQL-filtered), raw or formatted; loads the data on first use.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | Table name (case-insensitive). |
| `offset` (optional) | integer | First row (0-based, after sorting and filtering). |
| `limit` (optional) | integer | Rows to return (default 100, at most 5000). |
| `sort` (optional) | SortParam \| null |  |
| `filter` (optional) | string \| null | SQL boolean expression over the table's columns, e.g. `"Status" = 'Completed'` (quote names with spaces). |
| `formatted` (optional) | boolean | Cells as text formatted with each column's format string instead of raw values. |
| `blankAsNull` (optional) | boolean | With `formatted`, BLANK cells are `null` instead of `""` (tells an empty text from BLANK). |

Result:

| Field | Type | Description |
|---|---|---|
| `table` | string | Table name (model spelling). |
| `offset` | integer |  |
| `totalRows` | integer | Rows passing the filter. |
| `columns` | ResultColumnOut[] |  |
| `rows` | any[][] | Row-major cells: raw values (numbers, strings, booleans, ISO dates, `null` for BLANK) or formatted text. |

Examples:

- First 20 rows: `{"docId":"d1","table":"Orders","limit":20}`
- Filtered and sorted: `{"docId":"d1","table":"Stores","filter":"\"Region\" = 'West'","sort":{"column":"Store Name"},"formatted":true}`

### `data.columnStats`

**Column statistics.** Rows, blanks, distinct count, min and max of one column, optionally of the rows passing a SQL filter; loads the data on first use.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | Table name (case-insensitive). |
| `column` | string | Column name (case-insensitive). |
| `filter` (optional) | string \| null | SQL boolean expression over the table's columns, as `data.page` takes it: the statistics of the rows passing it (a filtered grid). |

Result:

| Field | Type | Description |
|---|---|---|
| `table` | string | Table name (model spelling). |
| `column` | string | Column name (model spelling). |
| `dataType`? | string \| null |  |
| `rows` | integer | Rows (passing the filter, if any). |
| `count` | integer | Non-blank values. |
| `blanks` | integer |  |
| `distinct` | integer | Distinct non-blank values (text compared case-insensitively). |
| `min` | any | Smallest non-blank value (`null` if none). |
| `max` | any |  |
| `minFormatted` | string |  |
| `maxFormatted` | string |  |

Examples:

- Order status: `{"docId":"d1","table":"Orders","column":"Status"}`
- Stores of one region: `{"docId":"d1","table":"Stores","column":"City","filter":"\"Region\" = 'West'"}`

### `data.loadCsv`

**Load a CSV.** Replaces a table's data with a CSV ("Load CSV manually…") and recomputes what depends on it.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | Table name (case-insensitive). |
| `path` | string | The CSV file. |
| `options` (optional) | CsvParams | CSV reading options. |

Result:

| Field | Type | Description |
|---|---|---|
| `ok` | boolean | Every table and calculated column in scope succeeded. |
| `source` | string | The data source used: `auto`, `query` or `cache` (`manual` for CSV loads). |
| `durationMs` | integer |  |
| `summary` | RefreshCounts | Table counts of a refresh (or of the data loaded so far). |
| `tables` | TableRefreshOut[] | Tables in scope, in model order. |
| `derived` | DerivedColumnOut[] | Session derived columns after the run, with their status. |
| `diagnostics` | DiagnosticOut[] | Refresh diagnostics (cycles, decoder notes, CSV conversion warnings). |
| `generation` | integer | The data generation after the run. |

Examples:

- Orders from a CSV: `{"docId":"d1","table":"Orders","path":"examples/acme-outfitters/data/orders.csv"}`

### `data.inspectXlsx`

**Inspect XLSX workbook.** Lists worksheets, defined Excel tables, columns and row estimates inside an .xlsx workbook.

_agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `path` | string | Path to the `.xlsx` workbook. |

Result:

| Field | Type | Description |
|---|---|---|
| `items` | WorkbookItemOut[] |  |

Examples:

- Inspect a workbook: `{"path":"data/sales.xlsx"}`

### `data.loadXlsx`

**Load an XLSX table.** Replaces a table's data with a sheet or table from an .xlsx workbook and recomputes what depends on it.

_mutates the document, long-running, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | Model table name (case-insensitive). |
| `path` | string | The `.xlsx` workbook file. |
| `options` (optional) | XlsxParams | XLSX reading options. |

Result:

| Field | Type | Description |
|---|---|---|
| `ok` | boolean | Every table and calculated column in scope succeeded. |
| `source` | string | The data source used: `auto`, `query` or `cache` (`manual` for CSV loads). |
| `durationMs` | integer |  |
| `summary` | RefreshCounts | Table counts of a refresh (or of the data loaded so far). |
| `tables` | TableRefreshOut[] | Tables in scope, in model order. |
| `derived` | DerivedColumnOut[] | Session derived columns after the run, with their status. |
| `diagnostics` | DiagnosticOut[] | Refresh diagnostics (cycles, decoder notes, CSV conversion warnings). |
| `generation` | integer | The data generation after the run. |

Examples:

- Load Orders sheet: `{"docId":"d1","table":"Orders","path":"data/sales.xlsx","options":{"item":"Orders"}}`

### `data.addDerivedColumn`

**Add a derived column.** Adds a session-only column (people parsing or a DAX expression), re-applied after every refresh; never saved to the model.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | Table name (case-insensitive). |
| `name` | string | New column name (unique in the table). |
| `kind` | DerivedKindParam | How a derived column is computed. |

Result:

| Field | Type | Description |
|---|---|---|
| `table` | string |  |
| `name` | string |  |
| `kind` | string | `people`, `expression` or `array`. |
| `sourceColumn`? | string \| null | The parsed text column (`people`). |
| `dax`? | string \| null | The DAX expression (`expression`). |
| `dataType` | string | Model data type of the values (`string`, `int64`, …). |
| `active` | boolean | The column is in the table data now. |
| `status` | StatusOut | Outcome of one refresh step. |

Examples:

- Parse a people field: `{"docId":"d1","table":"Customers","name":"Account Managers (parsed)","kind":{"people":{"sourceColumn":"Account Managers"}}}`
- A DAX column: `{"docId":"d1","table":"Orders","name":"Is Completed","kind":{"dax":{"expression":"Orders[Status] = \"Completed\""}}}`

### `data.removeDerivedColumn`

**Remove a derived column.** Removes a session derived column from the table data and the session model.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | Table name (case-insensitive). |
| `name` | string |  |

Result:

| Field | Type | Description |
|---|---|---|
| `table` | string |  |
| `name` | string |  |
| `kind` | string | `people`, `expression` or `array`. |
| `sourceColumn`? | string \| null | The parsed text column (`people`). |
| `dax`? | string \| null | The DAX expression (`expression`). |
| `dataType` | string | Model data type of the values (`string`, `int64`, …). |
| `active` | boolean | The column is in the table data now. |
| `status` | StatusOut | Outcome of one refresh step. |

Examples:

- Remove a parsed column: `{"docId":"d1","table":"Customers","name":"Account Managers (parsed)"}`

### `security.viewAs`

**View as roles.** Views the data as roles and/or a user (row-level security), a perspective or a culture (translated captions; neither is security). None stops it.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `roles` | string[] | Roles whose row filters apply (role names, case-insensitive); a row is visible if any role allows it. Empty with no `userName`, no `customData` and no `perspective`: stop viewing as (all rows again). |
| `userName` (optional) | string \| null | The effective user ("Other user"): what `USERPRINCIPALNAME()` and `USERNAME()` return, for dynamic roles. Without roles it only sets the user. |
| `customData` (optional) | string \| null | What `CUSTOMDATA()` returns. |
| `perspective` (optional) | string \| null | A perspective (name, case-insensitive) whose objects the Data pane lists. It restricts no query and no row: perspectives are not security, as in Analysis Services. |
| `culture` (optional) | string \| null | A culture (name, case-insensitive) whose translated captions the Data pane and the visuals show. It restricts no query and no row. |

Result:

| Field | Type | Description |
|---|---|---|
| `viewAs` | ViewAsOut | The view now in effect. |
| `tables` | VisibleTableOut[] | Visible rows per table, in model order (without the tables object-level security hides). |
| `generation` | integer | Data generation after the change (bumped when the view changed: cached results and renders are stale). |

Examples:

- One role: `{"docId":"d1","roles":["East"]}`
- A dynamic role as a user: `{"docId":"d1","roles":["Managers"],"userName":"ann@contoso.com"}`
- Only a perspective's objects (no row filter): `{"docId":"d1","roles":[],"perspective":"Store sales"}`
- Translated captions of a culture: `{"docId":"d1","roles":[],"culture":"pt-PT"}`
- Stop viewing as: `{"docId":"d1","roles":[]}`

## Dax

### `dax.query`

**Run a DAX query.** Evaluates a DAX query (EVALUATE …) and returns columns and rows per result table; loads the data on first use.

_long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `query` | string | A DAX query: `EVALUATE …`, with `DEFINE` / `ORDER BY`. |
| `maxRows` (optional) | integer | Rows returned per result table (default 1000, at most 5000). |
| `filters` (optional) | ColumnFilterParam[] | Outer filter context (`table[column] IN values`, combined with AND). |
| `formatted` (optional) | boolean | Cells as formatted text instead of raw values. |
| `blankAsNull` (optional) | boolean | With `formatted`, BLANK cells are `null` instead of `""`. |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision` | integer | Semantic document revision captured with the query engine snapshot. |
| `tables` | DaxTableOut[] | One table per `EVALUATE`. |
| `durationMs` | integer |  |

Examples:

- One value: `{"docId":"d1","query":"EVALUATE ROW(\"n\", [Total Sales])"}`
- Grouped, under a filter: `{"docId":"d1","query":"EVALUATE SUMMARIZECOLUMNS(Stores[Region], \"Sales\", [Total Sales])","filters":[{"table":"Stores","column":"Channel","values":["Retail"]}]}`

### `dax.evaluateMeasure`

**Evaluate a measure.** One measure's value (raw and formatted, or ⚠ error with its DAX) under report/page and column filters.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `measure` | string | `Name`, `[Name]` or `Table[Name]`. |
| `report` (optional) | string \| null | Apply this report's report-level filters. |
| `page` (optional) | string \| null | Also apply this page's filters (of `report`, default the first). |
| `filters` (optional) | ColumnFilterParam[] | Extra column filters (AND). |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision` | integer | Semantic document revision captured with the query engine snapshot. |
| `measure` | MeasureValueOut | The value of one measure. |
| `filters` | FilterSpecOut | The filters applied, and those that could not be. |

Examples:

- Unfiltered: `{"docId":"d1","measure":"Total Sales"}`
- Under a report's filters: `{"docId":"d1","measure":"[Margin %]","report":"Stores"}`

### `measures.values`

**Measure values.** Every measure's formatted value under optional report/page filters; failed measures show ⚠ and their DAX.

_long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Evaluate under this report's report-level filters. |
| `page` (optional) | string \| null | Also apply this page's filters. |
| `filters` (optional) | ColumnFilterParam[] | Extra column filters (AND). |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision` | integer | Semantic document revision captured with the query engine snapshot. |
| `ok` | boolean | Every measure evaluated without error. |
| `report`? | string \| null | Report name. |
| `page`? | string \| null | Page display name. |
| `filters` | FilterSpecOut | Filters applied, and those that could not be (Top N, relative date…). |
| `data` | RefreshCounts | What the values were computed on (tables loaded, failed, never loaded). |
| `measures` | MeasureValueOut[] | Every measure, in model order; failures carry `error` and `⚠` in `display`, with their DAX. |

Examples:

- Unfiltered: `{"docId":"d1"}`
- Under the Stores report's filters: `{"docId":"d1","report":"Stores"}`

### `dax.diagnostics`

**Check DAX.** Syntax errors, unknown tables, columns and measures (with a did-you-mean suggestion), wrong argument counts and functions DashCraft cannot evaluate, for a DAX expression or query; no data is loaded.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | Check names against this document's model and report-level measures (`d1`, …). Without it only syntax and functions are checked. |
| `text` | string | The DAX text. |
| `kind` (optional) | `"auto"` \| `"expression"` \| `"query"` | `auto` (default), `expression` or `query`. |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision`? | integer \| null | The document revision whose model names were used (with `docId`). |
| `kind` | `"expression"` \| `"query"` | How the text was checked. |
| `ok` | boolean | No errors (warnings allowed). |
| `diagnostics` | DaxDiagnosticOut[] | In source order, at most 1000. |

Examples:

- A measure against the model: `{"docId":"d1","text":"CALCULATE([Total Sales], Stores[Regoin] = \"West\")"}`
- Syntax only, without a document: `{"text":"EVALUATE ROW(\"n\", 1 +)"}`

### `dax.signatureHelp`

**DAX signature help.** The DAX function call around a cursor: its signature, parameters, return type, description and the parameter the cursor is in; works on text that does not parse yet.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `text` | string | The DAX text. |
| `position` | TextPositionIn | The cursor. |

Result:

| Field | Type | Description |
|---|---|---|
| `signature`? | DaxSignatureOut \| null | Absent outside a call of a known DAX function (or in a comment). |

Examples:

- The cursor after the first comma of IF: `{"text":"IF([Total Sales] > 0, ","position":{"offset":22}}`

### `dax.hover`

**DAX hover.** Describes the DAX function, table, column, measure, variable or keyword at a cursor: signature and description, data type, expression, format string; no data is loaded.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | Describe tables, columns and measures of this document's model and report-level measures (`d1`, …). Without it only functions, keywords, variables and the query's own definitions are described. |
| `text` | string | The DAX text. |
| `position` | TextPositionIn | The cursor. |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision`? | integer \| null | The document revision whose model was used (with `docId`). |
| `hover`? | DaxHoverInfo \| null | Absent when there is nothing to describe at the cursor. |

Examples:

- A measure of the model: `{"docId":"d1","text":"[Total Sales] * 2","position":{"offset":3}}`
- A function, without a document: `{"text":"SUMX(Sales, 1)","position":{"line":1,"column":2}}`

### `dax.complete`

**DAX completion.** The DAX functions, tables, columns, measures, variables and keywords that fit at a cursor, best match first, with the text to insert; works on text that does not parse yet.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | Suggest the tables, columns and measures of this document's model and its report-level measures (`d1`, …). Without it only functions, keywords, variables and the query's own definitions are suggested. |
| `text` | string | The DAX text. |
| `position` | TextPositionIn | The cursor. |
| `maxItems` (optional) | integer | Most items returned, best first (default 100, at most 1000). |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision`? | integer \| null | The document revision whose model was used (with `docId`). |
| `start` | TextPositionOut | Start of the text a chosen item replaces (the name being typed; the cursor when nothing is typed yet). |
| `end` | TextPositionOut | End (exclusive) of the replaced text. |
| `prefix` | string | The typed text the items match (`Tot` in `[Tot`). |
| `items` | DaxCompletionItemOut[] | Best match first: the same name, then names that start with the prefix, then a word that does, then names that contain it. Empty inside a comment, string or number, and after `VAR`. |
| `incomplete` | boolean | More items matched than `maxItems`. |

Examples:

- A measure of the model, inside brackets: `{"docId":"d1","text":"[Tot","position":{"offset":4}}`
- Functions, without a document: `{"text":"SUMX(Sales, SU","position":{"line":1,"column":15},"maxItems":10}`

### `dax.tokens`

**DAX semantic tokens.** What every token of a DAX text is (keyword, function, table, column, measure, variable, parameter, literal, comment) for highlighting, with declarations and unknown names marked.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | Resolve names against this document's model and report-level measures (`d1`, …). Without it names keep their syntactic kind and none is unresolved. |
| `text` | string | The DAX text. |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision`? | integer \| null | The document revision whose model was used (with `docId`). |
| `tokens` | DaxTokenOut[] | In source order, without whitespace and punctuation. |

Examples:

- Names resolved against the model: `{"docId":"d1","text":"VAR x = [Total Sales] RETURN x * 2"}`
- Without a document: `{"text":"EVALUATE TOPN(5, Sales) ORDER BY Sales[Amount] DESC"}`

### `dax.references`

**DAX references.** The symbol at a cursor in a DAX text, where the text declares it and every place it occurs (go to definition, find references); model objects carry their objectId.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | Resolve names against this document's model and report-level measures (`d1`, …), and name model objects by `objectId`. |
| `text` | string | The DAX text. |
| `position` | TextPositionIn | The cursor. |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision`? | integer \| null | The document revision whose model was used (with `docId`). |
| `symbol`? | DaxSymbolOut \| null | Absent when the cursor is not on a name (a keyword, literal, comment or operator). |
| `definition`? | DaxRangeOut \| null | Where the text declares the symbol (a `VAR`, a function parameter, a query `DEFINE`); absent for model objects and DAX functions. |
| `references` | DaxReferenceOut[] | Every occurrence in source order, the declaration included. |

Examples:

- A measure of the model: `{"docId":"d1","text":"[Total Sales] / CALCULATE([Total Sales], ALL(Stores))","position":{"offset":3}}`
- A variable, without a document: `{"text":"VAR x = 1 RETURN x + x","position":{"line":1,"column":5}}`

### `dax.format`

**Format DAX.** Lays out a DAX expression or query within a line width, keeping comments and meaning (only whitespace and keyword/function case change); idempotent, no data is loaded.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `text` | string | The DAX text. |
| `kind` (optional) | `"auto"` \| `"expression"` \| `"query"` | `auto` (default), `expression` or `query`. |
| `maxWidth` (optional) | integer | Preferred maximum line length in characters (default 80, at most 10000). Only a single long token, comment or unbreakable run makes a line longer. |
| `indentWidth` (optional) | integer | Spaces per indentation level (default 4, at most 16), or the width a tab counts for with `useTabs`. |
| `useTabs` (optional) | boolean | Indent with tabs instead of spaces. |
| `keywordCase` (optional) | `"upper"` \| `"lower"` \| `"keep"` | Case of keywords (`VAR`, `RETURN`, `IN`, `TRUE`, `EVALUATE`, `DESC`, parameter types, …): `upper` (default), `lower` or `keep`. |
| `functionCase` (optional) | `"upper"` \| `"lower"` \| `"keep"` | Case of built-in function names: `upper` (default), `lower` or `keep`. User-defined functions, tables, columns, measures and variables always keep their spelling. |

Result:

| Field | Type | Description |
|---|---|---|
| `kind` | `"expression"` \| `"query"` | How the text was parsed. |
| `ok` | boolean | The text parses (else `text` is the input unchanged and `diagnostic` says why). |
| `text` | string | The formatted text: `\n` line breaks, no trailing line break. |
| `changed` | boolean | `text` differs from the input. |
| `diagnostic`? | DaxDiagnosticOut \| null | The syntax error when `ok` is false. |

Examples:

- A measure: `{"text":"calculate(sum(Sales[Amount]),filter(all(Stores),Stores[Region]=\"West\"))"}`
- A query, narrow, lower-case keywords: `{"text":"EVALUATE SUMMARIZECOLUMNS(Stores[Region], \"Sales\", [Total Sales]) ORDER BY Stores[Region]","maxWidth":40,"keywordCase":"lower"}`

## M

### `m.diagnostics`

**Check M.** Syntax errors, unknown names, wrong argument counts and unsupported names in an M query or section, with Power BI Desktop's messages.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | Check names against this document's queries and parameters (`d1`, …). Without it, a plain name that is not in the standard library may be another query and is not reported. |
| `text` | string | The M text: a query (`let … in …`, any expression) or a section document (`section Section1; …`). |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision`? | integer \| null | The document revision whose names were used (with `docId`). |
| `ok` | boolean | No errors (warnings allowed). |
| `diagnostics` | MDiagnosticOut[] | In source order, at most 1000. |

Examples:

- A query against the model: `{"docId":"d1","text":"let Source = Table.RowCnt(Orders) in Source"}`
- Without a document: `{"text":"let a = Text.Upper() in a"}`

### `m.hover`

**M hover.** Describes the M name at a cursor as Power BI Desktop binds it: step, parameter or field of the text, query, parameter or table of the model, library name or keyword.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | Describe this document's queries, parameters and tables (`d1`, …). Without it only the text's own names, the library and keywords are described. |
| `text` | string | The M text: a query or a section document. |
| `position` | TextPositionIn | The cursor. |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision`? | integer \| null | The document revision whose queries were used (with `docId`). |
| `hover`? | MHoverInfo \| null | Absent when there is nothing to describe at the cursor. |

Examples:

- A query parameter of the model: `{"docId":"d1","text":"Web.Contents(StorageContainerUrl)","position":{"offset":15}}`
- A library function, without a document: `{"text":"Table.RowCount(Source)","position":{"line":1,"column":3}}`

### `m.signatureHelp`

**M signature help.** The M function call around a cursor: library function, #date-style constructor, function step or function query, its parameters and the one the cursor is in; works on unparsed text.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | Resolve calls of this document's function queries (`d1`, …). |
| `text` | string | The M text: a query or a section document. |
| `position` | TextPositionIn | The cursor. |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision`? | integer \| null | The document revision whose queries were used (with `docId`). |
| `signature`? | MSignatureOut \| null | Absent outside a call of a known function, or in a comment. |

Examples:

- The second argument of Table.AddColumn: `{"text":"Table.AddColumn(Source, ","position":{"offset":24}}`
- A function query of the model: `{"docId":"d1","text":"fnCleanKey(","position":{"line":1,"column":12}}`

### `m.complete`

**M completion.** The M names that fit at a cursor, best match first, with the text to insert: steps and parameters in scope, the model's queries, keywords, library names, or types after as.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | Suggest this document's queries, parameters and tables (`d1`, …). Without it only the text's own names, the library and keywords are suggested. |
| `text` | string | The M text: a query or a section document. |
| `position` | TextPositionIn | The cursor. |
| `maxItems` (optional) | integer | Most items returned, best first (default 100, at most 1000). |

Result:

| Field | Type | Description |
|---|---|---|
| `documentRevision`? | integer \| null | The document revision whose queries were used (with `docId`). |
| `start` | TextPositionOut | Start of the text a chosen item replaces (the name being typed, a whole `#"…"` inside one; the cursor when nothing is typed yet). |
| `end` | TextPositionOut | End (exclusive) of the replaced text. |
| `prefix` | string | The typed text the items match (`Sou`, `Changed` in `#"Changed`). |
| `items` | MCompletionItemOut[] | Best match first: the same name, then names that start with the prefix, then a word that does, then names that contain it; among equals the text's names, then the model's, then keywords and the library. Empty in a comment, text or number, where a step or field name is written, and in `[…]` field access. |
| `incomplete` | boolean | More items matched than `maxItems`. |

Examples:

- A query of the model: `{"docId":"d1","text":"let Source = Ord","position":{"offset":16}}`
- Library functions, without a document: `{"text":"Table.Sel","position":{"line":1,"column":10},"maxItems":10}`

### `m.format`

**Format M.** Lays out an M query or section within a line width, one let step per line, keeping comments and meaning (only whitespace changes); idempotent, nothing is evaluated.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `text` | string | The M text: a query (`let … in …`, any expression) or a section document (`section Section1; …`). |
| `maxWidth` (optional) | integer | Preferred maximum line length in characters (default 100, at most 10000). Only a single long token, comment or unbreakable run makes a line longer. |
| `indentWidth` (optional) | integer | Spaces per indentation level (default 4, at most 16), or the width a tab counts for with `useTabs`. |
| `useTabs` (optional) | boolean | Indent with tabs instead of spaces. |

Result:

| Field | Type | Description |
|---|---|---|
| `ok` | boolean | The text parses (else `text` is the input unchanged and `diagnostic` says why). |
| `text` | string | The formatted text: `\n` line breaks, no trailing line break. |
| `changed` | boolean | `text` differs from the input. |
| `diagnostic`? | MDiagnosticOut \| null | The syntax error when `ok` is false, with Power BI Desktop's message. |

Examples:

- A query: `{"text":"let Source = Csv.Document(File.Contents(\"orders.csv\"),[Delimiter=\",\"]), Rows = Table.RowCount(Source) in Rows"}`
- Narrow, two-space indentation: `{"text":"Table.SelectRows(Orders, each [Quantity] > 1 and [Channel] = \"Online\")","maxWidth":40,"indentWidth":2}`

### `m.preview`

**Preview M steps.** Extracts ordered let steps from an M query and evaluates the selected step to a bounded table or value preview.

_long-running, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` (optional) | string \| null | Optional open document (`d1`, …) supplying shared queries, parameters, and blob resolver. |
| `text` | string | Power Query M text to inspect and preview. |
| `stepIndex` (optional) | integer \| null | Zero-based step index to evaluate (defaults to the final step). |
| `maxRows` (optional) | integer \| null | Maximum rows or list items to materialize (default 100, maximum 1000). |

Result:

| Field | Type | Description |
|---|---|---|
| `stepIndex` | integer |  |
| `stepName` | string |  |
| `formula` | string |  |
| `steps` | MQueryStepOut[] |  |
| `resultKind` | string | `table`, `scalar`, `record`, `list`, `function`, `binary`, or `other`. |
| `columns`? | MPreviewColumnOut[] |  |
| `rows`? | any[][] |  |
| `totalRows`? | integer \| null |  |
| `truncated` | boolean |  |
| `cellErrors`? | MPreviewCellErrorOut[] |  |
| `scalar`? | any |  |
| `fields`? | MPreviewFieldOut[] \| null |  |
| `items`? | string[] \| null |  |
| `summary`? | string \| null |  |

Examples:

- Preview steps of a query: `{"text":"let Source = #table({\"A\"}, {{1}, {2}}), Doubled = Table.AddColumn(Source, \"B\", each [A] * 2) in Doubled","stepIndex":0}`

## TMDL

### `tmdl.diagnostics`

**Check TMDL.** What Microsoft's TMDL reader rejects in TMDL files: unknown keywords, wrong forms and values, levels, duplicates and unresolved references, with the closest name.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `files` | TmdlFileIn[] | The files to check: a whole `definition` folder (references between files are then resolved) or single files (only their own structure and values are checked). |

Result:

| Field | Type | Description |
|---|---|---|
| `ok` | boolean | No errors (warnings allowed). |
| `diagnostics` | TmdlDiagnosticOut[] | By file (in input order), then position; at most 1000. |

Examples:

- One table file: `{"files":[{"path":"tables/Stores.tmdl","text":"table Stores\n\tcolumn Region\n\t\tdataTyp: string\n"}]}`
- A model folder: `{"files":[{"path":"model.tmdl","text":"model Model\n\tculture: en-US\n"},{"path":"tables/Stores.tmdl","text":"table Stores\n\tcolumn Region\n\t\tdataType: string\n\t\tsortByColumn: Regions\n"}]}`

### `tmdl.complete`

**TMDL completion.** The TMDL keywords, values and object names that fit at a cursor, as Microsoft's TMDL reader accepts them there, best match first, with the text to insert.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `text` | string | The TMDL text being edited. |
| `position` | TextPositionIn | The cursor. |
| `path` (optional) | string \| null | The text's path relative to the `definition` folder; the file of `files` with this path is replaced by `text`. |
| `files` (optional) | TmdlFileIn[] | The other files of the model's `definition` folder: their tables, columns, measures and other objects are suggested where a reference names one, and their `database` sets the compatibility level. |
| `maxItems` (optional) | integer | Most items returned, best first (default 100, at most 1000). |

Result:

| Field | Type | Description |
|---|---|---|
| `start` | TextPositionOut | Start of the word a chosen item replaces (the cursor when nothing is typed yet). |
| `end` | TextPositionOut | End (exclusive) of the replaced word. |
| `prefix` | string | The typed text the items match. |
| `items` | TmdlCompletionItemOut[] | Best match first: the same word, then words that start with the prefix, then a word part that does, then words that contain it. Keywords are those of the object the line belongs to, accepted at the database's compatibility level, without properties already set or properties after a child object; after `keyword:` the values of its type; after a reference keyword the objects it may name. Empty inside expressions. |
| `incomplete` | boolean | More items matched than `maxItems`. |

Examples:

- The properties of a column: `{"text":"table Stores\n\tcolumn Region\n\t\tdata","position":{"line":3,"column":7}}`
- A column of another file: `{"text":"table Stores\n\tcolumn Region\n\t\tsortByColumn: ","position":{"line":3,"column":17},"path":"tables/Stores.tmdl","files":[{"path":"tables/Stores.tmdl","text":""},{"path":"tables/More.tmdl","text":"table Stores\n\tcolumn 'Region Order'\n"}]}`

### `tmdl.hover`

**TMDL hover.** Describes the TMDL word at a cursor: a keyword's forms, value and level, an enumeration value, or the object a reference names and where it is declared.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `text` | string | The TMDL text. |
| `position` | TextPositionIn | The cursor. |
| `path` (optional) | string \| null | The text's path relative to the `definition` folder; the file of `files` with this path is replaced by `text`. |
| `files` (optional) | TmdlFileIn[] | The other files of the model's `definition` folder, where referenced objects are declared. |

Result:

| Field | Type | Description |
|---|---|---|
| `hover`? | TmdlHoverInfo \| null | Absent when there is nothing to describe at the cursor. |

Examples:

- A property keyword: `{"text":"table Stores\n\tcolumn Region\n\t\tsummarizeBy: none\n","position":{"line":3,"column":5}}`
- A column of another file: `{"text":"relationship r1\n\tfromColumn: Orders.Store\n","position":{"line":2,"column":22},"files":[{"path":"tables/Orders.tmdl","text":"table Orders\n\tcolumn Store\n"}]}`

### `tmdl.format`

**Format TMDL.** Lays out a TMDL file as Power BI Desktop writes it: indentation, spacing, blank lines, expression blocks; only white space changes, checked by reading the result back.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `text` | string | One `.tmdl` file's text. |
| `indentWidth` (optional) | integer \| null | Indent with this many spaces per level (1 to 16); absent: with tabs, as Power BI Desktop does. |
| `lineEnding` (optional) | `"lf"` \| `"crlf"` \| null | The line ending of every line; absent: the text's first one (`lf` when it has none). |

Result:

| Field | Type | Description |
|---|---|---|
| `ok` | boolean | The text parses (else `text` is the input unchanged and `diagnostic` says why). |
| `text` | string | The formatted text; every line ends with a line ending. |
| `changed` | boolean | `text` differs from the input. |
| `diagnostic`? | TmdlDiagnosticOut \| null | The syntax error (`TMDL110`) when `ok` is false. |

Examples:

- A table file: `{"text":"table Stores\n  lineageTag:s1\n  column  Region\n    dataType :string\n  measure Count=COUNTROWS(Stores)\n"}`
- Two-space indentation, CRLF: `{"text":"table Stores\n\tcolumn Region\n\t\tdataType: string\n","indentWidth":2,"lineEnding":"crlf"}`

## Render

### `render.page`

**Render a page.** Renders a report page to SVG or PNG (inline, base64 for PNG, or to outputPath) with per-visual status; loads the data on first use.

_long-running, agent-safe, writes files; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report (default: the first). |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name (default: the active page). |
| `format` (optional) | `"svg"` \| `"png"` | `svg` (default) or `png`. |
| `scale` (optional) | number \| null | PNG pixels per page unit (default 1; greater than 0, at most 16). |
| `slicers` (optional) | SlicerParam[] | Slicer selections replacing the saved ones. |
| `outputPath` (optional) | string \| null | Write the output to this file instead of returning it inline. |
| `overwrite` (optional) | boolean | Replace an existing `outputPath`. |

Result:

| Field | Type | Description |
|---|---|---|
| `ok` | boolean | No visual failed and the data loaded. |
| `report` | string |  |
| `page` | RenderedPageInfo | The rendered page. |
| `visual`? | string \| null | The rendered visual (`render.visual`). |
| `format` | `"svg"` \| `"png"` | `svg` or `png`. |
| `svg`? | string \| null | The SVG document (inline SVG renders). |
| `pngBase64`? | string \| null | The PNG, base64 (inline PNG renders). |
| `outputPath`? | string \| null | The written file (with `outputPath`). |
| `bytes` | integer | Size of the SVG or PNG in bytes. |
| `pixelWidth`? | integer \| null | PNG size in pixels. |
| `pixelHeight`? | integer \| null |  |
| `summary` | VisualCounts | Visual counts of a render. |
| `visuals` | VisualStatusOut[] | Every visual of the page (or the one visual), in page order. |
| `slicers` | SlicerOut[] | Slicer selections applied. |
| `data`? | RefreshCounts \| null | What the data looked like (failed or never-loaded tables). |
| `durationMs` | integer | Query + render + encode wall time. |

Examples:

- Active page as SVG: `{"docId":"d1"}`
- A page as PNG with a slicer selection: `{"docId":"d1","report":"Overview","page":"1","format":"png","scale":1,"slicers":[{"field":"Region","values":["West"]}]}`
- To a file: `{"docId":"d1","report":"Stores","format":"png","scale":2,"outputPath":"target/tmp/stores.png","overwrite":true}`

### `render.visual`

**Render a visual.** Renders one visual of a page, cropped to its container, to SVG or PNG (with the page's filters, slicers and interactions).

_long-running, agent-safe, writes files; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` | string | The visual's name (see `report.visuals`). |
| `format` (optional) | `"svg"` \| `"png"` | Output format. |
| `scale` (optional) | number \| null |  |
| `slicers` (optional) | SlicerParam[] |  |
| `outputPath` (optional) | string \| null |  |
| `overwrite` (optional) | boolean |  |

Result:

| Field | Type | Description |
|---|---|---|
| `ok` | boolean | No visual failed and the data loaded. |
| `report` | string |  |
| `page` | RenderedPageInfo | The rendered page. |
| `visual`? | string \| null | The rendered visual (`render.visual`). |
| `format` | `"svg"` \| `"png"` | `svg` or `png`. |
| `svg`? | string \| null | The SVG document (inline SVG renders). |
| `pngBase64`? | string \| null | The PNG, base64 (inline PNG renders). |
| `outputPath`? | string \| null | The written file (with `outputPath`). |
| `bytes` | integer | Size of the SVG or PNG in bytes. |
| `pixelWidth`? | integer \| null | PNG size in pixels. |
| `pixelHeight`? | integer \| null |  |
| `summary` | VisualCounts | Visual counts of a render. |
| `visuals` | VisualStatusOut[] | Every visual of the page (or the one visual), in page order. |
| `slicers` | SlicerOut[] | Slicer selections applied. |
| `data`? | RefreshCounts \| null | What the data looked like (failed or never-loaded tables). |
| `durationMs` | integer | Query + render + encode wall time. |

Examples:

- One visual as PNG: `{"docId":"d1","page":"1","visual":"f7a9c9413fef68532313","format":"png","scale":2}`

## Canvas

### `canvas.render`

**Render the canvas.** Renders a page with its current interaction state: SVG, hit regions, visuals, slicer/cross-filter selections and effective filters.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `viewport` (optional) | ViewportParam \| null | Fit the page into this viewport (kept for later renders). |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Active page: `{"docId":"d1"}`
- Fit a viewport: `{"docId":"d1","report":"Stores","viewport":{"width":1280,"height":720}}`

### `canvas.click`

**Click on the canvas.** Applies a click on a hit region (slicer item, data point, button, dropdown) and returns the re-rendered page and any button action.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `hitId` (optional) | string \| null | A hit id from the last render (`hitRegions[].id`); `null` clicks the empty canvas (clears the cross-filter, closes dropdowns). |
| `ctrl` (optional) | boolean | Ctrl (⌘) held: add to / remove from the selection. |
| `shift` (optional) | boolean |  |
| `renderUnchanged` (optional) | boolean | Return the page even when nothing changed (default `true`). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean | The interaction or view state changed. |
| `page` | CanvasPageOut \| null | The re-rendered page (also when unchanged, unless `renderUnchanged` is `false`). |
| `action`? | CanvasAction \| null | What a clicked button asks the caller to do. |

Examples:

- Select a slicer item: `{"docId":"d1","hitId":"9a5c3f0e1b|slicerItem|1"}`
- Ctrl+click a bar: `{"docId":"d1","page":"1","hitId":"1f2e3d|dataPoint|0|2","ctrl":true}`

### `canvas.scroll`

**Scroll a visual.** Scrolls a table, matrix, slicer or card by a delta (clamped to its range) and returns the re-rendered page.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` | string | The table, matrix or slicer to scroll. |
| `dx` (optional) | number | Horizontal delta in page units. |
| `dy` (optional) | number | Vertical delta in page units (positive scrolls down). |
| `renderUnchanged` (optional) | boolean | Return the page even when nothing changed (default `true`). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean | The interaction or view state changed. |
| `page` | CanvasPageOut \| null | The re-rendered page (also when unchanged, unless `renderUnchanged` is `false`). |
| `action`? | CanvasAction \| null | What a clicked button asks the caller to do. |

Examples:

- Scroll a table down: `{"docId":"d1","page":"1","visual":"a1b2c3","dy":200}`

### `canvas.setSlicer`

**Set a slicer.** Replaces a slicer's selection by value (no hit ids needed) and returns the re-rendered page.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` (optional) | string \| null | The slicer's visual name… |
| `field` (optional) | string \| null | …or its field (display name, column, `Table[Column]`). |
| `values` (optional) | any[] | Values to select (`null` = BLANK); empty without `invert` selects all. |
| `invert` (optional) | boolean | Select everything except `values`. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Only the West region: `{"docId":"d1","field":"Region","values":["West"]}`
- Clear a slicer: `{"docId":"d1","field":"Region","values":[]}`

### `canvas.setRange`

**Set a range slicer.** Filters a numeric or date range slicer to a lower and/or upper bound (a date includes the whole day), or a single value slider to the value `low`, and returns the re-rendered page.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` (optional) | string \| null | The slicer's visual name… |
| `field` (optional) | string \| null | …or its field (display name, column, `Table[Column]`). |
| `low` (optional) | RangeBound \| null | Lower bound (inclusive): a number, or for dates `YYYY-MM-DD` or an OADate day number. Absent: open. |
| `high` (optional) | RangeBound \| null | Upper bound (inclusive; a date includes the whole day). Absent: open. Both absent clear the slicer. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Orders in the first quarter of 2025: `{"docId":"d1","field":"Date","low":"2025-01-01","high":"2025-03-31"}`
- Quantity of at least 5: `{"docId":"d1","field":"Quantity","low":5}`

### `canvas.setRelativeDate`

**Set a relative date slicer.** Filters a date slicer to a relative period ("Last 3 months", "This year", "Next 2 hours") of the session clock and returns the re-rendered page.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` (optional) | string \| null | The slicer's visual name… |
| `field` (optional) | string \| null | …or its field (display name, column, `Table[Column]`). |
| `anchor` (optional) | `"last"` \| `"next"` \| `"this"` \| null | `last`, `next` or `this`; absent clears the slicer. |
| `duration` (optional) | integer | Number of periods (not for `this`). Default 1. |
| `period` (optional) | `"minutes"` \| `"hours"` \| `"days"` \| `"weeks"` \| `"calendarWeeks"` \| `"months"` \| `"calendarMonths"` \| `"years"` \| `"calendarYears"` | `minutes`, `hours`, `days`, `weeks`, `calendarWeeks`, `months`, `calendarMonths`, `years` or `calendarYears`. Default `days`. |
| `includeToday` (optional) | boolean | Count today as one of the days (non-calendar date periods). Default `true`. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- The last 3 calendar months: `{"docId":"d1","field":"Date","anchor":"last","duration":3,"period":"calendarMonths"}`
- Clear a relative slicer: `{"docId":"d1","field":"Date"}`

### `canvas.focus`

**Focus mode.** Shows one visual filling the page (focus mode), optionally with its data as a table below it; without a visual goes back to the report.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` (optional) | string \| null | The visual to show in focus mode; absent: back to the report. |
| `showAsTable` (optional) | boolean | Also show the visual's data as a table below it ("Show as a table"). |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Focus on a visual: `{"docId":"d1","visual":"9a5c3f0e1b"}`
- Back to the report: `{"docId":"d1"}`

### `canvas.showAsTable`

**Show as a table.** Shows a visual with its data as a table below it, filling the page (focus mode); without a visual goes back to the report.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` (optional) | string \| null | The visual's name; absent: ends the mode. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- A chart's data as a table: `{"docId":"d1","visual":"9a5c3f0e1b"}`

### `canvas.setSpotlight`

**Spotlight.** Spotlights a visual (the other visuals fade); without a visual ends the spotlight.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` (optional) | string \| null | The visual's name; absent: ends the mode. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Spotlight a visual: `{"docId":"d1","visual":"9a5c3f0e1b"}`
- End the spotlight: `{"docId":"d1"}`

### `canvas.sortVisual`

**Sort a visual.** Sorts a visual by one of its fields (the header's "Sort axis"), changes the sort direction or restores the saved sort.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` | string | The visual's name. |
| `field` (optional) | string \| null | Field to sort by: `queryRef`, display name or `Table[Column]`; absent: `direction` applies to the current sort, or (without `direction`) the saved sort returns. |
| `direction` (optional) | `"ascending"` \| `"descending"` \| null | Default: descending for values, ascending for categories. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Sort by a measure: `{"docId":"d1","visual":"9a5c3f0e1b","field":"Sales.Total Sales"}`
- Ascending: `{"docId":"d1","visual":"9a5c3f0e1b","direction":"ascending"}`

### `canvas.clearSelections`

**Clear selections.** Clears a slicer's selection ("Clear selections") or the page's cross-filter, and returns the re-rendered page.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` (optional) | string \| null | A slicer (clears its selection) or the cross-filter source; absent: clears the cross-filter and closes the dropdowns. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Clear the cross-filter: `{"docId":"d1"}`
- Clear one slicer: `{"docId":"d1","visual":"9a5c3f0e1b"}`

### `canvas.applySlicers`

**Apply slicers.** Applies pending slicer selections (made while the page has an "Apply all slicers" button or the report adds an Apply button to slicers), and returns the re-rendered page.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` (optional) | string \| null | The slicer whose pending selection to apply (its Apply button); absent: every slicer of the page ("Apply all slicers"). |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Apply every pending slicer: `{"docId":"d1"}`
- Apply one slicer: `{"docId":"d1","visual":"9a5c3f0e1b"}`

### `canvas.setSlicerSearch`

**Search a slicer.** Filters a slicer's list (or open dropdown) by a search text and returns the re-rendered page.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` | string | The slicer. |
| `text` | string | Search text (at most 256 characters; empty clears it). |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Search: `{"docId":"d1","visual":"9a5c3f0e1b","text":"crit"}`

### `canvas.toggleMatrixRow`

**Expand/collapse a row.** Expands or collapses the matrix row of a cell hit, or the row of a slicer over several fields, and returns the re-rendered page.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `hitId` | string | A hit id from the last render. |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Toggle a row: `{"docId":"d1","hitId":"4e5f6a|dataPoint|0|3"}`

### `canvas.closePopups`

**Close dropdowns.** Closes the open slicer dropdowns of a page.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `renderUnchanged` (optional) | boolean | Return the page even when nothing changed (default `true`). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean | The interaction or view state changed. |
| `page` | CanvasPageOut \| null | The re-rendered page (also when unchanged, unless `renderUnchanged` is `false`). |
| `action`? | CanvasAction \| null | What a clicked button asks the caller to do. |

Examples:

- Close: `{"docId":"d1","renderUnchanged":false}`

### `canvas.reset`

**Reset to default.** Back to the report's saved slicer selections, no cross-filter, scroll and dropdowns reset; returns the re-rendered page.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report (default: the first). |
| `page` (optional) | string \| null | Page (default: the active page). |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Reset the active page: `{"docId":"d1"}`

### `canvas.applyBookmark`

**Apply a bookmark.** Applies a report bookmark to the canvas (page, slicers, filters, visibility, sort, drill and spotlight; all or only its target visuals) and renders the page it shows; lists the parts not applied yet.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `bookmark` | string | Bookmark: internal name, else display name (case-insensitive); see `report.bookmarks`. |
| `page` (optional) | string \| null | The page shown now, rendered when the bookmark does not change the page (internal name, display name, 1-based index or a unique part). Default: the active page. |

Result:

| Field | Type | Description |
|---|---|---|
| `bookmark` | string | Internal name of the bookmark. |
| `displayName` | string |  |
| `navigated` | boolean | The bookmark shows another page than `page` (`rendered.page`). |
| `changedPages` | string[] | Pages whose slicer or cross-filter state the bookmark changed (internal names). |
| `notApplied` | string[] | Parts of the bookmark DashCraft does not apply yet (Top N filter changes, focus mode, matrix expansion, cross-highlights, formatting, …). |
| `rendered` | CanvasPageOut | The page the bookmark shows (else `page`), rendered. |

Examples:

- By display name: `{"docId":"d1","report":"Stores","bookmark":"West region"}`
- Keep the current page: `{"docId":"d1","report":"Stores","bookmark":"831d0f1adb1c9f2ed1d0","page":"Store Performance"}`

### `canvas.tooltip`

**Data point tooltip.** The hover tooltip (category, series, values) of a data point hit, from the last render.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `hitId` | string | A hit id from the last render. |

Result:

| Field | Type | Description |
|---|---|---|
| `lines` | TooltipLineOut[] | Label/value lines; empty when the hit has no tooltip. |

Examples:

- A bar's tooltip: `{"docId":"d1","hitId":"1f2e3d|dataPoint|0|2"}`

### `canvas.tooltipPage`

**Report-page tooltip.** Renders the report-page tooltip of a data point hit, filtered by the point and the page's filters and slicers.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `hitId` | string | A hit id from the last render. |

Result:

| Field | Type | Description |
|---|---|---|
| `tooltip`? | TooltipPageOut \| null | The rendered report-page tooltip; absent when the visual shows none for this hit. |

Examples:

- Hover a column: `{"docId":"d1","report":"Stores","page":"Store Performance","hitId":"1f2e3d|dataPoint|0|2"}`

### `canvas.contextMenu`

**Data point context menu.** What a data point's context menu can copy ("Copy value", "Copy selection"), from the last render.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `hitId` | string | A hit id from the last render. |

Result:

| Field | Type | Description |
|---|---|---|
| `visual` | string | The visual (a data table's source visual). |
| `copyValue`? | string \| null | "Copy value": the value under the pointer. |
| `copySelection`? | string \| null | "Copy selection": the point's fields and values as tab-separated header and value rows. |

Examples:

- A table cell: `{"docId":"d1","hitId":"1f2e3d|dataPoint|1|4"}`

### `canvas.drill`

**Drill down or up.** Drills a visual with several axis (or matrix row) fields: down on a data point, up, to the next level or expanded one level; returns the re-rendered page.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report (default: the first). |
| `page` (optional) | string \| null | Page (default: the active page). |
| `visual` (optional) | string \| null | Visual: internal name or title (default: the visual of `hitId`). |
| `action` | `"down"` \| `"up"` \| `"next"` \| `"expand"` | What `canvas.drill` does. |
| `hitId` (optional) | string \| null | A data point hit id from the last render (required for `down`). |

Result:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` | string | Report name. |
| `page` | string | Page internal name. |
| `pageDisplayName` | string |  |
| `generation` | integer | Render number of this page (increasing): drop older responses. |
| `documentRevision` | integer | The semantic document revision the report, the page and its data were read at (one revision, even while edits commit). |
| `svg` | string | The page as a standalone SVG document (deterministic; `data-hit` attributes on interactive groups). |
| `overlaySvg` | string \| null | Open slicer dropdown popups, drawn above the page; `null` when none is open. |
| `width` | number |  |
| `height` | number |  |
| `hitRegions` | HitRegionOut[] | Hit regions in paint order (hit-test from the end). |
| `overlayHitRegions` | HitRegionOut[] | Hit regions of the overlay (above every page region). |
| `visuals` | CanvasVisualOut[] | Every visual of the page (hidden ones included), in page order. |
| `interactions` | CanvasInteractionOut[] |  |
| `selections` | SelectionOut[] | Slicer selections and the cross-filter. |
| `effectiveFilters` | FilterSpecOut | Report + page filters + selections as a filter spec (what cards are evaluated in, ignoring per-visual interactions). |
| `isDefault` | boolean | The state equals the report's saved state. |
| `warnings` | string[] | Unreadable saved slicer selections. |
| `durationMs` | integer | Query + render wall time. |
| `focus`? | FocusOut \| null | The visual in focus mode (`canvas.focus`). |
| `spotlight`? | string \| null | The spotlighted visual (`canvas.setSpotlight`, bookmarks). |

Examples:

- Drill down on a column: `{"docId":"d1","action":"down","hitId":"1f2e3d|dataPoint|0|2"}`
- Drill up: `{"docId":"d1","visual":"1f2e3d","action":"up"}`

### `canvas.drillthroughTargets`

**Drillthrough targets.** The drillthrough pages a data point hit can drill through to (the "Drill through" menu).

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `hitId` | string | A hit id from the last render. |

Result:

| Field | Type | Description |
|---|---|---|
| `targets` | DrillthroughTargetOut[] | Pages whose drillthrough fields the data point all has, in page order; empty for other hits. |

Examples:

- A bar's drillthrough pages: `{"docId":"d1","hitId":"1f2e3d|dataPoint|0|2"}`

### `canvas.drillthrough`

**Drill through.** Drills through from a data point (or the page's selection) to a drillthrough page (also of another report): filters it on the point's values, keeps the source's filters if set and renders it.

_mutates the document, long-running, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | The source page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `hitId` (optional) | string \| null | A data point hit id from the last render of the source page. Default: the page's selected data points. |
| `target` | string | The drillthrough page (see `canvas.drillthroughTargets`). |
| `targetReport` (optional) | string \| null | The report of the drillthrough page, for a cross-report drillthrough (`report` of the target). Default: the source's report. |

Result:

| Field | Type | Description |
|---|---|---|
| `page` | string | Internal name of the drillthrough page. |
| `displayName` | string |  |
| `report`? | string \| null | The report of the drillthrough page, when it is another report. |
| `notApplied` | string[] | Parts of the source's filter context not kept (Top N filters, …). |
| `rendered` | CanvasPageOut | The drillthrough page, filtered and rendered. |

Examples:

- From a bar: `{"docId":"d1","hitId":"1f2e3d|dataPoint|0|2","target":"Store details"}`
- From the selection: `{"docId":"d1","page":"Overview","target":"Store details"}`
- To another report: `{"docId":"d1","report":"Overview","hitId":"1f2e3d|dataPoint|0|2","target":"Store Detail","targetReport":"Stores"}`

### `canvas.state`

**Canvas state.** The page's current interaction state (slicer selections, cross-filter) and view state, as JSON.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report (default: the first). |
| `page` (optional) | string \| null | Page (default: the active page). |

Result:

| Field | Type | Description |
|---|---|---|
| `interaction` | any | Slicer selections and selected data points (`InteractionState`). |
| `view` | any | Scroll, expansion and dropdown state per visual (`PageViewState`). |
| `isDefault` | boolean | The interaction state equals the report's saved state. |

Examples:

- State of the active page: `{"docId":"d1"}`

## Export

### `export.table`

**Export a table.** Writes one table's data as CSV or Parquet (with model metadata); loads the data on first use.

_long-running, agent-safe, writes files; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | Table name (case-insensitive). |
| `format` | `"csv"` \| `"parquet"` | Table export format. |
| `path` | string | The output file. |
| `formatted` (optional) | boolean | CSV: values formatted with each column's format string (as Power BI shows them) instead of raw values. |
| `excelSafe` (optional) | boolean | CSV: prefix text cells starting with `=`, `+`, `-`, `@`, TAB or CR with `'` (spreadsheet formula-injection guard). |
| `bom` (optional) | boolean | CSV: start with a UTF-8 BOM. |
| `delimiter` (optional) | string \| null | CSV: field delimiter (default `,`). |
| `compression` (optional) | `"zstd"` \| `"snappy"` \| `"none"` | Parquet: compression (default `zstd`). |
| `overwrite` (optional) | boolean | Replace an existing file. |

Result:

| Field | Type | Description |
|---|---|---|
| `table` | string | Table name (model spelling). |
| `format` | `"csv"` \| `"parquet"` | Table export format. |
| `path` | string |  |
| `rows` | integer | Data rows (without a CSV header). |
| `columns` | integer |  |
| `bytes` | integer | File size. |

Examples:

- CSV for Excel: `{"docId":"d1","table":"Orders","format":"csv","path":"target/tmp/orders.csv","formatted":true,"excelSafe":true,"bom":true}`
- Parquet: `{"docId":"d1","table":"Returns","format":"parquet","path":"target/tmp/returns.parquet","overwrite":true}`

### `export.visualData`

**Export a visual's data.** Exports a visual's summarized data or its underlying rows as CSV, with the page's filters, slicers and selections applied.

_long-running, agent-safe, writes files; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` | string | The visual's name. |
| `mode` (optional) | `"summarized"` \| `"underlying"` | What `export.visualData` exports. |
| `path` (optional) | string \| null | The CSV file to write; absent: the CSV is returned inline. |
| `formatted` (optional) | boolean | Values formatted as the visual shows them instead of raw values. |
| `excelSafe` (optional) | boolean | Prefix text cells starting with `=`, `+`, `-`, `@`, TAB or CR with `'` (spreadsheet formula-injection guard). |
| `overwrite` (optional) | boolean | Replace an existing file. |

Result:

| Field | Type | Description |
|---|---|---|
| `mode` | `"summarized"` \| `"underlying"` | What `export.visualData` exports. |
| `columns` | string[] | Column headers. |
| `rows` | integer | Data rows (without the header). |
| `truncated` | boolean | The rows were cut at the row limit (30 000). |
| `warnings` | string[] | Filters not applied, columns left out. |
| `path`? | string \| null | The written file. |
| `csv`? | string \| null | The CSV, when no `path` was given. |

Examples:

- Summarized data, inline: `{"docId":"d1","visual":"9a5c3f0e1b"}`
- Underlying rows to a file: `{"docId":"d1","visual":"9a5c3f0e1b","mode":"underlying","path":"target/tmp/rows.csv","excelSafe":true}`

### `export.model`

**Document the model.** The model documentation as JSON (model doc) or a Markdown data dictionary, inline or to a file; no data needed.

_agent-safe, writes files; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `format` | `"json"` \| `"markdown"` | Model documentation format. |
| `path` (optional) | string \| null | Write to this file; without it the documentation is returned inline. |
| `includeExpressions` (optional) | boolean \| null | Include DAX and M (default `true`). |
| `includeHidden` (optional) | boolean \| null | Include hidden objects (default `true`). |
| `title` (optional) | string \| null | Markdown title (default: the file or project name). |
| `overwrite` (optional) | boolean | Replace an existing file. |

Result:

| Field | Type | Description |
|---|---|---|
| `format` | `"json"` \| `"markdown"` | Model documentation format. |
| `path`? | string \| null | The written file. |
| `bytes` | integer | Size of the documentation. |
| `json`? | any | The model doc (inline JSON; shape in docs/CLI.md, `export --model`). |
| `markdown`? | string \| null | The data dictionary (inline Markdown). |

Examples:

- Inline Markdown: `{"docId":"d1","format":"markdown"}`
- JSON to a file, no DAX/M: `{"docId":"d1","format":"json","path":"target/tmp/model.json","includeExpressions":false,"overwrite":true}`

### `export.pdf`

**Export pages to PDF.** Exports one, selected, or all report pages to a deterministic vector PDF (inline base64 or to outputPath); loads data on first use.

_long-running, agent-safe, writes files; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, unique part) or 1-based index. Default: the first report. |
| `pages` (optional) | string[] | Pages to export (internal name, display name, 1-based index, or unique part of display name). Default: the active page (unless `allPages` is true). |
| `allPages` (optional) | boolean | Export every page of the report in order (cannot be combined with `pages`). |
| `slicers` (optional) | SlicerParam[] | Slicer selections replacing the saved ones on each matching page. |
| `outputPath` (optional) | string \| null | Write the PDF to this file instead of returning it inline as base64. |
| `overwrite` (optional) | boolean | Replace an existing `outputPath`. |

Result:

| Field | Type | Description |
|---|---|---|
| `ok` | boolean | No visual failed and local data loaded cleanly. |
| `report` | string |  |
| `pageCount` | integer |  |
| `pages` | ExportPdfPageOut[] |  |
| `pdfBase64`? | string \| null | The PDF document, base64-encoded (inline exports without `outputPath`). |
| `outputPath`? | string \| null | The written file (when `outputPath` is given). |
| `bytes` | integer | Size of the PDF document in bytes. |
| `data`? | RefreshCounts \| null | Data refresh counts for the document's semantic model. |
| `durationMs` | integer | Total query, render, and PDF encoding wall time. |

Examples:

- Active page inline: `{"docId":"d1"}`
- All pages to a file: `{"docId":"d1","report":"Overview","allPages":true,"outputPath":"target/tmp/overview.pdf","overwrite":true}`

## Convert

### `convert.pbip`

**Save as PBIP.** Writes the document, unsaved edits included, as a PBIP project (TMDL + PBIR) into a folder; the open document keeps its source (doc.saveAs moves it).

_long-running, agent-safe, writes files; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `outDir` | string | Output folder (created if missing; must be empty unless `overwrite`). |
| `overwrite` (optional) | boolean | Write into a non-empty folder (files with the same paths are replaced). |

Result:

| Field | Type | Description |
|---|---|---|
| `outDir` | string |  |
| `files` | string[] | Files written, relative to `outDir`. |
| `bytes` | integer |  |

Examples:

- To a new folder: `{"docId":"d1","outDir":"target/tmp/project"}`

### `convert.pbit`

**Export a PBIT template.** Writes a PBIT template (model schema and one report, no data), unsaved edits included.

_long-running, agent-safe, writes files; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `outPath` | string | Output `.pbit` file. |
| `report` (optional) | string \| null | The report to include (a PBIT holds one; exact name, default the first). |
| `overwrite` (optional) | boolean | Replace an existing file. |

Result:

| Field | Type | Description |
|---|---|---|
| `outPath` | string |  |
| `report` | string | The report written. |
| `omittedReports` | string[] | Reports left out (a PBIT holds one). |
| `bytes` | integer |  |

Examples:

- One report: `{"docId":"d1","outPath":"target/tmp/stores.pbit","report":"Acme Outfitters - Stores","overwrite":true}`

### `convert.pbix`

**Export a PBIX.** Writes a PBIX: an opened PBIX repacked with its edits, a PBIX built from scratch with the model and its loaded data (mode full), or a thin report live-connected to a model.

_long-running, agent-safe, writes files; since 0.8.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `outPath` | string | Output `.pbix` file. |
| `mode` (optional) | `"repack"` \| `"thin"` \| `"full"` | `repack` (default; the document must be a PBIX), `full` or `thin`. |
| `connection` (optional) | string \| null | Thin mode: the server, as Power BI Desktop's Analysis Services connector takes it: a workspace connection (`powerbi://…`), an `asazure://` server or a server name (`host:port`). |
| `model` (optional) | string \| null | Thin mode: the semantic model's name. |
| `report` (optional) | string \| null | The report to include (a PBIX holds one; exact name, default the first). |
| `overwrite` (optional) | boolean | Replace an existing file. |

Result:

| Field | Type | Description |
|---|---|---|
| `outPath` | string |  |
| `mode` | `"repack"` \| `"thin"` \| `"full"` | How `convert.pbix` gets its model. |
| `report` | string | The report written. |
| `omittedReports` | string[] | Reports left out (a PBIX holds one). |
| `dataTables`? | string[] | Tables whose loaded data was encoded into the `DataModel` (`full`: every table; `repack`: tables new or changed since opening, and those whose calculated values an edit changed). |
| `bytes` | integer |  |

Examples:

- Repack a PBIX after report edits: `{"docId":"d1","outPath":"target/tmp/edited.pbix","overwrite":true}`
- A PBIX with data from a PBIP: `{"docId":"d1","outPath":"target/tmp/acme.pbix","mode":"full","overwrite":true}`
- Thin report: `{"docId":"d1","outPath":"target/tmp/thin.pbix","mode":"thin","connection":"powerbi://api.powerbi.com/v1.0/myorg/Acme Analytics","model":"Acme Outfitters","overwrite":true}`

## Transform

### `text.parsePeople`

**Parse a people field.** Parses one people-picker cell (a Python-style list of dicts) into `First Last` names (the "Parse people field" transform).

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `text` | string | One exported people-picker cell: a Python-style list of dicts, e.g. `[{'firstName': 'Ada', 'lastName': 'Lovelace'}]`. |

Result:

| Field | Type | Description |
|---|---|---|
| `outcome` | string | `names` (a people list), `empty` (blank or an empty list) or `unparsed` (not a people list; `display` is the trimmed text). |
| `names` | string[] | `First Last` per person. |
| `display` | string \| null | What the "Parse people field" column shows: names joined with `; `. |

Examples:

- Two people: `{"text":"[{'firstName': 'Ada', 'lastName': 'Lovelace'}, {'firstName': 'Alan', 'lastName': 'Turing'}]"}`

### `text.previewPeople`

**Preview "Parse people field".** Parses every cell of a text column as a people list: outcome counts and distinct samples with their parsed form (before data.addDerivedColumn).

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | Table name (case-insensitive). |
| `column` | string | A text column of the table (case-insensitive). |
| `limit` (optional) | integer | Distinct samples returned (default 50, at most 200). |

Result:

| Field | Type | Description |
|---|---|---|
| `table` | string | Table name (model spelling). |
| `column` | string | Column name (stored spelling). |
| `newColumn` | string | The name `data.addDerivedColumn` should use: `<column> (parsed)`. |
| `rows` | integer |  |
| `names` | integer | Cells parsed into names. |
| `unparsed` | integer | Non-empty cells that are not a people list (shown trimmed). |
| `empty` | integer | Blank cells and empty lists. |
| `samples` | PeopleSampleOut[] | Distinct non-empty values in storage order, with their parsed form. |

Examples:

- Account managers: `{"docId":"d1","table":"Customers","column":"Account Managers","limit":20}`

## Edit

### `model.setMeasureExpression`

**Edit a measure expression.** Replaces a measure's DAX expression as one undoable document edit.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `measureId` | integer | Stable measure id returned by `model.measures`. |
| `expression` | string | The replacement DAX expression. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `warnings`? | string[] | `doc.applyEdits`: problems that did not stop the edits (a measure's DAX that does not parse); absent when none. |

Examples:

- Update a measure: `{"docId":"d1","measureId":42,"expression":"SUM(Orders[Amount])"}`

### `model.object.rename`

**Rename a table, column, measure or query.** Renames a table, column, measure or M query/parameter as one undoable edit; DAX, M and report references follow and loaded data is kept. dryRun previews it.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `objectId` (optional) | integer \| null | The object's id (instead of `table`). |
| `table` (optional) | string \| null | The table, or the table of `column` / `measure`. |
| `column` (optional) | string \| null | A column of `table`. |
| `measure` (optional) | string \| null | A measure of `table`. |
| `expression` (optional) | string \| null | A shared expression (M query, parameter or function), instead of `table`. |
| `newName` | string | The new name. |
| `dryRun` (optional) | boolean | Only report what the rename would rewrite; the document is unchanged. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `objectId` | integer | The renamed object's id. |
| `kind` | string | `table`, `column`, `measure` or `expression`. |
| `table` | string | The renamed table's old name, or the table of the column or measure (empty for an expression). |
| `oldName` | string |  |
| `newName` | string |  |
| `dryRun` | boolean |  |
| `rewrites` | DaxRewriteOut[] | DAX expressions rewritten (or, with `dryRun`, to be rewritten). |
| `mRewrites`? | MRewriteOut[] | M expressions rewritten (or to be rewritten) when a query is renamed: a table with an M partition or a shared expression (absent when none). |
| `warnings` | string[] | References left as they are that may need a manual fix (DAX or M that does not parse, ambiguous unqualified names, refresh policies). |

Examples:

- Rename a column: `{"docId":"d1","table":"Orders","column":"Line Amount","newName":"Line Total"}`
- Preview a table rename: `{"docId":"d1","table":"Orders","newName":"Sales Orders","dryRun":true}`
- Rename a query parameter: `{"docId":"d1","expression":"StorageContainerUrl","newName":"Storage URL"}`

### `model.object.setDescription`

**Set an object's description.** Sets or clears the description of a table, column, measure or other model object as one undoable edit.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `objectId` (optional) | integer \| null | The object's id (instead of `table`): any model object with a description (tables, columns, measures, hierarchies, roles, …). |
| `table` (optional) | string \| null | The table, or the table of `column` / `measure`. |
| `column` (optional) | string \| null | A column of `table`. |
| `measure` (optional) | string \| null | A measure of `table`. |
| `text` (optional) | string \| null | The description; absent, `null` or empty clears it. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `warnings`? | string[] | `doc.applyEdits`: problems that did not stop the edits (a measure's DAX that does not parse); absent when none. |

Examples:

- Describe a measure: `{"docId":"d1","table":"Orders","measure":"Total Sales","text":"Sum of line amounts"}`
- Clear a description: `{"docId":"d1","objectId":42}`

### `model.measure.create`

**Create a measure.** Adds a DAX measure to a table as one undoable edit and returns its id.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | The measure's home table. |
| `name` | string | The measure name: unique across the model and not a column of `table`. |
| `expression` | string | The DAX expression. |
| `formatString` (optional) | string \| null |  |
| `displayFolder` (optional) | string \| null |  |
| `description` (optional) | string \| null |  |
| `isHidden` (optional) | boolean |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `measureId` | integer |  |
| `table` | string | The measure's table. |
| `name` | string | The measure's name. |
| `dependents`? | DependentOut[] \| null | `model.measure.delete` only: what refers to the measure (and breaks once it is deleted). |
| `dryRun`? | boolean \| null | `model.measure.delete` only: whether this was a dry run. |
| `warnings` | string[] | Problems that do not stop the edit (DAX that does not parse, references that cannot be confirmed). |

Examples:

- Add a measure: `{"docId":"d1","table":"Orders","name":"Order Count","expression":"COUNTROWS(Orders)","formatString":"#,0"}`

### `model.measure.update`

**Update a measure.** Changes a measure's expression, format (a format string, Desktop's format presets and currencies, or a dynamic format string), display folder, description or visibility as one undoable edit.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `measureId` (optional) | integer \| null | The measure's id (instead of `table` and `measure`). |
| `table` (optional) | string \| null | The measure's table. |
| `measure` (optional) | string \| null | The measure's name. |
| `expression` (optional) | string \| null | The new DAX expression. |
| `formatString` (optional) | string \| null | The static format string; empty clears it. |
| `format` (optional) | FormatSpec \| null | The format as Desktop's Formatting controls choose it (preset, currency, thousands separator, decimal places), instead of `formatString`: writes Desktop's format string and its `PBI_FormatHint` annotation. On a measure with a dynamic format string, also give `formatStringDefinition: ""`. |
| `formatStringDefinition` (optional) | string \| null | The DAX of a dynamic format string (Desktop's Format: Dynamic), evaluated for each value; replaces the static format string. Empty clears it. |
| `displayFolder` (optional) | string \| null | The display folder; empty clears it. |
| `description` (optional) | string \| null | The description; empty clears it. |
| `isHidden` (optional) | boolean \| null |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `measureId` | integer |  |
| `table` | string | The measure's table. |
| `name` | string | The measure's name. |
| `dependents`? | DependentOut[] \| null | `model.measure.delete` only: what refers to the measure (and breaks once it is deleted). |
| `dryRun`? | boolean \| null | `model.measure.delete` only: whether this was a dry run. |
| `warnings` | string[] | Problems that do not stop the edit (DAX that does not parse, references that cannot be confirmed). |

Examples:

- New expression and format: `{"docId":"d1","table":"Orders","measure":"Total Sales","expression":"SUM(Orders[Line Amount])","formatString":"$#,0"}`
- Euro currency, no decimals: `{"docId":"d1","measureId":42,"format":{"kind":"currency","currency":"de-DE","decimals":0}}`
- Dynamic format string: `{"docId":"d1","measureId":42,"formatStringDefinition":"IF(SELECTEDVALUE(Currency[Code]) = \"EUR\", \"#,0.00 \\€\", \"\\$#,0.00\")"}`
- Hide a measure: `{"docId":"d1","measureId":42,"isHidden":true}`

### `model.measure.delete`

**Delete a measure.** Deletes a measure as one undoable edit and lists what referred to it (DAX, report fields); dryRun only lists them.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `measureId` (optional) | integer \| null | The measure's id (instead of `table` and `measure`). |
| `table` (optional) | string \| null | The measure's table. |
| `measure` (optional) | string \| null | The measure's name. |
| `dryRun` (optional) | boolean | Only list what refers to the measure; the document is unchanged. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `measureId` | integer |  |
| `table` | string | The measure's table. |
| `name` | string | The measure's name. |
| `dependents`? | DependentOut[] \| null | `model.measure.delete` only: what refers to the measure (and breaks once it is deleted). |
| `dryRun`? | boolean \| null | `model.measure.delete` only: whether this was a dry run. |
| `warnings` | string[] | Problems that do not stop the edit (DAX that does not parse, references that cannot be confirmed). |

Examples:

- What uses a measure: `{"docId":"d1","table":"Orders","measure":"Total Sales","dryRun":true}`
- Delete by id: `{"docId":"d1","measureId":42}`

### `model.measure.move`

**Change a measure's home table.** Moves a measure to another home table as one undoable edit; DAX and report fields naming it with its old table follow, and its own DAX keeps its value. dryRun previews it.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `measureId` (optional) | integer \| null | The measure's id (instead of `table` and `measure`). |
| `table` (optional) | string \| null | The measure's current home table. |
| `measure` (optional) | string \| null | The measure's name. |
| `homeTable` | string | The new home table: any table of the model except a calculation group, without a column of the measure's name. |
| `dryRun` (optional) | boolean | Only report what the move would rewrite; the document is unchanged. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `measureId` | integer |  |
| `name` | string | The measure's name. |
| `previousTable` | string | Its home table before the move. |
| `table` | string | Its home table after the move. |
| `dryRun` | boolean |  |
| `rewrites` | DaxRewriteOut[] | DAX expressions rewritten (or, with `dryRun`, to be rewritten): `'Old'[Measure]` → `'New'[Measure]`, and in the measure's own DAX `[Column]` of the old table → `'Old'[Column]`, `COUNTROWS()` → `COUNTROWS('Old')`. |
| `warnings` | string[] | References left as they are that may need a manual fix (DAX that does not parse, an unqualified column of the old table that may name a row-context column). |

Examples:

- Move a measure: `{"docId":"d1","table":"Orders","measure":"Total Sales","homeTable":"Stores"}`
- Preview a move by id: `{"docId":"d1","measureId":42,"homeTable":"Key Measures","dryRun":true}`

### `model.measure.kpi.set`

**Set a measure's KPI.** Sets (replaces) or removes a measure's KPI as one undoable edit: a target (a measure, a value or DAX), a status from thresholds of the value-to-target ratio or from DAX with its graphic, and a trend.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `measureId` (optional) | integer \| null | The measure's id (instead of `table` and `measure`). |
| `table` (optional) | string \| null | The measure's table. |
| `measure` (optional) | string \| null | The measure's name. |
| `remove` (optional) | boolean | Remove the KPI (no other parameter). |
| `target` (optional) | KpiTargetParam \| null |  |
| `targetFormatString` (optional) | string \| null | The target's format string. |
| `status` (optional) | KpiStatusParam \| null |  |
| `trend` (optional) | KpiTrendParam \| null |  |
| `description` (optional) | string \| null |  |
| `targetDescription` (optional) | string \| null |  |
| `statusDescription` (optional) | string \| null |  |
| `trendDescription` (optional) | string \| null |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `measureId` | integer |  |
| `table` | string |  |
| `name` | string |  |
| `kpi`? | KpiOut \| null | The KPI after the edit (absent when removed). |
| `warnings` | string[] | Problems that do not stop the edit (DAX that does not parse). |

Examples:

- Status against a target measure: `{"docId":"d1","table":"Orders","measure":"Total Sales","target":{"measure":"Sales Target"},"status":{"thresholds":[0.8,1]}}`
- Absolute target: `{"docId":"d1","measureId":42,"target":{"value":1000000},"status":{"thresholds":[0.9,1],"graphic":"Traffic Light"}}`
- Remove the KPI: `{"docId":"d1","measureId":42,"remove":true}`

### `model.relationship.create`

**Create a relationship.** Adds a relationship as one undoable edit; refuses a second active filter path and one-side keys with duplicates or blanks in the loaded data. Filters follow it at once.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `from` | ColumnParam | The from column (TOM `fromColumn`, usually the many side). |
| `to` | ColumnParam | The to column (TOM `toColumn`, usually the one side). |
| `fromCardinality` (optional) | `"one"` \| `"many"` \| null | Default `many`. |
| `toCardinality` (optional) | `"one"` \| `"many"` \| null | Default `one`. |
| `crossFilteringBehavior` (optional) | `"oneDirection"` \| `"bothDirections"` \| null | Default `oneDirection`. |
| `securityFilteringBehavior` (optional) | `"oneDirection"` \| `"none"` \| `"bothDirections"` \| null | Default `oneDirection`; `bothDirections` ("Apply security filter in both directions") needs `crossFilteringBehavior: bothDirections`. |
| `isActive` (optional) | boolean \| null | Default `true`. Two tables have at most one active relationship. |
| `name` (optional) | string \| null | Unique among relationships; a new GUID by default, as Power BI Desktop names them. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `relationshipId` | integer |  |
| `name` | string | The relationship's name (a GUID unless one was given). |
| `from` | ColumnParam | The from column (usually the many side). |
| `to` | ColumnParam | The to column (usually the one side). |
| `fromCardinality` | string | `many` or `one` (after the edit; before it for a delete). |
| `toCardinality` | string | `many` or `one`. |
| `crossFilteringBehavior` | string | `oneDirection`, `bothDirections` or `automatic`. |
| `securityFilteringBehavior` | string | `oneDirection`, `bothDirections` or `none`. |
| `isActive` | boolean |  |
| `dependents`? | DependentOut[] \| null | `model.relationship.delete` only: the DAX whose `USERELATIONSHIP` or `CROSSFILTER` calls name the relationship. |
| `dryRun`? | boolean \| null | `model.relationship.delete` only: whether this was a dry run. |
| `warnings` | string[] | Problems that do not stop the edit: what the engine finds in the loaded data (duplicate keys on the one side, differing key types, ambiguous filter paths), references that cannot be confirmed. |

Examples:

- Many-to-one, single direction: `{"docId":"d1","from":{"table":"Orders","column":"Store ID"},"to":{"table":"Stores","column":"Store ID"}}`
- Inactive, both directions: `{"docId":"d1","from":{"table":"Orders","column":"Ship Date"},"to":{"table":"Date","column":"Date"},"crossFilteringBehavior":"bothDirections","isActive":false}`

### `model.relationship.update`

**Update a relationship.** Changes a relationship's cardinality, cross-filter direction, security filtering or active state as one undoable edit; filters follow it at once.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `relationshipId` (optional) | integer \| null | The relationship's id from `model.relationships` (instead of `name`). |
| `name` (optional) | string \| null | The relationship's name (case-insensitive). |
| `fromCardinality` (optional) | `"one"` \| `"many"` \| null |  |
| `toCardinality` (optional) | `"one"` \| `"many"` \| null |  |
| `crossFilteringBehavior` (optional) | `"oneDirection"` \| `"bothDirections"` \| null |  |
| `securityFilteringBehavior` (optional) | `"oneDirection"` \| `"none"` \| `"bothDirections"` \| null | How row-level security filters cross it; `bothDirections` needs `crossFilteringBehavior: bothDirections`. |
| `isActive` (optional) | boolean \| null | Two tables have at most one active relationship: deactivate the other one first (both in one `doc.applyEdits` for one undo step). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `relationshipId` | integer |  |
| `name` | string | The relationship's name (a GUID unless one was given). |
| `from` | ColumnParam | The from column (usually the many side). |
| `to` | ColumnParam | The to column (usually the one side). |
| `fromCardinality` | string | `many` or `one` (after the edit; before it for a delete). |
| `toCardinality` | string | `many` or `one`. |
| `crossFilteringBehavior` | string | `oneDirection`, `bothDirections` or `automatic`. |
| `securityFilteringBehavior` | string | `oneDirection`, `bothDirections` or `none`. |
| `isActive` | boolean |  |
| `dependents`? | DependentOut[] \| null | `model.relationship.delete` only: the DAX whose `USERELATIONSHIP` or `CROSSFILTER` calls name the relationship. |
| `dryRun`? | boolean \| null | `model.relationship.delete` only: whether this was a dry run. |
| `warnings` | string[] | Problems that do not stop the edit: what the engine finds in the loaded data (duplicate keys on the one side, differing key types, ambiguous filter paths), references that cannot be confirmed. |

Examples:

- Filter both ways: `{"docId":"d1","relationshipId":7,"crossFilteringBehavior":"bothDirections"}`
- Deactivate: `{"docId":"d1","name":"d0c1e2f3-a4b5-4c6d-8e7f-000000000001","isActive":false}`

### `model.relationship.delete`

**Delete a relationship.** Deletes a relationship as one undoable edit and lists the DAX that names it and the visuals that lose their only filter path; dryRun only lists them.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `relationshipId` (optional) | integer \| null | The relationship's id from `model.relationships` (instead of `name`). |
| `name` (optional) | string \| null | The relationship's name (case-insensitive). |
| `dryRun` (optional) | boolean | Only list what uses the relationship; the document is unchanged. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `relationshipId` | integer |  |
| `name` | string | The relationship's name (a GUID unless one was given). |
| `from` | ColumnParam | The from column (usually the many side). |
| `to` | ColumnParam | The to column (usually the one side). |
| `fromCardinality` | string | `many` or `one` (after the edit; before it for a delete). |
| `toCardinality` | string | `many` or `one`. |
| `crossFilteringBehavior` | string | `oneDirection`, `bothDirections` or `automatic`. |
| `securityFilteringBehavior` | string | `oneDirection`, `bothDirections` or `none`. |
| `isActive` | boolean |  |
| `dependents`? | DependentOut[] \| null | `model.relationship.delete` only: the DAX whose `USERELATIONSHIP` or `CROSSFILTER` calls name the relationship. |
| `dryRun`? | boolean \| null | `model.relationship.delete` only: whether this was a dry run. |
| `warnings` | string[] | Problems that do not stop the edit: what the engine finds in the loaded data (duplicate keys on the one side, differing key types, ambiguous filter paths), references that cannot be confirmed. |

Examples:

- What uses a relationship: `{"docId":"d1","relationshipId":7,"dryRun":true}`
- Delete by name: `{"docId":"d1","name":"d0c1e2f3-a4b5-4c6d-8e7f-000000000001"}`

### `model.relationship.validate`

**Validate a relationship edit.** Checks a relationship create, update or delete without applying it (model rules, ambiguous paths, duplicate or blank one-side keys); suggests a cardinality from the data.

_agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `edit` | RelationshipEditParam | The edit to check, as `model.relationship.create`, `.update` or `.delete` would make it. |

Result:

| Field | Type | Description |
|---|---|---|
| `valid` | boolean | No errors: the edit can be applied (warnings do not stop it). |
| `errors` | RelationshipIssueOut[] | What stops the edit. |
| `warnings` | RelationshipIssueOut[] | What the edit would leave to look at. |
| `suggested`? | SuggestedRelationshipOut \| null | Create and update: the cardinality and cross-filter direction the loaded data suggests for the relationship's two columns, as Desktop preselects them (absent when either column has no data loaded). |

Examples:

- Activate a second date relationship: `{"docId":"d1","edit":{"type":"update","relationshipId":7,"isActive":true}}`
- A new relationship: `{"docId":"d1","edit":{"type":"create","from":{"table":"Returns","column":"Order ID"},"to":{"table":"Orders","column":"Order ID"}}}`

### `model.relationship.detect`

**Autodetect relationships.** Finds relationships as Desktop's Autodetect: same-named columns, one side unique and non-blank in the loaded data, no ambiguous path; apply creates them as one undo step.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `apply` (optional) | boolean | Create the relationships found, as one undoable edit. Default `false`: only list them. |
| `tables` (optional) | string[] \| null | Only pairs with at least one of these tables (the tables a refresh just loaded); default all tables. |

Result:

| Field | Type | Description |
|---|---|---|
| `relationships` | DetectedRelationshipOut[] | The new relationships, in the order they are created. |
| `skipped` | SkippedPairOut[] | Same-named column pairs left alone, with the reason. |
| `unloaded` | string[] | Tables that were not looked at because their data is not loaded: refresh them first. |
| `applied` | boolean | Whether the relationships were created (`apply` and at least one). |
| `edit`? | DocumentEditOut \| null | After `apply`: the document's state as for any edit. |

Examples:

- List the relationships autodetect would add: `{"docId":"d1"}`
- Create them: `{"docId":"d1","apply":true}`
- After loading new tables: `{"docId":"d1","apply":true,"tables":["Returns"]}`

### `model.column.create`

**Create a calculated column.** Adds a DAX calculated column to a table as one undoable edit, computes it over the loaded data and infers its data type unless dataType is given.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | The column's table. |
| `name` | string | The column name: not a column or measure of `table`. |
| `expression` | string | The DAX expression, evaluated per row of `table`. |
| `dataType` (optional) | `"string"` \| `"int64"` \| `"double"` \| `"decimal"` \| `"dateTime"` \| `"boolean"` \| null | The data type; inferred from the values when omitted (after the automatic first load), else from the formula when no rows are loaded or every value is blank (required when neither decides). |
| `formatString` (optional) | string \| null |  |
| `displayFolder` (optional) | string \| null |  |
| `description` (optional) | string \| null |  |
| `isHidden` (optional) | boolean |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `columnId` | integer |  |
| `table` | string |  |
| `name` | string |  |
| `dataType` | string | `string`, `int64`, `double`, `decimal`, `dateTime` or `boolean`. |
| `dataTypeInferred` | boolean | Whether the data type was inferred from the values or the formula (no `dataType` given). |

Examples:

- Add a calculated column: `{"docId":"d1","table":"Orders","name":"Margin","expression":"Orders[Line Amount] - Orders[Line Cost]","formatString":"#,0.00"}`

### `model.column.update`

**Update a column.** Changes a column's expression, type (converting loaded data), format, folder, description, visibility, sort-by column, summarization, category or key flag; dependants are recomputed.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `columnId` (optional) | integer \| null | The column's id (instead of `table` and `column`). |
| `table` (optional) | string \| null | The column's table. |
| `column` (optional) | string \| null | The column's name. |
| `expression` (optional) | string \| null | A calculated column's new DAX expression. Without `dataType` the data type is inferred again from its values (after the automatic first load), else from the formula when no rows are loaded or every value is blank (kept when neither decides). |
| `dataType` (optional) | `"string"` \| `"int64"` \| `"double"` \| `"decimal"` \| `"dateTime"` \| `"boolean"` \| null | The data type of a calculated column, or of a data column: its loaded values are converted as the next refresh loads them (numbers rounded half to even to whole numbers, text read as en-US numbers and dates, values written as text as M's `Text.From` writes them, whole numbers with every digit) and, like Desktop, the first value that does not convert refuses the change ("Cannot convert value 'x' of type Text to type Number."). Undo restores the exact values. A calculated table's columns get their type from its expression. |
| `formatString` (optional) | string \| null | The format string; empty clears it. |
| `format` (optional) | FormatSpec \| null | The format as Desktop's Formatting controls choose it (preset, currency, thousands separator, decimal places; a date/time format for a date column), instead of `formatString`: writes Desktop's format string and its `PBI_FormatHint` annotation. |
| `displayFolder` (optional) | string \| null | The display folder; empty clears it. |
| `description` (optional) | string \| null | The description; empty clears it. |
| `isHidden` (optional) | boolean \| null |  |
| `sortByColumn` (optional) | SortByParam \| null | The column of the same table it sorts by (Desktop's Sort by column), by id or by name; `null` or `""` clears it. Like Desktop, it is refused when the loaded data has two values of it for one value of the column, and when it would make a circular sort-by chain. |
| `summarizeBy` (optional) | `"none"` \| `"sum"` \| `"min"` \| `"max"` \| `"count"` \| `"average"` \| `"distinctCount"` \| null | How visuals summarize it by default; `null` clears it. Records the choice as the user's (`SummarizationSetBy = User`). |
| `dataCategory` (optional) | `"address"` \| `"city"` \| `"continent"` \| `"country"` \| `"county"` \| `"latitude"` \| `"longitude"` \| `"place"` \| `"postalCode"` \| `"stateOrProvince"` \| `"webUrl"` \| `"imageUrl"` \| `"barcode"` \| null | What its values are (map roles, links, images); `null` clears it. |
| `isKey` (optional) | boolean \| null | Whether it is the table's key (Desktop's Is key); a table has at most one. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `columnId` | integer |  |
| `table` | string |  |
| `name` | string |  |
| `dataType` | string | The data type after the edit: `string`, `int64`, `double`, `decimal`, `dateTime` or `boolean`. |
| `dataTypeInferred` | boolean | Whether the data type was inferred from the values or the formula of the new expression (no `dataType` given). |
| `recalculated`? | RecalculatedOut[] | The column (a data column whose loaded values were converted to its new data type, or a recomputed calculated column) and what depends on it, recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |

Examples:

- New expression: `{"docId":"d1","table":"Orders","column":"Line Cost","expression":"Orders[Quantity] * RELATED(Products[Unit Cost]) * 1.1"}`
- Format a column: `{"docId":"d1","columnId":42,"formatString":"#,0.00"}`
- Percentage with one decimal place: `{"docId":"d1","table":"Orders","column":"Discount","format":{"kind":"percentage","decimals":1}}`
- Change a data column's type (converts its loaded values): `{"docId":"d1","table":"Orders","column":"Quantity","dataType":"double"}`
- Sort month names by month number: `{"docId":"d1","table":"Date","column":"Month","sortByColumn":"Month Number"}`
- Don't summarize, a city, not the key: `{"docId":"d1","table":"Stores","column":"City","summarizeBy":"none","dataCategory":"city","isKey":false}`

### `model.column.delete`

**Delete a calculated column.** Deletes a calculated column as one undoable edit and lists what referred to it; refuses data columns, and ones relationships, levels or sort orders use unless cascade deletes those too.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `columnId` (optional) | integer \| null | The column's id (instead of `table` and `column`). |
| `table` (optional) | string \| null | The column's table. |
| `column` (optional) | string \| null | The column's name. |
| `dryRun` (optional) | boolean | Only check the delete and list what refers to the column and what goes with it; the document is unchanged. |
| `cascade` (optional) | boolean | Also delete the relationships on the column, its hierarchy levels and other columns' sort by it, in the same undo step, as Power BI Desktop does; without it such a column is refused. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `objectId` | integer |  |
| `kind` | string | `column`, `table` or `hierarchy`. |
| `table` | string | The table, or the column's or hierarchy's table. |
| `name` | string |  |
| `dryRun` | boolean |  |
| `dependents` | DependentOut[] | What refers to the object and breaks once it is deleted (DAX, report fields). A table's own measures, columns and expressions go with it and are not listed, nor is what is in `removed`. |
| `removed` | string[] | What is deleted with the object: for a table, the relationships that join it and the role row filters on it; for a column, the relationships on it, its hierarchy levels (and a hierarchy left without levels) and other columns' sort by it (see `requiresCascade`); for both, the auto date/time local date tables of the date columns (with their relationships), which need no cascade. |
| `requiresCascade` | boolean | `model.column.delete`: the column can only go with `cascade`, which also deletes what `removed` lists. |
| `warnings` | string[] | References that cannot be confirmed (DAX that does not parse, ambiguous unqualified names, M queries naming a table). |

Examples:

- What uses a calculated column: `{"docId":"d1","table":"Orders","column":"Line Cost","dryRun":true}`
- Delete by id: `{"docId":"d1","columnId":42}`
- Delete with its relationships, levels and sort orders: `{"docId":"d1","table":"Orders","column":"Line Cost","cascade":true}`

### `model.table.create`

**Create a calculated table.** Adds a DAX calculated table as one undoable edit: its columns and their data types come from the expression's result over the loaded data (else its formula), and it is computed at once.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `name` | string | The table name: not used by another table. |
| `expression` | string | The DAX table expression; its result's columns become the table's. |
| `description` (optional) | string \| null |  |
| `isHidden` (optional) | boolean |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `tableId` | integer |  |
| `name` | string |  |
| `columns` | CreatedTableColumnOut[] | The columns, in order, with the data types inferred from the values or the formula. |

Examples:

- Add a calculated table: `{"docId":"d1","name":"Regions","expression":"VALUES(Stores[Region])"}`

### `model.table.update`

**Update a table.** Changes a calculated table's DAX expression, its columns following the result, or a table's description or visibility; the table and what depends on it are recomputed.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The table's name. |
| `expression` (optional) | string \| null | A calculated table's new DAX expression. A column its result still has (the same source column, else the same name) keeps its ID, name and properties; the result's other columns are added and the ones it no longer has are removed (refused while a relationship, hierarchy or sort order uses one). |
| `description` (optional) | string \| null | The description; empty clears it. |
| `isHidden` (optional) | boolean \| null |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The table and what depends on it, recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `tableId` | integer |  |
| `name` | string |  |
| `columns` | CreatedTableColumnOut[] | The columns after the edit, in order. |
| `addedColumns`? | string[] | The columns the new expression added (absent when none). |
| `removedColumns`? | string[] | The columns the new expression no longer returns, removed (absent when none). |

Examples:

- New expression: `{"docId":"d1","table":"Regions","expression":"DISTINCT(Stores[Region])"}`
- Hide a table: `{"docId":"d1","tableId":42,"isHidden":true}`

### `model.table.markAsDate`

**Mark as date table.** Marks a table as the date table with its date column after Desktop's checks over the loaded data, changes the date column, or unmarks it; one undo step.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The table's name. |
| `dateColumn` (optional) | string \| null | The date column that makes the table a date table: a date or date/time column of the table whose loaded data has no blanks, one row per date, every day between its first and last date and one time of day. Absent or null unmarks the table. |
| `dryRun` (optional) | boolean | Only validate the date column and report the result; the document is unchanged. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `tableId` | integer |  |
| `table` | string |  |
| `dryRun` | boolean |  |
| `marked` | boolean | The table is a date table after the edit (with `dryRun`, as the edit would leave it). |
| `dateColumn`? | string \| null | Its date column after the edit (with `dryRun`, as the edit would leave it; absent when it has none). |
| `wasMarked` | boolean | The table was a date table before the edit. |
| `previousDateColumn`? | string \| null | Its date column before the edit (absent when it had none). |
| `validation`? | DateTableValidationOut \| null | The checks of `dateColumn` (absent when unmarking). |

Examples:

- Mark a date table: `{"docId":"d1","table":"Date","dateColumn":"Date"}`
- Only validate a date column: `{"docId":"d1","table":"Date","dateColumn":"Date","dryRun":true}`
- Unmark: `{"docId":"d1","table":"Date","dateColumn":null}`

### `model.autoDateTime.set`

**Auto date/time.** Turns the file's auto date/time option on or off as one undoable edit: on adds a hidden local date table, relationship and variation for every eligible date column; off removes them.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `enabled` | boolean | On: a local date table, relationship and variation for every eligible date column without one. Off: removes them all. |
| `identifiers` (optional) | string[] | GUIDs for the new tables, partitions, relationships and lineage tags, used in order (`8-4-4-4-12` hex digits); when absent or used up, the session generates them. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The local date tables the edit computed, in order (absent when none). |
| `enabled` | boolean |  |
| `createdTables`? | string[] | The tables created (the template first; absent when none). |
| `removedTables`? | string[] | The tables removed (absent when none). |
| `columns`? | AutoDateColumnOut[] | The columns given or stripped of a variation (absent when none). |

Examples:

- Turn auto date/time on: `{"docId":"d1","enabled":true}`
- Turn it off (removes the local date tables): `{"docId":"d1","enabled":false}`

### `model.settings.update`

**Update model settings.** Sets model settings as one undo step: discourage implicit measures, compatibility level (raise only), culture, locale for import and auto date/time; others are kept.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `discourageImplicitMeasures` (optional) | boolean \| null | Discourage implicit measures; cannot be turned off while the model has a calculation group. |
| `compatibilityLevel` (optional) | integer \| null | A new compatibility level: raise only, to a known level not below what the model's features need. |
| `culture` (optional) | string \| null | The model's culture (a supported culture tag, such as `en-US`). |
| `sourceQueryCulture` (optional) | string \| null | The model's `sourceQueryCulture` (Desktop's locale for import). |
| `autoDateTime` (optional) | boolean \| null | The auto date/time option (as `model.autoDateTime.set`). |
| `identifiers` (optional) | string[] | GUIDs for the tables auto date/time creates, used in order; when absent or used up, the session generates them. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The local date tables the edit computed (absent when none). |
| `settings` | ModelSettingsOut | The settings after the edit. |

Examples:

- Discourage implicit measures: `{"docId":"d1","discourageImplicitMeasures":true}`
- Raise the compatibility level and set the culture: `{"docId":"d1","compatibilityLevel":1702,"culture":"de-DE"}`
- Turn off auto date/time: `{"docId":"d1","autoDateTime":false}`

### `model.table.delete`

**Delete a table.** Deletes a table with its columns, measures, relationships and role row filters as one undoable edit and lists what referred to it (DAX, report fields); dryRun only lists them.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The table's name. |
| `dryRun` (optional) | boolean | Only list what refers to the table and what goes with it; the document is unchanged. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `objectId` | integer |  |
| `kind` | string | `column`, `table` or `hierarchy`. |
| `table` | string | The table, or the column's or hierarchy's table. |
| `name` | string |  |
| `dryRun` | boolean |  |
| `dependents` | DependentOut[] | What refers to the object and breaks once it is deleted (DAX, report fields). A table's own measures, columns and expressions go with it and are not listed, nor is what is in `removed`. |
| `removed` | string[] | What is deleted with the object: for a table, the relationships that join it and the role row filters on it; for a column, the relationships on it, its hierarchy levels (and a hierarchy left without levels) and other columns' sort by it (see `requiresCascade`); for both, the auto date/time local date tables of the date columns (with their relationships), which need no cascade. |
| `requiresCascade` | boolean | `model.column.delete`: the column can only go with `cascade`, which also deletes what `removed` lists. |
| `warnings` | string[] | References that cannot be confirmed (DAX that does not parse, ambiguous unqualified names, M queries naming a table). |

Examples:

- What a table delete breaks: `{"docId":"d1","table":"Stores","dryRun":true}`
- Delete by id: `{"docId":"d1","tableId":3}`

### `model.enterData`

**Enter data.** Creates a static import table from typed-in rows as one undoable edit, with the M query of Power BI Desktop's Create Table dialog (compressed rows, Changed Type), and loads it.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `name` | string | The table name: not used by another table or M query (shared expressions and query tables share one namespace). |
| `columns` | EnterDataColumnParam[] | The columns, in order (at least one). |
| `rows` (optional) | string \| null[][] | The rows: one value per column, as text (`null`: blank). |
| `description` (optional) | string \| null |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The table (its query evaluated) and the calculated tables and columns the edit recomputed, in order (absent when none). |
| `tableId` | integer |  |
| `name` | string |  |
| `columns` | EnterDataColumnOut[] | The query's columns with their types and model columns. |
| `rows` | integer | The number of rows. |
| `addedColumns`? | string[] | `model.enterData.update`: model columns added (absent when none). |
| `removedColumns`? | string[] | `model.enterData.update`: model columns removed with their query column (absent when none). |
| `dependents`? | DependentOut[] | `model.enterData.update`: what refers to a removed column and is now broken (DAX, report fields; absent when none). |

Examples:

- A small lookup table: `{"docId":"d1","name":"Targets","columns":[{"name":"Region"},{"name":"Target","dataType":"wholeNumber"}],"rows":[["North","1200"],["South",null]]}`

### `model.enterData.update`

**Edit an Enter data table.** Replaces the columns and rows of a table created with Enter data as one undoable edit; kept columns keep their identity, lineage tags, measures and relationships, and the table is loaded again.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The table's name. |
| `columns` | EnterDataColumnParam[] | The columns, in order (at least one). A column named like one of the query's (case-insensitively) keeps its model column; others are added, and model columns of query columns left out are removed (refused while a relationship, hierarchy or sort order uses one). |
| `rows` (optional) | string \| null[][] | The rows: one value per column, as text (`null`: blank). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The table (its query evaluated) and the calculated tables and columns the edit recomputed, in order (absent when none). |
| `tableId` | integer |  |
| `name` | string |  |
| `columns` | EnterDataColumnOut[] | The query's columns with their types and model columns. |
| `rows` | integer | The number of rows. |
| `addedColumns`? | string[] | `model.enterData.update`: model columns added (absent when none). |
| `removedColumns`? | string[] | `model.enterData.update`: model columns removed with their query column (absent when none). |
| `dependents`? | DependentOut[] | `model.enterData.update`: what refers to a removed column and is now broken (DAX, report fields; absent when none). |

Examples:

- Add a row: `{"docId":"d1","table":"Targets","columns":[{"name":"Region"},{"name":"Target","dataType":"wholeNumber"}],"rows":[["North","1200"],["South",null],["West","800"]]}`

### `model.group.create`

**New group.** Adds a group column: named lists of values (with an optional Other group) or bins by size or count of a number or date column; one undoable edit.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `columnId` (optional) | integer \| null | The grouped column's id (instead of `table` and `column`). |
| `table` (optional) | string \| null | The grouped column's table. |
| `column` (optional) | string \| null | The grouped column. |
| `name` (optional) | string \| null | The group column's name (default `<column> (groups)` or `<column> (bins)`, numbered when taken). |
| `groups` (optional) | GroupParam[] \| null | A list group: the groups of values, in order. |
| `other` (optional) | string \| null | A list group: puts the values left out of `groups` in a group of this name (Desktop's "Include Other group"); without it they keep their own value. |
| `binSize` (optional) | number \| null | Bins of this size (number and date columns), in `unit`. |
| `binCount` (optional) | integer \| null | Bins by count: the size (and, for dates, the unit) that splits the column's loaded values into this many bins (with `binSize`: the size computed for this count). |
| `unit` (optional) | `"year"` \| `"month"` \| `"day"` \| `"hour"` \| `"minute"` \| `"second"` \| `"number"` \| null | The unit of `binSize`: `number` for numeric columns (default); `year`, `month`, `day` (default), `hour`, `minute` or `second` for date columns. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The group column and what depends on it, recomputed over the loaded data (absent when none). |
| `columnId` | integer |  |
| `table` | string |  |
| `name` | string |  |
| `dataType` | string | `string` (list groups), `int64`, `double` or `dateTime` (bins). |
| `expression` | string | The DAX expression of the group column. |
| `definition` | GroupDefinitionOut | A group column's definition. |

Examples:

- Group categories: `{"docId":"d1","table":"Products","column":"Category","groups":[{"name":"Outdoor","values":["Camping","Hiking"]}],"other":"Other"}`
- Price bins of 100: `{"docId":"d1","table":"Products","column":"List Price","binSize":100}`
- Launch dates in 10 bins: `{"docId":"d1","table":"Products","column":"Launch Date","binCount":10}`

### `model.group.update`

**Edit groups.** Redefines a group or bin column (its groups, Other group, bin size or count) and optionally renames it, as one undoable edit.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `columnId` (optional) | integer \| null | The group column's id (instead of `table` and `column`). |
| `table` (optional) | string \| null | The group column's table. |
| `column` (optional) | string \| null | The group column. |
| `name` (optional) | string \| null | A new name for the group column (DAX that refers to it is rewritten). |
| `groups` (optional) | GroupParam[] \| null | New groups of a list group (replaces the definition, with `other`). |
| `other` (optional) | string \| null | With `groups`: the name of the group of the other values (absent: they keep their own value). |
| `binSize` (optional) | number \| null | A new bin size (replaces the definition, with `unit`). |
| `binCount` (optional) | integer \| null | A new bin count (the size is computed from the loaded values). |
| `unit` (optional) | `"year"` \| `"month"` \| `"day"` \| `"hour"` \| `"minute"` \| `"second"` \| `"number"` \| null | The unit of `binSize` (see `model.group.create`). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The group column and what depends on it, recomputed over the loaded data (absent when none). |
| `columnId` | integer |  |
| `table` | string |  |
| `name` | string |  |
| `dataType` | string | `string` (list groups), `int64`, `double` or `dateTime` (bins). |
| `expression` | string | The DAX expression of the group column. |
| `definition` | GroupDefinitionOut | A group column's definition. |

Examples:

- Change the bin size: `{"docId":"d1","table":"Products","column":"List Price (bins)","binSize":250}`
- Rename a group column: `{"docId":"d1","table":"Products","column":"Category (groups)","name":"Category Group"}`

### `model.calcGroup.create`

**Create a calculation group.** Adds a calculation group in Power BI Desktop's shape (Name column sorted by a hidden Ordinal) with its items; turns on discourage implicit measures in the same undo step.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `name` (optional) | string \| null | The table name, not used by another table (default `Calculation group`, numbered when taken). |
| `column` (optional) | string \| null | The name of the column holding the items' names (default `Name`). |
| `precedence` (optional) | integer \| null | Higher applies first when several groups apply to a measure; each group needs its own (default: one more than the model's highest, 0 for the first group). |
| `description` (optional) | string \| null | The table's description. |
| `items` (optional) | CalcItemParam[] \| null | The items, in order (default: one `Calculation item` returning `SELECTEDMEASURE()`, as Power BI Desktop creates; `[]` for none). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `warnings`? | string[] | Problems that did not stop the edit (DAX that does not parse: the item returns an error until it is fixed); absent when none. |
| `group` | CalcGroupOut | The group after the edit. |

Examples:

- A group with Desktop's first item: `{"docId":"d1"}`
- Time calculations: `{"docId":"d1","name":"Time Calc","column":"Time Calculation","precedence":10,"items":[{"name":"Current","expression":"SELECTEDMEASURE()"},{"name":"YTD","expression":"CALCULATE(SELECTEDMEASURE(), DATESYTD('Date'[Date]))"}]}`

### `model.calcGroup.update`

**Change a calculation group.** Sets a calculation group's precedence, description and selection expressions (multiple or empty, no selection; null clears) as one undoable edit.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The calculation group's table name. |
| `precedence` (optional) | integer \| null | Unique in the model. |
| `description` (optional) | string \| null | The table's description (`""` clears it). |
| `multipleOrEmptySelectionExpression` (optional) | SelectionExpressionParam \| null | Applied when several items, or none that exists, are selected (`null` clears it). |
| `noSelectionExpression` (optional) | SelectionExpressionParam \| null | Applied when the group's column is not filtered (`null` clears it). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `warnings`? | string[] | Problems that did not stop the edit (DAX that does not parse: the item returns an error until it is fixed); absent when none. |
| `group` | CalcGroupOut | The group after the edit. |

Examples:

- Precedence: `{"docId":"d1","table":"Time Calc","precedence":20}`
- Blank when several items are selected: `{"docId":"d1","table":"Time Calc","multipleOrEmptySelectionExpression":{"expression":"BLANK()"}}`
- Clear the no-selection expression: `{"docId":"d1","table":"Time Calc","noSelectionExpression":null}`

### `model.calcGroup.delete`

**Delete a calculation group.** Deletes a calculation group with its items as one undoable edit and lists what referred to it; dryRun only lists them. Discourage implicit measures stays on, as in Desktop.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The calculation group's table name. |
| `dryRun` (optional) | boolean | Only list what refers to the group (DAX, report fields and filters on its column); the document is unchanged. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `objectId` | integer |  |
| `kind` | string | `column`, `table` or `hierarchy`. |
| `table` | string | The table, or the column's or hierarchy's table. |
| `name` | string |  |
| `dryRun` | boolean |  |
| `dependents` | DependentOut[] | What refers to the object and breaks once it is deleted (DAX, report fields). A table's own measures, columns and expressions go with it and are not listed, nor is what is in `removed`. |
| `removed` | string[] | What is deleted with the object: for a table, the relationships that join it and the role row filters on it; for a column, the relationships on it, its hierarchy levels (and a hierarchy left without levels) and other columns' sort by it (see `requiresCascade`); for both, the auto date/time local date tables of the date columns (with their relationships), which need no cascade. |
| `requiresCascade` | boolean | `model.column.delete`: the column can only go with `cascade`, which also deletes what `removed` lists. |
| `warnings` | string[] | References that cannot be confirmed (DAX that does not parse, ambiguous unqualified names, M queries naming a table). |

Examples:

- What a delete breaks: `{"docId":"d1","table":"Time Calc","dryRun":true}`
- Delete: `{"docId":"d1","table":"Time Calc"}`

### `model.calcItem.create`

**Create a calculation item.** Adds a calculation item as one undoable edit and renumbers the items; the group's column has the row at once. DAX that does not parse is kept with a warning.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The calculation group's table name. |
| `name` | string | The item's name, unique in the group. |
| `expression` | string | The DAX expression; `SELECTEDMEASURE()` is the measure it applies to. |
| `description` (optional) | string \| null |  |
| `formatStringDefinition` (optional) | string \| null | A DAX expression returning the format string of the item's results. |
| `index` (optional) | integer \| null | Its position, 0 first (default: last). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `warnings`? | string[] | Problems that did not stop the edit (DAX that does not parse: the item returns an error until it is fixed); absent when none. |
| `group` | CalcGroupOut | The group after the edit. |

Examples:

- Prior year: `{"docId":"d1","table":"Time Calc","name":"PY","expression":"CALCULATE(SELECTEDMEASURE(), SAMEPERIODLASTYEAR('Date'[Date]))"}`

### `model.calcItem.update`

**Change a calculation item.** Renames a calculation item or sets its expression, description or format string expression ("" clears) as one undoable edit; DAX that does not parse is kept with a warning.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The calculation group's table name. |
| `item` | string | The item's current name. |
| `name` (optional) | string \| null | A new name, unique in the group. DAX and report filters naming the item's old value are not rewritten. |
| `expression` (optional) | string \| null |  |
| `description` (optional) | string \| null | `""` clears it. |
| `formatStringDefinition` (optional) | string \| null | A DAX expression returning the format string of the item's results (`""` clears it). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `warnings`? | string[] | Problems that did not stop the edit (DAX that does not parse: the item returns an error until it is fixed); absent when none. |
| `group` | CalcGroupOut | The group after the edit. |

Examples:

- Expression: `{"docId":"d1","table":"Time Calc","item":"YTD","expression":"CALCULATE(SELECTEDMEASURE(), DATESYTD('Date'[Date], \"6/30\"))"}`
- Dynamic format string: `{"docId":"d1","table":"Time Calc","item":"YoY %","formatStringDefinition":"\"0.0%\""}`

### `model.calcItem.delete`

**Delete a calculation item.** Deletes a calculation item as one undoable edit and numbers the others again in order; the group's column loses the row at once.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The calculation group's table name. |
| `item` | string | The item's name. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `warnings`? | string[] | Problems that did not stop the edit (DAX that does not parse: the item returns an error until it is fixed); absent when none. |
| `group` | CalcGroupOut | The group after the edit. |

Examples:

- Delete: `{"docId":"d1","table":"Time Calc","item":"PY"}`

### `model.calcItem.move`

**Move a calculation item.** Moves a calculation item to another position as one undoable edit and numbers the items again in order (the group's column sorts by them).

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The calculation group's table name. |
| `item` | string | The item's name. |
| `index` | integer | Its new position, 0 first (past the end: last). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `warnings`? | string[] | Problems that did not stop the edit (DAX that does not parse: the item returns an error until it is fixed); absent when none. |
| `group` | CalcGroupOut | The group after the edit. |

Examples:

- First: `{"docId":"d1","table":"Time Calc","item":"YTD","index":0}`

### `model.fieldParameter.create`

**Create a field parameter.** Adds a field parameter (Modeling → New parameter → Fields) in Power BI Desktop's shape: a calculated table of NAMEOF references with display names and an order, computed at once; one undo step.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `name` (optional) | string \| null | The table name, not used by another table (default `Parameter`, numbered when taken); also the display column's name. |
| `fields` | FieldParameterFieldParam[] | The measures and columns, in order (at least one). |
| `description` (optional) | string \| null | The table's description. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `parameter` | FieldParameterOut | The field parameter after the edit. |

Examples:

- Switch a chart between two measures: `{"docId":"d1","name":"Sales Metric","fields":[{"table":"Orders","field":"Total Sales"},{"table":"Orders","field":"Units Sold"}]}`

### `model.fieldParameter.update`

**Change a field parameter.** Sets a field parameter's fields (which, their order and display names) and description as one undoable edit; the table is computed again at once, its columns and lineage tags kept.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The field parameter's table name. |
| `fields` (optional) | FieldParameterFieldParam[] \| null | The new fields, in order (at least one): they replace the parameter's, numbered 0, 1, …. |
| `description` (optional) | string \| null | The table's description (`""` clears it). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `parameter` | FieldParameterOut | The field parameter after the edit. |

Examples:

- Reorder and rename: `{"docId":"d1","table":"Sales Metric","fields":[{"table":"Orders","field":"Units Sold","displayName":"Units"},{"table":"Orders","field":"Total Sales","displayName":"Sales"}]}`

### `model.whatIf.create`

**Create a what-if parameter.** Adds a what-if parameter in Power BI Desktop's shape: a GENERATESERIES table, a `<Name> Value` measure and optionally a single value slider on a page; one undo step.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `name` (optional) | string \| null | The table name, not used by another table (default `Parameter`, numbered when taken); also the column's name. The measure is `<name> Value`. |
| `dataType` (optional) | `"whole"` \| `"decimal"` \| `"fixed"` | Whole (default), decimal or fixed decimal number. |
| `minimum` | number | The first value. |
| `maximum` | number | The last value (kept when the increment reaches it exactly). |
| `increment` | number | The gap between two values (greater than 0). |
| `default` (optional) | number \| null | The measure's value when no single value is selected (between the minimum and the maximum; absent: blank). The slider starts on it. |
| `addSlicer` (optional) | boolean | Also add a single value slider on the parameter to a report page (Desktop's "Add slicer to this page"). |
| `report` (optional) | string \| null | The slider's report (default: the first). |
| `page` (optional) | string \| null | The slider's page (name, display name or position; default: the active page). |
| `description` (optional) | string \| null | The table's description. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `parameter` | WhatIfOut | The parameter after the edit. |
| `slicer`? | WhatIfSlicerOut \| null | The single value slider `model.whatIf.create` added. |
| `warnings`? | string[] | Notes that did not stop the edit (more values than Power BI Desktop shows in a slicer); absent when none. |

Examples:

- A discount from 0 to 50 % in steps of 5, with a slider: `{"docId":"d1","name":"Discount","minimum":0,"maximum":50,"increment":5,"default":10,"addSlicer":true}`

### `model.whatIf.update`

**Change a what-if parameter.** Sets a what-if parameter's data type, range, increment, default and description as one undo step; the table is computed again, columns and lineage tags kept.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `tableId` (optional) | integer \| null | The table's id (instead of `table`). |
| `table` (optional) | string \| null | The what-if parameter's table name. |
| `dataType` (optional) | `"whole"` \| `"decimal"` \| `"fixed"` \| null | The new data type (default: unchanged). |
| `minimum` (optional) | number \| null |  |
| `maximum` (optional) | number \| null |  |
| `increment` (optional) | number \| null |  |
| `default` (optional) | number \| null | The new default. |
| `clearDefault` (optional) | boolean | Remove the default (the measure returns blank without a single selection). |
| `description` (optional) | string \| null | The table's description (`""` clears it). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none). |
| `parameter` | WhatIfOut | The parameter after the edit. |
| `slicer`? | WhatIfSlicerOut \| null | The single value slider `model.whatIf.create` added. |
| `warnings`? | string[] | Notes that did not stop the edit (more values than Power BI Desktop shows in a slicer); absent when none. |

Examples:

- Widen the range: `{"docId":"d1","table":"Discount","maximum":80,"default":20}`

### `security.role.create`

**Create a security role.** Adds a row-level security role (Modeling → Manage roles → New) with its table filters (DAX or simple rules) and members as text.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `name` (optional) | string \| null | The role name, not used by another role (default `Untitled`, numbered when taken). |
| `description` (optional) | string \| null |  |
| `modelPermission` (optional) | string \| null | `read` (default, as Power BI Desktop), `readRefresh`, `refresh`, `administrator` or `none`. |
| `members` (optional) | string[] | Members as text (user or group names; usually assigned in the Power BI service). |
| `tablePermissions` (optional) | TablePermissionParam[] | Table filters, one per table. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `warnings`? | string[] | Problems that did not stop the edit (a filter whose DAX does not parse: "View as" with the role shows no rows until it is fixed); absent when none. |
| `role`? | SecurityRoleOut \| null | The role after the edit (absent after `security.role.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it follows renamed and deleted roles and applies changed filters at once). |

Examples:

- An empty role named Untitled: `{"docId":"d1"}`
- A region role with a DAX filter: `{"docId":"d1","name":"Region East","tablePermissions":[{"table":"Stores","filterExpression":"Stores[Region] = \"East\""}]}`
- A role built from rules: `{"docId":"d1","name":"Big stores","members":["ann@contoso.com"],"tablePermissions":[{"table":"Stores","rules":[{"column":"Region","operator":"in","values":["East","West"]}]}]}`

### `security.role.update`

**Change a security role.** Renames a row-level security role or changes its description, model permission or members (as text) in one undo step; "View as" follows a rename.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `role` | string | The role to change (its name, case-insensitive). |
| `name` (optional) | string \| null | A new name, not used by another role (rename). |
| `description` (optional) | string \| null | The description (`null` or empty clears it). |
| `modelPermission` (optional) | string \| null | `read`, `readRefresh`, `refresh`, `administrator` or `none`. |
| `members` (optional) | string[] \| null | The members as text, replacing the list (`[]` removes them all); kept members keep their member type and identity provider. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `warnings`? | string[] | Problems that did not stop the edit (a filter whose DAX does not parse: "View as" with the role shows no rows until it is fixed); absent when none. |
| `role`? | SecurityRoleOut \| null | The role after the edit (absent after `security.role.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it follows renamed and deleted roles and applies changed filters at once). |

Examples:

- Rename: `{"docId":"d1","role":"Untitled","name":"Region East"}`
- Members and description: `{"docId":"d1","role":"Region East","description":"Eastern stores","members":["ann@contoso.com","East managers"]}`

### `security.role.delete`

**Delete a security role.** Deletes a row-level security role with its table filters (undoable); it leaves an active "View as".

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `role` | string | The role to delete (its name, case-insensitive). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `warnings`? | string[] | Problems that did not stop the edit (a filter whose DAX does not parse: "View as" with the role shows no rows until it is fixed); absent when none. |
| `role`? | SecurityRoleOut \| null | The role after the edit (absent after `security.role.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it follows renamed and deleted roles and applies changed filters at once). |

Examples:

- Delete a role: `{"docId":"d1","role":"Region East"}`

### `security.role.setTablePermission`

**Set a role's table filter.** Sets or clears a role's DAX row filter on one table, given as DAX or as simple rules (column, operator, values) compiled to DAX; object-level security on the table is kept.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `role` | string | The role (its name, case-insensitive). |
| `table` | string | The filtered table. |
| `filterExpression` (optional) | string \| null | The DAX row filter (a row is visible when it is TRUE); `null` or empty clears the table's filter. Give this or `rules`. |
| `rules` (optional) | FilterRuleParam[] \| null | Simple rules compiled to the DAX filter, instead of `filterExpression`. |
| `ruleJoin` (optional) | `"and"` \| `"or"` \| null | How `rules` combine (default `and`). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `warnings`? | string[] | Problems that did not stop the edit (a filter whose DAX does not parse: "View as" with the role shows no rows until it is fixed); absent when none. |
| `role`? | SecurityRoleOut \| null | The role after the edit (absent after `security.role.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it follows renamed and deleted roles and applies changed filters at once). |

Examples:

- A DAX filter: `{"docId":"d1","role":"Region East","table":"Stores","filterExpression":"Stores[Region] = \"East\""}`
- Rules: `{"docId":"d1","role":"Region East","table":"Stores","rules":[{"column":"Region","operator":"equals","values":["East"]},{"column":"Store Name","operator":"isNotBlank"}]}`
- Clear the filter: `{"docId":"d1","role":"Region East","table":"Stores","filterExpression":null}`

### `security.role.setObjectPermission`

**Set a role's object-level security.** Hides a table or columns from a role's users (object-level security, metadataPermission none) or shows them again (read or default); the table's row filter is kept.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `role` | string | The role (its name, case-insensitive). |
| `table` | string | The secured table. |
| `metadataPermission` (optional) | `"none"` \| `"read"` \| `"default"` \| null | The table's object-level security (absent: unchanged). |
| `columnPermissions` (optional) | ColumnPermissionParam[] | Column settings to apply, in order (others unchanged). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `warnings`? | string[] | Problems that did not stop the edit (a filter whose DAX does not parse: "View as" with the role shows no rows until it is fixed); absent when none. |
| `role`? | SecurityRoleOut \| null | The role after the edit (absent after `security.role.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it follows renamed and deleted roles and applies changed filters at once). |

Examples:

- Hide a column: `{"docId":"d1","role":"Auditor","table":"Customers","columnPermissions":[{"column":"Email","metadataPermission":"none"}]}`
- Hide a table: `{"docId":"d1","role":"Auditor","table":"Web Sessions","metadataPermission":"none"}`
- Show them again: `{"docId":"d1","role":"Auditor","table":"Customers","metadataPermission":"default","columnPermissions":[{"column":"Email","metadataPermission":"default"}]}`

### `model.perspective.create`

**Create a perspective.** Adds a perspective: tables with all or selected columns, measures and hierarchies (a DashCraft addition; Desktop has no perspective editor).

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `name` (optional) | string \| null | The perspective name, not used by another perspective (default `Perspective`, numbered when taken). |
| `description` (optional) | string \| null |  |
| `tables` (optional) | PerspectiveTableParam[] | Its tables, each with all its objects or selected ones. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `perspective`? | PerspectiveOut \| null | The perspective after the edit (absent after `model.perspective.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it follows a renamed perspective and drops a deleted one). |

Examples:

- An empty perspective: `{"docId":"d1"}`
- Store sales: `{"docId":"d1","name":"Store sales","tables":[{"table":"Stores","includeAll":true},{"table":"Orders","measures":["Total Sales"]}]}`

### `model.perspective.update`

**Change a perspective.** Renames a perspective, changes its description or sets its tables, columns, measures and hierarchies in one undo step; "View as" follows a rename.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `perspective` | string | The perspective to change (its name, case-insensitive). |
| `name` (optional) | string \| null | A new name, not used by another perspective (rename). |
| `description` (optional) | string \| null | The description (`null` or empty clears it). |
| `tables` (optional) | PerspectiveTableParam[] \| null | The membership, replacing it (`[]` empties the perspective); kept tables and members keep their annotations and unknown properties. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `perspective`? | PerspectiveOut \| null | The perspective after the edit (absent after `model.perspective.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it follows a renamed perspective and drops a deleted one). |

Examples:

- Rename: `{"docId":"d1","perspective":"Perspective","name":"Store sales"}`
- Set the membership: `{"docId":"d1","perspective":"Store sales","tables":[{"table":"Stores","columns":["Store Name","Region"],"hierarchies":["Geography"]}]}`

### `model.perspective.delete`

**Delete a perspective.** Deletes a perspective (undoable); it leaves an active "View as".

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `perspective` | string | The perspective to delete (its name, case-insensitive). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `perspective`? | PerspectiveOut \| null | The perspective after the edit (absent after `model.perspective.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it follows a renamed perspective and drops a deleted one). |

Examples:

- Delete a perspective: `{"docId":"d1","perspective":"Store sales"}`

### `model.culture.create`

**Add a culture.** Adds a culture (a language such as pt-PT) to translate captions, descriptions and display folders into (a DashCraft addition; Desktop has no translation editor).

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `name` | string | The culture name: a language tag such as `pt-PT` or `de-DE`, not used by another culture. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `culture`? | CultureOut \| null | The culture after the edit (absent after `model.culture.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it drops a deleted culture). |

Examples:

- Portuguese (Portugal): `{"docId":"d1","name":"pt-PT"}`

### `model.culture.delete`

**Delete a culture.** Deletes a culture with its translations (undoable); it leaves an active "View as".

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `culture` | string | The culture to delete (its name, case-insensitive). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `culture`? | CultureOut \| null | The culture after the edit (absent after `model.culture.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it drops a deleted culture). |

Examples:

- Delete a culture: `{"docId":"d1","culture":"pt-PT"}`

### `model.translation.set`

**Set a translation.** Sets or clears the translated caption, description and/or display folder of the model, a table, column, measure, hierarchy or level in a culture, in one undo step.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `culture` | string | The culture (its name, case-insensitive). |
| `table` (optional) | string \| null | The table, or the table of the column, measure, hierarchy or level. Absent: the model itself. |
| `column` (optional) | string \| null | A column of `table`. |
| `measure` (optional) | string \| null | A measure of `table`. |
| `hierarchy` (optional) | string \| null | A hierarchy of `table` (with `level`: a level of it). |
| `level` (optional) | string \| null | A level of `hierarchy`. |
| `caption` (optional) | string \| null | The translated caption (`null` or empty clears it). |
| `description` (optional) | string \| null | The translated description (`null` or empty clears it). |
| `displayFolder` (optional) | string \| null | The translated display folder of a column, measure or hierarchy (`null` or empty clears it). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `culture`? | CultureOut \| null | The culture after the edit (absent after `model.culture.delete`). |
| `viewAs` | ViewAsOut | The "View as" state after the edit (it drops a deleted culture). |

Examples:

- Caption of a table: `{"docId":"d1","culture":"pt-PT","table":"Stores","caption":"Lojas"}`
- Caption and display folder of a measure: `{"docId":"d1","culture":"pt-PT","table":"Orders","measure":"Total Sales","caption":"Vendas totais","displayFolder":"Vendas"}`
- Clear a column caption: `{"docId":"d1","culture":"pt-PT","table":"Stores","column":"Region","caption":null}`

### `model.synonyms.set`

**Set Q&A synonyms.** Sets the Q&A synonyms of a table, column or measure in a culture's linguistic schema (the default culture when none is named), in one undo step; other terms and the rest of the schema are kept.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `culture` (optional) | string \| null | The culture (its name, case-insensitive). Absent: the model's default culture (`en-US` when it has none), added in the same undo step when the model does not have it yet. |
| `table` | string | The table, or the table of the column or measure. |
| `column` (optional) | string \| null | A column of `table`. |
| `measure` (optional) | string \| null | A measure of `table`. |
| `synonyms` | string[] | The synonyms Q&A should use for the object, in order (an empty list removes them all). Blank and repeated (ignoring case) ones are ignored; at most 256 of at most 512 characters. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `createdCulture`? | boolean | The culture was added by this edit (the default culture was missing). |
| `synonyms` | string[] | The object's synonyms after the edit. |
| `culture`? | SynonymCultureOut \| null | The culture's linguistic schema after the edit. |

Examples:

- Synonyms of a table: `{"docId":"d1","table":"Stores","synonyms":["shops","outlets"]}`
- Synonyms of a measure in a culture: `{"docId":"d1","culture":"en-US","table":"Orders","measure":"Total Sales","synonyms":["revenue","turnover"]}`
- Remove the synonyms of a column: `{"docId":"d1","table":"Stores","column":"Region","synonyms":[]}`

### `model.function.create`

**Create a function.** Adds a user-defined DAX function to the model, `(params) => body`, that measures, calculated columns and queries call by name.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `name` | string | The function name: a letter or `_` first, then letters, digits, `_` or `.` (`Sales.Net`); not used by another function or a DAX function. |
| `expression` | string | The definition, `(params) => body`, e.g. `(amount) => amount * 0.9`. |
| `description` (optional) | string \| null |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `function`? | FunctionOut \| null | The function after the edit (absent after `model.function.delete`). |
| `dryRun`? | boolean | `model.function.delete` with `dryRun`: nothing was changed. |
| `dependents`? | DependentOut[] | After a delete or a rename: the DAX that calls the function by its old name and fails until it is changed (absent when none). |
| `warnings`? | string[] | Problems that did not stop the edit: a definition that does not parse, callers that cannot be confirmed (absent when none). |

Examples:

- A net amount function: `{"docId":"d1","name":"Sales.Net","expression":"(amount) => amount * 0.9"}`
- Typed parameters and a description: `{"docId":"d1","name":"Ratio","expression":"(num : SCALAR NUMERIC VAL, den : SCALAR NUMERIC VAL) => DIVIDE ( num, den )","description":"num / den, BLANK when den is 0"}`

### `model.function.update`

**Change a function.** Renames a user-defined function or changes its definition or description in one undo step; the calculated columns that call it are recomputed.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `function` | string | The function to change (its name, case-insensitive). |
| `name` (optional) | string \| null | A new name, not used by another function (rename). DAX that calls the old name is not rewritten; it is listed in `dependents`. |
| `expression` (optional) | string \| null | A new definition, `(params) => body`. |
| `description` (optional) | string \| null | The description (`null` or empty clears it). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `function`? | FunctionOut \| null | The function after the edit (absent after `model.function.delete`). |
| `dryRun`? | boolean | `model.function.delete` with `dryRun`: nothing was changed. |
| `dependents`? | DependentOut[] | After a delete or a rename: the DAX that calls the function by its old name and fails until it is changed (absent when none). |
| `warnings`? | string[] | Problems that did not stop the edit: a definition that does not parse, callers that cannot be confirmed (absent when none). |

Examples:

- Change the definition: `{"docId":"d1","function":"Sales.Net","expression":"(amount) => amount * 0.8"}`
- Rename: `{"docId":"d1","function":"Sales.Net","name":"Sales.NetAmount"}`

### `model.function.delete`

**Delete a function.** Deletes a user-defined function (undoable) and lists the measures, columns, tables and functions that call it, which fail until they are changed; `dryRun` only lists them.

_mutates the document, agent-safe; since 0.7.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `function` | string | The function to delete (its name, case-insensitive). |
| `dryRun` (optional) | boolean | List what calls the function without deleting it. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `function`? | FunctionOut \| null | The function after the edit (absent after `model.function.delete`). |
| `dryRun`? | boolean | `model.function.delete` with `dryRun`: nothing was changed. |
| `dependents`? | DependentOut[] | After a delete or a rename: the DAX that calls the function by its old name and fails until it is changed (absent when none). |
| `warnings`? | string[] | Problems that did not stop the edit: a definition that does not parse, callers that cannot be confirmed (absent when none). |

Examples:

- What calls it: `{"docId":"d1","function":"Sales.Net","dryRun":true}`
- Delete a function: `{"docId":"d1","function":"Sales.Net"}`

### `model.hierarchy.create`

**Create a hierarchy.** Adds a user hierarchy over columns of a table as one undoable edit; levels are listed top first and named after their columns unless named.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `table` | string | The hierarchy's table. |
| `name` | string | The hierarchy name: not a column, measure or hierarchy of `table`. |
| `levels` | LevelParam[] | The levels, top level first: different columns of `table`. |
| `displayFolder` (optional) | string \| null |  |
| `description` (optional) | string \| null |  |
| `isHidden` (optional) | boolean |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `hierarchyId` | integer |  |
| `table` | string |  |
| `name` | string |  |
| `levelIds` | integer[] | The levels' ids, top level first. |

Examples:

- Region over store: `{"docId":"d1","table":"Stores","name":"Places","levels":[{"column":"Region"},{"column":"Store Name","name":"Store"}]}`

### `model.hierarchy.delete`

**Delete a hierarchy.** Deletes a user hierarchy with its levels as one undoable edit and lists the report fields that used it; dryRun only lists them.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `hierarchyId` (optional) | integer \| null | The hierarchy's id (instead of `table` and `hierarchy`). |
| `table` (optional) | string \| null | The hierarchy's table. |
| `hierarchy` (optional) | string \| null | The hierarchy's name. |
| `dryRun` (optional) | boolean | Only list the report fields that use the hierarchy; the document is unchanged. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `objectId` | integer |  |
| `kind` | string | `column`, `table` or `hierarchy`. |
| `table` | string | The table, or the column's or hierarchy's table. |
| `name` | string |  |
| `dryRun` | boolean |  |
| `dependents` | DependentOut[] | What refers to the object and breaks once it is deleted (DAX, report fields). A table's own measures, columns and expressions go with it and are not listed, nor is what is in `removed`. |
| `removed` | string[] | What is deleted with the object: for a table, the relationships that join it and the role row filters on it; for a column, the relationships on it, its hierarchy levels (and a hierarchy left without levels) and other columns' sort by it (see `requiresCascade`); for both, the auto date/time local date tables of the date columns (with their relationships), which need no cascade. |
| `requiresCascade` | boolean | `model.column.delete`: the column can only go with `cascade`, which also deletes what `removed` lists. |
| `warnings` | string[] | References that cannot be confirmed (DAX that does not parse, ambiguous unqualified names, M queries naming a table). |

Examples:

- What uses a hierarchy: `{"docId":"d1","table":"Stores","hierarchy":"Geography","dryRun":true}`
- Delete by id: `{"docId":"d1","hierarchyId":57}`

### `model.hierarchy.update`

**Change a hierarchy.** Renames a user hierarchy, sets its description, display folder or hidden flag, and adds, removes, reorders or renames its levels as one undoable edit; report fields follow renamed levels.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `hierarchyId` (optional) | integer \| null | The hierarchy's id (instead of `table` and `hierarchy`). |
| `table` (optional) | string \| null | The hierarchy's table. |
| `hierarchy` (optional) | string \| null | The hierarchy's name. |
| `name` (optional) | string \| null | A new name: not a column, measure or other hierarchy of the table. Report fields that use the hierarchy follow. |
| `description` (optional) | string \| null | The description; empty clears it. |
| `displayFolder` (optional) | string \| null | The display folder (`A\B` nests); empty clears it. |
| `isHidden` (optional) | boolean \| null |  |
| `levels` (optional) | UpdateLevelParam[] \| null | All the levels in their new order, top first: kept levels by `levelId`, new ones by column; levels left out are removed. Omitted: the levels stay as they are. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `hierarchyId` | integer |  |
| `table` | string |  |
| `name` | string |  |
| `levelIds` | integer[] | The levels' ids, top level first. |

Examples:

- Hide and move to a folder: `{"docId":"d1","table":"Stores","hierarchy":"Geography","isHidden":true,"displayFolder":"Places\\Hierarchies"}`
- Rename a level and add one below it: `{"docId":"d1","hierarchyId":57,"levels":[{"levelId":58,"name":"Area"},{"levelId":59},{"column":"Store ID","name":"Code"}]}`

### `model.diagram.update`

**Edit Model view layouts.** Moves table cards, adds and removes tables (with their related tables), and creates, renames and deletes Model view layouts, as one undo step; saved in diagramLayout.json.

_mutates the document, agent-safe; since 0.6.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `operations` | DiagramOperation[] | Applied in order as one undo step. |
| `label` (optional) | string \| null | Undo label (default "Edit layout"). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `diagram` | ModelDiagramOut | The layouts after the edit. |

Examples:

- Move a table card: `{"docId":"d1","operations":[{"type":"placeTables","tables":[{"table":"Orders","x":320,"y":40}]}]}`
- New layout with a table and its related tables: `{"docId":"d1","operations":[{"type":"createLayout","name":"Sales","tables":[{"table":"Orders"}],"related":true}]}`
- Rename a layout: `{"docId":"d1","operations":[{"type":"renameLayout","layout":"Layout 1","newName":"Customers"}]}`

### `report.visual.move`

**Move a visual.** Moves a visual or a visual group (with the visuals in it) on its page as one undoable edit.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` | string | The visual's name (see `report.visuals`). |
| `x` (optional) | number \| null | New left edge (page units, as in `report.visuals`); unchanged when absent. |
| `y` (optional) | number \| null | New top edge; unchanged when absent. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `visual` | string | The visual's name. |
| `position` | PositionOut | The visual's position after the edit (page units, as in `report.visuals`). |
| `members` | MemberPositionOut[] | For a visual group: the visuals in it whose position changed with it, with their new positions (as in `report.visuals`: stored relative to their group when the file does so). |

Examples:

- Move a visual: `{"docId":"d1","page":"1","visual":"f7a9c9413fef68532313","x":40,"y":120}`

### `report.visual.resize`

**Resize a visual.** Resizes a visual or a visual group (top-left corner fixed unless x or y is given; the visuals in a group scale with it unless it scrolls) as one undoable edit.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |
| `page` (optional) | string \| null | Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. |
| `visual` | string | The visual's name (see `report.visuals`). |
| `width` (optional) | number \| null | New width (page units, > 0); unchanged when absent. |
| `height` (optional) | number \| null | New height (> 0); unchanged when absent. |
| `x` (optional) | number \| null | New left edge, for a resize from the left side; unchanged when absent. |
| `y` (optional) | number \| null | New top edge, for a resize from the top side; unchanged when absent. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `visual` | string | The visual's name. |
| `position` | PositionOut | The visual's position after the edit (page units, as in `report.visuals`). |
| `members` | MemberPositionOut[] | For a visual group: the visuals in it whose position changed with it, with their new positions (as in `report.visuals`: stored relative to their group when the file does so). |

Examples:

- Resize a visual: `{"docId":"d1","page":"1","visual":"f7a9c9413fef68532313","width":320,"height":180}`

### `report.visual.add`

**Add a visual.** Adds a new visual container to a report page as one undoable edit.

_mutates the document, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `page` (optional) | string \| null |  |
| `visualType` | string | PBIR visual type (e.g. `clusteredColumnChart`, `card`, `tableEx`). |
| `x` (optional) | number \| null |  |
| `y` (optional) | number \| null |  |
| `width` (optional) | number \| null |  |
| `height` (optional) | number \| null |  |
| `name` (optional) | string \| null | Optional explicit folder ID; defaults to a fresh 20-hex identifier. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `page` | string |  |
| `visual` | string |  |
| `visualType` | string |  |
| `fields` | BoundFieldOut[] |  |

Examples:

- Add a column chart: `{"docId":"d1","page":"1","visualType":"clusteredColumnChart","x":40,"y":40,"width":400,"height":280}`

### `report.visual.delete`

**Delete a visual.** Removes a visual from a report page as one undoable edit.

_mutates the document, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `page` (optional) | string \| null |  |
| `visual` | string |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `warnings`? | string[] | `doc.applyEdits`: problems that did not stop the edits (a measure's DAX that does not parse); absent when none. |

Examples:

- Delete a visual: `{"docId":"d1","page":"1","visual":"f7a9c9413fef68532313"}`

### `report.visual.changeType`

**Change visual type.** Switches a visual's visualType and prunes incompatible wells as one undoable edit.

_mutates the document, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `page` (optional) | string \| null |  |
| `visual` | string |  |
| `visualType` | string |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `page` | string |  |
| `visual` | string |  |
| `visualType` | string |  |
| `fields` | BoundFieldOut[] |  |

Examples:

- Switch to pie chart: `{"docId":"d1","page":"1","visual":"v1","visualType":"pieChart"}`

### `report.visual.addField`

**Bind field to visual well.** Adds a model column or measure to a visual's data well as one undoable edit.

_mutates the document, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `page` (optional) | string \| null |  |
| `visual` | string |  |
| `role` | string | Well role (`Category`, `Series`, `Y`, `Values`, `Rows`, `Columns`, …). |
| `field` | string | Field reference: `Table[Column]`, `[Measure]`, `Table[Measure]`, or `Table.Column`. |
| `index` (optional) | integer \| null |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `page` | string |  |
| `visual` | string |  |
| `visualType` | string |  |
| `fields` | BoundFieldOut[] |  |

Examples:

- Add column to axis: `{"docId":"d1","page":"1","visual":"v1","role":"Category","field":"Sales[Region]"}`

### `report.visual.removeField`

**Remove field from visual well.** Unbinds a field from a visual's data well as one undoable edit.

_mutates the document, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `page` (optional) | string \| null |  |
| `visual` | string |  |
| `role` | string |  |
| `index` | integer |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `page` | string |  |
| `visual` | string |  |
| `visualType` | string |  |
| `fields` | BoundFieldOut[] |  |

Examples:

- Remove first Category field: `{"docId":"d1","page":"1","visual":"v1","role":"Category","index":0}`

### `report.visual.moveField`

**Move or reorder visual field.** Reorders a bound field within its well or moves it across wells as one undoable edit.

_mutates the document, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `page` (optional) | string \| null |  |
| `visual` | string |  |
| `role` | string |  |
| `index` | integer |  |
| `toRole` (optional) | string \| null |  |
| `toIndex` (optional) | integer \| null |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `page` | string |  |
| `visual` | string |  |
| `visualType` | string |  |
| `fields` | BoundFieldOut[] |  |

Examples:

- Move first Y field to index 1: `{"docId":"d1","page":"1","visual":"v1","role":"Y","index":0,"toIndex":1}`

### `report.visual.setProperty`

**Set a visual formatting property.** Sets one Format pane property of a visual (in objects or visualContainerObjects, as Desktop encodes it) as one undoable edit.

_mutates the document, agent-safe; since 0.5.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `page` (optional) | string \| null |  |
| `visual` | string |  |
| `object` | string | Formatting object (`title`, `legend`, `valueAxis`, …). |
| `property` | string | Property of the object (`show`, `fontSize`, …). |
| `value` | any | The value: boolean, number, text, or a color (`"#RRGGBB"` or `{"themeColor": id, "percent": p}`), as listed by `report.visual.formatCatalog`. |
| `selector` (optional) | any | For `perMeasure` properties: the measure's selector from the catalog (`{"metadata": "Sum(Sales.Amount)"}`). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `page` | string |  |
| `visual` | string |  |
| `id` | string | `object.property`. |
| `value`? | any | The value set on the visual now (absent after a reset). |

Examples:

- Show the border: `{"docId":"d1","page":"1","visual":"f7a9c9413fef68532313","object":"border","property":"show","value":true}`
- Legend at the bottom: `{"docId":"d1","page":"1","visual":"v1","object":"legend","property":"position","value":"Bottom"}`
- Theme color for the title: `{"docId":"d1","page":"1","visual":"v1","object":"title","property":"fontColor","value":{"themeColor":2,"percent":-0.25}}`

### `report.visual.resetProperty`

**Reset a visual formatting property.** Removes one Format pane property from a visual so the theme or built-in default applies, as one undoable edit.

_mutates the document, agent-safe; since 0.5.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `page` (optional) | string \| null |  |
| `visual` | string |  |
| `object` | string |  |
| `property` | string |  |
| `selector` (optional) | any | For `perMeasure` properties: the measure's selector. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `page` | string |  |
| `visual` | string |  |
| `id` | string | `object.property`. |
| `value`? | any | The value set on the visual now (absent after a reset). |

Examples:

- Reset the title font size: `{"docId":"d1","page":"1","visual":"v1","object":"title","property":"fontSize"}`

### `report.page.add`

**Add report page.** Adds a new blank page to a report as one undoable edit.

_mutates the document, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `displayName` (optional) | string \| null |  |
| `name` (optional) | string \| null |  |
| `index` (optional) | integer \| null |  |
| `width` (optional) | number \| null |  |
| `height` (optional) | number \| null |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `page` | string |  |
| `displayName` | string |  |

Examples:

- Add a page: `{"docId":"d1","displayName":"Details"}`

### `report.page.rename`

**Rename report page.** Changes a report page's display name as one undoable edit.

_mutates the document, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `page` | string |  |
| `displayName` | string |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `page` | string |  |
| `displayName` | string |  |

Examples:

- Rename first page: `{"docId":"d1","page":"1","displayName":"Summary"}`

### `report.page.delete`

**Delete report page.** Removes a page from a report as one undoable edit.

_mutates the document, agent-safe; since 0.4.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string |  |
| `report` (optional) | string \| null |  |
| `page` | string |  |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `warnings`? | string[] | `doc.applyEdits`: problems that did not stop the edits (a measure's DAX that does not parse); absent when none. |

Examples:

- Delete page 2: `{"docId":"d1","page":"2"}`

### `report.state.persist`

**Save reading state.** Writes the applied slicer selections and changed filters into the report as one undoable edit, so a save keeps them; refused when persistent filters are off.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `report` (optional) | string \| null | Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `visuals` | string[] | The slicers (visual names) whose applied selection is now saved. |
| `filters` | string[] | The filter cards (filter names) whose condition is now saved. |
| `skipped` | string[] | Selections and filters that cannot be saved, with the reason. |

Examples:

- Keep the slicer selections: `{"docId":"d1"}`

### `doc.applyEdits`

**Apply document edits.** Applies a group of document edits atomically as one undoable history step.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `edits` | EditOperation[] | Edits applied atomically and undone as one history step. Names are resolved against the document before the first edit. |
| `label` (optional) | string \| null | The history step's label (`doc.history` `undoLabel` and `redoLabel`, at most 200 characters); default `Apply document edits`. |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `warnings`? | string[] | `doc.applyEdits`: problems that did not stop the edits (a measure's DAX that does not parse); absent when none. |

Examples:

- Update a measure and its description: `{"docId":"d1","edits":[{"type":"setMeasureExpression","measureId":42,"expression":"SUM(Orders[Amount])"},{"type":"setDescription","objectId":42,"text":"Total amount"}]}`
- Rename and edit a measure as one labelled step: `{"docId":"d1","label":"Edit measure 'Sales'","edits":[{"type":"renameObject","objectId":42,"newName":"Sales"},{"type":"updateMeasure","measureId":42,"expression":"SUM(Orders[Amount])"}]}`

### `doc.undo`

**Undo document edit.** Undoes the latest document edit.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `warnings`? | string[] | `doc.applyEdits`: problems that did not stop the edits (a measure's DAX that does not parse); absent when none. |

Examples:

- Undo the latest edit: `{"docId":"d1"}`

### `doc.redo`

**Redo document edit.** Reapplies the latest undone document edit.

_mutates the document, agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `changed` | boolean |  |
| `revision` | integer |  |
| `dirty` | boolean |  |
| `changedObjectIds` | integer[] |  |
| `recalculated`? | RecalculatedOut[] | The calculated tables and columns the edit recomputed over the loaded data, in order (absent when none); a failed one has no values until an edit or a refresh computes it again. |
| `warnings`? | string[] | `doc.applyEdits`: problems that did not stop the edits (a measure's DAX that does not parse); absent when none. |

Examples:

- Redo the latest undone edit: `{"docId":"d1"}`

### `doc.history`

**Document edit history.** Returns the document revision, dirty state and undo/redo availability.

_agent-safe; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |

Result:

| Field | Type | Description |
|---|---|---|
| `revision` | integer |  |
| `dirty` | boolean |  |
| `canUndo` | boolean |  |
| `canRedo` | boolean |  |
| `undoLabel`? | string \| null |  |
| `redoLabel`? | string \| null |  |

Examples:

- Current edit history: `{"docId":"d1"}`

### `doc.save`

**Save.** Saves the edits into the opened PBIP project, writing only changed files; files changed on disk since the open are a conflict unless overwrite.

_mutates the document, agent-safe, writes files; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `overwrite` (optional) | boolean | Save even if project files changed on disk since the open or last save: files DashCraft writes get the document's version, other files are kept. Without it such a save fails with `conflict`. |

Result:

| Field | Type | Description |
|---|---|---|
| `projectDir` | string | The project folder. |
| `written` | string[] | Files written, relative to the project folder. |
| `deleted` | string[] | Files deleted (e.g. the `.tmdl` file of a renamed table). |
| `overwritten` | FileChangeOut[] | Files changed on disk since the open or last save (only with `overwrite`). |
| `revision` | integer | The revision saved. |
| `dirty` | boolean | Whether the document has edits after the save (always `false`). |

Examples:

- Save the edits: `{"docId":"d1"}`
- Save over external changes: `{"docId":"d1","overwrite":true}`

### `doc.saveAs`

**Save As.** Saves the document, edits included, as a new PBIP project from any format and continues editing there: later doc.save writes to it; imported data is not carried over.

_mutates the document, long-running, agent-safe, writes files; since 0.3.0._

Parameters:

| Field | Type | Description |
|---|---|---|
| `docId` | string | The document id from `doc.open` (`d1`, …). |
| `outDir` | string | The new project folder (created if missing; must be empty unless `overwrite`). |
| `overwrite` (optional) | boolean | Write into a non-empty folder (files with the same paths are replaced, others kept). |

Result:

| Field | Type | Description |
|---|---|---|
| `projectDir` | string | The new project folder. |
| `pbipFile` | string | The project's `.pbip` file, relative to `projectDir`. |
| `files` | string[] | Files written, relative to `projectDir`. |
| `bytes` | integer |  |
| `previousFormat` | string | The format the document had before (`pbix`, `pbit`, `pbip`, …). |
| `revision` | integer | The revision saved. |
| `dirty` | boolean | Whether the document has edits after the save (always `false`). |
| `warnings` | string[] | What the new project does not carry over (imported data, a local data cache). |

Examples:

- Save as a new project: `{"docId":"d1","outDir":"target/tmp/acme-copy"}`
- Into an existing folder: `{"docId":"d1","outDir":"target/tmp/acme-copy","overwrite":true}`
