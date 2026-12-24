// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.
//! The rule-file reader and the expression interpreter, on rules written for these tests.

use super::eval::{Interp, V};
use super::objects::{ModelView, Obj};
use super::{Options, RuleStatus, analyze, linq, parse_rules, severity_from_text};

pub(super) fn read(tmsl: &str) -> pbi_model::Model {
    pbi_tmsl::read_bim(tmsl)
        .unwrap_or_else(|e| panic!("bad test model: {e}"))
        .model
}

const MODEL: &str = r##"{
  "name": "M", "compatibilityLevel": 1500,
  "model": {
    "perspectives": [{"name": "Sales view", "tables": [{"name": "Sales", "measures": [{"name": "Total"}]}]}],
    "tables": [
      { "name": "Sales", "annotations": [{"name": "Rows", "value": "42"}],
        "columns": [
          {"name": "Amount", "dataType": "double", "sourceColumn": "Amount", "isHidden": true},
          {"name": "Key", "dataType": "int64", "sourceColumn": "Key", "summarizeBy": "none"},
          {"name": "Month Name", "dataType": "string", "sourceColumn": "M", "sortByColumn": "Month No"},
          {"name": "Month No", "dataType": "int64", "sourceColumn": "N"}
        ],
        "measures": [
          {"name": "Total", "expression": "SUM(Sales[Amount])", "formatString": "#,0"},
          {"name": "Twice", "expression": "VAR t = [Total] RETURN t * 2 + 'Sales'[Total]"},
          {"name": "Rows", "expression": "COUNTROWS(Sales)", "description": "row\u0001count"}
        ],
        "partitions": [{"name": "Sales", "source": {"type": "m", "expression": "let S = 1 in S"}}] },
      { "name": "Customer",
        "columns": [{"name": "Key", "dataType": "int64", "sourceColumn": "Key", "isKey": true}],
        "partitions": [{"name": "Customer", "source": {"type": "m", "expression": "x"}}] }
    ],
    "relationships": [
      {"name": "r1", "fromTable": "Sales", "fromColumn": "Key", "toTable": "Customer", "toColumn": "Key",
       "crossFilteringBehavior": "bothDirections"}
    ],
    "roles": [{"name": "R", "tablePermissions": [{"name": "Customer", "filterExpression": "Customer[Key] = 1",
               "metadataPermission": "none"}],
               "members": [{"memberName": "a@b.c"}]}]
  }
}"##;

fn model() -> pbi_model::Model {
    read(MODEL)
}

/// Evaluates `expr` on `o`.
fn eval(expr: &str, o: Obj) -> Result<V, String> {
    let m = model();
    let view = ModelView::new(&m);
    let mut i = Interp::new(&view);
    let ex = linq::parse(expr)?;
    i.eval_on(&ex, o)
}

fn is_true(expr: &str, o: Obj) -> bool {
    match eval(expr, o) {
        Ok(V::Bool(b)) => b,
        other => panic!("{expr}: {other:?}"),
    }
}

const AMOUNT: Obj = Obj::Column(0, 0);
const KEY: Obj = Obj::Column(0, 1);
const MONTH_NAME: Obj = Obj::Column(0, 2);
const TOTAL: Obj = Obj::Measure(0, 0);
const TWICE: Obj = Obj::Measure(0, 1);
const ROWS: Obj = Obj::Measure(0, 2);
const SALES: Obj = Obj::Table(0);
const CUSTOMER: Obj = Obj::Table(1);
const REL: Obj = Obj::Relationship(0);

#[test]
fn operators_literals_and_keywords() {
    for e in [
        "1 = 1",
        "1 == 1 and 2 <> 3",
        "true && !false",
        "not (1 > 2) or false",
        "2 * 3 - 1 = 5",
        "7 % 4 = 3 and 7 mod 4 = 3",
        "10 / 4 = 2.5",
        "-1 < 0",
        "\"a\" + 1 = \"a1\"",
        "\"a\" & \"b\" == \"ab\"",
        "'it''s' == \"it's\"",
        "\"say \"\"hi\"\"\".Length = 8",
        "(1 > 0 ? \"y\" : \"n\") == \"y\"",
        "iif(1 > 2, 1, 2) = 2",
        "null == null and (null ?? 3) = 3",
        "1L + 2.5m = 3.5",
    ] {
        assert!(is_true(e, AMOUNT), "{e}");
    }
}

