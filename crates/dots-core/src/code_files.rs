//! The Code screen's view of a sol's folder: list a folder, read a text file, save one.
//!
//! Every path the screen sends is relative to the sol's folder, and is checked here before
//! anything is read or written: it may not name a parent (`..`), a drive or an absolute path,
//! and where it leads once links are followed must still be inside the folder. The folder
//! itself comes from the sol's record, never from the screen.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// The largest file the screen opens or saves. A larger one is listed but not read.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// The most entries one folder lists; the rest are left out and the listing says so.
pub const MAX_ENTRIES: usize = 2000;
/// A file with a NUL byte in its first bytes is not text (as git decides it).
const BINARY_PROBE: usize = 8000;

/// One file or folder in a listing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodeEntry {
    pub name: String,
    pub dir: bool,
    /// Bytes; 0 for a folder.
    pub size: u64,
}

/// A folder's entries, folders first, each group by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodeListing {
    pub entries: Vec<CodeEntry>,
    /// The folder holds more than [`MAX_ENTRIES`]; only the first are listed.
    pub truncated: bool,
}

/// A file as the screen opens it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CodeFile {
    /// UTF-8 text. `stamp` is what a save sends back, so a file changed on disk since is
    /// not overwritten unseen.
    Text { text: String, stamp: String },
    /// Not UTF-8 text; the screen does not open it.
    Binary { size: u64 },
    /// Over [`MAX_FILE_BYTES`].
    TooLarge { size: u64 },
}

/// A save's answer: the file's new stamp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodeSaved {
    pub stamp: String,
}

/// One side of a changed file, for the Code screen's diff: the file before a run, or after it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CodeSide {
    Text {
        text: String,
    },
    /// No file on this side: the run added it, or deleted it.
    Absent,
    /// Not UTF-8 text.
    Binary,
    /// Over [`MAX_FILE_BYTES`].
    TooLarge,
}

/// A file a run changed, as it was before the run and as the run left it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileSides {
    pub before: CodeSide,
    pub after: CodeSide,
}

impl CodeSide {
    /// A file's bytes as a side of a diff.
    pub fn of(bytes: Vec<u8>) -> CodeSide {
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return CodeSide::TooLarge;
        }
        if bytes.iter().take(BINARY_PROBE).any(|b| *b == 0) {
            return CodeSide::Binary;
        }
        match String::from_utf8(bytes) {
            Ok(text) => CodeSide::Text { text },
            Err(_) => CodeSide::Binary,
        }
    }

    /// The file `rel` of `root` as it is on disk now; absent when it is not there.
    pub fn on_disk(root: &Path, rel: &str) -> Result<CodeSide> {
        match read(root, rel) {
            Ok(CodeFile::Text { text, .. }) => Ok(CodeSide::Text { text }),
            Ok(CodeFile::Binary { .. }) => Ok(CodeSide::Binary),
            Ok(CodeFile::TooLarge { .. }) => Ok(CodeSide::TooLarge),
            Err(Error::NotFound(_)) => Ok(CodeSide::Absent),
            Err(e) => Err(e),
        }
    }
}

/// Refuses a path that is not a plain relative one: a parent (`..`), a drive, an absolute
/// path, a colon. What `resolve` checks before it looks at the disk, for a path that is
/// looked up somewhere else (in a commit).
pub fn check_relative(rel: &str) -> Result<()> {
    let plain = Path::new(rel)
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    if rel.is_empty() || rel.contains(':') || rel.contains('\0') || !plain {
        return Err(Error::Invalid(format!(
            "{rel} is not a path inside the folder"
        )));
    }
    Ok(())
}

/// The folder as the file system names it, or why it cannot be opened.
fn root_of(root: &Path) -> Result<PathBuf> {
    if root.as_os_str().is_empty() {
        return Err(Error::Invalid("this sol has no folder".into()));
    }
    let real = fs::canonicalize(root)
        .map_err(|_| Error::NotFound(format!("folder {} no longer exists", root.display())))?;
    if !real.is_dir() {
        return Err(Error::Invalid(format!(
            "{} is not a folder",
            root.display()
        )));
    }
    Ok(real)
}

