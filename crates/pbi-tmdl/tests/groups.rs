//! Groups and bins: calculated columns with a `GroupingMetadata` extended
//! property (and, for list groups, `relatedColumnDetails`) round-trip
//! byte-identically, and the TOM JSON shape a TMSL reader keeps is written
//! as TMDL `extendedProperty` lines.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use pbi_model::{Column, DataType, Model, Table, json_extended_property};
use pbi_tmdl::{load_model, write_model};
use pretty_assertions::assert_eq;

const PRODUCTS: &str = r#"table Products
	lineageTag: t1

	column Category
		dataType: string
		lineageTag: c1
		summarizeBy: none
		sourceColumn: category

	column 'Category (groups)' =
			SWITCH(
				TRUE,
				'Products'[Category] IN {"Camping",
					"Hiking"},
				"Outdoor",
				"Other"
			)
		dataType: string
		lineageTag: c2
		summarizeBy: none

		relatedColumnDetails
			groupByColumn: Category

		extendedProperty GroupingMetadata = {"version":0,"groupedColumns":[{"Column":{"Expression":{"SourceRef":{"Entity":"Products"}},"Property":"Category"}}]}

		annotation SummarizationSetBy = Automatic

	column 'List Price (bins)' =
			IF(
			  ISBLANK('Products'[List Price]),
			  BLANK(),
			  INT('Products'[List Price] / 50) * 50
			)
		dataType: int64
		formatString: 0
		lineageTag: c3
		summarizeBy: none

		extendedProperty GroupingMetadata = {"version":0,"groupedColumns":[{"Column":{"Expression":{"SourceRef":{"Entity":"Products"}},"Property":"List Price"}}],"binningMetadata":{"binSize":{"value":50.0,"unit":0}}}

		annotation GroupingDesignState = {"Version":0,"Sources":[{"Name":"p","Entity":"Products"}],"GroupedColumns":[{"Column":{"Expression":{"SourceRef":{"Source":"p"}},"Property":"List Price"}}],"BinItem":{"Expression":{"Floor":{"Expression":{"Column":{"Expression":{"SourceRef":{"Source":"p"}},"Property":"List Price"}},"Size":50.0}}}}

	column 'List Price'
		dataType: double
		lineageTag: c4
		summarizeBy: sum
		sourceColumn: list_price

	partition Products = m
		mode: import
		source = #table({"category", "list_price"}, {})
"#;

fn products(files: &[(String, String)]) -> &str {
    &files
        .iter()
        .find(|(p, _)| p == "tables/Products.tmdl")
        .unwrap()
        .1
}

#[test]
fn grouping_metadata_round_trips_byte_identically() {
    let files = vec![("tables/Products.tmdl".to_owned(), PRODUCTS.to_owned())];
    let loaded = load_model(&files).unwrap();
    let t = loaded.model.table("Products").unwrap();
    let group = t.column("Category (groups)").unwrap();
    assert_eq!(group.group_by_columns(), ["Category"]);
    assert_eq!(
        json_extended_property(&group.extra, "GroupingMetadata").unwrap()["groupedColumns"][0]["Column"]
            ["Property"],
        "Category"
    );
    let bins = t.column("List Price (bins)").unwrap();
    assert!(bins.group_by_columns().is_empty());
    assert_eq!(
        json_extended_property(&bins.extra, "GroupingMetadata").unwrap()["binningMetadata"]
            .to_string(),
        r#"{"binSize":{"value":50.0,"unit":0}}"#
    );
    let written = write_model(&loaded.model, None);
    assert_eq!(products(&written), PRODUCTS);
}

#[test]
fn tom_json_extended_properties_are_written_as_tmdl() {
    let mut bins = Column::calculated("Price (bins)", DataType::Int64, "INT('T'[Price] / 5) * 5");
    bins.extra.insert(
        "extendedProperties".into(),
        serde_json::json!([{"type": "json", "name": "GroupingMetadata", "value": {"version": 0, "binningMetadata": {"binSize": {"value": 5.0, "unit": 0}}}}])
            .into(),
    );
    let mut table = Table::new("Products");
    table.columns = vec![Column::data("Price", DataType::Double), bins];
    let model = Model {
        tables: vec![table],
        ..Model::default()
    };
    let written = write_model(&model, None);
    let text = products(&written);
    assert!(
        text.contains(
            "\t\textendedProperty GroupingMetadata = {\"version\":0,\"binningMetadata\":{\"binSize\":{\"value\":5.0,\"unit\":0}}}\n"
        ),
        "{text}"
    );
    assert!(!text.contains("extendedProperties"), "{text}");
    let reloaded = load_model(&written).unwrap();
    let column = reloaded
        .model
        .table("Products")
        .unwrap()
        .column("Price (bins)")
        .unwrap()
        .clone();
    assert_eq!(
        json_extended_property(&column.extra, "GroupingMetadata"),
        Some(
            serde_json::json!({"version": 0, "binningMetadata": {"binSize": {"value": 5.0, "unit": 0}}})
        )
    );
    assert_eq!(products(&write_model(&reloaded.model, None)), text);
}
