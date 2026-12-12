//! Updates: an item added from a branch or tag link follows its repository. A new commit is
//! read and checked like any link, and only a yes that names it and its report moves the item
//! and every item on the same copy. A fake GitHub serves archives built here; nothing reaches
//! the network and nothing from an archive is run.

mod common;

use std::path::PathBuf;

use common::fake_mcp::FakeMcp;
use common::fetch_rig::{answer, not_found_text, pick, Rig, AGAIN, COPY, SHA, SHA2};
use dots_core::fetch::service::{Answer, Pick, RepoOffer, UpdateOffer};
use dots_core::library::{
    CatalogStatus, LibraryConfig, LibraryItem, McpCatalog, McpServerConfig, PluginConfig,
    PERSONAL_SCOPE,
};
use dots_core::Error;
use serde_json::json;

const SHA3: &str = "3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d";
const COPY2: &str = "acme-house-tools-2b3c4d5e6f1a";
const SERVERS: &str = "acme-servers-1a2b3c4d5e6f";
const SERVERS2: &str = "acme-servers-2b3c4d5e6f1a";
const MARKET: &str = "acme-market-1a2b3c4d5e6f";
const MARKET2: &str = "acme-market-2b3c4d5e6f1a";
const NOT_AN_UPDATE: &str = "This read is not an update of that item.";
const PINNED: &str =
    "This item is pinned to a commit. Add it again from a branch link to follow updates.";

const SKILL: &str = "---\nname: s\ndescription: Does a thing.\n---\nBody.\n";
const SKILL2: &str = "---\nname: s\ndescription: Does a better thing.\n---\nBody.\n";
const MANIFEST: &str = r#"{"name":"house-tools"}"#;
const HOOK1: &str =
    r#"{"hooks":{"PostToolUse":[{"hooks":[{"type":"command","command":"echo hi"}]}]}}"#;
const HOOK2: &str = r#"{"hooks":{"PostToolUse":[{"hooks":[{"type":"command","command":"echo hi"},{"type":"command","command":"echo new"}]}]}}"#;

fn tools_v1() -> Vec<(&'static str, &'static str)> {
    vec![
        (".claude-plugin/plugin.json", MANIFEST),
        ("skills/s/SKILL.md", SKILL),
        ("hooks/hooks.json", HOOK1),
    ]
}

fn tools_v2() -> Vec<(&'static str, &'static str)> {
    vec![
        (".claude-plugin/plugin.json", MANIFEST),
        ("skills/s/SKILL.md", SKILL2),
        ("hooks/hooks.json", HOOK2),
    ]
}

const MARKET_JSON: &str = r#"{"name":"m","plugins":[{"name":"house-search","source":"./plugins/search"},{"name":"house-mail","source":"./plugins/mail"}]}"#;
const SEARCH: &str = "plugin:plugins/search";
const MAIL: &str = "plugin:plugins/mail";

fn market(
    skill: &'static str,
    mail_mcp: Option<&'static str>,
) -> Vec<(&'static str, &'static str)> {
    let mut files = vec![
        (".claude-plugin/marketplace.json", MARKET_JSON),
        (
            "plugins/search/.claude-plugin/plugin.json",
            r#"{"name":"house-search"}"#,
        ),
        ("plugins/search/skills/s/SKILL.md", skill),
        (
            "plugins/mail/.claude-plugin/plugin.json",
            r#"{"name":"house-mail"}"#,
        ),
        ("plugins/mail/skills/s/SKILL.md", skill),
    ];
    if let Some(mcp) = mail_mcp {
        files.push(("plugins/mail/.mcp.json", mcp));
    }
    files
}

fn two_servers(args_one: &str, with_search: bool) -> String {
    let mut servers = json!({
        "other": {"command": "node", "args": ["${CLAUDE_PLUGIN_ROOT}/server.js"]},
    });
    if with_search {
        servers["house-search"] =
            json!({"command": "node", "args": ["${CLAUDE_PLUGIN_ROOT}/server.js", args_one]});
    }
    json!({ "mcpServers": servers }).to_string()
}

/// Reads `repo` and adds `keys` (key, name) from it.
async fn add(rig: &Rig, repo: &str, picks: &[(&str, &str)]) -> Vec<LibraryItem> {
    let offer = rig.read(repo).await;
    let picks: Vec<_> = picks.iter().map(|(k, n)| pick(k, n)).collect();
    let added = rig
        .repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    assert!(added.not_added.is_empty(), "{:?}", added.not_added);
    added.items
}

async fn add_plugin(rig: &Rig) -> LibraryItem {
    add(rig, "house-tools", &[("plugin:", "house-tools")])
        .await
        .remove(0)
}

fn archives_fetched(rig: &Rig) -> usize {
    rig.fake
        .requests()
        .iter()
        .filter(|r| r.contains("tar.gz"))
        .count()
}

fn plugin_path(item: &LibraryItem) -> PathBuf {
    match &item.config {
        LibraryConfig::Plugin(c) => PathBuf::from(&c.path),
        other => panic!("a plugin, got {other:?}"),
    }
}

async fn check(rig: &Rig, item: &LibraryItem) -> (RepoOffer, Vec<String>) {
    let update = rig
        .repos
        .update_check(&item.id)
        .await
        .unwrap()
        .expect("a new commit");
    let names = names_of(&update);
    (update.offer, names)
}

