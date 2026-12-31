# DAX function coverage (`pbi-dax`)

Hand-maintained. Every function the evaluator registers
(`pbi_dax::supported_functions()`) must have a row here — the test
`functions_md_lists_every_supported_function` checks it — and at least one
test expression in `tests/functions.rs` (`every_supported_function_is_tested`).

Status:

- **supported** — DAX semantics as documented by Microsoft, including BLANK
  handling;
- **partial** — works for the common forms; the notes say what differs or
  is missing.

Any other function name fails with `DaxError::UnsupportedFunction` (shown as
⚠ + the DAX text; never a crash).

## Logical and information

| Function | Status | Notes |
|---|---|---|
| `IF` | supported | |
| `SWITCH` | supported | `SWITCH(TRUE(), cond, result, …)` works (DAX `=` matching). |
| `COALESCE` | supported | |
| `AND` | supported | FALSE (not BLANK) when both are BLANK (Desktop ground truth). |
| `OR` | supported | FALSE (not BLANK) when both are BLANK (Desktop ground truth). |
| `NOT` | supported | |
| `TRUE` | supported | |
| `FALSE` | supported | |
| `BLANK` | supported | |
| `ISBLANK` | supported | |
| `IFERROR` | supported | Infinity and `NaN` count as errors (`IFERROR(1 / 0, 9)` is 9). Cancellation, depth and cycle errors are not swallowed. |
| `ISERROR` | supported | TRUE for infinity and `NaN` too. |
| `ISNUMBER` | supported | |
| `ISTEXT` | supported | |
| `ISNONTEXT` | supported | |
| `ISNUMERIC` | supported | Same as `ISNUMBER`: whole, decimal and fixed decimal numbers. |
| `ISSTRING` | supported | Same as `ISTEXT`. |
| `ISBOOLEAN` | supported | Same as `ISLOGICAL`. |
| `ISINT64` | supported | Whole numbers only; BLANK is FALSE, as for every type test. |
| `ISINTEGER` | supported | Same as `ISINT64`. |
| `ISDOUBLE` | supported | Decimal (floating-point) numbers only. |
| `ISDECIMAL` | supported | Fixed decimal (currency) numbers only. |
| `ISCURRENCY` | supported | Same as `ISDECIMAL`. |
| `ISDATETIME` | supported | |
| `ISLOGICAL` | supported | |
| `ISEVEN` | supported | |
| `ISODD` | supported | |
| `CONVERT` | supported | `INTEGER` rounds half away from zero. |
| `CONTAINS` | supported | DAX `=` comparison per column. |
| `CONTAINSROW` | supported | Strict (`==`) comparison, like `IN`. |
| `IF.EAGER` | supported | Evaluates both branches (an error in either is raised), then chooses like `IF`. |
| `ERROR` | supported | Raises an evaluation error with the text (caught by `IFERROR`). |
| `EVALUATEANDLOG` | supported | Returns the value; the label goes to the `tracing` debug log instead of a trace event. |
| `USERCULTURE` | supported | Returns the evaluation context's culture (`EvalContext::culture`, falling back to `model.culture`, else `en-US`). |
| `ISAFTER` | supported | Scalar form: `(value, start[, ASC\|DESC], …)` compared pair by pair. |
| `ISONORAFTER` | supported | As `ISAFTER`; equal tuples count. |
| `BITAND` | supported | 64-bit integers (arguments truncated). BLANK when either is BLANK. |
| `BITOR` | supported | BLANK when both are BLANK. |
| `BITXOR` | supported | BLANK when both are BLANK. |
| `BITLSHIFT` | supported | A negative shift goes right; shifts of 64 bits or more give 0 (−1 for negative numbers shifted right). |
| `BITRSHIFT` | supported | Arithmetic (sign-keeping) shift. |

## Math and statistics

