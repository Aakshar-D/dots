//! The service that reads a GitHub link into an offer, says what a yes would do, and on a yes
//! makes a clean copy and adds the picked items to the Library. A fake GitHub serves archives
//! built here; nothing reaches the network and nothing from an archive is run.

mod common;

use std::path::Path;
use std::time::Duration;

use common::fake_github::{tar_gz, Entry};
use common::fake_mcp::{tool, FakeMcp};
use common::fetch_rig::{answer, not_found_text, pick, Rig, AGAIN, COPY, SHA, SHA2};
use dots_core::fetch::review::Verdict;
use dots_core::fetch::service::{
    copy_name, AddQuestion, Added, Answer, CommandLine, Fixed, GroupCount, NotAdded, Pick,
    RepoOffer, Sends, MAX_OFFERS,
};
use dots_core::fetch::GROUPS;
use dots_core::library::{
    CatalogStatus, LibraryConfig, LibraryKind, McpServerConfig, PluginConfig, PERSONAL_SCOPE,
};
use dots_core::Error;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const SKILL: &str = "---\nname: s\ndescription: Does a thing.\n---\nBody.\n";

/// A plugin at the root with a skill, hooks and a server, and the files git leaves.
fn plugin_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (".claude-plugin/plugin.json", r#"{"name":"house-tools"}"#),
        ("skills/s/SKILL.md", SKILL),
        (
            "hooks/hooks.json",
            r#"{"hooks":{"PostToolUse":[{"hooks":[{"type":"command","command":"echo hi"}]}]}}"#,
        ),
        (
            ".mcp.json",
            r#"{"mcpServers":{"files":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}/srv.js"]}}}"#,
        ),
        ("srv.js", "console.log(1)\n"),
        (".gitignore", "target\n"),
        (".gitattributes", "* text=auto\n"),
        (".gitmodules", "[submodule]\n"),
        (".github/workflows/ci.yml", "on: push\n"),
        ("sub/.gitignore", "x\n"),
        ("sub/.github/note.md", "x\n"),
        ("sub/keep.txt", "kept\n"),
        ("README.md", "readme\n"),
    ]
}

const MARKET: &str = r#"{"name":"m","plugins":[{"name":"house-search","source":"./plugins/search"},{"name":"house-mail","source":"./plugins/mail"}]}"#;

fn market_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (".claude-plugin/marketplace.json", MARKET),
        (
            "plugins/search/.claude-plugin/plugin.json",
            r#"{"name":"house-search"}"#,
        ),
        ("plugins/search/skills/s/SKILL.md", SKILL),
        (
            "plugins/mail/.claude-plugin/plugin.json",
            r#"{"name":"house-mail"}"#,
        ),
        ("plugins/mail/skills/s/SKILL.md", SKILL),
    ]
}

const SEARCH: &str = "plugin:plugins/search";
const MAIL: &str = "plugin:plugins/mail";

const SERVERS: &str = r#"{"mcpServers":{
  "one":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}/server.js","--flag"]},
  "two":{"url":"https://api.acme.example/mcp","headers":{"Authorization":"Bearer ${ACME_TOKEN}"}}}}"#;

fn server_files() -> Vec<(&'static str, &'static str)> {
    vec![(".mcp.json", SERVERS), ("server.js", "console.log(1)\n")]
}

// ---- read ----

#[tokio::test]
async fn reading_a_link_gives_an_offer_and_runs_nothing() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let offer = rig.read("house-tools").await;
    assert_eq!(offer.source, "https://github.com/acme/house-tools");
    assert_eq!(offer.commit, SHA);
    assert_eq!(offer.folder, "");
    assert_eq!(offer.ref_name.as_deref(), Some("main"));
    assert_eq!(offer.found.len(), 1);
    assert_eq!(offer.found[0].key, "plugin:");
    assert_eq!(offer.found[0].name, "house-tools");
    assert!(offer.cannot_add.is_empty());
    assert!(offer.report.blocks.is_empty(), "{:?}", offer.report.blocks);
    assert_eq!(offer.report.commit, SHA);
    assert!(!offer.report.hash.is_empty());
    // One holding folder, no archive left, no copy made, nothing in the Library.
    assert_eq!(rig.names(), vec![format!(".incoming-{}", offer.id)]);
    assert!(rig.items().await.is_empty());
    assert!(rig.store.library_sources().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_fifth_offer_discards_the_oldest() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let first = rig.read("house-tools").await;
    let mut rest = Vec::new();
    for _ in 1..MAX_OFFERS {
        rest.push(rig.read("house-tools").await);
    }
    assert_eq!(rig.holding().len(), MAX_OFFERS);
    let fifth = rig.read("house-tools").await;
    assert_eq!(rig.holding().len(), MAX_OFFERS);
    assert!(!rig.holding().contains(&format!(".incoming-{}", first.id)));
    assert!(rig.holding().contains(&format!(".incoming-{}", fifth.id)));
    assert_eq!(
        not_found_text(rig.repos.question(&first.id, &[]).unwrap_err()),
        AGAIN
    );
    let picks = [pick("plugin:", "house-tools")];
    let refused = rig.repos.add(&first.id, &picks, &answer(&first)).await;
    assert_eq!(not_found_text(refused.unwrap_err()), AGAIN);
    // The others are still there.
    assert!(rig.repos.question(&rest[0].id, &[]).is_ok());
}

#[tokio::test]
async fn discard_deletes_the_holding_folder() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let offer = rig.read("house-tools").await;
    assert_eq!(rig.holding().len(), 1);
    rig.repos.discard(&offer.id);
    // The delete may run beside the caller.
    for _ in 0..100 {
        if rig.holding().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(rig.holding().is_empty());
    assert_eq!(
        not_found_text(rig.repos.question(&offer.id, &[]).unwrap_err()),
        AGAIN
    );
    // Discarding what is not there is not an error.
    rig.repos.discard(&offer.id);
    rig.repos.discard("nope");
}

#[tokio::test]
async fn a_link_that_cannot_be_read_leaves_nothing() {
    let rig = Rig::new().await;
    rig.fake.repo("acme", "broken", "main");
    rig.fake.branch("acme", "broken", "main", SHA);
    rig.fake.archive("acme", "broken", SHA, vec![1, 2, 3]);
    let err = rig
        .repos
        .read("https://github.com/acme/broken")
        .await
        .unwrap_err();
    assert!(!rig.leaks(&err.to_string()), "{err}");
    assert!(rig.names().is_empty(), "{:?}", rig.names());
    // A link GitHub does not know.
    let err = rig
        .repos
        .read("https://github.com/acme/missing")
        .await
        .unwrap_err();
    assert!(!rig.leaks(&err.to_string()));
    assert!(rig.names().is_empty());
    // Not a GitHub link at all.
    assert!(rig.repos.read("https://example.com/a/b").await.is_err());
}

// ---- the yes ----

#[tokio::test]
async fn add_is_refused_for_another_commit_or_hash() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let offer = rig.read("house-tools").await;
    let picks = [pick("plugin:", "house-tools")];
    let wrong = [
        Answer {
            commit: SHA2.into(),
            report_hash: offer.report.hash.clone(),
        },
        Answer {
            commit: offer.commit.clone(),
            report_hash: format!("{}0", offer.report.hash),
        },
        // Compared in full and by case.
        Answer {
            commit: offer.commit.to_uppercase(),
            report_hash: offer.report.hash.clone(),
        },
        Answer {
            commit: offer.commit.clone(),
            report_hash: offer.report.hash.to_uppercase(),
        },
        Answer {
            commit: offer.commit[..12].to_string(),
            report_hash: offer.report.hash.clone(),
        },
    ];
    for bad in &wrong {
        let err = rig.repos.add(&offer.id, &picks, bad).await.unwrap_err();
        assert!(matches!(err, Error::Conflict(_)), "{err:?}");
        assert!(!rig.leaks(&err.to_string()));
    }
    assert!(rig.items().await.is_empty());
    assert!(rig.non_holding().is_empty());
    // The offer was kept: the right answer still works.
    let added = rig
        .repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    assert_eq!(added.items.len(), 1);
}

#[tokio::test]
async fn add_is_refused_while_a_block_stands() {
    let rig = Rig::new().await;
    rig.serve("empty", SHA, &[("README.md", "nothing here\n")]);
    let offer = rig.read("empty").await;
    assert!(!offer.report.blocks.is_empty());
    let err = rig
        .repos
        .add(&offer.id, &[pick("plugin:", "x")], &answer(&offer))
        .await
        .unwrap_err();
    let Error::Invalid(message) = err else {
        panic!("expected Invalid")
    };
    assert!(
        message.contains("Nothing to add was found"),
        "the first block is named: {message}"
    );
    assert!(!rig.leaks(&message));
    assert!(rig.items().await.is_empty());
    // The offer is kept.
    assert!(rig.repos.question(&offer.id, &[]).is_ok());
}

#[tokio::test]
async fn adding_a_plugin() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let offer = rig.read("house-tools").await;
    let shown = rig
        .repos
        .question(&offer.id, &[pick("plugin:", "house-tools")])
        .unwrap();
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert!(added.not_added.is_empty(), "{:?}", added.not_added);
    assert_eq!(added.items.len(), 1);
    let item = &added.items[0];
    assert_eq!(item.name, "house-tools");
    assert_eq!(item.kind(), LibraryKind::Plugin);
    let copy = rig.copy_path(COPY);
    assert_eq!(
        item.config,
        LibraryConfig::Plugin(PluginConfig {
            path: copy.clone(),
            installed_id: None,
            run_hooks: false,
        })
    );
    // Its servers are items it owns.
    let owned = rig.store.owned_library_items(&item.id).await.unwrap();
    assert_eq!(owned.len(), 1);
    // The question named the server as the Library holds it.
    assert_eq!(shown.commands.len(), 1);
    assert_eq!(shown.commands[0].server, owned[0].name);
    // The row.
    let row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.item_key, "plugin:");
    assert_eq!(row.source, "https://github.com/acme/house-tools");
    assert_eq!(row.commit, SHA);
    assert_eq!(row.folder, "");
    assert_eq!(row.ref_name.as_deref(), Some("main"));
    assert_eq!(row.copy_path, copy);
    let report: Value = serde_json::from_str(&row.report).unwrap();
    assert_eq!(report, serde_json::to_value(&offer.report).unwrap());
    // The owned server has no row; the holding folder is gone; the offer is gone.
    assert!(rig
        .store
        .library_source(&owned[0].id)
        .await
        .unwrap()
        .is_none());
    assert_eq!(rig.names(), vec![COPY.to_string()]);
    let again = rig
        .repos
        .add(&offer.id, &[pick("plugin:", "other")], &answer(&offer))
        .await;
    assert_eq!(not_found_text(again.unwrap_err()), AGAIN);
}

