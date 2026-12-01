//! Malformed input never panics: it yields a syntax error or diagnostics.
//! A deterministic property test mutates the fixture files (line shuffles,
//! swaps, deletions, duplications, truncations, junk insertion, indentation
//! changes) and checks that parsing never panics, the CST stays lossless,
//! the writer's output always parses, model → TMDL → model is stable, the
//! language service's diagnostics, completions and hovers stay inside the files,
//! and the formatter's output formats to itself and loads to the same model.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use pbi_model::{Model, PropValue, Severity};
use pbi_tmdl::service::{
    FileText, FormatError, FormatOptions, MAX_DIAGNOSTICS, Source, complete, diagnostics, format,
    hover,
};
use pbi_tmdl::{
    IndentStyle, SyntaxError, TmdlError, clear_origins, codes, load_model, parse_file, write_model,
    write_model_preserving,
};

mod common;

fn syntax_kind(text: &str) -> SyntaxError {
    match parse_file("bad.tmdl", text) {
        Err(TmdlError::Syntax { kind, .. }) => kind,
        other => panic!("expected a syntax error for {text:?}, got {other:?}"),
    }
}

#[test]
fn malformed_inputs_are_errors_not_panics() {
    assert!(matches!(
        syntax_kind("table A\n\t\tcolumn B\n"),
        SyntaxError::UnexpectedIndentation { .. }
    ));
    assert!(matches!(
        syntax_kind("\ttable A\n"),
        SyntaxError::UnexpectedIndentation { .. }
    ));
    assert_eq!(
        syntax_kind("table 'Web Sessions\n"),
        SyntaxError::UnterminatedName
    );
    assert_eq!(
        syntax_kind("table Web Sessions\n"),
        SyntaxError::UnexpectedText
    );
    assert_eq!(syntax_kind("table A\n\t)\n"), SyntaxError::ExpectedKeyword);
    assert_eq!(
        syntax_kind("table A\n\tmeasure M = ```\n\t\t\tx\n"),
        SyntaxError::UnterminatedFence
    );
    assert!(matches!(
        syntax_kind("table A\n    column B\n      x\n"),
        SyntaxError::PartialIndentation { .. }
    ));
    let err = parse_file("tables/A.tmdl", "table A\n\tcolumn 'B\n").unwrap_err();
    assert_eq!(
        err.to_string(),
        "tables/A.tmdl:2:9: unterminated quoted name (missing closing `'`)"
    );
}

#[test]
fn empty_and_trivia_only_files() {
    for text in [
        "",
        "\n",
        "\r\n\r\n",
        "\u{feff}",
        "   \n\t\n",
        "// note\n/// orphan\n",
    ] {
        let f = parse_file("e.tmdl", text).unwrap();
        assert!(f.nodes.is_empty());
        assert_eq!(f.to_string(), text);
    }
    let loaded = load_model(&[("e.tmdl".into(), "/// orphan\n".into())]).unwrap();
    assert_eq!(loaded.model, Model::default());
    assert_eq!(loaded.diagnostics[0].code, codes::ORPHAN_DESCRIPTION);
    assert!(load_model(&[]).unwrap().files.is_empty());
}

#[test]
fn unknown_keywords_are_preserved_with_info_diagnostics() {
    let text = "futureThing Foo = 42\n\tsetting: on\n\ntable A\n\tsparkle\n\tglitter: 'x'\n\n\tcolumn B\n\t\tdataType: string\n\t\tisHidden: maybe\n\t\tnewProperty = 1 + 2\n";
    let loaded = load_model(&[("x.tmdl".into(), text.into())]).unwrap();
    let m = &loaded.model;
    let PropValue::Object(thing) = &m.extra["futureThing"] else {
        panic!("futureThing");
    };
    assert_eq!(thing.name.as_deref(), Some("Foo"));
    assert_eq!(thing.expression.as_deref(), Some("42"));
    assert_eq!(thing.properties["setting"], PropValue::Text("on".into()));
    let t = m.table("A").unwrap();
    assert_eq!(t.extra["sparkle"], PropValue::Bool(true));
    assert_eq!(t.extra["glitter"], PropValue::Text("'x'".into()));
    let c = t.column("B").unwrap();
    assert!(!c.is_hidden);
    assert_eq!(c.extra["isHidden"], PropValue::Text("maybe".into()));
    assert_eq!(
        c.extra["newProperty"],
        PropValue::Expression("1 + 2".into())
    );
    let infos = loaded
        .diagnostics
        .iter()
        .filter(|d| d.code == codes::UNMODELED && d.severity == Severity::Info)
        .count();
    assert_eq!(infos, 4);
    assert!(
        loaded
            .diagnostics
            .iter()
            .any(|d| d.code == codes::INVALID_VALUE && d.severity == Severity::Warning)
    );
    let written = write_model(&loaded.model, None);
    let again = load_model(&written).unwrap();
    assert_eq!(normalized(again.model), normalized(loaded.model));
}