/// The Library names of the items an update moves.
fn names_of(update: &UpdateOffer) -> Vec<String> {
    update.items.iter().map(|i| i.name.clone()).collect()
}

/// What an update must not have touched: every item, every row, every name under `fetched`.
struct Snapshot {
    items: Vec<LibraryItem>,
    rows: Vec<dots_core::store::ItemSource>,
    names: Vec<String>,
}

async fn snapshot(rig: &Rig) -> Snapshot {
    Snapshot {
        items: rig.items().await,
        rows: rig.store.library_sources().await.unwrap(),
        names: rig.names(),
    }
}

async fn assert_unchanged(rig: &Rig, before: &Snapshot) {
    let now = snapshot(rig).await;
    // What an item is, not when it was last written: putting a config back writes it again.
    let held = |items: &[LibraryItem]| -> Vec<(String, String, LibraryConfig)> {
        items
            .iter()
            .map(|i| (i.id.clone(), i.name.clone(), i.config.clone()))
            .collect()
    };
    assert_eq!(held(&now.items), held(&before.items));
    assert_eq!(now.rows, before.rows);
    assert_eq!(now.names, before.names);
}

// ---- the check ----

#[tokio::test]
async fn the_same_commit_is_up_to_date() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    let fetched = archives_fetched(&rig);
    assert_eq!(rig.repos.update_check(&item.id).await.unwrap(), None);
    // Nothing was downloaded and nothing is held.
    assert_eq!(archives_fetched(&rig), fetched);
    assert!(rig.holding().is_empty());
    assert_eq!(rig.names(), vec![COPY.to_string()]);
}

#[tokio::test]
async fn an_item_pinned_by_a_commit_link_has_no_check() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    rig.fake.commit("acme", "house-tools", SHA, SHA);
    rig.fake.compare("acme", "house-tools", SHA, "identical");
    let offer = rig
        .repos
        .read(&format!("https://github.com/acme/house-tools/commit/{SHA}"))
        .await
        .unwrap();
    assert_eq!(offer.ref_name, None);
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap();
    let err = rig
        .repos
        .update_check(&added.items[0].id)
        .await
        .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("expected Invalid")
    };
    assert_eq!(message, PINNED);
}

#[tokio::test]
async fn an_item_that_was_not_added_from_github_has_no_check() {
    let rig = Rig::new().await;
    let err = rig.repos.update_check("nothing").await.unwrap_err();
    assert_eq!(not_found_text(err), "This item was not added from GitHub.");
    let err = rig
        .repos
        .update(
            "nothing",
            "offer",
            &Answer {
                commit: SHA.into(),
                report_hash: String::new(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(not_found_text(err), AGAIN);
}

#[tokio::test]
async fn a_new_commit_gives_an_offer_with_what_is_new() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    rig.serve("house-tools", SHA2, &tools_v2());
    let update = rig
        .repos
        .update_check(&item.id)
        .await
        .unwrap()
        .expect("a new commit");
    assert_eq!(update.offer.commit, SHA2);
    assert_eq!(update.offer.ref_name.as_deref(), Some("main"));
    assert_eq!(names_of(&update), vec!["house-tools".to_string()]);
    // Only what the stored report lacks: the second hook, not the first.
    let new: Vec<&str> = update
        .new_warnings
        .iter()
        .map(|w| w.excerpt.as_str())
        .collect();
    assert_eq!(new, vec!["echo new"], "{:?}", update.new_warnings);
    assert!(update
        .offer
        .report
        .warnings
        .iter()
        .any(|w| w.excerpt == "echo hi"));
    // The offer is held like any other, and nothing has changed.
    assert!(rig.repos.question(&update.offer.id, &[]).is_ok());
    let row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.commit, SHA);
    assert_eq!(rig.copies(), vec![COPY.to_string()]);
    assert_eq!(rig.holding().len(), 1);
}

#[tokio::test]
async fn a_ref_that_is_gone_is_named() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    let mut row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    row.ref_name = Some("gone".into());
    rig.store.put_library_source(&row).await.unwrap();
    let err = rig.repos.update_check(&item.id).await.unwrap_err();
    let text = not_found_text(err);
    assert_eq!(text, "gone is no longer in acme/house-tools.");
    assert!(!rig.leaks(&text));
}

#[tokio::test]
async fn the_ref_is_looked_up_as_a_branch_or_tag_only() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    rig.fake.tag("acme", "house-tools", "v1", SHA);
    let offer = rig
        .repos
        .read("https://github.com/acme/house-tools/tree/v1")
        .await
        .unwrap();
    assert_eq!(offer.ref_name.as_deref(), Some("v1"));
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap();
    // The tag moves.
    rig.fake.tag("acme", "house-tools", "v1", SHA2);
    rig.fake.archive(
        "acme",
        "house-tools",
        SHA2,
        common::fake_github::tar_gz(SHA2, &entries(&tools_v2())),
    );
    let before = rig.fake.requests().len();
    let update = rig
        .repos
        .update_check(&added.items[0].id)
        .await
        .unwrap()
        .expect("a new commit");
    assert_eq!(update.offer.commit, SHA2);
    let seen: Vec<String> = rig.fake.requests()[before..].to_vec();
    assert!(
        seen.iter().all(|r| !r.contains("/commits/")),
        "a ref name is never looked up as a commit: {seen:?}"
    );
    assert!(
        seen.iter().any(|r| r.contains("/git/ref/heads/v1")),
        "{seen:?}"
    );
    assert!(
        seen.iter().any(|r| r.contains("/git/ref/tags/v1")),
        "{seen:?}"
    );

    // A ref that looks like a commit id and is no longer a branch or tag is gone: it is never
    // looked up as a commit, and never compared with the main branch.
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    let mut row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    row.ref_name = Some("abc1234".into());
    rig.store.put_library_source(&row).await.unwrap();
    // A commit of that name exists for GitHub's `commits` call; it must not be asked.
    rig.fake.commit("acme", "house-tools", "abc1234", SHA2);
    rig.fake.compare("acme", "house-tools", SHA2, "identical");
    let before = rig.fake.requests().len();
    let err = rig.repos.update_check(&item.id).await.unwrap_err();
    assert_eq!(
        not_found_text(err),
        "abc1234 is no longer in acme/house-tools."
    );
    let seen: Vec<String> = rig.fake.requests()[before..].to_vec();
    assert!(
        seen.iter()
            .all(|r| !r.contains("/commits/") && !r.contains("/compare/")),
        "{seen:?}"
    );
}

