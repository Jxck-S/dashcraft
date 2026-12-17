//! In-place save of a PBIP project (M6; ADR-0013, ADR-0014).
//!
//! [`save_in_place`] writes the edits of a document back into the PBIP
//! project folder it was opened from:
//!
//! - **Only what changed.** The project is serialized twice with
//!   [`pbip_files`](crate::pbip_files): as it was opened or last saved (the
//!   baseline) and as it is now. Only files whose bytes differ are written,
//!   and files the baseline produced that the current state no longer does
//!   (the `.tmdl` file of a renamed table) are deleted. Files DashCraft does
//!   not produce (`.pbi/` settings and caches, unknown files) are never
//!   touched.
//! - **Report references follow renames.** Net table, column and measure
//!   renames (matched by object id; for objects deleted since, read from
//!   the report fields that still name them) are applied to the PBIR files
//!   (`report.json`, `page.json`, `visual.json` and other JSON files under
//!   `definition/`, such as bookmarks), and moved or resized visuals get
//!   their `position` patched. Report-level measures
//!   (`reportExtensions.json`) get their tables, measure references and
//!   DAX (rewritten by the rename) written back. Report changes that cannot
//!   be written yet (a legacy `report.json` layout, whose report-level
//!   measures are not read) are refused, never dropped.
//! - **External changes are conflicts.** A [`ProjectFingerprint`] of the
//!   project files is taken at open and updated by every save; if the files
//!   changed on disk since, the save is refused with the changed paths
//!   ([`CoreError::Conflict`]) unless `overwrite` is set. With `overwrite`,
//!   files DashCraft writes get the document's version; files it does not
//!   know are left alone.
//! - **Atomic files.** Each file is written to a temporary file in its
//!   folder and renamed into place. A failure part-way returns
//!   [`CoreError::PartialSave`] with the files already written; the next
//!   save writes the rest.
//!
//! [`save_as_project`] writes an edited document from any readable source
//! (PBIP, PBIX, PBIT, `model.bim`, …) as a new PBIP project and reads it
//! back as the baseline of later in-place saves; [`edited_document`] is the
//! edited document both saves (and the exports) write.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hasher};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use pbi_model::{
    Document, FieldExpr, Filter, Model, ObjectId, Page, Position, Rename, Report, SourceFormat,
    Visual, names_eq,
};
use pbi_pbir::{
    JsonStyle, PbirFile, PbirPage, PbirReport, PbirVisual, ReportExtensionsJson,
    pbir_page_from_model, pbir_visual_from_model, query_state_from_projections,
    sort_definition_from_items, visual_interactions_to_pbir,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Number, Value};
use walkdir::WalkDir;

use crate::error::CoreError;
use crate::reader::{ModelSource, OpenOptions, OpenedDocument, ReportSource};
use crate::save::{PbipOutput, pbip_output};

/// Most files a fingerprint tracks.
const MAX_FILES: usize = 100_000;
/// Most bytes a fingerprint reads.
const MAX_BYTES: u64 = 4 << 30;
/// Folders never tracked or written: Desktop's local settings and caches,
/// version control.
const IGNORED_DIRS: &[&str] = &[".pbi", ".git", "node_modules"];
/// Project structure files an in-place save never creates (they are
/// generated with random ids when missing). `diagramLayout.json` is not
/// one: a project without one gets it when its Model view layout is edited.
const STRUCTURE_FILES: &[&str] = &[".platform", "definition.pbism", "definition.pbir"];

/// How a project file changed on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Added,
    Modified,
    Removed,
}

/// A project file that changed on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    /// Path relative to the project folder (`/`-separated).
    pub path: String,
    pub change: ChangeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    hash: u64,
}

/// Length and content hash of every file of a PBIP project (the `.pbip`
/// file, `.gitignore` and the model and report folders, without `.pbi/`),
/// to detect changes made by other programs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectFingerprint {
    /// Comparison key (lowercase on case-insensitive file systems) →
    /// (path as found, stamp).
    files: BTreeMap<String, (String, FileStamp)>,
}

impl ProjectFingerprint {
    /// Scans the project `doc` was opened from.
    ///
    /// # Errors
    /// [`CoreError::Save`] if `doc` is not a PBIP project opened from a
    /// folder, or has too many files; [`CoreError::Io`] on read failures.
    pub fn scan(doc: &OpenedDocument) -> Result<Self, CoreError> {
        Project::of(doc)?.scan()
    }

    /// Number of files tracked.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// `true` if no file is tracked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The files that differ between `self` and `newer`, by path.
    #[must_use]
    pub fn changes(&self, newer: &Self) -> Vec<FileChange> {
        let mut out = Vec::new();
        for (key, (path, stamp)) in &self.files {
            match newer.files.get(key) {
                None => out.push(FileChange {
                    path: path.clone(),
                    change: ChangeKind::Removed,
                }),
                Some((_, now)) if now != stamp => out.push(FileChange {
                    path: path.clone(),
                    change: ChangeKind::Modified,
                }),
                Some(_) => {}
            }
        }
        for (key, (path, _)) in &newer.files {
            if !self.files.contains_key(key) {
                out.push(FileChange {
                    path: path.clone(),
                    change: ChangeKind::Added,
                });
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out
    }

    fn record(&mut self, path: &str, bytes: &[u8]) {
        if let Ok(stamp) = stamp(bytes, &mut [0u8; 8 * 1024]) {
            self.files.insert(key(path), (path.to_owned(), stamp));
        }
    }

    fn forget(&mut self, path: &str) {
        self.files.remove(&key(path));
    }
}

fn key(path: &str) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        path.to_lowercase()
    } else {
        path.to_owned()
    }
}

fn stamp(mut reader: impl Read, buf: &mut [u8]) -> io::Result<FileStamp> {
    let mut hasher = DefaultHasher::new();
    let mut len = 0u64;
    loop {
        let n = reader.read(buf)?;
        if n == 0 {
            break;
        }
        let chunk = buf.get(..n).unwrap_or_default();
        hasher.write(chunk);
        len = len.saturating_add(n as u64);
    }
    hasher.write_u64(len);
    Ok(FileStamp {
        len,
        hash: hasher.finish(),
    })
}