#[test]
fn mixed_tabs_and_spaces_parse_with_a_warning() {
    let text = "table A\n\tcolumn B\n\t    dataType: string\n    column C\n";
    let f = parse_file("m.tmdl", text).unwrap();
    assert_eq!(f.to_string(), text);
    assert_eq!(f.nodes[0].children.len(), 2);
    assert_eq!(f.diagnostics[0].code, codes::MIXED_INDENTATION);
}

#[test]
fn crlf_expressions_have_no_carriage_returns() {
    let text =
        "table A\r\n\tmeasure M =\r\n\t\t\tVAR x = 1\r\n\t\t\tRETURN x\r\n\t\tformatString: 0\r\n";
    let loaded = load_model(&[("a.tmdl".into(), text.into())]).unwrap();
    assert_eq!(loaded.files[0].to_string(), text);
    let m = loaded.model.measure("A", "M").unwrap();
    assert_eq!(m.expression, "VAR x = 1\nRETURN x");
    assert_eq!(m.format_string.as_deref(), Some("0"));
}

fn normalized(mut model: Model) -> Model {
    clear_origins(&mut model);
    if let Some(db) = &mut model.database {
        db.origin = None;
    }
    model
}

/// xorshift64* — deterministic, dependency-free.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

fn fixture_files() -> Option<Vec<(String, String)>> {
    let root = std::env::var_os("DASHCRAFT_REFERENCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference"));
    let dir = root.join("examples/acme-outfitters/AcmeOutfitters.SemanticModel/definition");
    if !dir.join("model.tmdl").is_file() {
        println!("SKIP: {} missing", dir.display());
        return None;
    }
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(&dir)
        .into_iter()
        .filter_map(Result::ok)
    {
        if entry.path().extension().is_some_and(|x| x == "tmdl") {
            let rel = entry
                .path()
                .strip_prefix(&dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            files.push((rel, std::fs::read_to_string(entry.path()).unwrap()));
        }
    }
    files.sort();
    Some(files)
}

