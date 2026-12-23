//! Culture translations (M11.7): the typed view over a `cultureInfo`'s
//! `translations` block, canonical writer output, edits and lossless
//! round-trips through the TMSL shape.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use pbi_model::{MemberShape, TranslationKind, TranslationProperty, TranslationTarget};
use pbi_tmdl::{load_model, write_model};
use pretty_assertions::assert_eq;

/// A culture with translations in canonical (writer) form.
const PT: &str = "cultureInfo pt-PT
	translations

		model Model
			caption: Modelo

			table Sales
				caption: Vendas
				description: As vendas

				column 'Sales Amount'
					caption: Montante
					displayFolder: Valores

				measure Total
					caption: Total geral

				hierarchy Geo
					caption: Geografia

					level Country
						caption: País

	annotation Origin = test
";

fn files(text: &str) -> Vec<(String, String)> {
    vec![("cultures/pt-PT.tmdl".to_owned(), text.to_owned())]
}

fn culture_file(written: &[(String, String)]) -> Option<&str> {
    written
        .iter()
        .find(|(p, _)| p == "cultures/pt-PT.tmdl")
        .map(|(_, t)| t.as_str())
}

#[test]
fn translations_are_typed_and_the_writer_is_a_fixpoint() {
    let loaded = load_model(&files(PT)).unwrap();
    let c = &loaded.model.cultures[0];
    assert_eq!(c.translation_shape(), Some(MemberShape::Tmdl));
    let got: Vec<(String, Option<String>)> = c
        .translations()
        .into_iter()
        .map(|t| (t.target.label(), t.caption))
        .collect();
    let want = [
        ("the model", "Modelo"),
        ("table 'Sales'", "Vendas"),
        ("column 'Sales'[Sales Amount]", "Montante"),
        ("measure 'Sales'[Total]", "Total geral"),
        ("hierarchy 'Sales'[Geo]", "Geografia"),
        ("level 'Country' of 'Sales'[Geo]", "País"),
    ]
    .map(|(l, c)| (l.to_owned(), Some(c.to_owned())));
    assert_eq!(got, want);
    let column = TranslationTarget::member(TranslationKind::Column, "Sales", "Sales Amount");
    let t = c.translation(&column).unwrap();
    assert_eq!(t.display_folder.as_deref(), Some("Valores"));
    assert_eq!(
        c.translation(&TranslationTarget::table("sales"))
            .unwrap()
            .description
            .as_deref(),
        Some("As vendas")
    );
    assert_eq!(culture_file(&loaded.write()), Some(PT));
    assert_eq!(culture_file(&write_model(&loaded.model, None)), Some(PT));
}

#[test]
fn edits_are_written_and_clearing_everything_drops_the_block() {
    let mut loaded = load_model(&files(PT)).unwrap();
    let c = &mut loaded.model.cultures[0];
    let total = TranslationTarget::member(TranslationKind::Measure, "Sales", "Total");
    assert!(c.set_translation(
        &total,
        TranslationProperty::Description,
        Some("Soma: \"todas\" as vendas"),
        MemberShape::Tmdl,
        "Model",
    ));
    let written = loaded.write();
    let text = culture_file(&written).unwrap();
    let reloaded = load_model(&files(text)).unwrap();
    assert_eq!(
        reloaded.model.cultures[0]
            .translation(&total)
            .unwrap()
            .description
            .as_deref(),
        Some("Soma: \"todas\" as vendas")
    );

    let c = &mut loaded.model.cultures[0];
    for t in c.translations() {
        for p in TranslationProperty::ALL {
            c.set_translation(&t.target, p, None, MemberShape::Tmdl, "Model");
        }
    }
    assert!(c.translations().is_empty());
    assert_eq!(
        culture_file(&loaded.write()),
        Some("cultureInfo pt-PT\n\n\tannotation Origin = test\n")
    );
}

#[test]
fn translations_survive_the_tmsl_shape() {
    let loaded = load_model(&files(PT)).unwrap();
    let mut c = loaded.model.cultures[0].clone();
    c.convert_shape(MemberShape::Tmsl);
    assert_eq!(c.translation_shape(), Some(MemberShape::Tmsl));
    assert_eq!(c.translations(), loaded.model.cultures[0].translations());
    c.convert_shape(MemberShape::Tmdl);
    let mut model = loaded.model.clone();
    model.cultures[0] = c;
    assert_eq!(culture_file(&write_model(&model, None)), Some(PT));
}
