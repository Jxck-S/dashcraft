//! Differential tests: every query is evaluated with the fast paths and with
//! the general path only, on randomized small models (case variants of text
//! keys, BLANKs, unmatched keys and blank rows, duplicate one-side keys,
//! single and bidirectional relationships, a snowflake chain, a
//! disconnected table), and the results (values, types, errors) must be
//! identical.

use std::fmt::Write as _;
use std::sync::Arc;

use arrow::array::{
    ArrayRef, BooleanArray, Decimal128Array, Float64Array, Int64Array, StringArray,
    TimestampMicrosecondArray,
};
use arrow::record_batch::RecordBatch;
use pbi_engine::{Engine, EngineSnapshot};
use pbi_model::{
    CalculationGroup, CalculationItem, Column, ColumnRef, CrossFilter, DataType, Measure, Model,
    Relationship, Table,
};

use crate::eval::EvalOptions;
use crate::eval::compared::compared;
use crate::eval::interp::{Interp, Val, parse};

/// Deterministic xorshift64* generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())].clone()
    }
}

struct Fixture {
    snapshot: Arc<EngineSnapshot>,
    model: Model,
}

fn table(name: &str, columns: &[(&str, DataType)], measures: &[(&str, &str)]) -> Table {
    let mut t = Table::new(name);
    for (c, dt) in columns {
        t.columns.push(Column::data(*c, dt.clone()));
    }
    for (m, e) in measures {
        t.measures.push(Measure::new(*m, *e));
    }
    t
}

fn rel(from: (&str, &str), to: (&str, &str), both: bool, active: bool) -> Relationship {
    let mut r = Relationship::new(
        format!("{}_{}", from.0, to.0),
        ColumnRef::new(from.0, from.1),
        ColumnRef::new(to.0, to.1),
    );
    if both {
        r.cross_filtering_behavior = CrossFilter::BothDirections;
    }
    r.is_active = active;
    r
}

fn text_col(rng: &mut Rng, rows: usize, pool: &[Option<&str>]) -> ArrayRef {
    Arc::new(StringArray::from(
        (0..rows).map(|_| rng.pick(pool)).collect::<Vec<_>>(),
    ))
}

fn int_col(rng: &mut Rng, rows: usize, pool: &[Option<i64>]) -> ArrayRef {
    Arc::new(Int64Array::from(
        (0..rows).map(|_| rng.pick(pool)).collect::<Vec<_>>(),
    ))
}

fn batch(columns: Vec<(&str, ArrayRef)>) -> RecordBatch {
    RecordBatch::try_from_iter(columns).unwrap()
}

fn random_fixture(seed: u64) -> Fixture {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let fact_measures = [
        ("S", "SUM(Fact[N])"),
        ("SX", "SUM(Fact[X])"),
        ("Cnt", "COUNTROWS(Fact)"),
        ("CntBare", "COUNTROWS()"),
        ("Chain", "[S]"),
        ("Chain2", "([Chain])"),
        ("DC", "DISTINCTCOUNT(Fact[Cat])"),
        ("Avg", "AVERAGE([N])"),
        ("Ratio", "DIVIDE([S], [Cnt])"),
        ("Calc", "CALCULATE(SUM(Fact[N]), Dim1[Color] = \"red\")"),
        ("Loop", "[Loop2]"),
        ("Loop2", "[Loop]"),
        (
            "Groups",
            "COUNTROWS(SUMMARIZECOLUMNS(Fact[Cat], Dim3[Zone], \"v\", [S]))",
        ),
    ];
    let mut model = Model {
        tables: vec![
            table(
                "Fact",
                &[
                    ("Id", DataType::Int64),
                    ("K1", DataType::String),
                    ("K2", DataType::Int64),
                    ("Cat", DataType::String),
                    ("N", DataType::Int64),
                    ("X", DataType::Double),
                    ("D", DataType::Decimal),
                    ("B", DataType::Boolean),
                    ("Dt", DataType::DateTime),
                ],
                &fact_measures,
            ),
            table(
                "Dim1",
                &[
                    ("K1", DataType::String),
                    ("Color", DataType::String),
                    ("Size", DataType::Int64),
                ],
                &[("DimRows", "COUNTROWS(Dim1)"), ("Qty", "SUM(Fact[N])")],
            ),
            table(
                "Dim2",
                &[
                    ("K2", DataType::Int64),
                    ("Region", DataType::String),
                    ("K3", DataType::String),
                ],
                &[],
            ),
            table(
                "Dim3",
                &[("K3", DataType::String), ("Zone", DataType::String)],
                &[],
            ),
            table(
                "Fact2",
                &[("K1", DataType::String), ("M", DataType::Int64)],
                &[],
            ),
            table("Other", &[("Z", DataType::String)], &[]),
        ],
        relationships: vec![
            rel(("Fact", "K1"), ("Dim1", "K1"), rng.chance(30), true),
            rel(("Fact", "K2"), ("Dim2", "K2"), rng.chance(30), true),
            rel(("Dim2", "K3"), ("Dim3", "K3"), rng.chance(30), true),
            rel(("Fact2", "K1"), ("Dim1", "K1"), rng.chance(50), true),
            rel(("Fact", "Cat"), ("Other", "Z"), false, false),
        ],
        ..Model::default()
    };

    if seed.is_multiple_of(3) {
        model.tables[0].data_category = Some("Time".into());
    }
    let mut calc = table("Calc", &[("Item", DataType::String)], &[]);
    calc.calculation_group = Some(Box::new(CalculationGroup {
        calculation_items: vec![
            CalculationItem::new("Double", "SELECTEDMEASURE() * 2"),
            CalculationItem::new("Red", "CALCULATE(SELECTEDMEASURE(), Dim1[Color] = \"red\")"),
            CalculationItem::new("Same", "SELECTEDMEASURE()"),
        ],
        ..CalculationGroup::default()
    }));
    model.tables.push(calc);

    let fact_rows = rng.below(60);
    let unmatched = rng.chance(60);
    let k1_pool: Vec<Option<&str>> = if unmatched {
        vec![
            Some("k0"),
            Some("K1"),
            Some("k2"),
            Some("K3"),
            Some("zz"),
            None,
        ]
    } else {
        vec![Some("k0"), Some("K1"), Some("k2"), Some("K3")]
    };
    let k2_pool: Vec<Option<i64>> = if unmatched {
        vec![Some(0), Some(1), Some(2), Some(99), None]
    } else {
        vec![Some(0), Some(1), Some(2)]
    };
    let ids: Vec<i64> = (0..fact_rows as i64).map(|i| i * 7 % 101).collect();
    let xs = [
        Some(0.1),
        Some(0.2),
        Some(0.3),
        Some(-0.0),
        Some(0.0),
        Some(1e16),
        Some(2.5),
        Some(-7.25),
        None,
    ];
    let decimals = [Some(12_345i128), Some(-5_000), Some(1), None];
    let dates = [
        Some(1_700_000_000_000_000i64),
        Some(1_700_086_400_000_000),
        Some(1_600_000_000_000_000),
        None,
    ];
    let fact = batch(vec![
        ("Id", Arc::new(Int64Array::from(ids)) as ArrayRef),
        ("K1", text_col(&mut rng, fact_rows, &k1_pool)),
        ("K2", int_col(&mut rng, fact_rows, &k2_pool)),
        (
            "Cat",
            text_col(
                &mut rng,
                fact_rows,
                &[
                    Some("a"),
                    Some("A"),
                    Some("b"),
                    Some("B"),
                    Some("c"),
                    Some(""),
                    None,
                ],
            ),
        ),
        (
            "N",
            int_col(
                &mut rng,
                fact_rows,
                &[Some(-3), Some(0), Some(1), Some(2), Some(5), Some(6), None],
            ),
        ),
        (
            "X",
            Arc::new(Float64Array::from(
                (0..fact_rows).map(|_| rng.pick(&xs)).collect::<Vec<_>>(),
            )),
        ),
        (
            "D",
            Arc::new(
                Decimal128Array::from(
                    (0..fact_rows)
                        .map(|_| rng.pick(&decimals))
                        .collect::<Vec<_>>(),
                )
                .with_precision_and_scale(19, 4)
                .unwrap(),
            ),
        ),
        (
            "B",
            Arc::new(BooleanArray::from(
                (0..fact_rows)
                    .map(|_| rng.pick(&[Some(true), Some(false), None]))
                    .collect::<Vec<_>>(),
            )),
        ),
        (
            "Dt",
            Arc::new(TimestampMicrosecondArray::from(
                (0..fact_rows).map(|_| rng.pick(&dates)).collect::<Vec<_>>(),
            )),
        ),
    ]);

    let mut dim1_keys: Vec<Option<&str>> = vec![Some("K0"), Some("k1"), Some("K2")];
    if rng.chance(70) {
        dim1_keys.push(Some("k3"));
    }
    if rng.chance(25) {
        dim1_keys.push(Some("k0"));
    }
    if rng.chance(20) {
        dim1_keys.push(None);
    }
    let d1 = dim1_keys.len();
    let dim1 = batch(vec![
        ("K1", Arc::new(StringArray::from(dim1_keys)) as ArrayRef),
        (
            "Color",
            text_col(
                &mut rng,
                d1,
                &[Some("red"), Some("Red"), Some("blue"), Some(""), None],
            ),
        ),
        (
            "Size",
            int_col(&mut rng, d1, &[Some(1), Some(2), Some(3), None]),
        ),
    ]);
    let dim2_keys: Vec<i64> = if rng.chance(80) {
        vec![0, 1, 2]
    } else {
        vec![0, 2]
    };
    let d2 = dim2_keys.len();
    let dim2 = batch(vec![
        ("K2", Arc::new(Int64Array::from(dim2_keys)) as ArrayRef),
        (
            "Region",
            text_col(&mut rng, d2, &[Some("n"), Some("N"), Some("s"), None]),
        ),
        (
            "K3",
            text_col(&mut rng, d2, &[Some("x"), Some("y"), Some("q"), None]),
        ),
    ]);
    let dim3 = batch(vec![
        (
            "K3",
            Arc::new(StringArray::from(vec![Some("x"), Some("Y"), Some("z")])) as ArrayRef,
        ),
        (
            "Zone",
            text_col(&mut rng, 3, &[Some("z1"), Some("z2"), None]),
        ),
    ]);
    let f2 = rng.below(8);
    let fact2 = batch(vec![
        (
            "K1",
            text_col(&mut rng, f2, &[Some("k0"), Some("k1"), Some("zz")]),
        ),
        ("M", int_col(&mut rng, f2, &[Some(1), Some(2), None])),
    ]);
    let other = batch(vec![(
        "Z",
        Arc::new(StringArray::from(vec![Some("a"), Some("b"), None])) as ArrayRef,
    )]);
    let mut engine = Engine::new(&model);
    engine
        .load_tables([
            ("Fact".to_owned(), fact),
            ("Dim1".to_owned(), dim1),
            ("Dim2".to_owned(), dim2),
            ("Dim3".to_owned(), dim3),
            ("Fact2".to_owned(), fact2),
            ("Other".to_owned(), other),
            (
                "Calc".to_owned(),
                batch(vec![(
                    "Item",
                    Arc::new(StringArray::from(vec!["Double", "Red", "Same"])) as ArrayRef,
                )]),
            ),
        ])
        .unwrap();
    Fixture {
        snapshot: engine.snapshot(),
        model,
    }
}