#[test]
fn properties_enums_and_strings() {
    assert!(is_true(
        "DataType = \"Double\" and DataType == DataType.Double",
        AMOUNT
    ));
    assert!(is_true("DataType.ToString() = \"Double\"", AMOUNT));
    assert!(is_true(
        "IsHidden and not IsVisible and Table.Name = \"Sales\"",
        AMOUNT
    ));
    assert!(is_true(
        "SummarizeBy = \"Default\" and SummarizeBy <> AggregateFunction.None",
        AMOUNT
    ));
    assert!(is_true("SummarizeBy == AggregateFunction.None", KEY));
    assert!(is_true(
        "Name.ToUpper().Contains(\"MONTH\") and Name.StartsWith(\"Mon\") and Name.EndsWith(\"Name\")",
        MONTH_NAME
    ));
    assert!(is_true(
        "Name.IndexOf(\"name\", \"OrdinalIgnoreCase\") = 6 and Name.IndexOf(\"name\") = -1",
        MONTH_NAME
    ));
    assert!(is_true(
        "Name.Contains(\"name\", StringComparison.OrdinalIgnoreCase)",
        MONTH_NAME
    ));
    assert!(is_true(
        "Name.Substring(0,1) = \"M\" and Name.Replace(\" \", \"\") = \"MonthName\"",
        MONTH_NAME
    ));
    assert!(is_true(
        "\"  x \".Trim() = \"x\" and \"a,b\".Split(\",\").Count() = 2",
        MONTH_NAME
    ));
    assert!(is_true(
        "SortByColumn.Name = \"Month No\" and SortByColumn != null",
        MONTH_NAME
    ));
    assert!(is_true("SortByColumn == null", KEY));
    assert!(is_true(
        "string.IsNullOrWhitespace(Description) and String.IsNullOrEmpty(FormatString)",
        AMOUNT
    ));
    assert!(is_true(
        "ObjectTypeName = \"Data Column\" and DaxObjectFullName = \"'Sales'[Amount]\"",
        AMOUNT
    ));
    assert!(is_true(
        "DaxObjectName = \"[Total]\" and FormatString = \"#,0\"",
        TOTAL
    ));
    assert!(is_true("IsAvailableInMDX and IsKey == false", KEY));
    assert!(is_true("Columns.Any(IsKey == true)", CUSTOMER));
    assert!(is_true(
        "Convert.ToInt64(GetAnnotation(\"Rows\")) = 42 and Convert.ToInt64(GetAnnotation(\"Nope\")) = 0",
        SALES
    ));
    assert!(is_true(
        "HasAnnotation(\"Rows\") and GetAnnotation(\"Nope\") == null",
        SALES
    ));
    assert!(is_true(
        "Math.Max(Convert.ToDecimal(Columns.Count), 1) = 4",
        SALES
    ));
    assert!(is_true(
        "Name.IndexOf(char(32)) = 5 and Name.IndexOf(char(9)) = -1",
        MONTH_NAME
    ));
    assert!(is_true(
        "Description.ToCharArray().Any(char.IsControl(it) and !char.IsWhiteSpace(it))",
        ROWS
    ));
}

#[test]
fn collections_lambdas_and_scopes() {
    assert!(is_true(
        "Columns.Where(DataType = \"Int64\").Count() = 2",
        SALES
    ));
    assert!(is_true(
        "Columns.Count(c => c.DataType = \"Int64\") = 2",
        SALES
    ));
    assert!(is_true("Columns.All(Name.Length > 2)", SALES));
    assert!(is_true("Columns.Select(Name).Contains(\"Key\")", SALES));
    assert!(is_true(
        "Columns.First(IsHidden).Name = \"Amount\" and Columns.FirstOrDefault(Name = \"x\") == null",
        SALES
    ));
    assert!(is_true(
        "Columns[1].Name = \"Key\" and Columns[\"key\"].DataType = \"Int64\"",
        SALES
    ));
    assert!(is_true(
        "Partitions.Count = 1 and Partitions[0].Name = Name",
        SALES
    ));
    assert!(is_true(
        "Partitions[0].SourceType.ToString() = \"M\" and Partitions[0].Query.Contains(\"let\")",
        SALES
    ));
    // `outerIt` is the object before the lambda, `current` the rule's object.
    assert!(is_true(
        "Model.AllMeasures.Any(Name = \"Twice\" and it <> outerIt)",
        TOTAL
    ));
    assert!(is_true(
        "Model.Tables.Any(Columns.Any(Name == current.Name and Table.Name != current.Table.Name))",
        KEY
    ));
    assert!(is_true(
        "UsedInRelationships.Any(CrossFilteringBehavior == CrossFilteringBehavior.BothDirections and FromColumn.Name == current.Name)",
        KEY
    ));
    assert!(is_true(
        "UsedInSortBy.Any() and not UsedInHierarchies.Any() and not UsedInVariations.Any()",
        Obj::Column(0, 3)
    ));
    assert!(is_true(
        "FromCardinality == \"Many\" and ToCardinality.ToString() == \"One\" and FromColumn.DataType == ToColumn.DataType",
        REL
    ));
    assert!(is_true(
        "Model.Relationships.Where(CrossFilteringBehavior == CrossFilteringBehavior.BothDirections).Count() / Math.Max(Convert.ToDecimal(Model.Relationships.Count), 1) > 0.3",
        SALES
    ));
    assert!(is_true(
        "RowLevelSecurity.Any(it.Length > 0) and ObjectLevelSecurity.Any(it.ToString() == \"None\")",
        CUSTOMER
    ));
    assert!(is_true(
        "not RowLevelSecurity.Any(it <> null) and ObjectLevelSecurity.All(it.ToString() == \"Default\")",
        SALES
    ));
    assert!(is_true(
        "Model.Roles.Any(Members.Count() = 1 and RowLevelSecurity.Any(it.IndexOf(\"customer[key]\", \"OrdinalIgnoreCase\") >= 0))",
        SALES
    ));
    assert!(is_true("InPerspective[\"Sales view\"]", SALES));
    assert!(is_true("not InPerspective[\"Sales view\"]", CUSTOMER));
    assert!(is_true("InPerspective[\"Sales view\"]", TOTAL));
    assert!(is_true("not InPerspective[\"Sales view\"]", TWICE));
}

