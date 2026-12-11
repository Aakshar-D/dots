//! The client of GitHub that turns a link into one commit of that repository and downloads its
//! archive (design §5, §6, §15).
//!
//! Two things hold whatever a server answers. No request goes to a place outside the allowed
//! origins: the first URL and every redirect target are checked by `GitHub::allowed` before the
//! request is made. And a commit named by id is accepted only when the compare call says
//! `identical` or `behind`. No token is ever sent.
use std::path::Path;
use std::time::Duration;

use chrono::TimeZone;
use reqwest::header::{ACCEPT, LOCATION};
use reqwest::redirect::Policy;
use reqwest::{Client, Response, StatusCode, Url};
use serde_json::Value;
use tokio::io::AsyncWriteExt;

use super::link::{LinkAt, RepoLink};
use crate::{Error, Result};

const NOT_FOUND: &str = "Not found, or private. Sage reads public repositories only.";
const UNREACHABLE: &str = "Could not reach GitHub";
const REFUSED_REDIRECT: &str = "GitHub sent Sage to a place it does not trust, so it stopped";
/// How many refs a `tree` or `blob` link is tried with, the longest first.
const MAX_REFS: usize = 6;
const MAX_REDIRECTS: usize = 3;
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(120);

/// A link made exact: one commit of one repository, and the folder the link names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub owner: String,
    pub repo: String,
    /// 40 lower-case hex digits.
    pub commit: String,
    /// The branch or tag the link named; `None` when it named a commit id.
    pub ref_name: Option<String>,
    /// Relative to the repository root, with `/`; `""` for the root.
    pub folder: String,
}

/// A place requests may go to.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Origin {
    scheme: String,
    host: String,
    port: u16,
}

impl Origin {
    /// The origin of `url`; `None` for a URL with user-info or without a host or port.
    fn of(url: &Url) -> Option<Origin> {
        if !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        Some(Origin {
            scheme: url.scheme().to_string(),
            host: url.host_str()?.to_ascii_lowercase(),
            port: url.port_or_known_default()?,
        })
    }

    fn https(host: &str) -> Origin {
        Origin {
            scheme: "https".to_string(),
            host: host.to_string(),
            port: 443,
        }
    }
}

pub struct GitHub {
    client: Client,
    api: String,
    codeload: String,
    allowed: Vec<Origin>,
}

impl Default for GitHub {
    fn default() -> Self {
        GitHub::new()
    }
}

impl GitHub {
    /// The real hosts: `https` to `github.com`, `api.github.com` and `codeload.github.com`.
    pub fn new() -> GitHub {
        GitHub::build(
            "https://api.github.com",
            "https://codeload.github.com",
            vec![
                Origin::https("github.com"),
                Origin::https("api.github.com"),
                Origin::https("codeload.github.com"),
            ],
        )
    }

    /// For tests: the API and the archive server are these bases, and the only places a request
    /// or a redirect may go to are those two (scheme, host and port).
    #[doc(hidden)]
    pub fn at(api: &str, codeload: &str) -> GitHub {
        let origin = |base: &str| {
            Url::parse(base)
                .ok()
                .and_then(|url| Origin::of(&url))
                .expect("a base URL with a host")
        };
        GitHub::build(api, codeload, vec![origin(api), origin(codeload)])
    }

    fn build(api: &str, codeload: &str, allowed: Vec<Origin>) -> GitHub {
        let client = Client::builder()
            .redirect(Policy::none())
            .user_agent("Sage")
            .build()
            .expect("an HTTP client");
        GitHub {
            client,
            api: api.trim_end_matches('/').to_string(),
            codeload: codeload.trim_end_matches('/').to_string(),
            allowed,
        }
    }

    fn allowed(&self, url: &Url) -> bool {
        Origin::of(url).is_some_and(|origin| self.allowed.contains(&origin))
    }

    /// Whether a request to `url` would be made. For tests of the rule.
    #[doc(hidden)]
    pub fn allows_url(&self, url: &str) -> bool {
        Url::parse(url).is_ok_and(|url| self.allowed(&url))
    }

