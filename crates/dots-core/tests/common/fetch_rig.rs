//! The rig the fetch tests share: a scratch store, a Library, a fake GitHub and a `Repos` that
//! talks to it. Nothing reaches the network and nothing from an archive is run.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use dots_core::engine::claude::once::OnceRunner;
use dots_core::events::new_bus;
use dots_core::fetch::service::{Answer, Pick, RepoOffer, Repos};
use dots_core::fetch::GitHub;
use dots_core::library_service::LibraryService;
use dots_core::store::Store;
use dots_core::vault::{SecretStore, Vault};
use dots_core::Error;
use serde_json::json;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

use super::fake_github::{tar_gz, Entry, FakeGitHub};
use super::temp_store;

pub const SHA: &str = "1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b";
pub const SHA2: &str = "2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c";
pub const COPY: &str = "acme-house-tools-1a2b3c4d5e6f";
pub const AGAIN: &str = "Read the link again.";

pub struct Rig {
    pub dir: TempDir,
    pub store: Store,
    pub library: LibraryService,
    pub vault: Vault,
    pub repos: Repos,
    pub fake: FakeGitHub,
    pub fetched: PathBuf,
}

pub fn fake_claude(dir: &Path, answer: &str) -> OnceRunner {
    let script = json!([
        {"emit": {"type": "system", "subtype": "init", "session_id": "$SESSION"}},
        {"emit": {"type": "assistant", "message": {"content": [{"type": "text", "text": answer}]}}},
        {"emit": {"type": "result", "subtype": "success", "is_error": false, "result": answer,
                  "usage": {"input_tokens": 1, "output_tokens": 1}}},
    ]);
    let path = dir.join("claude-script.json");
    std::fs::write(&path, script.to_string()).unwrap();
    OnceRunner::new(
        Some(PathBuf::from(env!("CARGO_BIN_EXE_fake-claude"))),
        vec![
            (
                "FAKE_CLAUDE_SCRIPT".into(),
                path.to_string_lossy().to_string(),
            ),
            (
                "FAKE_CLAUDE_ARGS_OUT".into(),
                dir.join("claude-args.json").to_string_lossy().to_string(),
            ),
        ],
        dir.join("once"),
        Duration::from_secs(30),
        CancellationToken::new(),
    )
}

impl Rig {
    pub async fn new() -> Rig {
        Rig::with_secrets(None).await
    }

    /// As `new`, with a secret store of the test's making in the vault.
    pub async fn with_secrets(secrets: Option<Arc<dyn SecretStore>>) -> Rig {
        let (dir, store) = temp_store().await;
        let fetched = dir.path().join("fetched");
        let vault = match secrets {
            Some(secrets) => Vault::new(store.clone(), secrets),
            None => Vault::in_memory(store.clone()),
        };
        let library = LibraryService::new(store.clone(), new_bus())
            .with_vault(vault.clone())
            .with_fetched_dir(fetched.clone());
        let fake = FakeGitHub::start().await;
        let github = GitHub::at(&fake.api(), &fake.codeload());
        let once = Arc::new(fake_claude(
            dir.path(),
            r#"{"verdict":"nothing_found","notes":[]}"#,
        ));
        let repos = Repos::new(
            store.clone(),
            library.clone(),
            github,
            once,
            fetched.clone(),
        );
        Rig {
            dir,
            store,
            library,
            vault,
            repos,
            fake,
            fetched,
        }
    }

    /// `acme/<repo>` at `sha`, as its default branch `main`, holding `files`.
    pub fn serve(&self, repo: &str, sha: &str, files: &[(&str, &str)]) {
        self.serve_as("acme", repo, sha, files);
    }

    pub fn serve_as(&self, owner: &str, repo: &str, sha: &str, files: &[(&str, &str)]) {
        let entries: Vec<Entry> = files
            .iter()
            .map(|(path, text)| Entry::File(path, text.as_bytes()))
            .collect();
        self.fake.repo(owner, repo, "main");
        self.fake.branch(owner, repo, "main", sha);
        self.fake.archive(owner, repo, sha, tar_gz(sha, &entries));
    }

    pub async fn read(&self, repo: &str) -> RepoOffer {
        self.repos
            .read(&format!("https://github.com/acme/{repo}"))
            .await
            .unwrap()
    }

    /// The names under `fetched`, sorted.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = match std::fs::read_dir(&self.fetched) {
            Ok(read) => read
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect(),
            Err(_) => Vec::new(),
        };
        names.sort();
        names
    }

    pub fn holding(&self) -> Vec<String> {
        self.names()
            .into_iter()
            .filter(|n| n.starts_with(".incoming-"))
            .collect()
    }

    /// Everything under `fetched` that is not a holding folder: a leftover `.tmp-*` shows here.
    pub fn non_holding(&self) -> Vec<String> {
        self.names()
            .into_iter()
            .filter(|n| !n.starts_with(".incoming-"))
            .collect()
    }

    pub fn copies(&self) -> Vec<String> {
        self.names()
            .into_iter()
            .filter(|n| !n.starts_with('.'))
            .collect()
    }

    pub fn copy_path(&self, name: &str) -> String {
        self.fetched.join(name).to_string_lossy().into_owned()
    }

    pub async fn items(&self) -> Vec<dots_core::library::LibraryItem> {
        self.store.list_library_items().await.unwrap()
    }

    /// Whether `text` holds this rig's temp folder, in any spelling.
    pub fn leaks(&self, text: &str) -> bool {
        let root = self.dir.path().to_string_lossy().into_owned();
        text.contains(&root)
            || text.contains(&root.replace('\\', "/"))
            || text.contains(&root.replace('\\', "\\\\"))
    }
}

pub fn pick(key: &str, name: &str) -> Pick {
    Pick {
        key: key.into(),
        name: name.into(),
    }
}

pub fn answer(offer: &RepoOffer) -> Answer {
    Answer {
        commit: offer.commit.clone(),
        report_hash: offer.report.hash.clone(),
    }
}

pub fn not_found_text(e: Error) -> String {
    match e {
        Error::NotFound(m) => m,
        other => panic!("expected NotFound, got {other:?}"),
    }
}

/// A control character, or one that changes how text looks without showing: bidi controls,
/// zero-width and joiner characters, the tags block, line and paragraph separators.
pub fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,
            0x061C | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060 | 0x2066..=0x2069 | 0xFEFF
            | 0xE0000..=0xE007F | 0x2028 | 0x2029)
}

/// Panics when `text` holds an unseen character or is longer than `cap` characters.
pub fn assert_shown(text: &str, cap: usize) {
    assert!(
        !text.chars().any(unseen),
        "an unseen character is shown: {:?}",
        text.chars().take(300).collect::<String>()
    );
    let n = text.chars().count();
    assert!(
        n <= cap,
        "{n} characters are shown: {:?}",
        text.chars().take(300).collect::<String>()
    );
}

/// Every string of `value` (object keys too) passes `assert_shown`.
pub fn assert_all_shown(value: &serde_json::Value, cap: usize) {
    match value {
        serde_json::Value::String(s) => assert_shown(s, cap),
        serde_json::Value::Array(items) => items.iter().for_each(|v| assert_all_shown(v, cap)),
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                assert_shown(k, cap);
                assert_all_shown(v, cap);
            }
        }
        _ => {}
    }
}