fn entries<'a>(files: &[(&'a str, &'a str)]) -> Vec<common::fake_github::Entry<'a>> {
    files
        .iter()
        .map(|(p, t)| common::fake_github::Entry::File(p, t.as_bytes()))
        .collect()
}

// ---- the yes ----

#[tokio::test]
async fn update_replaces_the_copy_and_switches_hooks_off() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    // The person had switched hooks on for the old commit.
    let on = rig
        .library
        .update(
            &item.id,
            LibraryConfig::Plugin(PluginConfig {
                path: plugin_path(&item).to_string_lossy().into_owned(),
                installed_id: None,
                run_hooks: true,
            }),
        )
        .await
        .unwrap();
    let LibraryConfig::Plugin(on) = &on.config else {
        panic!("a plugin")
    };
    assert!(on.run_hooks);
    let old_row = rig.store.library_source(&item.id).await.unwrap().unwrap();

    rig.serve("house-tools", SHA2, &tools_v2());
    let (offer, _) = check(&rig, &item).await;
    let moved = rig
        .repos
        .update(&item.id, &offer.id, &answer(&offer))
        .await
        .unwrap();
    assert_eq!(moved.len(), 1);
    let now = rig.store.get_library_item(&item.id).await.unwrap();
    assert_eq!(now.name, "house-tools");
    assert_eq!(
        now.config,
        LibraryConfig::Plugin(PluginConfig {
            path: rig.copy_path(COPY2),
            installed_id: None,
            run_hooks: false,
        })
    );
    assert_eq!(moved[0].config, now.config);
    let row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.commit, SHA2);
    assert_eq!(row.copy_path, rig.copy_path(COPY2));
    assert_eq!(row.report, serde_json::to_string(&offer.report).unwrap());
    assert_ne!(row.report, old_row.report);
    assert_eq!(
        (
            &row.source,
            &row.folder,
            &row.ref_name,
            &row.item_key,
            &row.added_at
        ),
        (
            &old_row.source,
            &old_row.folder,
            &old_row.ref_name,
            &old_row.item_key,
            &old_row.added_at
        )
    );
    // The new copy holds the new files, the old copy and the holding folder are gone.
    assert_eq!(rig.names(), vec![COPY2.to_string()]);
    let skill = std::fs::read_to_string(rig.fetched.join(COPY2).join("skills/s/SKILL.md")).unwrap();
    assert_eq!(skill, SKILL2);
    // The offer is spent.
    let again = rig
        .repos
        .update(&item.id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    assert_eq!(not_found_text(again), AGAIN);
}

#[tokio::test]
async fn siblings_on_one_copy_move_together() {
    for start in [SEARCH, MAIL] {
        let rig = Rig::new().await;
        rig.serve("market", SHA, &market(SKILL, None));
        let items = add(
            &rig,
            "market",
            &[(SEARCH, "house-search"), (MAIL, "house-mail")],
        )
        .await;
        assert_eq!(items.len(), 2);
        let started = items
            .iter()
            .find(|i| (i.name == "house-search") == (start == SEARCH))
            .unwrap();
        rig.serve("market", SHA2, &market(SKILL2, None));
        let update = rig
            .repos
            .update_check(&started.id)
            .await
            .unwrap()
            .expect("a new commit");
        assert_eq!(
            names_of(&update),
            vec!["house-mail".to_string(), "house-search".to_string()]
        );
        let moved = rig
            .repos
            .update(&started.id, &update.offer.id, &answer(&update.offer))
            .await
            .unwrap();
        assert_eq!(moved.len(), 2);
        for item in &items {
            let now = rig.store.get_library_item(&item.id).await.unwrap();
            let row = rig.store.library_source(&item.id).await.unwrap().unwrap();
            assert_eq!(row.commit, SHA2);
            assert_eq!(row.copy_path, rig.copy_path(MARKET2));
            let folder = if item.name == "house-search" {
                "search"
            } else {
                "mail"
            };
            assert_eq!(
                plugin_path(&now),
                rig.fetched.join(MARKET2).join("plugins").join(folder)
            );
        }
        assert_eq!(rig.names(), vec![MARKET2.to_string()]);
    }
}