| Function | Status | Notes |
|---|---|---|
| `DIVIDE` | supported | |
| `ABS` | supported | |
| `INT` | supported | |
| `ROUND` | supported | |
| `ROUNDUP` | supported | |
| `ROUNDDOWN` | supported | |
| `TRUNC` | supported | |
| `MOD` | supported | BLANK for a BLANK number, also with divisor 0. |
| `POWER` | supported | As `^`: an error without a finite result (`0 ^ 0`, `0 ^ -1`); a negative number has odd roots. |
| `SQRT` | supported | |
| `SIGN` | supported | |
| `CURRENCY` | supported | Rounds to 4 decimals (fixed decimal). |
| `PI` | supported | |
| `SQRTPI` | supported | |
| `EXP` | supported | |
| `LN` | supported | `LN(BLANK())` is minus infinity, while `LN(0)` is an error (as in the service; also `LOG` and `LOG10`). |
| `LOG` | supported | Base 10 by default (a BLANK base is an error); base 2 and 10 use exact `log2`/`log10`. |
| `LOG10` | supported | |
| `SIN` | supported | |
| `COS` | supported | |
| `TAN` | supported | |
| `COT` | supported | `\|x\|` must be non-zero and below 2^27. |
| `ASIN` | supported | |
| `ACOS` | supported | |
| `ATAN` | supported | |
| `ACOT` | supported | Result in `(0, π)`. |
| `SINH` | supported | |
| `COSH` | supported | |
| `TANH` | supported | |
| `COTH` | supported | |
| `ASINH` | supported | |
| `ACOSH` | supported | |
| `ATANH` | supported | |
| `ACOTH` | supported | |
| `DEGREES` | supported | |
| `RADIANS` | supported | |
| `FACT` | supported | Truncates; 0 to 170 (`Double`). |
| `COMBIN` | supported | Whole number (`Double` past 64 bits). |
| `COMBINA` | supported | |
| `PERMUT` | supported | |
| `GCD` | supported | Two arguments (as in DAX), non-negative and below 2^53; BLANK when both are BLANK. |
| `LCM` | supported | As `GCD`. |
| `QUOTIENT` | supported | BLANK for a BLANK number, also with divisor 0. |
| `EVEN` | supported | |
| `ODD` | supported | |
| `MROUND` | supported | Same signs required; BLANK number gives BLANK. |
| `CEILING` | supported | Result typed like the significance (currency numbers stay currency). |
| `ISO.CEILING` | supported | Result typed like the number. |
| `FLOOR` | supported | Same signs required. |
| `RAND` | supported | Deterministic: SplitMix64 seeded with a fixed value per evaluation (query, measure, calculated column). |
| `RANDBETWEEN` | supported | As `RAND`. |
| `PRODUCT` | supported | |
| `PRODUCTX` | supported | |
| `MEDIAN` | supported | Error over dates, as in Desktop. |
| `MEDIANX` | supported | A BLANK result counts as 0; the median is BLANK when it is such a result. |
| `PERCENTILE.INC` | supported | |
| `PERCENTILE.EXC` | supported | |
| `PERCENTILEX.INC` | supported | A BLANK result counts as 0; the percentile is BLANK when it is such a result. |
| `PERCENTILEX.EXC` | supported | A BLANK result counts as 0 (Desktop ground truth); as `PERCENTILEX.INC`. |
| `STDEV.S` | supported | BLANK without values, NaN for one value. |
| `STDEV.P` | supported | |
| `STDEVX.S` | supported | BLANK without values, NaN for one value. |
| `STDEVX.P` | supported | |
| `VAR.S` | supported | BLANK without values, NaN for one value. |
| `VAR.P` | supported | |
| `VARX.S` | supported | BLANK without values, NaN for one value (Desktop ground truth). |
| `VARX.P` | supported | |
| `RANKX` | supported | `ASC`/`DESC` (or 1/0), `SKIP`/`DENSE`, optional value; BLANK compares as 0. |
| `RANK.EQ` | supported | Over the column's visible rows; BLANK when the value is not in the column. |
| `GEOMEAN` | supported | Values must be positive. |
| `GEOMEANX` | supported | |

## Statistical distributions

Own implementations (`src/eval/functions/special.rs`, no dependencies):
regularized incomplete gamma (series below `a + 1`, Legendre continued
fraction above) and beta (continued fraction on the fast-converging side,
`x` and `1 − x` passed separately), both with modified Lentz evaluation and
cancellation-free prefactors for large shape parameters; Stirling-series
`ln Γ`; Halley's method for the normal quantile and safeguarded Newton
(bisection inside a shrinking bracket) for the other inverses. Accuracy: a
relative error of about 1e-13 or better (tests compare 120+ points against
closed forms and an independent implementation at 1e-12). Degrees of
freedom, `alpha`/`beta` and Poisson `x`/`mean` are limited to 10¹⁰ so every
evaluation stays bounded (a deviation for larger values); results are
always finite.

| Function | Status | Notes |
|---|---|---|
| `NORM.DIST` | supported | |
| `NORM.INV` | supported | |
| `NORM.S.DIST` | supported | |
| `NORM.S.INV` | supported | |
| `EXPON.DIST` | supported | |
| `POISSON.DIST` | supported | |
| `BETA.DIST` | supported | Optional bounds `A`, `B`. |
| `BETA.INV` | supported | |
| `CHISQ.DIST` | supported | |
| `CHISQ.DIST.RT` | supported | |
| `CHISQ.INV` | supported | |
| `CHISQ.INV.RT` | supported | |
| `T.DIST` | supported | |
| `T.DIST.2T` | supported | |
| `T.DIST.RT` | supported | |
| `T.INV` | supported | |
| `T.INV.2T` | supported | |
| `CONFIDENCE.NORM` | supported | |
| `CONFIDENCE.T` | supported | |

## Financial

Standard annuity and investment calculations following Power BI semantics.
Cash flows paid out are represented by negative numbers, and cash
flows received are represented by positive numbers.

