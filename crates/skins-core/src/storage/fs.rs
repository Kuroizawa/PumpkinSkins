//! Abstract relative-path filesystem trait (`Fs`) and deterministic in-memory
//! implementation (`MemFs`) for pure-Rust storage tests (Plan A1, Rule R6).

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Error returned by [`Fs`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsError {
    /// Generic I/O failure message.
    Io(String),
    /// Source file or directory did not exist.
    NotFound(String),
    /// Destination already existed when not permitted.
    AlreadyExists(String),
    /// Path was malformed.
    InvalidPath(String),
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => f.write_str(msg),
            Self::NotFound(path) => write!(f, "not found: {path}"),
            Self::AlreadyExists(path) => write!(f, "already exists: {path}"),
            Self::InvalidPath(path) => write!(f, "invalid path: {path}"),
        }
    }
}

impl std::error::Error for FsError {}

/// Single child entry returned by [`Fs::list_dir`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DirEntry {
    /// Immediate child name (without parent directory prefix).
    pub name: String,
    /// `true` if this entry is a directory, `false` if it is a regular file.
    pub is_dir: bool,
}

/// Pure filesystem abstraction rooted at the plugin's data folder.
///
/// All paths are relative to the data folder using `'/'` separators (e.g.
/// `"skins/069a79f4-44e9-4726-a5be-fca90e38aaf5.playerskin"`, `""` for the
/// data folder itself).
pub trait Fs {
    /// Read a regular file into bytes. Returns `Ok(None)` if the file does not exist.
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, FsError>;

    /// Write `data` atomically to `path`, creating parent directories as needed.
    fn write_atomic(&mut self, path: &str, data: &[u8]) -> Result<(), FsError>;

    /// Delete a regular file if it exists. Returns `Ok(true)` if removed, `Ok(false)` if absent.
    fn delete(&mut self, path: &str) -> Result<bool, FsError>;

    /// List direct children of `dir` (`""` means the data folder root).
    /// Returns `Err(FsError::NotFound)` if `dir` does not exist or is not a directory.
    fn list_dir(&self, dir: &str) -> Result<Vec<DirEntry>, FsError>;

    /// Rename a file or directory from `from` to `to` (creating parent dirs of `to` if needed).
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FsError>;

    /// Create `dir` and all missing parent directories (idempotent).
    fn create_dirs(&mut self, dir: &str) -> Result<(), FsError>;

    /// Return `true` if a file or directory exists at `path`.
    fn exists(&self, path: &str) -> bool;

    /// Return `true` if a directory exists at `path`.
    fn is_dir(&self, path: &str) -> bool;

    /// Write `data` atomically only when the file does not exist or its current bytes differ
    /// (mirrors `SRHelpers.writeIfNeeded`, upgraded with atomic writes per Rule R6).
    ///
    /// Returns `Ok(true)` if written, `Ok(false)` if unchanged.
    fn write_if_needed(&mut self, path: &str, data: &[u8]) -> Result<bool, FsError> {
        if let Some(existing) = self.read(path)?
            && existing == data
        {
            return Ok(false);
        }
        self.write_atomic(path, data)?;
        Ok(true)
    }

    /// Convenience helper returning just the child names of `dir`.
    fn list_dir_names(&self, dir: &str) -> Result<Vec<String>, FsError> {
        Ok(self
            .list_dir(dir)?
            .into_iter()
            .map(|entry| entry.name)
            .collect())
    }
}

/// Normalize a relative data-folder path to canonical slash-separated form without
/// leading/trailing slashes. `""` represents the data folder root.
#[must_use]
pub fn normalize_rel_path(path: &str) -> String {
    let mut parts = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        parts.push(part);
    }
    parts.join("/")
}

/// Return the parent directory of a normalized relative path, or `""` for top-level entries.
#[must_use]
pub fn parent_dir(norm_path: &str) -> &str {
    match norm_path.rfind('/') {
        Some(idx) => norm_path.get(..idx).unwrap_or(""),
        None => "",
    }
}

/// Join a directory and child name using `'/'`.
#[must_use]
pub fn join_rel(dir: &str, name: &str) -> String {
    let d = normalize_rel_path(dir);
    let n = name.trim_start_matches('/');
    if d.is_empty() {
        n.to_string()
    } else if n.is_empty() {
        d
    } else {
        format!("{d}/{n}")
    }
}

