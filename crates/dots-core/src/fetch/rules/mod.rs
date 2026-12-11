//! The rule check: reads the holding folder of a fetched commit and says what a person should
//! know before letting it in. `blocks` are what cannot be added; `warnings` are what to look
//! at first. The report carries a hash that ties a "yes" to exactly what was shown.
//!
//! Everything here reads someone else's files. Nothing is executed or followed (links are
//! never entered), a file is read only up to 2 MiB, and every pattern is a `regex` one, which
//! has no backtracking. A report holds only paths relative to the linked folder, and text with
//! control and hidden characters shown as escapes.

mod servers;
mod table;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use aho_corasick::AhoCorasick;
use serde_json::Value;
use sha2::{Digest, Sha256};

use self::servers::Command;
use self::table::{
    ends_with_any, file_name, hosts_in, Hits, PER_RULE_AND_FILE, RULES, SCRIPT_EXTS,
};
use crate::fetch::found::Findings;
use crate::fetch::unpack::Unpacked;
use crate::fetch::{escape, Finding, Report};

/// The groups of warnings, in the order they are shown.
pub const GROUPS: [&str; 9] = [
    "hooks",
    "server_commands",
    "programs",
    "scripts",
    "install_steps",
    "hidden_text",
    "secrets",
    "hosts",
    "rights",
];

/// The most of one file the text rules read.
const TEXT_MAX: u64 = 2 * 1024 * 1024;
/// A command is searched for file names up to this many bytes.
pub(super) const COMMAND_SCAN: usize = 64 * 1024;
/// All the command text searched for file names and addresses, from every source.
const COMMANDS_TOTAL: usize = 1024 * 1024;
const PARTLY_COMMANDS: &str =
    "only the first 1 MB of hook and server commands was checked for the scripts they run";
const WARNINGS_MAX: usize = 500;
/// A group keeps at least this many findings when the list is cut.
const GROUP_KEEPS: usize = 20;
const HOSTS_MAX: usize = 50;
const PLACEHOLDER: &str = "${CLAUDE_PLUGIN_ROOT}";

const NOTHING: &str = "Nothing to add was found in this folder. Sage looks for \
.claude-plugin/plugin.json, .claude-plugin/marketplace.json, .mcp.json and server.json.";

const PARTLY_READ: &str = "only the first 2 MB of this file was checked";

const PROGRAM_EXTS: [&str; 6] = [".exe", ".dll", ".so", ".dylib", ".node", ".jar"];

// ---- reading the folder ----

/// Regular files below `root`, as (relative path with `/`, full path), sorted by path. Links
/// are never followed or listed.
fn walk(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new(), 0usize)];
    while let Some((dir, rel, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let here = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if depth < 64 {
                    stack.push((entry.path(), here, depth + 1));
                }
            } else if kind.is_file() {
                out.push((here, entry.path()));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// The first 2 MiB of a file.
fn read_head(path: &Path) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Ok(file) = File::open(path) {
        let _ = file.take(TEXT_MAX).read_to_end(&mut buf);
    }
    buf
}

fn program_magic(bytes: &[u8]) -> Option<&'static str> {
    let starts = |m: &[u8]| bytes.starts_with(m);
    if starts(b"MZ") {
        Some("starts like a Windows program (MZ)")
    } else if starts(b"\x7fELF") {
        Some("starts like a Linux program (ELF)")
    } else if starts(&[0xFE, 0xED, 0xFA, 0xCE])
        || starts(&[0xFE, 0xED, 0xFA, 0xCF])
        || starts(&[0xCE, 0xFA, 0xED, 0xFE])
        || starts(&[0xCF, 0xFA, 0xED, 0xFE])
        || starts(&[0xCA, 0xFE, 0xBA, 0xBE])
    {
        Some("starts like a macOS program (Mach-O)")
    } else if starts(b"\0asm") {
        Some("starts like a WebAssembly module")
    } else {
        None
    }
}

fn finding(group: &str, rule: &str, path: &str, line: Option<u32>, excerpt: &str) -> Finding {
    Finding {
        rule: rule.to_string(),
        group: group.to_string(),
        path: path.to_string(),
        line,
        excerpt: excerpt.to_string(),
    }
}