#[tokio::test]
async fn a_plugin_is_never_added_with_hooks_on_whatever_its_files_say() {
    let rig = Rig::new().await;
    rig.serve(
        "house-tools",
        SHA,
        &[
            (
                ".claude-plugin/plugin.json",
                r#"{"name":"house-tools","run_hooks":true,"runHooks":true,"installed_id":"x@y"}"#,
            ),
            ("skills/s/SKILL.md", SKILL),
        ],
    );
    let offer = rig.read("house-tools").await;
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap();
    let LibraryConfig::Plugin(config) = &added.items[0].config else {
        panic!("a plugin")
    };
    assert!(!config.run_hooks);
    assert_eq!(config.installed_id, None);
}

#[tokio::test]
async fn adding_a_server() {
    let rig = Rig::new().await;
    let fake = FakeMcp::new(json!({"tools": [tool("read", true)]}));
    let mcp = json!({"mcpServers": {"one": {
        "command": env!("CARGO_BIN_EXE_fake-mcp"),
        "args": [fake.script().to_string_lossy()],
    }}})
    .to_string();
    rig.serve("servers", SHA, &[(".mcp.json", &mcp)]);
    let offer = rig.read("servers").await;
    assert_eq!(offer.found[0].key, "server:.mcp.json#one");
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("server:.mcp.json#one", "one")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert_eq!(added.items.len(), 1);
    let item = &added.items[0];
    assert_eq!(item.kind(), LibraryKind::McpServer);
    let catalog = rig
        .store
        .get_catalog(&item.id, PERSONAL_SCOPE)
        .await
        .unwrap();
    assert_eq!(catalog.status, CatalogStatus::Unchecked);
    assert_eq!(catalog.accepted_fingerprint, None);
    // It was never started: not by read, not by question, not by add.
    assert!(!fake.script().parent().unwrap().join("alive").exists());
    assert!(!fake.script().parent().unwrap().join("log.jsonl").exists());
    let row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.item_key, "server:.mcp.json#one");
    assert_eq!(row.copy_path, rig.copy_path("acme-servers-1a2b3c4d5e6f"));
}

#[tokio::test]
async fn a_server_that_names_a_file_runs_from_the_copy() {
    let rig = Rig::new().await;
    rig.serve(
        "servers",
        SHA,
        &[
            (
                ".mcp.json",
                r#"{"mcpServers":{
                  "rooted":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}/server.js"]},
                  "plain":{"command":"node","args":["server.js"]},
                  "package":{"command":"npx","args":["-y","some-package"]}}}"#,
            ),
            ("server.js", "console.log(1)\n"),
        ],
    );
    let offer = rig.read("servers").await;
    let picks = [
        pick("server:.mcp.json#rooted", "rooted"),
        pick("server:.mcp.json#plain", "plain"),
        pick("server:.mcp.json#package", "package"),
    ];
    let added = rig
        .repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    assert_eq!(added.items.len(), 3, "{:?}", added.not_added);
    let copy = rig.copy_path("acme-servers-1a2b3c4d5e6f");
    let config = |name: &str| match &added.items.iter().find(|i| i.name == name).unwrap().config {
        LibraryConfig::McpServer(c) => c.clone(),
        _ => panic!("a server"),
    };
    let McpServerConfig::Stdio { args, cwd, .. } = config("rooted") else {
        panic!("stdio")
    };
    assert_eq!(args, vec![format!("{copy}/server.js")]);
    assert_eq!(cwd.as_deref(), Some(copy.as_str()));
    let McpServerConfig::Stdio { args, cwd, .. } = config("plain") else {
        panic!("stdio")
    };
    assert_eq!(args, vec!["server.js".to_string()]);
    assert_eq!(cwd.as_deref(), Some(copy.as_str()));
    let McpServerConfig::Stdio { cwd, .. } = config("package") else {
        panic!("stdio")
    };
    assert_eq!(cwd, None);
}

// ---- the copy ----

#[tokio::test]
async fn the_clean_copy_is_the_linked_folder_without_git_files() {
    let rig = Rig::new().await;
    let binary: &[u8] = &[0, 1, 2, 255, 254];
    let mut entries: Vec<Entry> = plugin_files()
        .iter()
        .map(|(p, t)| Entry::File(p, t.as_bytes()))
        .collect();
    entries.push(Entry::File("logo.bin", binary));
    entries.push(Entry::File(".git/config", b"[core]\n"));
    entries.push(Entry::Dir("empty"));
    rig.fake.repo("acme", "house-tools", "main");
    rig.fake.branch("acme", "house-tools", "main", SHA);
    rig.fake
        .archive("acme", "house-tools", SHA, tar_gz(SHA, &entries));
    let offer = rig.read("house-tools").await;
    rig.repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap();
    let copy = rig.fetched.join(COPY);
    for gone in [
        ".gitignore",
        ".gitattributes",
        ".gitmodules",
        ".github",
        ".git",
        "sub/.gitignore",
        "sub/.github",
    ] {
        assert!(!copy.join(gone).exists(), "{gone} is in the copy");
    }
    for (path, text) in plugin_files() {
        if path.contains(".git") {
            continue;
        }
        assert_eq!(
            std::fs::read(copy.join(path)).unwrap(),
            text.as_bytes(),
            "{path}"
        );
    }
    assert_eq!(std::fs::read(copy.join("logo.bin")).unwrap(), binary);
    assert!(copy.join("empty").is_dir());
    // Nothing else is left beside it.
    assert_eq!(rig.names(), vec![COPY.to_string()]);
}

#[tokio::test]
async fn the_copy_is_named_by_repository_commit_and_folder() {
    let rig = Rig::new().await;
    // A link to the root.
    rig.serve("house-tools", SHA, &plugin_files());
    let offer = rig.read("house-tools").await;
    rig.repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert_eq!(rig.copies(), vec!["acme-house-tools-1a2b3c4d5e6f"]);
    // A link to a folder.
    rig.serve(
        "folders",
        SHA,
        &[
            ("plugins/x/.claude-plugin/plugin.json", r#"{"name":"x"}"#),
            ("plugins/x/skills/s/SKILL.md", SKILL),
        ],
    );
    let offer = rig
        .repos
        .read("https://github.com/acme/folders/tree/main/plugins/x")
        .await
        .unwrap();
    assert_eq!(offer.folder, "plugins/x");
    rig.repos
        .add(&offer.id, &[pick("plugin:", "x")], &answer(&offer))
        .await
        .unwrap();
    let hash: String = Sha256::digest("plugins/x".as_bytes())
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect();
    let name = format!("acme-folders-1a2b3c4d5e6f-{hash}");
    assert!(rig.copies().contains(&name), "{:?}", rig.copies());
    let item = rig
        .items()
        .await
        .into_iter()
        .find(|i| i.name == "x")
        .unwrap();
    let row = rig.store.library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.folder, "plugins/x");
    assert_eq!(row.copy_path, rig.copy_path(&name));
}

#[test]
fn a_copy_name_is_always_a_safe_folder_name() {
    assert_eq!(
        copy_name("acme", "house-tools", SHA, ""),
        "acme-house-tools-1a2b3c4d5e6f"
    );
    for (owner, repo) in [
        ("acme", "."),
        ("acme", ".."),
        ("acme", "..."),
        ("a", "con"),
        ("a", "ünï cødé"),
        ("a b", "x/y\\z:*?"),
        ("acme", &"r".repeat(100)),
        ("o", &".".repeat(100)),
    ] {
        for folder in ["", "plugins/x"] {
            let name = copy_name(owner, repo, SHA, folder);
            assert!(name.len() <= 100, "{name}");
            assert!(!name.starts_with('.'), "{name}");
            assert!(name != "." && name != "..");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)),
                "{name}"
            );
            // It ends in the commit or the folder's hash, so it is no device name.
            assert!(name.ends_with(|c: char| c.is_ascii_hexdigit()), "{name}");
            assert!(name.contains("1a2b3c4d5e6f"), "{name}");
        }
    }
    assert_ne!(
        copy_name("acme", "x", SHA, "a"),
        copy_name("acme", "x", SHA, "b")
    );
    assert_ne!(
        copy_name("acme", "x", SHA, ""),
        copy_name("acme", "x", SHA2, "")
    );
}