    /// One GET, with redirects followed by hand: at most three, each target checked before it
    /// is requested. Returns the first answer that is not a redirect, whatever its status.
    async fn get(&self, url: &str, accept: Option<&str>, timeout: Duration) -> Result<Response> {
        let mut url = Url::parse(url).map_err(|_| Error::Other(REFUSED_REDIRECT.to_string()))?;
        let mut hops = 0;
        loop {
            if !self.allowed(&url) {
                return Err(Error::Other(REFUSED_REDIRECT.to_string()));
            }
            let mut request = self.client.get(url.clone()).timeout(timeout);
            if let Some(accept) = accept {
                request = request.header(ACCEPT, accept);
            }
            let response = request
                .send()
                .await
                .map_err(|_| Error::Other(UNREACHABLE.to_string()))?;
            let status = response.status();
            let follows = matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308);
            if !follows {
                return Ok(response);
            }
            if hops == MAX_REDIRECTS {
                return Err(Error::Other(REFUSED_REDIRECT.to_string()));
            }
            hops += 1;
            url = response
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|location| url.join(location).ok())
                .ok_or_else(|| Error::Other(REFUSED_REDIRECT.to_string()))?;
        }
    }

    /// Resolves a link to one commit of the repository.
    pub async fn resolve(&self, link: &RepoLink) -> Result<Resolved> {
        let (owner, repo) = (link.owner.as_str(), link.repo.as_str());
        let done = |commit: String, ref_name: Option<String>, folder: String| Resolved {
            owner: owner.to_string(),
            repo: repo.to_string(),
            commit,
            ref_name,
            folder,
        };
        match &link.at {
            LinkAt::Head => {
                let commit = self
                    .commit_of(owner, repo, "HEAD")
                    .await?
                    .ok_or_else(not_found)?;
                let default = self.default_branch(owner, repo).await?;
                Ok(done(commit, Some(default), String::new()))
            }
            LinkAt::Commit(hex) => {
                let hex = hex.to_ascii_lowercase();
                let commit = self
                    .commit_of(owner, repo, &hex)
                    .await?
                    .filter(|sha| sha.starts_with(&hex))
                    .ok_or_else(not_found)?;
                self.own_commit(owner, repo, &commit).await?;
                Ok(done(commit, None, String::new()))
            }
            LinkAt::Tree(text) | LinkAt::Blob(text) => {
                let parts: Vec<&str> = text.split('/').collect();
                // A file's own name is never part of its ref or of its folder.
                let (longest, end) = match &link.at {
                    LinkAt::Blob(_) => (parts.len().saturating_sub(1), parts.len() - 1),
                    _ => (parts.len(), parts.len()),
                };
                for take in (1..=longest).rev().take(MAX_REFS) {
                    let candidate = parts[..take].join("/");
                    let Some(commit) = self.commit_of(owner, repo, &candidate).await? else {
                        continue;
                    };
                    let folder = parts[take..end].join("/");
                    if is_commit_id(&candidate)
                        && commit.starts_with(&candidate.to_ascii_lowercase())
                    {
                        self.own_commit(owner, repo, &commit).await?;
                        return Ok(done(commit, None, folder));
                    }
                    return Ok(done(commit, Some(candidate), folder));
                }
                Err(not_found())
            }
        }
    }

    /// The sha a ref resolves to, or `None` when GitHub does not know it (404 or 422).
    async fn commit_of(&self, owner: &str, repo: &str, name: &str) -> Result<Option<String>> {
        // A ref that is a dot segment would be folded into the path by the URL parser.
        if name == "." || name == ".." {
            return Ok(None);
        }
        let url = format!(
            "{}/repos/{}/{}/commits/{}",
            self.api,
            encode(owner, false),
            encode(repo, false),
            encode(name, false)
        );
        let response = self
            .get(&url, Some("application/vnd.github.sha"), RESOLVE_TIMEOUT)
            .await?;
        if matches!(
            response.status(),
            StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY
        ) {
            return Ok(None);
        }
        let response = check(response)?;
        let text = response
            .text()
            .await
            .map_err(|_| Error::Other(UNREACHABLE.to_string()))?;
        let sha = text.trim();
        if !is_sha(sha) {
            return Err(Error::Other(
                "GitHub answered with something that is not a commit id".to_string(),
            ));
        }
        Ok(Some(sha.to_string()))
    }

    async fn json(&self, url: &str) -> Result<Value> {
        let response = check(self.get(url, None, RESOLVE_TIMEOUT).await?)?;
        response.json::<Value>().await.map_err(|_| {
            Error::Other("GitHub answered with something Sage cannot read".to_string())
        })
    }

    async fn default_branch(&self, owner: &str, repo: &str) -> Result<String> {
        let url = format!(
            "{}/repos/{}/{}",
            self.api,
            encode(owner, false),
            encode(repo, false)
        );
        let body = self.json(&url).await?;
        match body.get("default_branch").and_then(Value::as_str) {
            Some(branch) if !branch.is_empty() => Ok(branch.to_string()),
            _ => Err(Error::Other(
                "GitHub did not say which branch is the main one".to_string(),
            )),
        }
    }

    /// Accepts `sha` only when it is in the history of the repository's default branch.
    pub async fn own_commit(&self, owner: &str, repo: &str, sha: &str) -> Result<()> {
        if !is_sha(sha) {
            return Err(Error::Invalid(
                "This is not a commit id GitHub would give".to_string(),
            ));
        }
        let default = self.default_branch(owner, repo).await?;
        let url = format!(
            "{}/repos/{}/{}/compare/{}...{}",
            self.api,
            encode(owner, false),
            encode(repo, false),
            encode(&default, true),
            sha
        );
        let body = self.json(&url).await?;
        match body.get("status").and_then(Value::as_str) {
            Some("identical") | Some("behind") => Ok(()),
            _ => Err(Error::Invalid(format!(
                "This commit is not in the main branch of {owner}/{repo}. It may come from a \
                 fork. Paste a link to a branch or a tag."
            ))),
        }
    }

    /// Downloads the archive of the commit to `to`; returns the bytes written. Stops, and
    /// removes the file, as soon as more than `cap` bytes arrive.
    pub async fn download(&self, at: &Resolved, to: &Path, cap: u64) -> Result<u64> {
        let url = format!(
            "{}/{}/{}/tar.gz/{}",
            self.codeload,
            encode(&at.owner, false),
            encode(&at.repo, false),
            at.commit
        );
        let mut response = check(self.get(&url, None, DOWNLOAD_TIMEOUT).await?)?;
        let too_big = || {
            Error::Other(format!(
                "This repository is over {}, the most Sage downloads",
                megabytes(cap)
            ))
        };
        if response.content_length().is_some_and(|len| len > cap) {
            return Err(too_big());
        }
        let mut file = tokio::fs::File::create(to).await?;
        let mut written: u64 = 0;
        let outcome: Result<()> = async {
            loop {
                let chunk = response
                    .chunk()
                    .await
                    .map_err(|_| Error::Other(UNREACHABLE.to_string()))?;
                let Some(chunk) = chunk else { break };
                written += chunk.len() as u64;
                if written > cap {
                    return Err(too_big());
                }
                file.write_all(&chunk).await?;
            }
            file.flush().await?;
            Ok(())
        }
        .await;
        drop(file);
        if let Err(e) = outcome {
            let _ = tokio::fs::remove_file(to).await;
            return Err(e);
        }
        Ok(written)
    }
}

