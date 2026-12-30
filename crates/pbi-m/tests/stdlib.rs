//! Library function tests. `check(expr, expected)` evaluates both M expressions and compares
//! them with M equality.

use std::sync::Arc;

use chrono::{FixedOffset, TimeZone, Utc};
use pbi_m::{Engine, EvalOptions, FixedClock, MError, Value};

fn engine() -> Engine {
    Engine::new(EvalOptions {
        clock: Arc::new(FixedClock {
            now: Utc
                .with_ymd_and_hms(2024, 5, 6, 7, 8, 9)
                .single()
                .unwrap_or_else(|| panic!("date")),
            offset: FixedOffset::east_opt(2 * 3600).unwrap_or_else(|| panic!("offset")),
        }),
        ..EvalOptions::default()
    })
}

fn eval(src: &str) -> Value {
    engine()
        .evaluate(src)
        .unwrap_or_else(|e| panic!("{src}\n=> {e}"))
}

#[track_caller]
fn check(src: &str, expected: &str) {
    let (a, b) = (eval(src), eval(expected));
    assert!(a == b, "{src}\n  got      {a}\n  expected {b}");
}

#[track_caller]
fn fails(src: &str, needle: &str) {
    match engine().evaluate(src) {
        Ok(v) => panic!("expected an error for {src}, got {v}"),
        Err(e) => assert!(e.to_string().contains(needle), "{src}: {e}"),
    }
}

const PEOPLE: &str = r#"#table({"Name", "Age", "City"}, {{"Ann", 30, "Oslo"}, {"Bob", null, "Rome"}, {"cid", 25, "Oslo"}, {"Ann", 30, "Oslo"}})"#;

fn with_people(body: &str) -> String {
    format!("let T = {PEOPLE} in {body}")
}

// ---------------------------------------------------------------------------------------------
// Csv.Document
// ---------------------------------------------------------------------------------------------