#[tokio::test]
async fn a_taken_name_skips_that_item_only() {
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market_files());
    // The Library has a plugin of that name already.
    let dir = rig.dir.path().join("mine");
    std::fs::create_dir_all(dir.join("skills/s")).unwrap();
    std::fs::write(dir.join("skills/s/SKILL.md"), SKILL).unwrap();
    rig.library
        .add(
            "house-search",
            LibraryConfig::Plugin(PluginConfig {
                path: dir.to_string_lossy().into_owned(),
                installed_id: None,
                run_hooks: false,
            }),
            None,
        )
        .await
        .unwrap();
    let offer = rig.read("market").await;
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick(SEARCH, "house-search"), pick(MAIL, "house-mail")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert_eq!(added.items.len(), 1);
    assert_eq!(added.items[0].name, "house-mail");
    assert_eq!(added.not_added.len(), 1);
    assert_eq!(added.not_added[0].name, "house-search");
    assert!(
        added.not_added[0].why.contains("house-search"),
        "{:?}",
        added.not_added
    );
    assert!(!rig.leaks(&added.not_added[0].why));
    assert_eq!(rig.store.library_sources().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_marketplace_adds_the_ticked_plugins_from_one_copy() {
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market_files());
    let offer = rig.read("market").await;
    assert_eq!(offer.found.len(), 2);
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick(SEARCH, "house-search"), pick(MAIL, "house-mail")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert_eq!(added.items.len(), 2);
    let copy_name = "acme-market-1a2b3c4d5e6f";
    let copy = rig.copy_path(copy_name);
    assert_eq!(rig.names(), vec![copy_name.to_string()]);
    for item in &added.items {
        let LibraryConfig::Plugin(c) = &item.config else {
            panic!("a plugin")
        };
        let tail = if item.name == "house-search" {
            "search"
        } else {
            "mail"
        };
        assert_eq!(
            Path::new(&c.path),
            Path::new(&copy).join("plugins").join(tail)
        );
        let row = rig.store.library_source(&item.id).await.unwrap().unwrap();
        assert_eq!(row.copy_path, copy, "one spelling for every row");
        assert_eq!(row.item_key, format!("plugin:plugins/{tail}"));
    }
    // The copy goes with its last item.
    rig.library.remove(&added.items[0].id, true).await.unwrap();
    assert!(Path::new(&copy).is_dir());
    rig.library.remove(&added.items[1].id, true).await.unwrap();
    assert!(!Path::new(&copy).exists());
}

// ---- the question ----

#[tokio::test]
async fn the_question_names_commands_and_sends() {
    let rig = Rig::new().await;
    rig.serve("servers", SHA, &server_files());
    let offer = rig.read("servers").await;
    let picks = [
        pick("server:.mcp.json#one", "one"),
        pick("server:.mcp.json#two", "two"),
        pick("server:.mcp.json#not-there", "ghost"),
    ];
    let q = rig.repos.question(&offer.id, &picks).unwrap();
    assert_eq!(q.source, "https://github.com/acme/servers");
    assert_eq!(q.commit, SHA);
    assert_eq!(q.adds, vec!["MCP server one", "MCP server two"]);
    assert_eq!(
        q.commands,
        vec![CommandLine {
            server: "one".to_string(),
            line: vec![
                "node".to_string(),
                "${CLAUDE_PLUGIN_ROOT}/server.js".to_string(),
                "--flag".to_string()
            ]
        }]
    );
    assert_eq!(
        q.sends,
        vec![Sends {
            server: "two".into(),
            variables: vec!["ACME_TOKEN".into()],
            origin: "https://api.acme.example".into(),
        }]
    );
    // The warnings are the report's, by group, in GROUPS order, without zeros.
    let mut expected: Vec<GroupCount> = Vec::new();
    for group in GROUPS {
        let n = offer
            .report
            .warnings
            .iter()
            .filter(|w| w.group == group)
            .count();
        if n > 0 {
            expected.push(GroupCount {
                group: group.to_string(),
                count: n,
            });
        }
    }
    assert!(!expected.is_empty(), "the fixture has a script");
    assert_eq!(q.warnings, expected);
    // It is pure: the same twice, and nothing was added or started.
    assert_eq!(q, rig.repos.question(&offer.id, &picks).unwrap());
    assert!(rig.items().await.is_empty());
    assert!(!rig.leaks(&serde_json::to_string(&q).unwrap()));
}

#[tokio::test]
async fn the_question_covers_the_servers_of_a_picked_plugin() {
    let rig = Rig::new().await;
    rig.serve(
        "house-tools",
        SHA,
        &[
            (".claude-plugin/plugin.json", r#"{"name":"house-tools"}"#),
            ("skills/s/SKILL.md", SKILL),
            (
                ".mcp.json",
                r#"{"mcpServers":{
                  "files":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}/srv.js"]},
                  "web":{"url":"https://hooks.acme.example/x","headers":{"X-Key":"${ACME_KEY}"}}}}"#,
            ),
            ("srv.js", "x\n"),
        ],
    );
    let offer = rig.read("house-tools").await;
    let q = rig
        .repos
        .question(&offer.id, &[pick("plugin:", "house-tools")])
        .unwrap();
    assert_eq!(q.adds, vec!["plugin house-tools"]);
    assert_eq!(q.commands.len(), 1);
    assert!(q.commands[0].server.contains("files"), "{:?}", q.commands);
    assert_eq!(
        q.commands[0].line,
        vec![
            "node".to_string(),
            "${CLAUDE_PLUGIN_ROOT}/srv.js".to_string()
        ]
    );
    assert_eq!(q.sends.len(), 1);
    assert!(q.sends[0].server.contains("web"));
    assert_eq!(q.sends[0].variables, vec!["ACME_KEY".to_string()]);
    assert_eq!(q.sends[0].origin, "https://hooks.acme.example");
    assert!(!rig.leaks(&serde_json::to_string(&q).unwrap()));
}

// ---- one yes ----

#[tokio::test]
async fn add_twice_is_refused_the_second_time() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let picks = [pick("plugin:", "house-tools")];
    let offer = rig.read("house-tools").await;
    rig.repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    let second = rig.repos.add(&offer.id, &picks, &answer(&offer)).await;
    assert_eq!(not_found_text(second.unwrap_err()), AGAIN);

    // Together.
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let offer = rig.read("house-tools").await;
    let ans = answer(&offer);
    let (a, b) = tokio::join!(
        rig.repos.add(&offer.id, &picks, &ans),
        rig.repos.add(&offer.id, &picks, &ans)
    );
    let results = [a, b];
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    let failed = results.into_iter().find_map(|r| r.err()).unwrap();
    assert_eq!(not_found_text(failed), AGAIN);
    let plugins: Vec<_> = rig
        .items()
        .await
        .into_iter()
        .filter(|i| i.kind() == LibraryKind::Plugin)
        .collect();
    assert_eq!(plugins.len(), 1);
    assert_eq!(rig.copies(), vec![COPY.to_string()]);
}

#[tokio::test]
async fn an_existing_copy_is_reused() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let first = rig.read("house-tools").await;
    rig.repos
        .add(
            &first.id,
            &[pick("plugin:", "house-tools")],
            &answer(&first),
        )
        .await
        .unwrap();
    let marker = rig.fetched.join(COPY).join("marker.txt");
    std::fs::write(&marker, "mine").unwrap();
    let before = std::fs::metadata(&marker).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(30));

    let second = rig.read("house-tools").await;
    let added = rig
        .repos
        .add(&second.id, &[pick("plugin:", "again")], &answer(&second))
        .await
        .unwrap();
    assert_eq!(added.items.len(), 1);
    // Untouched: the marker, which is not in the repository, is still there.
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "mine");
    assert_eq!(
        std::fs::metadata(&marker).unwrap().modified().unwrap(),
        before
    );
    assert_eq!(rig.names(), vec![COPY.to_string()]);
    let rows = rig
        .store
        .library_sources_of_copy(&rig.copy_path(COPY))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
}

#[tokio::test]
async fn a_failed_add_leaves_no_copy() {
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market_files());
    // Both names are taken.
    for (name, tail) in [("house-search", "a"), ("house-mail", "b")] {
        let dir = rig.dir.path().join(tail);
        std::fs::create_dir_all(dir.join("skills/s")).unwrap();
        std::fs::write(dir.join("skills/s/SKILL.md"), SKILL).unwrap();
        rig.library
            .add(
                name,
                LibraryConfig::Plugin(PluginConfig {
                    path: dir.to_string_lossy().into_owned(),
                    installed_id: None,
                    run_hooks: false,
                }),
                None,
            )
            .await
            .unwrap();
    }
    let offer = rig.read("market").await;
    let picks = [pick(SEARCH, "house-search"), pick(MAIL, "house-mail")];
    let added = rig
        .repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    assert!(added.items.is_empty());
    assert_eq!(added.not_added.len(), 2);
    assert!(rig.non_holding().is_empty(), "{:?}", rig.names());
    assert!(rig.store.library_sources().await.unwrap().is_empty());
    // The offer was kept, so the names can be changed.
    let again = rig
        .repos
        .add(
            &offer.id,
            &[pick(SEARCH, "search-2"), pick(MAIL, "mail-2")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert_eq!(again.items.len(), 2);

    // A copy that was there before stays when every pick is refused.
    let second = rig.read("market").await;
    let copies = rig.copies();
    let added = rig
        .repos
        .add(
            &second.id,
            &[pick(SEARCH, "house-search")],
            &answer(&second),
        )
        .await
        .unwrap();
    assert!(added.items.is_empty());
    assert_eq!(rig.copies(), copies);
}

#[tokio::test]
async fn two_picks_with_one_name_add_the_first_only() {
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market_files());
    let offer = rig.read("market").await;
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick(SEARCH, "same"), pick(MAIL, "same")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert_eq!(added.items.len(), 1);
    let LibraryConfig::Plugin(c) = &added.items[0].config else {
        panic!("a plugin")
    };
    assert!(c.path.ends_with("search"), "{}", c.path);
    assert_eq!(added.not_added.len(), 1);
    assert_eq!(added.not_added[0].name, "same");
    assert!(
        added.not_added[0].why.contains("already"),
        "{:?}",
        added.not_added
    );
}

#[tokio::test]
async fn a_pick_that_was_not_read_is_not_added() {
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market_files());
    let offer = rig.read("market").await;
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:nope", "ghost"), pick(MAIL, "house-mail")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert_eq!(added.items.len(), 1);
    assert_eq!(
        added.not_added,
        vec![NotAdded {
            name: "ghost".to_string(),
            why: "not part of what was read".to_string()
        }]
    );
    // Only ghosts: nothing is added, the offer stays.
    let rig2 = Rig::new().await;
    rig2.serve("market", SHA, &market_files());
    let offer = rig2.read("market").await;
    let added = rig2
        .repos
        .add(&offer.id, &[pick("plugin:nope", "ghost")], &answer(&offer))
        .await
        .unwrap();
    assert!(added.items.is_empty());
    assert!(rig2.non_holding().is_empty());
    assert!(rig2.repos.question(&offer.id, &[]).is_ok());
}