/// Deterministic in-memory [`Fs`] implementation for unit tests.
///
/// Tracks read/write/list counts so tests can assert caching and index efficiency,
/// and supports deterministic I/O error injection.
#[derive(Debug, Clone)]
pub struct MemFs {
    dirs: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
    read_count: Cell<usize>,
    write_count: usize,
    list_count: Cell<usize>,
    /// Optional substring filter: reads matching this substring return an `FsError::Io`.
    fail_reads_containing: Option<String>,
    /// Optional substring filter: writes matching this substring return an `FsError::Io`.
    fail_writes_containing: Option<String>,
    /// Optional substring filter: directory listings matching this substring return `FsError::Io`.
    fail_lists_containing: Option<String>,
}

impl Default for MemFs {
    fn default() -> Self {
        Self::new()
    }
}

impl MemFs {
    /// Create an empty `MemFs` with only the root directory `""`.
    #[must_use]
    pub fn new() -> Self {
        let mut dirs = BTreeSet::new();
        dirs.insert(String::new());
        Self {
            dirs,
            files: BTreeMap::new(),
            read_count: Cell::new(0),
            write_count: 0,
            list_count: Cell::new(0),
            fail_reads_containing: None,
            fail_writes_containing: None,
            fail_lists_containing: None,
        }
    }

    /// Seed a UTF-8 file directly (creating parent directories), bypassing error injection
    /// and without incrementing `write_count`.
    pub fn seed_str(&mut self, path: &str, content: &str) {
        self.seed_bytes(path, content.as_bytes().to_vec());
    }

    /// Seed raw bytes directly (creating parent directories).
    pub fn seed_bytes(&mut self, path: &str, bytes: Vec<u8>) {
        let norm = normalize_rel_path(path);
        if norm.is_empty() {
            return;
        }
        self.ensure_parents(&norm);
        self.files.insert(norm, bytes);
    }

    /// Read a UTF-8 file directly for test assertions without touching counters.
    #[must_use]
    pub fn get_str(&self, path: &str) -> Option<String> {
        let norm = normalize_rel_path(path);
        self.files
            .get(&norm)
            .and_then(|b| String::from_utf8(b.clone()).ok())
    }

    /// Total number of `Fs::read` calls observed.
    #[must_use]
    pub fn read_count(&self) -> usize {
        self.read_count.get()
    }

    /// Total number of `Fs::write_atomic` calls observed.
    #[must_use]
    pub const fn write_count(&self) -> usize {
        self.write_count
    }

    /// Total number of `Fs::list_dir` calls observed.
    #[must_use]
    pub fn list_count(&self) -> usize {
        self.list_count.get()
    }

    /// Reset all operation counters to zero.
    pub fn reset_counters(&mut self) {
        self.read_count.set(0);
        self.write_count = 0;
        self.list_count.set(0);
    }

    /// Inject `FsError::Io` on reads whose normalized path contains `needle` (or clear with `None`).
    pub fn set_fail_reads(&mut self, needle: Option<&str>) {
        self.fail_reads_containing = needle.map(str::to_string);
    }

    /// Inject `FsError::Io` on writes whose normalized path contains `needle` (or clear with `None`).
    pub fn set_fail_writes(&mut self, needle: Option<&str>) {
        self.fail_writes_containing = needle.map(str::to_string);
    }

    /// Inject `FsError::Io` on `list_dir` whose normalized path contains `needle` (or clear with `None`).
    pub fn set_fail_lists(&mut self, needle: Option<&str>) {
        self.fail_lists_containing = needle.map(str::to_string);
    }

    /// Return all stored file paths in sorted order.
    #[must_use]
    pub fn all_files(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    fn ensure_parents(&mut self, norm_path: &str) {
        let mut cur = String::new();
        let parts: Vec<&str> = norm_path.split('/').collect();
        let dir_parts = parts.len().saturating_sub(1);
        for part in parts.into_iter().take(dir_parts) {
            if !cur.is_empty() {
                cur.push('/');
            }
            cur.push_str(part);
            self.dirs.insert(cur.clone());
        }
    }
}

impl Fs for MemFs {
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, FsError> {
        let norm = normalize_rel_path(path);
        self.read_count.set(self.read_count.get().saturating_add(1));
        if let Some(needle) = &self.fail_reads_containing
            && norm.contains(needle.as_str())
        {
            return Err(FsError::Io(format!("injected read error on {norm}")));
        }
        if self.dirs.contains(&norm) {
            return Err(FsError::Io(format!("cannot read directory as file: {norm}")));
        }
        Ok(self.files.get(&norm).cloned())
    }

