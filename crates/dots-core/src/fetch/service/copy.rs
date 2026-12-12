//! The clean copy of a fetched folder: its name, how it is made from the holding folder, and
//! the check that a server's paths stay inside it.
//!
//! The copy is made with plain reads and writes. Nothing is renamed out of the holding folder
//! and no link is followed: every entry is looked at with `symlink_metadata`, and anything that
//! is not a plain file or folder refuses the whole copy (the unpack already left such things
//! out; this is the second look).

use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::library::McpServerConfig;
use crate::{Error, Result};

/// Left out of a copy at any depth, whatever the case.
const LEFT_BEHIND: [&str; 5] = [
    ".git",
    ".gitignore",
    ".gitattributes",
    ".gitmodules",
    ".github",
];
/// The longest a copy's name is.
const NAME_MAX: usize = 100;
/// Folders deeper than this refuse the copy (the unpack allows 16).
const DEPTH_MAX: usize = 64;

/// The name of the clean copy of `folder` (`""` for the root) of `owner/repo` at `commit`:
/// `<owner>-<repo>-<first 12 of commit>`, and `-<8 hex of sha256(folder)>` for a folder. Owner
/// and repository are reduced to `A-Za-z0-9._-` (anything else becomes `-`), the name is cut to
/// 100 characters from the repository's end, and it never starts with `.`.
///
/// The name always ends in hex digits of the commit or the folder's hash, so it is never `.` or
/// `..`, never ends in a dot or a space, and can never be a name Windows keeps for a device
/// (`CON`, `NUL`, `COM1`, ...).
pub fn copy_name(owner: &str, repo: &str, commit: &str, folder: &str) -> String {
    let clean = |text: &str| -> String {
        text.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    };
    let mut suffix = format!("-{}", commit.chars().take(12).collect::<String>());
    if !folder.is_empty() {
        let hash: String = Sha256::digest(folder.as_bytes())
            .iter()
            .take(4)
            .map(|b| format!("{b:02x}"))
            .collect();
        suffix.push('-');
        suffix.push_str(&hash);
    }
    // GitHub names, and NTFS, do not tell `Acme/Tools` from `acme/tools`: one repository, one
    // copy, one spelling of its path.
    let mut head = format!("{}-{}", clean(owner), clean(repo)).to_ascii_lowercase();
    head.truncate(NAME_MAX.saturating_sub(suffix.len()));
    if head.starts_with('.') {
        head.replace_range(..1, "-");
    }
    format!("{head}{suffix}")
}

fn left_behind(name: &str) -> bool {
    LEFT_BEHIND.iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// A link, a junction or any other reparse point.
fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    let reparse = std::os::windows::fs::MetadataExt::file_attributes(meta) & 0x400 != 0;
    #[cfg(not(windows))]
    let reparse = false;
    meta.file_type().is_symlink() || reparse
}

fn failed(_: io::Error) -> Error {
    Error::Other("Sage could not copy the repository's files.".into())
}

fn refused(path: &str, why: &str) -> Error {
    Error::Invalid(format!(
        "Sage cannot copy this repository: {} {why}.",
        crate::fetch::escape(path, Some(200))
    ))
}

/// Makes the folder `to` (which must not exist) as a copy of `from` without what git leaves
/// behind. Blocking. On an error what was written is not removed: the caller removes `to`.
pub(super) fn make_copy(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir(to).map_err(failed)?;
    copy_dir(from, to, "", 0)
}

fn copy_dir(from: &Path, to: &Path, rel: &str, depth: usize) -> Result<()> {
    if depth > DEPTH_MAX {
        return Err(refused(rel, "is nested too deep"));
    }
    for entry in fs::read_dir(from).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if left_behind(&name) {
            continue;
        }
        let here = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let source = entry.path();
        let meta = fs::symlink_metadata(&source).map_err(failed)?;
        let target = to.join(&name);
        if is_link(&meta) {
            return Err(refused(&here, "is not a plain file or folder"));
        } else if meta.is_dir() {
            fs::create_dir(&target).map_err(failed)?;
            copy_dir(&source, &target, &here, depth + 1)?;
        } else if meta.is_file() {
            let mut input = File::open(&source).map_err(failed)?;
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .map_err(failed)?;
            io::copy(&mut input, &mut output).map_err(failed)?;
        } else {
            return Err(refused(&here, "is not a plain file or folder"));
        }
    }
    Ok(())
}

/// Whether `text` is an absolute path (a drive, a root or a UNC name).
fn is_absolute(text: &str) -> bool {
    text.starts_with(['/', '\\'])
        || Path::new(text).is_absolute()
        || text.as_bytes().get(1) == Some(&b':')
}

/// Whether every place the copy's path `copy` occurs in `text` ends there: the next character
/// is the end of the text, `/` or `\`. `<copy>-other/x` is another folder, not the copy's.
fn copy_path_ends_where_it_should(text: &str, copy: &str) -> bool {
    text.match_indices(copy).all(|(at, _)| {
        matches!(
            text[at + copy.len()..].chars().next(),
            None | Some('/' | '\\')
        )
    })
}

/// Whether the stdio server `config` points outside the copy `copy`:
/// - its command, an argument or its working folder has a `..` part (split on `/`, `\` and
///   `=`, so `--root=../x` counts), whatever else it holds;
/// - the copy's path occurs in one of them and is followed by something other than a separator
///   (`<copy>-deadbeef/x.js` is beside the copy);
/// - its working folder is an absolute path that is not the copy or inside it.
///
/// An http server has no path.
pub(super) fn points_outside(config: &McpServerConfig, copy: &str) -> bool {
    match config {
        McpServerConfig::Stdio {
            command, args, cwd, ..
        } => {
            let up = |text: &String| text.split(['/', '\\', '=']).any(|part| part == "..");
            let beside = |text: &String| !copy_path_ends_where_it_should(text, copy);
            let all = || {
                std::iter::once(command)
                    .chain(args.iter())
                    .chain(cwd.iter())
            };
            all().any(up)
                || all().any(beside)
                || cwd
                    .as_deref()
                    .is_some_and(|c| is_absolute(c) && !c.starts_with(copy))
        }
        McpServerConfig::Http { .. } => false,
    }
}