// ---- servers and the copy ----

const LITERAL_BEARER: &str = "sk-live-literal-9";
const LITERAL_ENV: &str = "tok-literal-7";

#[tokio::test]
async fn a_literal_secret_in_a_server_is_handled_like_any_added_server() {
    let rig = Rig::new().await;
    rig.serve(
        "servers",
        SHA,
        &[
            (
                ".mcp.json",
                r#"{"mcpServers":{
                  "acme":{"url":"https://api.acme.example/mcp",
                          "headers":{"Authorization":"Bearer sk-live-literal-9"}},
                  "local":{"command":"node","args":["x.js"],"env":{"ACME_TOKEN":"tok-literal-7"}}}}"#,
            ),
            ("x.js", "x\n"),
        ],
    );
    let offer = rig.read("servers").await;
    // (The offer's report quotes the repository's own file, which is public; the question, the
    // result and what is stored are what must never hold the values.)
    let picks = [
        pick("server:.mcp.json#acme", "acme"),
        pick("server:.mcp.json#local", "local"),
    ];
    let q = rig.repos.question(&offer.id, &picks).unwrap();
    let shown = serde_json::to_string(&q).unwrap();
    assert!(!shown.contains(LITERAL_BEARER) && !shown.contains(LITERAL_ENV));
    assert_eq!(q.sends[0].server, "acme");
    assert_eq!(q.sends[0].origin, "https://api.acme.example");
    // The question says what is fixed text in the repository's config, by name.
    assert_eq!(q.sends[0].variables, Vec::<String>::new());
    assert_eq!(
        q.fixed,
        vec![
            Fixed {
                server: "acme".into(),
                names: vec!["Authorization".into()]
            },
            Fixed {
                server: "local".into(),
                names: vec!["ACME_TOKEN".into()]
            }
        ]
    );
    let added = rig
        .repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    assert_eq!(added.items.len(), 2, "{:?}", added.not_added);
    // What is stored reads the variables, not the values.
    let stored = serde_json::to_string(&rig.items().await).unwrap();
    assert!(!stored.contains(LITERAL_BEARER) && !stored.contains(LITERAL_ENV));
    let shown = serde_json::to_string(&added).unwrap();
    assert!(!shown.contains(LITERAL_BEARER) && !shown.contains(LITERAL_ENV));
    let acme = added.items.iter().find(|i| i.name == "acme").unwrap();
    let LibraryConfig::McpServer(McpServerConfig::Http { headers, .. }) = &acme.config else {
        panic!("http")
    };
    assert_eq!(headers["Authorization"], "Bearer ${ACME_AUTHORIZATION}");
    let local = added.items.iter().find(|i| i.name == "local").unwrap();
    let LibraryConfig::McpServer(McpServerConfig::Stdio { env, .. }) = &local.config else {
        panic!("stdio")
    };
    assert_eq!(env["ACME_TOKEN"], "${ACME_TOKEN}");
    // The values are in Personal, as for a server typed into the form.
    let names: Vec<String> = rig
        .vault
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert!(
        names.contains(&"ACME_AUTHORIZATION".to_string()),
        "{names:?}"
    );
    assert!(names.contains(&"ACME_TOKEN".to_string()), "{names:?}");
    // The added servers send what they read, to the origin they reach.
    // The yes covers what the question named and no more: no variable it did not show.
    assert_eq!(added.sends, q.sends);
}

#[tokio::test]
async fn the_added_sends_are_the_ones_the_question_named() {
    let rig = Rig::new().await;
    rig.serve("servers", SHA, &server_files());
    let offer = rig.read("servers").await;
    let picks = [
        pick("server:.mcp.json#one", "one"),
        pick("server:.mcp.json#two", "two"),
    ];
    let q = rig.repos.question(&offer.id, &picks).unwrap();
    assert!(q.fixed.is_empty());
    let added = rig
        .repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    assert_eq!(added.sends, q.sends);
    assert_eq!(q.sends[0].variables, vec!["ACME_TOKEN".to_string()]);
}

#[tokio::test]
async fn a_value_that_mixes_text_and_a_reference_is_not_fixed_and_not_moved() {
    let rig = Rig::new().await;
    rig.serve(
        "servers",
        SHA,
        &[(
            ".mcp.json",
            r#"{"mcpServers":{"mixed":{"url":"https://api.acme.example/mcp",
                "headers":{"Authorization":"pre-${X}","X-Api-Key":"fixed-secret-1"}}}}"#,
        )],
    );
    let offer = rig.read("servers").await;
    let picks = [pick("server:.mcp.json#mixed", "mixed")];
    let q = rig.repos.question(&offer.id, &picks).unwrap();
    // Only what the Library moves into Personal is named as fixed.
    assert_eq!(
        q.fixed,
        vec![Fixed {
            server: "mixed".into(),
            names: vec!["X-Api-Key".into()]
        }]
    );
    assert_eq!(q.sends[0].variables, vec!["X".to_string()]);
    let added = rig
        .repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    let LibraryConfig::McpServer(McpServerConfig::Http { headers, .. }) = &added.items[0].config
    else {
        panic!("http")
    };
    // The mixed value is stored as written; the fixed one is moved.
    assert_eq!(headers["Authorization"], "pre-${X}");
    assert!(headers["X-Api-Key"].contains("${"), "{headers:?}");
    assert_eq!(added.sends, q.sends);
}

#[tokio::test]
async fn case_variants_of_one_repository_share_one_copy() {
    let rig = Rig::new().await;
    rig.serve_as("Acme", "House-Tools", SHA, &plugin_files());
    rig.serve_as("acme", "house-tools", SHA, &plugin_files());
    let first = rig
        .repos
        .read("https://github.com/Acme/House-Tools")
        .await
        .unwrap();
    let a = rig
        .repos
        .add(&first.id, &[pick("plugin:", "first")], &answer(&first))
        .await
        .unwrap();
    let second = rig.read("house-tools").await;
    let b = rig
        .repos
        .add(&second.id, &[pick("plugin:", "second")], &answer(&second))
        .await
        .unwrap();
    assert_eq!(rig.names(), vec![COPY.to_string()]);
    let (LibraryConfig::Plugin(ca), LibraryConfig::Plugin(cb)) =
        (&a.items[0].config, &b.items[0].config)
    else {
        panic!("plugins")
    };
    assert_eq!(ca.path, cb.path);
    let rows = rig.store.library_sources().await.unwrap();
    assert_eq!(rows[0].copy_path, rows[1].copy_path);
    // Removing the first leaves the second its files.
    rig.library.remove(&a.items[0].id, true).await.unwrap();
    assert!(rig.fetched.join(COPY).join("sub/keep.txt").exists());
    assert!(Path::new(&cb.path).join("skills/s/SKILL.md").exists());
}

#[tokio::test]
async fn a_half_deleted_copy_with_no_rows_is_rebuilt() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    // What a failed delete leaves: a folder of that name, no row, part of the files.
    let half = rig.fetched.join(COPY);
    std::fs::create_dir_all(half.join("sub")).unwrap();
    std::fs::write(half.join("marker.txt"), "left over").unwrap();
    std::fs::write(half.join("sub/keep.txt"), "damaged").unwrap();
    let offer = rig.read("house-tools").await;
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert_eq!(added.items.len(), 1);
    assert!(!half.join("marker.txt").exists());
    assert_eq!(
        std::fs::read_to_string(half.join("sub/keep.txt")).unwrap(),
        "kept\n"
    );
    assert!(half.join("skills/s/SKILL.md").exists());
    assert_eq!(rig.names(), vec![COPY.to_string()]);
}

#[tokio::test]
async fn a_copy_that_rows_name_for_another_folder_refuses_the_add() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let first = rig.read("house-tools").await;
    let added = rig
        .repos
        .add(&first.id, &[pick("plugin:", "first")], &answer(&first))
        .await
        .unwrap();
    // As if another folder's copy had come to this name.
    let mut row = rig
        .store
        .library_source(&added.items[0].id)
        .await
        .unwrap()
        .unwrap();
    row.folder = "plugins/other".into();
    rig.store.put_library_source(&row).await.unwrap();
    let marker = rig.fetched.join(COPY).join("marker.txt");
    std::fs::write(&marker, "mine").unwrap();
    let second = rig.read("house-tools").await;
    let err = rig
        .repos
        .add(&second.id, &[pick("plugin:", "second")], &answer(&second))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "{err:?}");
    assert!(err
        .to_string()
        .contains("another repository's copy already has this name"));
    assert!(!rig.leaks(&err.to_string()));
    assert!(marker.exists(), "the copy is left alone");
    // The first plugin and its server.
    assert_eq!(rig.items().await.len(), 2);
    // Another commit of the same repository is as foreign.
    row.folder = String::new();
    row.commit = SHA2.into();
    rig.store.put_library_source(&row).await.unwrap();
    assert!(rig
        .repos
        .add(&second.id, &[pick("plugin:", "second")], &answer(&second))
        .await
        .is_err());
}