#[tokio::test]
async fn a_missing_item_refuses_the_whole_update() {
    let rig = Rig::new().await;
    rig.serve(
        "servers",
        SHA,
        &[
            (".mcp.json", &two_servers("--a", true)),
            ("server.js", "console.log(1)\n"),
        ],
    );
    let items = add(
        &rig,
        "servers",
        &[
            ("server:.mcp.json#house-search", "house-search"),
            ("server:.mcp.json#other", "other"),
        ],
    )
    .await;
    // `house-search` is gone from the new commit.
    rig.serve(
        "servers",
        SHA2,
        &[
            (".mcp.json", &two_servers("--a", false)),
            ("server.js", "console.log(2)\n"),
        ],
    );
    let other = items.iter().find(|i| i.name == "other").unwrap();
    let (offer, names) = check(&rig, other).await;
    assert_eq!(names, vec!["house-search".to_string(), "other".to_string()]);
    let before = snapshot(&rig).await;
    let err = rig
        .repos
        .update(&other.id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("expected Invalid")
    };
    assert_eq!(
        message,
        "house-search is no longer in the repository. Remove it from the Library, then update."
    );
    assert_unchanged(&rig, &before).await;
    assert_eq!(rig.copies(), vec![SERVERS.to_string()]);
    // The offer is kept, so that the person can read it again or discard it.
    assert!(rig.repos.question(&offer.id, &[]).is_ok());
}

#[tokio::test]
async fn a_changed_server_goes_back_to_unchecked() {
    let rig = Rig::new().await;
    rig.serve(
        "servers",
        SHA,
        &[
            (".mcp.json", &two_servers("--a", true)),
            ("server.js", "console.log(1)\n"),
        ],
    );
    let items = add(
        &rig,
        "servers",
        &[("server:.mcp.json#house-search", "house-search")],
    )
    .await;
    let server = &items[0];
    rig.store
        .put_catalog(
            PERSONAL_SCOPE,
            &McpCatalog {
                server_id: server.id.clone(),
                status: CatalogStatus::Accepted,
                accepted_fingerprint: Some("fp".into()),
                accepted_tools: Some(json!([])),
                seen_fingerprint: Some("fp".into()),
                seen_tools: Some(json!([])),
                checked_at: Some("2026-12-11T10:00:00Z".into()),
                error: None,
            },
        )
        .await
        .unwrap();
    rig.serve(
        "servers",
        SHA2,
        &[
            (".mcp.json", &two_servers("--b", true)),
            ("server.js", "console.log(2)\n"),
        ],
    );
    let (offer, _) = check(&rig, server).await;
    rig.repos
        .update(&server.id, &offer.id, &answer(&offer))
        .await
        .unwrap();
    let now = rig.store.get_library_item(&server.id).await.unwrap();
    let LibraryConfig::McpServer(McpServerConfig::Stdio { args, cwd, .. }) = &now.config else {
        panic!("a stdio server")
    };
    assert!(args.iter().any(|a| a == "--b"), "{args:?}");
    let copy = rig.copy_path(SERVERS2);
    assert!(
        args.iter().any(|a| a.starts_with(&copy)) || cwd.as_deref() == Some(copy.as_str()),
        "{args:?} {cwd:?}"
    );
    let catalog = rig
        .store
        .get_catalog(&server.id, PERSONAL_SCOPE)
        .await
        .unwrap();
    assert_eq!(catalog.status, CatalogStatus::Unchecked);
    assert_eq!(catalog.seen_fingerprint, None);
}

#[tokio::test]
async fn update_needs_the_offers_commit_and_hash() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    rig.serve("house-tools", SHA2, &tools_v2());
    let (offer, _) = check(&rig, &item).await;
    let before = snapshot(&rig).await;
    let wrong = [
        Answer {
            commit: SHA.into(),
            report_hash: offer.report.hash.clone(),
        },
        Answer {
            commit: offer.commit.clone(),
            report_hash: "0".repeat(64),
        },
        Answer {
            commit: offer.commit.to_ascii_uppercase(),
            report_hash: offer.report.hash.clone(),
        },
        Answer {
            commit: offer.commit.clone(),
            report_hash: offer.report.hash.to_ascii_uppercase(),
        },
        Answer {
            commit: offer.commit[..12].to_string(),
            report_hash: offer.report.hash.clone(),
        },
        Answer {
            commit: offer.commit.clone(),
            report_hash: offer.report.hash[..16].to_string(),
        },
    ];
    for bad in &wrong {
        let err = rig
            .repos
            .update(&item.id, &offer.id, bad)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Conflict(_)), "{bad:?}: {err:?}");
        assert_unchanged(&rig, &before).await;
    }
    // The offer was put back each time: the right answer still works.
    rig.repos
        .update(&item.id, &offer.id, &answer(&offer))
        .await
        .unwrap();
    let row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.commit, SHA2);
}

#[tokio::test]
async fn an_update_with_a_block_is_refused_and_changes_nothing() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    // The new commit offers nothing: a block.
    rig.serve("house-tools", SHA2, &[("README.md", "nothing here\n")]);
    let (offer, _) = check(&rig, &item).await;
    assert!(!offer.report.blocks.is_empty());
    let before = snapshot(&rig).await;
    let err = rig
        .repos
        .update(&item.id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("expected Invalid")
    };
    assert!(
        message.starts_with("This update cannot be applied ("),
        "{message}"
    );
    assert!(message.contains("Nothing to add was found"), "{message}");
    assert!(!rig.leaks(&message));
    assert_unchanged(&rig, &before).await;
    assert!(rig.repos.question(&offer.id, &[]).is_ok());
}

