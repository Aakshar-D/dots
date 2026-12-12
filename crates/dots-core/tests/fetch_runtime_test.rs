//! The runtime's repository entry points: a link is read, added, checked for an update and
//! updated through the runtime's own Library, the start-up sweep removes what a stop left in
//! the fetched folder, and only a test can point the runtime at another GitHub. Nothing reaches
//! the network and nothing from an archive is run.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::fake_github::{tar_gz, Entry, FakeGitHub};
use dots_core::events::RuntimeEvent;
use dots_core::fetch::{Answer, Pick};
use dots_core::runtime::{Config, Runtime};
use dots_core::settings::Settings;

const SHA: &str = "1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b";
const SHA2: &str = "2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c";
const COPY: &str = "acme-house-tools-1a2b3c4d5e6f";
const LINK: &str = "https://github.com/acme/house-tools";
const SKILL: &str = "---\nname: s\ndescription: Does a thing.\n---\nBody.\n";
const SKILL2: &str = "---\nname: s\ndescription: Does a better thing.\n---\nBody.\n";
const MANIFEST: &str = r#"{"name":"house-tools"}"#;

async fn start(data: &Path, fake: &FakeGitHub) -> Runtime {
    let mut cfg = Config::new(data);
    cfg.port = 0;
    cfg.claude_path = Some(PathBuf::from(env!("CARGO_BIN_EXE_fake-claude")));
    cfg.github = Some((fake.api(), fake.codeload()));
    Runtime::start(cfg).await.unwrap()
}

fn serve(fake: &FakeGitHub, sha: &str, skill: &str) {
    let files = [
        (".claude-plugin/plugin.json", MANIFEST),
        ("skills/s/SKILL.md", skill),
    ];
    let entries: Vec<Entry> = files
        .iter()
        .map(|(path, text)| Entry::File(path, text.as_bytes()))
        .collect();
    fake.repo("acme", "house-tools", "main");
    fake.branch("acme", "house-tools", "main", sha);
    fake.archive("acme", "house-tools", sha, tar_gz(sha, &entries));
}

fn answer(offer: &dots_core::fetch::RepoOffer) -> Answer {
    Answer {
        commit: offer.commit.clone(),
        report_hash: offer.report.hash.clone(),
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = match std::fs::read_dir(dir) {
        Ok(read) => read
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    };
    out.sort();
    out
}

async fn library_updates(rx: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let RuntimeEvent::LibraryUpdated { item_id } = event {
            out.push(item_id);
        }
    }
    out
}

#[tokio::test]
async fn start_up_sweeps_holding_folders() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let fetched = data.join("fetched");
    std::fs::create_dir_all(fetched.join(".incoming-x/inner")).unwrap();
    std::fs::write(fetched.join(".incoming-x/inner/a.txt"), "a").unwrap();
    std::fs::create_dir_all(fetched.join(".tmp-y")).unwrap();
    let fake = FakeGitHub::start().await;
    let rt = start(&data, &fake).await;
    assert_eq!(names(&fetched), Vec::<String>::new());
    rt.shutdown();
}

#[tokio::test]
async fn the_fetched_folder_is_under_the_data_folder() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, SKILL);
    let rt = start(&data, &fake).await;
    let offer = rt.repo_read(LINK).await.unwrap();
    let holding = names(&data.join("fetched"));
    assert_eq!(holding.len(), 1, "{holding:?}");
    assert!(holding[0].starts_with(".incoming-"));
    rt.repo_discard(&offer.id);
    rt.shutdown();
}

#[tokio::test]
async fn the_runtime_reads_and_adds_through_its_library() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, SKILL);
    let rt = start(&data, &fake).await;
    let mut rx = rt.subscribe();
    let offer = rt.repo_read(LINK).await.unwrap();
    assert_eq!(offer.commit, SHA);
    let key = offer.found[0].key.clone();
    let picks = [Pick {
        key,
        name: "house-tools".into(),
    }];
    let question = rt.repo_question(&offer.id, &picks).unwrap();
    assert!(question.sends.is_empty());
    let added = rt
        .repo_add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    assert_eq!(added.items.len(), 1);
    let id = added.items[0].id.clone();
    let seen = library_updates(&mut rx).await;
    assert_eq!(seen, vec![id.clone()], "one event per changed item");
    // The item is in the runtime's Library, its copy is under the data folder and no holding
    // folder is left.
    assert!(rt
        .library()
        .list()
        .await
        .unwrap()
        .iter()
        .any(|e| e.item.id == id));
    assert_eq!(names(&data.join("fetched")), vec![COPY.to_string()]);
    rt.shutdown();
}