#[test]
fn csv_document_options() {
    check(
        r#"Csv.Document("a,b#(lf)1,2#(lf)")"#,
        r#"#table({"Column1", "Column2"}, {{"a", "b"}, {"1", "2"}})"#,
    );
    check(
        r#"Csv.Document("a;b#(cr,lf)""x;y"";z", [Delimiter = ";"])"#,
        r#"#table({"Column1", "Column2"}, {{"a", "b"}, {"x;y", "z"}})"#,
    );
    // QuoteStyle.Csv keeps line breaks inside quotes; QuoteStyle.None ends the row.
    check(
        r#"Table.RowCount(Csv.Document("""a#(lf)b"",c#(lf)d,e", [QuoteStyle = QuoteStyle.Csv]))"#,
        "2",
    );
    check(
        r#"Table.RowCount(Csv.Document("""a#(lf)b"",c#(lf)d,e", [QuoteStyle = QuoteStyle.None]))"#,
        "3",
    );
    check(
        r#"Csv.Document("a,b,c#(lf)1", [Columns = 2])"#,
        r#"#table({"Column1", "Column2"}, {{"a", "b"}, {"1", null}})"#,
    );
    check(
        r#"Table.ColumnNames(Csv.Document("1,2", [Columns = {"x", "y"}]))"#,
        r#"{"x", "y"}"#,
    );
    check(r#"Csv.Document("a|b", null, "|"){0}[Column2]"#, r#""b""#);
    check(
        r##"Csv.Document("a#(tab)b", [Delimiter = "#(tab)"]){0}[Column2]"##,
        r#""b""#,
    );
    fails(
        r#"Csv.Document("a,b,c", [Columns = 2, ExtraValues = ExtraValues.Error])"#,
        "3 fields",
    );
    check(
        r#"Csv.Document("a,b,c", [Columns = 2, ExtraValues = ExtraValues.List]){0}[Column2]"#,
        r#"{"b", "c"}"#,
    );
}

#[test]
fn csv_document_encodings() {
    // "é" in Windows-1252 and UTF-8 (with BOM), UTF-16LE with BOM.
    check(
        r#"Csv.Document(#binary({233}), [Encoding = 1252]){0}[Column1]"#,
        r#""é""#,
    );
    check(
        r#"Csv.Document(#binary({239, 187, 191, 195, 169}), [Encoding = 65001]){0}[Column1]"#,
        r#""é""#,
    );
    check(
        r#"Csv.Document(#binary({255, 254, 104, 0, 105, 0}), [Encoding = 1200]){0}[Column1]"#,
        r#""hi""#,
    );
    check(
        r#"Csv.Document(#binary({104, 105})){0}[Column1]"#,
        r#""hi""#,
    );
    fails(
        r#"Csv.Document(#binary({1}), [Encoding = 99999])"#,
        "encoding",
    );
}

#[test]
fn malformed_csv_is_an_error() {
    let e = engine()
        .evaluate(r#"Csv.Document("a,""unterminated#(lf)b,c", [QuoteStyle = QuoteStyle.Csv])"#)
        .err()
        .unwrap_or_else(|| panic!("expected an error"));
    assert!(
        matches!(&e, MError::Evaluation { reason, .. } if reason == "DataFormat.Error"),
        "{e:?}"
    );
    assert!(e.to_string().contains("never closed"), "{e}");
    fails("Csv.Document(42)", "Binary");
}

// ---------------------------------------------------------------------------------------------
// Table.*
// ---------------------------------------------------------------------------------------------

#[test]
fn table_promote_headers() {
    check(
        r#"Table.PromoteHeaders(#table(2, {{"a", "b"}, {1, 2}}))"#,
        r#"#table({"a", "b"}, {{1, 2}})"#,
    );
    check(
        r#"Table.ColumnNames(Table.PromoteHeaders(#table(3, {{"a", 5, "a"}}), [PromoteAllScalars = true]))"#,
        r#"{"a", "5", "a_1"}"#,
    );
    check(
        r#"Table.ColumnNames(Table.PromoteHeaders(#table(2, {{"a", 5}})))"#,
        r#"{"a", "Column2"}"#,
    );
}

#[test]
fn table_select_rows() {
    check(
        &with_people(r#"Table.RowCount(Table.SelectRows(T, each [City] = "Oslo"))"#),
        "3",
    );
    check(
        &with_people(r#"Table.SelectRows(T, each [Age] = null)[Name]"#),
        r#"{"Bob"}"#,
    );
    fails(&with_people("Table.SelectRows(T, each [Age])"), "Logical");
}

#[test]
fn table_rename_columns() {
    check(
        &with_people(r#"Table.ColumnNames(Table.RenameColumns(T, {"Name", "N"}))"#),
        r#"{"N", "Age", "City"}"#,
    );
    check(
        &with_people(
            r#"Table.ColumnNames(Table.RenameColumns(T, {{"Name", "Age"}, {"Age", "Name"}}))"#,
        ),
        r#"{"Age", "Name", "City"}"#,
    );
    fails(
        &with_people(r#"Table.RenameColumns(T, {"Nope", "X"})"#),
        "'Nope'",
    );
    check(
        &with_people(
            r#"Table.ColumnNames(Table.RenameColumns(T, {"Nope", "X"}, MissingField.Ignore))"#,
        ),
        r#"{"Name", "Age", "City"}"#,
    );
    check(
        &with_people(r#"Table.RenameColumns(T, {"Nope", "X"}, MissingField.UseNull)[X]"#),
        "{null, null, null, null}",
    );
    fails(
        &with_people(r#"Table.RenameColumns(T, {"Name", "Age"})"#),
        "already exists",
    );
}

#[test]
fn table_transform_columns() {
    check(
        &with_people(r#"Table.TransformColumns(T, {"Name", Text.Upper})[Name]"#),
        r#"{"ANN", "BOB", "CID", "ANN"}"#,
    );
    check(
        &with_people(
            r#"Table.TransformColumns(T, {{"Name", Text.Lower, type text}, {"Age", each _ ?? 0}})[Age]"#,
        ),
        "{30, 0, 25, 30}",
    );
    // Per-cell errors stay in their cell.
    check(
        &with_people(r#"Table.RowCount(Table.TransformColumns(T, {"Age", each error "bad"}))"#),
        "4",
    );
    fails(
        &with_people(r#"Table.TransformColumns(T, {"Age", each error "bad"}){0}[Age]"#),
        "bad",
    );
    fails(
        &with_people(r#"Table.TransformColumns(T, {"Nope", Text.Upper})"#),
        "'Nope'",
    );
    check(
        &with_people(
            r#"Table.RowCount(Table.TransformColumns(T, {"Nope", Text.Upper}, null, MissingField.Ignore))"#,
        ),
        "4",
    );
}

#[test]
fn table_transform_column_types() {
    let src = r#"let T = #table({"n", "d", "b", "i", "c", "p", "dt"}, {
        {"1,234.5", "2024-01-31", "true", "2.5", "1.23456", "50%", "2024-01-31 13:45:00"},
        {"", "1/2/2024", "FALSE", "3.5", "2", "0.25", "1/2/2024 1:00 PM"}}),
        X = Table.TransformColumnTypes(T, {{"n", type number}, {"d", type date}, {"b", type logical},
            {"i", Int64.Type}, {"c", Currency.Type}, {"p", Percentage.Type}, {"dt", type datetime}}, "en-US")
    in X"#;
    check(&format!("({src})[n]"), "{1234.5, null}");
    check(
        &format!("({src})[d]"),
        "{#date(2024, 1, 31), #date(2024, 1, 2)}",
    );
    check(&format!("({src})[b]"), "{true, false}");
    check(&format!("({src})[i]"), "{2, 4}");
    check(&format!("({src})[c]"), "{1.2346, 2}");
    check(&format!("({src})[p]"), "{0.5, 0.25}");
    check(
        &format!("({src})[dt]"),
        "{#datetime(2024, 1, 31, 13, 45, 0), #datetime(2024, 1, 2, 13, 0, 0)}",
    );
    // Conversion failures are cell errors (DataFormat.Error) raised when the cell is read.
    let bad = r#"Table.TransformColumnTypes(#table({"a"}, {{"x"}, {"1"}}), {"a", type number})"#;
    check(&format!("Table.RowCount({bad})"), "2");
    check(&format!("{bad}{{1}}[a]"), "1");
    check(
        &format!("(try {bad}{{0}}[a])[Error][Reason]"),
        r#""DataFormat.Error""#,
    );
    check(
        &format!("Value.Type({bad}) = type table [a = number]"),
        "true",
    );
}

#[test]
fn table_add_column() {
    check(
        &with_people(r#"Table.AddColumn(T, "Key", each Text.Upper([Name]), type text)[Key]"#),
        r#"{"ANN", "BOB", "CID", "ANN"}"#,
    );
    fails(
        &with_people(r#"Table.AddColumn(T, "Name", each 1)"#),
        "already exists",
    );
    check(
        &with_people(r#"Table.AddIndexColumn(T, "Idx", 1, 1)[Idx]"#),
        "{1, 2, 3, 4}",
    );
    check(
        &with_people(r#"Table.DuplicateColumn(T, "Age", "Age2")[Age2]"#),
        "{30, null, 25, 30}",
    );
}

#[test]
fn table_distinct() {
    check(&with_people("Table.RowCount(Table.Distinct(T))"), "3");
    check(
        &with_people(r#"Table.Distinct(T, {"City"})[Name]"#),
        r#"{"Ann", "Bob"}"#,
    );
    check(
        &with_people(r#"Table.Distinct(T, "Name")[Name]"#),
        r#"{"Ann", "Bob", "cid"}"#,
    );
    // Case-sensitive by default; Comparer.OrdinalIgnoreCase folds case.
    check(
        r#"Table.RowCount(Table.Distinct(#table({"a"}, {{"x"}, {"X"}})))"#,
        "2",
    );
    check(
        r#"Table.RowCount(Table.Distinct(#table({"a"}, {{"x"}, {"X"}}), {"a", Comparer.OrdinalIgnoreCase}))"#,
        "1",
    );
}

#[test]
fn table_select_and_remove_columns() {
    check(
        &with_people(r#"Table.ColumnNames(Table.SelectColumns(T, {"City", "Name"}))"#),
        r#"{"City", "Name"}"#,
    );
    fails(
        &with_people(r#"Table.SelectColumns(T, {"Nope"})"#),
        "'Nope'",
    );
    check(
        &with_people(
            r#"Table.ColumnNames(Table.SelectColumns(T, {"Name", "Nope"}, MissingField.Ignore))"#,
        ),
        r#"{"Name"}"#,
    );
    check(
        &with_people(r#"Table.SelectColumns(T, {"Nope"}, MissingField.UseNull)[Nope]"#),
        "{null, null, null, null}",
    );
    check(
        &with_people(r#"Table.ColumnNames(Table.RemoveColumns(T, "Age"))"#),
        r#"{"Name", "City"}"#,
    );
    fails(
        &with_people(r#"Table.RemoveColumns(T, {"Nope"})"#),
        "'Nope'",
    );
    check(
        &with_people(r#"Table.ColumnNames(Table.ReorderColumns(T, {"City", "Name"}))"#),
        r#"{"City", "Age", "Name"}"#,
    );
}

#[test]
fn table_shape_functions() {
    check(&with_people("Table.RowCount(T)"), "4");
    check(
        &with_people("Table.ColumnNames(T)"),
        r#"{"Name", "Age", "City"}"#,
    );
    check(
        r#"Table.FromRows({{1, "a"}, {2, "b"}}, {"n", "s"})"#,
        r#"#table({"n", "s"}, {{1, "a"}, {2, "b"}})"#,
    );
    check(
        r#"Table.FromRecords({[a = 1, b = 2], [a = 3, b = 4]})"#,
        r#"#table({"a", "b"}, {{1, 2}, {3, 4}})"#,
    );
    // A record without a column makes its row an error, not the table (Desktop ground truth).
    check(
        r#"Table.RowCount(Table.FromRecords({[a = 1], [b = 2]}))"#,
        "2",
    );
    fails(r#"Table.FromRecords({[a = 1], [b = 2]}){1}[a]"#, "'a'");
    fails(
        r#"Table.FromRecords({[a = 1]}, {"a"}, MissingField.Ignore)"#,
        "must be either MissingField.Error or MissingField.UseNull",
    );
    check(
        r#"Table.FromRecords({[a = 1], [b = 2]}, {"a"}, MissingField.UseNull)[a]"#,
        "{1, null}",
    );
    check(
        &with_people("Table.ToRecords(Table.FirstN(T, 1))"),
        r#"{[Name = "Ann", Age = 30, City = "Oslo"]}"#,
    );
    check(
        &with_people("Table.FirstN(T, 2)[Name]"),
        r#"{"Ann", "Bob"}"#,
    );
    check(
        &with_people("Table.FirstN(T, each [City] <> \"Rome\")[Name]"),
        r#"{"Ann"}"#,
    );
    check(&with_people("Table.Skip(T, 3)[Name]"), r#"{"Ann"}"#);
    check(
        &with_people("Table.Skip(T)[Name]"),
        r#"{"Bob", "cid", "Ann"}"#,
    );
    check(&with_people("Table.LastN(T, 1)[Name]"), r#"{"Ann"}"#);
    check(
        &with_people("Table.Range(T, 1, 2)[Name]"),
        r#"{"Bob", "cid"}"#,
    );
    check(&with_people("Table.First(T)[Name]"), r#""Ann""#);
    check(
        &with_people("Table.Column(T, \"City\")"),
        r#"{"Oslo", "Rome", "Oslo", "Oslo"}"#,
    );
    check(&with_people("Table.IsEmpty(Table.Skip(T, 10))"), "true");
    check(
        &with_people(r#"Table.HasColumns(T, {"Name", "Age"})"#),
        "true",
    );
    check(
        r#"Table.FromList({"a,b", "c,d"}, Splitter.SplitTextByDelimiter(","), {"x", "y"})"#,
        r#"#table({"x", "y"}, {{"a", "b"}, {"c", "d"}})"#,
    );
    check(
        r#"Table.TransformColumnNames(#table({"a b"}, {}), each Text.Replace(_, " ", "_"))"#,
        r#"#table({"a_b"}, {})"#,
    );
}

#[test]
fn table_sort() {
    check(
        &with_people(r#"Table.Sort(T, "Name")[Name]"#),
        r#"{"Ann", "Ann", "Bob", "cid"}"#,
    );
    check(
        &with_people(r#"Table.Sort(T, {"Age", Order.Descending})[Age]"#),
        "{30, 30, 25, null}",
    );
    check(
        &with_people(
            r#"Table.Sort(T, {{"City", Order.Ascending}, {"Name", Order.Descending}})[Name]"#,
        ),
        r#"{"cid", "Ann", "Ann", "Bob"}"#,
    );
    check(
        &with_people("Table.Sort(T, each [Age] ?? 99)[Name]"),
        r#"{"cid", "Ann", "Ann", "Bob"}"#,
    );
}

#[test]
fn table_replace_value() {
    check(
        &with_people(
            r#"Table.ReplaceValue(T, "Oslo", "OSL", Replacer.ReplaceValue, {"City"})[City]"#,
        ),
        r#"{"OSL", "Rome", "OSL", "OSL"}"#,
    );
    check(
        &with_people(r#"Table.ReplaceValue(T, "o", "0", Replacer.ReplaceText, {"City"})[City]"#),
        r#"{"Osl0", "R0me", "Osl0", "Osl0"}"#,
    );
    check(
        &with_people(r#"Table.ReplaceValue(T, null, 0, Replacer.ReplaceValue, {"Age"})[Age]"#),
        "{30, 0, 25, 30}",
    );
    check(
        &with_people(
            r#"Table.ReplaceValue(T, each [Name], each [City], Replacer.ReplaceValue, {"Name"})[Name]"#,
        ),
        r#"{"Oslo", "Rome", "Oslo", "Oslo"}"#,
    );
}

#[test]
fn table_combine() {
    check(
        r#"Table.Combine({#table({"a"}, {{1}}), #table({"a", "b"}, {{2, 3}})})"#,
        r#"#table({"a", "b"}, {{1, null}, {2, 3}})"#,
    );
    check(
        r#"#table({"a"}, {{1}}) & #table({"a"}, {{2}})"#,
        r#"#table({"a"}, {{1}, {2}})"#,
    );
}

#[test]
fn table_errors_and_fill() {
    let src =
        r#"Table.TransformColumns(#table({"a"}, {{"1"}, {"x"}, {null}}), {"a", Number.FromText})"#;
    check(
        &format!("Table.RowCount(Table.RemoveRowsWithErrors({src}))"),
        "2",
    );
    check(
        &format!("Table.RowCount(Table.SelectRowsWithErrors({src}))"),
        "1",
    );
    check(
        &format!("Table.ReplaceErrorValues({src}, {{\"a\", -1}})[a]"),
        "{1, -1, null}",
    );
    check(
        r#"Table.FillDown(#table({"a"}, {{1}, {null}, {2}, {null}}), {"a"})[a]"#,
        "{1, 1, 2, 2}",
    );
    check(
        r#"Table.FillUp(#table({"a"}, {{null}, {1}}), {"a"})[a]"#,
        "{1, 1}",
    );
}

const JOIN_L: &str = r#"#table({"k", "v"}, {{1, "a"}, {2, "b"}, {3, "c"}})"#;
const JOIN_R: &str = r#"#table({"k2", "w"}, {{1, "x"}, {1, "y"}, {4, "z"}})"#;

#[test]
fn table_joins() {
    let join = |kind: &str| format!(r#"Table.Join({JOIN_L}, "k", {JOIN_R}, "k2", {kind})"#);
    for (kind, rows) in [
        ("JoinKind.Inner", 2),
        ("JoinKind.LeftOuter", 4),
        ("JoinKind.RightOuter", 3),
        ("JoinKind.FullOuter", 5),
    ] {
        check(
            &format!("Table.RowCount({})", join(kind)),
            &rows.to_string(),
        );
    }
    check(
        &format!("List.Sort({}[k])", join("JoinKind.LeftAnti")),
        "{2, 3}",
    );
    check(&format!("{}[k2]", join("JoinKind.RightAnti")), "{4}");
    check(
        &format!(
            r#"Table.AddColumn(Table.NestedJoin({JOIN_L}, "k", {JOIN_R}, "k2", "n"), "c", each Table.RowCount([n]))[c]"#
        ),
        "{2, 0, 0}",
    );
    fails(
        &format!(r#"Table.Join({JOIN_L}, "k", {JOIN_L}, "k")"#),
        "duplicate column names",
    );
    fails(
        &format!(r#"Table.Join({JOIN_L}, "k", () => {JOIN_R}, "k2")"#),
        "We cannot convert a value of type Function to type Table.",
    );
    fails(
        &format!(
            r#"Table.RowCount(Table.Join({JOIN_L}, "k", {JOIN_R}, "k2", JoinKind.Inner, null, {{Comparer.OrdinalIgnoreCase}}))"#
        ),
        "key equality comparers is not supported",
    );
}

#[test]
fn table_group_pivot_unpivot() {
    let t = r#"#table({"g", "v"}, {{"a", 1}, {"a", 2}, {"B", 3}, {"a", 4}, {"b", 5}})"#;
    check(
        &format!(r#"Table.Group({t}, "g", {{"s", each List.Sum([v])}}, GroupKind.Local)[s]"#),
        "{3, 3, 4, 5}",
    );
    check(
        &format!(
            r#"Table.Group({t}, "g", {{"s", each List.Sum([v])}}, GroupKind.Global, Comparer.OrdinalIgnoreCase)[s]"#
        ),
        "{7, 8}",
    );
    let long = r#"#table(type table [r = text, a = text, n = Int64.Type], {{"x", "p", 1}, {"x", "q", 2}, {"y", "p", 3}})"#;
    check(
        &format!(r#"Table.Pivot({long}, {{"p", "q"}}, "a", "n")"#),
        r#"#table({"r", "p", "q"}, {{"x", 1, 2}, {"y", 3, null}})"#,
    );
    // Pivoted columns keep the value column's type, made nullable, even when aggregated.
    check(
        &format!(
            r#"Table.Schema(Table.Pivot({long}, {{"p", "q"}}, "a", "n", List.Sum))[TypeName]"#
        ),
        r#"{"Text.Type", "Int64.Type", "Int64.Type"}"#,
    );
    fails(
        &format!(
            r#"Table.Pivot(Table.Combine({{{long}, {long}}}), {{"p", "q"}}, "a", "n"){{0}}[p]"#
        ),
        "There were too many elements in the enumeration",
    );
    // Attribute and Value go after the columns that stay.
    check(
        r#"Table.Unpivot(#table({"a", "id", "b"}, {{1, "x", 2}}), {"a", "b"}, "Attribute", "Value")"#,
        r#"#table({"id", "Attribute", "Value"}, {{"x", "a", 1}, {"x", "b", 2}})"#,
    );
    check(
        r#"Table.UnpivotOtherColumns(#table({"a", "id", "b"}, {{1, "x", null}}), {"id"}, "k", "v")"#,
        r#"#table({"id", "k", "v"}, {{"x", "a", 1}})"#,
    );
}

#[test]
fn table_expand_split_combine() {
    let nested = r#"#table({"id", "t"}, {{1, #table({"x"}, {{10}, {11}})}, {2, #table({"x"}, {})}, {3, null}})"#;
    check(
        &format!(r#"Table.ExpandTableColumn({nested}, "t", {{"x", "q"}})"#),
        r#"#table({"id", "x", "q"}, {{1, 10, null}, {1, 11, null}, {2, null, null}, {3, null, null}})"#,
    );
    fails(
        &format!(r#"Table.ExpandTableColumn({nested}, "t", {{"x"}}, {{"id"}})"#),
        "The field 'id' already exists in the record.",
    );
    check(
        r#"Table.ExpandRecordColumn(#table({"r"}, {{[a = 1, b = 2]}, {null}}), "r", {"b"})"#,
        r#"#table({"b"}, {{2}, {null}})"#,
    );
    check(
        r#"Table.ExpandListColumn(#table({"i", "l"}, {{1, {"a", "b"}}, {2, {}}}), "l")"#,
        r#"#table({"i", "l"}, {{1, "a"}, {1, "b"}, {2, null}})"#,
    );
    let split = |extra: &str| {
        format!(
            r#"Table.ToRows(Table.SplitColumn(#table({{"s"}}, {{{{"a,b,c"}}, {{"d"}}, {{null}}}}), "s", Splitter.SplitTextByDelimiter(","), 2, null, {extra}))"#
        )
    };
    check(
        &split("ExtraValues.List"),
        r#"{{"a", {"b", "c"}}, {"d", {}}, {null, {}}}"#,
    );
    check(
        &split("ExtraValues.Ignore"),
        r#"{{"a", "b"}, {"d", null}, {null, null}}"#,
    );
    fails(
        &format!("{}{{0}}{{0}}", split("ExtraValues.Error")),
        "There were more columns in the result than expected.",
    );
    // Both combines put the new column where the last listed column was.
    let abcd = r#"#table({"a", "b", "c", "d"}, {{"1", "2", "3", "4"}})"#;
    check(
        &format!(
            r#"Table.ColumnNames(Table.CombineColumns({abcd}, {{"a", "c"}}, Combiner.CombineTextByDelimiter("+"), "ac"))"#
        ),
        r#"{"b", "ac", "d"}"#,
    );
    check(
        &format!(
            r#"Table.ColumnNames(Table.CombineColumnsToRecord({abcd}, "r", {{"b", "d", "a"}}))"#
        ),
        r#"{"r", "c"}"#,
    );
    check(
        r#"Table.Transpose(#table({"a", "b"}, {{1, 2}, {3, 4}}), {"x", "y"})"#,
        r#"#table({"x", "y"}, {{1, 3}, {2, 4}})"#,
    );
}

#[test]
fn table_ordering_and_partition() {
    let t = r#"#table({"n", "s"}, {{2, "a"}, {5, "b"}, {5, "c"}, {1, "d"}})"#;
    // Ties go to the last tied row, as in Desktop.
    check(&format!(r#"Table.Max({t}, "n")[s]"#), r#""c""#);
    check(&format!(r#"Table.Min({t}, "n")[s]"#), r#""d""#);
    check(r#"Table.Max(#table({"n"}, {}), "n", 0)"#, "0");
    // The result is sorted by rank, like Desktop.
    check(
        &format!(r#"Table.AddRankColumn({t}, "r", {{"n", Order.Descending}})[r]"#),
        "{1, 1, 3, 4}",
    );
    check(
        &format!(
            r#"Table.AddRankColumn({t}, "r", {{"n", Order.Descending}}, [RankKind = RankKind.Dense])[s]"#
        ),
        r#"{"b", "c", "a", "d"}"#,
    );
    // Number.Mod semantics: negative and fractional hashes match no partition and are dropped.
    check(
        r#"List.Transform(Table.Partition(#table({"v"}, {{1}, {2}, {3}, {4}, {5}, {-1}, {2.5}}), "v", 2, each _), each _[v])"#,
        "{{2, 4}, {1, 3, 5}}",
    );
    check(
        r#"Table.Partition(#table({"v"}, {{1}}), "v", 0, each _)"#,
        "{}",
    );
    fails(
        r#"Table.Split(#table({"v"}, {{1}}), 0)"#,
        "The 'pageSize' argument is out of range.",
    );
    fails(
        r#"Table.Repeat(#table({"v"}, {{1}}), -1)"#,
        "The 'count' argument is out of range.",
    );
    fails(
        r#"Table.AlternateRows(#table({"v"}, {{1}}), -1, 1, 1)"#,
        "The 'offset' argument is out of range.",
    );
    // An inconsistent comparer must not panic the sort.
    check(
        r#"Table.RowCount(Table.Sort(#table({"v"}, {{3}, {1}, {2}, {5}, {4}}), (x, y) => 1))"#,
        "5",
    );
}

#[test]
fn table_row_lookups() {
    let t = r#"#table({"a", "b"}, {{1, "x"}, {2, "Y"}, {1, "z"}})"#;
    // Contains compares only the record's fields; PositionOf needs the whole row.
    check(&format!("Table.Contains({t}, [a = 1])"), "true");
    check(&format!("Table.PositionOf({t}, [a = 1])"), "-1");
    check(
        &format!(r#"Table.PositionOf({t}, [a = 1], Occurrence.All, "a")"#),
        "{0, 2}",
    );
    check(
        &format!(r#"Table.PositionOf({t}, [b = "y"], 0, {{"b", Comparer.OrdinalIgnoreCase}})"#),
        "1",
    );
    fails(
        &format!(r#"Table.Contains({t}, [zz = 1], "zz")"#),
        "The field 'zz' of the record wasn't found.",
    );
    check(
        &format!(r#"Table.ToRows(Table.RemoveMatchingRows({t}, {{[a = 1]}}, "a"))"#),
        r#"{{2, "Y"}}"#,
    );
    // A replacement or inserted record without a column makes that row an error.
    fails(
        &format!(r#"Table.ReplaceMatchingRows({t}, {{{{[a = 2], [a = 6]}}}}, "a"){{1}}[a]"#),
        "The field 'b' of the record wasn't found.",
    );
    check(
        &format!(r#"Table.ReplaceMatchingRows({t}, {{{{[a = 2], [a = 6]}}}}, "a"){{0}}[b]"#),
        r#""x""#,
    );
    fails(
        &format!(r#"Table.InsertRows({t}, 0, {{[a = 10]}}){{0}}[a]"#),
        "The field 'b' of the record wasn't found.",
    );
    fails(
        &format!(r#"Table.InsertRows({t}, 4, {{[a = 10, b = "n"]}})"#),
        "There weren't enough elements in the enumeration",
    );
    // FindText looks into text, lists and records, not numbers.
    let f = r#"#table({"c"}, {{"hello"}, {{"x", {"needle"}}}, {[k = "a needle"]}, {12}})"#;
    check(
        &format!(r#"Table.RowCount(Table.FindText({f}, "needle"))"#),
        "2",
    );
    check(&format!(r#"Table.RowCount(Table.FindText({f}, "1"))"#), "0");
}

#[test]
fn table_metadata_and_conversion() {
    check(
        r#"Table.FromValue([a = 1], [DefaultColumnName = "c"])"#,
        r#"#table({"Name", "Value"}, {{"a", 1}})"#,
    );
    check(
        r#"Table.FromValue({1, 2}, [DefaultColumnName = "c"])"#,
        r#"#table({"c"}, {{1}, {2}})"#,
    );
    check(
        r#"Table.Schema(#table(type table [a = Int64.Type, b = nullable text], {}))[TypeName]"#,
        r#"{"Int64.Type", "Text.Type"}"#,
    );
    check(
        r#"Table.ColumnsOfType(#table(type table [a = number, b = text, c = nullable number], {}), {type number})"#,
        r#"{"a"}"#,
    );
    check(
        r#"Table.ColumnsOfType(#table(type table [a = number, b = text, c = nullable number], {}), {type nullable number})"#,
        r#"{"a", "c"}"#,
    );
    fails(
        r#"Table.TransformColumnTypes(#table({"a"}, {{1}}), {"a", type table})"#,
        "The type specified wasn't recognized.",
    );
    fails(
        r#"Table.TransformColumnTypes(#table({"a"}, {{1}}), {"zz", type list})"#,
        "The type specified wasn't recognized.",
    );
    fails(
        r#"Table.RowCount([a = 1])"#,
        "We cannot convert a value of type Record to type Table.",
    );
    fails(
        r#"Table.RowCount(type table)"#,
        "We cannot convert Type to Table type.",
    );
}

// ---------------------------------------------------------------------------------------------
// Text.*
// ---------------------------------------------------------------------------------------------

#[test]
fn text_trim_case_length() {
    check(r#"Text.Trim("  a b#(tab) ")"#, r#""a b""#);
    check(r#"Text.Trim(null)"#, "null");
    check(r#"Text.Trim("xxaxx", "x")"#, r#""a""#);
    check(r#"Text.TrimStart("  a ")"#, r#""a ""#);
    check(r#"Text.TrimEnd("  a ")"#, r#""  a""#);
    check(r#"Text.Upper("abé")"#, r#""ABÉ""#);
    check(r#"Text.Lower("ABC")"#, r#""abc""#);
    check(
        r#"Text.Proper("the QUICK brown-fox")"#,
        r#""The Quick Brown-Fox""#,
    );
    check(r#"Text.Length("héllo")"#, "5");
    check(r#"Text.Length(null)"#, "null");
}

#[test]
fn text_substrings() {
    check(r#"Text.Start("abcdef", 2)"#, r#""ab""#);
    check(r#"Text.Start("ab", 5)"#, r#""ab""#);
    check(r#"Text.End("abcdef", 2)"#, r#""ef""#);
    check(r#"Text.Range("abcdef", 2)"#, r#""cdef""#);
    check(r#"Text.Range("abcdef", 2, 3)"#, r#""cde""#);
    check(r#"Text.Range("abc", 3)"#, r#""""#);
    fails(r#"Text.Range("abc", 4)"#, "offset");
    fails(r#"Text.Range("abc", 1, 5)"#, "count");
    check(r#"Text.Middle("abcdef", 2, 10)"#, r#""cdef""#);
    check(r#"Text.Middle("abc", 10)"#, r#""""#);
    check(r#"Text.At("abc", 1)"#, r#""b""#);
}

#[test]
fn text_delimiters() {
    check(r#"Text.AfterDelimiter("a-b-c", "-")"#, r#""b-c""#);
    check(r#"Text.AfterDelimiter("a-b-c", "-", 1)"#, r#""c""#);
    check(
        r#"Text.AfterDelimiter("a-b-c", "-", {0, RelativePosition.FromEnd})"#,
        r#""c""#,
    );
    check(r#"Text.AfterDelimiter("abc", "-")"#, r#""""#);
    check(r#"Text.BeforeDelimiter("a-b-c", "-")"#, r#""a""#);
    check(
        r#"Text.BeforeDelimiter("a-b-c", "-", {0, RelativePosition.FromEnd})"#,
        r#""a-b""#,
    );
    check(r#"Text.BeforeDelimiter("abc", "-")"#, r#""abc""#);
    check(r#"Text.BetweenDelimiters("a[b]c", "[", "]")"#, r#""b""#);
    check(r#"Text.BetweenDelimiters("abc", "[", "]")"#, r#""""#);
    check(r#"Text.Split("a, b,c", ",")"#, r#"{"a", " b", "c"}"#);
    check(r#"Text.Split("a}, {b", "}, {")"#, r#"{"a", "b"}"#);
    check(r#"Text.SplitAny("a;b,c", ",;")"#, r#"{"a", "b", "c"}"#);
}

#[test]
fn text_search_and_replace() {
    check(r#"Text.Contains("Hello", "ell")"#, "true");
    check(r#"Text.Contains("Hello", "ELL")"#, "false");
    check(
        r#"Text.Contains("Hello", "ELL", Comparer.OrdinalIgnoreCase)"#,
        "true",
    );
    check(r#"Text.StartsWith("Hello", "He")"#, "true");
    check(r#"Text.EndsWith("Hello", "lo")"#, "true");
    check(r#"Text.PositionOf("abcabc", "c")"#, "2");
    check(r#"Text.PositionOf("abcabc", "c", Occurrence.Last)"#, "5");
    check(r#"Text.PositionOf("abc", "z")"#, "-1");
    check(r#"Text.Replace("a-b-c", "-", "+")"#, r#""a+b+c""#);
    check(r#"Text.Remove("a1b2", {"1", "2"})"#, r#""ab""#);
    check(r#"Text.Select("a1b2", "12")"#, r#""12""#);
}

#[test]
fn text_combine_from_pad() {
    check(r#"Text.Combine({"a", null, "b"}, ", ")"#, r#""a, b""#);
    check(r#"Text.Combine({"a", "b"})"#, r#""ab""#);
    fails(r#"Text.Combine({"a", 1})"#, "Text");
    check("Text.From(1.5)", r#""1.5""#);
    check("Text.From(0.1 + 0.2)", r#""0.30000000000000004""#);
    check("Text.From(1e20)", r#""100000000000000000000""#);
    check("Text.From(1e29)", r#""1E+29""#);
    check("Text.From(1.5e-5)", r#""1.5E-05""#);
    check("Text.From(true)", r#""true""#);
    check("Text.From(null)", "null");
    check("Text.From(#date(2024, 1, 31))", r#""1/31/2024""#);
    check(
        "Text.From(#datetime(2024, 1, 31, 13, 5, 0))",
        r#""1/31/2024 1:05:00 PM""#,
    );
    check("Text.From(#duration(1, 2, 3, 4))", r#""1.02:03:04""#);
    check(r#"Text.PadStart("7", 3, "0")"#, r#""007""#);
    check(r#"Text.PadEnd("a", 3)"#, r#""a  ""#);
    check(r#"Text.Repeat("ab", 3)"#, r#""ababab""#);
    check(r#"Text.Insert("ac", 1, "b")"#, r#""abc""#);
    check(r#"Text.Reverse("abc")"#, r#""cba""#);
    check(
        r##"Text.Format("#{0} and #{1}", {"x", 2})"##,
        r#""x and 2""#,
    );
    check(r##"Text.Format("#[a]!", [a = "hi"])"##, r#""hi!""#);
    check(r#"Text.Clean("a#(lf)b")"#, r#""ab""#);
    check(
        r#"Text.FromBinary(Text.ToBinary("é", 1252), 1252)"#,
        r#""é""#,
    );
    check("Character.ToNumber(\"A\")", "65");
    check("Character.FromNumber(97)", r#""a""#);
    check(
        r#"Lines.FromText("a#(cr,lf)b#(lf)c")"#,
        r#"{"a", "b", "c"}"#,
    );
}

// ---------------------------------------------------------------------------------------------
// List.*
// ---------------------------------------------------------------------------------------------

#[test]
fn list_functions() {
    check("List.Select({1, 2, 3, 4}, each _ > 2)", "{3, 4}");
    check("List.Transform({1, 2}, each _ * 10)", "{10, 20}");
    check("List.IsEmpty({})", "true");
    check("List.RemoveNulls({1, null, 2})", "{1, 2}");
    check("List.Count({1, null})", "2");
    check("List.NonNullCount({1, null})", "1");
    check(r#"List.Contains({"a", "b"}, "b")"#, "true");
    check(
        r#"List.Contains({"a"}, "A", Comparer.OrdinalIgnoreCase)"#,
        "true",
    );
    check("List.First({})", "null");
    check("List.First({}, 0)", "0");
    check("List.First({5, 6})", "5");
    check("List.Last({5, 6})", "6");
    check(
        r#"List.Distinct({"a", "b", "a", "A"})"#,
        r#"{"a", "b", "A"}"#,
    );
    check("List.Sum({1, null, 2.5})", "3.5");
    check("List.Sum({})", "null");
    check("List.Max({3, null, 7, 1})", "7");
    check("List.Min({3, null, 7, 1})", "1");
    check("List.Max({}, 0)", "0");
    check("List.Average({1, 2, 3, null})", "2");
    check("List.Combine({{1}, {2, 3}})", "{1, 2, 3}");
    check("List.Accumulate({1, 2, 3}, 0, (s, x) => s + x)", "6");
    check("List.Numbers(1, 3, 2)", "{1, 3, 5}");
    check(
        "List.Dates(#date(2024, 2, 28), 3, #duration(1, 0, 0, 0))",
        "{#date(2024, 2, 28), #date(2024, 2, 29), #date(2024, 3, 1)}",
    );
    check(
        "List.DateTimes(#datetime(2024, 1, 1, 23, 0, 0), 2, #duration(0, 2, 0, 0))",
        "{#datetime(2024, 1, 1, 23, 0, 0), #datetime(2024, 1, 2, 1, 0, 0)}",
    );
    check(
        "List.Dates(#date(2024, 1, 1), 0, #duration(1, 0, 0, 0))",
        "{}",
    );
    check(
        "List.Durations(#duration(0, 0, 0, 0), 2, #duration(0, 1, 0, 0))",
        "{#duration(0, 0, 0, 0), #duration(0, 1, 0, 0)}",
    );
    check("List.Reverse({1, 2})", "{2, 1}");
    check("List.Sort({3, 1, 2})", "{1, 2, 3}");
    check("List.Sort({3, 1, 2}, Order.Descending)", "{3, 2, 1}");
    check(
        "List.Sort({\"bb\", \"a\"}, each Text.Length(_))",
        r#"{"a", "bb"}"#,
    );
    check("List.FirstN({1, 2, 3}, 2)", "{1, 2}");
    check("List.Skip({1, 2, 3}, 2)", "{3}");
    check("List.LastN({1, 2, 3}, 2)", "{2, 3}");
    check("List.Range({1, 2, 3, 4}, 1, 2)", "{2, 3}");
    check("List.PositionOf({1, 2, 3}, 2)", "1");
    check("List.AnyTrue({false, true})", "true");
    check("List.AllTrue({false, true})", "false");
    check("List.MatchesAll({2, 4}, each Number.IsEven(_))", "true");
    check("List.Zip({{1, 2}, {3}})", "{{1, 3}, {2, null}}");
    check("List.Repeat({1}, 3)", "{1, 1, 1}");
    check(
        "List.Generate(() => 0, each _ < 3, each _ + 1)",
        "{0, 1, 2}",
    );
    check("List.Difference({1, 2, 2, 3}, {2})", "{1, 2, 3}");
    check("List.Union({{1, 2}, {2, 3}})", "{1, 2, 3}");
    check("List.Intersect({{1, 2}, {2, 3}})", "{2}");
    check("List.Single({7})", "7");
    fails("List.Single({1, 2})", "too many");
}

// ---------------------------------------------------------------------------------------------
// Record.*
// ---------------------------------------------------------------------------------------------

#[test]
fn record_functions() {
    check(r#"Record.Field([a = 1], "a")"#, "1");
    fails(r#"Record.Field([a = 1], "b")"#, "'b'");
    check(r#"Record.FieldOrDefault([a = 1], "b", 0)"#, "0");
    check(r#"Record.FieldOrDefault([a = 1], "a")"#, "1");
    check("Record.FieldNames([a = 1, b = 2])", r#"{"a", "b"}"#);
    check("Record.FieldValues([a = 1, b = 2])", "{1, 2}");
    check(r#"Record.HasFields([a = 1, b = 2], {"a", "b"})"#, "true");
    check(r#"Record.HasFields([a = 1], "z")"#, "false");
    check(r#"Record.AddField([a = 1], "b", 2)"#, "[a = 1, b = 2]");
    check(r#"Record.RemoveFields([a = 1, b = 2], "a")"#, "[b = 2]");
    check(r#"Record.SelectFields([a = 1, b = 2], {"b"})"#, "[b = 2]");
    check(r#"Record.RenameFields([a = 1], {"a", "x"})"#, "[x = 1]");
    check("Record.Combine({[a = 1], [b = 2]})", "[a = 1, b = 2]");
    check(
        "Record.ToTable([a = 1])",
        r#"#table({"Name", "Value"}, {{"a", 1}})"#,
    );
    check(r#"Record.FromList({1, 2}, {"a", "b"})"#, "[a = 1, b = 2]");
}

// ---------------------------------------------------------------------------------------------
// Number.*, Logical.*, Int64.From
// ---------------------------------------------------------------------------------------------

#[test]
fn number_functions() {
    check(r#"Number.From("12.5")"#, "12.5");
    check("Number.From(true)", "1");
    check(r#"Number.From("")"#, "null");
    check("Number.From(#date(1900, 1, 1))", "2");
    check(r#"Number.FromText("1,000")"#, "1000");
    let e = engine().evaluate(r#"Number.FromText("abc")"#).err();
    assert!(
        matches!(&e, Some(MError::Evaluation { reason, .. }) if reason == "DataFormat.Error"),
        "{e:?}"
    );
    check("Number.Round(2.5)", "2");
    check("Number.Round(3.5)", "4");
    check("Number.Round(1.2345, 2)", "1.23");
    check("Number.Round(2.5, 0, RoundingMode.AwayFromZero)", "3");
    check("Number.RoundUp(1.1)", "2");
    check("Number.RoundDown(-1.1)", "-2");
    // Rounded in System.Decimal like Desktop: 2.345 and 0.29 are not shifted by binary error.
    check("Number.Round(2.345, 2)", "2.34");
    check("Number.RoundDown(0.29, 2)", "0.29");
    // RoundingMode only breaks ties; the RoundX functions are directed.
    check("Number.Round(2.4, 0, RoundingMode.Up)", "2");
    check("Number.Round(-2.5, 0, RoundingMode.Up)", "-2");
    check("Number.RoundAwayFromZero(-1.2)", "-2");
    check("Number.RoundTowardZero(-1.79, 1)", "-1.7");
    check(r#"Number.ToText(0.000123, "E2")"#, r#""1.23E-004""#);
    check("Number.ToText(1/3)", r#""0.33333333333333331""#);
    check(r#"Number.ToText(1234.5, "N1")"#, r#""1,234.5""#);
    check("Number.ToText(42)", r#""42""#);
    check("Number.Abs(-3)", "3");
    check("Number.Mod(7, 3)", "1");
    check("Number.IntegerDivide(7, 2)", "3");
    check("Number.Power(2, 10)", "1024");
    check("Int64.From(\"2.5\")", "2");
    check("Int64.From(2.5, null, RoundingMode.AwayFromZero)", "3");
    check("Currency.From(1.234567)", "1.2346");
    check(r#"Logical.From("TRUE")"#, "true");
    check("Logical.From(0)", "false");
    check(r#"Logical.FromText("false")"#, "false");
    fails(r#"Logical.FromText("yes")"#, "Logical");
    check("Logical.ToText(true)", r#""true""#);
}

// ---------------------------------------------------------------------------------------------
// Date/time
// ---------------------------------------------------------------------------------------------

#[test]
fn datetime_functions() {
    check(
        "DateTimeZone.UtcNow()",
        "#datetimezone(2024, 5, 6, 7, 8, 9, 0, 0)",
    );
    check(
        "DateTimeZone.RemoveZone(DateTimeZone.UtcNow())",
        "#datetime(2024, 5, 6, 7, 8, 9)",
    );
    check("DateTime.LocalNow()", "#datetime(2024, 5, 6, 9, 8, 9)");
    check(
        "DateTimeZone.SwitchZone(#datetimezone(2024, 1, 1, 12, 0, 0, 0, 0), 3)",
        "#datetimezone(2024, 1, 1, 15, 0, 0, 3, 0)",
    );
    // The offset is hours * 60 + minutes, signs taken separately.
    check(
        "DateTimeZone.ZoneMinutes(#datetimezone(2024, 1, 1, 12, 0, 0, -3, -30))",
        "-30",
    );
    check(
        "let z = #datetimezone(2024, 1, 1, 12, 0, 0, 3, -30) in {DateTimeZone.ZoneHours(z), DateTimeZone.ZoneMinutes(z)}",
        "{2, 30}",
    );
    check(r#"Date.From("2024-01-31")"#, "#date(2024, 1, 31)");
    check(
        "Date.From(#datetime(2024, 1, 31, 10, 0, 0))",
        "#date(2024, 1, 31)",
    );
    check("Date.From(45000)", "#date(2023, 3, 15)");
    check(
        r#"DateTime.From("2024-01-31T10:20:30")"#,
        "#datetime(2024, 1, 31, 10, 20, 30)",
    );
    check(
        "DateTime.From(#date(2024, 1, 31))",
        "#datetime(2024, 1, 31, 0, 0, 0)",
    );
    check(
        "DateTime.From(#datetimezone(2024, 1, 31, 10, 0, 0, 0, 0))",
        "#datetime(2024, 1, 31, 12, 0, 0)",
    );
    check(
        r#"DateTimeZone.From("2024-01-31T10:00:00Z")"#,
        "#datetimezone(2024, 1, 31, 10, 0, 0, 0, 0)",
    );
    check(r#"Time.From("13:45")"#, "#time(13, 45, 0)");
    check(r#"Duration.From("1.00:00:00")"#, "#duration(1, 0, 0, 0)");
    check(
        "Date.AddMonths(#date(2024, 1, 31), 1)",
        "#date(2024, 2, 29)",
    );
    check(
        "Date.AddDays(#date(2024, 1, 31), -31)",
        "#date(2023, 12, 31)",
    );
    check("Date.EndOfMonth(#date(2024, 2, 10))", "#date(2024, 2, 29)");
    check("Date.DayOfWeek(#date(2024, 5, 6))", "1");
    check(
        r#"Date.ToText(#date(2024, 5, 6), "yyyy-MM-dd")"#,
        r#""2024-05-06""#,
    );
    check(
        r#"DateTime.ToText(#datetime(2024, 5, 6, 7, 8, 9), [Format = "dd/MM HH:mm"])"#,
        r#""06/05 07:08""#,
    );
    // .NET standard formats `t` and `g` use en-US's 12-hour short time.
    check(r#"Time.ToText(#time(14, 7, 0), "t")"#, r#""2:07 PM""#);
    check(
        r#"DateTime.ToText(#datetime(2024, 5, 6, 14, 7, 0), "g")"#,
        r#""5/6/2024 2:07 PM""#,
    );
}

// ---------------------------------------------------------------------------------------------
// Value.*, types, constants
// ---------------------------------------------------------------------------------------------

#[test]
fn value_and_type_functions() {
    check("Value.Is(1, type number)", "true");
    check("Value.Is(null, type nullable text)", "true");
    check("Value.Is(\"a\", Int64.Type)", "false");
    check("Value.Type(1) = type number", "true");
    check("Value.Type({}) = type {any}", "true");
    check("Value.Equals({1}, {1})", "true");
    check("Value.Compare(1, 2)", "-1");
    check(
        r#"Table.ColumnNames(Value.ReplaceType(#table({"a"}, {}), type table [b = text]))"#,
        r#"{"b"}"#,
    );
    check("Type.Is(type number, type nullable number)", "true");
    check("Type.Is(type text, type number)", "false");
    check("Type.NonNullable(type nullable text) = type text", "true");
    check("QuoteStyle.Csv", "1");
    check("MissingField.UseNull", "2");
    check("ExtraValues.Ignore", "2");
    check("Int64.Type is type", "true");
    check(
        "Value.Is(1, Percentage.Type) and Value.Is(1, Currency.Type)",
        "true",
    );
    check(r#"Function.Invoke(Text.Upper, {"a"})"#, r#""A""#);
    check(
        r#"Json.Document("{""a"": [1, true, null]}")"#,
        "[a = {1, true, null}]",
    );
    check(
        r#"Diagnostics.Trace(TraceLevel.Information, "msg", 5)"#,
        "5",
    );
}

#[test]
fn new_guid_is_v4_and_seeded_by_the_clock() {
    let src = "{Text.NewGuid(), Text.NewGuid()}";
    let (a, b) = (eval(src), eval(src));
    assert!(a == b, "same clock, same guids: {a} vs {b}");
    check(
        "let g = {Text.NewGuid(), Text.NewGuid()} in g{0} <> g{1}",
        "true",
    );
    check(
        r#"let g = Text.NewGuid() in {Text.Length(g), Text.At(g, 14), Text.Lower(g) = g, List.Contains({"8", "9", "a", "b"}, Text.At(g, 19))}"#,
        "{36, \"4\", true, true}",
    );
}

#[test]
fn date_results_stay_within_desktop_range() {
    for src in [
        "Date.AddDays(#date(9999, 12, 31), 1)",
        "Date.AddWeeks(#date(9999, 12, 30), 1)",
        "Date.StartOfWeek(#date(1, 1, 1))",
        "Date.AddMonths(#datetime(1, 1, 1, 0, 0, 0), -1)",
        "Date.EndOfWeek(#date(9999, 12, 27))",
    ] {
        fails(src, "outside the range of allowed values");
    }
    check(
        "{Date.EndOfWeek(#date(9999, 12, 24)), Date.EndOfWeek(#date(9999, 12, 27), Day.Saturday), Date.StartOfWeek(#date(1, 1, 2), Day.Monday), Date.EndOfQuarter(#date(9999, 11, 1))}",
        "{#date(9999, 12, 25), #date(9999, 12, 31), #date(1, 1, 1), #date(9999, 12, 31)}",
    );
}

#[test]
fn json_from_value_escapes_like_desktop() {
    check(
        r#"Text.FromBinary(Json.FromValue([a = "é/""", b = #duration(1, 2, 3, 4), c = {0 / 0, 1.5}]))"#,
        r#""{""a"":""\u00e9\/\"""",""b"":""P1DT2H3M4S"",""c"":[null,1.5]}""#,
    );
    fails(
        "Json.FromValue(type text)",
        "can't convert values of this type to JSON",
    );
}

#[test]
fn binary_text_encodings_are_strict() {
    check(
        r#"Binary.ToText(Binary.FromText("0aFF", BinaryEncoding.Hex), BinaryEncoding.Hex)"#,
        r#""0aff""#,
    );
    check(r#"Binary.ToList(Binary.FromText("AQ I=#(lf)"))"#, "{1, 2}");
    fails(r#"Binary.FromText("AQI")"#, "Invalid binary encoding");
    fails(
        r#"Binary.FromText("abc", BinaryEncoding.Hex)"#,
        "even number of characters",
    );
}

#[test]
fn binary_decompress_deflate_and_gzip() {
    check(
        r#"Text.FromBinary(Binary.Decompress(Binary.FromText("y0jNyckHAA=="), Compression.Deflate))"#,
        r#""hello""#,
    );
    check(
        r#"Text.FromBinary(Binary.Decompress(Binary.FromText("H4sIAAAAAAAC/8tIzcnJBwCGphA2BQAAAA=="), Compression.GZip))"#,
        r#""hello""#,
    );
    check("Binary.Decompress(null, Compression.Deflate)", "null");
    check(
        "{Compression.None, Compression.GZip, Compression.Deflate, Compression.Zstandard}",
        "{-1, 0, 1, 5}",
    );
    // A zlib header is not raw DEFLATE.
    fails(
        r#"Binary.Buffer(Binary.Decompress(Binary.FromText("eJzLSM3JyQcABiwCFQ=="), Compression.Deflate))"#,
        "Found invalid data while decoding.",
    );
    fails(
        r#"Binary.Decompress(Binary.FromText("y0jNyckHAA=="), 9)"#,
        "The value for a 'Compression.Type' enumeration was not one of the allowed values",
    );
    check(
        "Binary.Decompress(#binary({1, 2}), Compression.None)",
        "#binary({1, 2})",
    );
    fails(
        r#"Binary.Decompress(Binary.FromText("y0jNyckHAA=="), Compression.Brotli)"#,
        "Compression.Deflate",
    );
}

#[test]
fn binary_decompress_output_is_capped() {
    let engine = Engine::new(EvalOptions {
        limits: pbi_m::Limits {
            max_binary_bytes: 3,
            ..pbi_m::Limits::default()
        },
        ..EvalOptions::default()
    });
    let src = r#"Binary.Decompress(Binary.FromText("y0jNyckHAA=="), Compression.Deflate)"#;
    match engine.evaluate(src) {
        Ok(v) => panic!("expected the size limit, got {v}"),
        Err(e) => assert!(matches!(e, MError::LimitExceeded { .. }), "{e}"),
    }
}

/// The M Power BI Desktop writes for an "Enter data" table (from the
/// Revenue Opportunities sample's `Sales stage`), and one with a null.
#[test]
fn enter_data_tables_evaluate() {
    let desktop = r#"let
    Source = Table.FromRows(Json.Document(Binary.Decompress(Binary.FromText("i45WMjRQVdJR8klNTAFShkqxOtFKRmChwNLEnMy0SiDLCCxqAhYNzs8pLcnMzwMyjcHCZmDhgKL8gvzixBwg0wQsbAEWdsvMAxpSlQpkmirFxgIA", BinaryEncoding.Base64), Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [Probability = _t, #"Sales Stage" = _t, #"Sales Stage ID" = _t]),
    #"Changed Type" = Table.TransformColumnTypes(Source,{{"Probability", Percentage.Type}, {"Sales Stage", type text}, {"Sales Stage ID", Int64.Type}})
in
    #"Changed Type""#;
    check(
        desktop,
        r#"#table({"Probability", "Sales Stage", "Sales Stage ID"}, {{0.1, "Lead", 1}, {0.2, "Qualify", 2}, {0.4, "Solution", 3}, {0.6, "Proposal", 4}, {0.8, "Finalize", 5}})"#,
    );
    let with_null = r#"let
    Source = Table.FromRows(Json.Document(Binary.Decompress(Binary.FromText("i45WSlTSUTJUitWJVkpS0skrzcmJjQUA", BinaryEncoding.Base64), Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [Name = _t, #"Order Qty" = _t]),
    #"Changed Type" = Table.TransformColumnTypes(Source,{{"Name", type text}, {"Order Qty", Int64.Type}})
in
    #"Changed Type""#;
    check(
        with_null,
        r#"#table({"Name", "Order Qty"}, {{"a", 1}, {"b", null}})"#,
    );
}

#[test]
fn library_lists_spec_functions() {
    let names = pbi_m::library_names();
    for required in [
        "Csv.Document",
        "Table.PromoteHeaders",
        "Table.SelectRows",
        "Table.RenameColumns",
        "Table.TransformColumns",
        "Table.TransformColumnTypes",
        "Table.AddColumn",
        "Table.Distinct",
        "Table.SelectColumns",
        "Table.RemoveColumns",
        "Table.ReplaceValue",
        "Table.Combine",
        "AzureStorage.Blobs",
        "DateTimeZone.UtcNow",
        "Value.Is",
        "Value.Type",
        "Int64.Type",
        "Currency.Type",
        "Percentage.Type",
        "Replacer.ReplaceText",
    ] {
        assert!(names.contains(&required), "{required} missing");
    }
}

#[test]
fn culture_conversions_and_formatting() {
    check(r#"Number.ToText(1234.5, "N1", "de-DE")"#, r#""1.234,5""#);
    check(r#"Number.ToText(1234.5, "C2", "de-DE")"#, r#""1.234,50 €""#);
    check(r#"Number.ToText(-12.5, "C2", "de-DE")"#, r#""-12,50 €""#);
    check(r#"Number.ToText(1234567, "N0", "en-IN")"#, r#""12,34,567""#);
    check(r#"Number.ToText(0.256, "P1", "fr-FR")"#, r#""25,6 %""#);
    check(r#"Number.FromText("1.234,50", "de-DE")"#, "1234.5");
    check(r#"Number.From("1 234,5", "fr-FR")"#, "1234.5");
    check(
        r#"Date.ToText(#date(2024, 3, 5), "dd MMMM yyyy", "fr-FR")"#,
        r#""05 mars 2024""#,
    );
    check(
        r#"Date.ToText(#date(2024, 3, 5), "d", "de-DE")"#,
        r#""05.03.2024""#,
    );
    check(
        r#"Date.FromText("15 mars 2024", "fr-FR")"#,
        "#date(2024, 3, 15)",
    );
    check(
        r#"Date.FromText("15.03.2024", "de-DE")"#,
        "#date(2024, 3, 15)",
    );
    check(
        r#"DateTime.FromText("15/03/2024 14:30", "en-GB")"#,
        "#datetime(2024, 3, 15, 14, 30, 0)",
    );
    check(r#"Text.From(12.5, "de-DE")"#, r#""12,5""#);
    check(
        r#"Text.From(#date(2024, 1, 31), "de-DE")"#,
        r#""31.01.2024""#,
    );
    check(r##"Text.Format("#{0}", {12.5}, "de-DE")"##, r#""12,5""#);
    check(r#"Text.Upper("i", "tr-TR")"#, r#""İ""#);
    check(r#"Text.Lower("I", "tr-TR")"#, r#""ı""#);
    check(r#"Text.Proper("istanbul", "tr-TR")"#, r#""İstanbul""#);
    check(
        r#"Comparer.FromCulture("tr-TR", true)("İZMİR", "izmir")"#,
        "0",
    );
    check(
        r#"let T = Table.TransformColumnTypes(#table({"n", "d"}, {{"1.234,5", "31.01.2024"}}), {{"n", type number}, {"d", type date}}, "de-DE") in {T{0}[n], T{0}[d]}"#,
        "{1234.5, #date(2024, 1, 31)}",
    );
}

// ---------------------------------------------------------------------------------------------
// Number trigonometry, counting and random numbers
// ---------------------------------------------------------------------------------------------

#[test]
fn number_trigonometry() {
    check("Number.Sin(0)", "0");
    check("Number.Cos(0)", "1");
    check("Number.Tan(0)", "0");
    check("Number.Asin(1)", "Number.PI / 2");
    check("Number.Acos(1)", "0");
    check("Number.Atan(0)", "0");
    check("Number.Atan2(1, 0)", "Number.PI / 2");
    check("Number.Atan2(1, 1)", "Number.PI / 4");
    check("Number.Sinh(0)", "0");
    check("Number.Cosh(0)", "1");
    check("Number.Tanh(0)", "0");
    check("Number.Sin(null)", "null");
    check("Number.IsNaN(Number.Asin(2))", "true");
    fails(r#"Number.Cos("x")"#, "We cannot convert");
}

#[test]
fn number_log() {
    check("Number.Log(8, 2)", "3");
    check("Number.Log(Number.E)", "1");
    check("Number.Log(null, 2)", "null");
    fails(r#"Number.Log(8, "2")"#, "We cannot convert");
}

#[test]
fn number_counting() {
    check("Number.Factorial(5)", "120");
    check("Number.Factorial(0)", "1");
    check("Number.Factorial(171)", "#infinity");
    check("Number.Factorial(null)", "null");
    fails(
        "Number.Factorial(-1)",
        "This function operates only on Unsigned values, but value -1 doesn't match the Unsigned pattern.",
    );
    fails(
        "Number.Factorial(1.5)",
        "The number is out of range of a 64 bit integer value.",
    );
    check("Number.Combinations(5, 2)", "10");
    check("Number.Combinations(5, 5)", "1");
    check("Number.Combinations(60, 30)", "118264581564861424");
    // a subset larger than the set has no combinations or permutations
    check("Number.Combinations(2, 5)", "0");
    check("Number.Permutations(5, 2)", "20");
    check("Number.Permutations(5, 0)", "1");
    check("Number.Permutations(null, 2)", "null");
    check("Number.Permutations(2, 3)", "0");
    fails(
        "Number.Permutations(-2, 1)",
        "doesn't match the Unsigned pattern.",
    );
    // the sizes are 64-bit integers
    fails(
        "Number.Permutations(1e300, 2)",
        "The number is out of range of a 64 bit integer value.",
    );
}

#[test]
fn number_random() {
    check("let r = Number.Random() in r >= 0 and r < 1", "true");
    check(
        "let r = Number.RandomBetween(5, 10) in r >= 5 and r < 10",
        "true",
    );
    check("List.Count(List.Random(3))", "3");
    check("List.Random(4, 7) = List.Random(4, 7)", "true");
    check(
        "List.AllTrue(List.Transform(List.Random(20, 1), each _ >= 0 and _ < 1))",
        "true",
    );
    check("List.Random(0)", "{}");
    fails("List.Random(-1)", "The 'count' argument is out of range.");
    fails(
        "List.Random(1.5)",
        "The number is out of range of a 32 bit integer value.",
    );
    fails(r#"Number.RandomBetween("a", 2)"#, "We cannot convert");
}

// ---------------------------------------------------------------------------------------------
// Value, Expression and Precision
// ---------------------------------------------------------------------------------------------

#[test]
fn value_arithmetic() {
    check("Value.Add(1, 2)", "3");
    check("Value.Subtract(5, 3)", "2");
    check("Value.Multiply(2, 3)", "6");
    check("Value.Divide(1, 4)", "0.25");
    check("Value.Add(0.1, 0.2) = 0.3", "false");
    check("Value.Add(0.1, 0.2, Precision.Decimal)", "0.3");
    check("Value.Multiply(1.1, 1.1, Precision.Decimal)", "1.21");
    check(
        "Value.Add(#date(2024, 1, 1), #duration(1, 0, 0, 0))",
        "#date(2024, 1, 2)",
    );
    check("Value.Add(null, 1)", "null");
    fails(
        "Value.Add(1, 2, 5)",
        "The precision must be Precision.Double or Precision.Decimal.",
    );
    check("Value.Divide(1, 0, Precision.Decimal)", "#infinity");
    // a decimal result past the decimal range overflows; an input past it fails
    check("Value.Multiply(1e28, 10, Precision.Decimal)", "#infinity");
    fails(
        "Value.Add(#infinity, 1, Precision.Decimal)",
        "The number is out of range of a decimal value.",
    );
    fails(
        "Value.Subtract(1e30, 1, Precision.Decimal)",
        "The number is out of range of a decimal value.",
    );
}

#[test]
fn value_from_text_and_optimize() {
    check(r#"Value.FromText("12.5")"#, "12.5");
    check(r#"Value.FromText("TRUE")"#, "true");
    check(r#"Value.FromText("abc")"#, r#""abc""#);
    check(r#"Value.FromText("")"#, "null");
    check(r#"Value.FromText("1,5", "de-DE")"#, "1.5");
    check(r#"Value.FromText("2024-05-06")"#, "#date(2024, 5, 6)");
    check(
        r#"Value.FromText("2024-05-06T07:08:09")"#,
        "#datetime(2024, 5, 6, 7, 8, 9)",
    );
    check(r#"Value.FromText(" null ")"#, "null");
    check(r#"Value.FromText("NULL")"#, r#""NULL""#);
    check(r#"Value.FromText(" True ")"#, "true");
    check(r#"Value.FromText("1.02:03:04")"#, "#duration(1, 2, 3, 4)");
    check("Value.FromText(null)", "null");
    fails("Value.FromText(1)", "We cannot convert");
    check("Value.Optimize({1, 2})", "{1, 2}");
}

#[test]
fn expression_literals() {
    check("Expression.Constant(1)", r#""1""#);
    check(r#"Expression.Constant("a""b")"#, r#""""a""""b""""#);
    check("Expression.Constant(true)", r#""true""#);
    check("Expression.Constant(null)", r#""null""#);
    check(
        "Expression.Constant(#date(2024, 5, 6))",
        r##""#date(2024, 5, 6)""##,
    );
    check(r#"Expression.Identifier("x")"#, r#""x""#);
    check(r#"Expression.Identifier("a b")"#, r###""#""a b""""###);
    fails(
        "Expression.Constant({1})",
        "Expected a constant value. List is not a constant.",
    );
    fails(
        "Expression.Constant(#binary({1}))",
        "Expected a constant value. binary is not a constant.",
    );
    fails("Expression.Identifier(1)", "We cannot convert");
}

// ---------------------------------------------------------------------------------------------
// Type, Function
// ---------------------------------------------------------------------------------------------

#[test]
fn type_records() {
    check(
        "Type.IsOpenRecord(Type.OpenRecord(type [a = number]))",
        "true",
    );
    check(
        "Type.IsOpenRecord(Type.ClosedRecord(type [a = number, ...]))",
        "false",
    );
    check("Type.IsOpenRecord(type [a = number])", "false");
    check(
        "Record.FieldNames(Type.RecordFields(type [a = number, optional b = text]))",
        r#"{"a", "b"}"#,
    );
    check(
        "Type.RecordFields(type [a = number, optional b = text])[b][Optional]",
        "true",
    );
    check(
        "Type.Is(Type.RecordFields(type [a = number])[a][Type], type number)",
        "true",
    );
    check(
        "let t = Type.ForRecord([a = [Type = type text, Optional = true]], true) in {Type.IsOpenRecord(t), Type.RecordFields(t)[a][Optional]}",
        "{true, true}",
    );
    fails(
        "Type.ForRecord([a = 1], false)",
        "must be a record with a Type",
    );
    fails("Type.RecordFields(type number)", "The type must be");
    fails("Type.OpenRecord(1)", "We cannot convert");
}

#[test]
fn type_facets() {
    check("Type.Facets(type number)[NumericPrecision]", "null");
    check(
        "Type.Facets(Type.ReplaceFacets(type text, [MaxLength = 10]))[MaxLength]",
        "10",
    );
    check(
        "Record.FieldNames(Type.Facets(type text))",
        r#"{"NumericPrecisionBase", "NumericPrecision", "NumericScale", "IsSigned", "DateTimePrecision", "IsUtc", "MaxLength", "IsVariableLength", "NativeTypeName", "NativeDefaultExpression", "NativeExpression"}"#,
    );
    fails(
        "Type.ReplaceFacets(type text, [Colour = 1])",
        "isn't recognized",
    );
}

#[test]
fn type_functions() {
    let f = "type function (x as number, optional y as text) as logical";
    check(
        &format!("Record.FieldNames(Type.FunctionParameters({f}))"),
        r#"{"x", "y"}"#,
    );
    check(
        &format!("Type.Is(Type.FunctionParameters({f})[x], type number)"),
        "true",
    );
    check(&format!("Type.FunctionRequiredParameters({f})"), "1");
    check(
        &format!("Type.Is(Type.FunctionReturn({f}), type logical)"),
        "true",
    );
    check(
        "let t = Type.ForFunction([ReturnType = type text, Parameters = [a = type number, b = type any]], 1) in {Type.FunctionRequiredParameters(t), Record.FieldNames(Type.FunctionParameters(t))}",
        r#"{1, {"a", "b"}}"#,
    );
    fails(
        "Type.ForFunction([ReturnType = type text, Parameters = [a = type number]], 2)",
        "The minimum number of parameters",
    );
    fails(
        "Type.ForFunction([Parameters = []], 0)",
        "The signature must be a record",
    );
    fails("Type.FunctionReturn(type number)", "The type must be");
}

#[test]
fn type_lists_tables_and_union() {
    check("Type.Is(Type.ListItem(type {number}), type number)", "true");
    check(
        "Record.FieldNames(Type.RecordFields(Type.TableRow(type table [a = number, b = text])))",
        r#"{"a", "b"}"#,
    );
    check(
        "Type.TableSchema(type table [a = number, b = text])[Name]",
        r#"{"a", "b"}"#,
    );
    check("Type.TableKeys(type table [a = number])", "{}");
    check(
        r#"Type.TableKeys(Type.AddTableKey(type table [a = number, b = text], {"a"}, true))"#,
        r#"{[Columns = {"a"}, Primary = true]}"#,
    );
    check(
        r#"Type.TableKeys(Type.ReplaceTableKeys(type table [a = number], {[Columns = {"a"}, Primary = false]}))"#,
        r#"{[Columns = {"a"}, Primary = false]}"#,
    );
    check("Type.TablePartitionKey(type table [a = number])", "null");
    check(
        r#"Type.TablePartitionKey(Type.ReplaceTablePartitionKey(type table [a = number], {"a"}))"#,
        r#"{"a"}"#,
    );
    fails(
        r#"Type.AddTableKey(type table [a = number], {"z"}, true)"#,
        "The column 'z' of the table wasn't found.",
    );
    fails(
        "Type.ReplaceTableKeys(type table [a = number], {1})",
        "Each key must be a record with a Columns list and a Primary logical.",
    );
    check(
        "Type.Is(Type.Union({type number, type number}), type number)",
        "true",
    );
    check(
        "Type.IsNullable(Type.Union({type number, type null}))",
        "true",
    );
    check(
        "Type.Is(Type.Union({type number, type text}), type text)",
        "false",
    );
    fails("Type.Union({1})", "We cannot convert");
}

#[test]
fn function_constructors() {
    check(
        "Function.From(type function (a as number, b as number) as number, List.Sum)(1, 2)",
        "3",
    );
    check(
        "Function.From(type function (a as number, optional b as number) as number, List.Count)(1)",
        "1",
    );
    fails(
        r#"Function.From(type function (a as number) as number, List.Sum)("x")"#,
        "We cannot convert",
    );
    check(
        "Function.ScalarVector(type function (a as number) as number, (t) => List.Transform(t[a], each _ * 2))(21)",
        "42",
    );
    fails(
        "Function.ScalarVector(type function (a as number) as number, (t) => {1, 2})(1)",
        "The vector function must return a list with one value per row.",
    );
    fails("Function.From(type number, List.Sum)", "The type must be");
    check("Function.InvokeAfter(() => 1, #duration(0, 0, 0, 1))", "1");
    fails(
        "Function.InvokeAfter(() => 1, #duration(0, 0, 0, -1))",
        "The delay must not be negative.",
    );
    fails("Function.InvokeAfter(() => 1, 5)", "We cannot convert");
    check(r#"Function.InvokeWithErrorContext(() => 7, "ctx")"#, "7");
    fails(
        r#"Function.InvokeWithErrorContext(() => error "boom", "ctx")"#,
        "boom",
    );
    check("Function.IsDataSource(Text.Upper)", "false");
    check("Function.IsDataSource(AzureStorage.Blobs)", "true");
    check("Function.IsDataSource(Xml.Tables)", "false");
    check("Function.IsDataSource((x) => x)", "false");
    fails("Function.IsDataSource(1)", "We cannot convert");
}

// ---------------------------------------------------------------------------------------------
// Table keys, partitions, Table.Profile
// ---------------------------------------------------------------------------------------------

#[test]
fn table_keys() {
    let t = r#"#table({"a", "b"}, {{1, "x"}, {2, "y"}})"#;
    check(&format!("Table.Keys({t})"), "{}");
    check(
        &format!(r#"Table.Keys(Table.AddKey({t}, {{"a"}}, true))"#),
        r#"{[Columns = {"a"}, Primary = true]}"#,
    );
    check(
        &format!(
            r#"Table.Keys(Table.AddKey(Table.AddKey({t}, {{"a"}}, true), {{"a", "b"}}, false))"#
        ),
        r#"{[Columns = {"a"}, Primary = true], [Columns = {"a", "b"}, Primary = false]}"#,
    );
    check(
        &format!(
            r#"Table.Keys(Table.ReplaceKeys(Table.AddKey({t}, {{"a"}}, true), {{[Columns = {{"b"}}, Primary = false]}}))"#
        ),
        r#"{[Columns = {"b"}, Primary = false]}"#,
    );
    check(&format!("Table.ReplaceKeys({t}, {{}}) = {t}"), "true");
    fails(
        &format!(r#"Table.AddKey({t}, {{"z"}}, true)"#),
        "The column 'z' of the table wasn't found.",
    );
    fails(
        &format!(r#"Table.AddKey({t}, {{"a"}}, null)"#),
        "We cannot convert the value null to type Logical.",
    );
}

#[test]
fn table_partitions() {
    let t = r#"#table({"a", "b"}, {{1, "x"}, {2, "y"}, {1, "z"}})"#;
    check(&format!("Table.PartitionKey({t})"), "null");
    check(
        &format!(r#"Table.PartitionKey(Table.ReplacePartitionKey({t}, {{"a"}}))"#),
        r#"{"a"}"#,
    );
    check(
        &format!(r#"Table.PartitionValues(Table.ReplacePartitionKey({t}, {{"a"}}))"#),
        r#"#table({"a"}, {{1}, {2}})"#,
    );
    check(
        &format!("Table.ColumnCount(Table.PartitionValues({t}))"),
        "0",
    );
    fails(
        &format!(r#"Table.ReplacePartitionKey({t}, {{"z"}})"#),
        "The column 'z' of the table wasn't found.",
    );
    let parts = r#"Table.FromPartitions("Year", {{2023, #table({"v"}, {{1}, {2}})}, {2024, #table({"v"}, {{3}})}}, type number)"#;
    check(
        parts,
        r#"#table({"v", "Year"}, {{1, 2023}, {2, 2023}, {3, 2024}})"#,
    );
    check(&format!("Table.PartitionKey({parts})"), r#"{"Year"}"#);
    check(
        &format!("Type.Is(Type.TableColumn(Value.Type({parts}), \"Year\"), type number)"),
        "true",
    );
    check(
        r#"Table.ColumnNames(Table.FromPartitions("p", {}))"#,
        r#"{"p"}"#,
    );
    fails(
        r#"Table.FromPartitions("p", {{1}})"#,
        "Each partition must be a list of a value and a table.",
    );
    fails(
        r#"Table.FromPartitions("v", {{1, #table({"v"}, {{1}})}})"#,
        "The column 'v' already exists in the partition.",
    );
}

#[test]
fn table_profile() {
    let p = r#"Table.Profile(#table(type table [t = text, n = number, d = date, h = time], {{"b", 1, #date(2024, 1, 1), #time(1, 0, 0)}, {"a", 3, #date(2024, 1, 2), null}, {"a", null, #date(2024, 1, 2), #time(3, 0, 0)}}))"#;
    check(
        &format!("Table.ColumnNames({p})"),
        r#"{"Column", "Min", "Max", "Average", "StandardDeviation", "Count", "NullCount", "DistinctCount"}"#,
    );
    // one row per column, ordered by name
    check(&format!("{p}[Column]"), r#"{"d", "h", "n", "t"}"#);
    check(
        &format!(
            "let r = {p}{{2}} in {{r[Min], r[Max], r[Average], r[StandardDeviation], r[Count], r[NullCount], r[DistinctCount]}}"
        ),
        "{1, 3, 2, Number.Sqrt(2), 3, 1, 3}",
    );
    check(
        &format!("let r = {p}{{3}} in {{r[Min], r[Max], r[Average], r[DistinctCount]}}"),
        r#"{"a", "b", null, 2}"#,
    );
    // a date average is a date; times get no average
    check(
        &format!("{p}[Average]"),
        "{#date(2024, 1, 1), null, 2, null}",
    );
    // untyped columns only get counts
    check(
        r#"Table.ToRows(Table.Profile(#table({"a"}, {{1}, {null}})))"#,
        r#"{{"a", null, null, null, null, 2, 1, null}}"#,
    );
    check(
        r#"Table.Profile(#table({"n"}, {{1}, {2}}), {{"Total", each Type.Is(_, type any), List.Sum}})[Total]"#,
        "{3}",
    );
    fails(
        r#"Table.Profile(#table({"n"}, {{1}}), {{"Total"}})"#,
        "Each additional aggregate must be a list",
    );
    fails("Table.Profile(1)", "We cannot convert");
}

// ---------------------------------------------------------------------------------------------
// Text ranges, fixed-width combiners, Lines.ToBinary, List.FindText
// ---------------------------------------------------------------------------------------------

#[test]
fn text_ranges() {
    check(r#"Text.RemoveRange("ABEFC", 2)"#, r#""ABFC""#);
    check(r#"Text.RemoveRange("ABEFC", 2, 2)"#, r#""ABC""#);
    check(r#"Text.RemoveRange(null, 0)"#, "null");
    fails(
        r#"Text.RemoveRange("ABC", 2, 5)"#,
        "The 'count' argument is out of range.",
    );
    check(r#"Text.ReplaceRange("ABGF", 2, 1, "CDE")"#, r#""ABCDEF""#);
    check(r#"Text.ReplaceRange("ABC", 3, 0, "D")"#, r#""ABCD""#);
    // the offset and count are clamped to the text
    check(r#"Text.ReplaceRange("ABC", 4, 0, "D")"#, r#""ABCD""#);
    check(r#"Text.ReplaceRange("ABC", 1, 9, "x")"#, r#""Ax""#);
}

#[test]
fn text_infer_number_type() {
    check(r#"Text.InferNumberType("10") = Int64.Type"#, "true");
    check(r#"Text.InferNumberType("10.5") = Double.Type"#, "true");
    check(r#"Text.InferNumberType("1e3") = Double.Type"#, "true");
    check(
        r#"Text.InferNumberType("1,5", "de-DE") = Double.Type"#,
        "true",
    );
    fails(
        r#"Text.InferNumberType("abc")"#,
        "We couldn't match 'abc' with any known number pattern.",
    );
}

#[test]
fn fixed_width_combiners() {
    check(
        r#"Combiner.CombineTextByLengths({1, 2, 3})({"aaa", "bbb", "ccc"})"#,
        r#""abbccc""#,
    );
    check(
        r#"Combiner.CombineTextByLengths({3, 2})({"a", "b"})"#,
        r#""a  b""#,
    );
    check(
        r#"Combiner.CombineTextByLengths({2, 2}, "----")({"a"})"#,
        r#""a---""#,
    );
    check(
        r#"Combiner.CombineTextByPositions({0, 5, 10})({"a", "b", "c"})"#,
        r#""a    b    c""#,
    );
    check(
        r#"Combiner.CombineTextByPositions({0, 2})({"abc", "def"})"#,
        r#""abdef""#,
    );
    check(
        r#"Combiner.CombineTextByRanges({{0, 1}, {3, null}})({"xx", "yyy"})"#,
        r#""x  yyy""#,
    );
    fails(
        r#"Combiner.CombineTextByPositions({3, 1})({"a", "b"})"#,
        "The positions must be non-negative integers in ascending order.",
    );
    fails(
        r#"Combiner.CombineTextByLengths({-1})({"a"})"#,
        "The lengths must be non-negative integers.",
    );
}

#[test]
fn lines_to_binary() {
    check(
        r#"Text.FromBinary(Lines.ToBinary({"a", "b"}))"#,
        r##""a#(cr,lf)b#(cr,lf)""##,
    );
    check(
        r#"Lines.ToBinary({"a"}, "|", null, true)"#,
        "#binary({239, 187, 191, 97, 124})",
    );
    check(
        r#"Lines.ToBinary({"a"}, "", 1200, true)"#,
        "#binary({255, 254, 97, 0})",
    );
    fails(r#"Lines.ToBinary({1})"#, "We cannot convert");
}

#[test]
fn list_find_text() {
    check(r#"List.FindText({"Bob", "Jim", 1}, "B")"#, r#"{"Bob"}"#);
    check(r#"List.FindText({"Bob"}, "x")"#, "{}");
    check(
        r#"List.FindText({[Name = "Bob"], [Name = "Jim"]}, "im")"#,
        r#"{[Name = "Jim"]}"#,
    );
    fails(r#"List.FindText("x", "B")"#, "We cannot convert");
}

// ---------------------------------------------------------------------------------------------
// Uri, Guid, durations and file times
// ---------------------------------------------------------------------------------------------

#[test]
fn uri_functions() {
    check(
        r#"Uri.EscapeDataString("a b&c/é")"#,
        r#""a%20b%26c%2F%C3%A9""#,
    );
    check(r#"Uri.EscapeDataString("A-z_0.9~")"#, r#""A-z_0.9~""#);
    check(
        r#"Uri.BuildQueryString([a = "1", b = "x y", c = {"p", "q"}])"#,
        r#""a=1&b=x%20y&c=p&c=q""#,
    );
    fails(r#"Uri.BuildQueryString([a = 1])"#, "We cannot convert");
    check(
        r#"Uri.Combine("http://a/b/c/d;p?q", "../g")"#,
        r#""http://a/b/g""#,
    );
    check(
        r#"Uri.Combine("https://Example.com/x/y", "/z?k=1")"#,
        r#""https://example.com/z?k=1""#,
    );
    check(
        r#"Uri.Combine("http://a/b", "https://c/d")"#,
        r#""https://c/d""#,
    );
    // a base without a scheme is read as an http host
    check(r#"Uri.Combine("a/b", "c")"#, r#""http://a/c""#);
    fails(
        r#"Uri.Combine("http://a b/", "c")"#,
        "Invalid URI: The hostname could not be parsed.",
    );
    let parts = r#"Uri.Parts("http://u:p@www.example.com:8080/p/a?x=1&y=2&x=3#f")"#;
    check(
        &format!(
            "let r = {parts} in {{r[Scheme], r[Host], r[Port], r[Path], r[Query], r[Fragment], r[UserName], r[Password]}}"
        ),
        r#"{"http", "www.example.com", 8080, "/p/a", [x = {"1", "3"}, y = "2"], "f", "u", "p"}"#,
    );
    check(
        r#"let r = Uri.Parts("https://example.com") in {r[Port], r[Path], r[Query], r[Fragment]}"#,
        r#"{443, "/", [], ""}"#,
    );
    fails(
        r#"Uri.Parts("http://h:x/")"#,
        "The port of the URI is invalid.",
    );
}

#[test]
fn guid_from() {
    check(
        r#"Guid.From("05FE1DADC8C24F3BA4C2D194116B4967")"#,
        r#""05fe1dad-c8c2-4f3b-a4c2-d194116b4967""#,
    );
    check(
        r#"Guid.From("{05FE1DAD-C8C2-4F3B-A4C2-D194116B4967}")"#,
        r#""05fe1dad-c8c2-4f3b-a4c2-d194116b4967""#,
    );
    check("Guid.From(null)", "null");
    check(r#"Guid.From("")"#, "null");
    fails(
        r#"Guid.From("not a guid")"#,
        "We couldn't convert to a guid.",
    );
}

#[test]
fn duration_to_record_and_file_times() {
    check(
        "Duration.ToRecord(#duration(2, 5, 55, 20))",
        "[Days = 2, Hours = 5, Minutes = 55, Seconds = 20]",
    );
    check(
        "Duration.ToRecord(#duration(0, 0, 0, 1.5))",
        "[Days = 0, Hours = 0, Minutes = 0, Seconds = 1.5]",
    );
    fails(
        "Duration.ToRecord(null)",
        "We cannot convert the value null to type Duration.",
    );
    fails("Duration.ToRecord(1)", "We cannot convert");
    // the test engine's local offset is +02:00
    check(
        "DateTimeZone.FromFileTime(0)",
        "#datetimezone(1601, 1, 1, 2, 0, 0, 2, 0)",
    );
    check("DateTime.FromFileTime(0)", "#datetime(1601, 1, 1, 2, 0, 0)");
    check(
        "DateTime.FromFileTime(129876402529842240)",
        "#datetime(2012, 7, 24, 23, 50, 52.984224)",
    );
    check("DateTime.FromFileTime(null)", "null");
    fails(
        "DateTime.FromFileTime(-1)",
        "We couldn't convert to DateTime.",
    );
    fails(
        "DateTimeZone.FromFileTime(2650467744000000000)",
        "We couldn't convert to DateTimeZone.",
    );
    fails(
        "DateTime.FromFileTime(1.5)",
        "The number is out of range of a 64 bit integer value.",
    );
}

// ---------------------------------------------------------------------------------------------
// Binary.Compress, BinaryFormat
// ---------------------------------------------------------------------------------------------

#[test]
fn binary_compress_round_trips() {
    for kind in ["Compression.GZip", "Compression.Deflate"] {
        check(
            &format!(
                r#"Text.FromBinary(Binary.Decompress(Binary.Compress(Text.ToBinary("hello hello hello"), {kind}), {kind}))"#
            ),
            r#""hello hello hello""#,
        );
    }
    check(
        "Binary.Compress(#binary({1, 2}), Compression.None)",
        "#binary({1, 2})",
    );
    check("Binary.Compress(null, Compression.GZip)", "null");
    fails(
        "Binary.Compress(#binary({1}), Compression.Brotli)",
        "Binary.Compress",
    );
    fails(
        "Binary.Compress(#binary({1}), 9)",
        "The value for a 'Compression.Type' enumeration was not one of the allowed values",
    );
    fails(
        "Binary.Compress(#binary({1}), Compression.Snappy)",
        "We don't support that type of compression in this context.",
    );
}

#[test]
fn binary_format_primitives() {
    check("BinaryFormat.Byte(#binary({200}))", "200");
    check("BinaryFormat.SignedInteger16(#binary({255, 254}))", "-2");
    check("BinaryFormat.UnsignedInteger16(#binary({1, 2}))", "258");
    check(
        "BinaryFormat.SignedInteger32(#binary({255, 255, 255, 255}))",
        "-1",
    );
    check(
        "BinaryFormat.UnsignedInteger32(#binary({0, 0, 1, 0}))",
        "256",
    );
    check(
        "BinaryFormat.SignedInteger64(#binary({255, 255, 255, 255, 255, 255, 255, 254}))",
        "-2",
    );
    check(
        "BinaryFormat.UnsignedInteger64(#binary({0, 0, 0, 0, 0, 0, 1, 0}))",
        "256",
    );
    check("BinaryFormat.Single(#binary({63, 192, 0, 0}))", "1.5");
    check(
        "BinaryFormat.Double(#binary({63, 240, 0, 0, 0, 0, 0, 0}))",
        "1",
    );
    check(
        "BinaryFormat.Decimal(#binary({15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 128}))",
        "-1.5",
    );
    fails(
        "BinaryFormat.Decimal(#binary({15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 29, 0}))",
        "The bytes are not a valid decimal value.",
    );
    check("BinaryFormat.Null(#binary({}))", "null");
    check(
        "BinaryFormat.7BitEncodedUnsignedInteger(#binary({172, 2}))",
        "300",
    );
    // signed values are zigzag-encoded: 0, -1, 1, -2, …
    check(
        "{BinaryFormat.7BitEncodedSignedInteger(#binary({1})), BinaryFormat.7BitEncodedSignedInteger(#binary({172, 2}))}",
        "{-1, 150}",
    );
    fails(
        "BinaryFormat.7BitEncodedUnsignedInteger(#binary({255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 1}))",
        "The 7-bit encoded integer is too long.",
    );
    fails(
        "BinaryFormat.UnsignedInteger32(#binary({1}))",
        "There was a problem reading the binary format at position 1.  The end of the input was reached before the value could be read.",
    );
    fails("BinaryFormat.Byte(1)", "We cannot convert");
}

#[test]
fn binary_format_combinators() {
    check(
        "BinaryFormat.Binary(2)(#binary({1, 2, 3}))",
        "#binary({1, 2})",
    );
    check(
        "BinaryFormat.Binary()(#binary({1, 2, 3}))",
        "#binary({1, 2, 3})",
    );
    check(
        "BinaryFormat.Binary(BinaryFormat.Byte)(#binary({2, 7, 8, 9}))",
        "#binary({7, 8})",
    );
    check("BinaryFormat.Text(2)(#binary({104, 105, 33}))", r#""hi""#);
    check(
        "BinaryFormat.Text(BinaryFormat.Byte, TextEncoding.Unicode)(#binary({2, 104, 0}))",
        r#""h""#,
    );
    check(
        "BinaryFormat.List(BinaryFormat.Byte)(#binary({1, 2, 3}))",
        "{1, 2, 3}",
    );
    check(
        "BinaryFormat.List(BinaryFormat.Byte, 2)(#binary({1, 2, 3}))",
        "{1, 2}",
    );
    check(
        "BinaryFormat.List(BinaryFormat.Byte, BinaryFormat.Byte)(#binary({2, 7, 8, 9}))",
        "{7, 8}",
    );
    check(
        "BinaryFormat.List(BinaryFormat.Byte, each _ < 2)(#binary({1, 2, 3}))",
        "{1, 2}",
    );
    check(
        "BinaryFormat.Record([A = BinaryFormat.Byte, B = BinaryFormat.UnsignedInteger16])(#binary({1, 0, 2}))",
        "[A = 1, B = 2]",
    );
    check(
        "BinaryFormat.Length(BinaryFormat.List(BinaryFormat.Byte), 2)(#binary({1, 2, 3}))",
        "{1, 2}",
    );
    check(
        "BinaryFormat.Record([L = BinaryFormat.Length(BinaryFormat.List(BinaryFormat.Byte), 2), R = BinaryFormat.Byte])(#binary({1, 2, 3}))",
        "[L = {1, 2}, R = 3]",
    );
    check(
        "BinaryFormat.Transform(BinaryFormat.Byte, (x) => x + 1)(#binary({1}))",
        "2",
    );
    check(
        "BinaryFormat.Choice(BinaryFormat.Byte, (n) => BinaryFormat.Text(n))(#binary({2, 104, 105}))",
        r#""hi""#,
    );
    check(
        "BinaryFormat.ByteOrder(BinaryFormat.UnsignedInteger16, ByteOrder.LittleEndian)(#binary({1, 2}))",
        "513",
    );
    check(
        "BinaryFormat.ByteOrder(BinaryFormat.List(BinaryFormat.UnsignedInteger16), ByteOrder.LittleEndian)(#binary({1, 0, 2, 0}))",
        "{1, 2}",
    );
    fails(
        "BinaryFormat.ByteOrder(BinaryFormat.Byte, 7)",
        "The byte order must be ByteOrder.LittleEndian or ByteOrder.BigEndian.",
    );
    fails(
        "BinaryFormat.List((x) => x)",
        "The function is not a binary format.",
    );
    fails(
        "BinaryFormat.Choice(BinaryFormat.Byte, (n) => 1)(#binary({1}))",
        "We cannot convert",
    );
    fails(
        "BinaryFormat.Choice(BinaryFormat.Byte, (n) => BinaryFormat.Byte, null, (a, b) => a)",
        "combineFunction",
    );
    fails(
        "BinaryFormat.Text(-1)",
        "must be a non-negative whole number",
    );
    fails(
        "BinaryFormat.List(BinaryFormat.Byte, 3)(#binary({1}))",
        "The end of the input was reached before the value could be read.",
    );
    // a length past the end reads what is there
    check(
        "BinaryFormat.Length(BinaryFormat.List(BinaryFormat.Byte), 5)(#binary({1, 2}))",
        "{1, 2}",
    );
}

#[test]
fn binary_format_group() {
    let group = "BinaryFormat.Group(BinaryFormat.Byte, {{1, BinaryFormat.Byte, BinaryOccurrence.Required}, {2, BinaryFormat.Byte, BinaryOccurrence.Optional, 0}, {3, BinaryFormat.Byte, BinaryOccurrence.Repeating}})";
    check(
        &format!("{group}(#binary({{1, 10, 3, 30, 3, 31}}))"),
        "{10, 0, {30, 31}}",
    );
    check(
        &format!("{group}(#binary({{3, 30, 1, 10, 2, 20}}))"),
        "{10, 20, {30}}",
    );
    fails(
        &format!("{group}(#binary({{2, 20}}))"),
        "An item was expected but didn't appear in the input.",
    );
    fails(
        &format!("{group}(#binary({{1, 10, 9, 90}}))"),
        "An unknown item was encountered in the input.",
    );
    check(
        "BinaryFormat.Group(BinaryFormat.Byte, {{1, BinaryFormat.Byte, BinaryOccurrence.Optional}}, (k) => BinaryFormat.Byte)(#binary({9, 90, 1, 10}))",
        "{10}",
    );
    check(
        "BinaryFormat.Group(BinaryFormat.Byte, {{1, BinaryFormat.Byte, BinaryOccurrence.Optional}}, null, 0)(#binary({1, 10, 0, 5}))",
        "{10}",
    );
    fails(
        "BinaryFormat.Group(BinaryFormat.Byte, {{1, BinaryFormat.Byte}})",
        "Each item of a binary group is a list of 3 to 5 values.",
    );
    fails(
        "BinaryFormat.Group(BinaryFormat.Byte, {{1, BinaryFormat.Byte, 7}})",
        "The occurrence must be a BinaryOccurrence value.",
    );
}

// ---------------------------------------------------------------------------------------------
// Xml.Document, Xml.Tables
// ---------------------------------------------------------------------------------------------

#[test]
fn xml_document() {
    let doc = r#"Xml.Document("<a x=""1""><b>t</b><c/></a>")"#;
    check(
        &format!("Table.ColumnNames({doc})"),
        r#"{"Name", "Namespace", "Value", "Attributes"}"#,
    );
    check(&format!("{doc}{{0}}[Name]"), r#""a""#);
    check(&format!("{doc}{{0}}[Namespace]"), r#""""#);
    check(
        &format!("{doc}{{0}}[Attributes]"),
        r#"#table({"Name", "Namespace", "Value"}, {{"x", "", "1"}})"#,
    );
    // child elements are a nested table; an empty element's value is an empty table
    check(&format!("{doc}{{0}}[Value][Name]"), r#"{"b", "c"}"#);
    check(&format!("{doc}{{0}}[Value][Value]{{0}}"), r#""t""#);
    check(
        &format!("Table.RowCount({doc}{{0}}[Value][Value]{{1}})"),
        "0",
    );
    // mixed content and escaped text stay serialized; a lone CDATA section is its text
    check(
        r#"Xml.Document("<a><b>t</b><c/>mixed</a>"){0}[Value]"#,
        r#""<b>t</b><c />mixed""#,
    );
    check(
        r#"Xml.Document("<p:a xmlns:p=""urn:x"" p:k=""v"">&lt;&#65;<![CDATA[<z>]]></p:a>"){0}"#,
        r#"[Name = "a", Namespace = "urn:x", Value = "&lt;A<![CDATA[<z>]]>", Attributes = #table({"Name", "Namespace", "Value"}, {{"k", "urn:x", "v"}})]"#,
    );
    check(
        r#"Xml.Document("<a><![CDATA[<z>]]></a>"){0}[Value]"#,
        r#""<z>""#,
    );
    check(
        r#"Xml.Document(Text.ToBinary("<?xml version=""1.0""?><!-- c --><a/>")){0}[Name]"#,
        r#""a""#,
    );
    check(
        r#"Xml.Document(Text.ToBinary("<a>é</a>", TextEncoding.Unicode), TextEncoding.Unicode){0}[Value]"#,
        r#""é""#,
    );
    // invalid documents: Desktop's text, then our own detail
    let failed = "Xml processing failed. Either the input is invalid or it isn't supported. (Internal error: ";
    for (src, detail) in [
        (
            r#"Xml.Document("<a>")"#,
            "ended before its elements were closed",
        ),
        (
            r#"Xml.Document("<a></b>")"#,
            "expected `</a>`, but `</b>` was found",
        ),
        (r#"Xml.Document("<a/><b/>")"#, "more than one root element"),
        (r#"Xml.Document("")"#, "no root element"),
        (r#"Xml.Document("x<a/>")"#, "text outside the root element"),
        (
            r#"Xml.Document("<!DOCTYPE a [<!ENTITY e ""x"">]><a>&e;</a>")"#,
            "DTD",
        ),
        (r#"Xml.Document("<a>&e;</a>")"#, "is not defined"),
        (r#"Xml.Document("<p:a/>")"#, "namespace prefix"),
        (r#"Xml.Document("<a x63>")"#, "attribute key"),
    ] {
        fails(src, failed);
        fails(src, detail);
    }
    check(
        r#"let r = try Xml.Document("<a x63>") in r[Error][Reason]"#,
        r#""DataFormat.Error""#,
    );
    fails("Xml.Document(1)", "We cannot convert");
}

#[test]
fn xml_tables() {
    let t = r#"Xml.Tables("<r v=""2""><i>1</i><i>2</i><s><n>x</n></s></r>")"#;
    check(
        &format!("Table.ColumnNames({t})"),
        r#"{"i", "s", "Attribute:v"}"#,
    );
    check(&format!(r#"{t}{{0}}[#"Attribute:v"]"#), r#""2""#);
    check(
        &format!("{t}{{0}}[i]"),
        r#"#table({"Element:Text"}, {{"1"}, {"2"}})"#,
    );
    check(&format!("{t}{{0}}[s]"), r#"#table({"n"}, {{"x"}})"#);
    // a single row of tables is presented as Name and Table columns
    check(
        r#"Xml.Tables("<r><a k=""1"">t</a></r>")"#,
        r#"#table({"Name", "Table"}, {{"a", #table({"Element:Text", "Attribute:k"}, {{"t", "1"}})}})"#,
    );
    check(
        r#"Xml.Tables("<r>text</r>")"#,
        r#"#table({"Element:Text"}, {{"text"}})"#,
    );
    check(r#"Xml.Tables("<r><e/></r>")"#, r#"#table({"e"}, {{""}})"#);
    check(
        r#"Xml.Tables(Text.ToBinary("<r><a>1</a></r>"), [], 65001){0}[a]"#,
        r#""1""#,
    );
    fails(r#"Xml.Tables("<r>", null)"#, "Xml processing failed.");
    fails(r#"Xml.Tables("<r/>", 1)"#, "We cannot convert");
}

#[test]
fn xml_depth_is_bounded() {
    let deep = format!("{}{}", "<a>".repeat(300), "</a>".repeat(300));
    for f in ["Xml.Document", "Xml.Tables"] {
        match engine().evaluate(&format!(r#"{f}("{deep}")"#)) {
            Ok(v) => panic!("{f}: expected a limit error, got {v}"),
            Err(e) => assert!(matches!(e, MError::LimitExceeded { .. }), "{f}: {e}"),
        }
    }
}

#[test]
fn xml_sparse_tables_are_charged_to_the_byte_budget() {
    // `<r><x><a0/></x>…<x><aN/></x></r>`: N rows of N distinct columns, mostly null.
    let sparse = |n: usize| {
        let doc: String = (0..n).map(|i| format!("<x><a{i}/></x>")).collect();
        format!(r#"Xml.Tables("<r>{doc}</r>"){{0}}[Table]"#)
    };
    let engine = Engine::new(EvalOptions {
        limits: pbi_m::Limits {
            max_binary_bytes: 4 << 20,
            ..pbi_m::Limits::default()
        },
        ..EvalOptions::default()
    });
    match engine.evaluate(&format!("Table.ColumnCount({})", sparse(100))) {
        Ok(v) => assert!(v == Value::Number(100.0), "{v}"),
        Err(e) => panic!("{e}"),
    }
    match engine.evaluate(&sparse(3000)) {
        Ok(v) => panic!("expected the size limit, got {v}"),
        Err(e) => assert!(
            matches!(
                e,
                MError::LimitExceeded {
                    kind: pbi_m::LimitKind::Bytes,
                    ..
                }
            ),
            "{e}"
        ),
    }
}

#[test]
fn xml_wide_rows_are_linear_and_ticked() {
    // `<r><a0/>…<aN/></r>`: one row of N distinct child names.
    let n = 100_000;
    let wide: String = (0..n).map(|i| format!("<a{i}/>")).collect();
    let src = format!(r#"Table.ColumnCount(Xml.Tables("<r>{wide}</r>"))"#);
    check(&src, &n.to_string());
    // Parsing takes one step per element and building the row another, so the row fails under
    // a budget that parsing alone fits in.
    let engine = Engine::new(EvalOptions {
        limits: pbi_m::Limits {
            max_steps: n as u64 * 3 / 2,
            ..pbi_m::Limits::default()
        },
        ..EvalOptions::default()
    });
    match engine.evaluate(&src) {
        Ok(v) => panic!("expected the step limit, got {v}"),
        Err(e) => assert!(
            matches!(
                e,
                MError::LimitExceeded {
                    kind: pbi_m::LimitKind::Steps,
                    ..
                }
            ),
            "{e}"
        ),
    }
}

#[test]
fn xml_truncated_documents_are_errors() {
    let doc = r#"<?xml version="1.0"?><!-- c --><p:a xmlns:p="urn:x" p:k="v">&lt;&#65;<![CDATA[<z>]]><b q="1"/>t<?pi x?></p:a>"#;
    for end in 0..doc.len() {
        let prefix = doc.get(..end).unwrap_or_default().replace('"', "\"\"");
        for f in ["Xml.Document", "Xml.Tables"] {
            let src = format!(r#"{f}("{prefix}")"#);
            match engine().evaluate(&src) {
                Ok(v) => panic!("{src}: expected an error, got {v}"),
                Err(e) => assert!(e.is_catchable(), "{src}: {e}"),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Well-Known Text: Geography, Geometry
// ---------------------------------------------------------------------------------------------

#[test]
fn spatial_points() {
    check(
        "GeographyPoint.From(-122.127222, 47.641944)",
        r#"[Kind = "POINT", Longitude = -122.127222, Latitude = 47.641944]"#,
    );
    check(
        "GeometryPoint.From(1, 2, 3, null, 4326)",
        r#"[Kind = "POINT", X = 1, Y = 2, Z = 3, SRID = 4326]"#,
    );
    check(
        "GeometryPoint.From(1, 2, null, 5)",
        r#"[Kind = "POINT", X = 1, Y = 2, M = 5]"#,
    );
    check("Number.IsNaN(GeometryPoint.From(Number.NaN, 2)[X])", "true");
    fails(
        "GeographyPoint.From(1, 2, null, null, 1.5)",
        "The number is out of range of a 32 bit integer value.",
    );
    fails("GeometryPoint.From(null, 2)", "We cannot convert");
}

#[test]
fn spatial_from_well_known_text() {
    check(
        r#"Geography.FromWellKnownText("POINT(-122.127222 47.641944)")"#,
        r#"[Kind = "POINT", Longitude = -122.127222, Latitude = 47.641944]"#,
    );
    check(
        r#"Geometry.FromWellKnownText("point(1 2)")"#,
        r#"[Kind = "POINT", X = 1, Y = 2]"#,
    );
    check(
        r#"Geometry.FromWellKnownText("POINT(1 2 null 3)")"#,
        r#"[Kind = "POINT", X = 1, Y = 2, M = 3]"#,
    );
    check(
        r#"Geometry.FromWellKnownText("SRID=4326;LINESTRING(1 2, 3 4)")"#,
        r#"[Kind = "LINESTRING", Points = {[Kind = "POINT", X = 1, Y = 2], [Kind = "POINT", X = 3, Y = 4]}, SRID = 4326]"#,
    );
    check(
        r#"Geometry.FromWellKnownText("SRID=0;POINT(1 2)")"#,
        r#"[Kind = "POINT", X = 1, Y = 2]"#,
    );
    check(
        r#"Geometry.FromWellKnownText("POLYGON((0 0, 1 0, 1 1, 0 0))")[Rings]{0}[Points]{1}[X]"#,
        "1",
    );
    check(
        r#"List.Count(Geometry.FromWellKnownText("MULTIPOINT((1 2), (3 4))")[Components])"#,
        "2",
    );
    check(
        r#"Geometry.FromWellKnownText("GEOMETRYCOLLECTION(POINT(1 2), LINESTRING EMPTY)")[Components]{1}"#,
        r#"[Kind = "LINESTRING", Points = {}]"#,
    );
    check(
        r#"let p = Geometry.FromWellKnownText("POINT EMPTY") in {p[Kind], Number.IsNaN(p[X]), Number.IsNaN(p[Y])}"#,
        r#"{"POINT", true, true}"#,
    );
    // text after the shape is ignored
    check(
        r#"Geometry.FromWellKnownText("POINT(1 2) x")"#,
        r#"[Kind = "POINT", X = 1, Y = 2]"#,
    );
    check("Geography.FromWellKnownText(null)", "null");
    for (wkt, detail) in [
        ("POINT Z (1 2 3)", r#"found "Type:[0] Text:[Z]""#),
        ("POINT M (1 2 3)", r#"found "Type:[0] Text:[M]""#),
        ("CIRCLE(1 2)", r#"'Unknown Tagged Text "CIRCLE".'"#),
        ("POINT(1)", r#"found "Type:[5] Text:[)]""#),
        ("POINT(1 2", r#"found "Type:[2] Text:[2]""#),
        ("MULTIPOINT(1 2, 3 4)", r#"found "Type:[2] Text:[1]""#),
        ("SRID=x;POINT(1 2)", r#"found "Type:[0] Text:[x]""#),
        ("LINESTRING(1 2)", "must contain at least two points."),
        (
            "POLYGON((0 0, 1 0, 1 1, 0 1))",
            "A polygon ring must contain at least four points",
        ),
    ] {
        let src = format!(r#"Geometry.FromWellKnownText("{wkt}")"#);
        fails(&src, "Spatial text parsing failed. Either the input '");
        fails(&src, detail);
    }
    fails(
        r#"Geography.FromWellKnownText("POINT(1 200)")"#,
        "Invalid latitude coordinate 200.",
    );
    let deep = format!(
        "{}POINT(1 2){}",
        "GEOMETRYCOLLECTION(".repeat(80),
        ")".repeat(80)
    );
    match engine().evaluate(&format!(r#"Geometry.FromWellKnownText("{deep}")"#)) {
        Ok(v) => panic!("expected a depth limit, got {v}"),
        Err(e) => assert!(matches!(e, MError::LimitExceeded { .. }), "{e}"),
    }
}

#[test]
fn spatial_to_well_known_text() {
    check(
        r#"Geography.ToWellKnownText([Kind = "POINT", Longitude = -122.127222, Latitude = 47.641944])"#,
        r#""POINT(-122.127222 47.641944)""#,
    );
    check(
        "Geometry.ToWellKnownText(GeometryPoint.From(1, 2, null, 3, 4326))",
        r#""SRID=4326;POINT(1 2 null 3)""#,
    );
    check(
        "Geometry.ToWellKnownText(GeometryPoint.From(1, 2, null, null, 4326), true)",
        r#""POINT(1 2)""#,
    );
    check(
        "Geometry.ToWellKnownText(GeometryPoint.From(0.1, 1e20, 123456789012345678))",
        r#""POINT(0.1 1E+20 1.23456789012346E+17)""#,
    );
    for wkt in [
        "LINESTRING(1 2, 3 4)",
        "POLYGON((0 0, 1 0, 1 1, 0 0), (0.2 0.2, 0.3 0.2, 0.3 0.3, 0.2 0.2))",
        "MULTIPOINT((1 2), (3 4))",
        "MULTILINESTRING((1 2, 3 4), (5 6, 7 8))",
        "MULTIPOLYGON(((0 0, 1 0, 1 1, 0 0)), ((5 5, 6 5, 6 6, 5 5)))",
        "GEOMETRYCOLLECTION(POINT(1 2), LINESTRING EMPTY)",
        "POINT(1 2 3 4)",
        "POINT EMPTY",
    ] {
        check(
            &format!(r#"Geometry.ToWellKnownText(Geometry.FromWellKnownText("{wkt}"))"#),
            &format!(r#""{wkt}""#),
        );
    }
    // an empty member point keeps its NaN coordinates
    check(
        r#"Geometry.ToWellKnownText(Geometry.FromWellKnownText("MULTIPOINT((1 2), EMPTY)"))"#,
        r#""MULTIPOINT((1 2), (NaN NaN))""#,
    );
    check(
        r#"Geometry.ToWellKnownText([Kind = "GEOMETRYCOLLECTION", Components = {[Kind = "POINT", X = 1, Y = 2], [Kind = "MULTIPOINT", Components = {}]}])"#,
        r#""GEOMETRYCOLLECTION(POINT(1 2), MULTIPOINT EMPTY)""#,
    );
    check("Geometry.ToWellKnownText(null)", "null");
    fails(
        r#"Geometry.ToWellKnownText([Kind = "CIRCLE"])"#,
        "Token 'CIRCLE' is not a valid spatial kind.",
    );
    fails(
        r#"Geometry.ToWellKnownText([Kind = "LINESTRING"])"#,
        "The field 'Points' of the record wasn't found.",
    );
    fails(
        r#"Geometry.ToWellKnownText([Kind = "LINESTRING", Points = 1])"#,
        "We cannot convert the value 1 to type List.",
    );
    let not_spatial = "does not appear to conform to what is expected for spatial values.";
    for record in [
        r#"[Kind = "POINT", Longitude = 1, Y = 2]"#,
        r#"[Kind = "POINT", X = 1]"#,
        r#"[Kind = "POINT", X = "a", Y = 2]"#,
        r#"[Kind = "LINESTRING", Points = {1}]"#,
        r#"[Kind = "LINESTRING", Points = {[Kind = "POINT", X = 1, Y = 2], [X = 3, Y = 4]}]"#,
        r#"[Kind = "MULTIPOINT", Components = {[X = 1, Y = 2]}]"#,
        "[X = 1]",
    ] {
        let f = if record.contains("Longitude") {
            "Geography"
        } else {
            "Geometry"
        };
        fails(&format!("{f}.ToWellKnownText({record})"), not_spatial);
    }
    fails(
        r#"Geometry.ToWellKnownText([Kind = "POINT", X = 1, Y = 2], 1)"#,
        "We cannot convert the value 1 to type Logical.",
    );
}
