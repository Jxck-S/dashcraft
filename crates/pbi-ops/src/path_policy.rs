//! [`PathPolicy`]: which files a command may read and write.
//!
//! Every path a command receives (documents, blob maps, CSVs, output files
//! and folders) goes through [`PathPolicy::check_read`] or
//! [`PathPolicy::check_write`] before it is used.
//!
//! - **Unrestricted** (the default, used by the CLI): paths are used as
//!   given, relative to the process's working directory.
//! - **Restricted** (agents, automation hosts): reads must resolve inside a
//!   read root (or a write root), writes inside a write root. Relative paths
//!   are resolved against the base directory (default: the first read root,
//!   else the first write root). The existing part of a path is
//!   canonicalized (symlinks resolved, `..` applied) and must stay inside a
//!   root; the part that does not exist yet may only contain plain names (no
//!   `..`), and a dangling symlink at its start is refused, so neither `..`
//!   nor a symlink can escape the roots. Writing to an existing symlink is
//!   refused.
//!
//! **TOCTOU confinement.** Restricted roots hold opened [`cap_std::fs::Dir`]
//! capability handles. File reads performed inside `pbi-ops` (such as
//! [`PathPolicy::check_blob_map`]) and all confined writes in [`crate::files`]
//! and export/render commands open, inspect, create directories and rename
//! relative to those capability handles rather than re-walking ambient paths.
//! Readers in `pbi-core` and `pbi-session` still accept `&Path`; `check_read`
//! and `check_write` therefore continue to return canonicalized [`PathBuf`]s
//! alongside handle-level confinement for operations executed within `pbi-ops`.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use cap_std::ambient_authority;
use cap_std::fs::Dir;

use crate::error::OpError;

/// A canonicalized root directory paired with an opened capability handle.
#[derive(Clone)]
struct RootDir {
    path: PathBuf,
    dir: Arc<Dir>,
}

impl RootDir {
    fn open(root: &Path) -> Result<Self, OpError> {
        let canon = fs::canonicalize(root)
            .map_err(|e| OpError::not_found(format!("root {}: {e}", root.display())))?;
        if !canon.is_dir() {
            return Err(OpError::invalid_params(format!(
                "root {} is not a folder",
                root.display()
            )));
        }
        let dir = Dir::open_ambient_dir(&canon, ambient_authority())
            .map_err(|e| OpError::io(format!("root {}: {e}", root.display())))?;
        Ok(Self {
            path: canon,
            dir: Arc::new(dir),
        })
    }
}

impl fmt::Debug for RootDir {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RootDir").field(&self.path).finish()
    }
}

impl PartialEq for RootDir {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

impl Eq for RootDir {}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RootList {
    paths: Vec<PathBuf>,
    dirs: Vec<RootDir>,
}

impl RootList {
    fn open<I>(roots: I) -> Result<Self, OpError>
    where
        I: IntoIterator,
        I::Item: AsRef<Path>,
    {
        let mut paths = Vec::new();
        let mut dirs = Vec::new();
        for root in roots {
            let opened = RootDir::open(root.as_ref())?;
            paths.push(opened.path.clone());
            dirs.push(opened);
        }
        Ok(Self { paths, dirs })
    }
}

/// A path confined to a capability [`Dir`] handle (for `pbi-ops`-internal I/O).
#[derive(Clone)]
pub(crate) struct ConfinedPath {
    pub(crate) root: Arc<Dir>,
    /// Normalized path relative to `root` (`PathBuf::new()` denotes the root itself).
    pub(crate) rel: PathBuf,
}

impl fmt::Debug for ConfinedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfinedPath")
            .field("rel", &self.rel)
            .finish_non_exhaustive()
    }
}

/// Canonical display path plus optional capability handle (present when restricted).
#[derive(Debug, Clone)]
pub(crate) struct ResolvedPath {
    pub(crate) path: PathBuf,
    pub(crate) confined: Option<ConfinedPath>,
}

/// Read and write roots; see the [module docs](self).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathPolicy {
    /// `None`: unrestricted.
    read_roots: Option<RootList>,
    /// `None`: unrestricted.
    write_roots: Option<RootList>,
    base_dir: Option<PathBuf>,
}

/// Which roots a path is checked against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    Read,
    Write,
}

