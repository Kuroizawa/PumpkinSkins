//! `RealFs`: the core [`Fs`] over `std::fs`, rooted at the plugin data folder (a WASI preopen).
//!
//! Atomic writes are `<file>.tmp` + `rename` (rule R6). Should `rename` fail on the preopen the
//! write falls back to a direct write once and logs a single warning (plan B1).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use skins_core::storage::{DirEntry, Fs, FsError};
use tracing::warn;

static RENAME_WARNED: AtomicBool = AtomicBool::new(false);

/// Whether an atomic write ever had to fall back to a direct write.
#[must_use]
pub fn rename_fallback_used() -> bool {
    RENAME_WARNED.load(Ordering::Relaxed)
}

/// Filesystem rooted at the data folder; all paths are relative with `/` separators.
#[derive(Debug, Clone)]
pub struct RealFs {
    root: PathBuf,
}

impl RealFs {
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn resolve(&self, rel: &str) -> Result<PathBuf, FsError> {
        let mut out = self.root.clone();
        for part in rel.split('/') {
            if part.is_empty() || part == "." {
                continue;
            }
            if part == ".." {
                return Err(FsError::InvalidPath(rel.to_string()));
            }
            out.push(part);
        }
        Ok(out)
    }
}

fn io_err(err: &std::io::Error, path: &str) -> FsError {
    if err.kind() == ErrorKind::NotFound {
        FsError::NotFound(path.to_string())
    } else {
        FsError::Io(format!("{path}: {err}"))
    }
}

fn ensure_parent(path: &Path) -> Result<(), FsError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| FsError::Io(format!("{}: {e}", parent.display())))?;
    }
    Ok(())
}

impl Fs for RealFs {
    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, FsError> {
        let full = self.resolve(path)?;
        match std::fs::read(&full) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_err(&e, path)),
        }
    }

    fn write_atomic(&mut self, path: &str, data: &[u8]) -> Result<(), FsError> {
        let full = self.resolve(path)?;
        ensure_parent(&full)?;
        let mut tmp_name = full.as_os_str().to_os_string();
        tmp_name.push(".tmp");
        let tmp = PathBuf::from(tmp_name);
        if let Err(e) = std::fs::write(&tmp, data) {
            // Full disk or unwritable folder: the old file was never touched, but a partial
            // temporary file must not stay behind (it would show up in directory sweeps).
            let _ = std::fs::remove_file(&tmp);
            return Err(io_err(&e, path));
        }
        match std::fs::rename(&tmp, &full) {
            Ok(()) => Ok(()),
            Err(e) => {
                if !RENAME_WARNED.swap(true, Ordering::Relaxed) {
                    warn!("rename is not available on the data folder ({e}); writing files directly");
                }
                // The direct write truncates first: keep the old bytes so that a failure (full
                // disk) can put them back instead of leaving a truncated file.
                let old = std::fs::read(&full).ok();
                let direct = std::fs::write(&full, data).map_err(|e2| io_err(&e2, path));
                if direct.is_err()
                    && let Some(old) = old
                {
                    let _ = std::fs::write(&full, old);
                }
                let _ = std::fs::remove_file(&tmp);
                direct
            }
        }
    }

    fn delete(&mut self, path: &str) -> Result<bool, FsError> {
        let full = self.resolve(path)?;
        match std::fs::remove_file(&full) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io_err(&e, path)),
        }
    }

    fn list_dir(&self, dir: &str) -> Result<Vec<DirEntry>, FsError> {
        let full = self.resolve(dir)?;
        let read = std::fs::read_dir(&full).map_err(|e| io_err(&e, dir))?;
        let mut out = Vec::new();
        for entry in read {
            let Ok(entry) = entry else { continue };
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            out.push(DirEntry { name, is_dir });
        }
        out.sort();
        Ok(out)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), FsError> {
        let src = self.resolve(from)?;
        let dst = self.resolve(to)?;
        ensure_parent(&dst)?;
        std::fs::rename(&src, &dst).map_err(|e| io_err(&e, from))
    }

    fn create_dirs(&mut self, dir: &str) -> Result<(), FsError> {
        let full = self.resolve(dir)?;
        std::fs::create_dir_all(&full).map_err(|e| io_err(&e, dir))
    }

    fn exists(&self, path: &str) -> bool {
        self.resolve(path).map(|p| p.exists()).unwrap_or(false)
    }

    fn is_dir(&self, path: &str) -> bool {
        self.resolve(path).map(|p| p.is_dir()).unwrap_or(false)
    }
}
