# DashCraft lint rules

`pbi_core::lint::lint` (an opened document) and `pbi_core::lint_document` (a bare `Document`) return a `LintReport`: findings with a rule id, severity, message, origin (container-relative file plus a JSON pointer for PBIR/TMSL or a line for TMDL), the object id, and an optional suggestion.

**How reports are bound to models:**

- A report with `byPath` is checked against the semantic model in that folder. That can be the document model, an extra model of a multi-model project, or the sibling model of a lone report folder.
- An embedded report (PBIX/PBIT) is checked against the document model.
- For a `byConnection` report, or when the model was not loaded, model-dependent checks are skipped. The skip is recorded in `summary.notes`.
- `queryRef` consistency, interactions, duplicate names and layout are checked on every report.
- Report-level measures from PBIR `definition/reportExtensions.json` count as defined (`lint` and `lint_document` read them from the report).

`LintOptions` can disable rules by id (`disabled_rules`), drop findings below a severity (`min_severity`), and turn the layout rules off (`layout: false`). `LintReport::to_json()` is the stable machine format (`schemaVersion: 1`). `LintReport::to_diagnostics()` converts findings to `pbi_model::Diagnostic`, with the rule id as the code and the suggestion appended to the message.

| Rule | Severity | What it flags |
|---|---|---|
| LINT001 | Error | A visual field or formatting expression references a table missing from the model |
| LINT002 | Error | A visual field or formatting expression references a missing column, measure, hierarchy or level |
| LINT003 | Warning / Info | Stale `queryRef` / `nativeQueryRef` |
| LINT004 | Error | A report, page or visual filter references a missing table or field |
| LINT005 | Error | A visual sort references a missing table or field |
| LINT006 | Warning | `visualInteractions` names a visual that is not on the page |
| LINT007 | Error | DAX references an unknown table, column or measure |
| LINT008 | Error | DAX does not parse |
| LINT009 | Error | A relationship references a missing table or column |
| LINT010 | Warning | Relationship key columns have different data types |
| LINT011 | Error | A partition or expression uses an undefined query group |
| LINT012 | Error / Info | The report's dataset reference does not resolve, or is remote |
| LINT013 | Warning / Info | An M query references an undefined step, parameter or query |
| LINT014 | Error / Warning | Duplicate page or visual names |
| LINT015 | Warning | A visual is outside its page or has zero size |
| LINT016 | Info | Two visuals overlap |
| LINT017 | Error | `sortByColumn` or a hierarchy level references a missing column |
| LINT018 | Error | A measure has both `formatString` and `formatStringDefinition` |
| LINT019 | Error | Circular or self-referencing `sortByColumn` dependency |
| LINT020 | Error | Multiple active relationships between the same pair of tables |
| LINT021 | Error | An active relationship makes a second filter path between two tables (ambiguous model) |
| LINT022 | Error | A `sortByColumn` has more than one value for a value of the column (loaded data; `doc.lint` only) |
| LINT023 | Info | A visible measure is in a hidden table, so the field list does not show it |