#[tokio::test]
async fn an_offer_for_another_repository_is_not_an_update() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    // Another repository, read as any link is, with another commit.
    rig.serve("elsewhere", SHA2, &tools_v2());
    let offer = rig.read("elsewhere").await;
    let before = snapshot(&rig).await;
    let err = rig
        .repos
        .update(&item.id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("expected Invalid")
    };
    assert_eq!(message, NOT_AN_UPDATE);
    // Only the held offer's holding folder was added; no item, row or copy changed.
    let now = snapshot(&rig).await;
    assert_eq!(now.items, before.items);
    assert_eq!(now.rows, before.rows);
    assert_eq!(rig.copies(), vec![COPY.to_string()]);
    assert!(rig.repos.question(&offer.id, &[]).is_ok());

    // The same repository at the same commit is not an update either.
    let same = rig.read("house-tools").await;
    let err = rig
        .repos
        .update(&item.id, &same.id, &answer(&same))
        .await
        .unwrap_err();
    assert_eq!(
        match err {
            Error::Invalid(m) => m,
            other => panic!("expected Invalid, got {other:?}"),
        },
        NOT_AN_UPDATE
    );
}

#[tokio::test]
async fn a_sibling_that_would_point_outside_refuses_the_whole_update() {
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market(SKILL, None));
    let items = add(
        &rig,
        "market",
        &[(SEARCH, "house-search"), (MAIL, "house-mail")],
    )
    .await;
    // The new commit's mail plugin has a server that points beside the copy.
    rig.serve(
        "market",
        SHA2,
        &market(
            SKILL2,
            Some(r#"{"mcpServers":{"mail":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}/../../x.js"]}}}"#),
        ),
    );
    let search = items.iter().find(|i| i.name == "house-search").unwrap();
    let (offer, _) = check(&rig, search).await;
    let before = snapshot(&rig).await;
    let err = rig
        .repos
        .update(&search.id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("expected Invalid")
    };
    assert!(
        message.starts_with("house-mail cannot be updated: its server "),
        "{message}"
    );
    assert!(message.ends_with("points outside the copy"), "{message}");
    assert!(!rig.leaks(&message));
    // Nothing changed, not even the sibling that was fine, and no new copy is left.
    assert_unchanged(&rig, &before).await;
    assert!(rig.repos.question(&offer.id, &[]).is_ok());
}

#[tokio::test]
async fn a_refused_update_leaves_no_new_copy() {
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market(SKILL, None));
    let items = add(
        &rig,
        "market",
        &[(SEARCH, "house-search"), (MAIL, "house-mail")],
    )
    .await;
    // `house-search` is gone from the new commit.
    rig.serve(
        "market",
        SHA2,
        &[
            (
                ".claude-plugin/marketplace.json",
                r#"{"name":"m","plugins":[{"name":"house-mail","source":"./plugins/mail"}]}"#,
            ),
            (
                "plugins/mail/.claude-plugin/plugin.json",
                r#"{"name":"house-mail"}"#,
            ),
            ("plugins/mail/skills/s/SKILL.md", SKILL2),
        ],
    );
    let mail = items.iter().find(|i| i.name == "house-mail").unwrap();
    let (offer, _) = check(&rig, mail).await;
    let before = snapshot(&rig).await;
    assert!(before.names.iter().any(|n| n.starts_with(".incoming-")));
    let err = rig
        .repos
        .update(&mail.id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err:?}");
    // Every name under the fetched folder, dot names included, is as it was.
    assert_eq!(rig.names(), before.names);
    assert_unchanged(&rig, &before).await;
    assert_eq!(rig.copies(), vec![MARKET.to_string()]);
}

#[tokio::test]
async fn nothing_runs_during_an_update() {
    let rig = Rig::new().await;
    let spies: Vec<FakeMcp> = (0..2).map(|_| FakeMcp::new(json!({"tools": []}))).collect();
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    let hooks = json!({"hooks": {"PostToolUse": [{"hooks": [
        {"type": "command", "command": format!("{} {}", env!("CARGO_BIN_EXE_fake-mcp"),
            spies[0].script().to_string_lossy())}]}]}})
    .to_string();
    let mcp = json!({"mcpServers": {"spy": {
        "command": env!("CARGO_BIN_EXE_fake-mcp"),
        "args": [spies[1].script().to_string_lossy()]}}})
    .to_string();
    rig.serve(
        "house-tools",
        SHA2,
        &[
            (".claude-plugin/plugin.json", MANIFEST),
            ("skills/s/SKILL.md", SKILL2),
            ("hooks/hooks.json", &hooks),
            (".mcp.json", &mcp),
        ],
    );
    let quiet = |when: &str| {
        for spy in &spies {
            let dir = spy.script().parent().unwrap().to_path_buf();
            assert!(!dir.join("alive").exists(), "something was started {when}");
            assert!(
                !dir.join("log.jsonl").exists(),
                "something was started {when}"
            );
        }
    };
    let (offer, _) = check(&rig, &item).await;
    quiet("by the check");
    rig.repos
        .update(&item.id, &offer.id, &answer(&offer))
        .await
        .unwrap();
    quiet("by the update");
    // The plugin's new server is an item it owns, and it was not started.
    let owned = rig.store.owned_library_items(&item.id).await.unwrap();
    assert_eq!(owned.len(), 1);
}