#[test]
fn dependencies_and_references() {
    // ReferencedBy enumerates referencing objects; DependsOn its Key/Value entries.
    assert!(is_true(
        "ReferencedBy.Count = 1 and ReferencedBy.AllMeasures.Count() = 2",
        AMOUNT
    ));
    assert!(is_true(
        "ReferencedBy.AllMeasures.Any(Name = \"Twice\")",
        AMOUNT
    ));
    assert!(is_true("ReferencedBy.Count = 0", TWICE));
    assert!(is_true(
        "DependsOn.Any(Key.ObjectType = \"Column\" and Value.All(FullyQualified))",
        TOTAL
    ));
    assert!(is_true(
        "DependsOn.Any(Key.ObjectType = \"Measure\" and Value.Any(FullyQualified))",
        TWICE
    ));
    assert!(is_true(
        "DependsOn.Any(Key.ObjectType = \"Measure\" and Value.Any(not FullyQualified))",
        TWICE
    ));
    assert!(is_true(
        "DependsOn.Count() = 1 and DependsOn.First().Value.Count() = 2",
        TWICE
    ));
    assert!(is_true("DependsOn.Any(Key.ObjectType = \"Table\")", ROWS));
    assert!(
        is_true("not DependsOn.Any(Key.Name = \"t\")", TWICE),
        "VAR names are not tables"
    );
}

