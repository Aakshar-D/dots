//! Unpacks a downloaded commit archive into plain files: only the folder a link names, only
//! regular files and folders, every limit counted over the whole archive as it is read.
//!
//! This is where another person's archive touches the disk. The target of every write is built
//! from path parts checked here; `Entry::unpack`, `Entry::unpack_in` and `Archive::unpack` are
//! never used, so no link and no special file is ever created.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use tar::EntryType;

use crate::error::{Error, Result};
use crate::fetch::github::megabytes;
use crate::fetch::Finding;

/// What an archive may hold (design §6). A limit passed stops the unpack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of the downloaded archive (checked by the download).
    pub packed: u64,
    /// Bytes of the decompressed stream.
    pub unpacked: u64,
    /// Entries of the archive.
    pub entries: usize,
    /// Bytes of one file.
    pub file: u64,
    /// Characters of one path, below the archive's root.
    pub path_chars: usize,
    /// Folders deep, below the archive's root.
    pub depth: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            packed: 50 * 1024 * 1024,
            unpacked: 200 * 1024 * 1024,
            entries: 10_000,
            file: 20 * 1024 * 1024,
            path_chars: 240,
            depth: 16,
        }
    }
}

/// What was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unpacked {
    /// Files written.
    pub files: usize,
    /// Bytes written.
    pub bytes: u64,
    /// Entries inside the linked folder that were not written, and why.
    pub blocks: Vec<Finding>,
}

const NOT_THE_COMMIT: &str = "The archive from GitHub is not the commit that was asked for.";

/// Why a name (one path part) is not allowed, or `None`. Windows would read these as another
/// name, or refuse them.
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.ends_with('.') || name.ends_with(' ') {
        return Some("ends in a dot or a space");
    }
    if name
        .chars()
        .any(|c| matches!(c, ':' | '\\' | '<' | '>' | '"' | '|' | '?' | '*') || (c as u32) < 0x20)
    {
        return Some("holds a character Windows does not allow in a name");
    }
    let stem = name.split('.').next().unwrap_or("").trim_end();
    let upper = stem.to_ascii_uppercase();
    // `COM¹`, `LPT²`, `COM³`: Windows reads the superscript digits as device numbers too.
    let reserved = matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|p| {
        upper.strip_prefix(p).is_some_and(|d| {
            matches!(d.as_bytes(), [b'1'..=b'9']) || matches!(d, "\u{b9}" | "\u{b2}" | "\u{b3}")
        })
    });
    if reserved {
        return Some("is a name Windows keeps for a device");
    }
    None
}

/// Deletes every entry of `fetched` whose name starts with `.incoming-` (folders and files),
/// and nothing else. A missing `fetched` is not an error.
pub fn sweep_incoming(fetched: &Path) {
    let Ok(read) = std::fs::read_dir(fetched) else {
        return;
    };
    for entry in read.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(".incoming-")
        {
            continue;
        }
        let path = entry.path();
        let is_dir = std::fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_dir())
            .unwrap_or(false);
        let _ = if is_dir {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
    }
}

/// Counts what it reads and fails past `limit`, setting `tripped` so the caller can tell this
/// failure from a damaged archive.
struct Counting<R> {
    inner: R,
    read: u64,
    limit: u64,
    tripped: Rc<Cell<bool>>,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n as u64;
        if self.read > self.limit {
            self.tripped.set(true);
            return Err(io::Error::other("the unpacked limit is passed"));
        }
        Ok(n)
    }
}

/// Unpacks the archive file `archive`, which must be the commit `commit`, into `to` (a folder
/// the caller made, empty): what is under `folder` of the repository (`""` is all of it) lands
/// directly in `to`. If this fails, what was written is removed and `to` is left empty.
/// Blocking.
pub fn unpack(
    archive: &Path,
    commit: &str,
    folder: &str,
    to: &Path,
    limits: &Limits,
) -> Result<Unpacked> {
    let result = run(archive, commit, folder, to, limits);
    if result.is_err() {
        clear(to);
    }
    result
}

