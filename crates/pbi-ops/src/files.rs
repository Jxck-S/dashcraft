//! Output files: policy checks and atomic writes.

use std::collections::hash_map::RandomState;
use std::fs::{self, File};
use std::hash::BuildHasher as _;
use std::io::{self, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use cap_std::fs::{Dir, OpenOptions};

use crate::error::OpError;
use crate::path_policy::{ConfinedPath, PathPolicy};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// A checked output file target, holding a `cap-std` directory handle when
/// the [`PathPolicy`] is restricted so creation and rename happen without TOCTOU.
#[derive(Debug, Clone)]
pub(crate) struct OutputTarget {
    path: PathBuf,
    confined: Option<ConfinedPath>,
}

/// A checked output folder target, holding a `cap-std` directory handle when
/// the [`PathPolicy`] is restricted.
#[derive(Debug, Clone)]
pub(crate) struct OutDirTarget {
    path: PathBuf,
    confined: Option<ConfinedPath>,
}

impl OutputTarget {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn write_atomic<T>(
        &self,
        overwrite: bool,
        write: impl FnOnce(&mut (dyn Write + Send)) -> Result<T, OpError>,
    ) -> Result<(T, u64), OpError> {
        match &self.confined {
            Some(confined) => write_confined_atomic(confined, &self.path, overwrite, write),
            None => write_ambient_atomic(&self.path, overwrite, write),
        }
    }

    pub(crate) fn write_bytes(&self, overwrite: bool, bytes: &[u8]) -> Result<(), OpError> {
        self.write_atomic(overwrite, |w| {
            w.write_all(bytes)
                .map_err(|e| OpError::io(format!("cannot write {}: {e}", self.path.display())))
        })
        .map(|_| ())
    }
}

impl OutDirTarget {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Resolves `rel` (caller-verified plain normal components) inside this
    /// output folder while keeping `cap-std` confinement.
    pub(crate) fn child(&self, rel: &Path) -> OutputTarget {
        let path = self.path.join(rel);
        let confined = self.confined.as_ref().map(|c| ConfinedPath {
            root: c.root.clone(),
            rel: if c.rel.as_os_str().is_empty() {
                rel.to_path_buf()
            } else {
                c.rel.join(rel)
            },
        });
        OutputTarget { path, confined }
    }
}

/// Checks an output file before any work: the path policy, not a folder,
/// and no existing non-empty file unless `overwrite`.
///
/// # Errors
/// `pathDenied`, `invalidParams` (a folder), `io` (exists).
pub fn check_output_file(
    policy: &PathPolicy,
    path: &Path,
    overwrite: bool,
) -> Result<PathBuf, OpError> {
    check_output(policy, path, overwrite).map(|target| target.path)
}

/// Same check as [`check_output_file`], retaining capability handles for writes.
pub(crate) fn check_output(
    policy: &PathPolicy,
    path: &Path,
    overwrite: bool,
) -> Result<OutputTarget, OpError> {
    let resolved = policy.resolve_write(path)?;
    let meta = match &resolved.confined {
        Some(c) => c.root.metadata(&c.rel).map(|m| (m.is_dir(), m.len())),
        None => fs::metadata(&resolved.path).map(|m| (m.is_dir(), m.len())),
    };
    match meta {
        Ok((true, _)) => {
            return Err(OpError::invalid_params(format!(
                "{} is a folder; a file path is needed",
                path.display()
            )));
        }
        Ok((false, len)) if len > 0 && !overwrite => {
            return Err(OpError::io(format!(
                "{} already exists; pass \"overwrite\": true to replace it",
                path.display()
            )));
        }
        _ => {}
    }
    Ok(OutputTarget {
        path: resolved.path,
        confined: resolved.confined,
    })
}

/// Checks a target output folder before work: must be absent or empty unless `overwrite`.
pub(crate) fn check_out_dir_target(
    policy: &PathPolicy,
    out_dir: &Path,
    overwrite: bool,
) -> Result<OutDirTarget, OpError> {
    let resolved = policy.resolve_write(out_dir)?;
    let (is_dir, has_entries) = match &resolved.confined {
        Some(c) => match c.root.metadata(if c.rel.as_os_str().is_empty() {
            Path::new(".")
        } else {
            &c.rel
        }) {
            Ok(meta) => {
                let empty = if meta.is_dir() {
                    let mut entries = if c.rel.as_os_str().is_empty() {
                        c.root.entries()
                    } else {
                        c.root.read_dir(&c.rel)
                    }
                    .map_err(|e| OpError::io(format!("cannot read {}: {e}", out_dir.display())))?;
                    entries.next().is_some()
                } else {
                    false
                };
                (Some(meta.is_dir()), empty)
            }
            Err(_) => (None, false),
        },
        None => match fs::metadata(&resolved.path) {
            Ok(meta) => {
                let empty = if meta.is_dir() {
                    let mut entries = fs::read_dir(&resolved.path).map_err(|e| {
                        OpError::io(format!("cannot read {}: {e}", out_dir.display()))
                    })?;
                    entries.next().is_some()
                } else {
                    false
                };
                (Some(meta.is_dir()), empty)
            }
            Err(_) => (None, false),
        },
    };
    if is_dir == Some(false) {
        return Err(OpError::invalid_params(format!(
            "{} exists and is not a folder",
            out_dir.display()
        )));
    }
    if has_entries && !overwrite {
        return Err(OpError::io(format!(
            "{} is not empty; pass \"overwrite\": true to write into it",
            out_dir.display()
        )));
    }
    Ok(OutDirTarget {
        path: resolved.path,
        confined: resolved.confined,
    })
}

/// Writes `path` through a temporary file in the same folder, renamed into
/// place when complete: a failed write leaves nothing behind, and without
/// `overwrite` an existing file is never replaced.
///
/// # Errors
/// `io`, or the error of `write`.
pub fn write_file_atomic<T>(
    path: &Path,
    overwrite: bool,
    write: impl FnOnce(&mut BufWriter<&mut File>) -> Result<T, OpError>,
) -> Result<T, OpError> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)
        .map_err(|e| OpError::io(format!("cannot create {}: {e}", dir.display())))?;
    let mut temp = create_ambient_temp(dir)?;
    let value = {
        let mut w = BufWriter::new(temp.as_file_mut());
        let value = write(&mut w)?;
        w.flush()
            .map_err(|e| OpError::io(format!("cannot write {}: {e}", path.display())))?;
        value
    };
    persist_ambient_temp(temp, path, overwrite)?;
    Ok(value)
}