impl Access {
    fn verb(self) -> &'static str {
        match self {
            Access::Read => "read",
            Access::Write => "write",
        }
    }
}

impl PathPolicy {
    /// No restriction: every path is used as given.
    #[must_use]
    pub fn unrestricted() -> Self {
        Self::default()
    }

    /// Reads confined to `read_roots` (and `write_roots`), writes to
    /// `write_roots`. Each root must be an existing folder; it is
    /// canonicalized. Empty lists allow nothing.
    ///
    /// # Errors
    /// [`OpErrorCode::NotFound`](crate::OpErrorCode::NotFound) or
    /// [`OpErrorCode::InvalidParams`](crate::OpErrorCode::InvalidParams) for
    /// a root that is missing or not a folder.
    pub fn restricted<R, W>(read_roots: R, write_roots: W) -> Result<Self, OpError>
    where
        R: IntoIterator,
        R::Item: AsRef<Path>,
        W: IntoIterator,
        W::Item: AsRef<Path>,
    {
        let read = RootList::open(read_roots)?;
        let write = RootList::open(write_roots)?;
        let base_dir = read.paths.first().or_else(|| write.paths.first()).cloned();
        Ok(Self {
            read_roots: Some(read),
            write_roots: Some(write),
            base_dir,
        })
    }

    /// Resolves relative paths against `dir` (restricted policies only).
    #[must_use]
    pub fn with_base_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.base_dir = Some(dir.into());
        self
    }

    /// `true` unless the policy is [`unrestricted`](Self::unrestricted).
    #[must_use]
    pub fn is_restricted(&self) -> bool {
        self.read_roots.is_some() || self.write_roots.is_some()
    }

    /// The canonical read roots (`None`: unrestricted).
    #[must_use]
    pub fn read_roots(&self) -> Option<&[PathBuf]> {
        self.read_roots.as_ref().map(|r| r.paths.as_slice())
    }

    /// The canonical write roots (`None`: unrestricted).
    #[must_use]
    pub fn write_roots(&self) -> Option<&[PathBuf]> {
        self.write_roots.as_ref().map(|w| w.paths.as_slice())
    }

    /// The path to read `path` from.
    ///
    /// # Errors
    /// [`OpErrorCode::PathDenied`](crate::OpErrorCode::PathDenied) outside
    /// the roots, [`OpErrorCode::InvalidParams`](crate::OpErrorCode::InvalidParams)
    /// for an empty path.
    pub fn check_read(&self, path: &Path) -> Result<PathBuf, OpError> {
        self.resolve_read(path).map(|r| r.path)
    }

    /// The path to write `path` to (it may not exist yet).
    ///
    /// # Errors
    /// As [`check_read`](Self::check_read); writing to a symlink is refused.
    pub fn check_write(&self, path: &Path) -> Result<PathBuf, OpError> {
        self.resolve_write(path).map(|r| r.path)
    }

    /// Checks a `blob-map.json` and, under a restricted policy, every local
    /// file it maps (relative to the map's folder) for reading.
    ///
    /// # Errors
    /// As [`check_read`](Self::check_read); an unreadable or malformed map
    /// under a restricted policy.
    pub fn check_blob_map(&self, path: &Path) -> Result<PathBuf, OpError> {
        let resolved = self.resolve_read(path)?;
        let Some(confined) = resolved.confined else {
            return Ok(resolved.path);
        };
        let map = resolved.path;
        let text = confined
            .root
            .read_to_string(&confined.rel)
            .map_err(|e| OpError::io(format!("cannot read blob map {}: {e}", path.display())))?;
        let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
            OpError::invalid_params(format!("blob map {} is not JSON: {e}", path.display()))
        })?;
        let base = map.parent().map(Path::to_path_buf).unwrap_or_default();
        let targets = json
            .get("containers")
            .and_then(serde_json::Value::as_object)
            .into_iter()
            .flat_map(|c| c.values())
            .filter_map(serde_json::Value::as_object)
            .flat_map(|blobs| blobs.values())
            .filter_map(serde_json::Value::as_str);
        for rel in targets {
            self.check_read(&base.join(rel))
                .map_err(|e| e.context(format!("blob map {}", path.display())))?;
        }
        Ok(map)
    }

    pub(crate) fn resolve_read(&self, path: &Path) -> Result<ResolvedPath, OpError> {
        self.check(path, Access::Read)
    }

    pub(crate) fn resolve_write(&self, path: &Path) -> Result<ResolvedPath, OpError> {
        self.check(path, Access::Write)
    }

    fn check(&self, path: &Path, access: Access) -> Result<ResolvedPath, OpError> {
        if path.as_os_str().is_empty() {
            return Err(OpError::invalid_params("the path is empty"));
        }
        let roots: Vec<&RootDir> = match access {
            Access::Read => match (&self.read_roots, &self.write_roots) {
                (None, None) => {
                    return Ok(ResolvedPath {
                        path: path.to_path_buf(),
                        confined: None,
                    });
                }
                (r, w) => r
                    .iter()
                    .flat_map(|l| &l.dirs)
                    .chain(w.iter().flat_map(|l| &l.dirs))
                    .collect(),
            },
            Access::Write => match &self.write_roots {
                None if self.read_roots.is_none() => {
                    return Ok(ResolvedPath {
                        path: path.to_path_buf(),
                        confined: None,
                    });
                }
                None => Vec::new(),
                Some(w) => w.dirs.iter().collect(),
            },
        };
        let denied = |why: &str| {
            OpError::path_denied(format!("{} {}: {why}", access.verb(), path.display()))
        };
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            match &self.base_dir {
                Some(base) => base.join(path),
                None => return Err(denied("relative paths need a base folder")),
            }
        };
        if access == Access::Write
            && fs::symlink_metadata(&absolute).is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err(denied("refusing to write through a symlink"));
        }
        resolve_in_roots(&absolute, &roots, access).map_err(|why| denied(&why))
    }
}

