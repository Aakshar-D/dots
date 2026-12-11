//! What the check gathers from hooks and servers, bounded where it is gathered: rows per source
//! file, the command text kept for searching (64 KiB each, 1 MiB in all, from every source
//! alike), and the host list (the 50 smallest names and a count of the rest).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use aho_corasick::AhoCorasick;

use super::table::file_name;
use super::{finding, more, PER_ROW_RULE};
use crate::fetch::found::COMMAND_CLIP;
use crate::fetch::Finding;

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
#[derive(Default)]
pub(super) struct Gather {
    /// The findings made so far.
    pub(super) out: Vec<Finding>,
    counts: BTreeMap<(String, String, String), usize>,
    pub(super) entries: Vec<Entry>,
    used: usize,
    refused: bool,
}

impl Gather {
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
    pub(super) fn finish(mut self) -> (Vec<Finding>, Vec<Entry>) {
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