/// Writes `bytes` to `path` atomically.
///
/// # Errors
/// As [`write_file_atomic`].
pub fn write_bytes(path: &Path, overwrite: bool, bytes: &[u8]) -> Result<(), OpError> {
    write_file_atomic(path, overwrite, |w| {
        w.write_all(bytes)
            .map_err(|e| OpError::io(format!("cannot write {}: {e}", path.display())))
    })
}

struct CountingWriter<W> {
    inner: W,
    bytes: u64,
}

impl<W: Write> CountingWriter<W> {
    fn new(inner: W) -> Self {
        Self { inner, bytes: 0 }
    }
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn create_ambient_temp(dir: &Path) -> Result<tempfile::NamedTempFile, OpError> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(".dashcraft-").suffix(".tmp");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    builder
        .tempfile_in(dir)
        .map_err(|e| OpError::io(format!("cannot create a file in {}: {e}", dir.display())))
}

fn persist_ambient_temp(
    temp: tempfile::NamedTempFile,
    path: &Path,
    overwrite: bool,
) -> Result<(), OpError> {
    let persisted = if overwrite {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    };
    persisted.map(|_| ()).map_err(|e| match e.error.kind() {
        io::ErrorKind::AlreadyExists => OpError::io(format!(
            "{} already exists; pass \"overwrite\": true to replace it",
            path.display()
        )),
        _ => OpError::io(format!("cannot write {}: {}", path.display(), e.error)),
    })
}

fn write_ambient_atomic<T>(
    path: &Path,
    overwrite: bool,
    write: impl FnOnce(&mut (dyn Write + Send)) -> Result<T, OpError>,
) -> Result<(T, u64), OpError> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)
        .map_err(|e| OpError::io(format!("cannot create {}: {e}", dir.display())))?;
    let mut temp = create_ambient_temp(dir)?;
    let (value, bytes) = {
        let mut cw = CountingWriter::new(BufWriter::new(temp.as_file_mut()));
        let value = write(&mut cw)?;
        cw.flush()
            .map_err(|e| OpError::io(format!("cannot write {}: {e}", path.display())))?;
        (value, cw.bytes)
    };
    persist_ambient_temp(temp, path, overwrite)?;
    Ok((value, bytes))
}

struct ConfinedTemp<'a> {
    dir: &'a Dir,
    name: String,
    armed: bool,
}