/// Where `rel` leads inside `root`, links followed. `rel` is relative with `/` between its
/// parts; the empty path is the folder itself. What it names must exist.
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf> {
    let real_root = root_of(root)?;
    let outside = || Error::Invalid(format!("{rel} is not inside the sol's folder"));
    // A colon names a drive or, on Windows, another stream of the same file.
    if rel.contains(':') || rel.contains('\0') {
        return Err(outside());
    }
    let mut path = real_root.clone();
    for part in Path::new(rel).components() {
        match part {
            Component::Normal(name) => path.push(name),
            Component::CurDir => {}
            _ => return Err(outside()),
        }
    }
    let real = fs::canonicalize(&path).map_err(|_| Error::NotFound(format!("no {rel} here")))?;
    if !real.starts_with(&real_root) {
        return Err(outside());
    }
    Ok(real)
}

/// What tells one saved state of a file from another: when it was changed and how long it is.
fn stamp_of(meta: &fs::Metadata) -> String {
    let changed = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{changed}-{}", meta.len())
}

/// The entries of the folder `rel`, one level. The repository's own `.git` is left out.
pub fn list(root: &Path, rel: &str) -> Result<CodeListing> {
    let dir = resolve(root, rel)?;
    if !dir.is_dir() {
        return Err(Error::Invalid(format!("{rel} is not a folder")));
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == ".git" {
            continue;
        }
        // A link is listed as what it leads to; one that leads nowhere is left out.
        let Ok(meta) = fs::metadata(entry.path()) else {
            continue;
        };
        let dir = meta.is_dir();
        entries.push(CodeEntry {
            name,
            dir,
            size: if dir { 0 } else { meta.len() },
        });
    }
    entries.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    let truncated = entries.len() > MAX_ENTRIES;
    entries.truncate(MAX_ENTRIES);
    Ok(CodeListing { entries, truncated })
}

/// The file `rel` as text, or why the screen does not open it.
pub fn read(root: &Path, rel: &str) -> Result<CodeFile> {
    let path = resolve(root, rel)?;
    let meta = fs::metadata(&path)?;
    if !meta.is_file() {
        return Err(Error::Invalid(format!("{rel} is not a file")));
    }
    let size = meta.len();
    if size > MAX_FILE_BYTES {
        return Ok(CodeFile::TooLarge { size });
    }
    let bytes = fs::read(&path)?;
    if bytes.iter().take(BINARY_PROBE).any(|b| *b == 0) {
        return Ok(CodeFile::Binary { size });
    }
    match String::from_utf8(bytes) {
        // Stamped after the read, from the file as it is now.
        Ok(text) => Ok(CodeFile::Text {
            text,
            stamp: stamp_of(&fs::metadata(&path)?),
        }),
        Err(_) => Ok(CodeFile::Binary { size }),
    }
}

/// Saves `text` as the file `rel`, which must exist. With `stamp` (what the read or the last
/// save answered), a file changed on disk since is left as it is and the save is a conflict.
/// The file is written in place, so it keeps its permissions and what links to it.
pub fn write(root: &Path, rel: &str, text: &str, stamp: Option<&str>) -> Result<CodeSaved> {
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(Error::Invalid(format!(
            "{rel} would be over {} MB, more than this screen saves",
            MAX_FILE_BYTES / (1024 * 1024)
        )));
    }
    let path = resolve(root, rel)?;
    let meta = fs::metadata(&path)?;
    if !meta.is_file() {
        return Err(Error::Invalid(format!("{rel} is not a file")));
    }
    if let Some(stamp) = stamp {
        if stamp != stamp_of(&meta) {
            return Err(Error::Conflict(format!(
                "{rel} changed on disk since it was opened"
            )));
        }
    }
    if meta.permissions().readonly() {
        return Err(Error::Invalid(format!("{rel} is read-only")));
    }
    fs::write(&path, text)?;
    Ok(CodeSaved {
        stamp: stamp_of(&fs::metadata(&path)?),
    })
}