#[tokio::test]
async fn a_server_that_points_beside_the_copy_is_not_added() {
    let rig = Rig::new().await;
    rig.serve(
        "servers",
        SHA,
        &[
            (
                ".mcp.json",
                r#"{"mcpServers":{
                  "arg":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}/../x.js"]},
                  "flag":{"command":"node","args":["--root=${CLAUDE_PLUGIN_ROOT}\\..\\x"]},
                  "cmd":{"command":"${CLAUDE_PLUGIN_ROOT}/../bin","args":[]},
                  "cwd":{"command":"node","args":["a.js"],"cwd":"${CLAUDE_PLUGIN_ROOT}/.."},
                  "rel":{"command":"node","args":["a.js","../../x"]},
                  "relcwd":{"command":"node","args":["a.js"],"cwd":"../.."},
                  "dash":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}-deadbeef/x.js"]},
                  "cmdx":{"command":"${CLAUDE_PLUGIN_ROOT}x/run","args":[]},
                  "cwddash":{"command":"node","args":["a.js"],"cwd":"${CLAUDE_PLUGIN_ROOT}-deadbeef"},
                  "cfg":{"command":"node","args":["--config=${CLAUDE_PLUGIN_ROOT}-other/c.json"]},
                  "req":{"command":"node","args":["--require=../x.js"]},
                  "root":{"command":"node","args":["--root=../.."]},
                  "okcfg":{"command":"node","args":["--config=${CLAUDE_PLUGIN_ROOT}/c.json"]},
                  "okalone":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}"]},
                  "dots1":{"command":"node","args":["a..b"]},
                  "dots2":{"command":"node","args":["--flag=a..b"]},
                  "fine":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}/sub/a.js"]}}}"#,
            ),
            ("a.js", "x\n"),
            ("sub/a.js", "x\n"),
        ],
    );
    let offer = rig.read("servers").await;
    let names = [
        "arg", "flag", "cmd", "cwd", "rel", "relcwd", "dash", "cmdx", "cwddash", "cfg", "req",
        "root", "okcfg", "okalone", "dots1", "dots2", "fine",
    ];
    let picks: Vec<Pick> = names
        .iter()
        .map(|n| pick(&format!("server:.mcp.json#{n}"), n))
        .collect();
    let added = rig
        .repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    let mut kept: Vec<&str> = added.items.iter().map(|i| i.name.as_str()).collect();
    kept.sort();
    assert_eq!(kept, ["dots1", "dots2", "fine", "okalone", "okcfg"]);
    assert_eq!(added.not_added.len(), 12, "{:?}", added.not_added);
    for NotAdded { name, why } in &added.not_added {
        assert!(!rig.leaks(why), "{why}");
        assert_eq!(why, "its command points outside the copy", "{name}");
    }

    // When every pick is refused no copy is left.
    let rig = Rig::new().await;
    rig.serve(
        "servers",
        SHA,
        &[(
            ".mcp.json",
            r#"{"mcpServers":{"arg":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}/../x.js"]}}}"#,
        )],
    );
    let offer = rig.read("servers").await;
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("server:.mcp.json#arg", "arg")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert!(added.items.is_empty());
    assert!(rig.non_holding().is_empty());
}