#[tokio::test]
async fn removing_the_item_through_the_runtime_deletes_its_copy() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, SKILL);
    let rt = start(&data, &fake).await;
    let offer = rt.repo_read(LINK).await.unwrap();
    let picks = [Pick {
        key: offer.found[0].key.clone(),
        name: "house-tools".into(),
    }];
    let added = rt
        .repo_add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    assert_eq!(names(&data.join("fetched")), vec![COPY.to_string()]);
    rt.library().remove(&added.items[0].id, true).await.unwrap();
    assert_eq!(names(&data.join("fetched")), Vec::<String>::new());
    rt.shutdown();
}

#[tokio::test]
async fn a_clean_copy_survives_the_start_up_sweep() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, SKILL);
    let id = {
        let rt = start(&data, &fake).await;
        let offer = rt.repo_read(LINK).await.unwrap();
        let picks = [Pick {
            key: offer.found[0].key.clone(),
            name: "house-tools".into(),
        }];
        let added = rt
            .repo_add(&offer.id, &picks, &answer(&offer))
            .await
            .unwrap();
        // A read left in flight when the app stops.
        let _second = rt.repo_read(LINK).await.unwrap();
        assert_eq!(rt.library().list().await.unwrap().len(), 1);
        rt.shutdown();
        added.items[0].id.clone()
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(names(&data.join("fetched")).len(), 2);
    let rt = start(&data, &fake).await;
    assert_eq!(names(&data.join("fetched")), vec![COPY.to_string()]);
    let listed = rt.library().list().await.unwrap();
    let entry = listed.iter().find(|e| e.item.id == id).expect("item kept");
    assert!(entry.item.name == "house-tools");
    assert!(data
        .join("fetched")
        .join(COPY)
        .join("skills/s/SKILL.md")
        .is_file());
    rt.shutdown();
}

#[tokio::test]
async fn an_update_through_the_runtime_publishes_library_updated() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, SKILL);
    let rt = start(&data, &fake).await;
    let offer = rt.repo_read(LINK).await.unwrap();
    let picks = [Pick {
        key: offer.found[0].key.clone(),
        name: "house-tools".into(),
    }];
    let added = rt
        .repo_add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    let id = added.items[0].id.clone();
    assert!(rt.repo_update_check(&id).await.unwrap().is_none());
    serve(&fake, SHA2, SKILL2);
    let found = rt.repo_update_check(&id).await.unwrap().expect("an update");
    let mut rx = rt.subscribe();
    let items = rt
        .repo_update(&id, &found.offer.id, &answer(&found.offer))
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    let seen = library_updates(&mut rx).await;
    assert_eq!(seen, vec![id.clone()], "one event per changed item");
    rt.shutdown();
}

#[tokio::test]
async fn the_github_override_is_not_read_from_settings_or_the_environment() {
    let dir = tempfile::tempdir().unwrap();
    // Plausible names; whatever the harness has, none of them may reach the configuration.
    let cfg = Config::from_settings(dir.path(), &Settings::default());
    assert!(cfg.github.is_none());
    let cfg = Config::new(dir.path());
    assert!(cfg.github.is_none());
    std::env::set_var("DOTS_GITHUB_API", "http://127.0.0.1:1");
    std::env::set_var("GITHUB_API_URL", "http://127.0.0.1:1");
    std::env::set_var("GITHUB_API", "http://127.0.0.1:1");
    let a = Config::new(dir.path());
    let b = Config::from_settings(dir.path(), &Settings::default());
    std::env::remove_var("DOTS_GITHUB_API");
    std::env::remove_var("GITHUB_API_URL");
    std::env::remove_var("GITHUB_API");
    assert!(a.github.is_none());
    assert!(b.github.is_none());
}