/// Stamps `files` (absolute path, relative path), in order. Opening files
/// dominates (an antivirus scans each one on Windows), so larger projects
/// are read on a few threads.
fn stamp_files(files: &[(PathBuf, String)]) -> Result<Vec<FileStamp>, CoreError> {
    const MIN_FILES_PER_THREAD: usize = 16;
    fn stamp_all(files: &[(PathBuf, String)]) -> Result<Vec<FileStamp>, CoreError> {
        let mut buf = vec![0u8; 64 * 1024];
        files
            .iter()
            .map(|(abs, _)| {
                let file = File::open(abs).map_err(|e| CoreError::io(abs, e))?;
                stamp(file, &mut buf).map_err(|e| CoreError::io(abs, e))
            })
            .collect()
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let per_thread = files.len().div_ceil(threads).max(MIN_FILES_PER_THREAD);
    if files.len() <= per_thread {
        return stamp_all(files);
    }
    std::thread::scope(|scope| {
        let handles: Vec<_> = files
            .chunks(per_thread)
            .map(|chunk| scope.spawn(move || stamp_all(chunk)))
            .collect();
        let mut out = Vec::with_capacity(files.len());
        for handle in handles {
            let stamps = handle
                .join()
                .map_err(|_| CoreError::Save("the project scan stopped unexpectedly".into()))??;
            out.extend(stamps);
        }
        Ok(out)
    })
}

/// The result of [`save_in_place`].
#[derive(Debug)]
pub struct SaveOutcome {
    /// Files written, relative to the project folder.
    pub written: Vec<String>,
    /// Files deleted (e.g. the `.tmdl` file of a renamed table).
    pub deleted: Vec<String>,
    /// External changes found before the save (and overwritten or kept,
    /// since the save had `overwrite`).
    pub overwritten: Vec<FileChange>,
    /// The saved state: the baseline of the next save.
    pub saved: OpenedDocument,
}

/// Saves `current` (an edited state of `baseline.document`) into the PBIP
/// project `baseline` was opened from. `fingerprint` is the project's
/// fingerprint at open or after the last save; it is updated to the state
/// after this save (also when the save fails part-way).
///
/// # Errors
/// - [`CoreError::Conflict`] when project files changed on disk since the
///   fingerprint and `overwrite` is not set (nothing is written);
/// - [`CoreError::Save`] when `baseline` is not a PBIP project opened from
///   a folder, or the edits contain report changes that cannot be written
///   in place yet (nothing is written);
/// - [`CoreError::PartialSave`] when a write or delete failed part-way;
/// - [`CoreError::Io`] when the project cannot be scanned.
pub fn save_in_place(
    baseline: &OpenedDocument,
    fingerprint: &mut ProjectFingerprint,
    current: &Document,
    overwrite: bool,
) -> Result<SaveOutcome, CoreError> {
    let project = Project::of(baseline)?;
    let now = project.scan()?;
    let changes = fingerprint.changes(&now);
    if !changes.is_empty() && !overwrite {
        return Err(CoreError::Conflict { changes });
    }

    let mut synced = edited_document(baseline, current)?;
    let before = pbip_output(baseline)?;
    let after = pbip_output(&synced)?;
    check_layout(&before)?;
    check_layout(&after)?;
    let plan = Plan::new(baseline, &before, &after, &changes, overwrite);

    let mut next = now;
    let mut written = Vec::new();
    let mut deleted = Vec::new();
    let result = (|| {
        for path in &plan.early_deletes {
            project.delete(path)?;
            next.forget(path);
            deleted.push(path.clone());
        }
        for (path, bytes) in &plan.writes {
            let abs = project.path(path)?;
            let same = fs::read(&abs).is_ok_and(|disk| disk == *bytes);
            if !same {
                write_atomic(&abs, bytes).map_err(|e| (path.clone(), e.to_string()))?;
                written.push(path.clone());
            }
            next.record(path, bytes);
        }
        for path in &plan.late_deletes {
            if project.delete(path)? {
                deleted.push(path.clone());
            }
            next.forget(path);
        }
        Ok::<(), (String, String)>(())
    })();
    *fingerprint = next;
    if let Err((failed, message)) = result {
        return Err(CoreError::PartialSave {
            written,
            deleted,
            failed,
            message,
        });
    }
    refresh_sources(&mut synced, &after);
    Ok(SaveOutcome {
        written,
        deleted,
        overwritten: changes,
        saved: synced,
    })
}

/// `baseline` (a document as opened or last saved) with the model and
/// reports of `current` (an edited state of `baseline.document`), its PBIR
/// report sources updated to match: net table, column and measure renames
/// applied to the report JSON and moved or resized visuals patched. This
/// is what [`save_in_place`] and [`save_as_project`] write, and what
/// [`pbip_files`](crate::pbip_files) and [`pbit_bytes`](crate::pbit_bytes)
/// need to export a document with unsaved edits.
///
/// # Errors
/// [`CoreError::Save`] when the reports have changes that cannot be
/// written yet: report changes other than renames and visual positions,
/// or any change to a legacy layout (`report.json`, PBIX `Layout`).
pub fn edited_document(
    baseline: &OpenedDocument,
    current: &Document,
) -> Result<OpenedDocument, CoreError> {
    let renames = match (&baseline.document.model, &current.model) {
        (Some(old), Some(new)) => {
            net_renames(old, new, &baseline.document.reports, &current.reports)
        }
        _ => Vec::new(),
    };
    let renamed = renamed_reports(&baseline.document, &renames);
    let expected = expected_reports(&renamed, current);
    check_reports(&expected, &current.reports)?;
    let mut edited = baseline.clone();
    edited.report_sources = sync_reports(baseline, &renamed, &expected, &renames)?;
    edited.document = current.clone();
    Ok(edited)
}

/// The result of [`save_as_project`].
#[derive(Debug)]
pub struct SaveAsOutcome {
    /// Files written, relative to the output folder.
    pub written: Vec<String>,
    /// Bytes written.
    pub bytes: u64,
    /// The `.pbip` file, relative to the output folder.
    pub pbip_file: String,
    /// The new project as read back, carrying the document `current` (its
    /// ids, model and reports): the baseline of the next in-place save.
    pub saved: OpenedDocument,
    /// Fingerprint of the new project.
    pub fingerprint: ProjectFingerprint,
}

/// Saves `current` (an edited state of `baseline.document`, from any
/// readable source) as a new PBIP project in `out_dir` (created if
/// missing), then reads the project back as the baseline of later
/// in-place saves ([`save_in_place`]). Each file is written atomically;
/// data caches and files DashCraft does not produce are not written (a
/// PBIX's imported data is not carried over).
///
/// # Errors
/// - [`CoreError::Save`] when `out_dir` is not a folder, is not empty and
///   `overwrite` is not set, or the edits contain report changes that
///   cannot be written yet ([`edited_document`]); nothing is written;
/// - [`CoreError::PartialSave`] when a write failed part-way;
/// - [`CoreError::Io`] or a reader error when the project cannot be read
///   back.
pub fn save_as_project(
    baseline: &OpenedDocument,
    current: &Document,
    out_dir: &Path,
    overwrite: bool,
    opts: &OpenOptions,
) -> Result<SaveAsOutcome, CoreError> {
    let edited = edited_document(baseline, current)?;
    let out = pbip_output(&edited)?;
    match fs::metadata(out_dir) {
        Ok(meta) if !meta.is_dir() => {
            return Err(CoreError::Save(format!(
                "{} exists and is not a folder",
                out_dir.display()
            )));
        }
        Ok(_) => {
            let mut entries = fs::read_dir(out_dir).map_err(|e| CoreError::io(out_dir, e))?;
            if !overwrite && entries.next().is_some() {
                return Err(CoreError::Save(format!(
                    "{} is not empty (set overwrite to write into it)",
                    out_dir.display()
                )));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(CoreError::io(out_dir, e)),
    }
    let pbip_file = out
        .files
        .iter()
        .map(|(path, _)| path)
        .find(|p| !p.contains('/') && p.to_ascii_lowercase().ends_with(".pbip"))
        .cloned()
        .ok_or_else(|| CoreError::Save("the project has no .pbip file".into()))?;
    fs::create_dir_all(out_dir).map_err(|e| CoreError::io(out_dir, e))?;
    let mut written = Vec::with_capacity(out.files.len());
    let mut bytes = 0u64;
    for (path, data) in &out.files {
        let result = safe_path(out_dir, path)
            .and_then(|abs| write_atomic(&abs, data).map_err(|e| (path.clone(), e.to_string())));
        if let Err((failed, message)) = result {
            return Err(CoreError::PartialSave {
                written,
                deleted: Vec::new(),
                failed,
                message,
            });
        }
        written.push(path.clone());
        bytes = bytes.saturating_add(data.len() as u64);
    }

    let mut saved = crate::reader::open_path(&out_dir.join(&pbip_file), opts)?;
    if saved.document.model.is_some() != current.model.is_some()
        || saved.report_sources.len() != current.reports.len()
    {
        return Err(CoreError::Save(format!(
            "the project written to {} does not read back with the same model and reports",
            out_dir.display()
        )));
    }
    let mut document = current.clone();
    document.source = saved.document.source.clone();
    document.model_status = saved.document.model_status.clone();
    document.diagnostics = std::mem::take(&mut saved.document.diagnostics);
    document.extra_parts = std::mem::take(&mut saved.document.extra_parts);
    // TMSL keeps typed properties in its extras too; the TMDL just written
    // has them once, as later in-place saves must.
    if let (Some(model), Some(ModelSource::Tmsl { .. })) =
        (document.model.as_mut(), &baseline.model_source)
    {
        crate::reader::strip_tmsl_shadows(model);
    }
    for (report, read) in document.reports.iter_mut().zip(&saved.document.reports) {
        report.dataset_reference = read.dataset_reference.clone();
    }
    saved.document = document;
    let fingerprint = Project::of(&saved)?.scan()?;
    Ok(SaveAsOutcome {
        written,
        bytes,
        pbip_file,
        saved,
        fingerprint,
    })
}

// ---------------------------------------------------------------------------
// The project folder
// ---------------------------------------------------------------------------

struct Project {
    root: PathBuf,
    /// Tracked files and folders, relative to `root`.
    scopes: Vec<String>,
}

impl Project {
    fn of(doc: &OpenedDocument) -> Result<Self, CoreError> {
        let refuse = |why: &str| {
            Err(CoreError::Save(format!(
                "{why}; save it as a new PBIP project instead"
            )))
        };
        if doc.document.source.format != SourceFormat::Pbip {
            return refuse("only a PBIP project can be saved in place");
        }
        let Some(root) = doc.container.root_dir() else {
            return refuse("the project was not opened from a folder");
        };
        let Some(pbip) = doc.detection.parts.pbip_file.clone() else {
            return refuse("the project has no .pbip file");
        };
        let mut scopes = vec![pbip, ".gitignore".to_owned()];
        let models = doc
            .model_source
            .iter()
            .chain(doc.extra_models.iter().map(|m| &m.source));
        for source in models {
            if !same_container(source.container(), &doc.container) {
                return refuse("a semantic model is outside the project folder");
            }
            scopes.push(source.folder().to_owned());
        }
        scopes.extend(doc.report_sources.iter().map(|s| s.folder().to_owned()));
        if scopes.iter().any(String::is_empty) {
            return refuse("an item of the project is not in its own folder");
        }
        Ok(Self {
            root: root.to_path_buf(),
            scopes,
        })
    }

    fn scan(&self) -> Result<ProjectFingerprint, CoreError> {
        // List first, refusing oversized projects before reading anything,
        // then read and hash.
        let mut found: Vec<(PathBuf, String)> = Vec::new();
        let mut listed = 0u64;
        let mut add = |abs: PathBuf, len: u64, found: &mut Vec<(PathBuf, String)>| {
            let Some(rel) = relative(&self.root, &abs) else {
                return Ok(());
            };
            if found.len() >= MAX_FILES {
                return Err(CoreError::Save(format!(
                    "the project has more than {MAX_FILES} files to track"
                )));
            }
            listed = listed.saturating_add(len);
            if listed > MAX_BYTES {
                return Err(too_many_bytes());
            }
            found.push((abs, rel));
            Ok(())
        };
        for scope in &self.scopes {
            let start = self.root.join(scope);
            let meta = match fs::symlink_metadata(&start) {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(CoreError::io(&start, e)),
            };
            if meta.is_file() {
                add(start, meta.len(), &mut found)?;
                continue;
            }
            if !meta.is_dir() {
                continue;
            }
            let walk = WalkDir::new(&start)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    !(e.depth() > 0
                        && e.file_type().is_dir()
                        && e.file_name()
                            .to_str()
                            .is_some_and(|n| IGNORED_DIRS.contains(&n)))
                });
            for entry in walk {
                let entry = entry.map_err(|e| {
                    CoreError::Save(format!("cannot scan {}: {e}", start.display()))
                })?;
                if entry.file_type().is_file() {
                    let len = entry.metadata().map_or(0, |m| m.len());
                    add(entry.into_path(), len, &mut found)?;
                }
            }
        }
        let stamps = stamp_files(&found)?;
        let mut out = ProjectFingerprint::default();
        let mut total = 0u64;
        for ((_, rel), stamp) in found.into_iter().zip(stamps) {
            // Files may have grown since they were listed.
            total = total.saturating_add(stamp.len);
            if total > MAX_BYTES {
                return Err(too_many_bytes());
            }
            out.files.insert(key(&rel), (rel, stamp));
        }
        Ok(out)
    }

    /// The absolute path of `rel`, refusing unsafe paths and symbolic
    /// links anywhere under the project folder.
    fn path(&self, rel: &str) -> Result<PathBuf, (String, String)> {
        safe_path(&self.root, rel)
    }

    /// Deletes `rel` if it exists. Returns whether it did.
    fn delete(&self, rel: &str) -> Result<bool, (String, String)> {
        let abs = self.path(rel)?;
        match fs::remove_file(&abs) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err((rel.to_owned(), e.to_string())),
        }
    }
}

