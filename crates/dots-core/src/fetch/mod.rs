pub mod found;
pub mod github;
pub mod link;
pub mod unpack;

use serde::{Deserialize, Serialize};

pub use found::{find, hook_commands, CannotAdd, Findings, Found, FoundKind, PLUGIN_MAX};
pub use github::{GitHub, Resolved};
pub use link::{parse_link, LinkAt, RepoLink};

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

/// `text` for a finding: control characters as escapes (`\n`, `\u{1b}`), cut to 200 characters.
pub fn excerpt(text: &str) -> String {
    let mut out = String::new();
    let mut count = 0;
    for ch in text.chars() {
        let piece = match ch {
            '\n' => "\\n".to_string(),
            '\r' => "\\r".to_string(),
            '\t' => "\\t".to_string(),
            c if c.is_control() => format!("\\u{{{:x}}}", c as u32),
            c => c.to_string(),
        };
        let chars = piece.chars().count();
        if count + chars > 200 {
            break;
        }
        count += chars;
        out.push_str(&piece);
    }
    out
}
