//! Q&A linguistic schemas (`pbi_model::Culture` synonyms): a culture's
//! `linguisticMetadata` text read as a typed view, edited and kept in step
//! with renames and deletes.
//!
//! Input: the metadata text (JSON or anything else).
//!
//! Invariants: never panics; an edit of editable metadata keeps it editable
//! and leaves the object with the requested synonyms (ignoring case and
//! order); an edit that changes nothing leaves the text byte-identical.
#![no_main]

use std::collections::BTreeSet;

use libfuzzer_sys::fuzz_target;
use pbi_model::{Culture, MAX_SYNONYM_LEN, MemberShape, SynonymTarget};

fn folded(terms: &[String]) -> BTreeSet<String> {
    terms.iter().map(|t| t.trim().to_lowercase()).collect()
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let mut culture = Culture {
        name: "en-US".to_owned(),
        linguistic_metadata: Some(text.to_owned()),
        ..Culture::default()
    };
    let _ = culture.linguistic_schema();
    let entities = culture.synonym_entities();
    let editable = culture.synonyms_editable();

    let mut targets: Vec<SynonymTarget> = entities
        .iter()
        .filter_map(|e| e.target.clone())
        .take(4)
        .collect();
    targets.push(SynonymTarget::field("Fuzz Table", "Fuzz Field"));
    for target in &targets {
        let current = culture.synonyms(target);
        let before = culture.linguistic_metadata.clone();
        match culture.set_synonyms(target, &current, MemberShape::Tmdl) {
            Ok(false) => assert_eq!(culture.linguistic_metadata, before),
            Ok(true) | Err(_) => {}
        }
        let wanted = vec!["fuzz".to_owned(), current.first().cloned().unwrap_or_default()];
        match culture.set_synonyms(target, &wanted, MemberShape::Tmdl) {
            Ok(_) => {
                assert!(editable, "non-editable metadata was edited");
                assert!(culture.synonyms_editable());
                let mut want = folded(&wanted);
                want.remove("");
                assert_eq!(folded(&culture.synonyms(target)), want);
            }
            Err(_) => assert!(
                !editable
                    || current
                        .first()
                        .is_some_and(|t| t.trim().chars().count() > MAX_SYNONYM_LEN)
            ),
        }
    }

    if let Some(target) = targets.first() {
        let table = target.table.clone();
        let _ = culture.rename_synonym_table(&table, "Renamed");
        if let Some(field) = target.field.clone() {
            let _ = culture.rename_synonym_field("Renamed", &field, "Other");
            let _ = culture.move_synonym_field("Renamed", "Moved", "Other");
            let _ = culture.remove_synonym_field("Moved", "Other");
        }
        let _ = culture.remove_synonym_table("Renamed");
        let _ = culture.synonym_entities();
    }
});