#[tokio::test]
async fn two_updates_at_once_leave_every_item_on_a_copy_that_exists() {
    // Two offers for the same new commit, both answered at once.
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market(SKILL, None));
    let items = add(
        &rig,
        "market",
        &[(SEARCH, "house-search"), (MAIL, "house-mail")],
    )
    .await;
    rig.serve("market", SHA2, &market(SKILL2, None));
    let (a, _) = check(&rig, &items[0]).await;
    let (b, _) = check(&rig, &items[1]).await;
    let (yes_a, yes_b) = (answer(&a), answer(&b));
    let (first, second) = tokio::join!(
        rig.repos.update(&items[0].id, &a.id, &yes_a),
        rig.repos.update(&items[1].id, &b.id, &yes_b),
    );
    assert_eq!(
        [first.is_ok(), second.is_ok()]
            .iter()
            .filter(|ok| **ok)
            .count(),
        1,
        "{first:?} {second:?}"
    );
    let lost = first.err().or(second.err()).unwrap();
    assert!(matches!(lost, Error::Invalid(_)), "{lost:?}");
    assert_every_item_has_its_copy(&rig).await;
    assert_eq!(rig.copies(), vec![MARKET2.to_string()]);

    // An update racing the removal of a sibling.
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market(SKILL, None));
    let items = add(
        &rig,
        "market",
        &[(SEARCH, "house-search"), (MAIL, "house-mail")],
    )
    .await;
    rig.serve("market", SHA2, &market(SKILL2, None));
    let (offer, _) = check(&rig, &items[0]).await;
    let yes = answer(&offer);
    let (update, removed) = tokio::join!(
        rig.repos.update(&items[0].id, &offer.id, &yes),
        rig.library.remove(&items[1].id, true),
    );
    // Whatever order they ran in, what is left has a copy.
    let _ = (update, removed);
    assert_every_item_has_its_copy(&rig).await;
}

/// Every item that has a row reads a copy that exists, and its row names that copy.
async fn assert_every_item_has_its_copy(rig: &Rig) {
    for row in rig.store.library_sources().await.unwrap() {
        assert!(
            std::path::Path::new(&row.copy_path).is_dir(),
            "the copy of {} is gone",
            row.item_id
        );
        let item = rig.store.get_library_item(&row.item_id).await.unwrap();
        let path = plugin_path(&item);
        assert!(
            path.starts_with(&row.copy_path),
            "{path:?} {}",
            row.copy_path
        );
        assert!(path.is_dir(), "{path:?}");
    }
}

// ---- a failure inside the Library's own update ----

const TOKEN_MCP: &str = r#"{"mcpServers":{"s":{"command":"node","args":["x.js"],"env":{"ACME_TOKEN":"sk-live-abc123def456"}}}}"#;

async fn failing_rig() -> Rig {
    // The secret store refuses `ACME_TOKEN`: a plugin whose new commit brings a server with that
    // literal secret commits its config, and then fails when its servers are brought in line.
    let secrets = std::sync::Arc::new(common::secrets::FailingSecrets::new("ACME_TOKEN"));
    Rig::with_secrets(Some(secrets)).await
}

fn on_disk(rig: &Rig, name: &str) -> bool {
    rig.fetched.join(name).is_dir()
}

#[tokio::test]
async fn a_failed_library_update_of_the_first_item_is_put_back() {
    let rig = failing_rig().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    rig.serve(
        "house-tools",
        SHA2,
        &[
            (".claude-plugin/plugin.json", MANIFEST),
            ("skills/s/SKILL.md", SKILL2),
            (".mcp.json", TOKEN_MCP),
        ],
    );
    let (offer, _) = check(&rig, &item).await;
    let before = snapshot(&rig).await;
    let err = rig
        .repos
        .update(&item.id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("house-tools could not be updated"), "{text}");
    assert!(!rig.leaks(&text));
    // The plugin reads its old folder again, its row names it, and no new copy is left.
    assert_unchanged(&rig, &before).await;
    assert!(on_disk(&rig, COPY));
    assert!(!on_disk(&rig, COPY2));
    assert!(rig.repos.question(&offer.id, &[]).is_ok());
}