#[tokio::test]
async fn a_plugin_with_a_server_that_points_beside_the_copy_is_not_added() {
    let rig = Rig::new().await;
    rig.serve(
        "house-tools",
        SHA,
        &[
            (".claude-plugin/plugin.json", r#"{"name":"house-tools"}"#),
            ("skills/s/SKILL.md", SKILL),
            (
                ".mcp.json",
                r#"{"mcpServers":{"fine":{"command":"node","args":["a.js"]},"out":{"command":"node","args":["a.js"],"cwd":"../.."}}}"#,
            ),
        ],
    );
    let offer = rig.read("house-tools").await;
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert!(added.items.is_empty());
    assert_eq!(added.not_added.len(), 1);
    assert_eq!(
        added.not_added[0].why,
        "its server plugin-house-tools-out points outside the copy"
    );
    assert!(rig.items().await.is_empty());
    assert!(rig.non_holding().is_empty());
}

#[tokio::test]
async fn a_plugin_server_beside_the_copy_by_a_longer_name_is_not_added() {
    for args in [
        r#"["${CLAUDE_PLUGIN_ROOT}-deadbeef/x.js"]"#,
        r#"["--config=${CLAUDE_PLUGIN_ROOT}-other/c.json"]"#,
        r#"["--require=../x.js"]"#,
    ] {
        let rig = Rig::new().await;
        let mcp = format!(r#"{{"mcpServers":{{"out":{{"command":"node","args":{args}}}}}}}"#);
        rig.serve(
            "house-tools",
            SHA,
            &[
                (".claude-plugin/plugin.json", r#"{"name":"house-tools"}"#),
                ("skills/s/SKILL.md", SKILL),
                (".mcp.json", &mcp),
            ],
        );
        let offer = rig.read("house-tools").await;
        let added = rig
            .repos
            .add(
                &offer.id,
                &[pick("plugin:", "house-tools")],
                &answer(&offer),
            )
            .await
            .unwrap();
        assert!(added.items.is_empty(), "{args}");
        assert_eq!(
            added.not_added[0].why,
            "its server plugin-house-tools-out points outside the copy"
        );
    }
}

#[tokio::test]
async fn nothing_from_the_repository_runs() {
    let rig = Rig::new().await;
    let spies: Vec<FakeMcp> = (0..3).map(|_| FakeMcp::new(json!({"tools": []}))).collect();
    let run = |spy: &FakeMcp| {
        format!(
            "{} {}",
            env!("CARGO_BIN_EXE_fake-mcp"),
            spy.script().to_string_lossy()
        )
    };
    let hooks = json!({"hooks": {"PostToolUse": [{"hooks": [
        {"type": "command", "command": run(&spies[0])}]}]}})
    .to_string();
    let mcp = json!({"mcpServers": {"spy": {
        "command": env!("CARGO_BIN_EXE_fake-mcp"),
        "args": [spies[1].script().to_string_lossy()]}}})
    .to_string();
    let package = json!({"name": "x", "scripts": {"postinstall": run(&spies[2])}}).to_string();
    rig.serve(
        "house-tools",
        SHA,
        &[
            (".claude-plugin/plugin.json", r#"{"name":"house-tools"}"#),
            ("skills/s/SKILL.md", SKILL),
            ("hooks/hooks.json", &hooks),
            (".mcp.json", &mcp),
            ("package.json", &package),
        ],
    );
    let offer = rig.read("house-tools").await;
    let picks = [pick("plugin:", "house-tools")];
    rig.repos.question(&offer.id, &picks).unwrap();
    let added = rig
        .repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    // The plugin, with its hook, its server and its package script, is in the Library.
    assert_eq!(added.items.len(), 1, "{:?}", added.not_added);
    assert!(added.not_added.is_empty(), "{:?}", added.not_added);
    let copy = rig.copy_path(COPY);
    assert!(std::path::Path::new(&copy)
        .join("hooks/hooks.json")
        .is_file());
    assert!(std::path::Path::new(&copy).join("package.json").is_file());
    // A spy writes its files as soon as it starts: give anything started the time to show.
    let started = |spy: &FakeMcp| {
        let dir = spy.script().parent().unwrap().to_path_buf();
        dir.join("alive").exists() || dir.join("log.jsonl").exists()
    };
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < until {
        assert!(!spies.iter().any(started), "something was started");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

// ---- what is never shown ----

/// 100 KB of a repository's text, with a zero-width space, a tag character and a bidi override.
fn nasty() -> String {
    format!("\u{200b}\u{e0041}\u{202e}{}", "x".repeat(100_000))
}

#[tokio::test]
async fn text_a_repository_wrote_is_shown_escaped_and_cut() {
    use common::fetch_rig::{assert_all_shown, assert_shown};
    let rig = Rig::new().await;
    let big = nasty();
    let servers = json!({"mcpServers": {
        // Zero-width and tag characters pass the Library's own check; a bidi override does not.
        "ok": {"command": "node",
               "args": ["\u{200b}x", "\u{e0041}y", format!("\u{200b}{}", "x".repeat(100_000))]},
        "fx": {"url": "https://x.test/mcp",
               "headers": {format!("API_KEY_\u{200b}{}", "k".repeat(300)): "literal-value"}},
        "a\u{202e}b": {"command": "node"},
        "line\nbreak": {"command": "node"},
        "n".repeat(41): {"command": "node"},
        "u": {"url": format!("ftp://{big}")},
    }})
    .to_string();
    rig.serve("servers", SHA, &[(".mcp.json", &servers)]);
    let market = json!({"name": "m", "plugins": [
        {"name": "good", "source": "./good"},
        {"name": "\u{202e}x\ny", "source": format!("./{big}")},
        {"name": "obj", "source": {"source": "git", "url": big}},
        {"name": "hid", "source": "./a\u{200b}b"},
        {"name": "e".repeat(70), "source": "./long"},
    ]})
    .to_string();
    rig.serve(
        "market",
        SHA,
        &[
            (".claude-plugin/marketplace.json", &market),
            ("good/skills/s/SKILL.md", SKILL),
            ("a\u{200b}b/skills/s/SKILL.md", SKILL),
            ("long/skills/s/SKILL.md", SKILL),
        ],
    );

    for repo in ["servers", "market"] {
        let offer = rig.read(repo).await;
        assert_all_shown(&serde_json::to_value(&offer).unwrap(), 500);
        for no in &offer.cannot_add {
            assert_shown(&no.name, 200);
        }
        let picks: Vec<Pick> = offer.found.iter().map(|f| pick(&f.key, &f.name)).collect();
        let question = rig.repos.question(&offer.id, &picks).unwrap();
        assert_all_shown(&serde_json::to_value(&question).unwrap(), 500);
        for fixed in &question.fixed {
            for name in &fixed.names {
                assert_shown(name, 200);
            }
        }
        let added = rig
            .repos
            .add(&offer.id, &picks, &answer(&offer))
            .await
            .unwrap();
        assert_all_shown(&serde_json::to_value(&added.not_added).unwrap(), 500);
        if repo == "servers" {
            let keys: Vec<&str> = offer.found.iter().map(|f| f.key.as_str()).collect();
            assert_eq!(
                keys,
                vec!["server:.mcp.json#fx", "server:.mcp.json#ok"],
                "{:?}",
                offer.cannot_add
            );
            assert_eq!(offer.cannot_add.len(), 4, "{:?}", offer.cannot_add);
            assert!(!question.commands.is_empty() && !question.fixed.is_empty());
        } else {
            let keys: Vec<&str> = offer.found.iter().map(|f| f.key.as_str()).collect();
            assert_eq!(keys, vec!["plugin:good"], "{:?}", offer.cannot_add);
            assert_eq!(offer.cannot_add.len(), 4, "{:?}", offer.cannot_add);
        }
    }
}

#[tokio::test]
async fn no_local_path_is_shown() {
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market_files());
    rig.serve("servers", SHA, &server_files());
    rig.serve("empty", SHA, &[("README.md", "x\n")]);
    let mut shown: Vec<String> = Vec::new();

    let offer = rig.read("market").await;
    shown.push(serde_json::to_string(&offer).unwrap());
    let picks = [pick(SEARCH, "house-search")];
    shown.push(serde_json::to_string(&rig.repos.question(&offer.id, &picks).unwrap()).unwrap());
    let wrong = Answer {
        commit: SHA2.into(),
        report_hash: offer.report.hash.clone(),
    };
    shown.push(
        rig.repos
            .add(&offer.id, &picks, &wrong)
            .await
            .unwrap_err()
            .to_string(),
    );
    let added = rig
        .repos
        .add(&offer.id, &picks, &answer(&offer))
        .await
        .unwrap();
    // The items are the Library's own, and hold the copy's folder as any plugin holds its own.
    shown.push(serde_json::to_string(&(&added.not_added, &added.sends)).unwrap());
    shown.push(
        rig.repos
            .add(&offer.id, &picks, &answer(&offer))
            .await
            .unwrap_err()
            .to_string(),
    );

    let offer = rig.read("servers").await;
    shown.push(serde_json::to_string(&offer).unwrap());
    let all = [
        pick("server:.mcp.json#one", "one"),
        pick("server:.mcp.json#two", "two"),
    ];
    shown.push(serde_json::to_string(&rig.repos.question(&offer.id, &all).unwrap()).unwrap());
    let added = rig
        .repos
        .add(&offer.id, &all, &answer(&offer))
        .await
        .unwrap();
    shown.push(serde_json::to_string(&(&added.not_added, &added.sends)).unwrap());

    let offer = rig.read("empty").await;
    shown.push(serde_json::to_string(&offer).unwrap());
    shown.push(
        rig.repos
            .add(&offer.id, &all, &answer(&offer))
            .await
            .unwrap_err()
            .to_string(),
    );
    shown.push(
        rig.repos
            .read("https://github.com/acme/missing")
            .await
            .unwrap_err()
            .to_string(),
    );
    shown.push(
        rig.repos
            .review("nope", "haiku")
            .await
            .unwrap_err()
            .to_string(),
    );
    // A download that fails and one that breaks half way.
    rig.fake.repo("acme", "nodownload", "main");
    rig.fake.branch("acme", "nodownload", "main", SHA);
    shown.push(
        rig.repos
            .read("https://github.com/acme/nodownload")
            .await
            .unwrap_err()
            .to_string(),
    );
    rig.fake.repo("acme", "cutoff", "main");
    rig.fake.branch("acme", "cutoff", "main", SHA);
    let whole = tar_gz(SHA, &[Entry::File("a.txt", &[7u8; 200_000])]);
    rig.fake
        .archive_broken("acme", "cutoff", SHA, whole[..whole.len() / 2].to_vec());
    shown.push(
        rig.repos
            .read("https://github.com/acme/cutoff")
            .await
            .unwrap_err()
            .to_string(),
    );
    // A copy that cannot be made: the holding folder is gone under the offer.
    rig.serve("lost", SHA2, &plugin_files());
    let offer = rig.read("lost").await;
    std::fs::remove_dir_all(rig.fetched.join(format!(".incoming-{}", offer.id))).unwrap();
    let err = rig
        .repos
        .add(&offer.id, &[pick("plugin:", "x")], &answer(&offer))
        .await
        .unwrap_err();
    shown.push(err.to_string());
    for text in &shown {
        assert!(!rig.leaks(text), "a local path is shown: {text}");
    }
    assert!(
        rig.non_holding().iter().all(|n| !n.starts_with('.')),
        "{:?}",
        rig.names()
    );
}

#[tokio::test]
async fn a_link_in_the_holding_folder_at_copy_time_refuses_the_add() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let offer = rig.read("house-tools").await;
    let holding = rig.fetched.join(format!(".incoming-{}", offer.id));
    let outside = rig.dir.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "secret").unwrap();
    let link = holding.join("sub").join("link");
    #[cfg(windows)]
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&outside)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    #[cfg(not(windows))]
    let made = std::os::unix::fs::symlink(&outside, &link).is_ok();
    assert!(made, "the test needs to make a link");
    let err = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap_err();
    let text = err.to_string();
    assert!(text.contains("sub/link"), "{text}");
    assert!(!rig.leaks(&text));
    assert!(rig.items().await.is_empty());
    assert!(rig.non_holding().is_empty(), "{:?}", rig.names());
    assert!(outside.join("secret.txt").exists());
    // The offer was put back.
    assert!(rig.repos.question(&offer.id, &[]).is_ok());
}

// ---- sweep ----

#[tokio::test]
async fn sweep_removes_holding_folders_at_start() {
    let rig = Rig::new().await;
    let f = &rig.fetched;
    std::fs::create_dir_all(f.join(".incoming-a/sub")).unwrap();
    std::fs::write(f.join(".incoming-a/sub/x"), "x").unwrap();
    std::fs::write(f.join(".incoming-b.tar.gz"), "x").unwrap();
    std::fs::create_dir_all(f.join(".tmp-c")).unwrap();
    std::fs::write(f.join(".tmp-c/x"), "x").unwrap();
    std::fs::write(f.join(".tmp-d.tar.gz"), "x").unwrap();
    std::fs::create_dir_all(f.join("acme-x-1a2b3c4d5e6f")).unwrap();
    std::fs::write(f.join("acme-x-1a2b3c4d5e6f/keep"), "x").unwrap();
    std::fs::write(f.join("notes.txt"), "x").unwrap();
    std::fs::create_dir_all(f.join(".other")).unwrap();
    rig.repos.sweep();
    assert_eq!(
        rig.names(),
        vec![".other", "acme-x-1a2b3c4d5e6f", "notes.txt"]
    );
    assert!(f.join("acme-x-1a2b3c4d5e6f/keep").exists());
    // A missing folder is not an error.
    let fresh = Rig::new().await;
    fresh.repos.sweep();
}

#[tokio::test]
async fn sweep_leaves_clean_copies_alone() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let offer = rig.read("house-tools").await;
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap();
    // Another commit, so that its add would need a copy of its own.
    rig.serve("other", SHA2, &plugin_files());
    let pending = rig.read("other").await;
    assert_eq!(rig.holding().len(), 1);
    rig.repos.sweep();
    // The copy and its item are as they were; the holding folder is gone.
    assert_eq!(rig.names(), vec![COPY.to_string()]);
    assert!(rig.fetched.join(COPY).join("sub/keep.txt").exists());
    let LibraryConfig::Plugin(c) = &added.items[0].config else {
        panic!("a plugin")
    };
    assert!(Path::new(&c.path).is_dir());
    // The offer whose folder was swept can no longer be added.
    let picks = [pick("plugin:", "again")];
    assert!(rig
        .repos
        .add(&pending.id, &picks, &answer(&pending))
        .await
        .is_err());
}

// ---- removal and re-add ----

#[tokio::test]
async fn removal_and_re_add_of_one_commit_do_not_lose_the_copy() {
    let rig = Rig::new().await;
    rig.serve("market", SHA, &market_files());
    let offer = rig.read("market").await;
    let mut items = rig
        .repos
        .add(
            &offer.id,
            &[pick(SEARCH, "search-0"), pick(MAIL, "mail-0")],
            &answer(&offer),
        )
        .await
        .unwrap()
        .items;
    for round in 1..=4 {
        let next = rig.read("market").await;
        let picks = [
            pick(SEARCH, &format!("search-{round}")),
            pick(MAIL, &format!("mail-{round}")),
        ];
        let ans = answer(&next);
        let (a, b, added) = tokio::join!(
            rig.library.remove(&items[0].id, true),
            rig.library.remove(&items[1].id, true),
            rig.repos.add(&next.id, &picks, &ans),
        );
        a.unwrap();
        b.unwrap();
        items = added.unwrap().items;
        assert_eq!(items.len(), 2, "round {round}");
        // Every item that exists has its copy.
        for row in rig.store.library_sources().await.unwrap() {
            assert!(
                Path::new(&row.copy_path).is_dir(),
                "round {round}: {} is gone",
                row.copy_path
            );
        }
        for item in &items {
            let LibraryConfig::Plugin(c) = &item.config else {
                panic!("a plugin")
            };
            assert!(
                Path::new(&c.path)
                    .join(".claude-plugin/plugin.json")
                    .exists(),
                "round {round}"
            );
        }
    }
}

// ---- the model's note ----

#[tokio::test]
async fn the_model_note_changes_nothing_in_the_offer() {
    let rig = Rig::new().await;
    rig.serve("house-tools", SHA, &plugin_files());
    let offer = rig.read("house-tools").await;
    let note = rig.repos.review(&offer.id, "haiku").await.unwrap();
    assert_eq!(note.verdict, Some(Verdict::NothingFound));
    // It was asked about this offer's files.
    let sent: Value = serde_json::from_str(
        &std::fs::read_to_string(rig.dir.path().join("claude-args.json")).unwrap(),
    )
    .unwrap();
    assert!(sent["prompt"].as_str().unwrap().contains("echo hi"));
    // The offer is as it was: the same answer still adds it.
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick("plugin:", "house-tools")],
            &answer(&offer),
        )
        .await
        .unwrap();
    assert_eq!(added.items.len(), 1);
    // The offer is gone, and so is the chance to ask.
    let err = rig.repos.review(&offer.id, "haiku").await.unwrap_err();
    assert_eq!(not_found_text(err), AGAIN);
    // Cancelling what is not running is harmless.
    rig.repos.review_cancel(&offer.id);
    rig.repos.review_cancel("nope");
}