fn not_found() -> Error {
    Error::NotFound(NOT_FOUND.to_string())
}

/// `1 MB` units as the limit is spoken of: whole mebibytes when the cap is a whole number of
/// them, else decimal megabytes.
fn megabytes(cap: u64) -> String {
    if cap.is_multiple_of(1024 * 1024) {
        format!("{} MB", cap / (1024 * 1024))
    } else {
        format!("{} MB", cap.div_ceil(1_000_000))
    }
}

/// An answer that is not a success, as an error for a person to read.
fn check(response: Response) -> Result<Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok());
    let limit_used = status == StatusCode::TOO_MANY_REQUESTS
        || (status == StatusCode::FORBIDDEN && header("x-ratelimit-remaining") == Some("0"));
    if limit_used {
        let reset = header("x-ratelimit-reset")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .and_then(|secs| chrono::Local.timestamp_opt(secs, 0).single());
        return Err(Error::Other(match reset {
            Some(at) => format!(
                "GitHub's limit for this hour is used up; try again at {}",
                at.format("%H:%M")
            ),
            None => "GitHub's limit for this hour is used up; try again later".to_string(),
        }));
    }
    if status == StatusCode::NOT_FOUND || status == StatusCode::FORBIDDEN {
        return Err(not_found());
    }
    Err(Error::Other(format!(
        "GitHub answered with status {}",
        status.as_u16()
    )))
}

/// 40 lower-case hex digits.
fn is_sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// 7 to 40 hex digits: what a commit id looks like in a link.
fn is_commit_id(text: &str) -> bool {
    (7..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Percent-encodes a path part: only letters, digits and `-._~` stay as they are, and `/` too
/// when `keep_slash` is set.
fn encode(text: &str, keep_slash: bool) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'.' | b'_' | b'~')
            || (keep_slash && b == b'/')
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
