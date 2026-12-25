# `dashcraft` CLI reference

The `dashcraft` binary (crate `dashcraft-cli`) works offline: no network access (except the opt-in `ai.*` commands, [AI.md](AI.md)), no telemetry, and embedded scripts, custom visuals and connectors are never run. Inputs are detected by content, so any of these work: a `.pbip` file or project folder, a `*.SemanticModel` or `*.Report` folder, a `.pbix` (or an unzipped PBIX folder), a `.pbit`, a `model.bim`, a TMDL folder, and the other formats in [FORMATS.md](../FORMATS.md).

```sh
cargo build --release -p dashcraft-cli      # target/release/dashcraft
dashcraft --help                          # and dashcraft <command> --help
```

For task-oriented recipes (CI checks, golden comparisons, exports), see the [user guide](USER-GUIDE.md#cli-recipes).

## Commands

| Command | What it does |
|---|---|
| `dashcraft inspect <path> [--json] [--pretty] [--no-expressions]` | Model, reports and reader diagnostics, as a tree or as JSON with a stable schema |
| `dashcraft detect <path> [--json] [--pretty]` | Format detection only (signals and the items found) |
| `dashcraft open <path>` | Opens the file in the desktop app (`dashcraft-app`) |
| `dashcraft convert <path> --to pbip --out <dir> [--force]` | Writes a PBIP project (TMDL + PBIR) |
| `dashcraft convert <path> --to pbit --out <file> [--report <name>] [--force]` | Writes a PBIT template (model schema and one report, no data) |
| `dashcraft convert <path> --to pbix --out <file> [--report <name>] [--full] [--source auto\|m\|cache] [--blob-map <file>] [--thin-connection <server> --thin-model <name>] [--force]` | Writes a PBIX: a PBIX repacked with its edits, a PBIX built from scratch with the model and its data (`--full`, the default for inputs other than a PBIX), or a thin report live-connected to a model in a workspace or on an Analysis Services server |
| `dashcraft lint <path> [--json] [--pretty] [--deny errors\|warnings\|infos] [--disable <RULE>]… [--no-layout]` | Broken-reference linter: visual fields, `queryRef`s, filters, sorts, interactions, DAX/M references, relationships, query groups, layout ([rules](../crates/pbi-core/src/lint/RULES.md)) |
| `dashcraft analyze <path> [--rules <json>]… [--no-built-in] [--min-severity error\|warning\|info] [--category <name>]… [--rule <id>]… [--fail-on error\|warning\|info\|none] [--json] [--pretty]` | Best Practice Analyzer: the 71 built-in model rules (Microsoft's `BPARules.json`) and rule files in the same format; rules it cannot evaluate are listed with the reason ([rules](../crates/pbi-core/src/lint/RULES.md#best-practice-analyzer)) |
| `dashcraft refresh <path> [--source auto\|m\|cache] [--blob-map <file>] [--tables <t1,t2>] [--json] [--pretty]` | Loads the data headlessly (a PBIP's local data cache, M partitions, embedded PBIX data, calculated columns and tables) and prints rows, time and status per table, with hints |
| `dashcraft measures <path> [--source …] [--blob-map <file>] [--report <name>] [--json] [--pretty]` | Refreshes, then prints every measure's formatted value; `--report` applies that report's filters. Failed measures show ⚠ and their DAX |
| `dashcraft export <path> --table <name> --format csv\|parquet --out <file> [--source …] [--blob-map <file>] [--formatted] [--bom] [--excel-safe] [--delimiter <c>] [--compression zstd\|snappy\|none] [--force]` | Refreshes, then writes one table's data |
| `dashcraft export <path> --model --format json\|md --out <file\|-> [--no-expressions] [--no-hidden] [--title <text>] [--force]` | Writes the model documentation: a JSON model doc or a Markdown data dictionary (no refresh needed) |
| `dashcraft render <path> (--png <file> \| --svg <file> \| --pdf <file> \| --out-dir <dir> [--format png\|svg\|pdf\|both\|all]) [--report <name>] [--page <page> \| --all-pages] [--scale <n>] [--slicer <slicer=values>]… [--now <rfc3339>] [--source …] [--blob-map <file>] [--force] [--json] [--pretty]` | Refreshes, then renders report pages headlessly to PNG (`resvg`), SVG, or vector PDF (bundled fonts), with per-visual status |
| `dashcraft commands [<id>] [--json] [--schemas] [--markdown] [--agent-safe] [--pretty]` | Lists the command catalog of the registry (`pbi-ops`): ids, summaries, flags; one command's parameters, result and examples; JSON Schemas; or the Markdown of [COMMANDS.md](COMMANDS.md) |
| `dashcraft run <id> [--params <json>] [-p <key=value>]… [--doc <path>] [--blob-map <file>] [--save] [--pretty]` | Runs one catalog command and prints its JSON result |
| `dashcraft run --batch <file\|-> [--doc <path>] [--blob-map <file>] [--save] [--stop-on-error true\|false] [--pretty]` | Runs ordered steps on one workspace, with `${name.field}` references to earlier results |
| `dashcraft serve [--stdio] [--read-root <dir>]… [--write-root <dir>]… [--blob-map <file>] [--max-concurrent <n>] [--agent]` | Serves the catalog as JSON-lines RPC (JSON-RPC 2.0) on stdin/stdout with a persistent workspace |
| `dashcraft mcp [--read-root <dir>]… [--write-root <dir>]… [--blob-map <file>] [--allow <category\|id>]… [--deny <category\|id>]… [--tool-names underscore\|dotted] [--max-concurrent <n>]` | Model Context Protocol server on stdin/stdout: the agent-safe commands as MCP tools, confined to read/write roots ([MCP.md](MCP.md)) |
| `dashcraft lsp [--stdio] [--model <path>]` | Language Server Protocol server on stdin/stdout for `.dax`, `.m` and `.tmdl` files in external editors: diagnostics with quick fixes, completion, hover, signature help, navigation, semantic tokens and formatting, over the same language commands as the app ([below](#lsp)) |
| `dashcraft ai login --provider <id> [--stdin]` / `dashcraft ai logout --provider <id>` | Stores (prompted without echo, or the first line of stdin) or deletes an AI provider's API key in the OS keychain; the `ai.*` commands themselves run through `run`/`serve`/`mcp` ([AI.md](AI.md)) |
| `dashcraft merge <base> <ours> <theirs> [-o <file>] [--report <file>] [--path <name>] [--force]` | Three-way merge of one project file by object (`.tmdl`, `model.bim`, PBIR JSON): prints the merged file (or writes it with `-o`) and lists the conflicts on stderr ([below](#merge-merge-driver)) |
| `dashcraft merge-driver <%O> <%A> <%B> [<%P>]` | The same merge as a git merge driver: writes the result into `%A`; other files are merged line by line with `git merge-file` ([below](#merge-merge-driver)) |

Flags shared by every command that reads a model (`inspect`, `convert`, `lint`, `analyze`, `refresh`, `measures`, `export`, `render`):

- `--include-system-tables` keeps the internal VertiPaq tables (`H$`, `R$`, `U$`) of PBIX/ABF models.
- `--no-pbix-schema` skips decompressing the PBIX `DataModel` (or a PBIP's `.pbi/cache.abf`) to read the model schema. It's faster, but the model is reported as not loaded.

Global flags:

- `-v`/`--verbose` logs progress on stderr. Repeat it for more detail (`-vv` debug, `-vvv` trace). Without it, `RUST_LOG` is honoured.
- `-q`/`--quiet` prints only errors on stderr.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success. Warning and Info diagnostics don't change the exit code (`lint --deny` and `analyze --fail-on` can make them fail). |
| 1 | Fatal error: missing, unreadable, refused or unsupported input, usage error, output already exists, app not found. The error is printed on stderr as `dashcraft: error: …`. |
| 2 | The input was read, but it has Error diagnostics (or, for `lint`, findings at or above the `--deny` severity; for `analyze`, findings at or above the `--fail-on` severity). The output is still complete; with `--json` the errors are in `diagnostics`. For `refresh`, `measures`, `export --table` and `render`: a table or calculated column failed to refresh, a measure failed, or (`render`) a visual's query failed. The output is still written. If the exported table itself failed, `export` exits with 1 and writes nothing. |

`merge` and `merge-driver` follow git's merge-driver contract instead: 0 when the merge is clean, 1 when conflicts are left, 2 for errors and usage errors ([below](#merge-merge-driver)).

## Flag details

### `inspect`, `detect`

- `--pretty` implies `--json`.
- `inspect --no-expressions` leaves out all DAX, M and query text: measures, calculated columns and tables, partitions, parameter values and role filters. Use it when sharing output.
- `inspect` reports reader diagnostics only. Run `lint` for broken references.
- `detect`, `inspect`, `lint` and `analyze` run the registry commands `doc.detect`, `doc.open` + `doc.inspect`, `doc.lint` and `model.analyze` (the same ones as `dashcraft run`, the app and MCP), so their JSON is the command's result (`lint` leaves out `ok`). Their path must be valid Unicode, as every command parameter is JSON; otherwise they fail with `cannot open <path>: the path is not valid Unicode`.

### `convert`

- Never overwrites a non-empty output folder or an existing file unless you pass `--force`.
- A PBIT holds one report. `--to pbit` writes the first report, or the one named by `--report` (exact name), and warns if other reports were left out.
- `--to pbix` (registry command `convert.pbix`) also writes one report, chosen the same way. A PBIX input is repacked (mode `repack`): the report is written as it is now and the `DataModel` and the other parts are kept byte for byte (a live-connected PBIX keeps its `Connections`); after model edits the `DataModel` is rewritten in place, keeping the stored data, and new, replaced or repartitioned tables and new columns take the data loaded in the session. Calculated columns and tables are checked against the session's values and rewritten when an edit changes them (a rename rewrites the expressions that refer to it); `dataTables` lists the tables whose data was written. Any other input, or a PBIX with `--full`, is built from scratch (mode `full`): a new `DataModel` with the semantic model and the data of every table, calculated tables and columns included, loaded first as `refresh` loads it (`--source`, `--blob-map`); a table whose data cannot be loaded fails the command with the reason. The result notes how many tables were encoded. A PBIX holds every row, so writing data is refused while "View as" is active. Known differences from Desktop's own files (the file opens in Power BI Desktop and its query results match, ground truth GT-6): rows are stored in source order rather than Desktop's compression order, the SQLite pages of `metadata.sqlitedb` differ, and calculation items cannot be added or removed in a repack. With `--thin-connection <server> --thin-model <name>` it writes a thin report from any input: no model and no data, live-connected to the semantic model `<name>` on the server, which is a workspace (`powerbi://…/<workspace>`, through its XMLA endpoint), an Azure Analysis Services server (`asazure://…`) or an Analysis Services server name (`host:port`). The connection is the one Power BI Desktop's Analysis Services connector writes for "Connect live" (`analysisServicesDatabaseLive`): Desktop asks for credentials when it opens the file (a Microsoft account for a workspace) and then queries the model. Every package is checked against the loader rules before it is written, and `SecurityBindings` is never written.

### `lint`

- Prints findings grouped by file, each with its JSON pointer or line, plus a fix hint where there is one.
- Exits with 2 on Error findings or reader errors. `--deny warnings` (or `infos`) also fails on lower severities. `--disable LINT016` skips a rule; `--no-layout` skips LINT015 and LINT016.
- `--json` prints `{ schemaVersion: 1, path, summary { errors, warnings, infos, byRule, notes? }, findings[] { rule, severity, message, origin? { path, pointer?, line? }, object?, suggestion? }, readerErrors[] }`.

### `analyze`

- Runs the Best Practice Analyzer over the model as read: Microsoft's 71 best-practice rules (`BPARules.json` of microsoft/Analysis-Services, MIT, bundled unmodified) plus any `--rules` files in the same JSON format (an array of rules with `ID`, `Name`, `Category`, `Description`, `Severity`, `Scope`, `Expression`, optional `FixExpression` and `CompatibilityLevel`). Rule expressions are Dynamic LINQ predicates; the supported subset and the coverage of the built-in rules (all 71 evaluate) are in [RULES.md](../crates/pbi-core/src/lint/RULES.md#best-practice-analyzer).
- `--rules FILE` is repeatable; a rule replaces an earlier one (built-in or from an earlier file) with the same ID. `--no-built-in` runs only the `--rules` files. A rule file entry that is not a usable rule (no ID, an expression over 64 KiB) is skipped with a warning on stderr; a file that is not a rule list, not JSON, larger than 16 MiB or with more than 10,000 rules is a fatal error.
- `--min-severity`, `--category` (repeatable) and `--rule` (repeatable) select the rules run. Severities 1, 2 and 3 (and above) of the rule files are `info`, `warning` and `error`.
- Prints findings grouped by rule (worst first), each with the object kind and the object (`'Sales'[Amount]`, `[Total]`), then the rules that were not fully evaluated with the reason, then the counts.
- A rule the interpreter cannot evaluate is never silently skipped: it is `unsupported` (an unknown property, method or scope, or an expression that does not parse) or `partial` (evaluated on some objects only), with the reason and the expression. A rule above the model's compatibility level is `skipped`. `FixExpression`s are reported, never applied.
- Exits with 2 on findings of `error` severity; `--fail-on warning` (or `info`) also fails on lower severities, `--fail-on none` never fails.
- `--json` prints `{ schemaVersion: 1, path, ok, summary { rules, evaluated, partial, unsupported, skipped, findings, errors, warnings, infos }, findings[] { ruleId, ruleName, category, severity, severityLevel, description, objectType, object, name, table? }, findingsOmitted, rules[] { ruleId, ruleName, category, severity, severityLevel, source, status: evaluated|partial|unsupported|skipped, objects, findings, reason?, expression?, fixExpression? }, invalidRules[] { source, index, reason } }`.

### Data commands: `refresh`, `measures`, `export --table`, `render`, `convert --to pbix`

- These load data offline. M partitions that read `AzureStorage.Blobs` need `--blob-map <file>`: a `blob-map.json` that maps blob URLs to local files, relative to the map. Without it those tables fail with an "offline" hint. Other data-access functions (`Sql.Database`, `Web.Contents`, `File.Contents`, …) are never evaluated; their tables fail with an "unsupported" status.
- PBIX, `.abf` and Power Pivot files use their embedded data.
- A failed table is left empty, and what depends on it is skipped with the reason.
- `--source` picks where a PBIP's data comes from:
  - `auto` (the default) loads the local data cache `<Model>.SemanticModel/.pbi/cache.abf` (the data of Power BI Desktop's last refresh) when there is one: no M is evaluated and no blob map is needed, and a note on stderr says so. Without a cache, `auto` evaluates the M queries.
  - `m` always evaluates the M queries.
  - `cache` requires the cache (exit 1 without one).
  - Cache tables and columns are matched to the model by name. Calculated columns and tables missing from the cache are computed; a table missing from it fails (refresh it from the source); a data column missing from it loads as blank with a warning.
- `refresh --tables` refreshes the named tables plus the calculated columns and tables that depend on them.
- `refresh --json` prints `{ schemaVersion: 1, source, ok, durationMs, summary { tables, ok, failed, skipped }, tables[] { name, kind: m|calculated|pbix|cache|manual|skipped, rows, durationMs, status { state: ok|error|skipped, message?, unsupported?, hint?, csvFallback? }, columns[] { name, durationMs, status } }, diagnostics[] }`.

### `measures`

- `--report <name>` applies the report-level filters of that report (exact name, or a unique part of it, case-insensitive). Filters that can't be translated (Top N, relative date, …) are listed as warnings and not applied.
- `--json` prints `{ schemaVersion: 1, source, report?, filters[] { table, column, values[], exclude }, unsupportedFilters[], refresh { tables, ok, failed, skipped }, measures[] { table, name, value, formatted?, formatString?, error?, unsupported, dax, hidden, displayFolder? } }`. `value` is the raw value (BLANK is `null`, dates are ISO text) and `formatted` uses the measure's format string.

### `export`

- The format comes from `--format`, or else from the `--out` extension (`.csv`, `.parquet`, `.json`, `.md`). `--out -` writes CSV, JSON or Markdown to stdout.
- Never overwrites an existing file unless you pass `--force`. Files are written to a temporary file and renamed into place, so a failed export leaves nothing behind.
- `--table` writes raw values by default (`0.5`, `1.2500` for fixed decimals, `2026-10-21T14:05:00`, BLANK as an empty field). `--formatted` applies each column's model format string instead, as Power BI shows it. Fields are quoted only when they contain the delimiter, `"` or a line break.
- `--bom` adds a UTF-8 BOM so Excel detects the encoding.
- `--excel-safe` guards against spreadsheet formula injection: text cells (and header names) that start with `=`, `+`, `-`, `@`, TAB or CR get a leading `'`, so a spreadsheet shows them as text instead of running them. Numbers, dates and booleans are unchanged.
- Parquet files are Zstd-compressed by default and carry the model metadata: Arrow field metadata (`dashcraft.dataType`, `dashcraft.kind`, `dashcraft.description`, `dashcraft.formatString`, `dashcraft.sourceColumn`, and `dashcraft.derived` for session-derived columns) and file key-value metadata (`dashcraft.schemaVersion`, `dashcraft.table`, `dashcraft.tableDescription`, `dashcraft.culture`, and `dashcraft.columns` as a JSON array).
- `--model --format json` writes the model doc (`schemaVersion: 1`, defined in `crates/pbi-session/src/export/model_doc.rs`): `{ name, description?, culture?, compatibilityLevel?, includesExpressions, includesHidden, summary {…counts}, tables[] { name, description?, kind, hidden, columns[] { name, dataType, kind, hidden, key, description?, sourceColumn?, expression?, formatString?, … }, measures[] { name, expression?, formatString?, description?, displayFolder?, hidden }, partitions[] { name, kind, language?: m|dax|sql, mode, expression?, … }, hierarchies[] }, relationships[] { name, from { table, column }, to { table, column }, fromCardinality, toCardinality, crossFilteringBehavior, active, securityFilteringBehavior }, parameters[] { name, type?, required, description?, value? }, expressions[], roles[] { name, description?, modelPermission?, tablePermissions[] { table, filterExpression?, hidesTable?, hiddenColumns[]? } } }` (`hidesTable` and `hiddenColumns`: object-level security). Descriptions are the TMDL `///` comments.
- `--model --format md` renders the same content as a Markdown data dictionary: summary counts, a relationship table, then per table its description, a columns table (Name, Type, Description, Source), measures with their DAX in `dax` code blocks, calculated columns, and the M partition in a `powerquery` code block; then parameters. The title defaults to the file or project name (`--title` overrides it).
- `--no-expressions` leaves out all DAX and M; `--no-hidden` leaves out hidden objects.
- Exported data can be internal: don't commit it.

### `render`

- Refreshes like `refresh` (same `--source`/`--blob-map`), then queries and draws pages.
- `--report` picks the report (exact name or a unique part of it; default: the first one, with a note when there are several).
- `--page` picks the page by internal name, display name (case-insensitive), 1-based index or a unique part of the display name; default: the report's active page. `--all-pages` renders every page.
- `--png FILE`, `--svg FILE`, and `--pdf FILE` write the rendered page; `--pdf FILE` can also be used alone with `--all-pages` to combine every page into one multi-page PDF. `--out-dir DIR` writes `<NN>-<page name>.png` (or `.svg`, `.pdf`, `both`, `all` with `--format`) per page, `NN` being the 1-based page index.
- `--scale` is PNG pixels per page unit (default 2: a 1280×720 page becomes 2560×1440, like the service's exports; greater than 0 and at most 16).
- PNGs and PDFs have a white background and use only the bundled Selawik and Carlito fonts (subsetted as `Type0`/`CIDFontType2` with `ToUnicode` maps in PDF), so output is deterministic and searchable across OSes.
- `--now 2026-10-21T21:35:00Z` pins the time M's `DateTime.LocalNow()`/`DateTimeZone.UtcNow()` return (for example a "Last Refresh" table); otherwise the system clock is used.
- `--slicer "SLICER=V1,V2"` selects values in a slicer; `SLICER!=V1` selects everything else, `SLICER=` selects all (clears it), `(Blank)` is BLANK. SLICER is the slicer's visual name or its field (display name, column, or `Table[Column]`), case-insensitive. It replaces the selection saved in the report. Repeatable.
- Existing output files are never overwritten without `--force`. Outputs, pages and slicers are checked before the refresh.
- A visual whose query fails is drawn with ⚠ and reported on stderr; the exit code is then 2 (also when the refresh fails).
- Every report renders with its theme (also PBIX `Report/Layout` and PBIR-Legacy `report.json` reports), its report-level measures and its registered images (image visuals, page backgrounds, wallpapers, buttons); images from web URLs are never fetched.
- `--json` prints `{ schemaVersion: 1, source, report, refresh { tables, ok, failed, skipped } | null, now?, ok, pdf? { format: pdf, path, bytes }, pages[] { index, name, displayName, width, height, outputs[] { format: png|svg|pdf, path, width?, height?, bytes }, durationMs, slicers[] { visual, values[], inverted, condition, origin: report|cli }, summary { visuals, ok, warnings, errors, hidden, truncated }, visuals[] { name, visualType, status: ok|warning|error|hidden, error?, warnings[], truncated, queryMicros, renderMicros } } }`.
- Rendered pages show the data: don't commit them.

### `commands`, `run`, `serve`

These three expose the **command registry** (`pbi-ops`, [ADR-0007](adr/0007-command-registry.md)): every capability as a named command with typed parameters and results described by JSON Schema, the same commands the app and AI agents (MCP) use. The generated catalog, the batch format and the RPC protocol are in [COMMANDS.md](COMMANDS.md).

- `commands` prints the catalog grouped by category (`--agent-safe`: only the commands offered to agents). `commands <id>` describes one command (parameters, result, examples); with `--json` it prints `{ id, title, summary, category, mutatesDocument, longRunning, agentSafe, writesFiles, since, examples[] { title, params }, paramsSchema, outputSchema }`. `commands --json` prints `{ count, commands[] }` (schemas only with `--schemas`). `commands --markdown` prints the content of `docs/COMMANDS.md` (a test fails when the committed file is stale).
- `run <id>` takes parameters as a JSON object (`--params`) and/or `-p key=value` pairs (repeatable, override `--params`; the value is parsed as JSON when it is valid JSON, else used as text; dotted keys nest: `-p sort.column=Name`). Parameters are camelCase and unknown ones are rejected.
- `--doc PATH` opens the file first (`doc.open`, with `--blob-map`) and passes its `docId` to the command if it takes one and none was given; in a batch it is injected into every step that takes a `docId`, and `${doc.docId}` (or any field of the `doc.open` result) is available. `--blob-map` is also the default blob map of `doc.open`.
- Data commands load the document's data on first use (as `refresh --source auto` would); `data.refresh` reloads it, `doc.open` with `"autoRefresh": false` turns the automatic load off.
- **Manual data and M step preview.** `data.loadCsv` and `data.loadXlsx` replace a table's data from a CSV, or from a worksheet or Excel table of an `.xlsx` (`options.item`, by default the first visible one; `options.useHeaders`, default `true`), and recompute what depends on it; the loaded data counts against the session's memory cap. `data.inspectXlsx` lists a workbook's worksheets and Excel tables (`items[] { name, item, kind: sheet|table, hidden, columnNames, rowCountHint? }`) without a document. Encrypted and legacy `.xls` workbooks are refused. `m.preview` lists the `let` steps of an M query (`steps[] { index, name, formula }`) and evaluates one (`stepIndex`, by default the last) to a bounded preview (`maxRows` 1 to 1000, default 100): `resultKind` is `table` (`columns`, `rows`, `totalRows`, `truncated`, `cellErrors[] { row, column, reason, message }`), `scalar`, `record`, `list`, `function`, `binary` or `other`; with a `docId` the query sees the model's shared queries, parameters and blob map. It changes nothing.
- `run` prints the result on stdout as compact JSON (`--pretty` to indent). Errors are printed on stderr as `dashcraft: error: [<code>] <message>` (and `dashcraft: details: <json>`).
- Exit codes: 0 success; 1 for errors with codes `invalidParams`, `unknownCommand`, `notFound`, `noDocument`, `unsupported`, `pathDenied`, `io`, `cancelled`, `busy`, `internal`, `conflict`; 2 for `query` errors (DAX, SQL, M, CSV or XLSX evaluation) and for results with `"ok": false` (failed tables, ⚠ measures, failed visuals, lint findings at the `deny` level).
- `run --batch FILE` (`-` reads stdin) takes `[{ "id", "params"?, "as"? }]` or `{ "steps": [...], "stopOnError"?: bool }`. A string that is exactly `"${name.path}"` becomes the referenced value of the step named `name` (any JSON type); inside a longer string the value's text is spliced in; `$${` is a literal `${`. The batch stops at the first error unless `--stop-on-error false` (or `"stopOnError": false`); it is not atomic. It prints the JSON array `[{ index, id, as?, ok, result?, error? { code, message, data? } }]` and exits with the code of the first error, else 2 if a result has `"ok": false`.
- `--save` (needs `--doc`) runs `doc.save` on the `--doc` document after the command, or after a batch in which no step failed, and notes on stderr `dashcraft: saved <project folder>: wrote <files>; deleted <files>` (or `no changes to write`). A failed command or step saves nothing; a result with `"ok": false` is still saved. When the save fails (for example `conflict`, or `unsupported` for a PBIX: use `doc.saveAs` in a batch) its error is printed and sets the exit code.
- `serve` reads one JSON-RPC 2.0 request per line on stdin and writes one response or notification per line on stdout (logs go to stderr) until end of input, then waits for running requests. Methods are command ids; `progress` notifications report long-running requests; `$/cancel {"id": …}` cancels one. Every committed edit (and a save that clears the dirty flag, and a reload, marked `"reloaded": true`: refetch everything, object ids are new) sends a `doc/changed` notification with the document id, command, revision, dirty flag and the added, changed, renamed or removed object ids before its response, and files another program changes under an open PBIP project (scanned every 1.5 seconds) send a `doc/externalChanged` notification with the document id and the changed paths, again with none after a save or reload ([COMMANDS.md](COMMANDS.md#json-lines-rpc-dashcraft-serve)). Requests run concurrently (`--max-concurrent`); mutating commands run in arrival order per document. Errors carry the JSON-RPC code and `data.code` (the string code).
- `serve --read-root DIR` / `--write-root DIR` (repeatable) confine every path the commands read or write to those folders: paths are resolved (relative ones against the first root), symlink and `..` escapes and writes through symlinks are refused (`pathDenied`), and blob maps may only map files inside the read roots. Without roots, paths are unrestricted (as for the other subcommands). `--agent` serves only the agent-safe commands, as an MCP host would.
- **Editing (M6 preview).** The `edit` commands (`model.measure.create` / `update` / `delete`, `model.relationship.create` / `update` / `delete`, `model.column.create` / `update` / `delete`, `model.table.create` / `update` / `delete`, `model.hierarchy.create` / `update` / `delete`, `model.setMeasureExpression`, `model.object.rename`, `model.object.setDescription`, `report.visual.move` / `resize`, `doc.applyEdits` for an atomic group) change the open document: each is one undoable step (`doc.undo`, `doc.redo`) that raises the document `revision` and marks it dirty (`doc.history`); query results carry the `documentRevision` they were computed on. Renames rewrite DAX, report fields and report-level measures (listed as `report-level measure 'T'[Name] of report 'R'`) and keep the loaded data; a rename onto the name of a report-level measure is refused; `model.object.rename` with `expression` renames an M query, parameter or function and rewrites the M that refers to it (listed as `mRewrites`), and refuses a name the M cannot follow (one of the referring query's steps, parameters or fields, or a library function); deletes proceed even when something refers to the measure, relationship, column or table (as in Power BI Desktop) and list it, and a deleted table takes its relationships and role filters with it (`model.column.delete` deletes calculated columns only: data columns come from the query); `dryRun` previews renames and deletes, and `model.dependencies` lists what refers to a table, column, measure, hierarchy or relationship (ids from `model.measures`, `model.relationships`). A new relationship without a name gets a GUID name, filters follow a created, updated or deleted relationship at once, and a second active relationship between two tables is refused (deactivate the other one in the same `doc.applyEdits`). A new measure or column gets a random `lineageTag` (as in Power BI Desktop) when the model already uses lineage tags; undo, redo and saves keep it. `model.column.create` computes a calculated column at once over the loaded data and infers its data type from the values; give `dataType` when the table has no rows loaded or every value is blank. Edits recompute the calculated tables and columns they reach over the loaded data, without a refresh, and list them as `recalculated`; one that can no longer be calculated loses its values until an edit or a refresh computes it again. `model.column.update` changes a calculated column's expression (its type is inferred again unless `dataType` is given) or any column's format string, display folder, description and visibility. `model.table.create` takes a DAX table expression: its result's columns become the table's, with names and data types from the result over the loaded data (from the source columns when nothing is loaded; a refresh then computes the table). `model.table.update` changes a calculated table's expression (columns the result still has keep their ids and properties, new ones are added, the others removed) or any table's description and visibility. `model.hierarchy.create` takes levels as `{ column, name? }` in order (a level is named after its column unless `name` is given); deleting a hierarchy lists the report fields on its levels. `model.hierarchy.update` changes a hierarchy's name, description, display folder, visibility and levels in one step: `levels` lists the new levels in order, `{ levelId, name? }` keeping (and optionally renaming) a level and `{ column, name? }` adding one from a column of the same table; levels left out are removed, and an empty list is refused (delete the hierarchy instead).
- **Saving edits.** `doc.save` writes the edits into the PBIP project the document was opened from and clears the dirty flag (the undo history stays). It writes only files whose content changed, each through a temporary file and a rename, and keeps the bytes of everything it does not change (unknown properties, formatting, untouched numbers). A table rename moves its `.tmdl` file and rewrites the report fields that use it. If a project file changed on disk since the open or the last save, the save fails with `conflict` and lists the files; `"overwrite": true` writes anyway (files DashCraft does not write are kept). The project folder must be inside a write root (`pathDenied` otherwise). Other sources (PBIX, PBIT, `model.bim`, a semantic model folder) have no in-place save (`unsupported`): use `doc.saveAs`. `doc.close` of an edited document needs `"discardChanges": true`.
- **Semantic diff.** `doc.diff` compares the document's current revision (`after`) with its files on disk (`before`; `against` is `disk`), with another open document (`againstDocId`, `against` is `document`) or with another file or folder (`againstPath`, `against` is `path`; not both). `objects` lists each object added, removed or changed, sorted by `path` (`Sales`, `Sales[Total]`, `Sales[ProductKey] -> Product[ProductKey]`, `Report/Page`, `Report/Page/visual`, `Report/Sales[Measure]`), with `kind`, `change`, the changed `properties` (`before`/`after` values; added and removed objects list all of theirs) the `before`/`after` origins (file and line) and a `snippet`: the object's text on each side (`language` `tmdl` for model objects, written the same way on both sides so only content differs; `json` for report objects: the PBIR file (`report.json`, `page.json`, `visual.json`) as a save writes it, unsaved edits included, or the JSON of the object's properties for legacy layouts; a changed table, report or page without the children listed on their own; each side cut after 200 lines). Objects match by name, case-insensitively; whitespace, key order, object ids and other formatting do not count. `identical`, `added`, `removed` and `changed` summarise it.
- **Recovery.** Off unless the host turns it on (`Workspace::set_recovery`; the default folder, `RecoveryStore::default_location`, is `$DASHCRAFT_DATA_DIR/recovery`, else `%LOCALAPPDATA%\dashcraft\recovery`, `~/Library/Application Support/dashcraft/recovery` or `$XDG_DATA_HOME/dashcraft/recovery`). Each command that changes an open document's revision (edits, `doc.undo`, `doc.redo`) is appended to that document's journal, a JSON-lines file (`dashcraft.recovery`, version 1: a header with the `doc.open` parameters, then one line per command); `doc.save`, `doc.saveAs`, `doc.reload` and `doc.close` delete it. A journal always starts from the saved document: edits made while recovery was off, or an undo that reaches an edit from before the journal, stop journaling (and delete the journal) until the next save or reload, and turning recovery off deletes the journals of open documents. `doc.recovery.list` returns `enabled`, `location` and the `journals` no open document holds (`recoveryId`, `path`, `sourceExists`, `created`, `updated`, `edits`, `lastEdit`, `problem` for unreadable or newer journals). `doc.recovery.restore` reopens the document with the journal's `doc.open` parameters and replays the commands: `replayed` of `edits`, `failed` (`index`, `command`, `code`, `message`) when one no longer applies (the document keeps the steps before it and the journal is kept), and the unsaved `revision`. After a full replay later edits extend the same journal. `doc.recovery.discard` deletes a journal (`discarded` is `false` when there was none). All three refuse a journal an open document holds and are not available to agents.
- **External changes and reload.** `doc.status` reports a document's revision, dirty flag, undo and redo, whether `doc.save` can save in place (`canSave`), and `externalChanges`: the project files added, changed or removed on disk by another program (Git, an editor, Power BI Desktop) since the open or the last save, the files `doc.save` refuses as a `conflict`. `doc.externalChanges` returns just that list (`tracked` is `false` for documents other than PBIP projects). `doc.reload` rereads the document from its path under the same `docId`: the undo history, loaded data (loaded again on first use with `autoRefresh`, else `data.refresh`), derived columns, "View as" and canvas state are dropped, and the revision advances to a clean state. It refuses an edited document unless `"discardChanges": true`, changes nothing when the files cannot be read, and is not available to agents (`--agent`, MCP).
- **Save As.** `doc.saveAs` (`docId`, `outDir`, `overwrite`) writes the document, edits included, as a new PBIP project from any source and moves the document there: `doc.list` shows the new `.pbip`, later `doc.save` calls write into it, the document is clean and the undo history stays. The folder must be inside a write root and empty unless `"overwrite": true` (files with the same paths are replaced, others kept). The output lists the files written, `pbipFile`, `previousFormat` and `warnings`: a PBIX's imported data and a PBIP's `.pbi/cache.abf` are not carried over (data already loaded stays in memory; a later refresh evaluates the M queries). `convert.pbip`, `convert.pbit` and `convert.pbix` write a copy, edits included, and leave the document where it is (`convert.pbix` repacks a PBIX with its edits written into its `DataModel`; see [`convert`](#convert)). Report-level measures (PBIR `reportExtensions.json`) follow renames: their table, DAX and `references` are rewritten and saved with the report. Limits: a rename or move that touches a report in the legacy layout (`report.json`) refuses the save (`unsupported`), and the report-level measures of legacy layouts are not read.

```sh
$ dashcraft run doc.detect -p path=model.pbip --pretty
$ dashcraft run measures.values --doc model.pbip --blob-map blob-map.json -p report=Overview \
    | jq -r '.measures[] | "\(.name)\t\(.display)"'
$ dashcraft run dax.query --doc model.pbip --blob-map blob-map.json \
    --params '{"query": "EVALUATE ROW(\"n\", [Total Sales])"}'
$ dashcraft run render.page --doc model.pbip -p report=Overview -p format=png -p outputPath=target/tmp/overview.png -p overwrite=true
$ dashcraft run data.inspectXlsx -p path=sales.xlsx --pretty
$ dashcraft run data.loadXlsx --doc model.pbip -p table=Orders -p path=sales.xlsx -p options.item=Orders
$ dashcraft run m.preview -p stepIndex=0 \
    --params '{"text": "let Source = #table({\"A\"}, {{1}, {2}}), Doubled = Table.AddColumn(Source, \"B\", each [A] * 2) in Doubled"}'
$ cat steps.json
[{"id": "doc.open", "params": {"path": "model.pbip"}, "as": "d"},
 {"id": "report.pages", "params": {"docId": "${d.docId}", "report": "Overview"}}]
$ dashcraft run --batch steps.json --pretty
$ cat edits.json   # M6 preview: in memory only, nothing is written to disk
[{"id": "model.measure.create", "params": {"table": "Orders", "name": "Avg Line",
   "expression": "DIVIDE([Total Sales], [Order Count])", "formatString": "#,0.00"}},
 {"id": "dax.query", "params": {"query": "EVALUATE ROW(\"avg\", [Avg Line])"}},
 {"id": "model.object.rename", "params": {"table": "Orders", "column": "Line Amount",
   "newName": "Line Total", "dryRun": true}},
 {"id": "doc.undo"},
 {"id": "doc.history"}]
$ dashcraft run --batch edits.json --doc AcmeOutfitters.pbip --blob-map blob-map.json --pretty
# create: revision 1, dirty; the query runs on documentRevision 1; the dry run lists the
# 4 DAX rewrites; undo: revision 2, not dirty; history: canRedo true
$ dashcraft run model.object.setDescription --doc AcmeOutfitters.pbip -p table=Orders \
    -p "measure=Total Sales" -p "text=Sum of the order lines." --save
dashcraft: saved …/AcmeOutfitters: wrote AcmeOutfitters.SemanticModel/definition/tables/Orders.tmdl
$ printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"doc.open","params":{"path":"model.pbip"}}' | dashcraft serve
{"jsonrpc":"2.0","id":1,"result":{"docId":"d1",…}}
```

### `mcp`

A [Model Context Protocol](https://modelcontextprotocol.io/specification) server for AI agents (Claude Desktop, VS Code, GitHub Copilot CLI, …) over stdin/stdout. Full reference, security model, client configuration and a transcript: [MCP.md](MCP.md).

- Tools are the **agent-safe** commands of the catalog, generated from the registry: `doc.open` becomes the tool `doc_open` (`--tool-names dotted` keeps `doc.open`), with the command's parameter and result JSON Schemas and read-only/destructive/idempotent hints from its flags. Calls run as an agent (`CallerKind::Agent`) on one workspace kept for the session.
- Paths are always confined: `--read-root DIR` (repeatable; default the current folder, with a notice on stderr, unless it is the filesystem root) for reads, `--write-root DIR` for writes (without it every write is refused with `pathDenied`). Symlink and `..` escapes are refused; `--blob-map` and the files it maps must be inside the read roots.
- `--allow` / `--deny` take a category (`inspect`, `render`, …), a command id or a tool name, and narrow the tool set; an entry that matches nothing is an error (exit 1).
- Results are the command's JSON as text plus `structuredContent`; inline PNG renders are returned as `image` content; text over 1 MiB is cut with a note. Command failures are tool results with `isError: true` and `{"code", "message"}`; unknown tools are JSON-RPC `-32602`.
- Protocol revisions `2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05` (`initialize`) and the stateless `2026-07-28` (`server/discover`, per-request `_meta`); `ping`, `tools/list` with cursors, `notifications/cancelled`, `notifications/progress` for calls with a `progressToken`, `logging/setLevel`. stdout carries only MCP messages; logs go to stderr. End of input cancels running calls and exits 0.

```sh
$ dashcraft mcp --read-root ~/PowerBI --blob-map ~/PowerBI/blob-map.json
$ dashcraft mcp --read-root . --write-root ./out --allow inspect --allow dax --allow workspace
```

### `lsp`

A [Language Server Protocol](https://microsoft.github.io/language-server-protocol/) 3.17 server for external editors, over the registry's language commands (the ones the app's formula bar uses): the answers in an editor are the app's answers. It reads stdin and writes stdout with `Content-Length` framing; logs go to stderr. `--stdio` is accepted (editors pass it) and is the only transport.

- **Languages.** By the editor's language id (`dax`; `m`, `powerquery` or `pq`; `tmdl`), else by extension (`.dax`; `.m`, `.pq`, `.pqm`; `.tmdl`). Other files are ignored.
- **DAX** (`dax.*`): diagnostics (syntax, unknown tables, columns and measures, argument counts, unsupported functions as warnings), completion, hover, signature help, go to definition of variables and a query's `DEFINE`s, references and highlights of any name in the text, semantic tokens, formatting, quick fixes for "did you mean" suggestions.
- **M** (`m.*`): diagnostics in Desktop's wording with quick fixes, completion, hover and signature help over Desktop's library catalog, formatting (the editor's tab size, spaces or tabs).
- **TMDL** (`tmdl.*`): a file under a `definition` folder (the nearest ancestor named `definition` or holding `model.tmdl`/`database.tmdl`) is checked together with the folder's other `.tmdl` files, read from disk or from the editor when open, so references across files resolve: diagnostics as Microsoft's TMDL reader reports them, with quick fixes; completion of keywords, values and references; hover; go to definition of a referenced table, column, measure or other object in another file; formatting as Desktop writes (tabs, unless the file is already indented with spaces and the editor asks for spaces). A `.tmdl` file outside such a folder is checked alone.
- **Model names.** `--model PATH` (a `.pbip`, `.pbix`, `.pbit`, `model.bim`, a TMDL or PBIP folder, …; relative to the current folder) or, without it, the `initializationOptions` `{"model": "PATH"}` (relative to the workspace folder) opens a model, without loading data, and DAX and M names are checked and completed against it; without one only syntax, functions and the library are checked. Saving a file under the model's folder opens the model again and re-checks the open DAX and M documents. A model that cannot be opened is an error (exit 1) with `--model`, and a warning (`window/showMessage`) from `initializationOptions`.
- **Protocol.** UTF-16 positions; incremental document sync; diagnostics are pushed (`textDocument/publishDiagnostics`) once the queue of incoming messages is empty; `$/cancelRequest` (answered with `-32800`); requests before `initialize` get `-32002`, after `shutdown` `-32600`, unknown methods `-32601`. Nothing is run, written or sent over the network: formatting and quick fixes are edits the editor applies.
- **Exit.** `exit` after `shutdown` exits 0; `exit` without `shutdown`, or the end of input, exits 1.

Editor setup (`dashcraft` on `PATH`):

```lua
-- Neovim (0.10+)
vim.filetype.add({ extension = { dax = 'dax', tmdl = 'tmdl', pq = 'm', pqm = 'm' } })
vim.api.nvim_create_autocmd('FileType', {
  pattern = { 'dax', 'm', 'tmdl' },
  callback = function()
    vim.lsp.start({
      name = 'dashcraft',
      cmd = { 'dashcraft', 'lsp', '--model', 'AcmeOutfitters.pbip' },
      root_dir = vim.fs.root(0, { '.git' }),
    })
  end,
})
```

```toml
# Helix: languages.toml
[language-server.dashcraft]
command = "dashcraft"
args = ["lsp"]
config = { model = "AcmeOutfitters.pbip" }   # sent as initializationOptions

[[language]]
name = "dax"
scope = "source.dax"
file-types = ["dax"]
language-servers = ["dashcraft"]

[[language]]
name = "tmdl"
scope = "source.tmdl"
file-types = ["tmdl"]
indent = { tab-width = 4, unit = "\t" }
language-servers = ["dashcraft"]
```

VS Code needs an extension to start a language server: a generic LSP client extension pointed at `dashcraft lsp`, for the language ids your DAX, Power Query and TMDL extensions use. DashCraft does not ship a VS Code extension.

### `ai`

The opt-in AI layer ([AI.md](AI.md), [ADR-0008](adr/0008-ai-layer.md)) is off by default. Its `ai.*` commands (`ai.status`, `ai.preview`, `ai.explainMeasure`, `ai.generateMeasure`, consent and settings commands) are part of the catalog of `run`, `serve` and `commands`; `mcp` offers only the agent-safe ones (never consent, settings or keys). `commands --markdown` prints the core catalog only (docs/COMMANDS.md); the AI commands are documented in AI.md.

- `dashcraft ai login --provider <id>` prompts for the key without echo; `--stdin` reads the first line of stdin instead (scripts). The key is never accepted as an argument.
- `dashcraft ai logout --provider <id>` deletes the stored key (`DASHCRAFT_AI_API_KEY` is not affected).

```sh
$ dashcraft run ai.status
$ dashcraft run ai.preview --doc model.pbip -p capability=dax.explain -p "measure=Total Sales"
$ dashcraft ai login --provider openai
```

### `open`

The app is looked up in this order:

1. `$DASHCRAFT_APP`;
2. next to the `dashcraft` executable;
3. on macOS, in a `DashCraft.app` bundle next to it, in `/Applications` or in `~/Applications`;
4. on `PATH`.

The path is passed to the app as a single argument, never through a shell.

### `merge`, `merge-driver`

A three-way merge of one file of a PBIP project, by object rather than by line, for git branches. It runs the registry command `merge.file` ([COMMANDS.md](COMMANDS.md)).

- The format comes from the file's name (`--path`, else `<ours>`): `*.tmdl` files merge on their TMDL syntax tree; `model.bim` (TMSL) and the PBIR files `report.json`, `pages.json`, `page.json`, `visual.json`, `bookmarks.json` and `*.bookmark.json` merge as JSON. Other files are refused (`merge`) or merged line by line (`merge-driver`).
- Objects are matched by name (a PBIR projection by its `queryRef`, a formatting entry by its `selector`), then by `lineageTag` (a rename on one side and an edit on the other both apply). A property changed on one side only takes that side's value; an object added or deleted on one side is added or deleted; an order-only change is not a change. `pageOrder` merges as a set. Arrays whose items have no such identity are one value: changed on both sides, they are a conflict.
- A property both sides changed differently is a conflict: the result keeps ours' value (with git's `<<<<<<< ours` / `=======` / `>>>>>>> theirs` markers around a TMDL expression or description), and each conflict is listed on stderr as `dashcraft: CONFLICT (by object) in <name>: <object>: <property>`. An object deleted on one side and changed on the other is a conflict on `object`; a rename on one side to a name the other side added is a conflict on `name` (one object stays, ours' name).
- The result keeps ours' order, indentation, line endings and final newline; when it equals ours, ours' bytes are returned unchanged. Each version is at most 64 MiB of UTF-8 text.
- `merge` prints the merged file on stdout, or writes it to `-o`; `--report <file>` writes a JSON report (`path`, `base`, `ours`, `theirs`, `kind`, `clean`, `conflicts`). Existing files are replaced only with `--force`.
- `merge-driver %O %A %B %P` writes the result into `%A`. When a file can't be merged by object (another kind of file, or a version that doesn't parse), it says so on stderr and runs `git merge-file -L ours -L base -L theirs %A %O %B`, so git still gets a result with its usual conflict markers.
- Exit codes: 0 clean, 1 conflicts left, 2 errors and usage errors.

To use it as git's merge driver for a project, add to `.gitattributes`:

```gitattributes
*.tmdl            merge=dashcraft
*.bim             merge=dashcraft
report.json       merge=dashcraft
pages.json        merge=dashcraft
page.json         merge=dashcraft
visual.json       merge=dashcraft
bookmarks.json    merge=dashcraft
*.bookmark.json   merge=dashcraft
```

and define the driver once (per repository, or with `--global`):

```sh
git config merge.dashcraft.name "DashCraft merge by object"
git config merge.dashcraft.driver "dashcraft merge-driver %O %A %B %P"
```

```sh
$ dashcraft merge base.tmdl ours.tmdl theirs.tmdl --path tables/Orders.tmdl -o merged.tmdl
dashcraft: CONFLICT (by object) in tables/Orders.tmdl: table Orders / measure 'Order Count': expression
$ echo $?
1
```

## Examples

The examples use the synthetic Acme Outfitters example in this repository
(`reference/examples/acme-outfitters/`: a PBIP with three reports, CSV data and a blob map) or a
generic `model.pbip`. Output is abbreviated (`…`); the example's expected values are listed in
[EXPECTED.md](../reference/examples/acme-outfitters/EXPECTED.md).

```text
$ dashcraft inspect reference/examples/acme-outfitters/AcmeOutfitters.pbip
reference/examples/acme-outfitters/AcmeOutfitters.pbip
  Format: PBIP project (pbip), confidence certain
  Signals:
    - `$schema` https://developer.microsoft.com/json-schemas/fabric/pbip/pbipProperties/1.0.0/schema.json
    - report `Acme Outfitters - Online.Report` (PBIR; byPath `../AcmeOutfitters.SemanticModel`)
    …
Model: Model (TMDL in AcmeOutfitters.SemanticModel, culture en-US, compatibility level 1601)
  Table: Orders (table)
    One row per order line (synthetic). …
    Columns (15):
      Order ID : string, key — Order number (SO-…). Unique after Table.Distinct.
      …
      Is Returned : string, calculated = IF(ISEMPTY(RELATEDTABLE(Returns)), "No", "Yes") — …
    Measures (20):
      Total Sales = SUM(Orders[Line Amount])  [format \$#,0]
      Margin % = DIVIDE([Gross Margin], [Total Sales])  [format 0.0%]
      …
  …
  Relationships (8):
    Orders[Customer ID] (many) → Customers[Customer ID] (one), cross-filter bothDirections
    …
    Targets[Region] (many) → Stores[Region] (many), cross-filter oneDirection
  …
Reports (3):
  Report: Acme Outfitters - Overview (model byPath ../AcmeOutfitters.SemanticModel)
    Report filters (1):
      Orders[Status] (Categorical): NOT Orders[Status] IN ('Cancelled')
    Page: Executive Summary [ef796b39c816a4afa4f1] (1280x720, FitToPage, 14 visuals)
      …
      cardVisual at (24, 152) 1000x112 [f7a9c9413fef68532313]
        Data: Orders[Total Sales]
        Data: Orders[Order Count]
        …

Diagnostics: errors 0, warnings 0, infos 2
  …

Totals: tables 11, columns 81, measures 33, relationships 8, reports 3, pages 8, visuals 81
```

```sh
$ dashcraft inspect --json reference/examples/acme-outfitters/AcmeOutfitters.pbip | jq -c .counts
{"tables":11,"columns":81,"calculatedColumns":11,"calculatedTables":2,"measures":33,"relationships":8,"expressions":3,"parameters":1,"reports":3,"pages":8,"visuals":81,"filters":12,"errors":0,"warnings":0,"infos":2}

$ dashcraft inspect --json --no-expressions model.pbix > model-outline.json   # safe to share: no DAX/M
$ dashcraft convert reference/examples/acme-outfitters/AcmeOutfitters.pbip --to pbit \
    --out out/AcmeOutfitters.pbit --report "Acme Outfitters - Stores"
$ dashcraft convert report.pbix --to pbip --out ./report-project
$ dashcraft convert report.pbix --to pbix --out out/report.pbix   # same DataModel, report rewritten
$ dashcraft convert reference/examples/acme-outfitters/AcmeOutfitters.pbip --to pbix \
    --out out/AcmeOutfitters.pbix --blob-map reference/examples/acme-outfitters/blob-map.json   # model and data
$ dashcraft convert reference/examples/acme-outfitters/AcmeOutfitters.pbip --to pbix \
    --out out/Stores.pbix --report "Acme Outfitters - Stores" \
    --thin-connection "powerbi://api.powerbi.com/v1.0/myorg/Acme Analytics" --thin-model AcmeOutfitters
$ dashcraft open reference/examples/acme-outfitters/AcmeOutfitters.pbip
```

```text
$ dashcraft lint reference/examples/acme-outfitters/AcmeOutfitters.pbip
reference/examples/acme-outfitters/AcmeOutfitters.pbip: no problems found

$ dashcraft lint model.pbip
Sales.Report/definition/pages/<page>/visuals/<visual>/visual.json
  warning LINT003 #/visual/query/queryState/Data/projections/0/queryRef cardVisual `<visual>` (Data): queryRef `Orders.Total Sale` does not match the field `Orders.Total Sales` (stale queryRef)
      hint: set queryRef to `Orders.Total Sales`
…
```

```text
$ dashcraft refresh reference/examples/acme-outfitters/AcmeOutfitters.pbip \
    --blob-map reference/examples/acme-outfitters/blob-map.json
TABLE                    SOURCE            ROWS       TIME  STATUS
Orders                   m                 3900      82 ms  ok
  Order Size             column                      20 ms  ok
  …
Customers                m                  400      26 ms  ok
…
Web Sessions             m                 1600      16 ms  ok
Date                     calculated         731      34 ms  ok
  Day Type               column                       2 ms  ok
Time Calc                calculated           4       0 ms  ok
Products Never Sold      calculated           6       2 ms  ok
Last Refreshed           m                    1       0 ms  ok

11 tables in 474 ms: 11 ok, 0 failed, 0 skipped

$ dashcraft refresh reference/examples/acme-outfitters/AcmeOutfitters.pbip      # no blob map: exit 2
TABLE                    SOURCE            ROWS       TIME  STATUS
Orders                   m                    0       1 ms  ERROR: blob storage: offline: no blob mapping configured for …
    hint: offline: pass --blob-map FILE (blob URLs → local files), or load a CSV in the app
…

$ dashcraft measures reference/examples/acme-outfitters/AcmeOutfitters.pbip \
    --blob-map reference/examples/acme-outfitters/blob-map.json --report Overview
Report: Acme Outfitters - Overview
Filter: Orders[Status] NOT IN ("Cancelled")

Orders
  Total Sales                …
  …
  Order Count                3,629
  …
```

```sh
$ dashcraft export reference/examples/acme-outfitters/AcmeOutfitters.pbip --table Orders --out orders.csv \
    --blob-map reference/examples/acme-outfitters/blob-map.json
dashcraft: wrote 3900 rows × 15 columns of 'Orders' to orders.csv
$ dashcraft export model.pbip --table Orders --out orders-excel.csv --formatted --bom --excel-safe --blob-map blob-map.json
$ dashcraft export model.pbip --table Returns --format parquet --out returns.parquet --blob-map blob-map.json
$ dashcraft export model.pbip --model --format md --out - > DATA-DICTIONARY.md
$ dashcraft refresh saved-in-desktop.pbip                  # has .pbi/cache.abf: loads it, no blob map needed
$ dashcraft refresh saved-in-desktop.pbip --source m --blob-map blob-map.json   # run the queries instead
```

```text
$ dashcraft render reference/examples/acme-outfitters/AcmeOutfitters.pbip \
    --blob-map reference/examples/acme-outfitters/blob-map.json \
    --report Overview --png target/tmp/overview.png --now 2026-01-01T00:00:00Z
Executive Summary: target/tmp/overview.png (2560x1440, 14 visuals, 0 errors)

$ dashcraft render reference/examples/acme-outfitters/AcmeOutfitters.pbip \
    --blob-map reference/examples/acme-outfitters/blob-map.json \
    --report Stores --all-pages --out-dir target/tmp/stores --format both
Store Performance: target/tmp/stores/01-Store-Performance.png (2560x1440, 14 visuals, 0 errors)
Store Performance: target/tmp/stores/01-Store-Performance.svg (14 visuals, 0 errors)
Store Detail: target/tmp/stores/02-Store-Detail.png (2560x1800, 6 visuals, 0 errors)
…
```

```sh
$ dashcraft render model.pbip --blob-map blob-map.json --svg target/tmp/west.svg \
    --slicer "Region=West" --slicer "Year=2024"
$ dashcraft render model.pbip --blob-map blob-map.json --png target/tmp/page.png --page 2 --scale 1 --json \
    | jq -r '.pages[].visuals[] | select(.status != "ok") | "\(.name) \(.status) \(.error // "")"'
```

## `inspect --json` schema (`schemaVersion: 1`)

The schema is defined in `crates/pbi-ops/src/inspect_model.rs` (shared with the `doc.inspect` command; the CLI re-exports it). It's separate from the internal model types. Within version 1, fields are only ever added. Renaming, removing or retyping a field bumps `schemaVersion`.

- Arrays and booleans are always present.
- Optional fields (marked `?` below) are omitted when absent.
- `model` is `null` when no model is available locally.
- Enumerations use the TMDL/TMSL/PBIR spellings.
- `source.path` is the path as given on the command line. Every other path is relative to the opened folder or archive.

```text
schemaVersion: 1
source        { path, format, detection { format, label, confidence, signals[] }, packageVersion? }
modelStatus   { status: local|remote|missing, description? }
model         { name, description?, culture?, compatibilityLevel?, source? { kind: tmdl|tmsl|abf, folder },
                tables[] { name, description?, isHidden, kind: regular|calculatedTable|calculationGroup|remote, dataCategory?,
                           columns[] { name, dataType, kind: data|calculated|calculatedTableColumn|rowNumber, isHidden, isKey,
                                       description?, sourceColumn?, expression?, formatString?, summarizeBy?,
                                       sortByColumn?, displayFolder?, dataCategory? },
                           measures[] { name, expression?, formatString?, description?, isHidden, displayFolder? },
                           partitions[] { name, kind: m|calculated|entity|query|…, mode, expression?, queryGroup?,
                                          entityName?, expressionSource? },
                           hierarchies[] { name, isHidden, description?, levels[] { name, column } } },
                relationships[] { name, from { table, column }, to { table, column }, fromCardinality, toCardinality,
                                  crossFilteringBehavior, isActive, securityFilteringBehavior },
                expressions[] { name, kind: m|dax, isParameter, parameterType?, description?, queryGroup?, expression? },
                roles[] { name, description?, modelPermission?, tablePermissions[] { table, filterExpression? } },
                cacheAbf? { path, size, tableCount, tables[], matchesDefinition?, metadataFormat?, compatibilityLevel? } } | null
extraModels[] (same shape as model: other models of a multi-model project)
reports[]     { name, datasetReference { kind: byPath|byConnection|embedded|none, path?, connectionString?, modelId?,
                                         databaseName? },
                baseTheme?, customTheme?, activePage?, filters[],
                pages[] { name, displayName, width, height, displayOption, isHidden, filters[],
                          visuals[] { name, visualType, isGroup, displayName?, isHidden, parentGroupName?,
                                      position { x, y, z, width, height, tabOrder? },
                                      fields[] { role, kind, table?, name?, aggregation?, hierarchy?, ref, queryRef,
                                                 nativeQueryRef?, displayName? },
                                      filters[] } } }
filters[]     { name, displayName?, kind: Categorical|Advanced|TopN|RelativeDate|…,
                field? { kind: column|measure|aggregation|hierarchyLevel|literal|unknown, table?, name?, aggregation?,
                         hierarchy?, ref },
                condition?, isHiddenInViewMode, isLockedInViewMode, howCreated? }
diagnostics[] { severity: error|warning|info, code, message, origin? { path, line?, pointer? } }
counts        { tables, columns, calculatedColumns, calculatedTables, measures, relationships, expressions, parameters,
                reports, pages, visuals, filters, errors, warnings, infos }   (totals over model + extraModels + reports)
```

Additive sections for the formats in [FORMATS.md §5](../FORMATS.md#inspect-output-for-5-formats): `vpaxStats`, `paginatedReport`, `mashup`, `customVisual`, `connector`.

Notes:

- `ref` is a DAX-style reference, for example `'Order Lines'[Quantity]` or `CountNonNull(Orders[Status])`.
- `condition` is a one-line summary, for example `Stores[Region] IN ('West')`. It's omitted when the filter card isn't filtering.
- `--no-expressions` removes every `expression` and `filterExpression` field (and, for §5 formats, query text and textbox values).

`dashcraft detect --json` prints `{ schemaVersion, path, sourceFormat, detection {…as above}, items { pbipFile?, semanticModels[] { path, flavour, hasCacheAbf, displayName? }, reports[] { path, flavour, dataset, datasetPath?, displayName? }, otherItems[] { path, itemType } } }`.
