//! More of the Code screen's work in a sol's folder: search its files, read what git says
//! changed, and make, rename and delete files and folders.
//!
//! As in `code_files`, every path is relative to the sol's folder and may not lead out of it.
//! A new name is one plain name in a folder that is itself inside the sol's folder; a rename or
//! a delete acts on the entry itself, so a link is renamed or removed, never what it leads to.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::code_files::{resolve, MAX_FILE_BYTES};
use crate::workspace::git_raw;
use crate::{Error, Result};

/// The most matches a search answers; the rest are left out and the answer says so.
pub const MAX_MATCHES: usize = 500;
/// The most files a search reads.
pub const MAX_SEARCHED_FILES: usize = 20_000;
/// The longest search text.
pub const MAX_QUERY_CHARS: usize = 200;
/// How much of a matching line is shown.
pub const MAX_LINE_CHARS: usize = 240;
/// The most changed paths `status` lists.
pub const MAX_STATUS_ENTRIES: usize = 5000;
/// A file with a NUL byte in its first bytes is not text (as git decides it).
const BINARY_PROBE: usize = 8000;

/// One line that holds the search text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchMatch {
    /// The file, relative to the sol's folder, `/` between its parts.
    pub path: String,
    /// The line, from 1.
    pub line: u32,
    /// Where on the line the text starts, in characters from 1.
    pub column: u32,
    /// The line, without the space around it, cut at [`MAX_LINE_CHARS`].
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResults {
    pub matches: Vec<SearchMatch>,
    /// More matched, or more files exist, than the search went through.
    pub truncated: bool,
}

/// `path` under `root` as the screen names it: `/` between the parts on every system.
fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = rel.iter().map(|part| part.to_str()).collect();
    Some(parts?.join("/"))
}

/// The lines of the folder's text files that hold `query`, in the order of their paths. Files
/// git ignores are skipped (also in a folder that is no repository but has a `.gitignore`), and
/// so are `.git`, files that are not text and files over [`MAX_FILE_BYTES`]. One match a line.
pub fn search(root: &Path, query: &str, case_sensitive: bool) -> Result<SearchResults> {
    let query = query.trim();
    if query.is_empty() {
        return Err(Error::Invalid("type something to search for".into()));
    }
    if query.chars().count() > MAX_QUERY_CHARS {
        return Err(Error::Invalid(format!(
            "search for at most {MAX_QUERY_CHARS} characters"
        )));
    }
    let real_root = resolve(root, "")?;
    let needle = if case_sensitive {
        query.to_string()
    } else {
        query.to_lowercase()
    };
    let walker = ignore::WalkBuilder::new(&real_root)
        .hidden(false)
        .require_git(false)
        .follow_links(false)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    let mut matches = Vec::new();
    let mut read = 0;
    for entry in walker.flatten() {
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if !entry.metadata().is_ok_and(|m| m.len() <= MAX_FILE_BYTES) {
            continue;
        }
        if read >= MAX_SEARCHED_FILES {
            return Ok(SearchResults {
                matches,
                truncated: true,
            });
        }
        read += 1;
        let Ok(bytes) = fs::read(entry.path()) else {
            continue;
        };
        if bytes.iter().take(BINARY_PROBE).any(|b| *b == 0) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let Some(path) = relative(&real_root, entry.path()) else {
            continue;
        };
        for (number, line) in text.lines().enumerate() {
            let at = if case_sensitive {
                line.find(&needle)
            } else {
                line.to_lowercase().find(&needle)
            };
            let Some(at) = at else { continue };
            if matches.len() >= MAX_MATCHES {
                return Ok(SearchResults {
                    matches,
                    truncated: true,
                });
            }
            // Counted on the line as it was searched: the same for all but a few letters
            // whose lower case is longer.
            let before = if case_sensitive {
                line[..at].chars().count()
            } else {
                line.to_lowercase()[..at].chars().count()
            };
            let shown = line.trim();
            matches.push(SearchMatch {
                path: path.clone(),
                line: number as u32 + 1,
                column: before as u32 + 1,
                text: shown.chars().take(MAX_LINE_CHARS).collect(),
            });
        }
    }
    Ok(SearchResults {
        matches,
        truncated: false,
    })
}

/// What git says of a file that differs from the last commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitMark {
    Modified,
    Added,
    Deleted,
    /// Not in git yet.
    Untracked,
    /// A merge left it for the person to settle.
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkedFile {
    /// Relative to the sol's folder, `/` between its parts.
    pub path: String,
    pub mark: GitMark,
}

/// The files of the sol's folder that differ from the last commit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodeStatus {
    /// The folder is in a git repository (and git is installed).
    pub git: bool,
    pub files: Vec<MarkedFile>,
    /// More files differ than are listed.
    pub truncated: bool,
}

/// The mark of one `git status --porcelain=v1` entry, from its two status letters.
pub fn mark_of(x: char, y: char) -> GitMark {
    match (x, y) {
        ('?', '?') => GitMark::Untracked,
        ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => GitMark::Conflict,
        ('D', _) | (_, 'D') => GitMark::Deleted,
        ('A', _) => GitMark::Added,
        _ => GitMark::Modified,
    }
}

