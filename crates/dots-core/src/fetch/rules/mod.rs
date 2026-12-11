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

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use self::servers::Command;
use self::table::{ends_with_any, file_name, hosts_in, Hits, PER_RULE_AND_FILE, RULES};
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
const WARNINGS_MAX: usize = 500;
const HOSTS_MAX: usize = 50;
const PLACEHOLDER: &str = "${CLAUDE_PLUGIN_ROOT}";

const NOTHING: &str = "Nothing to add was found in this folder. Sage looks for \
.claude-plugin/plugin.json, .claude-plugin/marketplace.json, .mcp.json and server.json.";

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
    for (path, text) in &host_texts {
        hosts_in(text, |h| note_host(h, path, None));
    }

    for (rel, full) in walk(root) {
        let bytes = read_head(&full);
        let magic = program_magic(&bytes);
        if let Some(label) = magic {
            out.push(finding("programs", "magic", &rel, None, label));
        } else if ends_with_any(&rel, &PROGRAM_EXTS) {
            out.push(finding(
                "programs",
                "extension",
                &rel,
                None,
                "its name is that of a program",
            ));
        }
        let is_text = magic.is_none() && !bytes[..bytes.len().min(8192)].contains(&0);
        let decoded = String::from_utf8_lossy(if is_text { &bytes[..] } else { &[][..] });
        let text = decoded.strip_prefix('\u{feff}').unwrap_or(&decoded);
        for rule in RULES.iter() {
            if (rule.text && !is_text) || !(rule.applies)(&rel) {
                continue;
            }
            let mut hits = Hits::new(rule.cap);
            (rule.find)(&rel, text, &mut hits);
            if rule.group == "hosts" {
                for (line, host) in hits.keep {
                    note_host(host, &rel, line);
                }
                continue;
            }
            for (line, excerpt) in &hits.keep {
                out.push(finding(rule.group, rule.rule, &rel, *line, excerpt));
            }
            if hits.total > hits.keep.len() {
                out.push(more(rule.group, "more", &rel, hits.total - hits.keep.len()));
            }
        }
    }

    // A script a hook or a server command names is shown first.
    for f in out.iter_mut().filter(|f| f.rule == "script") {
        let name = file_name(&f.path).to_string();
        if let Some((_, command)) = commands
            .iter()
            .find(|(_, c)| c.contains(f.path.as_str()) || c.contains(name.as_str()))
        {
            f.rule = "script_run".to_string();
            f.excerpt = command.chars().take(200).collect();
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

/// Sorted by (group, scripts that run first, notes of a cut last, path, line, rule), without
/// repeats, cut to 500. Sorting comes before every cut, so the same folder gives the same list.
fn order_and_cap(mut list: Vec<Finding>) -> Vec<Finding> {
    let key = |f: &Finding| {
        let group = GROUPS
            .iter()
            .position(|g| *g == f.group)
            .unwrap_or(usize::MAX);
        let first = u8::from(!(f.group == "scripts" && f.rule == "script_run"));
        let note = u8::from(f.rule == "more" || f.rule == "more_hosts");
        (group, first, note)
    };
    list.sort_by(|a, b| {
        key(a)
            .cmp(&key(b))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.rule.cmp(&b.rule))
            .then_with(|| a.excerpt.cmp(&b.excerpt))
    });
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
    kept.sort_by(|a, b| {
        key(a)
            .cmp(&key(b))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.rule.cmp(&b.rule))
            .then_with(|| a.excerpt.cmp(&b.excerpt))
    });

    if kept.len() > WARNINGS_MAX {
        let n = kept.len() - (WARNINGS_MAX - 1);
        let group = kept[WARNINGS_MAX - 1].group.clone();
        kept.truncate(WARNINGS_MAX - 1);
        kept.push(more(&group, "more", "", n));
    }
    kept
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