The [Best Practice Analyzer](#best-practice-analyzer) is a separate, model-only analysis (`model.analyze`, `dashcraft analyze`) that runs rule files in Microsoft's Best Practice Analyzer format; its rules have their own ids.

## LINT001 / LINT002: visual field missing from the model

LINT001 and LINT002 check every projection (`queryState.<role>.projections[i].field`). They also check the `Column`/`Measure` references inside `visual.objects` and `visualContainerObjects`, such as conditional formatting and selectors.

- **Column, Measure, Aggregation:** the table must exist (LINT001) and the column or measure must be on it (LINT002).
  - A measure bound as a column, or a column bound as a measure, is flagged.
  - So is a measure bound to the wrong home table.
- **HierarchyLevel:** the hierarchy and level must exist. For auto date/time variations, only the base column is checked.
- **Literals and unknown expressions** are not checked.

Origin: `…/visual.json#/visual/query/queryState/<role>/projections/<i>/field`, or the pointer inside `objects`.

Suggestions, in order:

- the closest field on the same table (case-insensitive, small edit distance, or a word prefix/suffix such as `Category` → `Category Name`);
- the same name on another table;
- the closest field anywhere.

## LINT003: stale `queryRef` / `nativeQueryRef`

Power BI generates `queryRef` from the field: `Table.Column`, `Table.Measure`, `Sum(Table.Column)`, `CountNonNull(T.C)` (Count), `Count(T.C)` (Count distinct), and `Table.Hierarchy.Level` (with the variation column for auto date/time). Selectors in `objects` use it as their key. When a field is renamed in the model but the visual keeps its old `queryRef`, the visual can break.

- **Warning:** the `queryRef` names a different field, for example `Orders.Total Sales count` while the field is `Orders[Total Sales]`, or the `queryRef` is missing.
- **Info:**
  - the same field with a different aggregation function name;
  - a `nativeQueryRef` that is neither the field name nor `<Aggregation> of <field>`;
  - a formatting `selector.metadata` that matches no projection's `queryRef` (that formatting is ignored).

These are Power BI conventions, so they are not flagged:

- case-only differences;
- `Sum(T.C)` on a plain column, and `T.C` on an aggregation. "Don't summarize" and switching the aggregation keep the original `queryRef`;
- numbered duplicates (`T.C1`) when the same field appears more than once.

Origin: `…/projections/<i>/queryRef` (or `/nativeQueryRef`). Suggestion: the expected value.

## LINT004: filter references a missing field

Report filters (`report.json#/filterConfig/filters/<i>`), page filters (`page.json`) and visual filters (`visual.json`) are checked the same way as LINT001/LINT002, covering both the filter `field` and every field in its `Where` condition.

## LINT005: sort references a missing field

Entries of `visual.query.sortDefinition.sort` are checked. Origin: `…/visual.json#/visual/query/sortDefinition/sort/<i>`.

## LINT006: dangling `visualInteractions`

The `source` and `target` of each `page.json` `visualInteractions` entry must name a visual on the same page. When you delete a visual, remove its interactions too. Origin: `page.json#/visualInteractions/<i>/source` (or `/target`).

## LINT007 / LINT008: DAX references and syntax

The DAX is parsed with `pbi_dax::syntax::parse_expression`. LINT007 checks the references and LINT008 reports syntax errors. Checked expressions:

- measures;
- calculated columns;
- calculated tables (partition `source`);
- role filter expressions. A missing role table is also LINT007.

How references resolve:

- **`Table`:** must be a model table. Names of `VAR`s are skipped.
- **`Table[Name]`:** must be a column or measure of that table.
- **`[Name]`:** must be a measure, or a column of any table (row context).
- **Names created in the same expression** (string literals in `ADDCOLUMNS`/`SELECTCOLUMNS`/`SUMMARIZE`) also count.
- **Function names** are not checked.

The message gives the line and column inside the expression. For TMDL measures, calculated columns and expressions, the origin line is the file line. A single-line value is on the declaration line, and a multi-line value starts on the next line. For partitions and role filters, the origin line is the object's line.

## LINT009 / LINT010: relationships

- **LINT009:** `fromColumn` and `toColumn` must name an existing table and column. Suggests the closest table or column.
- **LINT010** (Warning): the two key columns have different data types. Columns with `automatic`/`variant`/unknown types are not compared.

## LINT011: undefined query group

A partition's or shared expression's `queryGroup` must be declared in the model, because deploys fail otherwise. Suggests a similar group, or adding the `queryGroup` to `model.tmdl`.

## LINT012: dataset reference

- **Error:** `byPath` does not resolve to a semantic model folder (relative to the report folder) of the opened project, or to the lone report folder's sibling model.
- **Info:** `byConnection`. The model is remote, so field references are not checked.

If the folder exists but its model failed to load, the reader's own error (`CORE003`) covers it. The linter only adds a note.

## LINT013: M references

Partition M sources and M shared expressions are parsed with `pbi_m::parse_expression`.

Identifiers that are not bound are flagged (Warning). Bound means one of:

- a `let` step, a function parameter, `each`'s `_`, a record field, or a `catch` parameter;
- a shared expression or parameter, or another query (table name);
- an undotted library name.

Dotted names (`Table.SelectRows`, `Int64.Type`) are treated as library members and never flagged.

- M is case-sensitive. A case-only mismatch with a query name gets "use `StorageContainerUrl`".
- Other unbound names get the closest step or query name.
- M that does not parse is reported as Info, and its references are not checked.

Column renames inside M steps (renaming `qty` → `Quantity` while an earlier step still uses `qty`) need data and are not checked.

## LINT014: duplicate names

- **Error:** two pages of a report with the same internal `name`, or two visuals on a page with the same `name`.
- **Warning:** two pages with the same display name (case-insensitive).

## LINT015: visual outside its page or zero-size (Warning)

A visible visual must have a positive width and height, and lie within `0..page.width` × `0..page.height`. The tolerance is 0.5 page units. Origin: `visual.json#/position`.

## LINT016: overlapping visuals (Info)

Two visible visuals overlap when their rectangles intersect by more than 0.5 units.

These are skipped:

- groups;
- decorative `shape`/`basicShape`/`image` visuals, such as z-ordered page-frame shapes;
- hidden visuals;
- pairs inside the same group.

Pages with more than 1000 visuals are skipped (noted).

## LINT017: model column references

A column's `sortByColumn` and every hierarchy level's `column` must name a column of the same table.

## LINT018: measure format strings

A measure may have a static `formatString` or a dynamic `formatStringDefinition`, not both. Power BI Desktop refuses to load a model that sets both; this was found by the Desktop ground-truth suites (`reference/groundtruth/`). The suggestion is to remove `formatString`.

## LINT019: circular or self-referencing `sortByColumn`

A column cannot sort by itself (`c.sortByColumn == c.name`), nor can a chain of `sortByColumn` references form a cycle (`A → B → A` or `A → B → C → A`). Power BI Desktop refuses to evaluate models with circular sort-by dependencies with a circular dependency error.

Origin: `c.origin` (the column declaration). Suggestion: remove `sortByColumn` on the flagged column or break the cycle.

## LINT020: multiple active relationships between the same pair of tables

At most one active relationship (`is_active = true`) may exist between any two tables in the model, regardless of direction. Power BI Desktop refuses to evaluate models with multiple active direct relationships between the same pair of tables because the filter propagation path is ambiguous. Any additional relationships between those tables must be inactive (`is_active = false`), activated only explicitly in DAX via `USERELATIONSHIP()`.

Origin: `r.origin` (the relationship declaration). Suggestion: deactivate the flagged relationship or the conflicting active relationship.

## LINT021: ambiguous active relationship paths

Filters flow over each active relationship from its one side to its many side, and back as well when it filters both directions (always for one-to-one). The model is ambiguous when one table can filter another along two different active paths, for example `Date → Orders` directly and `Date → Targets → Orders`. Power BI Desktop refuses to make such a relationship active ("an active set of indirect relationships already exists"), and DashCraft's relationship edits refuse it too (`REL002`, `model.relationship.validate`).

The check takes the active relationships in model order and flags the first one that closes a second path. That relationship then counts as inactive for the ones after it. Relationships already flagged by LINT020, and ones that name a missing table, are skipped. The message names both paths. Suggestion: deactivate the flagged relationship or one on the other path; `USERELATIONSHIP` can still use an inactive relationship in a measure.

Origin: `r.origin` (the relationship declaration).

## LINT022: sort-by column not one value per value

Power BI Desktop only lets `T[C]` sort by `T[S]` when the loaded data has at most one value of `S` for each value of `C`. Otherwise it refuses with "There can't be more than one value in 'S' for the same value in 'C'". A model edited elsewhere, or data that changed since the sort was set, can break this.

This rule needs the loaded data, so `pbi_core::lint` does not run it. `pbi_session::Session::lint` (used by `doc.lint`, the app and `dashcraft lint`) adds it for every table with data loaded; tables without data are skipped. The message names a value of `C` and two of its `S` values. Suggestion: sort by a column with one value per value, or remove `sortByColumn`.

Sort-by cycles are LINT019, and a missing sort-by column is LINT017.

## LINT023: visible measure in a hidden table (Info)

A hidden table hides everything in it from the report field list, including measures that are not hidden themselves. Visuals that already use such a measure keep working. This is often intended, for helper measures that only other measures use, so the finding is informational. Suggestion: hide the measure as well, so the model says what it means, or move it to a visible table.

Origin: the measure declaration.

## Best Practice Analyzer

`pbi_core::lint::bpa::analyze` (registry command `model.analyze`, CLI `dashcraft analyze`) checks the semantic model against best-practice rules written in the Best Practice Analyzer rule format: a JSON array of rules, each with an `ID`, `Name`, `Category`, `Description`, `Severity`, `Scope`, a Dynamic LINQ `Expression` evaluated on every object in scope, and optional `FixExpression` and `CompatibilityLevel`. An object for which the expression is true is a finding. It is independent of LINT001–LINT023: it never looks at reports, and the LINT rules are not rewritten as BPA rules.

### Rule sets

- **Built in:** Microsoft's 71 rules (`bpa/rules/BPARules.json` from `microsoft/Analysis-Services`, MIT; source and commit in `bpa/rules/SOURCE.txt`, licence in `bpa/rules/LICENSE`), embedded unmodified. Categories: Performance 24, Formatting 15, DAX Expressions 12, Maintenance 9, Error Prevention 8, Naming Conventions 3. Severities: 18 info (1), 40 warning (2), 13 error (3).
- **Rule files** in the same format (`--rules`, `rules`) run in addition to the built-in rules, or instead of them (`--no-built-in`, `includeBuiltIn: false`). A JSON object with a `rules` array is accepted too, property names are matched case-insensitively and a UTF-8 BOM is skipped. A rule whose `ID` equals (case-insensitively) an earlier rule's replaces it, so a rule file can override a built-in rule. An entry without an `ID`, or with an expression over 64 KiB, is reported in `invalidRules` and the rest of the file still runs; a file that is not JSON, not a rule list, over 16 MiB or with more than 10 000 rules is an error.
- **Severity:** 1 is `info`, 2 `warning`, 3 and above `error`; the text forms `info`, `warning`, `error` (and `low`, `medium`, `high`) are read as 1, 2 and 3.
- **Compatibility level:** a rule whose `CompatibilityLevel` is above the model's is `skipped`.

### How a rule runs

The `Scope` names object kinds: `Model`, `Table`, `CalculatedTable`, `CalculationGroup`, `DataColumn`, `CalculatedColumn`, `CalculatedTableColumn`, `Measure`, `KPI`, `Hierarchy`, `Level`, `Relationship` (`SingleColumnRelationship`), `Partition`, `NamedExpression`, `ModelRole`, `TablePermission`, `CalculationItem`, `ProviderDataSource`, `StructuredDataSource`, `Perspective`, `Culture`. The expression is evaluated with each object of those kinds as `it`.

Property names are the Tabular Object Model's (the TMSL property names): the analyzer reads them from the model's TMSL form, so properties DashCraft keeps but does not model (unknown fields) are visible to rules too. A property TMSL leaves out has its TOM default (`IsAvailableInMDX` true, `SummarizeBy` `Default`, `IsKey` false, …). Enum properties compare with their TOM names (`DataType = "Int64"`, `CrossFilteringBehavior = CrossFilteringBehavior.BothDirections`). Besides stored properties, objects have the computed members rules rely on:

- every object: `Name`, `ObjectTypeName`, `ObjectType`, `Model`, `Table`, `IsHidden`/`IsVisible`, `Description`, `DisplayFolder`, `DaxObjectName`, `DaxObjectFullName`, `DaxTableName`, `GetAnnotation(name)`, `HasAnnotation(name)`, `TranslatedNames`/`TranslatedDescriptions`/`TranslatedDisplayFolders` (indexed by culture or culture name);
- DAX objects (measures, calculated columns and tables, calculation items, KPIs, table permissions): `Expression`, `DependsOn` and `ReferencedBy` (from `pbi-dax`'s reference analysis, with `.Measures`, `.Columns`, `.Tables`, `.AllMeasures`, `.AllColumns`, `.AllTables`, `.Deep()`, `.Any(…)`, `.Count`, and per-reference `FullyQualified`), and `Tokenize()`;
- tables: `Columns`, `Measures`, `Partitions`, `Hierarchies`, `CalculationItems`, `IsCalculated`, `RowLevelSecurity`, `ObjectLevelSecurity`, `UsedInRelationships`;
- columns: `DataType`, `Type`, `SourceColumn`, `SummarizeBy`, `SortByColumn`, `UsedInRelationships`, `UsedInSortBy`, `UsedInHierarchies`, `UsedInLevels`, `UsedInVariations`, `ObjectLevelSecurity`;
- measures: `DataType` (the result type `pbi_dax::static_scalar_type` infers, named like the engine: `Int64`, `Double`, `Decimal`, `String`, `DateTime`, `Boolean`, `Variant` for an `IF`/`SWITCH` mixing types; a measure that is only `BLANK()` is `Int64`), `FormatStringExpression`, `DetailRowsExpression`, `KPI`;
- relationships: `FromTable`, `ToTable`, `FromColumn`, `ToColumn`, `IsActive`, `FromCardinality`, `ToCardinality`, `CrossFilteringBehavior`, `SecurityFilteringBehavior`, `JoinOnDateBehavior`;
- partitions: `SourceType`, `Mode`, `Expression`, `Query`, `DataSource`; named expressions: `Expression`, `Kind`; roles: `ModelPermission`, `TablePermissions`, `RowLevelSecurity`, `Members`; table permissions: `Table`, `Role`, `FilterExpression`, `MetadataPermission`; hierarchies: `Levels`; levels: `Hierarchy`, `Column`, `Ordinal`; calculation items: `Expression`, `Ordinal`, `FormatStringExpression`, `CalculationGroup`;
- the model: `Tables`, `AllColumns`, `AllMeasures`, `AllHierarchies`, `AllLevels`, `AllPartitions`, `AllCalculationItems`, `Relationships`, `Roles`, `Expressions`, `DataSources`, `Perspectives`, `Cultures`, `DefaultMode`, `Database.CompatibilityLevel`.

`Tokenize()` returns the DAX tokens of the object's expression (from `pbi-dax`'s lexer), each with `Type`, `Text`, `Next`, `Previous` and `Index`. Token types: `TABLE`, `VARIABLE`, `TABLE_OR_VARIABLE`, `COLUMN`, `MEASURE`, `COLUMN_OR_MEASURE`, `FUNCTION`, `STRING_LITERAL`, `INTEGER_LITERAL`, `REAL_LITERAL`, `VAR`, `RETURN`, `IN`, `NOT`, `TRUE`, `FALSE`, `ASC`, `DESC`, `PLUS`, `MINUS`, `MULT`, `DIV`, `EXP`, `CONCAT`, `EQUALS`, `STRICT_EQUALS`, `NOT_EQUALS`, `LESS_THAN`, `LESS_THAN_OR_EQUAL`, `GREATER_THAN`, `GREATER_THAN_OR_EQUAL`, `AND`, `OR`, `OPEN_PARENS`, `CLOSE_PARENS`, `OPEN_CURLY`, `CLOSE_CURLY`, `COMMA`, `DOT`, `OTHER`; the ambiguous `COLUMN_OR_MEASURE` and `TABLE_OR_VARIABLE` compare equal to either resolved form.

### Supported Dynamic LINQ

- **Literals and names:** numbers, strings in `"…"` or `'…'` (a doubled quote is one quote; backslashes stay as written, so regular-expression escapes pass through), `true`, `false`, `null`, `it`, `outerIt` (the object of the enclosing lambda), `current`, enum constants (`DataType.String`, `CrossFilteringBehavior.BothDirections`) and token-type names. Keywords are case-insensitive.
- **Operators:** `?:`, `iif(c, a, b)`, `??`, `or`/`||`, `and`/`&&`, `not`/`!`, comparisons `=`, `==`, `!=`, `<>`, `<`, `<=`, `>`, `>=` (strings compare ordinally, enums with strings by name), `+` (numbers or string concatenation), `-`, `*`, `/`, `%`/`mod`, `&`, member access `.` and indexers `[…]` (string characters, list positions, translations, collections by name).
- **Collections:** `Any`, `All`, `Count`, `LongCount`, `Where`, `Select`, `First`, `FirstOrDefault`, `Last`, `LastOrDefault`, `Sum`, `Min`, `Max`, `Average`, `Contains`, `Distinct`, `ToList`, `ToArray`, `AsEnumerable`, with a lambda body (`Any(Name = "x")`) or an explicit parameter (`Any(c => c.Name = "x")`).
- **Strings:** `Contains`, `StartsWith`, `EndsWith` (optionally with a `StringComparison`), `ToUpper`, `ToLower` (and the invariant forms), `Trim`, `TrimStart`, `TrimEnd`, `Replace`, `IndexOf`, `LastIndexOf`, `Substring`, `Split`, `ToCharArray`, `Length`, `Equals`.
- **Static helpers:** `string.IsNullOrEmpty`, `string.IsNullOrWhiteSpace`, `string.Concat`, `string.Equals`, `RegEx.IsMatch(input, pattern[, RegexOptions.IgnoreCase])`, `Math.Abs`, `Floor`, `Ceiling`, `Round`, `Min`, `Max`, `Convert.ToString`, `ToInt16`/`ToInt32`/`ToInt64`, `ToDouble`, `ToDecimal`, `ToSingle`, and `char.IsControl`, `IsWhiteSpace`, `IsLetter`, `IsDigit`, `IsLetterOrDigit`, `IsUpper`, `IsLower`, `IsPunctuation`, `ToUpper`, `ToLower`.
- **Regular expressions** (`RegEx.IsMatch`): literals, `.`, `^`, `$`, `\b`, `\B`, classes with ranges and `\d \D \w \W \s \S`, the usual escapes, groups (capturing, `(?:…)`, named), lookaheads `(?=…)` and `(?!…)`, alternation and greedy or lazy quantifiers. Backreferences, lookbehind and `\p{…}` are not supported. Matching is a non-backtracking automaton, so a pattern cannot take exponential time.

### Statuses

Each rule gets a status in `rules[]`:

- `evaluated`: run on every object in scope; the findings are complete.
- `partial`: some objects could not be evaluated (for example a property that is a structure, or a method on a value of the wrong type); the findings on the others are reported, and `reason` names the first failure and its object.
- `unsupported`: no object could be evaluated, the expression does not parse, or the scope names no known object kind; `reason` and `expression` say why. Nothing is silently counted as "no violation".
- `skipped`: the rule's compatibility level is above the model's.

**Coverage:** all 71 built-in rules evaluate fully (`evaluated`, none `partial`, `unsupported` or `skipped`) on the Acme Outfitters example and the four committed Microsoft samples (`crates/pbi-core/tests/bpa.rs`), and on synthetic models that break each rule at least once and pass each rule (`bpa/tests_default.rs`). Five rules read statistics annotations that VertiPaq Analyzer writes into a model (`Vertipaq_Cardinality`: `AVOID_BI-DIRECTIONAL_RELATIONSHIPS_AGAINST_HIGH-CARDINALITY_COLUMNS`; `LongLengthRowCount`: `REDUCE_USAGE_OF_LONG-LENGTH_COLUMNS_WITH_HIGH_CARDINALITY`; `DateTimeWithHourMinSec`: `SPLIT_DATE_AND_TIME`; `Vertipaq_RowCount`: `LARGE_TABLES_SHOULD_BE_PARTITIONED`; `Vertipaq_RIViolationInvalidRows`: `FIX_REFERENTIAL_INTEGRITY_VIOLATIONS`). They evaluate, but find nothing unless the model carries those annotations; DashCraft does not compute them from the data.

`DataType` of a measure comes from `pbi-dax`'s static types. On 68 measures whose types Power BI Desktop's engine reported, it agrees except for `INT` of a currency (the engine keeps `Decimal`) and `AVERAGEX` over a currency measure (the engine keeps `Decimal`); `bpa/tests_constructs.rs` lists them.

### Limits

Rule files and expressions are untrusted input. Every limit below makes the rule (or, per object, the object) not evaluated, with the reason: a rule hitting one is `partial` or `unsupported`, never a crash or "no violation".

- **Files**: at most 16 MiB and 10 000 rules per file, 64 KiB and 20 000 tokens per expression.
- **Depth**: the expression tree is at most 256 levels tall, counted exactly (every operator at every precedence, member access, call, index and lambda is a level; parentheses add none), and at most 40 levels of nested parentheses, arguments or branches. Evaluation stops at the same depth, through lambdas too. An analysis runs on its own thread with a 16 MiB stack; the tallest tree accepted takes about 2.2 MiB of it in a debug build, much less in a release build.
- **Regular expressions**: 20 000 instructions, 320 000 units of compile work (every copy a repeat makes counts, even of a body that compiles to nothing), 3 MiB compiled and 64 nested groups per pattern. Classes are kept as sorted, merged ranges, searched in logarithmic time and shared by every copy a repeat makes, so the compiled size is linear in the pattern. Compiled patterns are cached per analysis up to 4 096 patterns or 32 MiB (patterns and compiled forms), then the cache is emptied. Compiling and matching spend the steps of the object being evaluated (the pattern and the input count too): a match gets only what is left of the object's and the rule's budget.
- **Values**: no operation builds a string over 1 MiB (`+`, `&`, `String.Concat`, `Replace`) or a list over 262 144 elements (`Split`, `ToCharArray`). Model text longer than 1 MiB is still read, and operations that do not lengthen it still apply.
- **Work**: a step budget (5 million per object, 100 million per rule), and a budget of 256 MiB materialized (every intermediate string and collection element, and every copy of one, counts) per object and 16 GiB per rule; when the rule's budget runs out, its remaining objects are not evaluated. Steps count expression nodes, each element a collection method walks or compares (`Distinct` hashes its elements, strings and enumeration values included, under every form they compare equal in; `Contains`, `First`, `Sum`, indexing by name and dependency lists count theirs), and text read (one step per 8 bytes of a string method's or static helper's input, of a comparison of strings or enumeration values (`=`, `Equals`, `Contains`) and of the strings `Distinct` hashes, `Length` and indexing). `Trim` with characters uses a set. No builtin does more than linear work per step charged.
- **Cancellation**: `Options::cancel` is checked at every step; a cancelled analysis stops within one step, marks the running rule's objects not evaluated (`the analysis was cancelled`), runs no further rule and sets `cancelled`. `model.analyze` sets it when its request is cancelled or dropped.

`max_findings` (`maxFindings`, default 10 000) caps the findings returned; the rest are counted in `findingsOmitted` and in the summary. The parser and the interpreter have a fuzz target (`fuzz/fuzz_targets/bpa_rules.rs`).