    fn write_atomic(&mut self, path: &str, data: &[u8]) -> Result<(), FsError> {
        let norm = normalize_rel_path(path);
        if norm.is_empty() {
            return Err(FsError::InvalidPath("cannot write empty path".to_string()));
        }
        if let Some(needle) = &self.fail_writes_containing
            && norm.contains(needle.as_str())
        {
            return Err(FsError::Io(format!("injected write error on {norm}")));
        }
        if self.dirs.contains(&norm) {
            return Err(FsError::Io(format!("path is a directory: {norm}")));
        }
        self.ensure_parents(&norm);
        self.files.insert(norm, data.to_vec());
        self.write_count = self.write_count.saturating_add(1);
        Ok(())
    }

    fn delete(&mut self, path: &str) -> Result<bool, FsError> {
        let norm = normalize_rel_path(path);
        if let Some(needle) = &self.fail_writes_containing
            && norm.contains(needle.as_str())
        {
            return Err(FsError::Io(format!("injected delete error on {norm}")));
        }
        if self.files.remove(&norm).is_some() {
            return Ok(true);
        }
        if !norm.is_empty() && self.dirs.contains(&norm) {
            let prefix = format!("{norm}/");
            let has_children = self.files.keys().any(|k| k.starts_with(&prefix))
                || self.dirs.iter().any(|d| d.starts_with(&prefix));
            if has_children {
                return Err(FsError::Io(format!("directory not empty: {norm}")));
            }
            self.dirs.remove(&norm);
            return Ok(true);
        }
        Ok(false)
    }

    fn list_dir(&self, dir: &str) -> Result<Vec<DirEntry>, FsError> {
        let norm = normalize_rel_path(dir);
        self.list_count.set(self.list_count.get().saturating_add(1));
        if let Some(needle) = &self.fail_lists_containing
            && norm.contains(needle.as_str())
        {
            return Err(FsError::Io(format!("injected list error on {norm}")));
        }
        if !self.dirs.contains(&norm) {
            return Err(FsError::NotFound(norm));
        }
        let mut entries = Vec::new();
        for d in &self.dirs {
            if d.is_empty() || d == &norm {
                continue;
            }
            if parent_dir(d) == norm
                && let Some(name) = d.rsplit('/').next()
            {
                entries.push(DirEntry {
                    name: name.to_string(),
                    is_dir: true,
                });
            }
        }
        for f in self.files.keys() {
            if parent_dir(f) == norm
                && let Some(name) = f.rsplit('/').next()
            {
                entries.push(DirEntry {
                    name: name.to_string(),
                    is_dir: false,
                });
            }
        }
        entries.sort();
        Ok(entries)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), FsError> {
        let from_norm = normalize_rel_path(from);
        let to_norm = normalize_rel_path(to);
        if from_norm.is_empty() || to_norm.is_empty() {
            return Err(FsError::InvalidPath("cannot rename root".to_string()));
        }
        if let Some(needle) = &self.fail_writes_containing
            && (from_norm.contains(needle.as_str()) || to_norm.contains(needle.as_str()))
        {
            return Err(FsError::Io(format!(
                "injected rename error on {from_norm} -> {to_norm}"
            )));
        }
        if from_norm == to_norm {
            return Ok(());
        }
        if let Some(bytes) = self.files.remove(&from_norm) {
            self.ensure_parents(&to_norm);
            self.files.insert(to_norm, bytes);
            return Ok(());
        }
        if self.dirs.contains(&from_norm) {
            if self.dirs.contains(&to_norm) || self.files.contains_key(&to_norm) {
                return Err(FsError::AlreadyExists(to_norm));
            }
            let prefix = format!("{from_norm}/");
            let moving_dirs: Vec<String> = self
                .dirs
                .iter()
                .filter(|d| *d == &from_norm || d.starts_with(&prefix))
                .cloned()
                .collect();
            let moving_files: Vec<(String, Vec<u8>)> = self
                .files
                .iter()
                .filter(|(k, _)| k.starts_with(&prefix))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();

            for d in &moving_dirs {
                self.dirs.remove(d);
            }
            for (k, _) in &moving_files {
                self.files.remove(k);
            }

            self.ensure_parents(&to_norm);
            for d in moving_dirs {
                let new_d = if d == from_norm {
                    to_norm.clone()
                } else {
                    let suffix = d.strip_prefix(&prefix).unwrap_or("");
                    format!("{to_norm}/{suffix}")
                };
                self.dirs.insert(new_d);
            }
            for (k, v) in moving_files {
                let suffix = k.strip_prefix(&prefix).unwrap_or("");
                self.files.insert(format!("{to_norm}/{suffix}"), v);
            }
            return Ok(());
        }
        Err(FsError::NotFound(from_norm))
    }