/// Matches `path`'s deepest existing ancestor to an allowed [`RootDir`] and
/// verifies both the existing portion and any trailing missing components
/// through that root's `cap-std` [`Dir`] handle.
fn resolve_in_roots(
    path: &Path,
    roots: &[&RootDir],
    access: Access,
) -> Result<ResolvedPath, String> {
    let mut existing = path;
    let mut rest: Vec<Component<'_>> = Vec::new();
    loop {
        if existing.exists() {
            break;
        }
        let Some(name) = existing.components().next_back() else {
            return Err("no part of the path exists".to_owned());
        };
        rest.push(name);
        existing = match existing.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => return Err("no part of the path exists".to_owned()),
        };
    }
    let existing_canon = fs::canonicalize(existing).map_err(|e| format!("cannot resolve: {e}"))?;
    // Pick the most specific matching root so relative paths stay as tight as possible.
    let root = roots
        .iter()
        .copied()
        .filter(|r| existing_canon.starts_with(&r.path))
        .max_by_key(|r| r.path.as_os_str().len())
        .ok_or_else(|| format!("outside the allowed {} roots", access.verb()))?;

    let mut rel = existing_canon
        .strip_prefix(&root.path)
        .map(Path::to_path_buf)
        .map_err(|e| format!("cannot resolve: {e}"))?;
    if !rel.as_os_str().is_empty() {
        root.dir
            .metadata(&rel)
            .map_err(|e| map_cap_error(&e, access))?;
        if access == Access::Write
            && rest.is_empty()
            && root
                .dir
                .symlink_metadata(&rel)
                .is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err("refusing to write through a symlink".to_owned());
        }
    }
    for (i, c) in rest.iter().rev().enumerate() {
        match c {
            Component::Normal(name) => {
                rel.push(name);
                if i == 0 && root.dir.symlink_metadata(&rel).is_ok() {
                    // Exists without `exists()`: a dangling symlink.
                    return Err("refusing a dangling symlink".to_owned());
                }
            }
            Component::CurDir => {}
            _ => return Err("`..` is not allowed after a missing folder".to_owned()),
        }
    }
    let resolved_path = if rel.as_os_str().is_empty() {
        root.path.clone()
    } else {
        root.path.join(&rel)
    };
    Ok(ResolvedPath {
        path: resolved_path,
        confined: Some(ConfinedPath {
            root: Arc::clone(&root.dir),
            rel,
        }),
    })
}

fn map_cap_error(err: &io::Error, access: Access) -> String {
    if err.kind() == io::ErrorKind::PermissionDenied {
        format!("outside the allowed {} roots", access.verb())
    } else {
        format!("cannot resolve: {err}")
    }
}