/// Result (or error) of `src` as text, and the number of fast-path hits.
fn run(fx: &Fixture, src: &str, fast: bool) -> (String, usize) {
    let opts = EvalOptions {
        general_only: !fast,
        ..EvalOptions::default()
    };
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn_scoped(scope, || {
                let interp = Interp::with_options(&fx.snapshot, &fx.model, &opts);
                let text = match parse(src).and_then(|e| interp.eval(&opts.env(), &e)) {
                    Ok(Val::Scalar(v)) => format!("{v:?}"),
                    Ok(Val::Table(t)) => {
                        let mut out = String::new();
                        for c in t.columns() {
                            let _ = write!(out, "{} ", c.qualified_name());
                        }
                        for row in t.rows() {
                            let _ = write!(out, "\n{row:?}");
                        }
                        out
                    }
                    Err(e) => format!("ERROR {e}"),
                };
                (text, interp.fast_path_hits.get())
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

/// Evaluates `src` both ways; returns the fast-path hits.
fn check(fx: &Fixture, seed: u64, src: &str) -> usize {
    let (fast, hits) = run(fx, src, true);
    let (general, general_hits) = run(fx, src, false);
    assert_eq!(general_hits, 0);
    assert_eq!(
        fast, general,
        "seed {seed}: fast and general paths differ for\n{src}"
    );
    hits
}

const GROUPS: &[&str] = &[
    "Fact[Cat]",
    "Fact[Cat], Fact[B]",
    "Fact[N]",
    "Dim1[Color]",
    "Dim1[Color], Fact[Cat]",
    "Dim2[Region], Dim1[Color]",
    "Dim3[Zone]",
    "Dim3[Zone], Dim1[Size], Fact[B]",
    "Fact[Cat], Dim1[Color], Fact[N]",
    "Other[Z]",
    "Fact2[M]",
    "Dim1[K1]",
    "Fact[Id]",
    "'fact'[dt], DIM2[k3]",
];

const EXPRS: &[&str] = &[
    "\"v\", SUM(Fact[N])",
    "\"v\", SUM(Fact[X]), \"w\", COUNTROWS(Fact)",
    "\"v\", [S], \"w\", [Chain2]",
    "\"v\", MIN(Fact[Cat]), \"w\", MAX(Fact[Dt]), \"x\", AVERAGE(Fact[X])",
    "\"v\", COUNT(Fact[N]), \"w\", COUNTA(Fact[Cat]), \"x\", COUNTBLANK(Fact[N])",
    "\"v\", DISTINCTCOUNT(Fact[Cat]), \"w\", DISTINCTCOUNTNOBLANK(Fact[Cat])",
    "\"v\", SUM(Fact[D]), \"w\", AVERAGE(Fact[D]), \"x\", MIN(Fact[B])",
    "\"v\", IGNORE(COUNTROWS(Fact)), \"w\", SUM(Fact[N])",
    "\"v\", IGNORE([Cnt])",
    "\"v\", [Ratio]",
    "\"v\", SUM(Dim1[Size])",
    "\"v\", [CntBare], \"w\", [Avg]",
    "\"v\", SUM(Fact[Cat])",
    "\"v\", [DC], \"w\", MAX(Fact[B])",
    "\"v\", [Calc], \"w\", [S]",
    "\"v\", SUM(Fact2[M])",
    "\"v\", [Loop]",
    "\"v\", SUMX(Fact, Fact[N] * 2)",
    "\"v\", COUNTROWS(Dim1), \"w\", [DimRows]",
    "\"v\", [Qty]",
];

const CONTEXTS: &[&str] = &[
    "",
    "Dim1[Color] = \"red\"",
    "Fact[Cat] IN {\"a\", BLANK()}",
    "Dim1[Color] IN {BLANK()}",
    "Fact[N] > 1",
    "FILTER(Fact, Fact[N] <> 2)",
    "Fact2[M] = 1",
    "Dim3[Zone] = \"z1\"",
    "USERELATIONSHIP(Fact[Cat], Other[Z])",
    "ALL(Dim1)",
    "KEEPFILTERS(Dim2[Region] = \"n\")",
    "TREATAS({\"red\", \"blue\"}, Dim1[Color])",
    "Dim1[Size] IN {1, 2}, Fact[B] = TRUE()",
    "FILTER(ALL(Dim2), Dim2[Region] <> \"s\")",
];

/// Filter arguments of `SUMMARIZECOLUMNS` itself (between the group columns
/// and the extension pairs).
const INNER_FILTERS: &[&str] = &["", "Fact[N] > 0", "TREATAS({\"a\"}, Fact[Cat])"];

fn summarize_query(group: &str, inner: &str, exprs: &str, context: &str) -> String {
    let inner = if inner.is_empty() {
        String::new()
    } else {
        format!("{inner}, ")
    };
    let sc = format!("SUMMARIZECOLUMNS({group}, {inner}{exprs})");
    if context.is_empty() {
        sc
    } else {
        format!("CALCULATETABLE({sc}, {context})")
    }
}

#[test]
fn summarizecolumns_fast_path_matches_the_general_path() {
    let mut hits = 0;
    let mut queries = 0;
    for seed in 0..24u64 {
        let fx = random_fixture(seed);
        let mut rng = Rng(seed + 1000);
        // Every group/expression pair once per model, in a random context.
        for group in GROUPS {
            for exprs in EXPRS {
                let inner = rng.pick(INNER_FILTERS);
                let context = rng.pick(CONTEXTS);
                hits += check(&fx, seed, &summarize_query(group, inner, exprs, context));
                queries += 1;
            }
        }
    }
    assert!(
        hits * 4 > queries,
        "the fast path ran for only {hits} of {queries} queries"
    );
}

/// Measures that combine aggregations: BLANK for combinations without rows, or not
/// (see `super::super::occurring`).
const COMPOSED: &[&str] = &[
    "\"v\", COUNTROWS(VALUES(Dim1))",
    "\"v\", SUMX(VALUES(Dim2), 1)",
    "\"v\", COUNTROWS(DISTINCT(Dim1))",
    "\"v\", [Ratio]",
    "\"v\", [S] * 2, \"w\", 3 * [Cnt]",
    "\"v\", [S] - [Cnt], \"w\", SUM(Fact2[M])",
    "\"v\", [S] + 1",
    "\"v\", DIVIDE([S], [Cnt], 0)",
    "\"v\", SUMX(VALUES(Dim1[Color]), CALCULATE([S]) * IF(Dim1[Color] = \"red\", -1, 1))",
    "\"v\", SUMX(ALL(Dim1[Color]), CALCULATE([S]) * 2)",
    "\"v\", SUMX(Dim1, [S])",
    "\"v\", SUMX(FILTER(Fact, Fact[N] > 0), Fact[N] * 2)",
    "\"v\", VAR a = [S] VAR b = [Cnt] RETURN IF(b > 1, a, a * 2)",
    "\"v\", VAR a = [S] RETURN IF(ISBLANK(a), 0, a)",
    "\"v\", CALCULATE([S], Fact[N] > 0)",
    "\"v\", CALCULATE([S], KEEPFILTERS(Dim1[Color] = \"red\"))",
    "\"v\", CALCULATE([S], Dim2[Region] = \"n\") * 1",
    "\"v\", IF(1 = 2, BLANK(), CALCULATE([S], KEEPFILTERS(TREATAS(VALUES(Other[Z]), Fact[Cat]))))",
    "\"v\", CALCULATE([S], KEEPFILTERS(FILTER(ALL(Dim1[Color]), Dim1[Color] <> \"red\"))) * 1",
    "\"v\", CALCULATE([Cnt], ALL(Dim1)) * 1",
    "\"v\", VAR t = ALL(Dim1[Color]) RETURN CALCULATE([Cnt], t) * 1",
    "\"v\", VAR t = FILTER(ALL(Dim1), Dim1[Size] > 1) RETURN CALCULATE([S], t) * 1",
    "\"v\", VAR n = 1 RETURN CALCULATE([S], Fact[N] > n) * 1",
    "\"v\", CALCULATE([Cnt], REMOVEFILTERS(Fact[Cat]))",
    "\"v\", DATEDIFF(MAX(Fact[Dt]), MAXX(ALL(Fact), Fact[Dt]), DAY), \"w\", [S]",
    "\"v\", IGNORE([Cnt] + 0), \"w\", [S] * 1",
    "\"v\", COALESCE([S], SUM(Fact2[M]))",
    "\"v\", SWITCH(TRUE(), [Cnt] > 2, [S], [Cnt] > 1, 1 * [Cnt])",
    "\"v\", ROUND([Ratio], 1), \"w\", ABS([S])",
    "\"v\", COUNTROWS(FILTER(Fact, Fact[N] > 1)) / 2",
];

/// Iterators over values, BLANK when nothing they iterate has rows.
const SPARSE: &[&str] = &[
    "\"v\", SUMX(VALUES(Dim1[K1]), [S] * LOOKUPVALUE(Dim1[Size], Dim1[K1], Dim1[K1], 3))",
    "\"v\", MAXX(VALUES(Dim1[Color]), LOOKUPVALUE(Dim1[Size], Dim1[Color], Dim1[Color], -1) + [Cnt])",
    "\"v\", VAR c = SELECTEDVALUE(Dim1[Color], \"Red\") RETURN LOOKUPVALUE(Dim2[Region], Dim2[K2], [Cnt], c) & [S]",
    "\"v\", COUNTROWS(FILTER(VALUES(Dim1[Color]), NOT ISBLANK([S]))), \"w\", COUNTROWS(FILTER(VALUES(Dim2[Region]), NOT(ISBLANK([Cnt]))))",
    "\"v\", CALCULATE(COUNTROWS(FILTER(VALUES(Dim1[Color]), [S] <> 0)), ALL(Dim1[Color]), ALL(Dim1[Size]))",
    "\"v\", AVERAGEX(FILTER(VALUES(Dim1[Color]), [Cnt] < 3), [S]), \"w\", SUMX(FILTER(VALUES(Dim1[Color]), ISBLANK([S])), 1)",
    "\"v\", SUMX(VALUES(Dim1[Color]), VAR p = CALCULATE([S], REMOVEFILTERS(Fact)) RETURN p * CALCULATE(COUNTROWS(Fact)))",
    "\"v\", SUMX(VALUES(Dim2[Region]), VAR n = [Cnt] RETURN IF(n > 1, DIVIDE(n, CALCULATE([Cnt], ALL(Dim1))) * [S]))",
    "\"v\", AVERAGEX(VALUES(Dim1[Size]), [S] * 2), \"w\", MINX(VALUES(Dim3[Zone]), [S]), \"x\", MAXX(VALUES(Other[Z]), [Cnt])",
    "\"v\", SUMX(VALUES(Dim1[Color]), SUM(Fact[N])), \"w\", SUMX(VALUES(Dim1[Color]), SUM(Fact[N]) * [Cnt])",
    "\"v\", SUMX(VALUES(Dim1[Color]), CALCULATE(SUM(Fact[N]), ALL(Dim1[Color])))",
    "\"v\", SUMX(FILTER(VALUES(Dim2[Region]), [Cnt] > 0), [S] - [Cnt])",
    "\"v\", SUMX(VALUES(Dim1[Size]), Dim1[Size] * [Cnt]), \"w\", SUMX(VALUES(Dim1[Size]), Dim1[Size] + [Cnt])",
    "\"v\", CALCULATE(SUMX(VALUES(Dim1[Color]), [S]), ALL(Fact[Cat]), Dim2[Region] = \"n\")",
];

/// `CALCULATE` filters that replace the filter on a group column.
const REPLACED: &[&str] = &[
    "\"v\", CALCULATE([S], Dim1[K1] < MAX(Dim1[Color]))",
    "\"v\", CALCULATE([S], Dim1[Color] <= MAX(Dim1[K1]))",
    "\"v\", CALCULATE([S], Dim2[Region] <= MAX(Dim2[K3])), \"w\", CALCULATE([S], Dim2[Region] <= MAX(Fact[Cat]))",
    "\"v\", CALCULATE([S], Fact[Cat] = \"a\")",
    "\"v\", CALCULATE([S], Dim1[Color] = \"red\"), \"w\", [Cnt]",
    "\"v\", CALCULATE([S], ALL(Dim1)), \"w\", CALCULATE([Cnt], REMOVEFILTERS(Dim2[Region]))",
    "\"v\", [S] - CALCULATE([S], ALL(Dim1[Color]), Dim2[Region] = \"n\")",
    "\"v\", CALCULATE([S], ALLSELECTED(Dim1[Color])), \"w\", CALCULATE([S], ALLSELECTED(Dim2))",
    "\"v\", CALCULATE([S], TREATAS({\"red\", \"blue\"}, Dim1[Color]))",
    "\"v\", CALCULATE([S], FILTER(ALL(Dim1[Color]), [Cnt] > 1)), \"w\", CALCULATE([S], FILTER(ALL(Dim2), Dim2[Region] <> \"n\"))",
    "\"v\", CALCULATE([S], ALL(Fact)), \"w\", CALCULATE([S], REMOVEFILTERS())",
    "\"v\", CALCULATE(CALCULATE([S], ALL(Dim2[Region])), ALL(Dim1[Color]))",
    "\"v\", CALCULATE(SUMX(VALUES(Dim1[Color]), [S]), ALL(Dim1))",
    "\"v\", CALCULATE([S], VALUES(Dim1[Color]), ALL(Fact[Cat]))",
    "\"v\", CALCULATE([S], KEEPFILTERS(Dim1[Color] = \"red\"), Fact[Cat] = \"b\")",
    "\"v\", CALCULATE([S], Dim1[Color] <> MAXX(Dim2, Dim2[Region]))",
    "\"v\", CALCULATE([S], Dim2[Region] <= MAXX(FILTER(Fact, Fact[N] > 0), Fact[Cat])), \"w\", CALCULATE([S], Dim1[Color] <= MAXX(Dim1, Dim1[K1]))",
];

/// `CALCULATE` filters on other columns than the group columns, or on both.
const BESIDE: &[&str] = &[
    "\"v\", CALCULATE([S], Dim1[K1] <= MAX(Dim1[Color]))",
    "\"v\", CALCULATE([S], Dim2[K3] <= MAX(Dim2[Region]))",
    "\"v\", CALCULATE([Cnt], Fact[N] <= MAX(Fact[Id]), NOT ISBLANK(Dim1[Size]))",
    "\"v\", CALCULATE([S], Dim1[Size] = 2)",
    "\"v\", CALCULATE([S], Dim1[Size] > 1, Dim2[K2] IN {0, 2})",
    "\"v\", CALCULATE([Cnt], Fact[Dt] > DATE(2021, 1, 1))",
    "\"v\", CALCULATE([Cnt], Dim2[Region] = Dim2[K3])",
    "\"v\", CALCULATE([Cnt], REMOVEFILTERS(Dim1[Size], Dim1[K1]))",
    "\"v\", CALCULATE([Cnt], ALL(Fact[N]), Fact[N] = 1)",
    "\"v\", CALCULATE([Cnt], REMOVEFILTERS(Fact[Dt]))",
    "\"v\", CALCULATE([S], Dim1[Size] = MAX(Dim1[Size]))",
    "\"v\", CALCULATE([S], Fact[Cat] = MAX(Fact[Cat]))",
    "\"v\", CALCULATE([S], VALUES(Dim1[Size]), FILTER(ALL(Fact[N], Fact[B]), Fact[N] > 1))",
    "\"v\", CALCULATE([S], FILTER(VALUES(Dim1[Color]), Dim1[Color] <> \"red\"))",
    "\"v\", CALCULATE([S], TREATAS({(1, \"n\"), (2, \"s\")}, Fact[N], Dim2[Region]))",
    "\"v\", CALCULATE([Cnt], DATESINPERIOD(Fact[Dt], MAX(Fact[Dt]), -12, MONTH))",
    "\"v\", CALCULATE([S], DATESYTD(Fact[Dt])), \"w\", CALCULATE([S], LASTDATE(Fact[Dt]))",
    "\"v\", VAR d = CALCULATE(MAX(Fact[Dt]), REMOVEFILTERS()) RETURN CALCULATE([Cnt], DATESINPERIOD(Fact[Dt], d, -9, MONTH))",
    "\"v\", CALCULATE([S], Fact[Cat] = SELECTEDVALUE(Fact[Cat], \"a\"), ALL(Dim1))",
    "\"v\", CALCULATE([S], ALL(Fact[Dt])) * 1",
    "\"v\", CALCULATE([Cnt], Dim1[Size] = 2, REMOVEFILTERS(Dim1[Color]))",
    "\"v\", CALCULATE([S], Fact[N] IN VALUES(Dim2[K2]))",
    "\"v\", CALCULATE([S], NOT Dim1[Size] IN CALCULATETABLE(VALUES(Dim2[K2]), ALL(Dim2)))",
    "\"v\", CALCULATE([S], Fact[N] <= MAXX(SELECTCOLUMNS(Fact, \"K\", Fact[N]), Fact[N]))",
    "\"v\", CALCULATE([S], Fact[N] < MAXX(SELECTCOLUMNS(Fact, \"K\", Fact[N]), Fact[N]))",
    "\"v\", CALCULATE([S], Fact[N] <= MAXX(UNION(VALUES(Dim2[K2]), VALUES(Fact[N])), [K2]))",
    "\"v\", CALCULATE([S], Fact[N] < SUMX(Dim2, Dim2[K2]))",
    "\"v\", CALCULATE([S], Dim1[Size] <= MAXX(FILTER(ALL(Dim2), Dim2[K2] < 2), Dim2[K2] + 1))",
    "\"v\", CALCULATE([S], Fact[N] < DIVIDE(MAX(Dim2[K2]), 2))",
    "\"v\", CALCULATE([S], IF(Fact[N] > 100, SUMX(Dim2, ERROR(\"x\")), Fact[N]) < SUMX(Dim2, Dim2[K2]))",
    "\"v\", CALCULATE([S], Fact[N] < MAX(Dim2[K2]))",
    "\"v\", CALCULATE([S], Dim1[Size] >= MIN(Fact[N]), Dim2[K2] IN {MAX(Dim1[Size]), 0})",
    "\"v\", CALCULATE([S], REMOVEFILTERS(), Fact[N] < MIN(Dim2[K2]))",
];

/// Group columns with subtotals.
const SUBTOTALS: &[&str] = &[
    "ROLLUPADDISSUBTOTAL(Dim1[Color], \"t1\"), Fact[Cat]",
    "ROLLUPADDISSUBTOTAL(Dim1[Color], \"t1\", Dim2[Region], \"t2\")",
    "Fact[Cat], ROLLUPADDISSUBTOTAL(ROLLUPGROUP(Dim3[Zone], Dim1[Size]), \"t\")",
];

#[test]
fn leaving_out_combinations_without_rows_changes_no_result() {
    let groups: Vec<&str> = [GROUPS, SUBTOTALS].concat();
    let exprs = [COMPOSED, BESIDE, SPARSE, REPLACED].concat();
    check_on_some_groups(24, 9000, &groups, &exprs, &[]);
}

/// Checks every expression on `models` random models, each time grouped by a few of `groups`.
/// Its context is one of `CONTEXTS`, or of `selections` when there are any.
fn check_on_some_groups(
    models: u64,
    salt: u64,
    groups: &[&str],
    exprs: &[&str],
    selections: &[&str],
) {
    // Independent models, so that the cores can share them.
    std::thread::scope(|scope| {
        for part in 0..4u64 {
            scope.spawn(move || {
                for seed in (part..models).step_by(4) {
                    let fx = random_fixture(seed);
                    let mut rng = Rng(seed + salt);
                    for exprs in exprs {
                        for _ in 0..3 {
                            let group = rng.pick(groups);
                            let (inner, context) = if selections.is_empty() {
                                (rng.pick(INNER_FILTERS), rng.pick(CONTEXTS))
                            } else {
                                ("", rng.pick(selections))
                            };
                            check(&fx, seed, &summarize_query(group, inner, exprs, context));
                        }
                    }
                }
            });
        }
    });
}

/// Expressions that one pass evaluates for all combinations (see `super::super::grouped`).
const GROUPED: &[&str] = &[
    "\"v\", [Ratio]",
    "\"v\", IF([Cnt] > 1, [S], [SX])",
    "\"v\", [SX] + SUM(Fact[D])",
    "\"v\", FORMAT([S], \"0.0\") & \"!\"",
    "\"v\", VAR a = [S] VAR b = 2 RETURN IF(NOT ISBLANK(a), a - b * [Cnt])",
    "\"v\", CALCULATE([S], Fact[N] > 1) + 0",
    "\"v\", CALCULATE([S], Fact[Cat] = \"a\") - [S]",
    "\"v\", DIVIDE([S], CALCULATE([S], ALL(Fact)))",
    "\"v\", DIVIDE([S], CALCULATE([S], REMOVEFILTERS(Dim1[Color])))",
    "\"v\", CALCULATE([Cnt], ALLEXCEPT(Fact, Dim1[Color])) * 1",
    "\"v\", CALCULATE([Cnt], ALLSELECTED(Fact)) * 1",
    "\"v\", CALCULATE([Cnt], ALLSELECTED()) * 1",
    "\"v\", CALCULATE([S], KEEPFILTERS(Dim1[Color] = \"red\"), Fact[B] = TRUE()) * 1",
    "\"v\", CALCULATE(CALCULATE([S], Fact[Cat] = \"b\"), ALL(Fact[Cat])) * 1",
    "\"v\", CALCULATE([S] * 1, CROSSFILTER(Fact[K1], Dim1[K1], NONE))",
    "\"v\", CALCULATE([S] * 1, CROSSFILTER(Fact[K1], Dim1[K1], BOTH))",
    "\"v\", CALCULATE([S] * 1, USERELATIONSHIP(Fact[Cat], Other[Z]))",
    "\"v\", SUMX(Fact, Fact[N] * Fact[X])",
    "\"v\", SUMX(Fact, CALCULATE(SUM(Fact[X])))",
    "\"v\", AVERAGEX(FILTER(Fact, Fact[N] > 0), Fact[X])",
    "\"v\", SUMX(Fact, RELATED(Dim1[Size]))",
    "\"v\", COUNTBLANK(Fact[N]) + DISTINCTCOUNT(Fact[Cat])",
    "\"v\", VAR m = MAX(Dim1[Size]) RETURN CALCULATE([S], Dim1[Size] = m)",
    "\"v\", VAR m = MAX(Fact[N]) RETURN [S] - COALESCE(CALCULATE([S], Fact[N] = m - 1), 0)",
    "\"v\", VAR s = VALUES(Dim1[Size]) VAR m = MAXX(s, Dim1[Size]) RETURN CALCULATE([Cnt], ALL(Dim1), Dim1[Size] = m) - [Cnt]",
    "\"v\", VAR m = SELECTEDVALUE(Dim1[Color], \"red\") RETURN CALCULATE([S], Dim1[Color] = m, Fact[N] > 0) * 1",
    "\"v\", MAXX(VALUES(Dim2[Region]), Dim2[Region]) & [Cnt]",
    "\"v\", IF(ISINSCOPE(Dim1[Color]), [S], [Cnt]) * 1",
    "\"v\", IF(HASONEVALUE(Fact[Cat]), 1, 2) * [Cnt]",
    "\"v\", IF(ISFILTERED(Dim2[Region]), [S] * 1, [Cnt] * 1)",
    "\"v\", COUNTROWS(VALUES(Dim1[Color])) * [Cnt]",
    "\"v\", CALCULATE([DimRows], Fact[N] > 1) + [Qty]",
    "\"v\", SUM(Fact2[M]) + [S]",
    "\"v\", [Loop] + 1",
    "\"v\", [S] + SUM(Fact[Cat])",
    "\"v\", [Ratio], \"w\", RANKX(ALL(Dim1[Color]), [S])",
];

/// Iterators and filters over values, most of which only the general path evaluates.
const OVER_VALUES: &[&str] = &[
    "\"v\", SUMX(VALUES(Dim1[Color]), [S])",
    "\"v\", AVERAGEX(VALUES(Fact[N]), [SX] * Fact[N])",
    "\"v\", COUNTROWS(FILTER(VALUES(Dim1[K1]), [S] > 1))",
    "\"v\", SUMX(VALUES(Fact[Cat]), CALCULATE([S], ALL(Fact[Cat])))",
    "\"v\", SUMX(VALUES(Fact[Cat]), CALCULATE([S], ALLSELECTED()))",
    "\"v\", VAR t = [S] RETURN SUMX(VALUES(Fact[Cat]), DIVIDE([S], t))",
    "\"v\", SUMX(VALUES(Fact[Cat]), SUMX(Fact, CALCULATE(SUM(Fact[X]))))",
    "\"v\", CALCULATE([S], FILTER(ALL(Fact[N]), Fact[N] = MAXX(ALL(Fact), Fact[N])))",
    "\"v\", IF(COUNTROWS(ALL(Other)) > 5, 1 / 0)",
    "\"v\", IF(COUNTROWS(ALL(Other)) > 5, VALUE(\"x\"), [Cnt] + 1)",
    "\"v\", CALCULATE([S], REMOVEFILTERS(Dim1[Size])) * 1",
    "\"v\", VAR m = CALCULATE(MAX(Fact[N]), REMOVEFILTERS(Fact[Id])) RETURN CALCULATE(SUM(Fact[X]), REMOVEFILTERS(Fact[Id]), Fact[N] = m)",
    "\"v\", CALCULATE([S], FILTER(Dim1, CONTAINSSTRING(Dim1[Color], \"e\"))) + 0",
    "\"v\", CALCULATE([S], FILTER(Dim2, [Cnt] > 1)) + 0",
    "\"v\", CALCULATE([S], KEEPFILTERS(TREATAS(VALUES(Fact2[K1]), Dim1[K1]))) * 1",
    "\"v\", CALCULATE([S], TREATAS(VALUES(Other[Z]), Fact[Cat])) * 1",
    "\"v\", CALCULATE([S], VALUES(Dim1[Size]), ALL(Dim1)) * 1",
    "\"v\", CALCULATE([S], VALUES(Dim2[Region]), ALL(Fact)) * 1",
    "\"v\", VAR z = [Cnt] RETURN CALCULATE([S], FILTER(ALL(Other[Z]), z > 1)) * 1",
    "\"v\", CALCULATE([S], FILTER(VALUES(Fact2[M]), Fact2[M] > 1)) * 1",
    "\"v\", CALCULATE([S], DATEADD(Fact[Dt], -1, DAY)) * 1",
    "\"v\", CALCULATE([S], FILTER(ALL(Fact[Cat]), [S] > 1)) * 1",
    "\"v\", CALCULATE([S], FILTER(ALL(Dim1[Size]), Dim1[Size] <= MAX(Dim1[Size]))) * 1",
    "\"v\", CALCULATE([SX], TOPN(1, ALL(Dim1[K1]), [S]), VALUES(Fact[Cat])) * 1",
    "\"v\", VAR t = VALUES(Fact[Cat]) RETURN CALCULATE([S], FILTER(ALL(Fact[N]), [S] > 1), t) * 1",
];

/// Group columns of which some don't reach every table that is read, and a column twice.
const WIDE: &[&str] = &[
    "Dim1[Size], Fact[Id]",
    "Dim1[Size], Dim2[Region], Dim1[Size]",
    "Dim2[Region], Dim2[K2], Dim1[Color], Dim1[K1]",
    "Dim3[Zone], Dim1[Size], Fact[Cat], Other[Z]",
];

#[test]
fn one_pass_for_all_combinations_matches_one_evaluation_per_combination() {
    let groups: Vec<&str> = [GROUPS, SUBTOTALS, WIDE].concat();
    let exprs = [GROUPED, OVER_VALUES].concat();
    check_on_some_groups(24, 12_000, &groups, &exprs, &[]);
}

#[test]
fn one_pass_is_taken_for_measures_that_combine_aggregations() {
    let hits = |seed: u64, src: &str| {
        let fx = random_fixture(seed);
        let opts = EvalOptions::default();
        let interp = Interp::with_options(&fx.snapshot, &fx.model, &opts);
        interp.eval(&opts.env(), &parse(src).unwrap()).unwrap();
        interp.one_pass_hits.get()
    };
    for e in [
        "[Ratio]",
        "CALCULATE([S], ALL(Fact[Cat])) - [S]",
        "SUMX(Fact, CALCULATE(SUM(Fact[X])))",
        "CALCULATE([S], Fact[Cat] = \"a\") * 1",
        "VAR n = [Cnt] RETURN IF(n > 1, [S], [SX]) & \"!\"",
        "VAR m = MAX(Dim1[Size]) RETURN CALCULATE([S], Dim1[Size] = m) * 1",
    ] {
        let src = format!("SUMMARIZECOLUMNS(Dim1[Size], Fact[Id], \"v\", {e})");
        // Some models filter in both directions, and then more columns matter.
        assert!((0..12).any(|seed| hits(seed, &src) == 1), "{src}");
    }
    for e in [
        "RAND() * [Cnt]",
        "SUMX(VALUES(Fact[Cat]), CALCULATE([S], ALLSELECTED()))",
    ] {
        let src = format!("SUMMARIZECOLUMNS(Dim1[Size], Fact[Id], \"v\", {e})");
        assert!((0..12).all(|seed| hits(seed, &src) == 0), "{src}");
    }
}

/// Iterators that start a filter context per row (see `super::super::rowwise`).
const PER_ROW: &[&str] = &[
    "SUMX(Fact, CALCULATE(SUM(Fact[N]), Fact[Cat] = \"a\"))",
    "SUMX(Fact, CALCULATE(SUM(Fact[N]), Fact[Cat] IN {\"a\", \"b\"}, Fact[N] > 1))",
    "SUMX(Fact, CALCULATE([S], KEEPFILTERS(Fact[B] = TRUE())))",
    "SUMX(Fact, CALCULATE([S], Fact[Cat] = \"\"))",
    "SUMX(Fact, CALCULATE(1, Fact[Cat] = \"a\"))",
    "SUMX(Fact, CALCULATE([S] + 1, Fact[Cat] = \"a\"))",
    "SUMX(Fact, CALCULATE([S] * 3, Fact[Cat] = \"a\"))",
    "COUNTX(Fact, CALCULATE(2 / [Cnt], Fact[Cat] = \"a\"))",
    "SUMX(Fact, [S] * 2 - Fact[N])",
    "SUMX(Fact, [Cnt])",
    "SUMX(Fact, CALCULATE([S] + [Cnt], NOT(Fact[Cat] = \"a\")) + 1)",
    "SUMX(Fact, CALCULATE([Calc]))",
    "SUMX(Fact, CALCULATE(SUM(Fact2[M])))",
    "SUMX(Fact, CALCULATE(SUM(Fact[N]), Dim1[Color] = \"red\"))",
    "MAXX(Fact, CALCULATE(SUM(Fact[D]), Fact[N] > 1))",
    "COUNTX(Fact, CALCULATE(SUM(Fact[N]), Fact[Cat] <> \"b\"))",
    "AVERAGEX(Fact, CALCULATE(SUM(Fact[D]), Fact[Cat] <> \"b\"))",
    "SUMX(Dim1, CALCULATE(SUM(Dim1[Size]), Dim1[Color] = \"red\"))",
    "SUMX(ALL(Fact), [S])",
    "SUMX(VALUES(Dim1[Color]), CALCULATE(SUMX(Fact, CALCULATE([S], Fact[Cat] = \"a\"))))",
    "SUMX(Dim1, SUMX(Fact, CALCULATE([S], Fact[Cat] = \"a\")))",
];

#[test]
fn a_filter_context_per_row_gives_the_same_result_from_the_row_itself() {
    for seed in 0..8u64 {
        let fx = random_fixture(seed);
        for e in PER_ROW {
            for context in CONTEXTS {
                let filter = if context.is_empty() {
                    String::new()
                } else {
                    format!(", {context}")
                };
                check(&fx, seed, &format!("CALCULATE({e}{filter})"));
            }
            let grouped = format!("SUMMARIZECOLUMNS(Fact[Cat], Dim1[Color], \"v\", {e})");
            check(&fx, seed, &grouped);
        }
    }
}

/// Filters on the calculation group `Calc`.
const SELECTIONS: &[&str] = &[
    "",
    "Calc[Item] IN {\"double\", \"same\"}",
    "Calc[Item] = \"Double\"",
    "Calc[Item] IN {\"Nope\"}",
    "Calc[Item] <> \"Red\"",
    "Calc[Item] IN {\"double\", \"red\"}, KEEPFILTERS(Calc[Item] <> \"red\")",
    "FILTER(Calc, Calc[Item] <> \"Same\")",
    "FILTER(CROSSJOIN(ALL(Calc[Item]), ALL(Fact[Cat])), Calc[Item] = \"Red\" || Fact[Cat] = \"a\")",
];

/// Expressions that change or read the selection of `Calc`.
const UNDER_SELECTIONS: &[&str] = &[
    "\"v\", CALCULATE([S], Calc[Item] = \"Red\")",
    "\"v\", CALCULATE([S], KEEPFILTERS(Calc[Item] = \"Double\")) + [S]",
    "\"v\", CALCULATE([S], REMOVEFILTERS(Calc)), \"w\", [Cnt]",
    "\"v\", SUMX(VALUES(Calc[Item]), [S])",
    "\"v\", VAR t = TREATAS({\"Red\"}, Calc[Item]) RETURN CALCULATE([S], t)",
    "\"v\", SUMX(Calc, [S]), \"w\", SUMX(VALUES(Dim1[Size]), CALCULATE([S], Calc[Item] = \"Red\"))",
    "\"v\", IF(HASONEVALUE(Calc[Item]), [S], [Cnt])",
];

#[test]
fn a_selection_of_several_calculation_items_keeps_the_fast_paths_right() {
    let exprs = [EXPRS, COMPOSED, UNDER_SELECTIONS].concat();
    check_on_some_groups(24, 7000, GROUPS, &exprs, SELECTIONS);
}

#[test]
fn every_combination_draws_its_own_random_number() {
    let fx = random_fixture(1);
    for (define, e) in [
        ("", "RAND()"),
        ("", "CALCULATE(RAND(), REMOVEFILTERS())"),
        ("", "CALCULATE(RANDBETWEEN(1, 1000000000), REMOVEFILTERS())"),
        (
            "DEFINE MEASURE Fact[Draw] = RAND()",
            "CALCULATE([Draw], REMOVEFILTERS())",
        ),
        (
            "DEFINE FUNCTION Draw = () => RAND()",
            "CALCULATE(Draw(), REMOVEFILTERS())",
        ),
    ] {
        let q = format!("{define} EVALUATE SUMMARIZECOLUMNS(Fact[Id], \"v\", {e})");
        for general_only in [false, true] {
            let opts = EvalOptions {
                general_only,
                ..EvalOptions::default()
            };
            let tables =
                crate::eval::query::evaluate_query_with(&fx.snapshot, &fx.model, &q, &opts)
                    .unwrap();
            let rows = tables[0].rows();
            let drawn: std::collections::HashSet<String> =
                rows.iter().map(|r| format!("{:?}", r.last())).collect();
            assert!(rows.len() > 1, "{q}");
            assert_eq!(drawn.len(), rows.len(), "{q}, general only: {general_only}");
        }
    }
}

#[test]
fn a_long_chain_of_measures_is_searched_for_random_numbers() {
    let mut model = random_fixture(1).model;
    let last = 5_000;
    for n in 0..last {
        let next = format!("[Link{}]", n + 1);
        model.tables[0]
            .measures
            .push(Measure::new(format!("Link{n}"), next));
    }
    let end = Measure::new(format!("Link{last}"), "RAND()");
    model.tables[0].measures.push(end);
    let fx = random_fixture(1);
    let opts = EvalOptions::default();
    let interp = Interp::with_options(&fx.snapshot, &model, &opts);

    assert!(interp.draws(&parse("[Link0]").unwrap()));
}

#[test]
fn a_table_with_many_groups_only_needs_the_combinations_that_occur() {
    let rows = 9_000i64;
    let mut model = Model {
        tables: vec![
            table(
                "Sales",
                &[
                    ("P", DataType::Int64),
                    ("C", DataType::Int64),
                    ("N", DataType::Int64),
                ],
                &[("Total", "SUM(Sales[N])")],
            ),
            table("Products", &[("P", DataType::Int64)], &[]),
            table("Customers", &[("C", DataType::Int64)], &[]),
        ],
        ..Model::default()
    };
    model.relationships = vec![
        rel(("Sales", "P"), ("Products", "P"), false, true),
        rel(("Sales", "C"), ("Customers", "C"), false, true),
    ];
    let numbers = |n: i64| Arc::new(Int64Array::from((0..n).collect::<Vec<_>>())) as ArrayRef;
    let mut engine = Engine::new(&model);
    engine
        .load_tables([
            (
                "Sales".to_owned(),
                batch(vec![
                    ("P", numbers(rows)),
                    ("C", numbers(rows)),
                    ("N", numbers(rows)),
                ]),
            ),
            ("Products".to_owned(), batch(vec![("P", numbers(rows))])),
            ("Customers".to_owned(), batch(vec![("C", numbers(rows))])),
        ])
        .unwrap();
    let fx = Fixture {
        snapshot: engine.snapshot(),
        model,
    };

    let grouped = "SUMMARIZECOLUMNS(Products[P], Customers[C], \"v\", [Total] * 2)";
    let (out, _) = run(&fx, &format!("SUMX({grouped}, [v])"), true);

    assert_eq!(out, format!("Integer({})", rows * (rows - 1)));
}

#[test]
fn summarizecolumns_fast_path_in_every_context() {
    for seed in [3u64, 11, 17] {
        let fx = random_fixture(seed);
        for context in CONTEXTS {
            for group in [
                "Fact[Cat], Dim1[Color]",
                "Dim3[Zone], Fact[N]",
                "Dim1[Color]",
            ] {
                for exprs in [EXPRS[0], EXPRS[2], EXPRS[4], EXPRS[5], EXPRS[7]] {
                    check(&fx, seed, &summarize_query(group, "", exprs, context));
                }
            }
        }
    }
}

#[test]
fn fast_path_is_taken_for_plain_aggregations() {
    let fx = random_fixture(5);
    for src in [
        "SUMMARIZECOLUMNS(Fact[Cat], \"v\", SUM(Fact[N]))",
        "SUMMARIZECOLUMNS(Fact[Cat], Fact[Id], \"v\", [Chain2], \"w\", COUNTROWS(Fact))",
        "SUMMARIZECOLUMNS(Dim1[Color], Dim3[Zone], \"v\", [S])",
        "CALCULATETABLE(SUMMARIZECOLUMNS(Dim1[Color], \"v\", [Cnt]), Fact[Cat] = \"a\")",
        "SUMMARIZECOLUMNS(Dim2[Region], Dim1[Color], \"v\", AVERAGE(Fact[X]))",
    ] {
        assert_eq!(check(&fx, 5, src), 1, "{src}");
    }
    for src in [
        "SUMMARIZECOLUMNS(Fact[Cat], \"v\", [Ratio])",
        "SUMMARIZECOLUMNS(Other[Z], \"v\", SUM(Fact[N]))",
        "SUMMARIZECOLUMNS(Fact2[M], \"v\", SUM(Fact[N]))",
        "SUMMARIZECOLUMNS(Fact[Cat], \"v\", SUM(Fact[N]), \"w\", SUM(Dim1[Size]))",
        "SUMMARIZECOLUMNS(ROLLUPADDISSUBTOTAL(Fact[Cat], \"T\"), \"v\", SUM(Fact[N]))",
        "CALCULATETABLE(SUMMARIZECOLUMNS(Fact[Cat], \"v\", SUM(Fact[N])), USERELATIONSHIP(Fact[Cat], Other[Z]))",
    ] {
        assert_eq!(check(&fx, 5, src), 0, "{src}");
    }
}

#[test]
fn summarizecolumns_under_row_context_and_transition() {
    for seed in 0..24u64 {
        let fx = random_fixture(seed);
        for src in [
            "ADDCOLUMNS(VALUES(Dim1[Color]), \"n\", [Groups])",
            "ADDCOLUMNS(Dim2, \"n\", [Groups])",
            "SUMX(VALUES(Dim1[Color]), COUNTROWS(SUMMARIZECOLUMNS(Fact[Cat], \"v\", [S])))",
            "ADDCOLUMNS(VALUES(Dim3[Zone]), \"t\", CONCATENATEX(SUMMARIZECOLUMNS(Fact[Cat], \"v\", [Chain]), [v], \",\"))",
            "GENERATE(VALUES(Dim1[Size]), CALCULATETABLE(SUMMARIZECOLUMNS(Dim1[Color], \"v\", [Cnt])))",
        ] {
            check(&fx, seed, src);
        }
    }
}

/// With no expression or expressions that are never BLANK, `SUMMARIZECOLUMNS` lists every
/// combination of the values that the filters (outer ones from `CALCULATE` or context transition,
/// and filter arguments alike) leave on each group table, counting only the filters that have
/// columns of that table. One group column per table, so that the number of rows is the product
/// of the numbers of values. Of several tables, a filter argument with the rows of a table that
/// all of them belong to keeps the combinations of those rows.
#[test]
fn group_values_keep_the_filters_that_have_columns_of_their_table() {
    // Without bidirectional cross-filtering, the filters that reach a table without having
    // columns of it are those on the tables it is related to (`TO_ONE`).
    const ONE_WAY: &str = "CROSSFILTER(Fact[K1], Dim1[K1], OneWay), \
                           CROSSFILTER(Fact[K2], Dim2[K2], OneWay), \
                           CROSSFILTER(Dim2[K3], Dim3[K3], OneWay), \
                           CROSSFILTER(Fact2[K1], Dim1[K1], OneWay)";
    const TO_ONE: &[(&str, &str)] = &[
        (
            "Fact",
            "REMOVEFILTERS(Dim1), REMOVEFILTERS(Dim2), REMOVEFILTERS(Dim3), ",
        ),
        ("Fact2", "REMOVEFILTERS(Dim1), "),
        ("Dim2", "REMOVEFILTERS(Dim3), "),
    ];
    const GROUP: &[&[&str]] = &[
        &["Fact[Cat]"],
        &["Dim1[Color]"],
        &["Dim2[Region]"],
        &["Dim2[Region]", "Dim1[Color]"],
        &["Dim3[Zone]", "Fact[Cat]"],
        &["Dim1[Size]", "Fact2[M]"],
        &["Other[Z]", "Dim3[Zone]"],
    ];
    const ARGS: &[&str] = &[
        "",
        "Fact[N] > 0",
        "TREATAS({\"a\"}, Fact[Cat])",
        "TREATAS({1, 2}, Dim1[Size])",
        "TREATAS({\"n\"}, Dim2[Region])",
        "FILTER(Fact, Fact[N] <> 2)",
        "FILTER(Dim1, Dim1[Size] <> 2)",
        "FILTER(Dim2, Dim2[Region] <> \"n\")",
        "TREATAS({(\"a\", 1)}, Fact[Cat], Fact[N])",
    ];
    // Evaluated as is, or per row of an iterator after a context transition.
    const AROUND: &[(&str, &str)] = &[
        ("", ""),
        ("CONCATENATEX(VALUES(Dim1[Size]), CALCULATE(", "), \"|\")"),
        ("CONCATENATEX(VALUES(Dim3[Zone]), CALCULATE(", "), \"|\")"),
        (
            "CONCATENATEX(FILTER(Fact, Fact[N] <> 1), CALCULATE(",
            "), \"|\")",
        ),
    ];
    let mut hits = 0;
    for seed in 0..16u64 {
        let fx = random_fixture(seed);
        let mut rng = Rng(seed + 7000);
        for group in GROUP {
            for context in CONTEXTS {
                let arg = rng.pick(ARGS);
                let (before, after) = rng.pick(AROUND);
                let expr = rng.pick(&["1", "[S] + 0", ""]);
                let wrap = |scalar: String| {
                    let nested = format!("{before}{scalar}{after}");
                    if context.is_empty() {
                        nested
                    } else {
                        format!("CALCULATE({nested}, {context})")
                    }
                };
                let inner = if arg.is_empty() {
                    String::new()
                } else {
                    format!(", {arg}")
                };
                let extension = if expr.is_empty() {
                    String::new()
                } else {
                    format!(", \"v\", {expr}")
                };
                let columns = group.join(", ");
                let got = wrap(format!(
                    "COUNTROWS(SUMMARIZECOLUMNS({columns}{inner}{extension})) + 0"
                ));
                let listed: Vec<String> = group
                    .iter()
                    .map(|g| {
                        let removed = TO_ONE
                            .iter()
                            .find(|(table, _)| g.split('[').next() == Some(table))
                            .map_or("", |(_, removed)| removed);
                        let own = format!("CALCULATETABLE(VALUES({g}), {removed}{ONE_WAY})");
                        format!("CALCULATETABLE({own}{inner})")
                    })
                    .collect();
                let is_of_fact = !group
                    .iter()
                    .any(|g| g.starts_with("Fact2") || g.starts_with("Other"));
                let want = wrap(match listed.as_slice() {
                    [a, b] if arg.starts_with("FILTER(Fact,") && is_of_fact => format!(
                        "COUNTROWS(INTERSECT(CROSSJOIN({a}, {b}), SUMMARIZE({arg}, {columns}))) + 0"
                    ),
                    _ => listed
                        .iter()
                        .map(|values| format!("(COUNTROWS({values}) + 0)"))
                        .collect::<Vec<_>>()
                        .join(" * "),
                });
                check(&fx, seed, &got);
                let (got_text, _) = run(&fx, &got, true);
                let (want_text, _) = run(&fx, &want, true);
                assert!(!want_text.starts_with("ERROR"), "{want}: {want_text}");
                assert_eq!(got_text, want_text, "seed {seed}:\n{got}\n{want}");
                // The same grouping with an aggregation (BLANK without rows): fast path,
                // in the general path's order.
                let first = group.first().copied().unwrap_or_default();
                hits += check(
                    &fx,
                    seed,
                    &wrap(format!(
                        "CONCATENATEX(SUMMARIZECOLUMNS({columns}{inner}, \"v\", SUM(Fact[N])), \
                         {first} & \"=\" & [v], \";\")"
                    )),
                );
            }
        }
    }
    assert!(hits > 0, "the fast path never ran");
}

#[test]
fn query_measures_and_functions_use_the_same_paths() {
    let queries = [
        "DEFINE MEASURE Fact[QS] = SUM(Fact[N]) MEASURE Fact[QC] = [QS] \
         EVALUATE SUMMARIZECOLUMNS(Fact[Cat], Dim1[Color], \"v\", [QC], \"w\", [QS])",
        "DEFINE MEASURE Other[S] = SUM(Fact2[M]) \
         EVALUATE SUMMARIZECOLUMNS(Dim1[Color], Dim1[K1], \"v\", Fact[S] + Other[S])",
        "DEFINE MEASURE Other[S] = SUM(Fact2[M]) \
         EVALUATE SUMMARIZECOLUMNS(Dim1[Color], Dim1[K1], \"v\", Other[S] + Fact[S])",
        "DEFINE FUNCTION SUM = (x) => 1 \
         EVALUATE SUMMARIZECOLUMNS(Fact[Cat], \"v\", SUM(Fact[N]))",
        "DEFINE MEASURE Fact[Rev] = SUMX(Fact, Fact[N] * Fact[X]) \
         EVALUATE SUMMARIZECOLUMNS(Dim2[Region], \"v\", [Rev], \"w\", [S])",
        "DEFINE VAR T = SUMMARIZECOLUMNS(Fact[B], \"v\", COUNTROWS(Fact)) \
         EVALUATE ROW(\"n\", SUMX(T, [v]))",
    ];
    for seed in 0..12u64 {
        let fx = random_fixture(seed);
        for q in queries {
            let eval = |general_only: bool| {
                let opts = EvalOptions {
                    general_only,
                    ..EvalOptions::default()
                };
                match crate::eval::query::evaluate_query_with(&fx.snapshot, &fx.model, q, &opts) {
                    Ok(tables) => tables
                        .iter()
                        .map(|t| format!("{:?}", t.rows()))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    Err(e) => format!("ERROR {e}"),
                }
            };
            assert_eq!(eval(false), eval(true), "seed {seed}: {q}");
        }
    }
}

const ITERATORS: &[&str] = &[
    "SUMX(Fact, Fact[N] * Fact[X])",
    "SUMX(Fact, [N] + 1)",
    "SUMX(Fact, -Fact[N] ^ 2)",
    "SUMX(Fact, Fact[D] * 2)",
    "SUMX(Fact, Fact[D] / 3)",
    "SUMX(Fact, Fact[X] / Fact[N])",
    "SUMX(Fact, Fact[N] - Fact[D])",
    "AVERAGEX(Fact, Fact[N] - 1.5)",
    "AVERAGEX(Fact, Fact[Dt])",
    "MINX(Fact, Fact[Dt] + 1)",
    "MAXX(Fact, Fact[Dt] - Fact[Dt])",
    "MINX(Fact, Fact[Cat])",
    "MAXX(Fact, Fact[B])",
    "COUNTX(Fact, Fact[N] * 0)",
    "COUNTAX(Fact, Fact[Cat])",
    "SUMX(Fact, Fact[Cat] + 1)",
    "SUMX(Fact, Fact[Cat])",
    "SUMX(Fact, +Fact[Cat])",
    "SUMX(Fact, Fact[B] * 2)",
    "SUMX(ALL(Dim1), Dim1[Size] - 1)",
    "SUMX(VALUES(Dim1), Dim1[Size])",
    "SUMX(FILTER(Fact, Fact[N] > 2), Fact[X] / Fact[N])",
    "SUMX(Fact, [Qty])",
    "SUMX(Fact, Fact[N] + Dim1[Size])",
    "SUMX(Fact, 1)",
    "SUMX(ADDCOLUMNS(Fact, \"q\", 1), Fact[N])",
    "SUMX(Fact, Fact[N] * 9223372036854775807)",
    "SUMX('fact', 'FACT'[n] * fact[x])",
    "AVERAGEX(Dim2, Dim2[K2] / 0)",
    "SUMX(Fact, Fact[X] + Fact[X] + Fact[X])",
    "SUMX(Fact, Fact[B])",
    "SUMX(Fact, +Fact[B])",
    "SUMX(Fact, Fact[D])",
    "SUMX(Fact, Fact[Dt])",
    "SUMX(Fact, -Fact[Dt])",
    "SUMX(Fact, Fact[Dt] + Fact[Dt])",
    "SUMX(Fact, Fact[D] * Fact[X])",
    "SUMX(Fact, Fact[N] / Fact[D])",
    "SUMX(Fact, Fact[D] * 7e33)",
    "AVERAGEX(Fact, Fact[D] * 7e33)",
    "AVERAGEX(Fact, Fact[X] ^ Fact[N])",
    "SUMX(Fact, Fact[N] * 9223372036854775807 + Fact[N] * 9223372036854775807)",
];

#[test]
fn columnar_iterators_match_the_general_path() {
    let mut hits = 0;
    let mut queries = 0;
    for seed in 0..24u64 {
        let fx = random_fixture(seed);
        let mut rng = Rng(seed + 2000);
        for it in ITERATORS {
            let context = rng.pick(CONTEXTS);
            let src = if context.is_empty() {
                format!("ROW(\"v\", {it})")
            } else {
                format!("ROW(\"v\", CALCULATE({it}, {context}))")
            };
            hits += check(&fx, seed, &src);
            queries += 1;
        }
        // Iterators inside a per-group evaluation (general SUMMARIZECOLUMNS).
        hits += check(
            &fx,
            seed,
            "SUMMARIZECOLUMNS(Dim1[Color], \"v\", SUMX(Fact, Fact[N] * Fact[X]), \"w\", MAXX(Fact, Fact[Dt] + 0.5))",
        );
    }
    assert!(
        hits * 2 > queries,
        "fast iterators ran {hits} times for {queries} queries"
    );
}

// ---- typed SUMX/AVERAGEX scan over several morsels ------------------------------

fn large_q(r: usize) -> Option<i64> {
    (!r.is_multiple_of(97)).then_some((r * 31 % 100) as i64 + 1)
}

fn large_p(r: usize) -> Option<f64> {
    (r % 89 != 5).then(|| ((r * 7919) % 100_003) as f64 * 0.013 + 1e-7 * (r % 13) as f64)
}

fn large_c(r: usize) -> Option<i128> {
    (r % 101 != 3).then_some((r % 1000) as i128 * 125 - 50_000)
}

/// A `Sales` table of `rows` rows: `Q` 1..=100, `P` doubles, `C` currency,
/// each with BLANKs.
fn large_fixture(rows: usize) -> Fixture {
    let model = Model {
        tables: vec![table(
            "Sales",
            &[
                ("Q", DataType::Int64),
                ("P", DataType::Double),
                ("C", DataType::Decimal),
            ],
            &[],
        )],
        ..Model::default()
    };
    let sales = batch(vec![
        (
            "Q",
            Arc::new(Int64Array::from((0..rows).map(large_q).collect::<Vec<_>>())) as ArrayRef,
        ),
        (
            "P",
            Arc::new(Float64Array::from(
                (0..rows).map(large_p).collect::<Vec<_>>(),
            )),
        ),
        (
            "C",
            Arc::new(
                Decimal128Array::from((0..rows).map(large_c).collect::<Vec<_>>())
                    .with_precision_and_scale(19, 4)
                    .unwrap(),
            ),
        ),
    ]);
    let mut engine = Engine::new(&model);
    engine.load_tables([("Sales".to_owned(), sales)]).unwrap();
    Fixture {
        snapshot: engine.snapshot(),
        model,
    }
}

/// `src` with the fast paths, its scans on at most `threads` threads.
fn eval_on_threads(fx: &Fixture, src: &str, threads: usize) -> pbi_engine::Value {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn_scoped(scope, || {
                pbi_engine::scan::set_threads(Some(threads));
                let opts = EvalOptions::default();
                let interp = Interp::with_options(&fx.snapshot, &fx.model, &opts);
                match interp.eval(&opts.env(), &parse(src).unwrap()).unwrap() {
                    Val::Scalar(v) => v,
                    Val::Table(_) => panic!("{src} is a table"),
                }
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

#[test]
fn typed_sums_are_exact_and_the_same_bits_on_any_number_of_threads() {
    use pbi_engine::Value;

    let rows = 9 * pbi_engine::scan::MORSEL + 77;
    let fx = large_fixture(rows);
    let int_sum: i64 = (0..rows).filter_map(large_q).map(|q| q * 3).sum();
    let dec_sum: i128 = (0..rows)
        .filter_map(|r| Some(large_c(r)? * i128::from(large_q(r)?)))
        .sum();
    let naive: f64 = (0..rows)
        .filter_map(|r| Some(large_q(r)? as f64 * large_p(r)?))
        .fold(0.0, |a, v| a + v);
    for threads in [1, 2, 8] {
        assert_eq!(
            eval_on_threads(&fx, "SUMX(Sales, Sales[Q] * 3)", threads),
            Value::Integer(int_sum)
        );
        assert_eq!(
            eval_on_threads(&fx, "SUMX(Sales, Sales[C] * Sales[Q])", threads),
            Value::Decimal(dec_sum)
        );
        // An empty filter: no value, BLANK.
        assert_eq!(
            eval_on_threads(
                &fx,
                "CALCULATE(SUMX(Sales, Sales[Q] * Sales[P]), Sales[Q] > 1000)",
                threads
            ),
            Value::Blank
        );
    }
    for src in [
        "SUMX(Sales, Sales[Q] * Sales[P])",
        "AVERAGEX(Sales, Sales[P] - Sales[C])",
        "SUMX(FILTER(Sales, Sales[Q] > 50), Sales[P] / Sales[Q])",
        "CALCULATE(SUMX(Sales, -Sales[P]), Sales[Q] < 20)",
    ] {
        let Value::Double(one) = eval_on_threads(&fx, src, 1) else {
            panic!("{src} is not a real");
        };
        for threads in [2, 8, 8] {
            let Value::Double(many) = eval_on_threads(&fx, src, threads) else {
                panic!("{src} is not a real");
            };
            assert_eq!(many.to_bits(), one.to_bits(), "{src} on {threads} threads");
        }
    }
    let Value::Double(sumx) = eval_on_threads(&fx, "SUMX(Sales, Sales[Q] * Sales[P])", 8) else {
        panic!("SUMX is not a real");
    };
    assert!(
        (sumx - naive).abs() <= naive.abs() * 1e-12,
        "{sumx} vs {naive}"
    );
}

#[test]
fn typed_scan_stops_on_cancel() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::Columnar;
    use crate::eval::Cancel;
    use crate::eval::error::DaxError;

    let fx = large_fixture(3 * pbi_engine::scan::MORSEL + 5);
    let flag = Arc::new(AtomicBool::new(false));
    let opts = EvalOptions {
        cancel: Some(Cancel::Flag(flag.clone())),
        ..EvalOptions::default()
    };
    let interp = Interp::with_options(&fx.snapshot, &fx.model, &opts);
    let env = opts.env();
    let table = interp.iter_table(&env, &parse("Sales").unwrap()).unwrap();
    let sum = Columnar::compile(&interp, &table, &parse("Sales[Q] * Sales[P]").unwrap()).unwrap();
    let totals = sum.sum_numbers(&interp).unwrap().unwrap();
    assert!(matches!(totals.sum(), pbi_engine::Value::Double(_)));
    flag.store(true, Ordering::Relaxed);
    assert!(matches!(sum.sum_numbers(&interp), Err(DaxError::Cancelled)));
}

/// What a condition reads: its own table, and every aggregation that is the same for all rows
/// one time.
#[test]
fn a_condition_works_out_its_aggregations_once() {
    let fx = random_fixture(1);
    let opts = EvalOptions::default();
    let interp = Interp::with_options(&fx.snapshot, &fx.model, &opts);

    for (condition, once) in [
        ("Fact[N] < SUMX(Dim2, Dim2[K2] * [S])", 1),
        (
            "Fact[N] < MAX(Dim2[K2]) + SUMX(FILTER(Dim2, [S] > 1), MAX(Fact[N]))",
            2,
        ),
        ("Fact[N] + 1 IN VALUES(Dim2[K2])", 1),
        ("Fact[N] IN {MAX(Dim2[K2]), Fact[Id]}", 1),
        ("Fact[N] < MAX(Fact[Id], 3)", 0),
    ] {
        let condition = parse(condition).unwrap();
        let read = compared(&interp, &opts.env(), &condition).unwrap();

        assert_eq!(read.totals.len(), once, "{condition:?}");
        assert!(read.columns.iter().all(|(t, _)| t == "Fact"));
    }
}
