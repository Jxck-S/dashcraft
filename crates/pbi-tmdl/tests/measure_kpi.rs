//! Measure KPIs and dynamic format strings in TMDL: typed reading
//! (`Measure::kpi`, `Measure::format_string_definition`), a byte-identical
//! round-trip, and edits through `SetMeasureProperties` written back in place
//! in Power BI Desktop's form.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use pbi_model::{Command, Document, Kpi, SetMeasureProperties, SourceInfo};
use pbi_tmdl::{LoadedModel, load_model};
use pretty_assertions::assert_eq;

const PATH: &str = "tables/Sales.tmdl";

const SALES: &str = "table Sales
\tlineageTag: t

\tmeasure Total = SUM(Sales[Amount])
\t\tlineageTag: m

\t\tformatStringDefinition = IF([Total] >= 1000, \"#,0.0,K\", \"0\")

\tmeasure Goal = [Total]
\t\tlineageTag: g

\t\t/// Sales against the goal
\t\tkpi
\t\t\ttargetExpression = [Total] * 1.1
\t\t\tstatusGraphic: Traffic Light - Single
\t\t\tstatusExpression =
\t\t\t\tIF([Goal] >= [Total] * 1.1, 1,
\t\t\t\t    IF([Total] > 0, 0, -1))
\t\t\ttrendGraphic: Standard Arrow
\t\t\ttrendExpression = SIGN([Total])

\t\t\tannotation Note = x

\tcolumn Amount
\t\tdataType: double
\t\tlineageTag: c
\t\tsummarizeBy: sum
\t\tsourceColumn: Amount
";

fn load(text: &str) -> LoadedModel {
    load_model(&[(PATH.to_owned(), text.to_owned())]).unwrap()
}

fn written(loaded: &LoadedModel) -> String {
    loaded
        .write()
        .into_iter()
        .find(|(p, _)| p == PATH)
        .unwrap()
        .1
}

fn edit(loaded: &mut LoadedModel, command: impl Fn(&Document) -> SetMeasureProperties) {
    let mut doc = Document::new(SourceInfo::default());
    doc.model = Some(loaded.model.clone());
    doc.assign_ids();
    command(&doc).apply(&mut doc).unwrap();
    loaded.model = doc.model.unwrap();
}

fn measure_id(doc: &Document, name: &str) -> pbi_model::ObjectId {
    doc.model
        .as_ref()
        .unwrap()
        .measure("Sales", name)
        .unwrap()
        .id
}

#[test]
fn kpis_and_dynamic_format_strings_read_typed_and_round_trip() {
    let loaded = load(SALES);
    let sales = loaded.model.table("Sales").unwrap();
    assert_eq!(
        sales.measures[0].format_string_definition().as_deref(),
        Some("IF([Total] >= 1000, \"#,0.0,K\", \"0\")")
    );
    assert_eq!(sales.measures[0].kpi(), None);
    let kpi = sales.measures[1].kpi().unwrap();
    assert_eq!(
        kpi,
        Kpi {
            description: Some("Sales against the goal".into()),
            target_expression: Some("[Total] * 1.1".into()),
            status_graphic: Some("Traffic Light - Single".into()),
            status_expression: Some(
                "IF([Goal] >= [Total] * 1.1, 1,\n    IF([Total] > 0, 0, -1))".into()
            ),
            trend_graphic: Some("Standard Arrow".into()),
            trend_expression: Some("SIGN([Total])".into()),
            ..Kpi::default()
        }
    );
    assert_eq!(written(&loaded), SALES);
}

#[test]
fn kpi_and_format_string_edits_are_written_in_place() {
    let mut loaded = load(SALES);

    // Changing one KPI member keeps the block's layout and its annotation.
    edit(&mut loaded, |doc| {
        let mut kpi = doc
            .model
            .as_ref()
            .unwrap()
            .measure("Sales", "Goal")
            .unwrap()
            .kpi()
            .unwrap();
        kpi.target_expression = Some("[Total] * 1.2".into());
        kpi.trend_expression = None;
        kpi.trend_graphic = None;
        SetMeasureProperties {
            measure: measure_id(doc, "Goal"),
            kpi: Some(Some(kpi)),
            ..SetMeasureProperties::default()
        }
    });
    let expected = SALES.replace("[Total] * 1.1\n", "[Total] * 1.2\n").replace(
        "\t\t\ttrendGraphic: Standard Arrow\n\t\t\ttrendExpression = SIGN([Total])\n",
        "",
    );
    assert_eq!(written(&loaded), expected);

    // A new KPI and a static format string replacing the dynamic one.
    edit(&mut loaded, |doc| SetMeasureProperties {
        measure: measure_id(doc, "Total"),
        format_string: Some(Some("#,0".into())),
        format_string_definition: Some(None),
        kpi: Some(Some(Kpi {
            target_expression: Some("2000".into()),
            status_graphic: Some("Shapes".into()),
            status_expression: Some("IF([Total] >= 2000, 1, -1)".into()),
            ..Kpi::default()
        })),
        ..SetMeasureProperties::default()
    });
    let text = written(&loaded);
    assert!(
        text.contains(
            "\tmeasure Total = SUM(Sales[Amount])\n\t\tformatString: #,0\n\t\tlineageTag: m\n"
        ),
        "{text}"
    );
    assert!(!text.contains("formatStringDefinition"), "{text}");
    assert!(
        text.contains(
            "\t\tkpi\n\t\t\ttargetExpression = 2000\n\t\t\tstatusGraphic: Shapes\n\t\t\tstatusExpression = IF([Total] >= 2000, 1, -1)\n"
        ),
        "{text}"
    );

    let reloaded = load(&text);
    let sales = reloaded.model.table("Sales").unwrap();
    assert_eq!(sales.measures[0].format_string.as_deref(), Some("#,0"));
    assert_eq!(sales.measures[0].format_string_definition(), None);
    assert_eq!(
        sales.measures[0]
            .kpi()
            .unwrap()
            .status_expression
            .as_deref(),
        Some("IF([Total] >= 2000, 1, -1)")
    );
    assert_eq!(
        sales.measures[1]
            .kpi()
            .unwrap()
            .target_expression
            .as_deref(),
        Some("[Total] * 1.2")
    );

    // Removing both KPIs leaves no `kpi` block.
    for name in ["Total", "Goal"] {
        edit(&mut loaded, |doc| SetMeasureProperties {
            measure: measure_id(doc, name),
            kpi: Some(None),
            ..SetMeasureProperties::default()
        });
    }
    let text = written(&loaded);
    assert!(!text.contains("kpi"), "{text}");
    assert!(!text.contains("annotation Note"), "{text}");
}