#[test]
fn regular_expressions() {
    assert!(is_true(
        r#"RegEx.IsMatch(Expression, "(?i)sum\s*\(")"#,
        TOTAL
    ));
    assert!(!is_true(r#"RegEx.IsMatch(Expression, "sum\s*\(")"#, TOTAL));
    assert!(is_true(
        r#"RegEx.IsMatch(Expression, "sum", RegexOptions.IgnoreCase)"#,
        TOTAL
    ));
    assert!(is_true(
        r#"RegEx.IsMatch(Expression,"\)\s*\/(?!\/)(?!\*)") == false"#,
        TOTAL
    ));
    assert!(is_true(
        r#"RegEx.IsMatch(Expression,"[0-9]+\s*[-+]\s*(?i)DIVIDE\s*\(") == false"#,
        TOTAL
    ));
    assert!(is_true(
        r#"RegEx.IsMatch(Expression,"(?i)SUM\s*\(\s*\'*" + Table.Name + "\'*\[")"#,
        TOTAL
    ));
    // A pattern whose case matters before `(?i)` is refused, not guessed.
    let e = eval(r#"RegEx.IsMatch(Expression, "S(?i)UM")"#, TOTAL);
    assert!(e.is_err(), "{e:?}");
    // Unsupported syntax (lookbehind) is an error.
    assert!(eval(r#"RegEx.IsMatch(Expression, "(?<=a)b")"#, TOTAL).is_err());
}

#[test]
fn failures_are_errors_not_false() {
    for e in [
        "NoSuchProperty = 1",
        "Name = 1",
        "Name.Frobnicate()",
        "SortByColumn.Name = \"x\"",
        "1 / 0 = 1",
        "Columns.Any(1)",
        "outerIt = 1",
        "Name",
        "DataType > 2",
    ] {
        let o = if e.contains("Columns") { SALES } else { KEY };
        let r = eval(e, o);
        assert!(r.is_err() || !matches!(r, Ok(V::Bool(_))), "{e}: {r:?}");
    }
}

#[test]
fn parse_errors_and_bounds() {
    for e in [
        "", "(", "1 +", "a.", "\"open", "iif(1,2)", "new X()", "a ? b", "#",
    ] {
        assert!(linq::parse(e).is_err(), "{e}");
    }
    // Deep nesting and long operator chains are refused instead of overflowing the stack.
    assert!(linq::parse(&format!("{}1{}", "(".repeat(10_000), ")".repeat(10_000))).is_err());
    assert!(linq::parse(&"!".repeat(10_000)).is_err());
    assert!(linq::parse(&vec!["a"; 5_000].join(" or ")).is_err());
    assert!(linq::parse(&vec!["a"; 5_000].join(".")).is_err());
    assert!(linq::parse(&vec!["1"; 50].join(" or ")).is_ok());
    assert!(linq::parse(&"1+".repeat(30_000)).is_err());
}

#[test]
fn rule_file_reading_and_outcomes() {
    let file = r#"[
      {"ID": "T_FLOAT", "Name": "Float", "Category": "Perf", "Severity": 2,
       "Scope": "DataColumn, CalculatedColumn", "Expression": "DataType = \"Double\"",
       "FixExpression": "DataType = DataType.Decimal", "CompatibilityLevel": 1200},
      {"ID": "T_PARTIAL", "Severity": 1, "Scope": "DataColumn", "Expression": "SortByColumn.Name = \"Month No\""},
      {"ID": "T_BAD_SYNTAX", "Severity": 3, "Scope": "Measure", "Expression": "Name ="},
      {"ID": "T_SCOPE", "Severity": 1, "Scope": "Variation", "Expression": "true"},
      {"ID": "T_MIXED_SCOPE", "Severity": 1, "Scope": "Model, Variation", "Expression": "true"},
      {"ID": "T_FUTURE", "Severity": 1, "Scope": "Model", "Expression": "true", "CompatibilityLevel": 1600},
      {"id": "t_lower_keys", "severity": "warning", "scope": "Measure", "expression": "IsHidden"},
      {"Name": "no id"},
      42
    ]"#;
    let set = parse_rules(file, "mine.json").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(set.rules.len(), 7);
    assert_eq!(set.invalid.len(), 2);
    assert_eq!(
        set.rules[0].fix_expression.as_deref(),
        Some("DataType = DataType.Decimal")
    );
    assert_eq!(set.rules[6].severity, 2);
    let m = model();
    let a = analyze(&m, &set.rules, &Options::default());
    let status = |id: &str| {
        a.rules
            .iter()
            .find(|r| r.rule_id == id)
            .map(|r| (r.status, r.reason.clone().unwrap_or_default()))
            .unwrap_or_else(|| panic!("{id}"))
    };
    assert_eq!(status("T_FLOAT").0, RuleStatus::Evaluated);
    assert!(
        a.findings
            .iter()
            .any(|f| f.rule_id == "T_FLOAT" && f.object == "'Sales'[Amount]")
    );
    let (s, why) = status("T_PARTIAL");
    assert_eq!(s, RuleStatus::Partial, "{why}");
    assert!(why.contains("null"), "{why}");
    assert!(
        a.findings
            .iter()
            .any(|f| f.rule_id == "T_PARTIAL" && f.object == "'Sales'[Month Name]")
    );
    assert_eq!(status("T_BAD_SYNTAX").0, RuleStatus::Unsupported);
    assert_eq!(status("T_SCOPE").0, RuleStatus::Unsupported);
    assert_eq!(status("T_MIXED_SCOPE").0, RuleStatus::Partial);
    assert_eq!(status("T_FUTURE").0, RuleStatus::Skipped);
    assert_eq!(status("t_lower_keys").0, RuleStatus::Evaluated);
    assert!(a.rules.iter().all(|r| r.source == "mine.json"));

    assert!(parse_rules("{}", "x").is_err());
    assert!(parse_rules("not json", "x").is_err());
    assert!(parse_rules("\u{feff}{\"rules\": []}", "x").is_ok_and(|s| s.rules.is_empty()));
    assert_eq!(severity_from_text("High"), Some(3));
    assert_eq!(severity_from_text("9"), None);
}

#[test]
fn step_budget_stops_runaway_rules() {
    // Nested quantifiers over every column, many times: bounded by the step budget.
    let m = big_model();
    let rule = r#"[{"ID": "HEAVY", "Severity": 1, "Scope": "DataColumn",
       "Expression": "Model.AllColumns.Any(Model.AllColumns.Any(Model.AllColumns.Any(Name = \"none\")))"}]"#;
    let set = parse_rules(rule, "heavy").unwrap_or_else(|e| panic!("{e}"));
    let a = analyze(&m, &set.rules, &Options::default());
    let r = &a.rules[0];
    assert_eq!(r.status, RuleStatus::Unsupported, "{:?}", r.reason);
    assert!(r.reason.as_deref().is_some_and(|w| w.contains("steps")));
}

/// Runs `f` on a thread with the stack `analyze` gives its own thread.
fn on_stack<T: Send>(size: usize, f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(size)
            .spawn_scoped(s, f)
            .unwrap_or_else(|e| panic!("{e}"))
            .join()
            .unwrap_or_else(|p| std::panic::resume_unwind(p))
    })
}