/// Removes what is inside `to`, not `to`.
fn clear(to: &Path) {
    let Ok(read) = std::fs::read_dir(to) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let is_dir = std::fs::symlink_metadata(&path)
            .map(|m| m.file_type().is_dir())
            .unwrap_or(false);
        let _ = if is_dir {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
    }
}

fn limit_error(text: String) -> Error {
    Error::Other(text)
}

fn run(archive: &Path, commit: &str, folder: &str, to: &Path, limits: &Limits) -> Result<Unpacked> {
    let tripped = Rc::new(Cell::new(false));
    let unpacked_error = || {
        limit_error(format!(
            "This repository is larger than {} unpacked.",
            megabytes(limits.unpacked)
        ))
    };
    let counting = Counting {
        inner: flate2::read::GzDecoder::new(File::open(archive)?),
        read: 0,
        limit: limits.unpacked,
        tripped: tripped.clone(),
    };
    let result = walk(counting, commit, folder, to, limits);
    match result {
        Err(_) if tripped.get() => Err(unpacked_error()),
        other => other,
    }
}

fn split(path: &str) -> Vec<&str> {
    path.split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect()
}

fn walk<R: Read>(
    stream: R,
    commit: &str,
    folder: &str,
    to: &Path,
    limits: &Limits,
) -> Result<Unpacked> {
    let damaged = |e: io::Error| Error::Other(format!("The archive could not be read: {e}."));
    let mut archive = tar::Archive::new(stream);
    let folder_parts = split(folder);
    let mut seen_commit = false;
    let mut found = false;
    let mut count = 0usize;
    let mut out = Unpacked {
        files: 0,
        bytes: 0,
        blocks: Vec::new(),
    };
    // Lower-cased relative path -> the path as first written; paths that are blocked.
    let mut names: HashMap<String, String> = HashMap::new();
    let mut blocked: HashSet<String> = HashSet::new();

    for entry in archive.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let kind = entry.header().entry_type();
        if kind == EntryType::XGlobalHeader {
            if let Some(extensions) = entry.pax_extensions().map_err(damaged)? {
                for extension in extensions.flatten() {
                    if extension.key() == Ok("comment") {
                        if extension.value() != Ok(commit) {
                            return Err(Error::Other(NOT_THE_COMMIT.to_string()));
                        }
                        seen_commit = true;
                    }
                }
            }
            continue;
        }
        if !seen_commit {
            return Err(Error::Other(NOT_THE_COMMIT.to_string()));
        }
        count += 1;
        if count > limits.entries {
            return Err(limit_error(format!(
                "This repository has more than {} files and folders.",
                thousands(limits.entries)
            )));
        }

        // The path, as the archive gives it.
        let raw = entry.path_bytes().to_vec();
        let raw = String::from_utf8(raw)
            .map_err(|_| Error::Invalid("The archive holds a path that is not text.".into()))?;
        if raw.starts_with('/') || raw.starts_with('\\') {
            return Err(Error::Invalid(format!(
                "The archive holds a path that leaves its folder: {}",
                excerpt_of(&raw)
            )));
        }
        if raw.split(['/', '\\']).any(|p| p == "..") {
            return Err(Error::Invalid(format!(
                "The archive holds a path that leaves its folder: {}",
                excerpt_of(&raw)
            )));
        }
        let parts = split(&raw);
        let Some((_, rel_parts)) = parts.split_first() else {
            continue;
        };
        if rel_parts.is_empty() {
            continue;
        }

        // Limits on the whole archive, measured below its root.
        let rel_path = rel_parts.join("/");
        if rel_path.chars().count() > limits.path_chars {
            return Err(limit_error(format!(
                "This repository holds a path longer than {} characters.",
                limits.path_chars
            )));
        }
        let is_dir = kind == EntryType::Directory;
        let depth = if is_dir {
            rel_parts.len()
        } else {
            rel_parts.len() - 1
        };
        if depth > limits.depth {
            return Err(limit_error(format!(
                "This repository holds folders more than {} deep.",
                limits.depth
            )));
        }
        let is_file = matches!(kind, EntryType::Regular | EntryType::Continuous);
        if is_file && entry.size() > limits.file {
            return Err(file_too_big(limits));
        }

        // Inside the linked folder?
        let k = folder_parts.len();
        if rel_parts.len() < k || rel_parts[..k] != folder_parts[..] {
            continue;
        }
        let below = &rel_parts[k..];
        if below.is_empty() {
            // The folder itself.
            if is_dir {
                found = true;
            } else if !is_file {
                out.blocks.push(block(kind_rule(kind), "."));
            }
            continue;
        }
        found = true;

        // Skip what is under a name already blocked; check every part, folders included.
        let mut prefix = String::new();
        let mut skip = false;
        let mut fresh: Vec<(String, String)> = Vec::new();
        for (i, part) in below.iter().enumerate() {
            if i > 0 {
                prefix.push('/');
            }
            prefix.push_str(part);
            if blocked.contains(&prefix) {
                skip = true;
                break;
            }
            if name_problem(part).is_some() {
                blocked.insert(prefix.clone());
                out.blocks.push(block("name", &prefix));
                skip = true;
                break;
            }
            let lower = prefix.to_lowercase();
            match names.get(&lower) {
                Some(first) if *first != prefix => {
                    blocked.insert(prefix.clone());
                    out.blocks.push(block("twin", &prefix));
                    skip = true;
                    break;
                }
                Some(_) => {}
                None => fresh.push((lower, prefix.clone())),
            }
        }
        if skip {
            continue;
        }
        names.extend(fresh);

        match kind {
            EntryType::Directory => {
                std::fs::create_dir_all(target(to, below))?;
            }
            EntryType::Regular | EntryType::Continuous => {
                let path = target(to, below);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut file = File::create_new(&path).map_err(|e| {
                    if e.kind() == io::ErrorKind::AlreadyExists {
                        Error::Other(format!(
                            "The archive holds the path {} twice.",
                            excerpt_of(&rel_path)
                        ))
                    } else {
                        Error::Io(e)
                    }
                })?;
                let written = copy_capped(&mut entry, &mut file, limits)?;
                out.files += 1;
                out.bytes += written;
            }
            other => {
                let rule = kind_rule(other);
                let path = below.join("/");
                blocked.insert(path.clone());
                out.blocks.push(block(rule, &path));
            }
        }
    }
    if !seen_commit {
        return Err(Error::Other(NOT_THE_COMMIT.to_string()));
    }
    if !found {
        let short: String = commit.chars().take(7).collect();
        return Err(Error::NotFound(format!(
            "This folder is not in the repository at {short}."
        )));
    }
    Ok(out)
}

fn kind_rule(kind: EntryType) -> &'static str {
    match kind {
        EntryType::Symlink | EntryType::Link => "link",
        _ => "special",
    }
}

fn block(rule: &str, path: &str) -> Finding {
    Finding {
        rule: rule.to_string(),
        group: "block".to_string(),
        path: path.to_string(),
        line: None,
        excerpt: String::new(),
    }
}

fn target(to: &Path, parts: &[&str]) -> PathBuf {
    let mut path = to.to_path_buf();
    for part in parts {
        path.push(part);
    }
    path
}

fn file_too_big(limits: &Limits) -> Error {
    limit_error(format!(
        "This repository holds a file larger than {}.",
        megabytes(limits.file)
    ))
}

/// Copies `from` to `to`, counting what is read, and fails when it passes the per-file limit
/// (the header's size is not trusted).
fn copy_capped(from: &mut impl Read, to: &mut File, limits: &Limits) -> Result<u64> {
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(total);
        }
        total += n as u64;
        if total > limits.file {
            return Err(file_too_big(limits));
        }
        to.write_all(&buf[..n])?;
    }
}

fn excerpt_of(path: &str) -> String {
    crate::fetch::excerpt(path)
}

/// `10000` as `10,000`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