`type` is rounded to the nearest integer, then must be 0 or 1. `PMT`, `PV`
and `FV` require a finite `nper >= 1` (BLANK is an error), as documented for
[PMT](https://learn.microsoft.com/en-us/dax/pmt-function-dax),
[PV](https://learn.microsoft.com/en-us/dax/pv-function-dax) and
[FV](https://learn.microsoft.com/en-us/dax/fv-function-dax).
Rates must be greater than -1. Tiny rates use stable logarithms and
exponentials; `PMT` and `PV` discount positive-rate cash flows to avoid
intermediate growth overflow, and `NPER` preserves small positive growth ratios.

From `IPMT` on, a `NaN` or infinite number argument (`0/0`, `1/0`) is an
error, as in Power BI Desktop, except where Desktop returns a limit: `SLN`
with an infinite life is 0, `RRI` with an infinite `nper` or `pv` is 0 or
−1, `XNPV` with an infinite rate keeps the first flow and with a `NaN` rate
returns `NaN`. Desktop also returns values for some infinite arguments of
the security functions (`ACCRINT`, `DISC`, `TBILLPRICE` …) and of
`AMORLINC`/`AMORDEGRC`, and for a non-finite `DB` salvage; those are
errors here. Loops over periods are bounded and cancellable.

| Function | Status | Notes |
|---|---|---|
| `PMT` | supported | Periodic loan payment: `PMT(rate, nper, pv[, fv][, type])`. |
| `PV` | supported | Present value of an annuity: `PV(rate, nper, pmt[, fv][, type])`. |
| `FV` | supported | Future value of an annuity: `FV(rate, nper, pmt[, pv][, type])`. |
| `NPER` | supported | Number of payment periods: `NPER(rate, pmt, pv[, fv][, type])`. |
| `RATE` | supported | Newton iteration from `guess` (default 0.1), at most 20 steps to a change below 1e-7, as Excel documents; an error when it does not converge. |
| `IPMT` | supported | Interest part of payment `per` (1 to `nper`); with `type` 1 the first payment has no interest. |
| `PPMT` | supported | `PMT − IPMT`. |
| `ISPMT` | supported | Equal principal repayments; `per` counts from 0. |
| `CUMIPMT` | supported | Sum of `IPMT` over `startPeriod`–`endPeriod` (rounded; 1 ≤ start ≤ end ≤ `nper`; `rate`, `nper` and `pv` positive; at most a million periods, counted exactly past 2^53). |
| `CUMPRINC` | supported | As `CUMIPMT`, for the principal. |
| `EFFECT` | supported | `npery` is rounded half away from zero (as in Power BI Desktop) and must then be at least 1; `(1 + rate/npery)^npery − 1` by binary exponentiation, which reproduces Desktop's last bits. |
| `NOMINAL` | supported | `npery` as in `EFFECT`; `npery·((1 + rate)^(1/npery) − 1)`. |
| `RRI` | supported | `pv` and `fv` of opposite signs are an error. |
| `PDURATION` | supported | All arguments positive. |
| `SLN` | supported | |
| `SYD` | supported | |
| `DB` | supported | Rate rounded to three decimals; `month` (default 12) prorates the first year and the extra period `life + 1`. |
| `DDB` | supported | `factor` defaults to 2; `period` rounded half away from zero, then 1 to `life`; never depreciates below `salvage`. |
| `VDB` | supported | Fractional periods prorated; switches to straight line when larger unless `noSwitch` is TRUE. |
| `AMORLINC` | supported | French accounting (prorated first period, `basis` 0–4 except 2). |
| `AMORDEGRC` | supported | Coefficient 1.5, 2 or 2.5 for lives of 3–4, 5–6 or more years; each period rounded to whole units. |
| `DOLLARDE` | supported | `fraction` truncated; must be at least 1. |
| `DOLLARFR` | supported | As `DOLLARDE`. |
| `XNPV` | supported | Iterates the table: `values` and `dates` evaluated per row; days counted from the earliest date. |
| `XIRR` | supported | Power BI Desktop's search, reproduced black-box to within a few ulps: a sign walk on `1 + rate` from `1 + guess` (default 0.1), doubling the step until the sign changes, then halving it, stopping at a relative bracket width below 1e-8 with the sum below 1e-8 of the earliest flow; so, as in Desktop, the result is within about 1e-8 of the root and its last digits depend on `guess`. `alternateResult` (else an error) when there is no positive and negative flow or no convergence. |
| `COUPDAYBS` | supported | Coupon dates step back from `maturity` by 12/`frequency` months, month ends kept. |
| `COUPDAYS` | supported | Basis 0 and 4: 360/`frequency`; basis 3: 365/`frequency`; else the actual days. |
| `COUPDAYSNC` | supported | |
| `COUPNCD` | supported | |
| `COUPNUM` | supported | |
| `COUPPCD` | supported | |
| `ACCRINT` | supported | `calcMethod` TRUE (default) accrues from `issue`, FALSE from the coupon date before `settlement`. |
| `ACCRINTM` | supported | |
| `DISC` | supported | |
| `INTRATE` | supported | |
| `PRICEDISC` | supported | |
| `RECEIVED` | supported | |
| `YIELDDISC` | supported | |
| `PRICEMAT` | supported | |
| `YIELDMAT` | supported | |
| `TBILLEQ` | supported | `maturity` at most one year after `settlement`; the bond-equivalent formula for terms over 182 days. |
| `TBILLPRICE` | supported | As `TBILLEQ`. |
| `TBILLYIELD` | supported | As `TBILLEQ`. |
| `PRICE` | supported | |
| `YIELD` | supported | Closed form for one remaining coupon, else a bracketing search to the price. |
| `DURATION` | supported | Macaulay duration in years. |
| `MDURATION` | supported | `DURATION / (1 + yld / frequency)`. |
| `ODDFPRICE` | supported | Short and long odd first periods (quasi-coupon periods for a long one). |
| `ODDFYIELD` | supported | Bracketing search to the `ODDFPRICE` price. |
| `ODDLPRICE` | supported | Short and long odd last periods. |
| `ODDLYIELD` | supported | Bracketing search to the `ODDLPRICE` price. |

The security functions follow the Microsoft documentation of each function:
dates are truncated to whole days and must be in order
(`issue < settlement < maturity` where they apply), `frequency` must be 1, 2
or 4, `basis` 0 (US 30/360, the default), 1 (actual/actual), 2
(actual/360), 3 (actual/365) or 4 (European 30/360); other values are
errors.

## Text

| Function | Status | Notes |
|---|---|---|
| `UPPER` | supported | |
| `LOWER` | supported | |
| `LEN` | supported | |
| `LEFT` | supported | |
| `RIGHT` | supported | |
| `MID` | supported | |
| `TRIM` | supported | |
| `CONCATENATE` | supported | |
| `COMBINEVALUES` | supported | |
| `SUBSTITUTE` | supported | |
| `REPLACE` | supported | |
| `REPT` | supported | Result capped at 1 Mi characters; `""` for 0 times, BLANK for BLANK text. |
| `SEARCH` | supported | Case-insensitive, `?`/`*`/`~` wildcards. |
| `FIND` | supported | Case-sensitive. |
| `CONTAINSSTRING` | supported | FALSE in BLANK or empty text, whatever is looked for. |
| `CONTAINSSTRINGEXACT` | supported | |
| `EXACT` | supported | |
| `VALUE` | supported | |
| `FORMAT` | partial | Full format-string support (`pbi_dax::format_value`) across 39 bundled cultures (`pbi-locale`) plus language fallback (`en-US` on unknown tags). |
| `FIXED` | supported | |
| `UNICHAR` | supported | |
| `UNICODE` | supported | BLANK for BLANK or empty text. |

## Date and time

| Function | Status | Notes |
|---|---|---|
| `DATE` | supported | Years 0–49 are 2000–2049, 50–99 are 1950–1999, below 0 count from 1900. Months and days roll over, but day 0 is an error. BLANK for three BLANKs. |
| `TIME` | supported | Parts are rounded and roll over; a part over 32,767 or a negative time is an error. BLANK for three BLANKs. |
| `DATEVALUE` | partial | ISO (`yyyy-mm-dd`) and US (`m/d/yyyy`) text only. |
| `TIMEVALUE` | partial | `hh:mm[:ss] [AM/PM]` text. |
| `NOW` | supported | Local clock. |
| `TODAY` | supported | |
| `UTCNOW` | supported | |
| `UTCTODAY` | supported | |
| `YEAR` | supported | |
| `QUARTER` | supported | BLANK date gives BLANK. |
| `MONTH` | supported | |
| `DAY` | supported | |
| `HOUR` | supported | |
| `MINUTE` | supported | |
| `SECOND` | supported | |
| `WEEKDAY` | supported | Return types 1, 2, 3, 11 (BLANK is an error). |
| `WEEKNUM` | supported | Return types 1, 2, 11–17, 21 (ISO); BLANK is an error. |
| `EOMONTH` | supported | `months` rounded. |
| `EDATE` | supported | `months` rounded, as in Desktop. |
| `DATEDIFF` | supported | Counts interval boundaries; negative when the end is earlier. |
| `YEARFRAC` | supported | Bases 0 (US 30/360 with Excel's end-of-February rules), 1 (actual/actual), 2, 3, 4 (European 30/360); whole days, either order; BLANK for two BLANK dates. |
| `NETWORKDAYS` | supported | Weekend codes 1–7, 11–17 (text is converted to a number, so `"0000011"` is code 11, as in Desktop); holidays as a one-column table; negative when the end is earlier. |
| `CALENDAR` | supported | Capped at 1,000,000 days. |
| `CALENDARAUTO` | supported | Scans the date/time columns of loaded tables, skipping calculated columns and tables. |

## Time intelligence

`dates` is a date column (context transition applies, like
`CALCULATETABLE(DISTINCT(col))`) or a one-column table with the lineage of
a date column. Results are one-column tables of dates (lineage kept, so they
work as `CALCULATE` filters) drawn from all the column's dates. Filtering a
date/time column that keys a date table (the one side of a relationship, or
a table with `dataCategory: Time`) also removes the other filters on that
table, as in Power BI. Periods are whole days; fiscal years via
`year_end_date` (`"6/30"`).

| Function | Status | Notes |
|---|---|---|
| `DATESYTD` | supported | |
| `DATESQTD` | supported | |
| `DATESMTD` | supported | |
| `TOTALYTD` | supported | Optional filter and `year_end_date`. |
| `TOTALQTD` | supported | |
| `TOTALMTD` | supported | |
| `SAMEPERIODLASTYEAR` | supported | |
| `DATEADD` | partial | `DAY`/`MONTH`/`QUARTER`/`YEAR`; a month's last day extends to the end of the target month. Non-contiguous selections are shifted date by date instead of raising an error. |
| `PARALLELPERIOD` | supported | |
| `PREVIOUSDAY` | supported | |
| `PREVIOUSMONTH` | supported | |
| `PREVIOUSQUARTER` | supported | |
| `PREVIOUSYEAR` | supported | |
| `NEXTDAY` | supported | |
| `NEXTMONTH` | supported | |
| `NEXTQUARTER` | supported | |
| `NEXTYEAR` | supported | |
| `STARTOFMONTH` | supported | |
| `STARTOFQUARTER` | supported | |
| `STARTOFYEAR` | supported | |
| `ENDOFMONTH` | supported | |
| `ENDOFQUARTER` | supported | |
| `ENDOFYEAR` | supported | |
| `FIRSTDATE` | supported | |
| `LASTDATE` | supported | |
| `DATESBETWEEN` | supported | BLANK bounds are open. |
| `DATESINPERIOD` | supported | |
| `FIRSTNONBLANK` | partial | Column argument only (not a table expression). |
| `LASTNONBLANK` | partial | Column argument only. |
| `FIRSTNONBLANKVALUE` | partial | Column argument only. |
| `LASTNONBLANKVALUE` | partial | Column argument only. |
| `OPENINGBALANCEMONTH` | supported | |
| `OPENINGBALANCEQUARTER` | supported | |
| `OPENINGBALANCEYEAR` | supported | |
| `CLOSINGBALANCEMONTH` | supported | |
| `CLOSINGBALANCEQUARTER` | supported | |
| `CLOSINGBALANCEYEAR` | supported | |

The week functions take a calendar, not a date column: they are
[calendar-based time intelligence](https://learn.microsoft.com/en-us/power-bi/transform-model/desktop-time-intelligence#calendar-based-time-intelligence),
which DashCraft does not evaluate yet. A calendar reference raises a typed
`Unsupported` error; any other argument is an argument error, as in Desktop.

| Function | Status | Notes |
|---|---|---|
| `DATESWTD` | partial | Parsed and checked; a calendar argument returns `Unsupported`. |
| `TOTALWTD` | partial | As `DATESWTD`. |
| `STARTOFWEEK` | partial | As `DATESWTD`. |
| `ENDOFWEEK` | partial | As `DATESWTD`. |
| `PREVIOUSWEEK` | partial | As `DATESWTD`. |
| `NEXTWEEK` | partial | As `DATESWTD`. |
| `OPENINGBALANCEWEEK` | partial | As `DATESWTD`. |
| `CLOSINGBALANCEWEEK` | partial | As `DATESWTD`. |

## Aggregation and iterators

| Function | Status | Notes |
|---|---|---|
| `SUM` | supported | |
| `AVERAGE` | supported | |
| `MIN` | supported | One- and two-argument forms; a BLANK argument compares as 0 and is returned as BLANK, except next to an equal value (`MIN(BLANK(), 0)` is 0). |
| `MAX` | supported | As `MIN`. |
| `COUNT` | supported | |
| `COUNTA` | supported | |
| `COUNTBLANK` | supported | Does not count the relationship blank row (Desktop ground truth). |
| `COUNTROWS` | supported | No-argument form counts the home table. |
| `DISTINCTCOUNT` | supported | Counts a stored BLANK, not the relationship blank row (Desktop ground truth). |
| `DISTINCTCOUNTNOBLANK` | supported | |
| `SUMX` | supported | |
| `AVERAGEX` | supported | |
| `MINX` | supported | |
| `MAXX` | supported | |
| `COUNTX` | supported | |
| `COUNTAX` | supported | |
| `CONCATENATEX` | supported | |
| `MAXA` | supported | TRUE = 1, FALSE = 0, text skipped; 0 when there are rows but no usable value, BLANK without rows. |
| `MINA` | supported | As `MAXA`. |
| `AVERAGEA` | supported | Also counts text (numeric text as its number, other text as 0); BLANKs skipped. |

## Filter and context

| Function | Status | Notes |
|---|---|---|
| `CALCULATE` | supported | See the `eval` module docs for the filter-argument rules. |
| `CALCULATETABLE` | supported | |
| `FILTER` | supported | |
| `ALL` | supported | |
| `ALLNOBLANKROW` | supported | |
| `ALLEXCEPT` | partial | `CALCULATE` filter argument only. |
| `REMOVEFILTERS` | supported | |
| `KEEPFILTERS` | supported | As a `CALCULATE`/`CALCULATETABLE` filter or an iterator's table argument (context transition then intersects with the existing filters); anywhere else an error, as in Desktop. |
| `ALLSELECTED` | supported | Restores the *shadow* filter context on the given scope: the innermost iteration's (filters at its start plus the iterated table), else the query's/visual's (`EvalContext::with_allselected`, per row of `SUMMARIZECOLUMNS`), else the current filters. The table form keeps only the shadow's filters on its scope. |
| `VALUES` | supported | |
| `DISTINCT` | supported | |
| `FILTERS` | supported | |
| `ISFILTERED` | supported | Direct filters only (expanded-table filters on other tables do not count). |
| `ISCROSSFILTERED` | supported | |
| `HASONEFILTER` | supported | |
| `HASONEVALUE` | supported | |
| `SELECTEDVALUE` | supported | |
| `ISINSCOPE` | supported | Group-by columns of the current level (`SUMMARIZECOLUMNS`, `EvalContext::with_group_by`/`with_data_point`). |
| `ISSUBTOTAL` | supported | In a `SUMMARIZE` expression only, on one of its group-by columns (elsewhere an error): TRUE on the `ROLLUP` subtotal rows of the column, FALSE on detail rows. |
| `ISEMPTY` | supported | |
| `RELATED` | partial | Uses the model's active relationships (ignores `USERELATIONSHIP`). |
| `RELATEDTABLE` | supported | |
| `EARLIER` | supported | |
| `EARLIEST` | supported | |
| `LOOKUPVALUE` | partial | Search columns must belong to the result column's table. |
| `TREATAS` | supported | |
| `USERELATIONSHIP` | supported | `CALCULATE`/`CALCULATETABLE` modifier; the other active relationship between the two tables is deactivated. |
| `CROSSFILTER` | supported | `None`, `OneWay`, `Both`, `OneWay_LeftFiltersRight`, `OneWay_RightFiltersLeft`; a one-way direction from the many side to the one side of a many-to-one relationship is an error, as in Desktop. |
| `ALLCROSSFILTERED` | supported | `CALCULATE`/`CALCULATETABLE` modifier only (elsewhere an error, as in Desktop): clears the filters on the table's expanded table and on every table whose filters reach it through relationships. |

## Table manipulation

| Function | Status | Notes |
|---|---|---|
| `SUMMARIZE` | partial | With one `ROLLUP` (of columns or `ROLLUPGROUP`s): after the detail rows, a subtotal level per rolled-up group, the rolled-up columns BLANK; the expressions of a subtotal row see the rows of every group it merges, and its rolled-up columns filter nothing on context transition. `ROLLUP` with expressions over a table expression (no stored table) and several `ROLLUP` arguments are `Unsupported`; the row order of the subtotal levels is not Desktop's. Desktop prunes the group-by columns that no result column needs (no measure or other expression column), so its `COUNTROWS` of such a `SUMMARIZE` counts one row per grouping set although `EVALUATE` returns every row; DashCraft always counts the rows. |
| `ROLLUP` | supported | Only as a group-by argument of `SUMMARIZE` (elsewhere an error). |
| `SUMMARIZECOLUMNS` | partial | Group-by columns, `ROLLUPADDISSUBTOTAL` (subtotal flag columns follow the group-by columns), `ROLLUPGROUP`, filter tables, `NONVISUAL`, `IGNORE`. No group-level filters in `ROLLUPADDISSUBTOTAL`. |
| `ROLLUPADDISSUBTOTAL` | partial | Inside `SUMMARIZECOLUMNS` only. |
| `ROLLUPGROUP` | partial | Inside `SUMMARIZECOLUMNS`/`ROLLUPADDISSUBTOTAL` and `SUMMARIZE`'s `ROLLUP` only. |
| `IGNORE` | supported | Only as a whole `SUMMARIZECOLUMNS` expression (elsewhere an error, as in Desktop); when every expression is ignored, all combinations are kept. |
| `NONVISUAL` | supported | Only as a `SUMMARIZECOLUMNS` filter argument (elsewhere an error), and only on its group-by columns (else Desktop's error "NONVISUAL function cannot be applied on non group-by columns."; a whole-table filter never qualifies): the filter applies to the rows, but `ALLSELECTED` in the expressions ignores it. |
| `DETAILROWS` | supported | Evaluates the measure's `detailRowsDefinition` (else its table's `defaultDetailRowsDefinition`) after context transition; without one, the measure table's rows in the current filter context. |
| `GROUPBY` | supported | Group-by columns of the table or of related one-side tables. |
| `CURRENTGROUP` | supported | |
| `SELECTCOLUMNS` | supported | |
| `ADDCOLUMNS` | supported | |
| `TOPN` | supported | Ties at the boundary are kept; several order-by keys; default descending. |
| `GENERATE` | supported | |
| `GENERATEALL` | supported | |
| `NATURALINNERJOIN` | partial | Joins on same-name columns whose lineages agree (break lineage with `& ""`/`+ 0` as in DAX); no relationship-based joins. |
| `NATURALLEFTOUTERJOIN` | partial | As `NATURALINNERJOIN`. |
| `CROSSJOIN` | supported | |
| `UNION` | supported | |
| `INTERSECT` | supported | |
| `EXCEPT` | supported | |
| `ROW` | supported | |
| `DATATABLE` | supported | |
| `GENERATESERIES` | supported | Adds the increment repeatedly, as Power BI Desktop does (ground truth `dax-functions`): a double step accumulates its rounding error, so `GENERATESERIES(0, 0.3, 0.1)` stops at 0.2; whole numbers and fixed decimals are exact (M11.3) |

## Window functions

The relation is split by `PARTITIONBY`, sorted by `ORDERBY`; the current
row is matched from the row context or single-valued filters (see the
`window` module docs). An undetermined current row gives an empty table
(BLANK for `RANK`/`ROWNUMBER`). Without a relation, the `ALLSELECTED`
values of the `ORDERBY`/`PARTITIONBY` columns (one table) are used.

| Function | Status | Notes |
|---|---|---|
| `INDEX` | partial | `blanks` argument ignored (BLANK sorts first). |
| `OFFSET` | partial | As `INDEX`; without a current row, apply semantics over the whole relation. |
| `WINDOW` | partial | `ABS`/`REL` bounds; as `INDEX`. |
| `RANK` | partial | `SKIP`/`DENSE`; as `INDEX`. |
| `ROWNUMBER` | partial | As `INDEX`. |
| `ORDERBY` | supported | Argument of the window functions only. |
| `PARTITIONBY` | supported | Argument of the window functions only. |
| `MATCHBY` | supported | Argument of the window functions only. |

## Parent-child

| Function | Status | Notes |
|---|---|---|
| `PATH` | supported | Needs a row context on the table; circular chains are errors. |
| `PATHITEM` | supported | |
| `PATHITEMREVERSE` | supported | |
| `PATHLENGTH` | supported | |
| `PATHCONTAINS` | supported | |

## Calculation groups and security

| Function | Status | Notes |
|---|---|---|
| `SELECTEDMEASURE` | supported | In calculation item, selection and dynamic format string expressions: the measure the item applies to (a measure reference: context transition, lower-precedence items apply). Elsewhere an error. |
| `SELECTEDMEASURENAME` | supported | |
| `ISSELECTEDMEASURE` | supported | Arguments must be measure references. |
| `SELECTEDMEASUREFORMATSTRING` | supported | Format string of the selected measure: lower-precedence items' `formatStringDefinition`, else the measure's dynamic or static format string; BLANK when it has none. |
| `USERPRINCIPALNAME` | supported | The effective user of the engine snapshot (`pbi_engine::SecurityContext`, set by `Session::set_effective_roles`); empty text when none. |
| `USERNAME` | supported | Same value as `USERPRINCIPALNAME` (as in the Power BI service). |
| `USEROBJECTID` | supported | The configured object id; empty text when none. |
| `CUSTOMDATA` | supported | The configured custom data; BLANK when none. |
| `NAMEOF` | partial | Name of a measure, fully qualified column or table as DAX text in the model's spelling, the table always quoted (`'Sales'[Qty]`; `'` doubled, `]` as `]]`); component keyword `TABLE`, `COLUMN`, `MEASURE`, `FULL`, `SELF` or `PARENT`, with Power BI Desktop's errors for other arguments (checked against Desktop 2.159). Calendar references are not supported. |

## Not supported yet (selection)

Commonly seen functions that still return `UnsupportedFunction`:
`SUBSTITUTEWITHINDEX`, `SAMPLE`, `ADDMISSINGITEMS`/`ROLLUPISSUBTOTAL`,
`LINEST`/`LINESTX`,
`TOCSV`/`TOJSON`, `TABLEOF`, `COLUMNSTATISTICS`,
`APPROXIMATEDISTINCTCOUNT` (DirectQuery only), `EXTERNALMEASURE`
(composite models), `NATURALJOINUSAGE`, `SAMPLECARTESIANPOINTSBYCOVER`,
`TEXTCONTAINS`/`TEXTSIMILARITY`, `INFO.*` and `INFO.VIEW.*` DMV functions,
and the visual-calculation functions (`RUNNINGSUM`, `MOVINGAVERAGE`,
`PREVIOUS`, `NEXT`, `FIRST`, `LAST`, `RANGE`, `ISATLEVEL`, `COLLAPSE`,
`COLLAPSEALL`, `EXPAND`, `EXPANDALL`): they need a visual matrix, which
the evaluator does not model. They parse; the language service knows them
only as unknown functions.

## Numeric conventions

Math, trigonometry and distribution functions convert their arguments like
DAX's implicit conversion (booleans 0/1, numeric text parsed) with BLANK as
0 (FALSE for flags); the rounding-to-a-multiple functions (`MROUND`,
`CEILING`, `FLOOR`, `ISO.CEILING`) keep a BLANK number BLANK, like `ROUND`,
and functions that give 0 for 0 mostly give BLANK for BLANK (`SIN`, `INT`,
`EVEN`). A fixed decimal divided by a whole or real number, or multiplied by
a real one, stays a fixed decimal, rounded half away from zero; divided by a
fixed decimal it is a real. `tests/blank_results.rs` holds some 600 answers
of the Power BI service.
Arguments outside a function's domain are errors ("an argument has an
invalid value (…)"), and so are results that overflow or are not numbers
("the result is too large or too small"): unlike `/`, these functions never
return infinities or `NaN`.

## Known semantic gaps

- **Calculation groups** are applied to measure references (model and query
  measures, not inline aggregations) when the filter context selects one
  item; several or no existing item → `multipleOrEmptySelectionExpression`,
  no filter → `noSelectionExpression` (when defined; with
  `selectionExpressionBehavior: visual` a multiple selection without one
  is BLANK). Highest precedence outermost; an item already applied in the
  evaluation is not applied again (no re-application through
  `SELECTEDMEASURE()` or nested measures; sideways recursion through
  `CALCULATE` works). Gaps: subtotals grouped by a calculation group are
  not hidden for `nonvisual` (a visual-layer rule); dynamic format strings
  are evaluated by `EvalContext::evaluate_measure_formatted` (used by
  `pbi-session` measures), while report visuals still format with static
  format strings.
- **Many-to-many relationships** are limited relationships: filters cross
  them as key values (single direction: `to` filters `from`), no blank row,
  no expanded table (`RELATED` fails; `RELATEDTABLE` works through filter
  propagation). Relationships from a table to itself are ignored (`ENG007`),
  as Power BI Desktop refuses them; parent-child hierarchies use `PATH`.
- **Row-level security** is applied by `pbi-session` on a restricted copy of
  the data: role filter expressions are evaluated per row against the
  unrestricted data (not against other roles' security), so a filter that
  reads another secured table sees all of its rows.
- **DirectQuery / Direct Lake / composite models**: no live execution; only
  imported data is evaluated.
- **Relationship overrides** (`USERELATIONSHIP`, `CROSSFILTER`) change
  filter propagation (so `RELATEDTABLE` and every aggregation) and expanded
  tables, but not `RELATED` navigation or `SUMMARIZE`/`GROUPBY` over related
  columns.
- **Tuple filters** on columns of several tables are applied per table;
  table filters are not projected when one of their columns is overridden.
- **Context transition** filters a stored row by row number: duplicate rows of
  a table without a key count once.
- `DEFINE COLUMN`, `EXPR` (lazy) parameters of user-defined functions,
  regional `FORMAT` cultures beyond the 39 bundled in `pbi-locale` (fall
  back by language or to `en-US`).
- **`SUMMARIZECOLUMNS`** combines the values of each group table, and the expressions remove
  the empty rows. The values of a table are those under the filters that have columns of it
  (a column filter on it, or the rows of a table that is related to it); a filter argument with
  columns of several group tables also keeps only its own combinations. In subtotals that
  last rule applies only while all those columns are shown.
- **Infinity and `NaN`** are written as `Infinity` and `NaN` (Power BI: `inf`, `-nan(ind)`),
  `INT` and `ROUND` pass them on (Power BI: an error), and `NaN = NaN` is TRUE. A fixed decimal
  that is too large turns into a real number (Power BI: an error).

## Fast paths

Some evaluations skip the per-group or per-row work of the general evaluator
when the result is provably the same (`src/eval/fast.rs`; differential tests
there compare both paths on randomized models). They never change results,
only the cost:

- **`SUMMARIZECOLUMNS`** whose extension expressions are plain aggregations
  (`SUM`, `MIN`, `MAX`, `AVERAGE`, `COUNT`, `COUNTA`, `COUNTBLANK`,
  `DISTINCTCOUNT`, `DISTINCTCOUNTNOBLANK` of a column, `COUNTROWS` of a
  table, or measures whose body is one of those) over one table, grouped by
  columns of that table or of its expanded table: one row → group index over
  the visible rows and one pass per aggregation, instead of one filter
  context per value combination. Not used when a calculation item could
  apply to a measure (a group column of a calculation group, a filter on a
  calculation-group table, a `noSelectionExpression`), with `ROLLUPADDISSUBTOTAL`,
  `USERELATIONSHIP`/`CROSSFILTER` in the context, group columns outside the
  expanded table, filter paths that differ from the `RELATED` path, or
  `COUNTBLANK`/`DISTINCTCOUNT` over a table with a blank row.
- **`SUMX`, `AVERAGEX`, `MINX`, `MAXX`, `COUNTX`, `COUNTAX`** over stored
  rows (table reference, `FILTER`, `ALL`, `VALUES` …, no added columns)
  whose row expression combines columns of that table and number literals
  with `+ - * / ^` and unary `-`/`+`: compiled once and evaluated on the
  column dictionaries, without a row context per row. A bare `[Name]` that
  is a measure (context transition) keeps the general path.
- The storage engine answers selective `IN` filters (one data point of a
  visual, context transition) from a per-column inverted index, propagates
  filters on a few one-side rows through the relationship index, and
  aggregates small row sets of high-cardinality columns by sorting their
  dictionary ids, so the general path's per-group cost follows the group's
  size rather than the table's.