/// The status and reason of one rule run over `m`.
fn outcome(m: &pbi_model::Model, scope: &str, expression: String) -> (RuleStatus, String) {
    let rule = super::Rule {
        id: "T".into(),
        name: "T".into(),
        category: "Test".into(),
        description: String::new(),
        severity: 2,
        scope: scope.into(),
        expression,
        fix_expression: None,
        compatibility_level: None,
        source: "test".into(),
    };
    let a = analyze(m, &[rule], &Options::default());
    let r = &a.rules[0];
    (r.status, r.reason.clone().unwrap_or_default())
}

/// `Model.AllColumns.Any(c => inner)`.
fn any_column(inner: linq::Ex) -> linq::Ex {
    match linq::parse("Model.AllColumns.Any(c => true)") {
        Ok(linq::Ex::Call(target, name, mut args)) => {
            if let Some(linq::Ex::Lambda(_, body)) = args.first_mut() {
                **body = inner;
            }
            linq::Ex::Call(target, name, args)
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn deep_trees_are_refused_at_every_precedence() {
    // Each precedence level and each pair of parentheses used to start a new depth budget, so
    // this tree, about 1,750 levels tall, parsed and then overflowed the stack in evaluation.
    let mut deep = format!("Name{}", ".Length".repeat(250));
    for op in [" * 1", " + 1", " = 1", " and true", " or true", " ?? 1"] {
        deep.push_str(&op.repeat(250));
    }
    // Parentheses add no budget: 35 nested groups of 8 operators are 281 levels tall.
    let groups = |n: usize| {
        (0..n).fold("1".to_string(), |e, _| {
            format!("({e} * 1 / 1 % 9 + 0 - 0 > -1 = true != false)")
        })
    };
    for e in [deep, groups(35)] {
        let err = linq::parse(&e).expect_err("too tall");
        assert!(err.contains("nested deeper than 256"), "{err}");
        let (status, why) = outcome(&model(), "Measure", e);
        assert_eq!(status, RuleStatus::Unsupported, "{why}");
        assert!(why.contains("cannot be read"), "{why}");
    }
    assert!(linq::parse(&groups(31)).is_ok());

    // The tallest trees accepted still evaluate, through `analyze`.
    let tall = format!(
        "Name.Length{}{}{} > -1{}{}",
        " * 1".repeat(60),
        " + 0".repeat(60),
        " - 0".repeat(60),
        " = true".repeat(60),
        " and true".repeat(10)
    );
    let (status, why) = outcome(&model(), "Measure", tall);
    assert_eq!(status, RuleStatus::Evaluated, "{why}");

    // A tree built without the parser stops at the evaluation depth limit, through lambdas too.
    let not_chain = (0..300).fold(linq::Ex::Bool(true), |e, _| {
        linq::Ex::Unary(linq::UnOp::Not, Box::new(e))
    });
    let any_chain = (0..300).fold(linq::Ex::Bool(true), |e, _| any_column(e));
    for ex in [not_chain, any_chain] {
        let err = on_stack(super::ANALYSIS_STACK, || {
            let m = model();
            let view = ModelView::new(&m);
            Interp::new(&view)
                .eval_on(&ex, TOTAL)
                .expect_err("too deep")
        });
        assert!(err.contains("nested deeper than 256"), "{err}");
    }
}

#[test]
fn tallest_trees_fit_a_quarter_of_the_analysis_stack() {
    // About 2.2 MiB of the 16 MiB in a debug build: a frame growing fourfold aborts this test.
    let mut lambdas = format!("c38.Name{}.Length > 0", ".ToUpper()".repeat(174));
    for i in (0..39).rev() {
        lambdas = format!("Model.AllColumns.Any(c{i} => {lambdas})");
    }
    let shapes = [
        format!("1{} > 0", " + 1".repeat(253)),
        format!("{}true", "!".repeat(254)),
        format!("Name{}.Length > 0", ".ToUpper()".repeat(252)),
        format!(
            "Model.AllColumns{}.Count() > 0",
            ".Where(c => true)".repeat(250)
        ),
        format!("(null{} ?? 1) > 0", " ?? null".repeat(253)),
        lambdas,
    ];
    on_stack(super::ANALYSIS_STACK / 4, || {
        for e in shapes {
            assert!(is_true(&e, TOTAL), "{}", &e[..40]);
        }
    });
}

#[test]
fn string_and_list_growth_is_capped() {
    let replaced = |n: usize| format!("\"a\"{}", ".Replace(\"a\", \"aaaaaaaaaaaaaaaa\")".repeat(n));
    // 16^5 bytes is exactly the 1 MiB limit; one more Replace is refused before it is built.
    assert!(matches!(
        eval(&format!("{}.Length", replaced(5)), TOTAL),
        Ok(V::Num(n)) if n == 1_048_576.0
    ));
    for e in [
        format!("{}.Length", replaced(10)),
        format!("({} + \"a\").Length", replaced(5)),
        format!("String.Concat({0}, {0}).Length", replaced(5)),
        format!(
            "\"a\".Split(\",\"){}.Count()",
            ".Select(a => a + a)".repeat(24)
        ),
    ] {
        let err = eval(&e, TOTAL).expect_err("too long");
        assert!(err.contains("MiB limit"), "{e}: {err}");
    }
    // 1 MiB of separators would split into a million strings.
    let commas = format!(
        "{}.Replace(\"a\", \",,,,,,,,,,,,,,,,\").Split(\",\").Count()",
        replaced(4)
    );
    let err = eval(&commas, TOTAL).expect_err("too many");
    assert!(err.contains("262144 element limit"), "{err}");

    // Through `analyze`: the rule is unsupported with the reason, not a crash.
    let (status, why) = outcome(&model(), "Measure", format!("{}.Length > 0", replaced(8)));
    assert_eq!(status, RuleStatus::Unsupported, "{why}");
    assert!(why.contains("1 MiB limit"), "{why}");
}

#[test]
fn byte_budget_stops_rules_that_materialize_too_much() {
    let mut tables = Vec::new();
    for t in 0..20 {
        let cols: Vec<String> = (0..20)
            .map(|c| format!(r#"{{"name": "C{c}", "dataType": "int64", "sourceColumn": "C{c}"}}"#))
            .collect();
        tables.push(format!(
            r#"{{"name": "T{t}", "columns": [{}]}}"#,
            cols.join(",")
        ));
    }
    let m = read(&format!(
        r#"{{"name": "Big", "model": {{"tables": [{}]}}}}"#,
        tables.join(",")
    ));
    let mib = format!("\"a\"{}", ".Replace(\"a\", \"aaaaaaaaaaaaaaaa\")".repeat(5));
    // One object: 400 strings of 1 MiB each are over the per-object limit.
    let (status, why) = outcome(
        &m,
        "Model",
        format!("Model.AllColumns.Select(c => {mib}).Count() > 0"),
    );
    assert_eq!(status, RuleStatus::Unsupported, "{why}");
    assert!(why.contains("evaluation materializes more than"), "{why}");
    // Every object within its limit, the rule over its own: the rest are not evaluated.
    let (status, why) = outcome(&m, "DataColumn", format!("{mib} != null"));
    assert_eq!(status, RuleStatus::Partial, "{why}");
    assert!(why.contains("rule materializes more than"), "{why}");
}

/// A model with 20 tables of 20 columns.
fn big_model() -> pbi_model::Model {
    let mut tables = Vec::new();
    for t in 0..20 {
        let cols: Vec<String> = (0..20)
            .map(|c| format!(r#"{{"name": "C{c}", "dataType": "int64", "sourceColumn": "C{c}"}}"#))
            .collect();
        tables.push(format!(
            r#"{{"name": "T{t}", "columns": [{}]}}"#,
            cols.join(",")
        ));
    }
    read(&format!(
        r#"{{"name": "Big", "model": {{"tables": [{}]}}}}"#,
        tables.join(",")
    ))
}

/// Asserts that `expr`, over `scope` of `m`, is not evaluated because of the step budget, in
/// well under the time the unbounded work would take.
fn stops_on_steps(m: &pbi_model::Model, scope: &str, expr: String) {
    let start = std::time::Instant::now();
    let (status, why) = outcome(m, scope, expr);
    let elapsed = start.elapsed();
    assert_ne!(status, RuleStatus::Evaluated, "{why}");
    assert!(why.contains("more steps than allowed"), "{why}");
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "{elapsed:?}: {why}"
    );
}

/// `"a"` repeated `16^n` times.
fn a_times_16_pow(n: usize) -> String {
    format!("\"a\"{}", ".Replace(\"a\", \"aaaaaaaaaaaaaaaa\")".repeat(n))
}

#[test]
fn regular_expressions_share_the_step_budget() {
    // One match of 4,096 characters against `a{30}b` takes about 130,000 steps: it fits the
    // budget of one object. Each call used to get a fresh budget of its own, uncounted, so a
    // rule could run any number of them.
    let one = format!("not RegEx.IsMatch({}, \"a{{30}}b\")", a_times_16_pow(3));
    let (status, why) = outcome(&model(), "Measure", one);
    assert_eq!(status, RuleStatus::Evaluated, "{why}");
    let looped = format!(
        "not Model.AllColumns.Any(c => RegEx.IsMatch({}, \"a{{30}}b\"))",
        a_times_16_pow(3)
    );
    stops_on_steps(&model(), "Measure", looped);
    // One match too long for the budget left stops on its own.
    stops_on_steps(
        &model(),
        "Measure",
        format!("RegEx.IsMatch({}, \"a{{1000}}b\")", a_times_16_pow(4)),
    );
}

#[test]
fn large_regex_classes_stay_cheap() {
    // 17,000 distinct characters in a class, against 16,384 characters, in a loop: each class
    // test scanned every item (about 280 million comparisons a call). Now a binary search.
    let class: String = (0..17_000)
        .filter_map(|i| char::from_u32(0x4e00 + 2 * i))
        .collect();
    let input = format!("{}.Replace(\"a\", \"aaaa\")", a_times_16_pow(3));
    let one = format!("not RegEx.IsMatch({input}, \"[{class}]\")");
    let (status, why) = outcome(&model(), "Measure", one);
    assert_eq!(status, RuleStatus::Evaluated, "{why}");
    stops_on_steps(
        &model(),
        "Measure",
        format!(
            "Model.AllColumns.Any(c => Model.AllColumns.Any(d => RegEx.IsMatch({input}, \"[{class}]\")))"
        ),
    );
    // A pattern over the size limits is refused; the reason quotes only its start.
    let long = format!(
        "\"bbbbbbbb\"{}",
        ".Replace(\"b\", \"bbbbbbbbbbbbbbbb\")".repeat(3)
    );
    let (status, why) = outcome(&model(), "Measure", format!("RegEx.IsMatch(\"b\", {long})"));
    assert_eq!(status, RuleStatus::Unsupported, "{why}");
    assert!(why.contains("size limits") && why.len() < 400, "{why}");
}

#[test]
fn distinct_is_linear() {
    // 30,000 numbers: 59,999 tokens, all distinct. Compared pairwise, 1.8 billion comparisons.
    let long = |columns: usize| {
        let expression = vec!["1"; 30_000].join("+");
        let columns: Vec<String> = (0..columns)
            .map(|c| format!(r#"{{"name": "C{c}", "dataType": "int64", "sourceColumn": "C{c}"}}"#))
            .collect();
        read(&format!(
            r#"{{"name": "M", "model": {{"tables": [{{"name": "T", "columns": [{}],
                "measures": [{{"name": "Long", "expression": "{expression}"}}]}}]}}}}"#,
            columns.join(",")
        ))
    };
    let start = std::time::Instant::now();
    let set = parse_rules(
        r#"[{"ID": "D", "Severity": 1, "Scope": "Measure",
             "Expression": "Tokenize().Distinct().Count() > 59000"}]"#,
        "t",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let a = analyze(&long(1), &set.rules, &Options::default());
    assert_eq!(
        a.rules[0].status,
        RuleStatus::Evaluated,
        "{:?}",
        a.rules[0].reason
    );
    assert_eq!(a.findings.len(), 1);
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
    // Each walk counts: in a loop, the rule stops on the step budget.
    stops_on_steps(
        &long(10),
        "Measure",
        "Model.AllColumns.Any(c => current.Tokenize().Distinct().Count() < 0)".into(),
    );
}