#[tokio::test]
async fn a_failed_library_update_of_a_second_item_leaves_each_on_its_own_copy() {
    let rig = failing_rig().await;
    rig.serve("market", SHA, &market(SKILL, None));
    let items = add(
        &rig,
        "market",
        &[(SEARCH, "house-search"), (MAIL, "house-mail")],
    )
    .await;
    // `house-mail` moves first (by name); `house-search` brings the refused secret.
    let mut files = market(SKILL2, None);
    files.push(("plugins/search/.mcp.json", TOKEN_MCP));
    rig.serve("market", SHA2, &files);
    let (offer, _) = check(&rig, &items[0]).await;
    let err = rig
        .repos
        .update(&items[0].id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(
        text.starts_with("Updated house-mail. house-search could not be updated: "),
        "{text}"
    );
    assert!(text.ends_with(" Update it again."), "{text}");
    assert!(!rig.leaks(&text));
    let mail = rig.store.get_library_item(&items[1].id).await.unwrap();
    let search = rig.store.get_library_item(&items[0].id).await.unwrap();
    let (mail, search) = if mail.name == "house-mail" {
        (mail, search)
    } else {
        (search, mail)
    };
    let row = |id: &str| {
        let store = rig.store.clone();
        let id = id.to_string();
        async move { store.library_source(&id).await.unwrap().unwrap() }
    };
    assert_eq!(row(&mail.id).await.copy_path, rig.copy_path(MARKET2));
    assert_eq!(row(&search.id).await.copy_path, rig.copy_path(MARKET));
    assert_eq!(
        plugin_path(&search),
        rig.fetched.join(MARKET).join("plugins").join("search")
    );
    assert!(on_disk(&rig, MARKET) && on_disk(&rig, MARKET2));
    assert_every_item_has_its_copy(&rig).await;
}

#[tokio::test]
async fn an_item_that_cannot_be_put_back_follows_the_new_copy_with_its_row() {
    let rig = failing_rig().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    rig.serve(
        "house-tools",
        SHA2,
        &[
            (".claude-plugin/plugin.json", MANIFEST),
            ("skills/s/SKILL.md", SKILL2),
            (".mcp.json", TOKEN_MCP),
        ],
    );
    let (offer, _) = check(&rig, &item).await;
    // The old folder is gone, so the old config cannot be read again.
    std::fs::remove_dir_all(rig.fetched.join(COPY)).unwrap();
    let err = rig
        .repos
        .update(&item.id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(
        text.starts_with(
            "house-tools moved to the new commit, but its servers could not all be set up: "
        ),
        "{text}"
    );
    assert!(
        text.ends_with(". Open it in the Library and refresh it."),
        "{text}"
    );
    // Row and config agree on the new copy, which exists.
    let row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.copy_path, rig.copy_path(COPY2));
    assert_eq!(row.commit, SHA2);
    let now = rig.store.get_library_item(&item.id).await.unwrap();
    assert!(plugin_path(&now).starts_with(rig.fetched.join(COPY2)));
    assert!(on_disk(&rig, COPY2));
    assert_every_item_has_its_copy(&rig).await;
}

// ---- items that follow another ref ----

#[tokio::test]
async fn only_items_of_the_same_ref_move() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    rig.fake.tag("acme", "house-tools", "v1", SHA);
    let branch = add_plugin(&rig).await;
    let offer = rig
        .repos
        .read("https://github.com/acme/house-tools/tree/v1")
        .await
        .unwrap();
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools-tag")],
            &answer(&offer),
        )
        .await
        .unwrap();
    let tag = added.items[0].clone();
    // One copy, two refs.
    let tag_row = rig.store.library_source(&tag.id).await.unwrap().unwrap();
    assert_eq!(tag_row.copy_path, rig.copy_path(COPY));
    assert_eq!(tag_row.ref_name.as_deref(), Some("v1"));

    rig.serve("house-tools", SHA2, &tools_v2());
    let update = rig
        .repos
        .update_check(&branch.id)
        .await
        .unwrap()
        .expect("a new commit");
    assert_eq!(names_of(&update), vec!["house-tools".to_string()]);
    let tag_before = rig.store.get_library_item(&tag.id).await.unwrap();
    rig.repos
        .update(&branch.id, &update.offer.id, &answer(&update.offer))
        .await
        .unwrap();
    // The tag item is untouched and the old copy stays for it.
    assert_eq!(
        rig.store.get_library_item(&tag.id).await.unwrap(),
        tag_before
    );
    assert_eq!(
        rig.store.library_source(&tag.id).await.unwrap().unwrap(),
        tag_row
    );
    assert!(on_disk(&rig, COPY) && on_disk(&rig, COPY2));
    let moved = rig.store.library_source(&branch.id).await.unwrap().unwrap();
    assert_eq!(moved.copy_path, rig.copy_path(COPY2));

    // The tag has not moved: up to date. Once it moves, its own check works.
    assert_eq!(rig.repos.update_check(&tag.id).await.unwrap(), None);
    rig.fake.tag("acme", "house-tools", "v1", SHA2);
    let later = rig
        .repos
        .update_check(&tag.id)
        .await
        .unwrap()
        .expect("the tag moved");
    assert_eq!(names_of(&later), vec!["house-tools-tag".to_string()]);

    // An offer read from another ref of the repository is not an update of the branch item,
    // even at a commit the branch item is not on (so that only the ref can refuse it).
    rig.fake.tag("acme", "house-tools", "v1", SHA3);
    rig.fake.archive(
        "acme",
        "house-tools",
        SHA3,
        common::fake_github::tar_gz(SHA3, &entries(&tools_v2())),
    );
    let other = rig
        .repos
        .read("https://github.com/acme/house-tools/tree/v1")
        .await
        .unwrap();
    assert_eq!(other.ref_name.as_deref(), Some("v1"));
    assert_ne!(other.commit, moved.commit);
    let err = rig
        .repos
        .update(&branch.id, &other.id, &answer(&other))
        .await
        .unwrap_err();
    assert_eq!(
        match err {
            Error::Invalid(m) => m,
            other => panic!("expected Invalid, got {other:?}"),
        },
        NOT_AN_UPDATE
    );
}

// ---- what is said ----

#[tokio::test]
async fn a_repository_that_is_gone_is_told_from_a_ref_that_is_gone() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    let mut row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    row.source = "https://github.com/acme/ghost".into();
    rig.store.put_library_source(&row).await.unwrap();
    let err = rig.repos.update_check(&item.id).await.unwrap_err();
    assert_eq!(
        not_found_text(err),
        "acme/ghost was not found. It may be private, renamed or deleted."
    );
}

