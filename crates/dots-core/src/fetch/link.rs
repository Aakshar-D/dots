//! A pasted GitHub address, parsed into owner, repository and place (design §5).
//!
//! The check that decides whether an address is really github.com runs on what the URL
//! parser reports after normalising (scheme, host, user-info, port), never on the raw text.
use std::sync::OnceLock;

use regex::Regex;
use reqwest::Url;

use crate::{Error, Result};

const NOT_HTTPS: &str = "A link must start with https://";
const NOT_GITHUB: &str = "This link is not on github.com";
const NOT_A_PLACE: &str = "This is not a repository, folder, file or commit link";
const BAD_NAME: &str = "This link has an owner or repository name that GitHub does not allow";

/// What a link points at in a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkAt {
    /// The repository root: its default branch.
    Head,
    /// `<ref>[/<folder>]`, undivided, no leading or trailing `/`.
    Tree(String),
    /// `<ref>/<file>`, undivided.
    Blob(String),
    /// Hex as written, lower-cased.
    Commit(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoLink {
    pub owner: String,
    pub repo: String,
    pub at: LinkAt,
}

impl RepoLink {
    /// The repository address, without any place.
    pub fn source(&self) -> String {
        format!("https://github.com/{}/{}", self.owner, self.repo)
    }
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.to_string())
}

fn owner_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$").expect("owner pattern"))
}

fn repo_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9._-]{1,100}$").expect("repo pattern"))
}

/// Percent-decodes one path segment; `None` if it is not UTF-8 or holds `/`, `\` or a control
/// character after decoding.
fn decode_segment(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 3 <= bytes.len() {
            let decoded = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .filter(|hex| hex.chars().all(|c| c.is_ascii_hexdigit()))
                .and_then(|hex| u8::from_str_radix(hex, 16).ok());
            if let Some(b) = decoded {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let text = String::from_utf8(out).ok()?;
    if text
        .chars()
        .any(|c| c == '/' || c == '\\' || c.is_control() || super::is_hidden(c))
    {
        return None;
    }
    Some(text)
}

pub fn parse_link(text: &str) -> Result<RepoLink> {
    let text = text.trim();
    // The URL parser silently drops tabs and line breaks inside an address; do not let it.
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid(NOT_A_PLACE));
    }
    let url = Url::parse(text).map_err(|_| invalid(NOT_HTTPS))?;
    if url.scheme() != "https" {
        return Err(invalid(NOT_HTTPS));
    }
    // Exact, after the parser has lower-cased and normalised it: no trailing dot, no
    // sub-domain, no punycode look-alike, no address literal.
    if url.host_str() != Some("github.com") {
        return Err(invalid(NOT_GITHUB));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid("A link cannot hold a sign-in"));
    }
    if url.port().is_some() {
        return Err(invalid("A link cannot hold a port"));
    }
    if url.query().is_some() {
        return Err(invalid("A link cannot hold a ? part"));
    }
    if url.fragment().is_some() {
        return Err(invalid("A link cannot hold a # part"));
    }

    let mut raw: Vec<&str> = url.path_segments().map(|s| s.collect()).unwrap_or_default();
    // One trailing slash is allowed.
    if raw.last() == Some(&"") {
        raw.pop();
    }
    let mut segments = Vec::with_capacity(raw.len());
    for part in raw {
        if part.is_empty() {
            return Err(invalid(NOT_A_PLACE));
        }
        segments.push(decode_segment(part).ok_or_else(|| invalid(NOT_A_PLACE))?);
    }
    if segments.len() < 2 {
        return Err(invalid(NOT_A_PLACE));
    }

    let owner = segments[0].clone();
    let repo = segments[1]
        .strip_suffix(".git")
        .unwrap_or(&segments[1])
        .to_string();
    if !owner_re().is_match(&owner) || !repo_re().is_match(&repo) || repo == "." || repo == ".." {
        return Err(invalid(BAD_NAME));
    }

    let rest = &segments[2..];
    let at = match rest {
        [] => LinkAt::Head,
        [kind, tail @ ..] if kind == "tree" && !tail.is_empty() => LinkAt::Tree(tail.join("/")),
        [kind, tail @ ..] if kind == "blob" && tail.len() >= 2 => LinkAt::Blob(tail.join("/")),
        [kind, sha]
            if kind == "commit"
                && (7..=40).contains(&sha.len())
                && sha.chars().all(|c| c.is_ascii_hexdigit()) =>
        {
            LinkAt::Commit(sha.to_ascii_lowercase())
        }
        _ => return Err(invalid(NOT_A_PLACE)),
    };
    Ok(RepoLink { owner, repo, at })
}