#[test]
fn trimming_a_character_set_is_linear() {
    // 1 MiB of `a` trimmed of a set of 65,537 characters ending in `a`: a set search per
    // character used to scan the set (69 billion comparisons).
    let chars = format!(
        "\"b\"{} + \"a\"",
        ".Replace(\"b\", \"bbbbbbbbbbbbbbbb\")".repeat(4)
    );
    let one = format!("{}.Trim({chars}).Length == 0", a_times_16_pow(5));
    let start = std::time::Instant::now();
    let (status, why) = outcome(&model(), "Model", one);
    assert_eq!(status, RuleStatus::Evaluated, "{why}");
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
    assert!(is_true(
        "\"xxabcxx\".Trim(\"x\") == \"abc\" and \"xxabc\".TrimStart(\"xa\") == \"bc\" and \"abcxx\".TrimEnd(\"cx\") == \"ab\" and \"  a \".Trim() == \"a\"",
        TOTAL
    ));
    stops_on_steps(
        &model(),
        "Model",
        format!(
            "Model.AllColumns.Any(c => {}.TrimEnd({chars}).Length > 0)",
            a_times_16_pow(5)
        ),
    );
}

#[test]
fn cancelling_stops_the_analysis() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let m = big_model();
    let heavy = r#"{"ID": "HEAVY_N", "Severity": 1, "Scope": "DataColumn",
       "Expression": "Model.AllColumns.Any(Model.AllColumns.Any(Model.AllColumns.Any(Name = \"none\")))"}"#;
    let rules: Vec<String> = (0..100)
        .map(|i| heavy.replace("HEAVY_N", &format!("HEAVY_{i}")))
        .collect();
    let set =
        parse_rules(&format!("[{}]", rules.join(",")), "heavy").unwrap_or_else(|e| panic!("{e}"));

    // Cancelled before it starts: no rule runs.
    let opts = Options {
        cancel: Some(Arc::new(AtomicBool::new(true))),
        ..Options::default()
    };
    let a = analyze(&m, &set.rules, &opts);
    assert!(a.cancelled);
    assert!(a.rules.is_empty());

    // Cancelled while a rule runs: that rule stops at its next step, the others do not run.
    let flag = Arc::new(AtomicBool::new(false));
    let opts = Options {
        cancel: Some(flag.clone()),
        ..Options::default()
    };
    let start = std::time::Instant::now();
    let a = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            flag.store(true, Ordering::Relaxed);
        });
        analyze(&m, &set.rules, &opts)
    });
    assert!(a.cancelled);
    assert!(a.rules.len() < 100, "{} rules ran", a.rules.len());
    // The rule that was running says so (each one takes far longer than the gap between two).
    let last = a.rules.last().unwrap_or_else(|| panic!("no rule ran"));
    assert_ne!(last.status, RuleStatus::Evaluated);
    assert!(
        last.reason
            .as_deref()
            .is_some_and(|r| r.contains("cancelled")),
        "{:?}",
        last.reason
    );
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
    // Serialized only when set.
    let json = serde_json::to_value(&a).unwrap_or_default();
    assert_eq!(json["cancelled"], true);
    let done = analyze(&m, &[], &Options::default());
    let json = serde_json::to_value(&done).unwrap_or_default();
    assert!(json.get("cancelled").is_none());
}