fn same_container(
    a: &Arc<dyn crate::container::Container>,
    b: &Arc<dyn crate::container::Container>,
) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

/// The absolute path of `rel` under `root`, refusing unsafe paths and
/// symbolic links anywhere below `root`. Errors are `(rel, message)`.
fn safe_path(root: &Path, rel: &str) -> Result<PathBuf, (String, String)> {
    let refuse = |why: &str| (rel.to_owned(), why.to_owned());
    let rel_path = Path::new(rel);
    if rel.is_empty()
        || !rel_path
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(refuse("refusing to write an unsafe path"));
    }
    let mut abs = root.to_path_buf();
    for c in rel_path.components() {
        abs.push(c);
        if fs::symlink_metadata(&abs).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(refuse("refusing to write through a symbolic link"));
        }
    }
    Ok(abs)
}

fn too_many_bytes() -> CoreError {
    CoreError::Save(format!(
        "the project has more than {MAX_BYTES} bytes to track"
    ))
}

/// `abs` relative to `root`, `/`-separated (`None` outside `root` or for
/// non-UTF-8 names).
fn relative(root: &Path, abs: &Path) -> Option<String> {
    let rel = abs.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = rel
        .components()
        .map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect();
    let parts = parts?;
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn utf8_prefix(s: &str, max_bytes: usize) -> &str {
    let mut end = max_bytes.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Writes `bytes` to a temporary file next to `path`, then renames it
/// into place.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("the path has no folder"))?;
    fs::create_dir_all(dir)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let prefix = utf8_prefix(name, 48);
    let prefix = if prefix.is_empty() { "file" } else { prefix };
    let mut attempt = 0u32;
    let (temp, mut file) = loop {
        let temp = dir.join(format!(
            ".{prefix}.dashcraft-{}-{attempt}.tmp",
            std::process::id()
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(file) => break (temp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => attempt += 1,
            Err(e) => return Err(e),
        }
    };
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = written.and_then(|()| fs::rename(&temp, path)) {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// What to write
// ---------------------------------------------------------------------------

struct Plan {
    /// Old paths of files whose new path differs only in case: deleted
    /// before the writes so the new name sticks on any file system.
    early_deletes: Vec<String>,
    writes: Vec<(String, Vec<u8>)>,
    late_deletes: Vec<String>,
}

impl Plan {
    fn new(
        baseline: &OpenedDocument,
        before: &PbipOutput,
        after: &PbipOutput,
        changes: &[FileChange],
        overwrite: bool,
    ) -> Self {
        let before_bytes: HashMap<&str, &[u8]> = before
            .files
            .iter()
            .map(|(p, b)| (p.as_str(), b.as_slice()))
            .collect();
        let after_exact: HashSet<&str> = after.files.iter().map(|(p, _)| p.as_str()).collect();
        let after_folded: HashSet<String> =
            after.files.iter().map(|(p, _)| p.to_lowercase()).collect();
        let changed_on_disk: HashSet<String> = changes.iter().map(|c| key(&c.path)).collect();

        let mut early_deletes = Vec::new();
        let mut late_deletes = Vec::new();
        for (path, _) in &before.files {
            if after_exact.contains(path.as_str()) {
                continue;
            }
            if after_folded.contains(&path.to_lowercase()) {
                early_deletes.push(path.clone());
            } else {
                late_deletes.push(path.clone());
            }
        }
        let mut writes = Vec::new();
        for (path, bytes) in &after.files {
            let edited = before_bytes.get(path.as_str()) != Some(&bytes.as_slice());
            let restore = overwrite && changed_on_disk.contains(&key(path));
            if !(edited || restore) {
                continue;
            }
            let name = path.rsplit('/').next().unwrap_or(path);
            let structure = STRUCTURE_FILES.iter().any(|f| f.eq_ignore_ascii_case(name))
                || name.to_ascii_lowercase().ends_with(".pbip");
            if structure && !baseline.container.is_file(path) {
                continue;
            }
            writes.push((path.clone(), bytes.clone()));
        }
        Self {
            early_deletes,
            writes,
            late_deletes,
        }
    }
}

/// Refuses an output whose item folders differ from the source folders
/// (it would be written somewhere else).
fn check_layout(out: &PbipOutput) -> Result<(), CoreError> {
    for (source, output) in &out.folders {
        if source != output {
            return Err(CoreError::Save(format!(
                "the item folder `{source}` would be written as `{output}`; save it as a new PBIP project instead"
            )));
        }
    }
    Ok(())
}

/// After a save: the model CSTs and PBIR file bytes of `synced` become
/// the written files, so the next save preserves them.
fn refresh_sources(synced: &mut OpenedDocument, after: &PbipOutput) {
    if let Some(ModelSource::Tmdl {
        definition_dir,
        files,
        ..
    }) = &mut synced.model_source
    {
        let prefix = format!("{definition_dir}/");
        let parsed: Option<Vec<pbi_tmdl::TmdlFile>> = after
            .files
            .iter()
            .filter(|(p, _)| p.starts_with(&prefix) && p.to_ascii_lowercase().ends_with(".tmdl"))
            .map(|(p, b)| {
                std::str::from_utf8(b)
                    .ok()
                    .and_then(|text| pbi_tmdl::parse_file(p, text).ok())
            })
            .collect();
        match parsed {
            Some(parsed) => *files = parsed,
            None => tracing::warn!("a saved TMDL file did not parse back; keeping the old CSTs"),
        }
    }
    for source in &mut synced.report_sources {
        let ReportSource::Pbir { folder, report } = source else {
            continue;
        };
        let prefix = format!("{folder}/");
        let after_rels: HashMap<&str, &Vec<u8>> = after
            .files
            .iter()
            .filter_map(|(path, bytes)| path.strip_prefix(&prefix).map(|rel| (rel, bytes)))
            .collect();
        report
            .files
            .retain(|rel, file| !file.parsed || after_rels.contains_key(rel.as_str()));
        for (rel, bytes) in after_rels {
            match report.files.get_mut(rel) {
                Some(file) => bytes.clone_into(&mut file.bytes),
                None => {
                    report.files.insert(
                        rel.to_owned(),
                        PbirFile {
                            bytes: bytes.clone(),
                            parsed: true,
                        },
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Report sync
// ---------------------------------------------------------------------------

/// A measure moved to another home table: (old table name, old name, new
/// name, the new home table's name in the old model (`true`) or, for a table
/// the old model does not have, in the new one (`false`)).
type MovedMeasure = (String, String, String, (String, bool));

/// The renames from `old` to `new` (tables, columns, measures, hierarchies
/// and levels matched by id, plus the [renames of deleted
/// objects](deleted_renames) read from the reports), as a sequence that
/// turns `old` references into `new` ones when applied in order: every name
/// goes through a unique placeholder first, so swaps and chains work.
fn net_renames(
    old: &Model,
    new: &Model,
    old_reports: &[Report],
    new_reports: &[Report],
) -> Vec<Rename> {
    let old_tables: HashMap<ObjectId, &pbi_model::Table> = old
        .tables
        .iter()
        .filter(|t| t.id.is_assigned())
        .map(|t| (t.id, t))
        .collect();
    let mut tables: Vec<(String, String)> = Vec::new();
    // (old table name, old name, new name)
    let mut columns: Vec<(String, String, String)> = Vec::new();
    let mut measures: Vec<(String, String, String)> = Vec::new();
    let mut moved: Vec<MovedMeasure> = Vec::new();
    let old_measures: HashMap<ObjectId, (&pbi_model::Table, &str)> = old
        .tables
        .iter()
        .flat_map(|t| {
            t.measures
                .iter()
                .filter(|m| m.id.is_assigned())
                .map(move |m| (m.id, (t, m.name.as_str())))
        })
        .collect();
    let mut hierarchies: Vec<(String, String, String)> = Vec::new();
    // (old table name, old hierarchy name, old name, new name)
    let mut levels: Vec<(String, String, String, String)> = Vec::new();
    for table in &new.tables {
        let before = old_tables.get(&table.id);
        for m in table.measures.iter().filter(|m| m.id.is_assigned()) {
            if let Some(&(home, name)) = old_measures.get(&m.id)
                && home.id != table.id
            {
                let to = match before {
                    Some(before) => (before.name.clone(), true),
                    None => (table.name.clone(), false),
                };
                moved.push((home.name.clone(), name.to_owned(), m.name.clone(), to));
            }
        }
        let Some(before) = before else {
            continue;
        };
        if before.name != table.name {
            tables.push((before.name.clone(), table.name.clone()));
        }
        for c in table.columns.iter().filter(|c| c.id.is_assigned()) {
            if let Some(o) = before.columns.iter().find(|o| o.id == c.id)
                && o.name != c.name
            {
                columns.push((before.name.clone(), o.name.clone(), c.name.clone()));
            }
        }
        for m in table.measures.iter().filter(|m| m.id.is_assigned()) {
            if let Some(o) = before.measures.iter().find(|o| o.id == m.id)
                && o.name != m.name
            {
                measures.push((before.name.clone(), o.name.clone(), m.name.clone()));
            }
        }
        for h in table.hierarchies.iter().filter(|h| h.id.is_assigned()) {
            let Some(o) = before.hierarchies.iter().find(|o| o.id == h.id) else {
                continue;
            };
            if o.name != h.name {
                hierarchies.push((before.name.clone(), o.name.clone(), h.name.clone()));
            }
            for l in h.levels.iter().filter(|l| l.id.is_assigned()) {
                if let Some(ol) = o.levels.iter().find(|ol| ol.id == l.id)
                    && ol.name != l.name
                {
                    levels.push((
                        before.name.clone(),
                        o.name.clone(),
                        ol.name.clone(),
                        l.name.clone(),
                    ));
                }
            }
        }
    }
    deleted_renames(
        old,
        new,
        (old_reports, new_reports),
        &mut tables,
        &mut columns,
        &mut measures,
        &mut moved,
    );
    let mut n = 0usize;
    let mut placeholder = || {
        n += 1;
        format!("\u{1}dashcraft-rename-{n}\u{1}")
    };
    let column_slots: Vec<String> = columns.iter().map(|_| placeholder()).collect();
    let measure_slots: Vec<String> = measures.iter().map(|_| placeholder()).collect();
    let moved_slots: Vec<String> = moved.iter().map(|_| placeholder()).collect();
    let table_slots: Vec<String> = tables.iter().map(|_| placeholder()).collect();
    let hierarchy_slots: Vec<String> = hierarchies.iter().map(|_| placeholder()).collect();
    let level_slots: Vec<String> = levels.iter().map(|_| placeholder()).collect();
    let mut out = Vec::new();
    // Levels go through their placeholders while their hierarchy and table
    // still have the old names, hierarchies while their table does.
    for ((table, hierarchy, old, _), slot) in levels.iter().zip(&level_slots) {
        out.push(Rename::Level {
            table: table.clone(),
            hierarchy: hierarchy.clone(),
            old: old.clone(),
            new: slot.clone(),
        });
    }
    for ((table, old, _), slot) in hierarchies.iter().zip(&hierarchy_slots) {
        out.push(Rename::Hierarchy {
            table: table.clone(),
            old: old.clone(),
            new: slot.clone(),
        });
    }
    for ((table, old, _), slot) in columns.iter().zip(&column_slots) {
        out.push(Rename::Column {
            table: table.clone(),
            old: old.clone(),
            new: slot.clone(),
        });
    }
    for ((table, old, _), slot) in measures.iter().zip(&measure_slots) {
        out.push(Rename::Measure {
            table: table.clone(),
            old: old.clone(),
            new: slot.clone(),
        });
    }
    for ((table, old, _, _), slot) in moved.iter().zip(&moved_slots) {
        out.push(Rename::Measure {
            table: table.clone(),
            old: old.clone(),
            new: slot.clone(),
        });
    }
    for ((old, _), slot) in tables.iter().zip(&table_slots) {
        out.push(Rename::Table {
            old: old.clone(),
            new: slot.clone(),
        });
    }
    let table_now = |name: &str| {
        tables
            .iter()
            .zip(&table_slots)
            .find(|((old, _), _)| old == name)
            .map_or_else(|| name.to_owned(), |(_, slot)| slot.clone())
    };
    for ((table, _, new), slot) in columns.iter().zip(&column_slots) {
        out.push(Rename::Column {
            table: table_now(table),
            old: slot.clone(),
            new: new.clone(),
        });
    }
    for ((table, _, new), slot) in measures.iter().zip(&measure_slots) {
        out.push(Rename::Measure {
            table: table_now(table),
            old: slot.clone(),
            new: new.clone(),
        });
    }
    for ((table, _, new, (to, in_old)), slot) in moved.iter().zip(&moved_slots) {
        let to = if *in_old { table_now(to) } else { to.clone() };
        out.push(Rename::MeasureTable {
            measure: slot.clone(),
            old: table_now(table),
            new: to.clone(),
        });
        out.push(Rename::Measure {
            table: to,
            old: slot.clone(),
            new: new.clone(),
        });
    }
    for ((table, _, new), slot) in hierarchies.iter().zip(&hierarchy_slots) {
        out.push(Rename::Hierarchy {
            table: table_now(table),
            old: slot.clone(),
            new: new.clone(),
        });
    }
    for ((table, hierarchy, _, new), slot) in levels.iter().zip(&level_slots) {
        let hierarchy_now = hierarchies
            .iter()
            .find(|(t, o, _)| t == table && o == hierarchy)
            .map_or(hierarchy, |(_, _, n)| n);
        out.push(Rename::Level {
            table: table_now(table),
            hierarchy: hierarchy_now.clone(),
            old: slot.clone(),
            new: new.clone(),
        });
    }
    for ((_, new), slot) in tables.iter().zip(&table_slots) {
        out.push(Rename::Table {
            old: slot.clone(),
            new: new.clone(),
        });
    }
    out
}

/// Renames of tables, columns and measures deleted since `old`, read from
/// the report references. A rename rewrites the reports and a later delete
/// leaves them pointing at the new name (as in Power BI Desktop), so the
/// model no longer says what the object was renamed to. A report field that
/// differs from its baseline only in the name of a deleted object is taken
/// as that object's rename, and one that differs only in the table of a
/// deleted measure as its move. Moves are all found first: the fields of a
/// measure that moved out of a table, deleted or not, never rename that
/// table. A deleted table some field still names as before, a name no table
/// of `new` has taken, was not renamed; [`check_reports`] still refuses the
/// save unless the renames account for every report change.
fn deleted_renames(
    old: &Model,
    new: &Model,
    (old_reports, new_reports): (&[Report], &[Report]),
    tables: &mut Vec<(String, String)>,
    columns: &mut Vec<(String, String, String)>,
    measures: &mut Vec<(String, String, String)>,
    moved: &mut Vec<MovedMeasure>,
) {
    let survivors: HashMap<ObjectId, &pbi_model::Table> = new
        .tables
        .iter()
        .filter(|t| t.id.is_assigned())
        .map(|t| (t.id, t))
        .collect();
    let mut deleted_tables: Vec<&str> = Vec::new();
    // (table name, field name, is a measure)
    let mut deleted_fields: Vec<(&str, &str, bool)> = Vec::new();
    // Measures can move to another table, so look them up model-wide.
    let new_measures: std::collections::HashSet<ObjectId> = new
        .tables
        .iter()
        .flat_map(|t| t.measures.iter().map(|m| m.id))
        .collect();
    for table in old.tables.iter().filter(|t| t.id.is_assigned()) {
        let survivor = survivors.get(&table.id);
        if survivor.is_none() {
            deleted_tables.push(&table.name);
        }
        for c in table.columns.iter().filter(|c| c.id.is_assigned()) {
            if survivor.is_none_or(|t| !t.columns.iter().any(|n| n.id == c.id)) {
                deleted_fields.push((&table.name, &c.name, false));
            }
        }
        for m in table.measures.iter().filter(|m| m.id.is_assigned()) {
            if !new_measures.contains(&m.id) {
                deleted_fields.push((&table.name, &m.name, true));
            }
        }
    }
    if deleted_tables.is_empty() && deleted_fields.is_empty() {
        return;
    }
    let fields = |report: &Report| {
        let mut out = Vec::new();
        report.visit_fields(&mut |f| out.push(f.base().clone()));
        out
    };
    // Each field of the baseline reports with the current one in its place,
    // for the reports whose fields still line up: same kind, both on a table.
    let pairs: Vec<(FieldExpr, FieldExpr)> = old_reports
        .iter()
        .zip(new_reports)
        .flat_map(|(old_report, new_report)| {
            let (before, after) = (fields(old_report), fields(new_report));
            if before.len() == after.len() {
                before.into_iter().zip(after).collect()
            } else {
                Vec::new()
            }
        })
        .filter(|(b, a)| {
            b.entity().is_some()
                && a.entity().is_some()
                && std::mem::discriminant(b) == std::mem::discriminant(a)
        })
        .collect();
    // Measures moved to another table and then deleted: the same name on
    // another table. Found before any table rename is read, as the fields of
    // a measure that moved out of a table say nothing about that table.
    for (b, a) in &pairs {
        if let (
            FieldExpr::Measure {
                entity: b_entity,
                property: b_name,
            },
            FieldExpr::Measure {
                entity: a_entity,
                property: a_name,
            },
        ) = (b, a)
            && b_name == a_name
            && b_entity != a_entity
            && let Some(&(table, name, _)) = deleted_fields
                .iter()
                .find(|(t, n, m)| *m && names_eq(t, b_entity) && names_eq(n, b_name))
            && !moved
                .iter()
                .any(|(t, o, _, _)| names_eq(t, table) && names_eq(o, name))
        {
            moved.push((
                table.to_owned(),
                name.to_owned(),
                name.to_owned(),
                (a_entity.clone(), false),
            ));
        }
    }
    // Deleted tables a field names under another name: (old name, new name,
    // read from a column). A column cannot leave its table, so it outweighs
    // a measure.
    let mut renamed_tables: Vec<(&str, String, bool)> = Vec::new();
    // Deleted tables a field still names as before, when no table of the new
    // model has that name: a rename rewrites every reference, so these were
    // not renamed.
    let mut kept_tables: Vec<&str> = Vec::new();
    for (b, a) in &pairs {
        let (Some(b_entity), Some(a_entity)) = (b.entity(), a.entity()) else {
            continue;
        };
        let moved_out = matches!(b, FieldExpr::Measure { property, .. }
            if moved.iter().any(|(t, o, _, _)| names_eq(t, b_entity) && names_eq(o, property)));
        if moved_out {
            continue;
        }
        if let Some(&table) = deleted_tables.iter().find(|t| names_eq(t, b_entity)) {
            let is_column = matches!(b, FieldExpr::Column { .. });
            if b_entity == a_entity {
                // A surviving table may have taken the old name.
                if !new.tables.iter().any(|t| names_eq(&t.name, a_entity)) {
                    kept_tables.push(table);
                }
            } else {
                match renamed_tables
                    .iter_mut()
                    .find(|(o, _, _)| names_eq(o, table))
                {
                    None => renamed_tables.push((table, a_entity.to_owned(), is_column)),
                    Some(found) if is_column && !found.2 => {
                        *found = (table, a_entity.to_owned(), true);
                    }
                    Some(_) => {}
                }
            }
        }
        let ((
            FieldExpr::Column {
                property: b_name, ..
            },
            FieldExpr::Column {
                property: a_name, ..
            },
        )
        | (
            FieldExpr::Measure {
                property: b_name, ..
            },
            FieldExpr::Measure {
                property: a_name, ..
            },
        )) = (b, a)
        else {
            continue;
        };
        if b_name == a_name {
            continue;
        }
        let is_measure = matches!(b, FieldExpr::Measure { .. });
        let Some(&(table, name, _)) = deleted_fields
            .iter()
            .find(|(t, n, m)| *m == is_measure && names_eq(t, b_entity) && names_eq(n, b_name))
        else {
            continue;
        };
        let list = if is_measure {
            &mut *measures
        } else {
            &mut *columns
        };
        if !list
            .iter()
            .any(|(t, o, _)| names_eq(t, table) && names_eq(o, name))
        {
            list.push((table.to_owned(), name.to_owned(), a_name.clone()));
        }
    }
    for (old, new, _) in renamed_tables {
        if !kept_tables.iter().any(|t| names_eq(t, old))
            && !tables.iter().any(|(o, _)| names_eq(o, old))
        {
            tables.push((old.to_owned(), new));
        }
    }
}

/// The baseline reports with the renames applied.
fn renamed_reports(baseline: &Document, renames: &[Rename]) -> Vec<Report> {
    let mut reports = baseline.reports.clone();
    for report in &mut reports {
        for rename in renames {
            rename.apply_to_report_measures(&mut report.measures);
            rename.apply_to_filters(&mut report.filters);
            for page in &mut report.pages {
                rename.apply_to_filters(&mut page.filters);
                for visual in &mut page.visuals {
                    rename.apply_to_visual(visual);
                }
            }
        }
    }
    reports
}

/// The renamed baseline reports with the current visual positions, visual
/// `objects` (persisted slicer state) and filter definitions: what the
/// current reports must be for the save to write all of their changes.
fn expected_reports(renamed: &[Report], current: &Document) -> Vec<Report> {
    let filters: HashMap<ObjectId, &Filter> = current
        .reports
        .iter()
        .flat_map(all_filters)
        .filter(|f| f.id.is_assigned())
        .map(|f| (f.id, f))
        .collect();
    let mut reports = renamed.to_vec();
    for (i, report) in reports.iter_mut().enumerate() {
        if let Some(now) = current.reports.get(i) {
            report.active_page = now.active_page.clone();
            let base_pages: HashMap<ObjectId, Page> = report
                .pages
                .drain(..)
                .filter(|p| p.id.is_assigned())
                .map(|p| (p.id, p))
                .collect();
            let mut base_visuals: HashMap<ObjectId, Visual> = base_pages
                .values()
                .flat_map(|p| p.visuals.iter().cloned())
                .filter(|v| v.id.is_assigned())
                .map(|v| (v.id, v))
                .collect();
            for cp in &now.pages {
                let mut page = base_pages
                    .get(&cp.id)
                    .cloned()
                    .unwrap_or_else(|| cp.clone());
                page.display_name = cp.display_name.clone();
                page.visual_interactions = cp.visual_interactions.clone();
                let mut visuals = Vec::with_capacity(cp.visuals.len());
                for cv in &cp.visuals {
                    let mut v = base_visuals.remove(&cv.id).unwrap_or_else(|| cv.clone());
                    v.position = cv.position.clone();
                    v.visual_type = cv.visual_type.clone();
                    v.projections = cv.projections.clone();
                    v.sort = cv.sort.clone();
                    v.objects = cv.objects.clone();
                    v.container_objects = cv.container_objects.clone();
                    visuals.push(v);
                }
                page.visuals = visuals;
                report.pages.push(page);
            }
            if now.measures.len() == report.measures.len() {
                for (m, nm) in report.measures.iter_mut().zip(&now.measures) {
                    nm.expression.clone_into(&mut m.expression);
                }
            }
        }
        for filter in all_filters_mut(report) {
            if let Some(now) = filters.get(&filter.id) {
                now.condition.clone_into(&mut filter.condition);
                now.raw.clone_into(&mut filter.raw);
            }
        }
    }
    reports
}

fn all_filters(report: &Report) -> impl Iterator<Item = &Filter> {
    report
        .filters
        .iter()
        .chain(report.pages.iter().flat_map(|p| {
            p.filters
                .iter()
                .chain(p.visuals.iter().flat_map(|v| &v.filters))
        }))
}

fn all_filters_mut(report: &mut Report) -> impl Iterator<Item = &mut Filter> {
    report
        .filters
        .iter_mut()
        .chain(report.pages.iter_mut().flat_map(|p| {
            p.filters
                .iter_mut()
                .chain(p.visuals.iter_mut().flat_map(|v| &mut v.filters))
        }))
}

/// Refuses report changes the save cannot write.
fn check_reports(expected: &[Report], current: &[Report]) -> Result<(), CoreError> {
    if expected == current {
        return Ok(());
    }
    let refuse = |what: String| {
        Err(CoreError::Save(format!(
            "{what} has changes DashCraft cannot write yet"
        )))
    };
    if expected.len() != current.len() {
        return refuse("the list of reports".into());
    }
    for (e, c) in expected.iter().zip(current) {
        if e == c {
            continue;
        }
        if e.measures != c.measures {
            return refuse(format!("the report-level measures of report `{}`", c.name));
        }
        if e.pages.len() == c.pages.len() {
            for (ep, cp) in e.pages.iter().zip(&c.pages) {
                if ep == cp {
                    continue;
                }
                if ep.visuals.len() == cp.visuals.len()
                    && let Some((_, cv)) = ep.visuals.iter().zip(&cp.visuals).find(|(a, b)| a != b)
                {
                    return refuse(format!(
                        "visual `{}` on page `{}` of report `{}`",
                        cv.name, cp.display_name, c.name
                    ));
                }
                return refuse(format!("page `{}` of report `{}`", cp.display_name, c.name));
            }
        }
        return refuse(format!("report `{}`", c.name));
    }
    Ok(())
}

/// The baseline report sources with `renames` applied and the visual
/// positions, visual `objects` and `visualContainerObjects` and filter
/// definitions of `expected`
/// (`renamed`: the baseline reports with the renames applied).
fn sync_reports(
    baseline: &OpenedDocument,
    renamed: &[Report],
    expected: &[Report],
    renames: &[Rename],
) -> Result<Vec<ReportSource>, CoreError> {
    let mut out = baseline.report_sources.clone();
    for (i, source) in out.iter_mut().enumerate() {
        let (Some(before), Some(after)) = (baseline.document.reports.get(i), expected.get(i))
        else {
            continue;
        };
        match source {
            ReportSource::Pbir { report, .. } => {
                if !renames.is_empty() {
                    rename_pbir(report, renames)?;
                }
                let baseline_report = renamed.get(i).unwrap_or(before);
                sync_pbir_report(report, baseline_report, after)?;
                if before.measures != after.measures {
                    let Some(extensions) = report.extensions.as_mut() else {
                        return Err(CoreError::Save(format!(
                            "report `{}`: the report-level measures changed but reportExtensions.json is missing",
                            after.name
                        )));
                    };
                    patch_report_measures(extensions, after, renames)?;
                }
            }
            ReportSource::Legacy { .. } => {
                if before != after {
                    return Err(CoreError::Save(format!(
                        "report `{}` uses the legacy layout (report.json or a PBIX Layout), which DashCraft cannot update yet: undo the renames that reach its visuals, the visual moves and the saved slicer and filter state before saving",
                        after.name
                    )));
                }
            }
        }
    }
    Ok(out)
}

/// Writes the tables, measure references and DAX of `report`'s report-level
/// measures into `reportExtensions.json`, whose measures they are in order
/// (entity by entity, as the reader lists them).
fn patch_report_measures(
    extensions: &mut ReportExtensionsJson,
    report: &Report,
    renames: &[Rename],
) -> Result<(), CoreError> {
    let mismatch = || {
        CoreError::Save(format!(
            "report `{}`: reportExtensions.json does not match its report-level measures",
            report.name
        ))
    };
    let mut measures = report.measures.iter();
    for entity in extensions.entities.iter_mut().flatten() {
        if let Some(name) = entity.name.as_mut() {
            for rename in renames {
                if let Rename::Table { old, new } = rename
                    && names_eq(name, old)
                {
                    new.clone_into(name);
                }
            }
        }
        let table = entity.name.clone().unwrap_or_default();
        for json in entity.measures.iter_mut().flatten() {
            let m = measures.next().ok_or_else(mismatch)?;
            if m.table != table || json.name.as_deref().unwrap_or_default() != m.name {
                return Err(mismatch());
            }
            if json.expression.as_deref() != Some(m.expression.as_str()) {
                json.expression = Some(m.expression.clone());
            }
            let refs = json
                .references
                .as_mut()
                .and_then(|r| r.measures.as_mut())
                .map(Vec::as_mut_slice)
                .unwrap_or_default();
            if refs.len() != m.references.len() {
                return Err(mismatch());
            }
            for (json, r) in refs.iter_mut().zip(&m.references) {
                for (slot, value) in [(&mut json.entity, &r.table), (&mut json.name, &r.name)] {
                    if slot.as_deref().unwrap_or_default() != value {
                        *slot = Some(value.clone());
                    }
                }
            }
        }
    }
    if measures.next().is_some() {
        return Err(mismatch());
    }
    Ok(())
}

/// Synchronizes a `PbirReport` with all supported report-authoring changes
/// between `before` (renamed baseline) and `after`: `pages.json`, page
/// additions/deletions/renames/interactions, and visual
/// additions/deletions/positions/types/projections/sort/objects/filters.
fn sync_pbir_report(
    report: &mut PbirReport,
    before: &Report,
    after: &Report,
) -> Result<(), CoreError> {
    let report_name = after.name.clone();
    let missing = |what: String| {
        CoreError::Save(format!(
            "report `{report_name}`: {what} is not in the report files"
        ))
    };
    if before.filters != after.filters {
        let json = report
            .report
            .as_mut()
            .ok_or_else(|| missing("report.json".into()))?;
        patch_filters(&mut json.filter_config, &before.filters, &after.filters)
            .map_err(|f| missing(format!("report filter `{f}`")))?;
    }
    if let Some(meta) = &mut report.pages_meta {
        // Only an edit that changed the pages writes `pageOrder`, so files that
        // leave it out (or list it differently) stay as they are otherwise.
        let order: Vec<&str> = after.pages.iter().map(|p| p.name.as_str()).collect();
        if before
            .pages
            .iter()
            .map(|p| p.name.as_str())
            .ne(order.iter().copied())
        {
            meta.page_order = Some(order.into_iter().map(str::to_owned).collect());
        }
        if before.active_page != after.active_page {
            meta.active_page_name = after.active_page.clone();
        }
    }

    let before_pages: HashMap<ObjectId, &Page> = before
        .pages
        .iter()
        .filter(|p| p.id.is_assigned())
        .map(|p| (p.id, p))
        .collect();
    let before_visuals: HashMap<ObjectId, &Visual> = before
        .pages
        .iter()
        .flat_map(|p| &p.visuals)
        .filter(|v| v.id.is_assigned())
        .map(|v| (v.id, v))
        .collect();

    let mut existing_pages: HashMap<String, PbirPage> = report
        .pages
        .drain(..)
        .map(|p| {
            let key = p.page.name.clone().unwrap_or_else(|| p.dir.clone());
            (key, p)
        })
        .collect();

    let mut next_pages = Vec::with_capacity(after.pages.len());
    for ap in &after.pages {
        let mut pbir_page = match existing_pages.remove(&ap.name) {
            Some(existing) => existing,
            None => pbir_page_from_model(ap).map_err(|e| {
                CoreError::Save(format!("report `{report_name}`: page `{}`: {e}", ap.name))
            })?,
        };
        if let Some(bp) = before_pages.get(&ap.id) {
            if bp.display_name != ap.display_name {
                pbir_page.page.display_name = Some(ap.display_name.clone());
            }
            if bp.visual_interactions != ap.visual_interactions {
                let interactions = visual_interactions_to_pbir(&ap.visual_interactions);
                pbir_page.page.visual_interactions =
                    (!interactions.is_empty()).then_some(interactions);
            }
            if bp.filters != ap.filters {
                patch_filters(&mut pbir_page.page.filter_config, &bp.filters, &ap.filters)
                    .map_err(|f| missing(format!("filter `{f}` of page `{}`", ap.name)))?;
            }
        }

        let mut existing_visuals: HashMap<String, PbirVisual> = pbir_page
            .visuals
            .drain(..)
            .map(|v| {
                let key = v.visual.name.clone().unwrap_or_else(|| v.dir.clone());
                (key, v)
            })
            .collect();

        let mut next_visuals = Vec::with_capacity(ap.visuals.len());
        for av in &ap.visuals {
            let mut pbir_visual = match existing_visuals.remove(&av.name) {
                Some(existing) => existing,
                None => pbir_visual_from_model(av).map_err(|e| {
                    CoreError::Save(format!("report `{report_name}`: visual `{}`: {e}", av.name))
                })?,
            };
            if let Some(bv) = before_visuals.get(&av.id) {
                sync_existing_visual(&mut pbir_visual, bv, av, &missing)?;
            }
            next_visuals.push(pbir_visual);
        }
        pbir_page.visuals = next_visuals;
        next_pages.push(pbir_page);
    }
    report.pages = next_pages;
    Ok(())
}

fn sync_existing_visual(
    pbir_visual: &mut PbirVisual,
    bv: &Visual,
    av: &Visual,
    missing: &impl Fn(String) -> CoreError,
) -> Result<(), CoreError> {
    if bv.position != av.position {
        patch_visual_position(pbir_visual, &bv.position, &av.position)?;
    }
    if bv.visual_type != av.visual_type {
        let vj = pbir_visual
            .visual
            .visual
            .as_mut()
            .ok_or_else(|| missing(format!("the configuration of visual `{}`", av.name)))?;
        vj.visual_type = Some(av.visual_type.clone());
    }
    if bv.projections != av.projections {
        let vj = pbir_visual
            .visual
            .visual
            .as_mut()
            .ok_or_else(|| missing(format!("the configuration of visual `{}`", av.name)))?;
        let q = vj.query.get_or_insert_with(Default::default);
        let read: Vec<(&str, &pbi_pbir::pbir::ProjectionJson)> = q
            .query_state
            .iter()
            .flatten()
            .flat_map(|(role, state)| {
                state
                    .projections
                    .iter()
                    .flatten()
                    .map(move |pj| (role.as_str(), pj))
            })
            .collect();
        // The file's projections in reading order are `bv.projections`.
        let previous: Vec<_> = if read.len() == bv.projections.len()
            && read
                .iter()
                .zip(&bv.projections)
                .all(|((role, _), p)| *role == p.role)
        {
            bv.projections
                .iter()
                .zip(read.iter().map(|(_, pj)| *pj))
                .collect()
        } else {
            Vec::new()
        };
        let mut next_state = query_state_from_projections(&av.projections, &previous)
            .map_err(|e| CoreError::Save(format!("visual `{}`: {e}", av.name)))?;
        if let Some(prev) = &q.query_state {
            for (role, entry) in &mut next_state {
                if let Some(old) = prev.get(role) {
                    entry.show_all = old.show_all;
                    entry.field_parameters = old.field_parameters.clone();
                    entry.extra = old.extra.clone();
                }
            }
        }
        q.query_state = (!next_state.is_empty()).then_some(next_state);
        if q.query_state.is_none() && q.sort_definition.is_none() && q.options.is_none() {
            vj.query = None;
        }
    }
    if bv.sort != av.sort {
        let vj = pbir_visual
            .visual
            .visual
            .as_mut()
            .ok_or_else(|| missing(format!("the configuration of visual `{}`", av.name)))?;
        let q = vj.query.get_or_insert_with(Default::default);
        q.sort_definition = sort_definition_from_items(&av.sort);
        if q.query_state.is_none() && q.sort_definition.is_none() && q.options.is_none() {
            vj.query = None;
        }
    }
    if bv.objects != av.objects {
        let vj = pbir_visual
            .visual
            .visual
            .as_mut()
            .ok_or_else(|| missing(format!("the configuration of visual `{}`", av.name)))?;
        vj.objects = (!av.objects.is_null()).then(|| av.objects.clone());
    }
    if bv.container_objects != av.container_objects {
        let vj = pbir_visual
            .visual
            .visual
            .as_mut()
            .ok_or_else(|| missing(format!("the configuration of visual `{}`", av.name)))?;
        vj.visual_container_objects =
            (!av.container_objects.is_null()).then(|| av.container_objects.clone());
    }
    if bv.filters != av.filters {
        patch_filters(
            &mut pbir_visual.visual.filter_config,
            &bv.filters,
            &av.filters,
        )
        .map_err(|f| missing(format!("filter `{f}` of visual `{}`", av.name)))?;
    }
    Ok(())
}

/// Patches only the position properties that changed on `pbir_visual`.
fn patch_visual_position(
    pbir_visual: &mut PbirVisual,
    old: &Position,
    new: &Position,
) -> Result<(), CoreError> {
    let pos = pbir_visual
        .visual
        .position
        .get_or_insert_with(Default::default);
    for (slot, a, b) in [
        (&mut pos.x, old.x, new.x),
        (&mut pos.y, old.y, new.y),
        (&mut pos.z, old.z, new.z),
        (&mut pos.width, old.width, new.width),
        (&mut pos.height, old.height, new.height),
    ] {
        if a != b {
            *slot = Some(number(b)?);
        }
    }
    if old.tab_order != new.tab_order {
        pos.tab_order = new.tab_order.map(Number::from);
    }
    if old.angle != new.angle {
        pos.angle = new.angle.map(number).transpose()?;
    }
    Ok(())
}

fn rename_pbir(report: &mut PbirReport, renames: &[Rename]) -> Result<(), CoreError> {
    if let Some(json) = &report.report
        && let Some(renamed) = renamed(json, renames, "report.json")?
    {
        report.report = Some(renamed);
    }
    for page in &mut report.pages {
        let path = page.path();
        if let Some(renamed) = renamed(&page.page, renames, &path)? {
            page.page = renamed;
        }
        for i in 0..page.visuals.len() {
            let Some(visual) = page.visuals.get(i) else {
                continue;
            };
            let path = page.visual_path(visual);
            if let Some(renamed) = renamed(&visual.visual, renames, &path)?
                && let Some(slot) = page.visuals.get_mut(i)
            {
                slot.visual = renamed;
            }
        }
    }
    // Other JSON of the definition (bookmarks, …), kept verbatim otherwise.
    for (path, file) in &mut report.files {
        if file.parsed
            || !path.starts_with("definition/")
            || !path.to_ascii_lowercase().ends_with(".json")
        {
            continue;
        }
        let body = file
            .bytes
            .strip_prefix(b"\xEF\xBB\xBF")
            .unwrap_or(&file.bytes);
        let Ok(mut value) = serde_json::from_slice::<Value>(body) else {
            continue;
        };
        if rename_json(&mut value, renames)
            && let Ok(bytes) = JsonStyle::detect(&file.bytes).to_vec(&value)
        {
            file.bytes = bytes;
        }
    }
    Ok(())
}

/// `value` with `renames` applied, or `None` if nothing changed.
fn renamed<T: Serialize + DeserializeOwned>(
    value: &T,
    renames: &[Rename],
    path: &str,
) -> Result<Option<T>, CoreError> {
    let fail = |e: serde_json::Error| CoreError::Save(format!("{path}: {e}"));
    let mut json = serde_json::to_value(value).map_err(fail)?;
    if !rename_json(&mut json, renames) {
        return Ok(None);
    }
    serde_json::from_value(json).map(Some).map_err(fail)
}

/// Applies `renames` to PBIR JSON. Each filter of `filterConfig.filters`
/// is rewritten on its own (its `From` aliases are its own).
fn rename_json(value: &mut Value, renames: &[Rename]) -> bool {
    let mut filters = value
        .get_mut("filterConfig")
        .and_then(|c| c.get_mut("filters"))
        .map(Value::take);
    let mut changed = false;
    for rename in renames {
        changed |= rename_native_query_refs(value, rename);
        changed |= rename.apply_to_json(value);
        if let Some(Value::Array(items)) = &mut filters {
            for filter in items {
                changed |= rename.apply_to_json(filter);
            }
        }
    }
    if let Some(filters) = filters
        && let Some(slot) = value
            .get_mut("filterConfig")
            .and_then(|c| c.get_mut("filters"))
    {
        *slot = filters;
    }
    changed
}

/// Renames the `nativeQueryRef` (the bare field name) of projections of a
/// renamed column, measure or hierarchy level. Runs before the field itself
/// is renamed.
fn rename_native_query_refs(value: &mut Value, rename: &Rename) -> bool {
    let (table, old, new, kind) = match rename {
        Rename::Column { table, old, new } => (table, old, new, "Column"),
        Rename::Measure { table, old, new } => (table, old, new, "Measure"),
        Rename::Level {
            table,
            hierarchy,
            old,
            new,
        } => return walk_native_level(value, (table, hierarchy), old, new),
        Rename::Table { .. } | Rename::MeasureTable { .. } | Rename::Hierarchy { .. } => {
            return false;
        }
    };
    walk_native(value, table, old, new, kind)
}

fn walk_native_level(value: &mut Value, at: (&str, &str), old: &str, new: &str) -> bool {
    match value {
        Value::Object(map) => {
            let level = map.get("field").and_then(|f| f.get("HierarchyLevel"));
            let hierarchy = level
                .and_then(|l| l.get("Expression"))
                .and_then(|e| e.get("Hierarchy"));
            let entity = hierarchy
                .and_then(|h| h.get("Expression"))
                .and_then(|e| e.get("SourceRef"))
                .and_then(|s| s.get("Entity"))
                .and_then(Value::as_str);
            let matches = entity.is_some_and(|e| names_eq(e, at.0))
                && hierarchy
                    .and_then(|h| h.get("Hierarchy"))
                    .and_then(Value::as_str)
                    .is_some_and(|h| names_eq(h, at.1))
                && level
                    .and_then(|l| l.get("Level"))
                    .and_then(Value::as_str)
                    .is_some_and(|l| names_eq(l, old));
            let mut changed = false;
            if matches
                && let Some(Value::String(native)) = map.get_mut("nativeQueryRef")
                && let Some(renamed) =
                    pbi_model::rewrite::renamed_native_query_ref(native, old, new, false)
            {
                *native = renamed;
                changed = true;
            }
            for child in map.values_mut() {
                changed |= walk_native_level(child, at, old, new);
            }
            changed
        }
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |acc, v| walk_native_level(v, at, old, new) | acc),
        _ => false,
    }
}

fn walk_native(value: &mut Value, table: &str, old: &str, new: &str, kind: &str) -> bool {
    match value {
        Value::Object(map) => {
            let mut changed = false;
            let names_field = |f: &Value| {
                let entity = f
                    .get("Expression")
                    .and_then(|e| e.get("SourceRef"))
                    .and_then(|s| s.get("Entity"))
                    .and_then(Value::as_str);
                let property = f.get("Property").and_then(Value::as_str);
                entity.is_some_and(|e| names_eq(e, table))
                    && property.is_some_and(|p| names_eq(p, old))
            };
            let field = map.get("field");
            let plain = field.and_then(|f| f.get(kind)).is_some_and(names_field);
            let aggregated = kind == "Column"
                && field
                    .and_then(|f| f.get("Aggregation"))
                    .and_then(|a| a.get("Expression"))
                    .and_then(|e| e.get("Column"))
                    .is_some_and(names_field);
            if (plain || aggregated)
                && let Some(Value::String(native)) = map.get_mut("nativeQueryRef")
                && let Some(renamed) =
                    pbi_model::rewrite::renamed_native_query_ref(native, old, new, aggregated)
            {
                *native = renamed;
                changed = true;
            }
            for child in map.values_mut() {
                changed |= walk_native(child, table, old, new, kind);
            }
            changed
        }
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |acc, v| walk_native(v, table, old, new, kind) | acc),
        _ => false,
    }
}

/// Writes the `filter` definition of every filter in `after` that differs
/// from `before`; the error is the name of a filter not in `config`.
fn patch_filters(
    config: &mut Option<pbi_pbir::pbir::FilterConfigJson>,
    before: &[Filter],
    after: &[Filter],
) -> Result<(), String> {
    for (b, a) in before.iter().zip(after) {
        if b.condition == a.condition && b.raw == a.raw {
            continue;
        }
        let json = config
            .as_mut()
            .and_then(|c| c.filters.as_mut())
            .and_then(|list| list.iter_mut().find(|f| f.name.as_deref() == Some(&a.name)))
            .ok_or_else(|| a.name.clone())?;
        json.filter = match a.raw.get("filter") {
            Some(def) => Some(serde_json::from_value(def.clone()).map_err(|_| a.name.clone())?),
            None => None,
        };
    }
    Ok(())
}

/// A JSON number with the shortest text (`100`, not `100.0`).
fn number(v: f64) -> Result<Number, CoreError> {
    if !v.is_finite() {
        return Err(CoreError::Save(format!(
            "the visual position {v} is not a finite number"
        )));
    }
    serde_json::from_str::<Number>(&v.to_string())
        .map_err(|e| CoreError::Save(format!("the visual position {v}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pbi_model::{IdGen, Measure, Page, Projection, Table, Visual};
    use serde_json::json;

    fn measure_field(table: &str, name: &str) -> Value {
        json!({
            "field": {"Measure": {"Expression": {"SourceRef": {"Entity": table}}, "Property": name}},
            "queryRef": format!("{table}.{name}"),
            "nativeQueryRef": name
        })
    }

    #[test]
    fn swapped_names_and_a_renamed_table_rewrite_report_json() {
        let mut ids = IdGen::new();
        let measure = |ids: &mut IdGen, name: &str| Measure {
            id: ids.next_id(),
            name: name.into(),
            ..Measure::default()
        };
        let old = Model {
            tables: vec![Table {
                id: ids.next_id(),
                name: "Sales".into(),
                measures: vec![measure(&mut ids, "A"), measure(&mut ids, "B")],
                ..Table::default()
            }],
            ..Model::default()
        };
        let mut new = old.clone();
        let table = new.tables.first_mut().unwrap();
        table.name = "Revenue".into();
        table.measures.first_mut().unwrap().name = "B".into();
        table.measures.last_mut().unwrap().name = "A".into();

        let renames = net_renames(&old, &new, &[], &[]);
        let mut value = json!({
            "projections": [measure_field("Sales", "A"), measure_field("Sales", "B")],
            "filterConfig": {"filters": [{
                "field": {"Measure": {"Expression": {"SourceRef": {"Source": "s"}}, "Property": "A"}},
                "filter": {"From": [{"Name": "s", "Entity": "Sales"}]}
            }]}
        });
        assert!(rename_json(&mut value, &renames));
        assert_eq!(
            value,
            json!({
                "projections": [measure_field("Revenue", "B"), measure_field("Revenue", "A")],
                "filterConfig": {"filters": [{
                    "field": {"Measure": {"Expression": {"SourceRef": {"Source": "s"}}, "Property": "B"}},
                    "filter": {"From": [{"Name": "s", "Entity": "Revenue"}]}
                }]}
            })
        );
        assert!(net_renames(&old, &old, &[], &[]).is_empty());
    }

    #[test]
    fn a_rename_chain_through_a_deleted_name_rewrites_report_json() {
        // A renamed to C and deleted, then B renamed to A.
        let mut ids = IdGen::new();
        let measure = |ids: &mut IdGen, name: &str| Measure {
            id: ids.next_id(),
            name: name.into(),
            ..Measure::default()
        };
        let old = Model {
            tables: vec![Table {
                id: ids.next_id(),
                name: "Sales".into(),
                measures: vec![measure(&mut ids, "A"), measure(&mut ids, "B")],
                ..Table::default()
            }],
            ..Model::default()
        };
        let mut new = old.clone();
        let table = new.tables.first_mut().unwrap();
        table.measures.remove(0);
        table.measures.first_mut().unwrap().name = "A".into();
        let report = |names: [&str; 2]| Report {
            pages: vec![Page {
                visuals: vec![Visual {
                    projections: names
                        .iter()
                        .map(|n| Projection {
                            field: FieldExpr::measure("Sales", *n),
                            query_ref: format!("Sales.{n}"),
                            ..Projection::default()
                        })
                        .collect(),
                    ..Visual::default()
                }],
                ..Page::default()
            }],
            ..Report::default()
        };

        let renames = net_renames(&old, &new, &[report(["A", "B"])], &[report(["C", "A"])]);
        let mut value = json!({
            "projections": [measure_field("Sales", "A"), measure_field("Sales", "B")]
        });
        assert!(rename_json(&mut value, &renames));
        assert_eq!(
            value,
            json!({"projections": [measure_field("Sales", "C"), measure_field("Sales", "A")]})
        );
    }

    #[test]
    fn moved_measures_rewrite_report_json_even_when_deleted() {
        let mut ids = IdGen::new();
        let table = |ids: &mut IdGen, name: &str, measures: &[&str]| Table {
            id: ids.next_id(),
            name: name.into(),
            measures: measures
                .iter()
                .map(|m| Measure {
                    id: ids.next_id(),
                    name: (*m).into(),
                    ..Measure::default()
                })
                .collect(),
            ..Table::default()
        };
        let old = Model {
            tables: vec![
                table(&mut ids, "Sales", &["A", "B"]),
                table(&mut ids, "Stores", &[]),
            ],
            ..Model::default()
        };
        // A moves to Stores (renamed Shops) and B moves there and is deleted.
        let mut new = old.clone();
        let a = new.tables[0].measures.remove(0);
        new.tables[0].measures.clear();
        new.tables[1].measures.push(a);
        new.tables[1].name = "Shops".into();
        let report = |entity: &str| Report {
            pages: vec![Page {
                visuals: vec![Visual {
                    projections: vec![Projection {
                        field: FieldExpr::measure(entity, "B"),
                        query_ref: format!("{entity}.B"),
                        ..Projection::default()
                    }],
                    ..Visual::default()
                }],
                ..Page::default()
            }],
            ..Report::default()
        };

        let renames = net_renames(&old, &new, &[report("Sales")], &[report("Shops")]);
        let mut value = json!({
            "projections": [measure_field("Sales", "A"), measure_field("Sales", "B")]
        });
        assert!(rename_json(&mut value, &renames));
        assert_eq!(
            value,
            json!({"projections": [measure_field("Shops", "A"), measure_field("Shops", "B")]})
        );
    }

    #[test]
    fn positions_are_shortest_json_numbers() {
        assert_eq!(number(100.0).unwrap().to_string(), "100");
        assert_eq!(number(12.25).unwrap().to_string(), "12.25");
        assert!(number(f64::NAN).is_err());
    }
}
