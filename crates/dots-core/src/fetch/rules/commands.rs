//! What the check gathers from hooks and servers, bounded where it is gathered: rows per source
//! file, the command text kept for searching (64 KiB each, 1 MiB in all, from every source
//! alike), and the host list (the 50 smallest names and a count of the rest).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use aho_corasick::AhoCorasick;

use super::table::file_name;
use super::{finding, more, order, PER_ROW_RULE, PLACEHOLDER, WARNINGS_MAX};
use crate::fetch::found::COMMAND_CLIP;
use crate::fetch::{escape, Finding};

/// The most rows of one group held while a check runs: the report keeps no more of one group.
pub(super) const GROUP_HELD: usize = WARNINGS_MAX;

/// A finding, ordered as the report orders its warnings.
#[derive(Clone, PartialEq, Eq)]
struct Ordered(Finding);

impl Ord for Ordered {
    fn cmp(&self, other: &Self) -> Ordering {
        order(&self.0, &other.0)
    }
}

impl PartialOrd for Ordered {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The warning rows of a check, bounded as they are made. A row is cleaned as the report shows
/// it (the folder's own path as `${CLAUDE_PLUGIN_ROOT}`, control and hidden characters escaped)
/// when it comes in. Of each group only the first `GROUP_HELD` rows in the report's order are
/// held, as `HostList` keeps the smallest hosts; a row let go is counted for the group's `more`
/// row, since the report could not have kept it. A row already held is not held again (the
/// report drops repeats), except a `more` row, which the report keeps each time. While no row
/// has been let go, the rows are exactly those an unbounded list would give.
pub(super) struct Rows {
    root: String,
    /// Per group: the rows held, each with how many times it came, and their number.
    groups: BTreeMap<String, (BTreeMap<Ordered, usize>, usize)>,
    /// Per group: the rows let go.
    dropped: BTreeMap<String, usize>,
    held: usize,
    most_held: usize,
}

impl Rows {
    /// Rows of a check of the folder `root`.
    pub(super) fn new(root: &Path) -> Rows {
        Rows {
            root: root.to_string_lossy().into_owned(),
            groups: BTreeMap::new(),
            dropped: BTreeMap::new(),
            held: 0,
            most_held: 0,
        }
    }

    /// `text` as the report shows it: the folder's path as the placeholder, then escaped and
    /// cut to `cap` characters when there is a cap.
    pub(super) fn clean(&self, text: &str, cap: Option<usize>) -> String {
        let text = if self.root.is_empty() {
            text.to_string()
        } else {
            text.replace(&self.root, PLACEHOLDER)
        };
        escape(&text, cap)
    }

    pub(super) fn push(&mut self, mut f: Finding) {
        f.path = self.clean(&f.path, None);
        f.excerpt = self.clean(&f.excerpt, Some(200));
        let is_more = f.rule == "more";
        let group = f.group.clone();
        let (rows, size) = self.groups.entry(group.clone()).or_default();
        let times = rows.entry(Ordered(f)).or_insert(0);
        if *times > 0 && !is_more {
            return;
        }
        *times += 1;
        *size += 1;
        self.held += 1;
        if *size > GROUP_HELD {
            // The last row of the group in the report's order goes.
            if let Some(mut last) = rows.last_entry() {
                *last.get_mut() -= 1;
                if *last.get() == 0 {
                    last.remove();
                }
            }
            *size -= 1;
            self.held -= 1;
            *self.dropped.entry(group).or_default() += 1;
        }
        self.most_held = self.most_held.max(self.held);
    }