/// Reads `git status --porcelain=v1 -z`: the entries inside `prefix` (the folder's path in its
/// repository, `/`-terminated or empty), with that prefix taken off.
pub fn parse_status(out: &str, prefix: &str) -> CodeStatus {
    let mut files = Vec::new();
    let mut truncated = false;
    let mut fields = out.split('\0').filter(|f| !f.is_empty());
    while let Some(entry) = fields.next() {
        let mut letters = entry.chars();
        let (Some(x), Some(y)) = (letters.next(), letters.next()) else {
            continue;
        };
        // A rename or a copy is followed by the path it came from.
        if x == 'R' || x == 'C' || y == 'R' || y == 'C' {
            fields.next();
        }
        let Some(path) = entry.get(3..).and_then(|p| p.strip_prefix(prefix)) else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        if files.len() >= MAX_STATUS_ENTRIES {
            truncated = true;
            break;
        }
        files.push(MarkedFile {
            path: path.trim_end_matches('/').to_string(),
            mark: mark_of(x, y),
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    CodeStatus {
        git: true,
        files,
        truncated,
    }
}

/// What git says changed in the sol's folder. `git` is false, with no files, when the folder
/// is in no repository or git cannot be run.
pub async fn status(root: &Path) -> Result<CodeStatus> {
    let none = CodeStatus {
        git: false,
        files: Vec::new(),
        truncated: false,
    };
    // Git is given the folder as the sol names it: it does not take every spelling of a
    // path that the file system does.
    if resolve(root, "").is_err() {
        return Ok(none);
    }
    let Ok(prefix) = git_raw(root, &["rev-parse", "--show-prefix"]).await else {
        return Ok(none);
    };
    let args = [
        "-c",
        "core.quotePath=false",
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--",
        ".",
    ];
    let Ok(out) = git_raw(root, &args).await else {
        return Ok(none);
    };
    Ok(parse_status(&out, prefix.trim()))
}

/// Refuses a name that is not one plain file or folder name.
fn check_name(name: &str) -> Result<()> {
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name.trim() != name
        || name.chars().count() > 255
        || name.eq_ignore_ascii_case(".git")
        || name
            .chars()
            .any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c));
    if bad {
        return Err(Error::Invalid(format!("{name:?} cannot be a file name")));
    }
    Ok(())
}

/// Where the entry `rel` is: its folder, as the file system names it and inside the sol's
/// folder, and its own name. The entry itself is not followed, so a link stays a link.
fn place(root: &Path, rel: &str) -> Result<(PathBuf, String)> {
    let rel = rel.trim_end_matches('/');
    let (parent, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    check_name(name)?;
    Ok((resolve(root, parent)?, name.to_string()))
}

/// Makes the empty file, or the folder, `rel`. Its folder must exist; nothing may be there
/// under that name yet.
pub fn create(root: &Path, rel: &str, dir: bool) -> Result<()> {
    let (parent, name) = place(root, rel)?;
    if !parent.is_dir() {
        return Err(Error::Invalid(format!("{rel} is not in a folder")));
    }
    let target = parent.join(&name);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(Error::Conflict(format!("{rel} is there already")));
    }
    if dir {
        fs::create_dir(&target)?;
    } else {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
    }
    Ok(())
}

/// The entry `rel`, which must exist, as [`place`] finds it.
fn existing(root: &Path, rel: &str) -> Result<PathBuf> {
    let (parent, name) = place(root, rel)?;
    let target = parent.join(name);
    if fs::symlink_metadata(&target).is_err() {
        return Err(Error::NotFound(format!("no {rel} here")));
    }
    Ok(target)
}

/// Renames or moves the entry `from` to `to`. Nothing may be at `to` yet, and a folder cannot
/// be moved into itself.
pub fn rename(root: &Path, from: &str, to: &str) -> Result<()> {
    let source = existing(root, from)?;
    let (parent, name) = place(root, to)?;
    let target = parent.join(&name);
    if target.starts_with(&source) && target != source {
        return Err(Error::Invalid(format!(
            "{from} cannot be moved into itself"
        )));
    }
    // Another spelling of the same name (README.md to Readme.md) is a rename, not a clash.
    let same = target
        .to_string_lossy()
        .eq_ignore_ascii_case(&source.to_string_lossy());
    if !same && fs::symlink_metadata(&target).is_ok() {
        return Err(Error::Conflict(format!("{to} is there already")));
    }
    fs::rename(&source, &target)?;
    Ok(())
}

/// What a delete would remove, for the question asked first: the entry's kind and, for a
/// folder, how many files are in it (counted to 1000).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doomed {
    pub dir: bool,
    pub files: usize,
}

/// What deleting `rel` would remove. Refuses what `delete` refuses.
pub fn doomed(root: &Path, rel: &str) -> Result<Doomed> {
    let target = existing(root, rel)?;
    let meta = fs::symlink_metadata(&target)?;
    if !meta.is_dir() {
        return Ok(Doomed {
            dir: false,
            files: 1,
        });
    }
    let files = ignore::WalkBuilder::new(&target)
        .standard_filters(false)
        .follow_links(false)
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| !t.is_dir()))
        .take(1000)
        .count();
    Ok(Doomed { dir: true, files })
}

/// Deletes the file, or the folder with all that is in it. It is gone for good, so the app
/// asks first in a native dialog. A link is removed, not what it leads to.
pub fn delete(root: &Path, rel: &str) -> Result<()> {
    let target = existing(root, rel)?;
    let meta = fs::symlink_metadata(&target)?;
    if meta.is_dir() {
        fs::remove_dir_all(&target)?;
    } else if fs::remove_file(&target).is_err() {
        // A link to a folder is removed as a folder on Windows; the link goes, not the folder.
        fs::remove_dir(&target)?;
    }
    Ok(())
}