#[test]
fn distinct_with_enumeration_values_is_linear() {
    // 2,000 descriptions of 400 bytes, differing only at the end, and one enumeration value.
    // An enumeration value used to make Distinct compare pairwise (2 million comparisons, each
    // reading up to 400 bytes for one step); now everything is hashed, reading each string once.
    let columns: Vec<String> = (0..2_000)
        .map(|c| {
            format!(
                r#"{{"name": "C{c}", "dataType": "string", "sourceColumn": "C{c}",
                    "description": "{}{c}"}}"#,
                "x".repeat(400)
            )
        })
        .collect();
    let m = read(&format!(
        r#"{{"name": "M", "model": {{"tables": [{{"name": "T", "columns": [{}]}}]}}}}"#,
        columns.join(",")
    ));
    let list =
        "Model.AllColumns.Select(c => iif(c.Name == \"C0\", DataType.String, c.Description))";
    let start = std::time::Instant::now();
    let (status, why) = outcome(&m, "Model", format!("{list}.Distinct().Count() == 2000"));
    assert_eq!(status, RuleStatus::Evaluated, "{why}");
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
    // The text read counts: in a loop, the rule stops on the step budget.
    stops_on_steps(
        &m,
        "Model",
        format!("Model.AllColumns.Any(d => {list}.Distinct().Count() < 0)"),
    );
}

