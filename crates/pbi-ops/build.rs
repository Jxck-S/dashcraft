//! Embeds the built-in report templates (`reference/templates/<id>/`, see
//! `src/commands/template.rs`): generates `$OUT_DIR/templates.rs` with the
//! manifest and every file of each template project.

use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let crate_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let root = crate_dir
        .join("..")
        .join("..")
        .join("reference")
        .join("templates");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", root.display());

    let mut ids = Vec::new();
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        // Template ids are kebab-case folders; skip tool folders (`__pycache__`, …).
        if entry.file_type()?.is_dir() && !name.starts_with(['.', '_']) {
            ids.push(name);
        }
    }
    ids.sort();

    let mut out = String::new();
    writeln!(
        out,
        "/// `reference/templates/templates.json`.\npub(super) static MANIFEST: &str = include_str!({:?});",
        root.join("templates.json").to_string_lossy()
    )?;
    writeln!(
        out,
        "/// (template id, path in the project folder, contents).\npub(super) static FILES: &[(&str, &str, &[u8])] = &["
    )?;
    for id in &ids {
        let mut files = Vec::new();
        collect(&root.join(id), "", &mut files)?;
        files.sort();
        for (rel, path) in files {
            writeln!(
                out,
                "    ({id:?}, {rel:?}, include_bytes!({:?})),",
                path.to_string_lossy()
            )?;
        }
    }
    writeln!(out, "];")?;
    let dest = PathBuf::from(env::var("OUT_DIR")?).join("templates.rs");
    fs::write(dest, out)?;
    Ok(())
}

/// File types a template project may contain; anything else fails the build so
/// stray local files (Desktop caches, OS metadata) are never embedded.
const ALLOWED_EXTENSIONS: &[&str] = &[
    "gitignore",
    "json",
    "pbip",
    "pbir",
    "pbism",
    "platform",
    "svg",
    "tmdl",
];

fn collect(
    dir: &Path,
    prefix: &str,
    files: &mut Vec<(String, PathBuf)>,
) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type()?.is_dir();
        // `.pbi/` holds Desktop's local settings and data cache (gitignored per template).
        if is_dir && name == ".pbi" {
            continue;
        }
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if is_dir {
            collect(&entry.path(), &rel, files)?;
        } else if rel == "thumb.png" {
            // The thumbnail is for galleries, not part of the project.
        } else {
            let ext = rel.rsplit(['.', '/']).next().unwrap_or_default();
            if !ALLOWED_EXTENSIONS.contains(&ext) {
                return Err(format!(
                    "unexpected file in a template project: {} (allowed: {})",
                    entry.path().display(),
                    ALLOWED_EXTENSIONS.join(", ")
                )
                .into());
            }
            files.push((rel, entry.path()));
        }
    }
    Ok(())
}
