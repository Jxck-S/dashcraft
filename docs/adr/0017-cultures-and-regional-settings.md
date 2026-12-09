# ADR-0017: Cultures and regional settings

- Status: Accepted
- Date: 2026-12-08
- Deciders: the project owner
- Related: [ADR-0011](0011-desktop-ground-truth.md) (ground truth), golden rules 1 (clean-room) and
  13 (determinism), [DESKTOP-PLAN M16.8](../DESKTOP-PLAN.md#m16-get-data-local-connectors-and-m-library),
  [ADR-0022](../DESKTOP-PLAN.md#new-adrs-required) (UI localization, proposed).

## Context

Power BI formats and parses with a culture: the model's `culture` drives DAX `FORMAT`, `FIXED`,
`VALUE` and the visuals' number and date labels; Power Query takes an optional culture argument
in `Number.FromText`, `Date.FromText`, `Text.From`, `Number.ToText`, `Table.TransformColumnTypes`
and `Comparer.FromCulture`. DashCraft was `en-US` only, with a separate table of Desktop's month
and day names for 18 languages in `pbi-m`. Both engines (M in layer 1, DAX in layer 2) and the
renderer need the same culture data, and `pbi-m` had to stay free of workspace dependencies so it
builds and fuzzes on its own.

## Decision

1. **One std-only crate, `pbi-locale`, in layer 0.** It holds the culture tables (39 cultures, the
   invariant culture, tag aliases and language fallback) and the culture-aware helpers: digit
   grouping (including Indian grouping and minimum grouping), currency and percent layouts (DAX's
   and Power Query's negative forms), number, date and time parsing, case mapping (Turkish dotted
   and dotless i) and comparison. It has no dependencies, workspace or external.
2. **Layer rule.** `pbi-m` may depend on `pbi-locale` and on nothing else in the workspace;
   `xtask/src/layers.rs` lists `pbi-model` and `pbi-locale` as the isolated crates and allows the
   edges `m → locale`, `dax → locale` and `render → locale`. `pbi-m` still builds and fuzzes
   without the engine, DataFusion or any I/O.
3. **Which culture.** DAX and the renderer use the model's `culture` (`Session::eval_context`
   passes it with `EvalContext::with_culture`; `DataView.culture` carries it into the visuals and
   the render-cache fingerprint), or the explicit `locale` argument of `FORMAT` and `FIXED`. M uses
   the culture argument of each call, else `en-US`. An unknown tag falls back to its language, then
   to `en-US`; an empty tag is `en-US`. The operating system's locale, environment variables and
   the UI language are never read: output depends only on the files and the arguments, so renders
   stay identical on every machine. The UI locale is ADR-0022's concern.
4. **Semantics follow the consumer.** M follows .NET (`"t"` is `h:mm tt` in `en-US`); DAX follows
   the VBA named formats (`Short Time` is 24-hour in every culture, `ttttt` is `HH:mm:ss`), and East
   Asian cultures print English names for VBA custom tokens (`mmm`, `dddd`) as Desktop does.
5. **Data provenance.** The tables are hand-written facts (month and day names, separators,
   date orders, patterns, currency symbols) checked against Power BI Desktop's output and public
   documentation; the 18 languages of the former `date_names.rs` table keep the names Desktop
   printed. They are not generated or copied from CLDR, ICU or .NET source files. If tables are
   later derived from CLDR, the generator, the CLDR version and the Unicode License attribution go
   into `THIRD_PARTY_NOTICES.md` with them.
6. **Verification.** `en-US` output stays equal to Desktop's recordings (the `format` suite and
   the M suites). Other cultures are tested by unit tests and by the `format-cultures` corpus,
   which is recorded on Windows under ADR-0011 like every other suite; until then its comparison
   prints `SKIP`.

## Alternatives considered

- **ICU4X or another culture crate.** Complete CLDR data, but a large dependency in layer 0 and
  in `pbi-m`, data that follows CLDR rather than the .NET and VBA forms Desktop prints, and a
  licence and size review for every update.
- **Use the operating system's locale.** Breaks determinism (golden rule 13) and makes renders
  and tests depend on the machine.
- **Culture code inside `pbi-dax` and `pbi-m` separately.** Duplicates tables that must agree
  (as the month names already were) and keeps the renderer without culture data.

## Consequences

- DAX `FORMAT`, `FIXED`, `VALUE`, `USERCULTURE()`, M conversions and comparers, and the visuals'
  labels honour the model's or the call's culture; models in `en-US` render as before.
- Adding a culture is a table entry in `pbi-locale` plus tests; tags outside the 39 fall back by
  language.
- `pbi-locale`'s parsers read untrusted text and have the `locale_parse` fuzz target.
- Open: Desktop recordings for non-`en-US` cultures (the `format-cultures` suite and M culture
  cases), cultures beyond the bundled 39, M's default culture from the file's regional setting
  (M without a culture argument is `en-US` today), and `Csv.Document` cultures (M16.3).