/// Applies 1–3 random mutations; `pool` supplies lines to splice in.
fn mutate(rng: &mut Rng, text: &str, pool: &[&str]) -> String {
    let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
    const JUNK: &[&str] = &[
        "\t",
        " ",
        "'",
        "=",
        ":",
        "```",
        "///",
        "//",
        "\n",
        "\r\n",
        "\r",
        "x",
        "\"",
        "[",
        "é",
        "ref ",
        "\t\t\t\t\t\t",
        "= ```\n",
        "\u{feff}",
        "\n\tref table X\n",
        "\n\t\ttype: rowNumber\n",
        "\n\tpartition P = entity\n\t\tsource\n\t\t\tentityName: e\n",
        "\n\t\tisHidden: false\n",
        "\n\tcolumn Z =\n",
        "\n\t\tsource = query\n",
        ": ",
        "\n\t\t\t```\n",
    ];
    let rounds = 1 + rng.below(3);
    for _ in 0..rounds {
        let n = lines.len();
        match rng.below(9) {
            0 => {
                for i in (1..n).rev() {
                    lines.swap(i, rng.below(i + 1));
                }
            }
            1 if n > 1 => {
                let (a, b) = (rng.below(n), rng.below(n));
                lines.swap(a, b);
            }
            2 if n > 0 => {
                lines.remove(rng.below(n));
            }
            3 if n > 0 => {
                let i = rng.below(n);
                let dup = lines[i].clone();
                lines.insert(rng.below(n + 1), dup);
            }
            4 => {
                let joined = lines.concat();
                let mut cut = rng.below(joined.len() + 1);
                while !joined.is_char_boundary(cut) {
                    cut -= 1;
                }
                lines = vec![joined[..cut].to_owned()];
            }
            5 if n > 0 => {
                let i = rng.below(n);
                let line = &mut lines[i];
                let mut at = rng.below(line.len() + 1);
                while !line.is_char_boundary(at) {
                    at -= 1;
                }
                line.insert_str(at, JUNK[rng.below(JUNK.len())]);
            }
            8 if !pool.is_empty() => {
                let line = pool[rng.below(pool.len())];
                lines.insert(rng.below(n + 1), format!("{line}\n"));
            }
            6 if n > 0 => {
                let i = rng.below(n);
                if rng.below(2) == 0 {
                    lines[i].insert(0, '\t');
                } else if lines[i].starts_with('\t') {
                    lines[i].remove(0);
                }
            }
            _ if n > 0 => {
                let i = rng.below(n);
                lines[i] = lines[i].replace('\n', "\r\n");
            }
            _ => {}
        }
    }
    lines.concat()
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// The language service's diagnostics stay inside the files (as the `tmdl_service` fuzz
/// target checks).
fn check_diagnostics(set: &[(String, String)], iteration: u64) {
    let sources: Vec<Source> = set.iter().map(|(p, t)| Source::new(p, t)).collect();
    let found = diagnostics(&sources);
    assert!(found.len() <= MAX_DIAGNOSTICS, "iteration {iteration}");
    for d in &found {
        let source = &sources[d.file];
        assert_eq!(d.path, source.path, "iteration {iteration}: {d:?}");
        assert!(
            d.start <= d.end && source.text.get(d.start..d.end).is_some(),
            "iteration {iteration}: range outside {:?}: {d:?}",
            source.path
        );
        assert!(d.line >= 1 && d.column >= 1, "iteration {iteration}: {d:?}");
        assert!(
            d.suggestion.as_deref() != Some(""),
            "iteration {iteration}: {d:?}"
        );
    }
}

/// Completion and hover at a few cursors of file `target` (as the `tmdl_service` fuzz target
/// checks): ranges inside the text on character boundaries, the prefix typed before the cursor,
/// at most the items asked for with distinct, non-empty labels, declarations in the files.
fn check_completion(set: &[(String, String)], target: usize, rng: &mut Rng, iteration: u64) {
    let text = &set[target].1;
    let others: Vec<FileText> = set
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != target)
        .map(|(_, (path, text))| FileText { path, text })
        .collect();
    for offset in [rng.below(text.len() + 1), text.len()] {
        let c = complete(text, offset, &others, 20);
        assert!(
            c.start <= c.end && text.get(c.start..c.end).is_some(),
            "iteration {iteration}: completion range at {offset}: {c:?}"
        );
        assert!(
            text[c.start..].starts_with(&c.prefix) && c.items.len() <= 20,
            "iteration {iteration}: at {offset}: {c:?}"
        );
        let mut labels: Vec<&str> = c.items.iter().map(|i| i.label.as_str()).collect();
        assert!(
            labels.iter().all(|l| !l.is_empty()),
            "iteration {iteration}: {c:?}"
        );
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), c.items.len(), "iteration {iteration}: {c:?}");
        if let Some(h) = hover(text, offset, &others) {
            assert!(
                h.start < h.end && text.get(h.start..h.end).is_some(),
                "iteration {iteration}: hover range at {offset}: {h:?}"
            );
            if let Some(d) = &h.declaration {
                assert!(
                    d.line >= 1 && d.file.is_none_or(|f| f < others.len()),
                    "iteration {iteration}: {h:?}"
                );
            }
        }
    }
}

/// The formatter on file `target` (as the `tmdl_service` fuzz target checks): a syntax error
/// exactly when the file does not parse, otherwise a text that formats to itself and loads to
/// the same model. Returns whether the formatter declined (`Unstable`).
fn check_format(set: &[(String, String)], target: usize, rng: &mut Rng, iteration: u64) -> bool {
    let text = &set[target].1;
    let indent = match rng.below(4) {
        0 => IndentStyle::Spaces(u8::try_from(1 + rng.below(8)).unwrap_or(4)),
        _ => IndentStyle::Tabs,
    };
    let options = FormatOptions {
        indent,
        line_ending: None,
    };
    let parsed = parse_file("", text);
    let out = match format(text, &options) {
        Err(FormatError::Syntax(d)) => {
            assert!(
                parsed.is_err() && d.code == pbi_tmdl::service::codes::SYNTAX,
                "iteration {iteration}: {d:?}"
            );
            return false;
        }
        Err(FormatError::Unstable) => return true,
        Ok(out) => out,
    };
    assert!(
        parsed.is_ok(),
        "iteration {iteration}: formatted a syntax error"
    );
    assert_eq!(
        format(&out, &options).as_ref(),
        Ok(&out),
        "iteration {iteration}: not idempotent; input {text:?}"
    );
    let mut formatted = set.to_vec();
    formatted[target].1 = out;
    let (Ok(before), Ok(after)) = (load_model(set), load_model(&formatted)) else {
        panic!("iteration {iteration}: a formatted file does not load");
    };
    pretty_assertions::assert_eq!(
        normalized(before.model),
        normalized(after.model),
        "iteration {iteration}: formatting changed the model; input {text:?}"
    );
    false
}

