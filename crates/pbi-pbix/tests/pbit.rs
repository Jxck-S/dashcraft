// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! PBIT / thin PBIX / PBIX round trips on synthetic inputs, and `check_package` on broken
//! packages.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use pbi_pbix::{
    Extras, Package, PbixError, RemoteModel, ReportParts, check_bytes, check_package, part,
    write_live_pbix, write_pbit, write_pbix, write_thin_pbix,
};

const MODEL: &str = r#"{
  "name": "Sales Model",
  "compatibilityLevel": 1567,
  "model": {
    "culture": "en-US",
    "tables": [
      {
        "name": "Sales",
        "columns": [
          {"name": "Amount", "dataType": "decimal", "sourceColumn": "Amount"},
          {"name": "ProductId", "dataType": "int64", "sourceColumn": "ProductId"}
        ],
        "measures": [{"name": "Total", "expression": "SUM(Sales[Amount])"}]
      },
      {
        "name": "Product",
        "columns": [{"name": "ProductId", "dataType": "int64", "sourceColumn": "ProductId"}]
      }
    ],
    "relationships": [
      {"name": "r1", "fromTable": "Sales", "fromColumn": "ProductId", "toTable": "Product", "toColumn": "ProductId"}
    ]
  }
}
"#;

/// A minimal hand-made PBIR document set (paths relative to the report root).
fn report_docs() -> Vec<(String, Vec<u8>)> {
    let s = "https://developer.microsoft.com/json-schemas/fabric/item/report/definition";
    let doc = |p: &str, v: String| (p.to_string(), v.into_bytes());
    vec![
        doc(
            "definition/pages/p1/visuals/v1/visual.json",
            format!(
                r#"{{"$schema":"{s}/visualContainer/2.0.0/schema.json","name":"v1","position":{{"x":0,"y":0,"z":0,"width":300,"height":200}},"visual":{{"visualType":"card"}}}}"#
            ),
        ),
        doc(
            "definition/pages/p1/page.json",
            format!(
                r#"{{"$schema":"{s}/page/2.1.0/schema.json","name":"p1","displayName":"Page 1","displayOption":"FitToPage","height":720,"width":1280}}"#
            ),
        ),
        doc(
            "definition/pages/pages.json",
            format!(
                r#"{{"$schema":"{s}/pagesMetadata/1.1.0/schema.json","pageOrder":["p1"],"activePageName":"p1"}}"#
            ),
        ),
        doc(
            "definition/report.json",
            format!(r#"{{"$schema":"{s}/report/3.3.0/schema.json","themeCollection":{{}}}}"#),
        ),
        doc(
            "definition/version.json",
            format!(r#"{{"$schema":"{s}/versionMetadata/1.0.0/schema.json","version":"2.0.0"}}"#),
        ),
        (
            "StaticResources/RegisteredResources/logo 1.png".to_string(),
            vec![0x89, b'P', b'N', b'G', 0, 0, 0xFF],
        ),
    ]
}

fn pbit() -> Package {
    write_pbit(MODEL, ReportParts::Pbir(&report_docs()), &Extras::default()).unwrap()
}

fn roundtrip(pkg: &Package) -> Package {
    Package::read_bytes(&pkg.to_bytes().unwrap()).unwrap()
}

fn names(pkg: &Package) -> Vec<&str> {
    pkg.parts.iter().map(|p| p.name.as_str()).collect()
}

fn utf16(s: &str) -> Vec<u8> {
    pbi_pbix::encode_utf16le(s)
}

/// UTF-16LE text without BOM, or `None`.
fn utf16_text(data: &[u8]) -> Option<String> {
    if data.starts_with(&[0xFF, 0xFE]) || !data.len().is_multiple_of(2) {
        return None;
    }
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    String::from_utf16(&units).ok()
}

fn text16(pkg: &Package, name: &str) -> String {
    utf16_text(&pkg.get(name).unwrap().data).unwrap()
}

#[test]
fn pbit_round_trip() {
    let pkg = roundtrip(&pbit());

    assert_eq!(
        names(&pkg),
        [
            "Version",
            "[Content_Types].xml",
            "DataModelSchema",
            "DiagramLayout",
            "Settings",
            "Metadata",
            "Report/StaticResources/RegisteredResources/logo%201.png",
            "Report/definition/version.json",
            "Report/definition/report.json",
            "Report/definition/pages/pages.json",
            "Report/definition/pages/p1/visuals/v1/visual.json",
            "Report/definition/pages/p1/page.json",
        ]
    );
    assert!(pkg.get(part::DATA_MODEL).is_none());
    assert!(pkg.get(part::LEGACY_LAYOUT).is_none());
    assert!(pkg.get(part::SECURITY_BINDINGS).is_none());
    assert!(pkg.get(part::CONNECTIONS).is_none());

    // The schema is the input model (as JSON).
    let schema: serde_json::Value = serde_json::from_str(&text16(&pkg, "DataModelSchema")).unwrap();
    assert_eq!(
        schema,
        serde_json::from_str::<serde_json::Value>(MODEL).unwrap()
    );
    assert_eq!(text16(&pkg, "Version"), "1.32");

    for name in ["DiagramLayout", "Settings", "Metadata"] {
        let t = text16(&pkg, name);
        assert!(
            serde_json::from_str::<serde_json::Value>(&t).is_ok(),
            "{name}"
        );
    }
    let ct = &pkg.get("[Content_Types].xml").unwrap().data;
    assert!(ct.starts_with(b"\xEF\xBB\xBF"));
    // Report documents are carried byte for byte.
    for (path, bytes) in report_docs() {
        let name = format!("Report/{}", path.replace(' ', "%20"));
        assert_eq!(pkg.get(&name).unwrap().data, bytes, "{name}");
    }
    assert!(pkg.parts.iter().all(|p| !p.stored));

    let ct = std::str::from_utf8(ct.get(3..).unwrap()).unwrap();
    for name in ["Version", "DataModelSchema", "DiagramLayout"] {
        assert!(
            ct.contains(&format!(
                r#"<Override PartName="/{name}" ContentType="" />"#
            )),
            "{name}"
        );
    }
    for name in ["Settings", "Metadata"] {
        assert!(ct.contains(&format!(
            r#"<Override PartName="/{name}" ContentType="application/json" />"#
        )));
    }
    assert!(ct.contains(r#"<Default Extension="png" ContentType="" />"#));
    assert!(ct.contains(r#"<Default Extension="json" ContentType="" />"#));
    assert_eq!(check_package(&pkg), Vec::<String>::new());
    assert_eq!(
        check_bytes(&pbit().to_bytes().unwrap()).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn pbit_bytes_are_deterministic_with_fixed_timestamps() {
    let a = pbit().to_bytes().unwrap();
    let b = pbit().to_bytes().unwrap();
    assert_eq!(a, b);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(a)).unwrap();
    for i in 0..zip.len() {
        let f = zip.by_index(i).unwrap();
        let t = f.last_modified().unwrap();
        assert_eq!(
            (
                t.year(),
                t.month(),
                t.day(),
                t.hour(),
                t.minute(),
                t.second()
            ),
            (1980, 1, 1, 0, 0, 0),
            "{}",
            f.name().unwrap()
        );
        assert_eq!(f.compression(), zip::CompressionMethod::Deflated);
    }
}

#[test]
fn a_report_without_pbir_documents_is_refused() {
    let only_resources = vec![("StaticResources/x.png".to_string(), vec![1, 2])];
    assert!(matches!(
        write_pbit(
            MODEL,
            ReportParts::Pbir(&only_resources),
            &Extras::default()
        ),
        Err(PbixError::Unsupported(_))
    ));
    // A page-less PBIR set breaks the loader rule.
    let no_page: Vec<_> = report_docs()
        .into_iter()
        .filter(|(p, _)| !p.starts_with("definition/pages/p1/"))
        .collect();
    assert!(matches!(
        write_pbit(MODEL, ReportParts::Pbir(&no_page), &Extras::default()),
        Err(PbixError::Invalid(_))
    ));
}

#[test]
fn hostile_report_and_carried_paths_are_refused() {
    for path in [
        "../evil.json",
        "definition/../../evil.json",
        "/definition/x.json",
        "C:/definition/x.json",
        "definition\\x.json",
    ] {
        let mut docs = report_docs();
        docs.push((path.to_string(), b"{}".to_vec()));
        assert!(
            matches!(
                write_pbit(MODEL, ReportParts::Pbir(&docs), &Extras::default()),
                Err(PbixError::Document { .. })
            ),
            "{path}"
        );
    }
    for carried in [
        "../DataMashup",
        "SecurityBindings",
        "Settings",
        "_rels/.rels",
    ] {
        let files = vec![(carried.to_string(), vec![0; 4])];
        let extras = Extras {
            carried: &files,
            ..Extras::default()
        };
        assert!(
            matches!(
                write_pbit(MODEL, ReportParts::Pbir(&report_docs()), &extras),
                Err(PbixError::Document { .. })
            ),
            "{carried}"
        );
    }
}

#[test]
fn a_bom_in_a_pbir_document_is_refused() {
    let mut docs = report_docs();
    if let Some((_, data)) = docs.iter_mut().find(|(p, _)| p == "definition/report.json") {
        data.splice(0..0, [0xEF, 0xBB, 0xBF]);
    }
    assert!(matches!(
        write_pbit(MODEL, ReportParts::Pbir(&docs), &Extras::default()),
        Err(PbixError::Document { .. })
    ));
}

fn remote() -> RemoteModel {
    RemoteModel {
        connection: "powerbi://api.powerbi.com/v1.0/myorg/Finance".into(),
        model: "Sales Model".into(),
    }
}

#[test]
fn thin_pbix_round_trip() {
    let pkg = roundtrip(
        &write_thin_pbix(
            ReportParts::Pbir(&report_docs()),
            &remote(),
            &Extras::default(),
        )
        .unwrap(),
    );
    assert_eq!(
        names(&pkg).get(..5).unwrap(),
        [
            "Version",
            "[Content_Types].xml",
            "Connections",
            "Settings",
            "Metadata"
        ]
    );
    assert!(pkg.get(part::DATA_MODEL).is_none());
    assert!(pkg.get(part::DATA_MODEL_SCHEMA).is_none());
    assert!(pkg.get(part::DIAGRAM_LAYOUT).is_none());

    let data = &pkg.get("Connections").unwrap().data;
    assert!(!data.starts_with(b"\xEF\xBB\xBF"));
    let conn: serde_json::Value = serde_json::from_slice(data).unwrap();
    assert_eq!(conn["Version"], 4);
    assert_eq!(
        conn["Connections"][0]["ConnectionType"],
        "analysisServicesDatabaseLive"
    );
    assert_eq!(
        conn["Connections"][0]["ConnectionString"],
        "Data Source=powerbi://api.powerbi.com/v1.0/myorg/Finance;Initial Catalog=Sales Model"
    );
    assert_eq!(text16(&pkg, "Version"), "1.32");
    let ct = std::str::from_utf8(&pkg.get("[Content_Types].xml").unwrap().data).unwrap();
    assert!(ct.contains(r#"<Override PartName="/Connections" ContentType="" />"#));
    assert_eq!(check_package(&pkg), Vec::<String>::new());
}

#[test]
fn thin_pbix_with_a_legacy_report_is_version_1_29() {
    let pkg = write_thin_pbix(
        ReportParts::Legacy {
            layout: r#"{"config":"{}","layoutOptimization":0,"sections":[]}"#,
            resources: &[],
        },
        &remote(),
        &Extras::default(),
    )
    .unwrap();
    assert_eq!(text16(&pkg, "Version"), "1.29");
    assert!(pkg.get(part::LEGACY_LAYOUT).is_some());
}

#[test]
fn thin_pbix_rejects_a_bad_remote() {
    for bad in [
        RemoteModel {
            connection: "Data Source=x".into(),
            model: "m".into(),
        },
        RemoteModel {
            connection: "powerbi://".into(),
            model: "m".into(),
        },
        RemoteModel {
            connection: "powerbi://api.powerbi.com/v1.0/myorg/Finance".into(),
            model: " ".into(),
        },
        RemoteModel {
            connection: "https://example.invalid/finance".into(),
            model: "m".into(),
        },
        RemoteModel {
            connection: "localhost:5000;Roles=Admin".into(),
            model: "m".into(),
        },
    ] {
        assert!(
            write_thin_pbix(ReportParts::Pbir(&report_docs()), &bad, &Extras::default()).is_err(),
            "{bad:?}"
        );
    }
    assert!(
        write_live_pbix(
            ReportParts::Pbir(&report_docs()),
            b"not json",
            &Extras::default()
        )
        .is_err()
    );
}

#[test]
fn thin_pbix_connects_to_an_analysis_services_server() {
    for server in [
        "localhost:51234",
        "asazure://westus.asazure.windows.net/acme",
        r"build-01\TABULAR",
    ] {
        let remote = RemoteModel {
            connection: server.into(),
            model: "Sales Model".into(),
        };
        let pkg = write_thin_pbix(
            ReportParts::Pbir(&report_docs()),
            &remote,
            &Extras::default(),
        )
        .unwrap();
        let conn: serde_json::Value =
            serde_json::from_slice(&pkg.get("Connections").unwrap().data).unwrap();
        assert_eq!(
            conn["Connections"][0]["ConnectionString"],
            format!("Data Source={server};Initial Catalog=Sales Model")
        );
        assert_eq!(
            conn["Connections"][0]["ConnectionType"],
            "analysisServicesDatabaseLive"
        );
    }
}

#[test]
fn pbix_passes_the_data_model_through_and_carries_parts() {
    let data_model: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
    let carried = vec![
        (
            "Connections".to_string(),
            br#"{"Version":3,"Connections":[]}"#.to_vec(),
        ),
        (
            "DAXQueries/Query 1.dax".to_string(),
            b"EVALUATE {1}".to_vec(),
        ),
        (
            "docProps/custom.xml".to_string(),
            b"<?xml version=\"1.0\"?><Properties/>".to_vec(),
        ),
    ];
    let extras = Extras {
        carried: &carried,
        version: Some("1.30"),
        ..Extras::default()
    };
    let pkg = roundtrip(
        &write_pbix(
            data_model.clone(),
            ReportParts::Pbir(&report_docs()),
            &extras,
        )
        .unwrap(),
    );
    let dm = pkg.get(part::DATA_MODEL).unwrap();
    assert!(dm.stored);
    assert_eq!(dm.data, data_model);
    assert!(pkg.get(part::DATA_MODEL_SCHEMA).is_none());
    assert_eq!(
        pkg.get("DAXQueries/Query%201.dax").unwrap().data,
        b"EVALUATE {1}"
    );
    assert!(pkg.get("Connections").is_some());
    let ct = std::str::from_utf8(&pkg.get("[Content_Types].xml").unwrap().data).unwrap();
    assert!(ct.contains(
        r#"<Override PartName="/docProps/custom.xml" ContentType="application/vnd.openxmlformats-officedocument.custom-properties+xml" />"#
    ));
    assert_eq!(text16(&pkg, "Version"), "1.32");
    assert_eq!(check_package(&pkg), Vec::<String>::new());

    assert!(matches!(
        write_pbix(Vec::new(), ReportParts::Pbir(&report_docs()), &extras),
        Err(PbixError::Unsupported(_))
    ));
}

#[test]
fn source_version_settings_and_metadata_are_kept_when_valid() {
    let copilot = vec![("Copilot/settings.json".to_string(), b"{}".to_vec())];
    let extras = Extras {
        version: Some("1.33"),
        settings: Some(
            r#"{"Version":3,"QueriesSettings":{"Version":"2.120.0.0","TypeDetectionEnabled":false}}"#,
        ),
        metadata: Some(r#"{"Version":4,"FileDescription":"x"}"#),
        diagram_layout: Some(r#"{"version":"1.1.0","diagrams":[]}"#),
        carried: &[],
    };
    let pkg = write_pbit(MODEL, ReportParts::Pbir(&report_docs()), &extras).unwrap();
    assert_eq!(text16(&pkg, "Version"), "1.33");
    assert_eq!(text16(&pkg, "Settings"), extras.settings.unwrap());
    assert_eq!(text16(&pkg, "Metadata"), extras.metadata.unwrap());
    assert_eq!(
        text16(&pkg, "DiagramLayout"),
        extras.diagram_layout.unwrap()
    );

    // Refused source values fall back to the defaults; Copilot parts need 1.36.
    let extras = Extras {
        version: Some("1.99"),
        settings: Some(r#"{"Version":4}"#),
        metadata: Some(r#"{"Version":9}"#),
        carried: &copilot,
        ..Extras::default()
    };
    let pkg = write_pbit(MODEL, ReportParts::Pbir(&report_docs()), &extras).unwrap();
    assert_eq!(text16(&pkg, "Version"), "1.36");
    assert_eq!(text16(&pkg, "Settings"), pbi_pbix::SETTINGS_JSON);
    assert_eq!(text16(&pkg, "Metadata"), pbi_pbix::METADATA_JSON);

    let bad_layout = Extras {
        diagram_layout: Some("[]"),
        ..Extras::default()
    };
    assert!(write_pbit(MODEL, ReportParts::Pbir(&report_docs()), &bad_layout).is_err());
}

// ---- check_package on broken packages ----

fn violations_after(edit: impl FnOnce(&mut Package)) -> Vec<String> {
    let mut pkg = pbit();
    edit(&mut pkg);
    check_package(&pkg)
}

type Edit = Box<dyn FnOnce(&mut Package)>;

#[test]
fn check_package_reports_each_loader_rule() {
    let cases: Vec<(&str, Edit)> = vec![
        (
            "Version` is missing",
            Box::new(|p| p.parts.retain(|x| x.name != "Version")),
        ),
        (
            "accepted values",
            Box::new(|p| p.put("Version", utf16("1.37"), false)),
        ),
        (
            "must not start with a BOM",
            Box::new(|p| {
                p.put(
                    "Version",
                    [&[0xFF, 0xFE][..], &utf16("1.32")].concat(),
                    false,
                )
            }),
        ),
        (
            "both exist",
            Box::new(|p| p.put("DataModel", vec![0; 8], true)),
        ),
        (
            "must not coexist",
            Box::new(|p| p.put("Report/Layout", utf16("{}"), false)),
        ),
        (
            "`Version.txt` exists",
            Box::new(|p| p.put("Version.txt", vec![], false)),
        ),
        (
            "larger than 2 MiB",
            Box::new(|p| {
                p.put(
                    "docProps/custom.xml",
                    vec![b' '; 2 * 1024 * 1024 + 1],
                    false,
                )
            }),
        ),
        (
            "`DataMashup` and `UnappliedChanges`",
            Box::new(|p| {
                p.put("DataMashup", vec![0; 20], false);
                p.put("UnappliedChanges", utf16(r#"{"version":"1.0"}"#), false);
            }),
        ),
        (
            "`DataMashup` must start with the 32-bit version 0",
            Box::new(|p| p.put("DataMashup", vec![1; 20], false)),
        ),
        (
            "no content type",
            Box::new(|p| p.put("Extra", vec![], false)),
        ),
        (
            "`[Content_Types].xml` is missing",
            Box::new(|p| p.parts.retain(|x| x.name != "[Content_Types].xml")),
        ),
        (
            "`[Content_Types].xml` is malformed",
            Box::new(|p| p.put("[Content_Types].xml", b"<nope".to_vec(), false)),
        ),
        (
            "`Settings`: `Version`",
            Box::new(|p| p.put("Settings", utf16(r#"{"Version":5}"#), false)),
        ),
        (
            "`QueriesSettings.Version` (the Power Query package version) is missing",
            Box::new(|p| {
                p.put(
                    "Settings",
                    utf16(r#"{"Version":4,"QueriesSettings":{}}"#),
                    false,
                )
            }),
        ),
        (
            "older than 1.0.3207.0",
            Box::new(|p| {
                p.put(
                    "Settings",
                    utf16(r#"{"Version":4,"QueriesSettings":{"Version":"1.0.1"}}"#),
                    false,
                )
            }),
        ),
        (
            "`Metadata`: invalid JSON",
            Box::new(|p| p.put("Metadata", br#"{"Version":5} "#.to_vec(), false)),
        ),
        (
            "has no page",
            Box::new(|p| p.parts.retain(|x| !x.name.contains("/p1/"))),
        ),
        (
            "`Report/definition/version.json` is missing",
            Box::new(|p| p.parts.retain(|x| !x.name.ends_with("/version.json"))),
        ),
        (
            "UTF-8 text must not start with a BOM",
            Box::new(|p| {
                p.put(
                    "Report/definition/report.json",
                    b"\xEF\xBB\xBF{}".to_vec(),
                    false,
                )
            }),
        ),
        (
            "invalid UTF-8",
            Box::new(|p| p.put("Report/definition/report.json", vec![0xC3, 0x28], false)),
        ),
        (
            "`DataModelSchema`: odd byte count",
            Box::new(|p| p.put("DataModelSchema", b"{}x".to_vec(), false)),
        ),
        (
            "duplicate part name",
            Box::new(|p| {
                let mut dup = p.get("Settings").unwrap().clone();
                dup.name = "SETTINGS".into();
                p.parts.push(dup);
            }),
        ),
        (
            "invalid part name",
            Box::new(|p| p.put("../evil.json", b"{}".to_vec(), false)),
        ),
        (
            "invalid part name",
            Box::new(|p| p.put("Report/../../evil.json", b"{}".to_vec(), false)),
        ),
        (
            "invalid part name",
            Box::new(|p| p.put("C:/evil.json", b"{}".to_vec(), false)),
        ),
        (
            "invalid part name",
            Box::new(|p| p.put("/abs.json", b"{}".to_vec(), false)),
        ),
    ];
    for (expected, edit) in cases {
        let v = violations_after(edit);
        assert!(
            v.iter().any(|m| m.contains(expected)),
            "expected `{expected}` in {v:?}"
        );
    }
}

/// Rules no black-box run settled are not enforced: the `Connections` version range, the encoding
/// of `DiagramState` and `Report/MobileState`, and `<part>.txt` siblings other than `Version.txt`.
#[test]
fn check_package_leaves_unverified_rules_alone() {
    let v = violations_after(|p| {
        p.put("Connections", br#"{"Version":7}"#.to_vec(), false);
        p.put("DiagramState", b"{}".to_vec(), false);
        p.put("Report/MobileState", b"{}".to_vec(), false);
        p.put("DataModelSchema.txt", vec![], false);
    });
    for name in [
        "Connections",
        "DiagramState",
        "MobileState",
        "DataModelSchema.txt",
    ] {
        assert!(
            !v.iter()
                .any(|m| m.contains(name) && !m.contains("no content type")),
            "{name}: {v:?}"
        );
    }
}

#[test]
fn check_package_never_panics_on_garbage() {
    let mut pkg = Package::default();
    for name in [
        "Version",
        "[Content_Types].xml",
        "Settings",
        "Metadata",
        "Connections",
        "UnappliedChanges",
        "DataMashup",
        "Report/definition/x.json",
        "DataModelSchema",
    ] {
        pkg.put(name, vec![0xFF, 0xD8, 0x00], false);
    }
    assert!(!check_package(&pkg).is_empty());
    assert!(!check_package(&Package::default()).is_empty());
    assert!(check_bytes(b"not a zip").is_err());
    for garbage in [&b""[..], b"PK\x05\x06", b"PK\x03\x04\x14\x00\x00\x00"] {
        pbi_pbix::fuzz_check(garbage);
    }
}

#[test]
fn a_zip_with_a_traversal_entry_is_reported() {
    let mut pkg = pbit();
    pkg.put("../outside.json", b"{}".to_vec(), false);
    let bytes = pkg.to_bytes().unwrap();
    let found = check_bytes(&bytes).unwrap();
    assert!(
        found
            .iter()
            .any(|m| m.contains("`../outside.json`: invalid part name")),
        "{found:?}"
    );
}