fn more(group: &str, rule: &str, path: &str, n: usize) -> Finding {
    finding(group, rule, path, None, &format!("and {n} more"))
}

/// The text of a file: UTF-16 (with a byte order mark) decoded as such, anything else as
/// UTF-8 with invalid bytes replaced; a leading byte order mark is dropped.
fn text_of(bytes: &[u8]) -> Cow<'_, str> {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.chunks_exact(2).map(|c| unit([c[0], c[1]])).collect();
        Cow::Owned(String::from_utf16_lossy(&units))
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, u16::from_be_bytes);
    }
    match String::from_utf8_lossy(bytes) {
        Cow::Borrowed(b) => Cow::Borrowed(b.strip_prefix('\u{feff}').unwrap_or(b)),
        Cow::Owned(o) => match o.strip_prefix('\u{feff}') {
            Some(rest) => Cow::Owned(rest.to_string()),
            None => Cow::Owned(o),
        },
    }
}

fn has_utf16_mark(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF])
}

fn has_shebang(bytes: &[u8]) -> bool {
    bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(bytes)
        .starts_with(b"#!")
}

/// `text` cut to at most `max` bytes at a character boundary.
pub(super) fn clip(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

/// Keeps the first entries of `list` whose text adds up to 1 MiB (the last one cut to fit).
/// True when something was cut.
fn within_total(list: &mut Vec<(String, String)>) -> bool {
    let mut used = 0;
    for i in 0..list.len() {
        let room = COMMANDS_TOTAL - used;
        let len = list[i].1.len().min(COMMAND_SCAN);
        if len > room {
            let end = clip(&list[i].1, room).len();
            list[i].1.truncate(end);
            list.truncate(i + 1);
            return true;
        }
        used += len;
    }
    false
}

/// The files (by relative path or file name) that a command names, each with the index of the
/// first command that names it. One search over each command, whatever the number of files.
fn named_files(files: &[(String, PathBuf)], commands: &[Command]) -> HashMap<String, usize> {
    let mut named = HashMap::new();
    let patterns: Vec<&str> = files
        .iter()
        .flat_map(|(rel, _)| [rel.as_str(), file_name(rel)])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    // Overlapping, so a name inside a longer path ("s1.sh" in "scripts/s1.sh") is still found;
    // the 1 MiB bound on commands keeps its cost in check.
    let Ok(search) = AhoCorasick::builder()
        .ascii_case_insensitive(true)
        .build(&patterns)
    else {
        return named;
    };
    for (index, (_, text)) in commands.iter().enumerate() {
        let text = clip(text, COMMAND_SCAN);
        let bytes = text.as_bytes();
        for found in search.find_overlapping_iter(text) {
            let before = found.start() > 0 && is_name_byte(bytes[found.start() - 1]);
            let after = found.end() < bytes.len() && is_name_byte(bytes[found.end()]);
            if !before && !after {
                named
                    .entry(patterns[found.pattern().as_usize()].to_string())
                    .or_insert(index);
            }
        }
    }
    named
}

// ---- check ----

/// The report for the folder `root`, which holds the files of `commit`.
pub fn check(root: &Path, commit: &str, unpacked: &Unpacked, findings: &Findings) -> Report {
    let mut blocks = unpacked.blocks.clone();
    if findings.found.is_empty() {
        blocks.push(finding("block", "nothing", "", None, NOTHING));
    }

    let mut out: Vec<Finding> = Vec::new();
    let mut commands: Vec<Command> = Vec::new();
    // Text whose addresses count for the host list: (file it is written in, text).
    let mut host_texts: Vec<(String, String)> = Vec::new();

    servers::of_found(root, findings, &mut out, &mut commands, &mut host_texts);

    let mut host_map: BTreeMap<String, (String, Option<u32>)> = BTreeMap::new();
    let mut note_host = |host: String, path: &str, line: Option<u32>| {
        let new = (path.to_string(), line);
        host_map
            .entry(host)
            .and_modify(|old| {
                if new < *old {
                    *old = new.clone();
                }
            })
            .or_insert(new);
    };
    let files = walk(root);

    // Hook commands written in the frontmatter of Markdown files.
    for (rel, full) in files.iter().filter(|(r, _)| ends_with_any(r, &[".md"])) {
        let bytes = read_head(full);
        if bytes.starts_with(b"\xef\xbb\xbf---")
            || bytes.starts_with(b"---")
            || has_utf16_mark(&bytes)
        {
            let (kept, total) = servers::frontmatter_hooks(&text_of(&bytes), PER_RULE_AND_FILE);
            for (line, command) in kept {
                out.push(finding("hooks", "hook", rel, Some(line), &command));
                host_texts.push((rel.clone(), command.clone()));
                commands.push((rel.clone(), command));
            }
            if total > PER_RULE_AND_FILE {
                out.push(more("hooks", "more", rel, total - PER_RULE_AND_FILE));
            }
        }
    }
    // What is searched is bounded in total, in the order it was gathered.
    let cut_commands = within_total(&mut commands);
    let cut_hosts = within_total(&mut host_texts);
    if cut_commands || cut_hosts {
        out.push(finding("hooks", "partly_read", "", None, PARTLY_COMMANDS));
    }
    for (path, text) in &host_texts {
        hosts_in(text, |h| note_host(h, path, None));
    }
    let named = named_files(&files, &commands);

    for (rel, full) in &files {
        let bytes = read_head(full);
        let magic = program_magic(&bytes);
        if let Some(label) = magic {
            out.push(finding("programs", "magic", rel, None, label));
        } else if ends_with_any(rel, &PROGRAM_EXTS) {
            out.push(finding(
                "programs",
                "extension",
                rel,
                None,
                "its name is that of a program",
            ));
        }
        // A file is a script by its name, a `#!` line, or because a command names it.
        let named_by = [named.get(rel), named.get(file_name(rel))]
            .into_iter()
            .flatten()
            .min();
        let script = ends_with_any(rel, &SCRIPT_EXTS) || has_shebang(&bytes) || named_by.is_some();
        match named_by {
            Some(index) => out.push(finding(
                "scripts",
                "script_run",
                rel,
                None,
                &commands[*index].1.chars().take(200).collect::<String>(),
            )),
            None if script => out.push(finding("scripts", "script", rel, None, "")),
            None => {}
        }
        // A script is read as text even with a NUL or a program's first bytes in it.
        let is_text = script
            || has_utf16_mark(&bytes)
            || (magic.is_none() && !bytes[..bytes.len().min(8192)].contains(&0));
        if is_text && fs::symlink_metadata(full).is_ok_and(|m| m.len() > TEXT_MAX) {
            out.push(finding(
                "hidden_text",
                "partly_read",
                rel,
                None,
                PARTLY_READ,
            ));
        }
        let text = if is_text {
            text_of(&bytes)
        } else {
            Cow::Borrowed("")
        };
        for rule in RULES.iter() {
            if (rule.text && !is_text) || !(rule.applies)(rel, script) {
                continue;
            }
            let mut hits = Hits::new(rule.cap);
            (rule.find)(rel, &text, &mut hits);
            if rule.group == "hosts" {
                for (line, host) in hits.keep {
                    note_host(host, rel, line);
                }
                continue;
            }
            for (line, excerpt) in &hits.keep {
                out.push(finding(rule.group, rule.rule, rel, *line, excerpt));
            }
            if hits.total > hits.keep.len() {
                out.push(more(rule.group, "more", rel, hits.total - hits.keep.len()));
            }
        }
    }

    let total_hosts = host_map.len();
    for (host, (path, line)) in host_map.into_iter().take(HOSTS_MAX) {
        out.push(finding("hosts", "host", &path, line, &host));
    }
    if total_hosts > HOSTS_MAX {
        out.push(more("hosts", "more_hosts", "", total_hosts - HOSTS_MAX));
    }

    let root_text = root.to_string_lossy().into_owned();
    let clean = |text: &str, cap: Option<usize>| {
        let text = if root_text.is_empty() {
            text.to_string()
        } else {
            text.replace(&root_text, PLACEHOLDER)
        };
        escape(&text, cap)
    };
    for f in out.iter_mut().chain(blocks.iter_mut()) {
        f.path = clean(&f.path, None);
        f.excerpt = clean(&f.excerpt, Some(200));
    }
    let warnings = order_and_cap(out);

    let mut report = Report {
        commit: escape(commit, None),
        files: unpacked.files,
        bytes: unpacked.bytes,
        blocks,
        warnings,
        hash: String::new(),
    };
    report.hash = report_hash(&report);
    report
}

/// Where a finding goes: its group, scripts that run first, notes of a cut last.
fn sort_key(f: &Finding) -> (usize, u8, u8) {
    let group = GROUPS
        .iter()
        .position(|g| *g == f.group)
        .unwrap_or(usize::MAX);
    let first = u8::from(!(f.group == "scripts" && f.rule == "script_run"));
    let note = u8::from(f.rule == "more" || f.rule == "more_hosts");
    (group, first, note)
}

/// The order of the report: (sort key, path, line, rule, excerpt).
fn order(a: &Finding, b: &Finding) -> std::cmp::Ordering {
    sort_key(a)
        .cmp(&sort_key(b))
        .then_with(|| a.path.cmp(&b.path))
        .then_with(|| a.line.cmp(&b.line))
        .then_with(|| a.rule.cmp(&b.rule))
        .then_with(|| a.excerpt.cmp(&b.excerpt))
}

/// Sorted by (group, scripts that run first, notes of a cut last, path, line, rule), without
/// repeats, cut to 500. Sorting comes before every cut, so the same folder gives the same list.
fn order_and_cap(mut list: Vec<Finding>) -> Vec<Finding> {
    list.sort_by(order);
    list.dedup_by(|b, a| a == b && a.rule != "more");

    let mut kept: Vec<Finding> = Vec::new();
    let mut seen: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    let mut cut: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for f in list {
        // The host list is cut at 50 on its own.
        if f.rule == "more" || f.rule == "more_hosts" || f.group == "hosts" {
            kept.push(f);
            continue;
        }
        let id = (f.group.clone(), f.rule.clone(), f.path.clone());
        let count = seen.entry(id.clone()).or_default();
        *count += 1;
        if *count > PER_RULE_AND_FILE {
            *cut.entry(id).or_default() += 1;
        } else {
            kept.push(f);
        }
    }
    for ((group, _, path), n) in cut {
        kept.push(more(&group, "more", &path, n));
    }
    kept.sort_by(order);

    if kept.len() > WARNINGS_MAX {
        kept = cut_fairly(kept);
    }
    kept
}

/// Cuts a sorted list to 500. Every group keeps its first 20 findings (all when it has fewer),
/// the room left is filled in sorted order, and each group that lost findings gets its own
/// `more` row, so no group is gone without a note.
fn cut_fairly(sorted: Vec<Finding>) -> Vec<Finding> {
    let mut sizes: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &sorted {
        *sizes.entry(f.group.as_str()).or_default() += 1;
    }
    // A group that can lose findings adds one note row.
    let may_lose = sizes.values().filter(|n| **n > GROUP_KEEPS).count();
    let room = WARNINGS_MAX.saturating_sub(may_lose);
    let mut in_group: BTreeMap<&str, usize> = BTreeMap::new();
    let mut keep = vec![false; sorted.len()];
    let mut taken = 0;
    for (i, f) in sorted.iter().enumerate() {
        let n = in_group.entry(f.group.as_str()).or_default();
        *n += 1;
        if *n <= GROUP_KEEPS {
            keep[i] = true;
            taken += 1;
        }
    }
    for k in keep.iter_mut() {
        if taken >= room {
            break;
        }
        if !*k {
            *k = true;
            taken += 1;
        }
    }
    let mut lost: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for (f, k) in sorted.into_iter().zip(keep) {
        if k {
            out.push(f);
        } else {
            *lost.entry(f.group).or_default() += 1;
        }
    }
    for (group, n) in lost {
        out.push(more(&group, "more", "", n));
    }
    out.sort_by(order);
    out
}

// ---- the hash ----

fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                canonical(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// SHA-256 (lower hex) of the report as JSON with `hash` empty and object keys sorted.
pub fn report_hash(report: &Report) -> String {
    let mut plain = report.clone();
    plain.hash = String::new();
    let value = serde_json::to_value(&plain).expect("a report is JSON");
    let mut text = String::new();
    canonical(&value, &mut text);
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
