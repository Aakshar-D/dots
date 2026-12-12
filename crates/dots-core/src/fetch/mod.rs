pub mod found;
pub mod github;
pub mod link;
pub mod review;
pub mod rules;
pub mod service;
pub mod unpack;

use serde::{Deserialize, Serialize};

pub use found::{
    find, hook_commands, CannotAdd, Findings, Found, FoundKind, HookCommands, PLUGIN_MAX,
};
pub use github::{GitHub, Resolved};
pub use link::{parse_link, LinkAt, RepoLink};
pub use review::{
    parse_note, parse_note_for, review, review_prompt, Note, ReviewNote, ReviewPrompt, Verdict,
    REVIEW_MAX,
};
pub use rules::{check, report_hash, GROUPS};
pub use service::{
    copy_name, AddQuestion, Added, Answer, CommandLine, Fixed, GroupCount, NotAdded, Pick, Pinned,
    RepoOffer, Repos, Sends, UpdateItem, UpdateOffer, GITHUB_ONLY, MAX_OFFERS,
};

/// One thing the rule check found: a rule, the group it is shown under (`"block"` for a block),
/// the path relative to the linked folder (with `/`), the line when there is one, and an excerpt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub rule: String,
    pub group: String,
    pub path: String,
    pub line: Option<u32>,
    /// At most 200 characters, control characters shown as escapes.
    pub excerpt: String,
}

/// What a person reads before saying yes to a fetched folder, and what the yes is tied to.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Report {
    pub commit: String,
    pub files: usize,
    pub bytes: u64,
    /// Why something cannot be added.
    pub blocks: Vec<Finding>,
    /// What to look at first.
    pub warnings: Vec<Finding>,
    /// SHA-256 (lower hex) of this report with `hash` empty.
    pub hash: String,
}

/// Characters that change how text looks without showing: bidi controls, zero-width and joiner
/// characters, the Unicode tags block, line and paragraph separators. (Not `Cc` controls.)
pub(crate) fn is_hidden(c: char) -> bool {
    matches!(c as u32,
        0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
        | 0x200B..=0x200D | 0x2060 | 0xFEFF
        | 0xE0000..=0xE007F
        | 0x2028 | 0x2029)
}

/// `ch` as `escape` writes it.
fn escaped(ch: char) -> String {
    match ch {
        '\n' => "\\n".to_string(),
        '\r' => "\\r".to_string(),
        '\t' => "\\t".to_string(),
        c if c.is_control() || is_hidden(c) => format!("\\u{{{:x}}}", c as u32),
        c => c.to_string(),
    }
}

/// `text` with control characters and `is_hidden` ones as escapes (`\n`, `\u{1b}`, `\u{202e}`),
/// cut to `cap` characters of output when there is a cap.
pub(crate) fn escape(text: &str, cap: Option<usize>) -> String {
    let mut out = String::new();
    let mut count = 0;
    for ch in text.chars() {
        let piece = escaped(ch);
        let chars = piece.chars().count();
        if cap.is_some_and(|cap| count + chars > cap) {
            break;
        }
        count += chars;
        out.push_str(&piece);
    }
    out
}

/// `text` for a finding: control and hidden characters as escapes (`\n`, `\u{1b}`), cut to 200
/// characters.
pub fn excerpt(text: &str) -> String {
    escape(text, Some(200))
}

/// The most characters of a name a repository wrote that are shown.
pub(crate) const NAME_SHOWN: usize = 200;
/// The most characters of a command line, a summary or a reason a repository wrote that are
/// shown.
pub(crate) const TEXT_SHOWN: usize = 500;

/// `text` as a person may be shown it when a repository wrote it: control and hidden characters
/// as escapes, as the report's excerpt shows them, and cut to `cap` characters, a cut marked by
/// a closing `…`. What is stored (a Library item's config) is never this: only what is shown.
pub(crate) fn show(text: &str, cap: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut pieces = text.chars().map(escaped).peekable();
    while let Some(piece) = pieces.next() {
        let chars = piece.chars().count();
        // The last piece may fill the cap; any other leaves room for the mark.
        let room = if pieces.peek().is_none() {
            cap
        } else {
            cap.saturating_sub(1)
        };
        if count + chars > room {
            out.push('…');
            return out;
        }
        count += chars;
        out.push_str(&piece);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn show_escapes_and_marks_a_cut() {
        assert_eq!(show("abcde", 5), "abcde");
        assert_eq!(show("abcdef", 5), "abcd…");
        assert_eq!(show("a\u{202e}b\nc", 50), "a\\u{202e}b\\nc");
        let long = show(&format!("\u{200b}{}", "x".repeat(100_000)), 500);
        assert_eq!(long.chars().count(), 500);
        assert!(long.starts_with("\\u{200b}x") && long.ends_with('…'));
        assert!(!long.chars().any(|c| c.is_control() || is_hidden(c)));
    }
}