impl Drop for ConfinedTemp<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.dir.remove_file(&self.name);
        }
    }
}

fn write_confined_atomic<T>(
    confined: &ConfinedPath,
    display_path: &Path,
    overwrite: bool,
    write: impl FnOnce(&mut (dyn Write + Send)) -> Result<T, OpError>,
) -> Result<(T, u64), OpError> {
    let file_name = confined.rel.file_name().ok_or_else(|| {
        OpError::invalid_params(format!("{} needs a file name", display_path.display()))
    })?;
    let parent_rel = confined.rel.parent().filter(|p| !p.as_os_str().is_empty());
    let owned_parent: Dir;
    let parent_dir: &Dir = match parent_rel {
        Some(rel) => {
            owned_parent = open_or_create_confined_parent(&confined.root, rel, display_path)?;
            &owned_parent
        }
        None => &confined.root,
    };

    if parent_dir
        .symlink_metadata(file_name)
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err(OpError::path_denied(format!(
            "write {}: refusing to write through a symlink",
            display_path.display()
        )));
    }

    let (tmp_name, file) = create_confined_temp(parent_dir, display_path)?;
    let mut guard = ConfinedTemp {
        dir: parent_dir,
        name: tmp_name,
        armed: true,
    };
    let (value, bytes) = {
        let mut cw = CountingWriter::new(BufWriter::new(file));
        let value = write(&mut cw)?;
        cw.flush()
            .map_err(|e| OpError::io(format!("cannot write {}: {e}", display_path.display())))?;
        (value, cw.bytes)
    };
    // Drop the buffered writer & File handle before rename/hard_link (required on Windows).
    if overwrite {
        // Re-check symlink right before rename; on Windows rename follows handle rules.
        if parent_dir
            .symlink_metadata(file_name)
            .is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err(OpError::path_denied(format!(
                "write {}: refusing to write through a symlink",
                display_path.display()
            )));
        }
        parent_dir
            .rename(&guard.name, parent_dir, file_name)
            .map_err(|e| map_confined_io(e, display_path, "cannot write"))?;
        guard.armed = false;
    } else {
        match parent_dir.hard_link(&guard.name, parent_dir, file_name) {
            Ok(()) => {
                let _ = parent_dir.remove_file(&guard.name);
                guard.armed = false;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                return Err(OpError::io(format!(
                    "{} already exists; pass \"overwrite\": true to replace it",
                    display_path.display()
                )));
            }
            Err(e) => return Err(map_confined_io(e, display_path, "cannot write")),
        }
    }
    Ok((value, bytes))
}

fn create_confined_temp(
    dir: &Dir,
    display_path: &Path,
) -> Result<(String, cap_std::fs::File), OpError> {
    let pid = std::process::id();
    let opts = {
        let mut o = OpenOptions::new();
        o.write(true).create_new(true);
        o
    };
    for _ in 0..64 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let rand_bits = RandomState::new().hash_one(seq);
        let name = format!(".dashcraft-{pid}-{seq:x}-{rand_bits:08x}.tmp");
        match dir.open_with(&name, &opts) {
            Ok(file) => return Ok((name, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(map_confined_io(
                    e,
                    display_path,
                    "cannot create temp file for",
                ));
            }
        }
    }
    Err(OpError::io(format!(
        "cannot allocate temporary file for {}",
        display_path.display()
    )))
}

fn open_or_create_confined_parent(
    root: &Dir,
    rel: &Path,
    display_path: &Path,
) -> Result<Dir, OpError> {
    let mut cur = root
        .open_dir(".")
        .map_err(|e| map_confined_io(e, display_path, "cannot open root for"))?;
    for component in rel.components() {
        let seg = match component {
            Component::Normal(s) => Path::new(s),
            Component::CurDir => continue,
            _ => {
                return Err(OpError::path_denied(format!(
                    "write {}: unsafe parent component",
                    display_path.display()
                )));
            }
        };
        cur = match cur.open_dir(seg) {
            Ok(next) => next,
            Err(err) if err.kind() == io::ErrorKind::NotFound => match cur.create_dir(seg) {
                Ok(()) => cur
                    .open_dir(seg)
                    .map_err(|e| map_confined_io(e, display_path, "cannot open parent of"))?,
                Err(ce) if ce.kind() == io::ErrorKind::AlreadyExists => {
                    // Concurrent creation won the race, or `seg` is a dangling/external symlink.
                    cur.open_dir(seg).map_err(|oe| {
                        if cur
                            .symlink_metadata(seg)
                            .is_ok_and(|m| m.file_type().is_symlink())
                        {
                            OpError::path_denied(format!(
                                "write {}: refusing to traverse symlinked parent",
                                display_path.display()
                            ))
                        } else {
                            map_confined_io(oe, display_path, "cannot open parent of")
                        }
                    })?
                }
                Err(ce) => {
                    return Err(map_confined_io(ce, display_path, "cannot create parent of"));
                }
            },
            Err(err) => return Err(map_confined_io(err, display_path, "cannot open parent of")),
        };
    }
    Ok(cur)
}