    /// The rows held (in no set order), the rows let go per group, and the most rows held at
    /// once.
    pub(super) fn finish(self) -> (Vec<Finding>, BTreeMap<String, usize>, usize) {
        let mut out = Vec::with_capacity(self.held);
        for (rows, _) in self.groups.into_values() {
            for (row, times) in rows {
                for _ in 0..times {
                    out.push(row.0.clone());
                }
            }
        }
        (out, self.dropped, self.most_held)
    }
}

/// All the command text kept for the search for scripts and for the host scan.
const COMMANDS_TOTAL: usize = 1024 * 1024;
pub(super) const PARTLY_COMMANDS: &str =
    "only the first 1 MB of hook and server commands was checked for the scripts they run";
/// The most hosts kept.
pub(super) const HOSTS_MAX: usize = 50;

/// `text` cut to at most `max` bytes at a character boundary.
pub(super) fn clip(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A command (or an address) kept for the search: where it is written, its text cut to 64 KiB,
/// and whether it is something that runs (so it can name a script).
pub(super) struct Entry {
    pub(super) path: String,
    pub(super) text: String,
    pub(super) runs: bool,
}

/// The rows and the command text of hooks and servers, with every bound applied on the way in.
pub(super) struct Gather {
    /// The findings made so far.
    pub(super) out: Rows,
    counts: BTreeMap<(String, String, String), usize>,
    pub(super) entries: Vec<Entry>,
    used: usize,
    refused: bool,
}

impl Gather {
    /// Nothing gathered yet, for a check of the folder `root`.
    pub(super) fn new(root: &Path) -> Gather {
        Gather {
            out: Rows::new(root),
            counts: BTreeMap::new(),
            entries: Vec::new(),
            used: 0,
            refused: false,
        }
    }

    /// A row of `rule` for the source file `path`: only the first 20 per (group, rule, file)
    /// are made, the others are counted for the `more` row.
    pub(super) fn row(
        &mut self,
        group: &str,
        rule: &str,
        path: &str,
        line: Option<u32>,
        excerpt: &str,
    ) {
        let n = self
            .counts
            .entry((group.into(), rule.into(), path.into()))
            .or_default();
        *n += 1;
        if *n <= PER_ROW_RULE {
            self.out.push(finding(group, rule, path, line, excerpt));
        }
    }

    /// `n` rows that were left out before they were made.
    pub(super) fn skipped(&mut self, group: &str, rule: &str, path: &str, n: usize) {
        *self
            .counts
            .entry((group.into(), rule.into(), path.into()))
            .or_default() += n;
    }

    /// Keeps `text` (cut to 64 KiB) for the search while less than 1 MiB is kept in all. The
    /// first one that does not fit sets the flag and nothing is added after it.
    pub(super) fn keep(&mut self, path: &str, text: &str, runs: bool) {
        if self.refused {
            return;
        }
        let text = clip(text, COMMAND_CLIP);
        if self.used + text.len() > COMMANDS_TOTAL {
            self.refused = true;
            return;
        }
        self.used += text.len();
        self.entries.push(Entry {
            path: path.to_string(),
            text: text.to_string(),
            runs,
        });
    }

    /// The findings, with a `more` row for every source that had more than 20 rows of a rule and
    /// the one note when command text was refused; and the kept entries.
    pub(super) fn finish(mut self) -> (Rows, Vec<Entry>) {
        for ((group, _, path), n) in &self.counts {
            if *n > PER_ROW_RULE {
                self.out.push(more(group, "more", path, n - PER_ROW_RULE));
            }
        }
        if self.refused {
            self.out
                .push(finding("hooks", "partly_read", "", None, PARTLY_COMMANDS));
        }
        (self.out, self.entries)
    }
}

/// A host with the first (path, line) it was seen at.
pub(super) type HostAt = (String, (String, Option<u32>));

/// The hosts seen: the `HOSTS_MAX` smallest names, each with the first (path, line) it was seen
/// at, and how many were left out (a name that comes back after it was cut counts again).
#[derive(Default)]
pub(super) struct HostList {
    map: BTreeMap<String, (String, Option<u32>)>,
    pub(super) left_out: usize,
}

impl HostList {
    pub(super) fn note(&mut self, host: String, path: &str, line: Option<u32>) {
        let at = (path.to_string(), line);
        if let Some(old) = self.map.get_mut(&host) {
            if at < *old {
                *old = at;
            }
            return;
        }
        if self.map.len() < HOSTS_MAX {
            self.map.insert(host, at);
            return;
        }
        self.left_out += 1;
        let largest = self.map.keys().next_back().cloned();
        if let Some(largest) = largest {
            if host < largest {
                self.map.remove(&largest);
                self.map.insert(host, at);
            }
        }
    }

    pub(super) fn into_sorted(self) -> (Vec<HostAt>, usize) {
        (self.map.into_iter().collect(), self.left_out)
    }
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

/// The files (by relative path or file name, in any case) that a command names, each with the
/// index of the first entry that names it. One search over each command, whatever the number of
/// files. The search is overlapping, so a name inside a longer path ("s1.sh" in "scripts/s1.sh")
/// is still found; patterns are lower-cased first so that files whose names differ only in case
/// are one pattern, and the bound on the text keeps the cost down.
pub(super) fn named_files(
    files: &[(String, PathBuf)],
    entries: &[Entry],
) -> HashMap<String, usize> {
    let mut named = HashMap::new();
    let patterns: Vec<String> = files
        .iter()
        .flat_map(|(rel, _)| {
            [
                rel.to_ascii_lowercase(),
                file_name(rel).to_ascii_lowercase(),
            ]
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let Ok(search) = AhoCorasick::builder()
        .ascii_case_insensitive(true)
        .build(&patterns)
    else {
        return named;
    };
    for (index, entry) in entries.iter().enumerate().filter(|(_, e)| e.runs) {
        let bytes = entry.text.as_bytes();
        for found in search.find_overlapping_iter(&entry.text) {
            let before = found.start() > 0 && is_name_byte(bytes[found.start() - 1]);
            let after = found.end() < bytes.len() && is_name_byte(bytes[found.end()]);
            if !before && !after {
                named
                    .entry(patterns[found.pattern().as_usize()].clone())
                    .or_insert(index);
            }
        }
    }
    named
}