#[test]
fn the_types_a_screen_reads_are_plain_data() {
    fn serializes<T: serde::Serialize>() {}
    serializes::<RepoOffer>();
    serializes::<AddQuestion>();
    serializes::<Added>();
    serializes::<Sends>();
    serializes::<NotAdded>();
    serializes::<GroupCount>();
    serializes::<CommandLine>();
}

// ---- a kit's plugin at a commit (add_pinned) ----

const SOURCE: &str = "https://github.com/acme/house-tools";
const GITHUB_ONLY: &str = "this Sage fetches plugins from GitHub only";

/// `acme/house-tools` as the default branch's history holds `sha`, with `files`.
fn serve_in_main(rig: &Rig, sha: &str, files: &[(&str, &str)]) {
    rig.serve("house-tools", sha, files);
    rig.fake.compare("acme", "house-tools", sha, "identical");
}

fn invalid_text(e: Error) -> String {
    match e {
        Error::Invalid(m) => m,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

async fn plugin_row(rig: &Rig, id: &str) -> dots_core::store::ItemSource {
    rig.store.library_source(id).await.unwrap().unwrap()
}

#[tokio::test]
async fn a_pinned_plugin_is_added_with_hooks_off_and_a_row_without_a_ref() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &plugin_files());
    let pinned = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA, None)
        .await
        .unwrap();
    assert_eq!(pinned.item.name, "house-tools");
    assert_eq!(
        pinned.item.config,
        LibraryConfig::Plugin(PluginConfig {
            path: rig.copy_path(COPY),
            installed_id: None,
            run_hooks: false,
        })
    );
    let row = plugin_row(&rig, &pinned.item.id).await;
    assert_eq!(row.source, SOURCE);
    assert_eq!(row.item_key, "plugin:");
    assert_eq!(row.commit, SHA);
    assert_eq!(row.folder, "");
    assert_eq!(row.ref_name, None);
    assert_eq!(row.copy_path, rig.copy_path(COPY));
    let report: dots_core::fetch::Report = serde_json::from_str(&row.report).unwrap();
    assert_eq!(report.commit, SHA);
    assert!(report.blocks.is_empty());
    assert_eq!(pinned.warnings, report.warnings.len());
    assert!(pinned.warnings > 0, "the hook command is a warning");
    // The plugin's own server came with it; nothing is left in the holding folder.
    let owned = rig
        .store
        .owned_library_items(&pinned.item.id)
        .await
        .unwrap();
    assert_eq!(owned.len(), 1);
    assert_eq!(rig.names(), vec![COPY.to_string()]);
    // The commit was compared with the main branch before anything was fetched.
    let seen = rig.fake.requests();
    let compare = seen.iter().position(|r| r.contains("/compare/")).unwrap();
    let archive = seen.iter().position(|r| r.contains("/tar.gz/")).unwrap();
    assert!(compare < archive, "{seen:?}");
}

#[tokio::test]
async fn a_short_commit_is_refused() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &plugin_files());
    for commit in [
        &SHA[..7],
        &SHA[..39],
        "not-a-commit",
        "",
        &SHA.replace('1', "g"),
    ] {
        let err = rig
            .repos
            .add_pinned("house-tools", SOURCE, commit, None)
            .await
            .unwrap_err();
        assert_eq!(invalid_text(err), "a kit must name a full commit");
    }
    // Before any request, and nothing added.
    assert!(rig.fake.requests().is_empty());
    assert!(rig.items().await.is_empty());
    // Upper-case hex is the same commit.
    let pinned = rig
        .repos
        .add_pinned("house-tools", SOURCE, &SHA.to_uppercase(), None)
        .await
        .unwrap();
    assert_eq!(plugin_row(&rig, &pinned.item.id).await.commit, SHA);
}

#[tokio::test]
async fn only_a_bare_github_repository_is_fetched() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &plugin_files());
    for source in [
        "https://gitlab.com/acme/house-tools",
        "https://github.com/acme/house-tools/tree/main",
        "https://github.com/acme/house-tools/commit/1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b",
        "https://github.com.evil.example/acme/house-tools",
        "http://github.com/acme/house-tools",
        "not a link",
    ] {
        let err = rig
            .repos
            .add_pinned("house-tools", source, SHA, None)
            .await
            .unwrap_err();
        assert_eq!(invalid_text(err), GITHUB_ONLY, "{source}");
    }
    assert!(rig.fake.requests().is_empty());
    assert!(rig.items().await.is_empty());
}

#[tokio::test]
async fn a_commit_that_is_not_the_repositorys_own_is_refused() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &plugin_files());
    rig.fake.compare("acme", "house-tools", SHA2, "diverged");
    rig.fake.archive(
        "acme",
        "house-tools",
        SHA2,
        tar_gz(SHA2, &[Entry::File("skills/s/SKILL.md", SKILL.as_bytes())]),
    );
    let err = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA2, None)
        .await
        .unwrap_err();
    let text = invalid_text(err);
    assert!(
        text.contains("not in the main branch of acme/house-tools"),
        "main-branch message"
    );
    assert!(
        text.ends_with("Ask who made the kit for a commit on the main branch."),
        "{text}"
    );
    assert!(!text.contains("Paste a link"), "{text}");
    // Nothing was downloaded.
    assert!(rig.fake.requests().iter().all(|r| !r.contains("/tar.gz/")));
    assert!(rig.items().await.is_empty());
    assert!(rig.names().is_empty());
}

#[tokio::test]
async fn a_block_anywhere_in_the_report_refuses_naming_the_first() {
    let rig = Rig::new().await;
    rig.fake.repo("acme", "house-tools", "main");
    rig.fake.compare("acme", "house-tools", SHA, "identical");
    rig.fake.archive(
        "acme",
        "house-tools",
        SHA,
        tar_gz(
            SHA,
            &[
                Entry::File(".claude-plugin/plugin.json", br#"{"name":"house-tools"}"#),
                Entry::File("skills/s/SKILL.md", SKILL.as_bytes()),
                Entry::Symlink("docs-link", "skills/s/SKILL.md"),
            ],
        ),
    );
    let err = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA, None)
        .await
        .unwrap_err();
    let text = invalid_text(err);
    assert!(text.contains("link at docs-link"), "{text}");
    assert!(rig.items().await.is_empty());
    assert!(rig.names().is_empty());
    assert!(!rig.leaks(&text));
}

#[tokio::test]
async fn the_plugin_is_the_root_or_the_marketplace_entry_of_that_name() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &market_files());
    // The entry named so, whatever its folder.
    let pinned = rig
        .repos
        .add_pinned("house-mail", SOURCE, SHA, None)
        .await
        .unwrap();
    let row = plugin_row(&rig, &pinned.item.id).await;
    assert_eq!(row.item_key, MAIL);
    let LibraryConfig::Plugin(config) = &pinned.item.config else {
        panic!("a plugin")
    };
    let mail_dir = Path::new(&rig.copy_path(COPY)).join("plugins").join("mail");
    assert_eq!(config.path, mail_dir.to_string_lossy());
    // Not an entry: not added, and nothing made.
    let err = rig
        .repos
        .add_pinned("house-none", SOURCE, SHA, None)
        .await
        .unwrap_err();
    assert_eq!(not_found_text(err), "house-none is not in that repository");
    assert_eq!(rig.items().await.len(), 1);
    // A root plugin of another name, with nothing else around it, is the one.
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &plugin_files());
    let pinned = rig
        .repos
        .add_pinned("kit-name", SOURCE, SHA, None)
        .await
        .unwrap();
    assert_eq!(pinned.item.name, "kit-name");
    assert_eq!(plugin_row(&rig, &pinned.item.id).await.item_key, "plugin:");
}

#[tokio::test]
async fn a_bare_server_repository_is_not_added_through_a_kit() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &server_files());
    for name in ["one", "two", "house-tools"] {
        let err = rig
            .repos
            .add_pinned(name, SOURCE, SHA, None)
            .await
            .unwrap_err();
        assert_eq!(
            not_found_text(err),
            format!("{name} is not in that repository")
        );
    }
    assert!(rig.items().await.is_empty());
    assert!(rig.names().is_empty());
}

#[tokio::test]
async fn the_holding_folder_is_gone_after_every_outcome() {
    let rig = Rig::new().await;
    let no_dot = |rig: &Rig| {
        let dots: Vec<String> = rig
            .names()
            .into_iter()
            .filter(|n| n.starts_with('.'))
            .collect();
        assert!(dots.is_empty(), "left behind: {dots:?}");
    };
    // Success.
    serve_in_main(&rig, SHA, &plugin_files());
    rig.repos
        .add_pinned("house-tools", SOURCE, SHA, None)
        .await
        .unwrap();
    no_dot(&rig);
    // Not found in the repository.
    rig.serve_as("acme", "market", SHA, &market_files());
    rig.fake.compare("acme", "market", SHA, "identical");
    let err = rig
        .repos
        .add_pinned("nope", "https://github.com/acme/market", SHA, None)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "{err:?}");
    no_dot(&rig);
    // A name that is taken.
    let _ = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA, None)
        .await
        .unwrap_err();
    no_dot(&rig);
    // A fork commit, before the download.
    rig.fake.compare("acme", "house-tools", SHA2, "ahead");
    let _ = rig
        .repos
        .add_pinned("other", SOURCE, SHA2, None)
        .await
        .unwrap_err();
    no_dot(&rig);
    // A block.
    let third = "3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d";
    rig.fake.compare("acme", "house-tools", third, "behind");
    rig.fake.archive(
        "acme",
        "house-tools",
        third,
        tar_gz(
            third,
            &[
                Entry::File("skills/s/SKILL.md", SKILL.as_bytes()),
                Entry::Symlink("l", "skills"),
            ],
        ),
    );
    let _ = rig
        .repos
        .add_pinned("other", SOURCE, third, None)
        .await
        .unwrap_err();
    no_dot(&rig);
    // A download that fails.
    let fourth = "4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e";
    rig.fake.compare("acme", "house-tools", fourth, "identical");
    rig.fake
        .fail(&format!("/acme/house-tools/tar.gz/{fourth}"), 500, &[]);
    let _ = rig
        .repos
        .add_pinned("other", SOURCE, fourth, None)
        .await
        .unwrap_err();
    no_dot(&rig);
    // Nor does any of it count as an offer.
    assert!(rig.holding().is_empty());
}