fn map_confined_io(err: io::Error, path: &Path, action: &str) -> OpError {
    if err.kind() == io::ErrorKind::PermissionDenied {
        OpError::path_denied(format!("{action} {}: {err}", path.display()))
    } else {
        OpError::io(format!("{action} {}: {err}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::OpErrorCode;

    #[test]
    fn confined_directory_preserves_files_created_after_check() {
        let dir = tempfile::tempdir().unwrap();
        let policy = PathPolicy::restricted(Vec::<&Path>::new(), [dir.path()]).unwrap();
        let target = check_out_dir_target(&policy, dir.path(), false).unwrap();
        let path = dir.path().join("report.txt");
        fs::write(&path, b"existing").unwrap();

        assert_eq!(
            target
                .child(Path::new("report.txt"))
                .write_bytes(false, b"new")
                .unwrap_err()
                .code,
            OpErrorCode::Io
        );
        assert_eq!(fs::read(path).unwrap(), b"existing");
    }

    #[test]
    fn confined_write_respects_overwrite_and_leaves_no_temps() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("write");
        fs::create_dir_all(&root).unwrap();
        let policy = PathPolicy::restricted(Vec::<&Path>::new(), [&root]).unwrap();

        let target = check_output(&policy, &root.join("nested/report.txt"), false).unwrap();
        target.write_bytes(false, b"first").unwrap();
        assert_eq!(fs::read(root.join("nested/report.txt")).unwrap(), b"first");

        // Second write without overwrite fails safely, preserving existing bytes.
        assert_eq!(
            check_output(&policy, &root.join("nested/report.txt"), false)
                .unwrap_err()
                .code,
            OpErrorCode::Io
        );
        // Even if target appears after check_output (noclobber race), write refuses to clobber.
        let delayed = check_output(&policy, &root.join("nested/raced.txt"), false).unwrap();
        fs::write(root.join("nested/raced.txt"), b"existing").unwrap();
        assert_eq!(
            delayed.write_bytes(false, b"new").unwrap_err().code,
            OpErrorCode::Io
        );
        assert_eq!(
            fs::read(root.join("nested/raced.txt")).unwrap(),
            b"existing"
        );

        // Temp files are cleaned up on failure too.
        let left: Vec<_> = fs::read_dir(root.join("nested"))
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(left.is_empty(), "stale temp files left behind: {left:?}");
    }

    #[cfg(unix)]
    #[test]
    fn confined_write_blocks_post_check_symlink_swap_toctou() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let write_root = dir.path().join("write");
        let outside = dir.path().join("outside");
        fs::create_dir_all(&write_root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let policy = PathPolicy::restricted(Vec::<&Path>::new(), [&write_root]).unwrap();

        // 1. Intermediate folder swapped to an outside symlink after check_output.
        let folder_swap = check_output(&policy, &write_root.join("sub/escape.txt"), true).unwrap();
        symlink(&outside, write_root.join("sub")).unwrap();
        let err = folder_swap.write_bytes(true, b"pwned").unwrap_err();
        assert_eq!(err.code, OpErrorCode::PathDenied, "{err:?}");
        assert!(!outside.join("escape.txt").exists());

        // 2. Final file swapped to an outside symlink after check_output.
        fs::write(outside.join("victim.txt"), b"keep").unwrap();
        let file_swap = check_output(&policy, &write_root.join("link.txt"), true).unwrap();
        symlink(outside.join("victim.txt"), write_root.join("link.txt")).unwrap();
        let err = file_swap.write_bytes(true, b"overwritten").unwrap_err();
        assert_eq!(err.code, OpErrorCode::PathDenied, "{err:?}");
        assert_eq!(fs::read(outside.join("victim.txt")).unwrap(), b"keep");
    }
}
