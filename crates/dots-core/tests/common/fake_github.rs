//! A fake of GitHub for the fetch tests: the commit, repository and compare calls of
//! `api.github.com` and the archive of `codeload.github.com`, each on a loopback port of its own
//! (plain http), served by one handler. It is programmed through `FakeGitHub`, records every
//! request it sees and stops when dropped. `tar_gz` builds an archive the way codeload does.

use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde_json::json;

type Key3 = (String, String, String);

#[derive(Default)]
struct Fake {
    /// Default branch by `(owner, repo)`.
    repos: HashMap<(String, String), String>,
    /// The sha a ref (a branch, a tag, `HEAD`, a short sha), decoded, resolves to.
    commits: HashMap<Key3, String>,
    /// The `status` the compare call answers for a sha.
    compares: HashMap<Key3, String>,
    archives: HashMap<Key3, Vec<u8>>,
    /// Paths answered with a fixed status and headers, before anything else.
    fails: HashMap<String, (u16, Vec<(String, String)>)>,
    redirects: HashMap<String, String>,
    seen: Vec<String>,
}

/// The fake server.
pub struct FakeGitHub {
    api: String,
    codeload: String,
    state: Arc<Mutex<Fake>>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for FakeGitHub {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

fn key(owner: &str, repo: &str, third: &str) -> Key3 {
    (owner.to_string(), repo.to_string(), third.to_string())
}

impl FakeGitHub {
    /// Starts the fake on two free ports of `127.0.0.1`. It knows nothing.
    pub async fn start() -> FakeGitHub {
        let state = Arc::new(Mutex::new(Fake::default()));
        let app = Router::new().fallback(handle).with_state(state.clone());
        let mut tasks = Vec::new();
        let mut bases = Vec::new();
        for _ in 0..2 {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            bases.push(format!("http://{}", listener.local_addr().unwrap()));
            let app = app.clone();
            tasks.push(tokio::spawn(async move {
                axum::serve(listener, app).await.unwrap();
            }));
        }
        let codeload = bases.pop().unwrap();
        let api = bases.pop().unwrap();
        FakeGitHub {
            api,
            codeload,
            state,
            tasks,
        }
    }

    /// `http://127.0.0.1:<port>`, standing for `https://api.github.com`.
    pub fn api(&self) -> String {
        self.api.clone()
    }

    /// `http://127.0.0.1:<port>`, standing for `https://codeload.github.com`.
    pub fn codeload(&self) -> String {
        self.codeload.clone()
    }

    fn fake(&self) -> std::sync::MutexGuard<'_, Fake> {
        self.state.lock().unwrap()
    }

    /// The repository exists, with this default branch.
    pub fn repo(&self, owner: &str, repo: &str, default_branch: &str) -> &Self {
        self.fake().repos.insert(
            (owner.to_string(), repo.to_string()),
            default_branch.to_string(),
        );
        self
    }

    /// `ref_or_sha` (a branch, a tag, `HEAD`, a short sha) resolves to `sha`.
    pub fn commit(&self, owner: &str, repo: &str, ref_or_sha: &str, sha: &str) -> &Self {
        self.fake()
            .commits
            .insert(key(owner, repo, ref_or_sha), sha.to_string());
        self
    }

    /// The compare call of the default branch with `sha` answers this `status`.
    pub fn compare(&self, owner: &str, repo: &str, sha: &str, status: &str) -> &Self {
        self.fake()
            .compares
            .insert(key(owner, repo, sha), status.to_string());
        self
    }

    /// The archive codeload serves for `sha`.
    pub fn archive(&self, owner: &str, repo: &str, sha: &str, bytes: Vec<u8>) -> &Self {
        self.fake().archives.insert(key(owner, repo, sha), bytes);
        self
    }

    /// Every request to `path` (as sent, still percent-encoded) answers `status` with `headers`.
    pub fn fail(&self, path: &str, status: u16, headers: &[(&str, &str)]) -> &Self {
        let headers = headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self.fake()
            .fails
            .insert(path.to_string(), (status, headers));
        self
    }

    /// Every request to `path` answers 302 to `to` (an absolute URL or a path).
    pub fn redirect(&self, path: &str, to: &str) -> &Self {
        self.fake()
            .redirects
            .insert(path.to_string(), to.to_string());
        self
    }

    /// Every request seen, as `METHOD /path` (the path still percent-encoded). A request that
    /// carried an `Authorization` header has ` [authorization]` after it.
    pub fn requests(&self) -> Vec<String> {
        self.fake().seen.clone()
    }
}

fn decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 3 <= bytes.len() {
            if let Ok(b) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn reply(status: u16, headers: &[(String, String)], body: Vec<u8>) -> Response {
    let mut response = (StatusCode::from_u16(status).unwrap(), body).into_response();
    for (name, value) in headers {
        response.headers_mut().insert(
            HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_str(value).unwrap(),
        );
    }
    response
}

fn not_found() -> Response {
    reply(404, &[], br#"{"message":"Not Found"}"#.to_vec())
}

async fn handle(
    State(state): State<Arc<Mutex<Fake>>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let path = uri.path().to_string();
    let mut fake = state.lock().unwrap();
    let mut line = format!("{method} {path}");
    if headers.contains_key("authorization") {
        line.push_str(" [authorization]");
    }
    fake.seen.push(line);
    if let Some((status, extra)) = fake.fails.get(&path) {
        return reply(*status, extra, b"{}".to_vec());
    }
    if let Some(to) = fake.redirects.get(&path) {
        return reply(302, &[("location".to_string(), to.clone())], Vec::new());
    }
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        ["", "repos", owner, repo, "commits", r] => {
            match fake.commits.get(&key(owner, repo, &decode(r))) {
                Some(sha) => reply(
                    200,
                    &[("content-type".to_string(), "text/plain".to_string())],
                    sha.clone().into_bytes(),
                ),
                None => not_found(),
            }
        }
        ["", "repos", owner, repo, "compare", basehead] => {
            let basehead = decode(basehead);
            let sha = basehead.rsplit("...").next().unwrap_or("");
            match fake.compares.get(&key(owner, repo, sha)) {
                Some(status) => reply(
                    200,
                    &[("content-type".to_string(), "application/json".to_string())],
                    json!({ "status": status }).to_string().into_bytes(),
                ),
                None => not_found(),
            }
        }
        ["", "repos", owner, repo] => {
            match fake.repos.get(&(owner.to_string(), repo.to_string())) {
                Some(branch) => reply(
                    200,
                    &[("content-type".to_string(), "application/json".to_string())],
                    json!({ "default_branch": branch }).to_string().into_bytes(),
                ),
                None => not_found(),
            }
        }
        ["", owner, repo, "tar.gz", sha] => match fake.archives.get(&key(owner, repo, sha)) {
            Some(bytes) => reply(
                200,
                &[("content-type".to_string(), "application/x-gzip".to_string())],
                bytes.clone(),
            ),
            None => not_found(),
        },
        _ => not_found(),
    }
}

/// One entry of an archive.
pub enum Entry<'a> {
    File(&'a str, &'a [u8]),
    Dir(&'a str),
    Symlink(&'a str, &'a str),
    Hardlink(&'a str, &'a str),
    Fifo(&'a str),
}

/// Appends one entry whose header is written by hand, so a path no tool would write (`..`, an
/// absolute path, a very long one) is kept as given. A path or a link target over 100 bytes goes
/// in a pax extension.
fn append_raw(
    builder: &mut tar::Builder<Vec<u8>>,
    path: &str,
    kind: tar::EntryType,
    link: Option<&str>,
    data: &[u8],
) {
    let mut extensions: Vec<(&str, &[u8])> = Vec::new();
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(kind);
    header.set_mode(0o644);
    header.set_size(data.len() as u64);
    {
        let gnu = header.as_gnu_mut().unwrap();
        let short = &path.as_bytes()[..path.len().min(100)];
        gnu.name[..short.len()].copy_from_slice(short);
        if path.len() > 100 {
            extensions.push(("path", path.as_bytes()));
        }
        if let Some(target) = link {
            let short = &target.as_bytes()[..target.len().min(100)];
            gnu.linkname[..short.len()].copy_from_slice(short);
            if target.len() > 100 {
                extensions.push(("linkpath", target.as_bytes()));
            }
        }
    }
    if !extensions.is_empty() {
        builder.append_pax_extensions(extensions).unwrap();
    }
    header.set_cksum();
    builder.append(&header, data).unwrap();
}

/// A `.tar.gz` as codeload serves it: a pax global header `comment=<commit>` first, then
/// `repo-<commit>/` and `repo-<commit>/<path>` for each entry.
pub fn tar_gz(commit: &str, entries: &[Entry]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    // The pax record is `<length> comment=<commit>\n`, the length counting itself.
    let body = format!(" comment={commit}\n");
    let mut length = body.len() + 1;
    while format!("{length}{body}").len() != length {
        length += 1;
    }
    let record = format!("{length}{body}");
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::XGlobalHeader);
    header.set_size(record.len() as u64);
    {
        let name = b"pax_global_header";
        header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name);
    }
    header.set_cksum();
    builder.append(&header, record.as_bytes()).unwrap();

    let root = format!("repo-{commit}");
    append_raw(
        &mut builder,
        &format!("{root}/"),
        tar::EntryType::Directory,
        None,
        &[],
    );
    for entry in entries {
        match entry {
            Entry::File(path, bytes) => append_raw(
                &mut builder,
                &format!("{root}/{path}"),
                tar::EntryType::Regular,
                None,
                bytes,
            ),
            Entry::Dir(path) => append_raw(
                &mut builder,
                &format!("{root}/{path}/"),
                tar::EntryType::Directory,
                None,
                &[],
            ),
            Entry::Symlink(path, target) => append_raw(
                &mut builder,
                &format!("{root}/{path}"),
                tar::EntryType::Symlink,
                Some(target),
                &[],
            ),
            Entry::Hardlink(path, target) => append_raw(
                &mut builder,
                &format!("{root}/{path}"),
                tar::EntryType::Link,
                Some(target),
                &[],
            ),
            Entry::Fifo(path) => append_raw(
                &mut builder,
                &format!("{root}/{path}"),
                tar::EntryType::Fifo,
                None,
                &[],
            ),
        }
    }
    let tar_bytes = builder.into_inner().unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&tar_bytes).unwrap();
    gz.finish().unwrap()
}