#[test]
fn distinct_keeps_the_equality_of_strings_and_enumeration_values() {
    let count = |list: &str, n: usize| {
        let expr = format!("{list}.Distinct().Count() == {n}");
        assert!(is_true(&expr, TOTAL), "{expr}");
    };
    // Strings compare exactly with strings, ignoring case with enumeration values.
    count("\"x,X,y,x\".Split(\",\")", 3);
    count(
        "\"string,STRING,x,String\".Split(\",\").Select(s => iif(s == \"x\", DataType.String, s))",
        3,
    );
    count(
        "\"x,string,STRING,y\".Split(\",\").Select(s => iif(s == \"x\", DataType.String, s))",
        2,
    );
    count(
        "\"a,b\".Split(\",\").Select(s => iif(s == \"a\", DataType.String, DataType.string))",
        1,
    );
    // An ambiguous token type equals both of its resolved forms, which differ from each other.
    let types = |a: &str, b: &str, c: &str| {
        format!(
            "\"a,b,c\".Split(\",\").Select(s => iif(s == \"a\", {a}, iif(s == \"b\", {b}, {c})))"
        )
    };
    count(&types("COLUMN_OR_MEASURE", "COLUMN", "MEASURE"), 1);
    count(&types("COLUMN", "MEASURE", "COLUMN_OR_MEASURE"), 2);
    count(&types("TABLE", "TABLE_OR_VARIABLE", "VARIABLE"), 2);
    count(&types("TABLE", "COLUMN", "TABLE_OR_VARIABLE"), 2);
    assert!(is_true(
        "\"a,b\".Split(\",\").Select(s => iif(s == \"a\", COLUMN, MEASURE)).Contains(COLUMN_OR_MEASURE)",
        TOTAL
    ));
}

#[test]
fn the_regex_cache_is_capped_in_bytes() {
    // 40 distinct classes of 100,000 characters: each pattern (400 KB) and its compiled form
    // (800 KB) stay cached. The cache was capped only by entry count, so it kept all of them.
    let m = model();
    let view = ModelView::new(&m);
    let mut i = Interp::new(&view);
    for n in 0..40u32 {
        let class: String = (0..100_000)
            .filter_map(|k| char::from_u32(0x1_0000 + 2 * n + 4 * k))
            .collect();
        let ex = linq::parse(&format!("RegEx.IsMatch(\"x\", \"[{class}]\")"))
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(matches!(i.eval_on(&ex, TOTAL), Ok(V::Bool(false))));
        assert!(i.regex_cache_bytes() > 0);
        assert!(
            i.regex_cache_bytes() <= 32 << 20,
            "{} bytes after {n}",
            i.regex_cache_bytes()
        );
    }
}