    fn create_dirs(&mut self, dir: &str) -> Result<(), FsError> {
        let norm = normalize_rel_path(dir);
        if norm.is_empty() {
            return Ok(());
        }
        if let Some(needle) = &self.fail_writes_containing
            && norm.contains(needle.as_str())
        {
            return Err(FsError::Io(format!("injected mkdir error on {norm}")));
        }
        let mut cur = String::new();
        for part in norm.split('/') {
            if !cur.is_empty() {
                cur.push('/');
            }
            cur.push_str(part);
            if self.files.contains_key(&cur) {
                return Err(FsError::Io(format!("file exists at directory path: {cur}")));
            }
            self.dirs.insert(cur.clone());
        }
        Ok(())
    }

    fn exists(&self, path: &str) -> bool {
        let norm = normalize_rel_path(path);
        self.dirs.contains(&norm) || self.files.contains_key(&norm)
    }

    fn is_dir(&self, path: &str) -> bool {
        let norm = normalize_rel_path(path);
        self.dirs.contains(&norm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memfs_write_read_delete_and_write_if_needed() {
        let mut fs = MemFs::new();
        assert_eq!(fs.read("skins/a.customskin").unwrap(), None);

        assert!(fs.write_if_needed("skins/a.customskin", b"hello").unwrap());
        assert_eq!(fs.write_count(), 1);
        assert!(fs.is_dir("skins"));
        assert!(fs.exists("skins/a.customskin"));

        // Second write with identical content is skipped.
        assert!(!fs.write_if_needed("skins/a.customskin", b"hello").unwrap());
        assert_eq!(fs.write_count(), 1);

        // Changed content writes.
        assert!(fs.write_if_needed("skins/a.customskin", b"world").unwrap());
        assert_eq!(fs.write_count(), 2);
        assert_eq!(
            fs.read("skins/a.customskin").unwrap(),
            Some(b"world".to_vec())
        );

        assert!(fs.delete("skins/a.customskin").unwrap());
        assert!(!fs.delete("skins/a.customskin").unwrap());
    }

    #[test]
    fn memfs_rename_directory_and_list_dir() {
        let mut fs = MemFs::new();
        fs.seed_str("Skins/Notch.skin", "v\ns");
        fs.seed_str("Skins/nested/a.txt", "1");

        fs.rename("Skins", "skins_temp").unwrap();
        fs.rename("skins_temp", "skins").unwrap();

        assert!(!fs.exists("Skins"));
        assert!(fs.is_dir("skins"));
        assert_eq!(fs.get_str("skins/Notch.skin").as_deref(), Some("v\ns"));
        assert_eq!(fs.get_str("skins/nested/a.txt").as_deref(), Some("1"));

        let root_entries = fs.list_dir("").unwrap();
        assert_eq!(
            root_entries,
            vec![DirEntry {
                name: "skins".to_string(),
                is_dir: true,
            }]
        );
    }

    #[test]
    fn memfs_error_injection() {
        let mut fs = MemFs::new();
        fs.seed_str("players/a.player", "{}");
        fs.set_fail_reads(Some("a.player"));
        assert!(fs.read("players/a.player").is_err());

        fs.set_fail_reads(None);
        fs.set_fail_writes(Some("a.player"));
        assert!(fs.write_atomic("players/a.player", b"x").is_err());
    }
}