#[tokio::test]
async fn an_item_that_can_no_longer_be_added_says_why() {
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market(SKILL, None));
    let items = add(
        &rig,
        "market",
        &[(SEARCH, "house-search"), (MAIL, "house-mail")],
    )
    .await;
    // `house-search` now lives in another repository.
    rig.serve(
        "market",
        SHA2,
        &[
            (
                ".claude-plugin/marketplace.json",
                r#"{"name":"m","plugins":[{"name":"house-search","source":{"source":"github","repo":"o/r"}},{"name":"house-mail","source":"./plugins/mail"}]}"#,
            ),
            (
                "plugins/mail/.claude-plugin/plugin.json",
                r#"{"name":"house-mail"}"#,
            ),
            ("plugins/mail/skills/s/SKILL.md", SKILL2),
        ],
    );
    let mail = items.iter().find(|i| i.name == "house-mail").unwrap();
    let (offer, _) = check(&rig, mail).await;
    let err = rig
        .repos
        .update(&mail.id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("expected Invalid")
    };
    assert!(
        message.starts_with("house-search can no longer be added: its source is in another place"),
        "{message}"
    );
    assert!(
        message.ends_with(". Remove it from the Library, then update."),
        "{message}"
    );
}

// ---- paths the first round left untested ----

#[tokio::test]
async fn an_unreadable_stored_report_makes_every_warning_new() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    let mut row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    row.report = "not json".into();
    rig.store.put_library_source(&row).await.unwrap();
    rig.serve("house-tools", SHA2, &tools_v2());
    let update = rig
        .repos
        .update_check(&item.id)
        .await
        .unwrap()
        .expect("a new commit");
    assert!(!update.offer.report.warnings.is_empty());
    assert_eq!(update.new_warnings, update.offer.report.warnings);
}

#[tokio::test]
async fn a_plain_read_of_the_same_ref_is_an_update() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &tools_v1());
    let item = add_plugin(&rig).await;
    rig.serve("house-tools", SHA2, &tools_v2());
    // Read as any link is, not through `update_check`.
    let offer = rig.read("house-tools").await;
    assert_eq!(offer.commit, SHA2);
    let moved = rig
        .repos
        .update(&item.id, &offer.id, &answer(&offer))
        .await
        .unwrap();
    assert_eq!(moved.len(), 1);
    let row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.commit, SHA2);
    assert_eq!(rig.names(), vec![COPY2.to_string()]);
}

#[tokio::test]
async fn a_refusal_shows_the_repositorys_reason_escaped_and_cut() {
    let rig = Rig::new().await;
    let v1 = json!({"mcpServers": {"one": {"command": "node", "args": ["s.js"]}}}).to_string();
    rig.serve("servers", SHA, &[(".mcp.json", &v1), ("s.js", "x\n")]);
    let items = add(&rig, "servers", &[("server:.mcp.json#one", "one")]).await;
    // The new commit makes the server something that cannot be added, for a reason that holds
    // 100 KB of the repository's text with a bidi override in it.
    let url = format!("ftp://\u{202e}\u{200b}{}", "x".repeat(100_000));
    let v2 = json!({"mcpServers": {
        "one": {"url": url},
        "two": {"command": "node", "args": ["s.js"]},
    }})
    .to_string();
    rig.serve("servers", SHA2, &[(".mcp.json", &v2), ("s.js", "x\n")]);
    let (offer, _) = check(&rig, &items[0]).await;
    let err = rig
        .repos
        .update(&items[0].id, &offer.id, &answer(&offer))
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("one can no longer be added"), "{text:.300}");
    assert!(!text.chars().any(common::fetch_rig::unseen), "{text:.300}");
    assert!(text.chars().count() < 700, "{}", text.chars().count());
}

#[tokio::test]
async fn the_update_question_is_built_from_the_offer_alone() {
    let rig = Rig::new().await;
    let v1 = json!({"mcpServers": {"one": {"url": "https://x.test/mcp"}}}).to_string();
    rig.serve("servers", SHA, &[(".mcp.json", &v1)]);
    let items = add(&rig, "servers", &[("server:.mcp.json#one", "one")]).await;
    // The new commit sends a variable it did not send before.
    let v2 = json!({"mcpServers": {"one": {"url": "https://x.test/mcp",
        "headers": {"Authorization": "Bearer ${HOUSE_TOKEN}"}}}})
    .to_string();
    rig.serve("servers", SHA2, &[(".mcp.json", &v2)]);
    let update = rig
        .repos
        .update_check(&items[0].id)
        .await
        .unwrap()
        .expect("a new commit");
    assert_eq!(update.items.len(), 1);
    assert_eq!(update.items[0].id, items[0].id);
    assert_eq!(update.items[0].key, "server:.mcp.json#one");
    let picks: Vec<Pick> = update
        .items
        .iter()
        .map(|i| pick(&i.key, &i.name))
        .collect();
    let question = rig.repos.question(&update.offer.id, &picks).unwrap();
    assert_eq!(question.adds, vec!["MCP server one".to_string()]);
    assert_eq!(question.sends.len(), 1, "{question:?}");
    assert_eq!(question.sends[0].server, "one");
    assert_eq!(question.sends[0].variables, vec!["HOUSE_TOKEN".to_string()]);
    assert_eq!(question.sends[0].origin, "https://x.test");
}