/// Cases and seed can be raised for longer local runs:
/// `PBI_TMDL_PROPTEST_CASES=100000 PBI_TMDL_PROPTEST_SEED=7 cargo test -p pbi-tmdl --test robustness`.
#[test]
fn mutated_fixtures_never_panic_and_round_trip() {
    let sample: Vec<(String, String)> = common::DESKTOP_SAMPLE
        .iter()
        .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
        .collect();
    let corpora: Vec<Vec<(String, String)>> = match fixture_files() {
        Some(files) => vec![files, sample],
        None => vec![sample],
    };
    let cases = env_u64("PBI_TMDL_PROPTEST_CASES", 3000);
    let mut rng = Rng(env_u64("PBI_TMDL_PROPTEST_SEED", 0x9E37_79B9_7F4A_7C15).max(1));
    let pool: Vec<&str> = corpora
        .iter()
        .flatten()
        .flat_map(|(_, t)| t.lines())
        .collect();
    let (mut ok, mut errors, mut unstable) = (0, 0, 0);
    for iteration in 0..cases {
        let files = &corpora[rng.below(corpora.len())];
        let mut set = files.clone();
        let target = rng.below(set.len());
        set[target].1 = mutate(&mut rng, &set[target].1, &pool);
        check_diagnostics(&set, iteration);
        check_completion(&set, target, &mut rng, iteration);
        unstable += usize::from(check_format(&set, target, &mut rng, iteration));
        let mutated = &set[target];
        match parse_file(&mutated.0, &mutated.1) {
            Ok(file) => assert_eq!(file.to_string(), mutated.1, "iteration {iteration}"),
            Err(TmdlError::Syntax { .. }) => {
                errors += 1;
                continue;
            }
            Err(e) => panic!("iteration {iteration}: unexpected error {e}"),
        }
        let loaded = load_model(&set).unwrap();
        let written = write_model(&loaded.model, loaded.database.as_ref());
        let reloaded = match load_model(&written) {
            Ok(r) => r,
            Err(e) => panic!(
                "iteration {iteration}: writer output does not parse: {e}\ninput {:?}:\n{}\nwritten:\n{written:#?}",
                mutated.0, mutated.1
            ),
        };
        let preserved =
            write_model_preserving(&loaded.model, loaded.database.as_ref(), &loaded.files);
        let preserved =
            load_model(&preserved).unwrap_or_else(|e| panic!("iteration {iteration}: {e}"));
        let (a, b) = (normalized(loaded.model), normalized(reloaded.model));
        pretty_assertions::assert_eq!(
            &a,
            &normalized(preserved.model),
            "iteration {iteration}: preserving writer changed the model; input {:?}: {:?}",
            mutated.0,
            mutated.1
        );
        pretty_assertions::assert_eq!(
            a,
            b,
            "iteration {iteration}: model changed through the writer; input {:?}: {:?}",
            mutated.0,
            mutated.1
        );
        ok += 1;
    }
    println!("{ok} loaded, {errors} syntax errors, {unstable} not formatted");
    assert!(ok > 100 && errors > 100, "ok {ok}, errors {errors}");
    assert!(
        unstable * 100 <= ok,
        "the formatter declined {unstable} of {ok} files"
    );
}

/// Inputs the `tmdl` fuzz target found (`fuzz/seeds/tmdl/regression-*`): the
/// same invariants as the target.
#[test]
fn fuzz_findings_round_trip() {
    let cases: &[(&str, &str)] = &[
        (
            // A second `calculationGroup` spelled in another case stays an
            // untyped property and must be written after the typed group.
            "regression-calc-group-keyword-case.tmdl",
            "table T\n\tcalculationGroup\n\t\tprecedence: 1\n\n\tcalculationgroup\n\t\tprecedence: 2\n",
        ),
        (
            // An untyped `ref` object whose name follows a bare CR: written as
            // `ref le` it would read back as a `ref` line, so its name is quoted.
            "regression-ref-keyword-object.tmdl",
            "e\t\n    Soruec =\nref\rle\n",
        ),
    ];
    for (name, text) in cases {
        let files = vec![("f0.tmdl".to_owned(), (*text).to_owned())];
        let file = parse_file("f0.tmdl", text).unwrap();
        assert_eq!(&file.to_string(), text, "{name}");
        let loaded = load_model(&files).unwrap();
        let model = normalized(loaded.model.clone());
        let written = write_model(&loaded.model, loaded.database.as_ref());
        pretty_assertions::assert_eq!(
            &model,
            &normalized(load_model(&written).unwrap().model),
            "{name}: model changed through the writer; written: {written:#?}"
        );
        let preserved =
            write_model_preserving(&loaded.model, loaded.database.as_ref(), &loaded.files);
        pretty_assertions::assert_eq!(
            &model,
            &normalized(load_model(&preserved).unwrap().model),
            "{name}: preserving writer changed the model; written: {preserved:#?}"
        );
    }
}