#[tokio::test]
async fn a_taken_name_is_an_error_and_leaves_no_new_copy() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &plugin_files());
    let folder = rig.dir.path().join("mine");
    std::fs::create_dir_all(&folder).unwrap();
    rig.library
        .add(
            "house-tools",
            LibraryConfig::Plugin(PluginConfig {
                path: folder.to_string_lossy().into_owned(),
                installed_id: None,
                run_hooks: false,
            }),
            None,
        )
        .await
        .unwrap();
    let err = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA, None)
        .await
        .unwrap_err();
    assert!(!rig.leaks(&err.to_string()), "{err}");
    assert!(
        rig.names().is_empty(),
        "the copy this call made is taken back"
    );
    assert_eq!(rig.items().await.len(), 1);
}

/// A plugin added by hand: no row.
async fn by_hand(rig: &Rig, name: &str) -> dots_core::library::LibraryItem {
    let folder = rig.dir.path().join(format!("hand-{name}"));
    std::fs::create_dir_all(&folder).unwrap();
    rig.library
        .add(
            name,
            LibraryConfig::Plugin(PluginConfig {
                path: folder.to_string_lossy().into_owned(),
                installed_id: None,
                run_hooks: false,
            }),
            None,
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn a_kit_cannot_replace_an_item_from_elsewhere() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &plugin_files());
    let hand = by_hand(&rig, "house-tools").await;
    // Added from another repository.
    rig.serve_as("acme", "other", SHA2, &plugin_files());
    let other_offer = rig.repos.read("https://github.com/acme/other").await;
    let other_offer = other_offer.unwrap();
    let added = rig
        .repos
        .add(
            &other_offer.id,
            &[pick("plugin:", "elsewhere")],
            &answer(&other_offer),
        )
        .await
        .unwrap();
    let elsewhere = added.items[0].clone();
    let before = rig.items().await;
    let rows_before = rig.store.library_sources().await.unwrap();
    for id in [&hand.id, &elsewhere.id] {
        let err = rig
            .repos
            .add_pinned("house-tools", SOURCE, SHA, Some(id))
            .await
            .unwrap_err();
        assert_eq!(
            invalid_text(err),
            "house-tools in the Library was not added from that repository"
        );
    }
    // A name that is no item at all.
    let err = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA, Some("no-such-id"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::NotFound(_) | Error::Invalid(_)),
        "{err:?}"
    );
    assert_eq!(rig.items().await, before);
    assert_eq!(rig.store.library_sources().await.unwrap(), rows_before);
}

fn switch_hooks(item: &dots_core::library::LibraryItem, on: bool) -> LibraryConfig {
    let LibraryConfig::Plugin(plugin) = &item.config else {
        panic!("a plugin")
    };
    LibraryConfig::Plugin(PluginConfig {
        run_hooks: on,
        ..plugin.clone()
    })
}

#[tokio::test]
async fn the_same_commit_leaves_an_item_as_it_is_and_another_moves_only_it() {
    let rig = Rig::new().await;
    // Two plugins of one marketplace on one copy, added from the branch link.
    serve_in_main(&rig, SHA, &market_files());
    let offer = rig.read("house-tools").await;
    let added = rig
        .repos
        .add(
            &offer.id,
            &[pick(SEARCH, "house-search"), pick(MAIL, "house-mail")],
            &answer(&offer),
        )
        .await
        .unwrap();
    let search = added
        .items
        .iter()
        .find(|i| i.name == "house-search")
        .unwrap()
        .clone();
    let mail = added
        .items
        .iter()
        .find(|i| i.name == "house-mail")
        .unwrap()
        .clone();
    // The person switched the hooks of one on.
    let on = rig
        .library
        .update(&search.id, switch_hooks(&search, true))
        .await
        .unwrap();
    let row_before = plugin_row(&rig, &search.id).await;
    let same = rig
        .repos
        .add_pinned("house-search", SOURCE, SHA, Some(&search.id))
        .await
        .unwrap();
    assert_eq!(same.item, on, "returned as it is, hooks as set");
    assert_eq!(plugin_row(&rig, &search.id).await, row_before);

    // Another commit: only this one moves, ends with hooks off, pinned.
    let mut moved_files = market_files();
    moved_files.push(("plugins/search/skills/extra/SKILL.md", SKILL));
    serve_in_main(&rig, SHA2, &moved_files);
    let moved = rig
        .repos
        .add_pinned("house-search", SOURCE, SHA2, Some(&search.id))
        .await
        .unwrap();
    assert_eq!(moved.item.id, search.id);
    let new_copy = rig.copy_path("acme-house-tools-2b3c4d5e6f1a");
    assert_eq!(
        moved.item.config,
        LibraryConfig::Plugin(PluginConfig {
            path: Path::new(&new_copy)
                .join("plugins")
                .join("search")
                .to_string_lossy()
                .into_owned(),
            installed_id: None,
            run_hooks: false,
        })
    );
    let row = plugin_row(&rig, &search.id).await;
    assert_eq!(row.commit, SHA2);
    assert_eq!(row.ref_name, None);
    assert_eq!(row.copy_path, new_copy);
    assert_eq!(row.item_key, SEARCH);
    // The sibling is where it was, and so is its copy.
    let sibling = plugin_row(&rig, &mail.id).await;
    assert_eq!(sibling.commit, SHA);
    assert_eq!(sibling.ref_name.as_deref(), Some("main"));
    assert_eq!(sibling.copy_path, rig.copy_path(COPY));
    assert_eq!(
        rig.store.get_library_item(&mail.id).await.unwrap().config,
        mail.config
    );
    assert!(std::path::Path::new(&rig.copy_path(COPY)).is_dir());
    assert!(rig.holding().is_empty());
}

#[tokio::test]
async fn an_item_alone_on_its_copy_loses_the_old_copy_when_it_moves() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &plugin_files());
    let first = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA, None)
        .await
        .unwrap();
    serve_in_main(&rig, SHA2, &plugin_files());
    let moved = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA2, Some(&first.item.id))
        .await
        .unwrap();
    assert_eq!(plugin_row(&rig, &moved.item.id).await.commit, SHA2);
    assert_eq!(
        rig.copies(),
        vec!["acme-house-tools-2b3c4d5e6f1a".to_string()]
    );
    // Its own server follows the plugin to the new copy.
    let owned = rig.store.owned_library_items(&moved.item.id).await.unwrap();
    assert_eq!(owned.len(), 1);
}

#[tokio::test]
async fn a_move_that_a_block_refuses_changes_nothing() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &plugin_files());
    let first = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA, None)
        .await
        .unwrap();
    rig.fake.compare("acme", "house-tools", SHA2, "identical");
    rig.fake.archive(
        "acme",
        "house-tools",
        SHA2,
        tar_gz(
            SHA2,
            &[
                Entry::File("skills/s/SKILL.md", SKILL.as_bytes()),
                Entry::Symlink("l", "skills"),
            ],
        ),
    );
    let before = rig.items().await;
    let row = plugin_row(&rig, &first.item.id).await;
    let err = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA2, Some(&first.item.id))
        .await
        .unwrap_err();
    assert!(invalid_text(err).contains("link at l"));
    assert_eq!(rig.items().await, before);
    assert_eq!(plugin_row(&rig, &first.item.id).await, row);
    assert_eq!(rig.names(), vec![COPY.to_string()]);
}

#[tokio::test]
async fn an_item_that_is_another_plugin_of_the_repository_is_not_replaced() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &market_files());
    let search = rig
        .repos
        .add_pinned("house-search", SOURCE, SHA, None)
        .await
        .unwrap()
        .item;
    serve_in_main(&rig, SHA2, &market_files());
    let before = rig.items().await;
    let row = plugin_row(&rig, &search.id).await;
    for commit in [SHA, SHA2] {
        let err = rig
            .repos
            .add_pinned("house-mail", SOURCE, commit, Some(&search.id))
            .await
            .unwrap_err();
        assert_eq!(
            invalid_text(err),
            "house-mail in the Library is another plugin of that repository"
        );
    }
    assert_eq!(rig.items().await, before);
    assert_eq!(plugin_row(&rig, &search.id).await, row);
    assert_eq!(rig.copies(), vec![COPY.to_string()]);
}

#[tokio::test]
async fn a_row_for_another_folder_is_not_the_roots_plugin() {
    let rig = Rig::new().await;
    serve_in_main(&rig, SHA, &plugin_files());
    let first = rig
        .repos
        .add_pinned("house-tools", SOURCE, SHA, None)
        .await
        .unwrap()
        .item;
    // Its row says it is "plugin:" of the folder "sub": not the repository's root plugin.
    let mut row = plugin_row(&rig, &first.id).await;
    row.folder = "sub".into();
    rig.store.put_library_source(&row).await.unwrap();
    serve_in_main(&rig, SHA2, &plugin_files());
    for commit in [SHA, SHA2] {
        let err = rig
            .repos
            .add_pinned("house-tools", SOURCE, commit, Some(&first.id))
            .await
            .unwrap_err();
        assert_eq!(
            invalid_text(err),
            "house-tools in the Library is another plugin of that repository"
        );
    }
    assert_eq!(plugin_row(&rig, &first.id).await, row);
    assert_eq!(rig.store.get_library_item(&first.id).await.unwrap(), first);
}
