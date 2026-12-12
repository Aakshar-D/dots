//! Opening and installing a kit file on a member's PC (account kit spec §7 and §12): nothing
//! is installed before the person says the signer is their admin, an older kit and a changed
//! file are refused, code waits for a yes by name, and nothing of the person's own is
//! overwritten.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::fake_github::{tar_gz, Entry, FakeGitHub};
use dots_core::accounts::{
    KitAnswer, KitContext, KitInstalled, KitPick, KitPicks, KitPluginPick, KitRepo, OfferState,
};
use dots_core::library::{
    LibraryConfig, LibraryItem, LibraryKind, McpServerConfig, PluginConfig, SkillConfig,
};
use dots_core::model::DotSpec;
use dots_core::{Config, Error, Runtime};
use tempfile::TempDir;

const ORG: &str = "acme-eng";
const SKILL: &str =
    "---\nname: notes\ndescription: Writes release notes.\n---\nWrite them short.\n";

async fn start(dir: &Path, name: &str) -> Runtime {
    let mut cfg = Config::new(dir.join(name));
    cfg.port = 0;
    cfg.claude_path = Some(PathBuf::from(env!("CARGO_BIN_EXE_fake-claude")));
    Runtime::start(cfg).await.unwrap()
}

fn write(dir: &Path, path: &str, text: &str) {
    let file = dir.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

fn pick(name: &str) -> KitPick {
    KitPick {
        name: name.to_string(),
        required: false,
    }
}

async fn add(rt: &Runtime, name: &str, config: LibraryConfig) {
    rt.library().add(name, config, None).await.unwrap();
}

/// An admin's Sage with a skill, two apps and a sol, and the picks of a kit that holds them.
async fn admin(dir: &Path, name: &str) -> (Runtime, KitPicks) {
    let rt = start(dir, name).await;
    rt.set_profile("Asha Rao", "admin@acme.com").await.unwrap();
    let folder = dir.join(format!("{name}-skill"));
    write(&folder, "SKILL.md", SKILL);
    write(&folder, "reference/tone.md", "Plain words.\n");
    add(
        &rt,
        "release-notes",
        LibraryConfig::Skill(SkillConfig {
            path: folder.to_string_lossy().into_owned(),
        }),
    )
    .await;
    add(
        &rt,
        "github",
        LibraryConfig::McpServer(McpServerConfig::Http {
            url: "https://api.githubcopilot.com/mcp".into(),
            headers: BTreeMap::from([(
                "Authorization".to_string(),
                "Bearer ${GITHUB_TOKEN}".to_string(),
            )]),
        }),
    )
    .await;
    add(
        &rt,
        "files",
        LibraryConfig::McpServer(McpServerConfig::Stdio {
            command: "npx".into(),
            args: vec!["-y".into(), "@acme/files-mcp".into()],
            cwd: None,
            env: BTreeMap::from([("FILES_KEY".to_string(), "${FILES_KEY}".to_string())]),
        }),
    )
    .await;
    let sol = rt
        .create_dot(
            DotSpec::new("reviewer", "Review each change.", ""),
            None,
            None,
        )
        .await
        .unwrap();
    let picks = KitPicks {
        org_id: ORG.to_string(),
        skills: vec![pick("release-notes")],
        apps: vec![pick("github"), pick("files")],
        context: vec![KitContext {
            name: "house-rules".into(),
            required: true,
            text: "Ask before a deploy.".into(),
        }],
        sols: vec![sol.id],
        ..KitPicks::default()
    };
    (rt, picks)
}

async fn save(rt: &Runtime, picks: &KitPicks, dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(format!("{name}.sage-kit.json"));
    rt.kit_save(picks.clone(), &path).await.unwrap();
    path
}

/// The person's yes to the kit at `path` as it is now.
async fn yes(rt: &Runtime, path: &Path, trust: bool, run: &[&str]) -> KitAnswer {
    let offer = rt.kit_open(path).await.unwrap();
    KitAnswer {
        hash: offer.hash,
        signer_key: offer.signer_key,
        trust_signer: trust,
        run: run.iter().map(|key| key.to_string()).collect(),
    }
}

fn names(notes: &[dots_core::accounts::ItemNote]) -> Vec<(&str, &str)> {
    notes
        .iter()
        .map(|note| (note.kind.as_str(), note.name.as_str()))
        .collect()
}

async fn library(rt: &Runtime) -> Vec<(LibraryKind, String)> {
    let mut items: Vec<(LibraryKind, String)> = rt
        .store()
        .list_library_items()
        .await
        .unwrap()
        .into_iter()
        .map(|item| (item.kind(), item.name))
        .collect();
    items.sort_by(|a, b| a.1.cmp(&b.1));
    items
}

async fn sols(rt: &Runtime) -> Vec<String> {
    let dots = rt.store().list_dots().await.unwrap();
    dots.into_iter().map(|dot| dot.spec.name).collect()
}

fn dirs() -> TempDir {
    tempfile::tempdir().unwrap()
}

#[tokio::test]
async fn a_kit_installs_after_the_person_says_the_signer_is_their_admin() {
    let dir = dirs();
    let (admin_rt, picks) = admin(dir.path(), "admin").await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let me = admin_rt.identity().await.unwrap();
    let rt = start(dir.path(), "member").await;

    // What the person is shown. Nothing is installed by looking.
    let offer = rt.kit_open(&path).await.unwrap();
    assert_eq!(offer.state, OfferState::New);
    assert!(!offer.trusted);
    assert_eq!(offer.other_signers, []);
    assert_eq!(offer.last_seq, None);
    assert_eq!(offer.signer_fingerprint, me.fingerprint);
    assert_eq!(offer.signer_name, "Asha Rao");
    assert_eq!((offer.kit.org_id.as_str(), offer.kit.seq), (ORG, 1));
    let code: Vec<(&str, &str)> = offer
        .code
        .iter()
        .map(|code| (code.key.as_str(), code.what.as_str()))
        .collect();
    assert_eq!(
        code,
        [(
            "app:files",
            "starts the program: npx -y @acme/files-mcp; with FILES_KEY=${FILES_KEY}"
        )]
    );
    assert_eq!(library(&rt).await, []);

    // Without "this signer is my admin", nothing.
    let e = rt
        .kit_install(&path, yes(&rt, &path, false, &[]).await)
        .await
        .unwrap_err();
    assert!(matches!(e, Error::NotAllowed(_)), "{e:?}");
    // A yes to another file than this one, nothing.
    let mut other = yes(&rt, &path, true, &[]).await;
    other.hash = "0".repeat(64);
    let e = rt.kit_install(&path, other).await.unwrap_err();
    assert!(matches!(e, Error::Conflict(_)), "{e:?}");
    assert_eq!(library(&rt).await, []);
    assert_eq!(sols(&rt).await, Vec::<String>::new());
    assert!(!rt.kit_open(&path).await.unwrap().trusted);

    // The yes: everything but the app that starts a program.
    let done: KitInstalled = rt
        .kit_install(&path, yes(&rt, &path, true, &[]).await)
        .await
        .unwrap();
    assert_eq!((done.org_id.as_str(), done.seq), (ORG, 1));
    assert_eq!(
        names(&done.installed),
        [
            ("skill", "release-notes"),
            ("context", "house-rules"),
            ("app", "github"),
            ("sol", "reviewer"),
        ]
    );
    assert_eq!(names(&done.waiting), [("app", "files")]);
    assert_eq!(names(&done.skipped), []);
    assert_eq!(done.missing_variables, ["FILES_KEY", "GITHUB_TOKEN"]);
    assert_eq!(
        library(&rt).await,
        [
            (LibraryKind::McpServer, "github".to_string()),
            (LibraryKind::Context, "house-rules".to_string()),
            (LibraryKind::Skill, "release-notes".to_string()),
        ]
    );

    // The skill is a folder of this Sage's own, with the files of the kit.
    let skill = rt
        .store()
        .find_library_item(LibraryKind::Skill, "release-notes")
        .await
        .unwrap()
        .unwrap();
    let LibraryConfig::Skill(config) = &skill.config else {
        panic!("not a skill");
    };
    let folder = PathBuf::from(&config.path);
    assert!(folder.starts_with(dir.path().join("member")), "{folder:?}");
    assert_eq!(
        std::fs::read_to_string(folder.join("reference").join("tone.md")).unwrap(),
        "Plain words.\n"
    );
    // The sol is switched off, in a folder on this PC, not the admin's.
    let dots = rt.store().list_dots().await.unwrap();
    assert_eq!(dots.len(), 1);
    assert!(!dots[0].spec.enabled);
    assert!(Path::new(&dots[0].spec.workdir).starts_with(dir.path().join("member")));

    // Opened again: the signer is trusted, and it is the kit that is installed.
    let offer = rt.kit_open(&path).await.unwrap();
    assert!(offer.trusted);
    assert_eq!((offer.state, offer.last_seq), (OfferState::Same, Some(1)));

    // The app's command, allowed by name: installed, and nothing is made twice.
    let done = rt
        .kit_install(&path, yes(&rt, &path, false, &["app:files"]).await)
        .await
        .unwrap();
    assert_eq!(names(&done.waiting), []);
    assert_eq!(names(&done.skipped), []);
    assert!(names(&done.installed).contains(&("app", "files")));
    let files = rt
        .store()
        .find_library_item(LibraryKind::McpServer, "files")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        files.config,
        LibraryConfig::McpServer(McpServerConfig::Stdio {
            command: "npx".into(),
            args: vec!["-y".into(), "@acme/files-mcp".into()],
            cwd: None,
            env: BTreeMap::from([("FILES_KEY".to_string(), "${FILES_KEY}".to_string())]),
        })
    );
    assert_eq!(sols(&rt).await, ["reviewer"]);
    assert_eq!(library(&rt).await.len(), 4);
    admin_rt.shutdown();
    rt.shutdown();
}

#[tokio::test]
async fn nothing_of_the_persons_own_is_overwritten() {
    let dir = dirs();
    let (admin_rt, picks) = admin(dir.path(), "admin").await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let rt = start(dir.path(), "member").await;
    // The person has a skill and a sol of the kit's names already.
    let own = dir.path().join("my-skill");
    write(
        &own,
        "SKILL.md",
        "---\nname: mine\ndescription: My own notes.\n---\nMine.\n",
    );
    add(
        &rt,
        "release-notes",
        LibraryConfig::Skill(SkillConfig {
            path: own.to_string_lossy().into_owned(),
        }),
    )
    .await;
    rt.create_dot(DotSpec::new("reviewer", "My own reviewer.", ""), None, None)
        .await
        .unwrap();

    let done = rt
        .kit_install(&path, yes(&rt, &path, true, &["app:files"]).await)
        .await
        .unwrap();
    assert_eq!(
        names(&done.skipped),
        [("skill", "release-notes"), ("sol", "reviewer")]
    );
    assert!(done.skipped[0].why.contains("yours was left as it is"));
    assert_eq!(
        names(&done.installed),
        [
            ("context", "house-rules"),
            ("app", "github"),
            ("app", "files")
        ]
    );
    assert!(std::fs::read_to_string(own.join("SKILL.md"))
        .unwrap()
        .contains("My own notes."));
    assert!(!own.join("reference").exists());
    let dots = rt.store().list_dots().await.unwrap();
    assert_eq!(dots.len(), 1);
    assert_eq!(dots[0].spec.instructions, "My own reviewer.");

    // A later kit does not take them over either.
    let path = save(&admin_rt, &picks, dir.path(), "kit-2").await;
    let done = rt
        .kit_install(&path, yes(&rt, &path, false, &["app:files"]).await)
        .await
        .unwrap();
    assert_eq!(done.seq, 2);
    assert_eq!(
        names(&done.skipped),
        [("skill", "release-notes"), ("sol", "reviewer")]
    );
    admin_rt.shutdown();
    rt.shutdown();
}

#[tokio::test]
async fn an_older_kit_a_changed_file_and_a_new_signer_are_caught() {
    let dir = dirs();
    let (admin_rt, mut picks) = admin(dir.path(), "admin").await;
    let first = save(&admin_rt, &picks, dir.path(), "first").await;
    picks.context[0].text = "Ask twice before a deploy.".into();
    let second = save(&admin_rt, &picks, dir.path(), "second").await;
    let rt = start(dir.path(), "member").await;
    rt.kit_install(&second, yes(&rt, &second, true, &[]).await)
        .await
        .unwrap();
    // The newer kit's text replaced the older one's in the folder Sage keeps.
    let context = rt
        .store()
        .find_library_item(LibraryKind::Context, "house-rules")
        .await
        .unwrap()
        .unwrap();
    let LibraryConfig::Context(config) = &context.config else {
        panic!("not context");
    };
    let rules = Path::new(&config.path).join("house-rules.md");
    assert_eq!(
        std::fs::read_to_string(&rules).unwrap(),
        "Ask twice before a deploy."
    );

    // An older kit, though its signer is trusted and its signature holds.
    let offer = rt.kit_open(&first).await.unwrap();
    assert!(offer.trusted);
    assert_eq!((offer.state, offer.last_seq), (OfferState::Older, Some(2)));
    let e = rt
        .kit_install(&first, yes(&rt, &first, false, &[]).await)
        .await
        .unwrap_err();
    match e {
        Error::Invalid(why) => assert!(why.contains("older"), "{why}"),
        other => panic!("expected Invalid, got {other:?}"),
    }
    assert_eq!(
        std::fs::read_to_string(&rules).unwrap(),
        "Ask twice before a deploy."
    );

    // A file changed after it was signed.
    let changed = dir.path().join("changed.sage-kit.json");
    let text = std::fs::read_to_string(&second).unwrap();
    assert!(text.contains("Ask twice"));
    std::fs::write(&changed, text.replace("Ask twice", "Never ask")).unwrap();
    let e = rt.kit_open(&changed).await.unwrap_err();
    match e {
        Error::Invalid(why) => assert!(why.contains("not signed"), "{why}"),
        other => panic!("expected Invalid, got {other:?}"),
    }
    // A file that is no kit file.
    let none = dir.path().join("none.sage-kit.json");
    std::fs::write(&none, "hello").unwrap();
    assert!(matches!(
        rt.kit_open(&none).await.unwrap_err(),
        Error::Invalid(_)
    ));

    // Someone else signs a kit for the same org id: the person is told the signer is new,
    // and who they trusted before.
    let (other_rt, other_picks) = admin(dir.path(), "other").await;
    let theirs = save(&other_rt, &other_picks, dir.path(), "theirs").await;
    let offer = rt.kit_open(&theirs).await.unwrap();
    assert!(!offer.trusted);
    assert_eq!(offer.other_signers.len(), 1);
    assert_eq!(
        offer.other_signers[0].fingerprint,
        admin_rt.identity().await.unwrap().fingerprint
    );
    let e = rt
        .kit_install(&theirs, yes(&rt, &theirs, false, &[]).await)
        .await
        .unwrap_err();
    assert!(matches!(e, Error::NotAllowed(_)), "{e:?}");
    // Even with a yes, their kit is #1 and older than the installed #2: it is refused, and a
    // refused kit leaves no trusted signer behind.
    let e = rt
        .kit_install(&theirs, yes(&rt, &theirs, true, &[]).await)
        .await
        .unwrap_err();
    assert!(matches!(e, Error::Invalid(_)), "{e:?}");
    assert!(!rt.kit_open(&theirs).await.unwrap().trusted);
    assert_eq!(rt.kit_open(&second).await.unwrap().state, OfferState::Same);
    admin_rt.shutdown();
    other_rt.shutdown();
    rt.shutdown();
}

#[tokio::test]
async fn a_sol_with_wider_rights_waits_for_a_yes_by_name() {
    use dots_core::policy::{Policy, Preset};
    let dir = dirs();
    let (admin_rt, mut picks) = admin(dir.path(), "admin").await;
    let mut spec = DotSpec::new("deployer", "Deploy when asked.", "");
    spec.policy = Policy::preset(Preset::Trusted);
    let wide = admin_rt.create_dot(spec, None, None).await.unwrap();
    picks.sols.push(wide.id);
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let rt = start(dir.path(), "member").await;

    let offer = rt.kit_open(&path).await.unwrap();
    let asked: Vec<(&str, &str)> = offer
        .code
        .iter()
        .filter(|code| code.kind == "sol")
        .map(|code| (code.key.as_str(), code.what.as_str()))
        .collect();
    assert_eq!(
        asked,
        [(
            "sol:deployer",
            "its permissions are trusted, not a new sol's"
        )]
    );

    // Not allowed by name: the plain sol is made, the wide one waits.
    let answer = yes(&rt, &path, true, &[]).await;
    let report = rt.kit_install(&path, answer).await.unwrap();
    assert_eq!(sols(&rt).await, ["reviewer"]);
    assert!(names(&report.waiting).contains(&("sol", "deployer")));

    // Allowed: it is made, switched off.
    let answer = yes(&rt, &path, false, &["sol:deployer"]).await;
    let report = rt.kit_install(&path, answer).await.unwrap();
    assert!(names(&report.installed).contains(&("sol", "deployer")));
    let dots = rt.store().list_dots().await.unwrap();
    let made = dots.iter().find(|dot| dot.spec.name == "deployer").unwrap();
    assert!(!made.spec.enabled);
    assert_eq!(made.spec.policy.preset, Preset::Trusted);
}

#[tokio::test]
async fn a_kit_for_a_joined_account_is_signed_by_its_owner_or_an_admin() {
    use dots_core::vault::org::{BaoAuth, MemberRow, OpenBaoSettings, OrgRow, SourceSettings};
    // Someone else's Sage ID.
    const OWNER: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    let dir = dirs();
    let (admin_rt, picks) = admin(dir.path(), "admin").await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let rt = start(dir.path(), "member").await;
    let account = |policy_key: &str| OrgRow {
        id: ORG.into(),
        name: "Acme Engineering".into(),
        source: SourceSettings::OpenBao(OpenBaoSettings {
            address: "https://bao.acme.example".into(),
            mount: "kv".into(),
            path: "teams/eng".into(),
            auth: BaoAuth::Userpass,
            auth_mount: None,
            namespace: None,
        }),
        policy_key: policy_key.into(),
        last_issued_at: None,
        last_fetch_at: None,
        joined_at: "2026-10-22T09:00:00.000Z".into(),
        member: MemberRow::default(),
        pending_request: None,
    };

    // This PC joined the account, and its owner is someone else: a kit for it signed by
    // anyone else is refused before the person is asked to trust a fingerprint.
    rt.store().add_org(&account(OWNER)).await.unwrap();
    let why = rt.kit_open(&path).await.unwrap_err();
    assert!(
        matches!(&why, Error::NotAllowed(text) if text.contains("neither its owner nor one of its admins")),
        "{why:?}"
    );
    let answer = KitAnswer {
        hash: "any".into(),
        signer_key: "any".into(),
        trust_signer: true,
        run: vec![],
    };
    let refused = rt.kit_install(&path, answer).await;
    assert!(matches!(refused, Err(Error::NotAllowed(_))), "{refused:?}");
    assert_eq!(library(&rt).await, []);

    // Signed by the account's owner: it opens as any kit does.
    rt.store().remove_org(ORG).await.unwrap();
    let owner = admin_rt.identity().await.unwrap().public_key;
    rt.store().add_org(&account(&owner)).await.unwrap();
    assert_eq!(rt.kit_open(&path).await.unwrap().state, OfferState::New);
}

// ---- a plugin of a repository on GitHub (account kit spec §12, add from GitHub spec §12) ----

const HOUSE: &str = "https://github.com/acme/house-tools";
const SHA: &str = "1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b";
const SHA2: &str = "2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c";
const SKILL_MD: &str = "---\nname: s\ndescription: Does a thing.\n---\nBody.\n";
const HOOKS_JSON: &str =
    r#"{"hooks":{"PostToolUse":[{"hooks":[{"type":"command","command":"echo hi"}]}]}}"#;
const MARKET: &str = r#"{"name":"m","plugins":[{"name":"a","source":"./plugins/a"},{"name":"b","source":"./plugins/b"}]}"#;

/// A member's Sage whose GitHub is `fake`.
async fn start_on(dir: &Path, name: &str, fake: &FakeGitHub) -> Runtime {
    let mut cfg = Config::new(dir.join(name));
    cfg.port = 0;
    cfg.claude_path = Some(PathBuf::from(env!("CARGO_BIN_EXE_fake-claude")));
    cfg.github = Some((fake.api(), fake.codeload()));
    Runtime::start(cfg).await.unwrap()
}

/// `acme/house-tools` with `files`, the commit `sha` in the main branch's history.
fn serve(fake: &FakeGitHub, sha: &str, files: &[(&str, &str)], status: &str) {
    let entries: Vec<Entry> = files
        .iter()
        .map(|(path, text)| Entry::File(path, text.as_bytes()))
        .collect();
    serve_entries(fake, sha, &entries, status);
}

fn serve_entries(fake: &FakeGitHub, sha: &str, entries: &[Entry], status: &str) {
    fake.repo("acme", "house-tools", "main");
    fake.compare("acme", "house-tools", sha, status);
    fake.archive("acme", "house-tools", sha, tar_gz(sha, entries));
}

fn root_plugin(hooks: bool) -> Vec<(&'static str, &'static str)> {
    let mut files = vec![
        (".claude-plugin/plugin.json", r#"{"name":"house-tools"}"#),
        ("skills/s/SKILL.md", SKILL_MD),
    ];
    if hooks {
        files.push(("hooks/hooks.json", HOOKS_JSON));
    }
    files
}

fn market() -> Vec<(&'static str, &'static str)> {
    vec![
        (".claude-plugin/marketplace.json", MARKET),
        ("plugins/a/.claude-plugin/plugin.json", r#"{"name":"a"}"#),
        ("plugins/a/skills/s/SKILL.md", SKILL_MD),
        ("plugins/b/.claude-plugin/plugin.json", r#"{"name":"b"}"#),
        ("plugins/b/skills/s/SKILL.md", SKILL_MD),
    ]
}

/// An admin's Sage with a plugin `name` (with hooks when asked) and the picks of a kit that
/// names it as `source` at `commit`.
async fn repo_admin(
    dir: &Path,
    who: &str,
    name: &str,
    source: &str,
    commit: &str,
    hooks: bool,
) -> (Runtime, KitPicks) {
    let rt = start(dir, who).await;
    rt.set_profile("Asha Rao", "admin@acme.com").await.unwrap();
    let folder = dir.join(format!("{who}-plugin"));
    write(
        &folder,
        ".claude-plugin/plugin.json",
        &format!(r#"{{"name":"{name}"}}"#),
    );
    write(&folder, "skills/s/SKILL.md", SKILL_MD);
    if hooks {
        write(&folder, "hooks/hooks.json", HOOKS_JSON);
    }
    add(
        &rt,
        name,
        LibraryConfig::Plugin(PluginConfig {
            path: folder.to_string_lossy().into_owned(),
            installed_id: None,
            run_hooks: false,
        }),
    )
    .await;
    let picks = KitPicks {
        org_id: ORG.to_string(),
        plugins: vec![KitPluginPick {
            name: name.to_string(),
            required: false,
            repo: Some(KitRepo {
                source: source.to_string(),
                commit: commit.to_string(),
            }),
        }],
        ..KitPicks::default()
    };
    (rt, picks)
}

async fn plugin_item(rt: &Runtime, name: &str) -> Option<LibraryItem> {
    rt.store()
        .find_library_item(LibraryKind::Plugin, name)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_repo_plugin_offers_fetch_and_never_its_hooks() {
    let dir = dirs();
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, true).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    let rt = start_on(dir.path(), "member", &fake).await;

    let offer = rt.kit_open(&path).await.unwrap();
    assert!(offer.kit.plugins[0].hooks, "the kit says it has hooks");
    let code: Vec<(&str, &str, &str)> = offer
        .code
        .iter()
        .map(|c| (c.key.as_str(), c.kind.as_str(), c.what.as_str()))
        .collect();
    assert_eq!(
        code,
        [(
            "fetch:house-tools",
            "plugin",
            "downloads the plugin from acme/house-tools at 1a2b3c4 and adds it"
        )]
    );
    // Looking fetches nothing.
    assert!(fake.requests().is_empty());
}

#[tokio::test]
async fn what_the_kit_says_of_a_repository_is_cleaned_for_display() {
    use dots_core::accounts::{code_items, Kit, KitPlugin, PluginFrom};
    let kit = |source: &str, commit: &str| Kit {
        v: 1,
        org_id: ORG.into(),
        issued_at: String::new(),
        seq: 1,
        skills: Vec::new(),
        plugins: vec![KitPlugin {
            name: "house-tools".into(),
            required: false,
            hooks: true,
            from: PluginFrom::Repo {
                source: source.into(),
                commit: commit.into(),
            },
        }],
        apps: Vec::new(),
        context: Vec::new(),
        env: Vec::new(),
        sols: Vec::new(),
    };
    let what = |source: &str, commit: &str| code_items(&kit(source, commit))[0].what.clone();
    // A GitHub link is shown as owner/repo; anything else as written, cleaned and cut.
    assert_eq!(
        what(HOUSE, SHA),
        "downloads the plugin from acme/house-tools at 1a2b3c4 and adds it"
    );
    let shown = what("https://gitlab.com/a\u{1b}[2J/\u{202e}x\ny", "ab");
    assert!(
        !shown.chars().any(|c| c.is_control() || c == '\u{202e}'),
        "{shown:?}"
    );
    assert!(shown.contains("gitlab.com"));
    assert!(shown.ends_with("at ab and adds it"), "{shown}");
    let long = what(&format!("https://gitlab.com/{}", "a".repeat(500)), SHA);
    assert!(long.chars().count() < 300, "{}", long.chars().count());
}

#[tokio::test]
async fn without_fetch_allowed_it_waits() {
    let dir = dirs();
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, true).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &root_plugin(true), "identical");
    let rt = start_on(dir.path(), "member", &fake).await;

    let report = rt
        .kit_install(&path, yes(&rt, &path, true, &[]).await)
        .await
        .unwrap();
    assert_eq!(names(&report.waiting), [("plugin", "house-tools")]);
    assert!(
        report.waiting[0].why.contains("allow fetch:house-tools"),
        "{}",
        report.waiting[0].why
    );
    assert!(report.installed.is_empty() && report.skipped.is_empty());
    assert!(plugin_item(&rt, "house-tools").await.is_none());
    assert!(fake.requests().is_empty());
}

#[tokio::test]
async fn allowing_only_plugin_does_not_fetch() {
    let dir = dirs();
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, true).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &root_plugin(true), "identical");
    let rt = start_on(dir.path(), "member", &fake).await;

    let answer = yes(&rt, &path, true, &["plugin:house-tools"]).await;
    let report = rt.kit_install(&path, answer).await.unwrap();
    assert_eq!(names(&report.waiting), [("plugin", "house-tools")]);
    assert!(report.waiting[0].why.contains("allow fetch:house-tools"));
    assert!(plugin_item(&rt, "house-tools").await.is_none());
    assert!(fake.requests().is_empty(), "{:?}", fake.requests());
}

#[tokio::test]
async fn with_fetch_allowed_it_is_added_hooks_off() {
    let dir = dirs();
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, true).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &root_plugin(true), "identical");
    let rt = start_on(dir.path(), "member", &fake).await;

    // The answer also allows the hooks by name: they stay off.
    let answer = yes(
        &rt,
        &path,
        true,
        &["fetch:house-tools", "plugin:house-tools"],
    )
    .await;
    let report = rt.kit_install(&path, answer).await.unwrap();
    assert_eq!(names(&report.installed), [("plugin", "house-tools")]);
    assert!(
        report.waiting.is_empty() && report.skipped.is_empty(),
        "{report:?}"
    );
    assert!(
        report.installed[0].why.contains("; see View check"),
        "{}",
        report.installed[0].why
    );
    assert!(report.installed[0].why.contains("warning"));
    let item = plugin_item(&rt, "house-tools").await.unwrap();
    let LibraryConfig::Plugin(config) = &item.config else {
        panic!("a plugin")
    };
    assert!(!config.run_hooks);
    assert_eq!(config.installed_id, None);
    assert!(config.path.contains("acme-house-tools-1a2b3c4d5e6f"));
    let row = rt.store().library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(
        (
            row.source.as_str(),
            row.commit.as_str(),
            row.ref_name.clone()
        ),
        (HOUSE, SHA, None)
    );
    // The report of the check is kept with it.
    let stored: dots_core::fetch::Report = serde_json::from_str(&row.report).unwrap();
    assert!(!stored.warnings.is_empty());
    // The commit was compared with the main branch.
    assert!(fake.requests().iter().any(|r| r.contains("/compare/")));
    // Nothing was left in the holding folder.
    let fetched = dir.path().join("member").join("fetched");
    let dots: Vec<String> = std::fs::read_dir(&fetched)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(dots.is_empty(), "{dots:?}");
}

#[tokio::test]
async fn a_fork_commit_is_left_out() {
    let dir = dirs();
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, false).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &root_plugin(false), "diverged");
    let rt = start_on(dir.path(), "member", &fake).await;

    let answer = yes(&rt, &path, true, &["fetch:house-tools"]).await;
    let report = rt.kit_install(&path, answer).await.unwrap();
    assert_eq!(names(&report.skipped), [("plugin", "house-tools")]);
    assert!(
        report.skipped[0]
            .why
            .contains("not in the main branch of acme/house-tools"),
        "{}",
        report.skipped[0].why
    );
    assert!(plugin_item(&rt, "house-tools").await.is_none());
    assert!(fake.requests().iter().all(|r| !r.contains("/tar.gz/")));
}

#[tokio::test]
async fn a_block_leaves_it_out_with_the_reason() {
    let dir = dirs();
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, false).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    serve_entries(
        &fake,
        SHA,
        &[
            Entry::File(".claude-plugin/plugin.json", br#"{"name":"house-tools"}"#),
            Entry::File("skills/s/SKILL.md", SKILL_MD.as_bytes()),
            Entry::Symlink("skills/s/link", "SKILL.md"),
        ],
        "identical",
    );
    let rt = start_on(dir.path(), "member", &fake).await;

    let answer = yes(&rt, &path, true, &["fetch:house-tools"]).await;
    let report = rt.kit_install(&path, answer).await.unwrap();
    assert_eq!(names(&report.skipped), [("plugin", "house-tools")]);
    assert!(
        report.skipped[0].why.contains("skills/s/link"),
        "{}",
        report.skipped[0].why
    );
    assert!(plugin_item(&rt, "house-tools").await.is_none());
    let fetched = dir.path().join("member").join("fetched");
    let left: Vec<String> = std::fs::read_dir(&fetched)
        .map(|r| {
            r.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}

#[tokio::test]
async fn a_marketplace_root_is_matched_by_name() {
    let dir = dirs();
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &market(), "identical");

    let (admin_rt, picks) = repo_admin(dir.path(), "admin-b", "b", HOUSE, SHA, false).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit-b").await;
    let rt = start_on(dir.path(), "member-b", &fake).await;
    let answer = yes(&rt, &path, true, &["fetch:b"]).await;
    let report = rt.kit_install(&path, answer).await.unwrap();
    assert_eq!(names(&report.installed), [("plugin", "b")]);
    let item = plugin_item(&rt, "b").await.unwrap();
    let LibraryConfig::Plugin(config) = &item.config else {
        panic!("a plugin")
    };
    assert!(
        config.path.replace('\\', "/").ends_with("plugins/b"),
        "{}",
        config.path
    );
    let row = rt.store().library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.item_key, "plugin:plugins/b");

    let (admin_rt, picks) = repo_admin(dir.path(), "admin-c", "zzz", HOUSE, SHA, false).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit-c").await;
    let rt = start_on(dir.path(), "member-c", &fake).await;
    let answer = yes(&rt, &path, true, &["fetch:zzz"]).await;
    let report = rt.kit_install(&path, answer).await.unwrap();
    assert_eq!(names(&report.skipped), [("plugin", "zzz")]);
    assert!(report.skipped[0]
        .why
        .contains("zzz is not in that repository"));
    assert!(plugin_item(&rt, "zzz").await.is_none());
}

#[tokio::test]
async fn the_kit_report_shows_the_repositorys_reason_escaped_and_cut() {
    let dir = dirs();
    let fake = FakeGitHub::start().await;
    // The entry of the kit's plugin names a source that is not there: 100 KB with hidden
    // characters, which the reason quotes.
    let source = format!("./\u{200b}\u{e0041}{}", "x".repeat(100_000));
    let market = serde_json::json!({"name": "m", "plugins": [
        {"name": "house-tools", "source": source},
        {"name": "a", "source": "./plugins/a"},
    ]})
    .to_string();
    serve(
        &fake,
        SHA,
        &[
            (".claude-plugin/marketplace.json", &market),
            ("plugins/a/.claude-plugin/plugin.json", r#"{"name":"a"}"#),
            ("plugins/a/skills/s/SKILL.md", SKILL_MD),
        ],
        "identical",
    );
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, false).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let rt = start_on(dir.path(), "member", &fake).await;
    let answer = yes(&rt, &path, true, &["fetch:house-tools"]).await;
    let report = rt.kit_install(&path, answer).await.unwrap();
    assert_eq!(names(&report.skipped), [("plugin", "house-tools")]);
    let why = &report.skipped[0].why;
    assert!(why.contains("house-tools cannot be added"), "{why:.300}");
    assert!(!why.chars().any(common::fetch_rig::unseen), "{why:.300}");
    assert!(why.chars().count() < 700, "{}", why.chars().count());
}

#[tokio::test]
async fn the_same_kit_again_needs_no_github() {
    let dir = dirs();
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, false).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &root_plugin(true), "identical");
    let rt = start_on(dir.path(), "member", &fake).await;
    let allow = ["fetch:house-tools"];
    let report = rt
        .kit_install(&path, yes(&rt, &path, true, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.installed), [("plugin", "house-tools")]);
    let first_why = report.installed[0].why.clone();
    let item = plugin_item(&rt, "house-tools").await.unwrap();
    let asked = fake.requests().len();

    // Again: no request at all, and done with the stored warnings.
    let report = rt
        .kit_install(&path, yes(&rt, &path, false, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.installed), [("plugin", "house-tools")]);
    assert_eq!(report.installed[0].why, first_why);
    assert_eq!(fake.requests().len(), asked, "{:?}", fake.requests());

    // With GitHub out of reach: still done, still untouched.
    drop(fake);
    let report = rt
        .kit_install(&path, yes(&rt, &path, false, &allow).await)
        .await
        .unwrap();
    assert_eq!(
        names(&report.installed),
        [("plugin", "house-tools")],
        "{report:?}"
    );
    assert!(report.skipped.is_empty(), "{report:?}");
    assert_eq!(plugin_item(&rt, "house-tools").await.unwrap(), item);
}

#[tokio::test]
async fn a_bare_server_repository_is_not_added_through_a_kit() {
    let dir = dirs();
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "files", HOUSE, SHA, false).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    serve(
        &fake,
        SHA,
        &[
            (
                ".mcp.json",
                r#"{"mcpServers":{"files":{"command":"node","args":["srv.js"]}}}"#,
            ),
            ("srv.js", "x\n"),
        ],
        "identical",
    );
    let rt = start_on(dir.path(), "member", &fake).await;
    let answer = yes(&rt, &path, true, &["fetch:files", "app:files"]).await;
    let report = rt.kit_install(&path, answer).await.unwrap();
    assert_eq!(names(&report.skipped), [("plugin", "files")]);
    assert_eq!(library(&rt).await, []);
}

#[tokio::test]
async fn a_source_that_is_not_a_bare_github_repository_waits() {
    for source in [
        "https://gitlab.com/acme/house-tools",
        "https://github.com/acme/house-tools/tree/main",
    ] {
        let dir = dirs();
        let (admin_rt, picks) =
            repo_admin(dir.path(), "admin", "house-tools", source, SHA, false).await;
        let path = save(&admin_rt, &picks, dir.path(), "kit").await;
        let fake = FakeGitHub::start().await;
        serve(&fake, SHA, &root_plugin(false), "identical");
        let rt = start_on(dir.path(), "member", &fake).await;
        // Allowed or not, it waits for a Sage that can: the reason is the same.
        for run in [&[][..], &["fetch:house-tools"][..]] {
            let answer = yes(&rt, &path, true, run).await;
            let report = rt.kit_install(&path, answer).await.unwrap();
            assert_eq!(
                names(&report.waiting),
                [("plugin", "house-tools")],
                "{source}"
            );
            assert!(
                report.waiting[0]
                    .why
                    .contains("this Sage fetches plugins from GitHub only"),
                "{}",
                report.waiting[0].why
            );
        }
        assert!(plugin_item(&rt, "house-tools").await.is_none());
        assert!(fake.requests().is_empty(), "{:?}", fake.requests());
    }
}

#[tokio::test]
async fn a_newer_kit_replaces_the_commit() {
    let dir = dirs();
    let (admin_rt, mut picks) =
        repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, false).await;
    let path1 = save(&admin_rt, &picks, dir.path(), "kit1").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &root_plugin(false), "identical");
    serve(&fake, SHA2, &root_plugin(false), "identical");
    let rt = start_on(dir.path(), "member", &fake).await;

    let allow = ["fetch:house-tools"];
    let report = rt
        .kit_install(&path1, yes(&rt, &path1, true, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.installed), [("plugin", "house-tools")]);
    let first = plugin_item(&rt, "house-tools").await.unwrap();

    // The person switches the hooks on.
    let LibraryConfig::Plugin(config) = &first.config else {
        panic!("a plugin")
    };
    let on = rt
        .library()
        .update(
            &first.id,
            LibraryConfig::Plugin(PluginConfig {
                run_hooks: true,
                ..config.clone()
            }),
        )
        .await
        .unwrap();

    // The same kit again: done, and untouched.
    let report = rt
        .kit_install(&path1, yes(&rt, &path1, false, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.installed), [("plugin", "house-tools")]);
    assert_eq!(plugin_item(&rt, "house-tools").await.unwrap(), on);

    // A newer kit with another commit: replaced, hooks off again.
    picks.plugins[0].repo.as_mut().unwrap().commit = SHA2.to_string();
    let path2 = save(&admin_rt, &picks, dir.path(), "kit2").await;
    let report = rt
        .kit_install(&path2, yes(&rt, &path2, false, &allow).await)
        .await
        .unwrap();
    assert_eq!(
        names(&report.installed),
        [("plugin", "house-tools")],
        "{report:?}"
    );
    let item = plugin_item(&rt, "house-tools").await.unwrap();
    assert_eq!(item.id, first.id);
    let LibraryConfig::Plugin(config) = &item.config else {
        panic!("a plugin")
    };
    assert!(!config.run_hooks);
    assert!(config.path.contains("2b3c4d5e6f1a"), "{}", config.path);
    let row = rt.store().library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.commit, SHA2);
    // The same commit again, with the hooks on by hand: untouched.
    let on = rt
        .library()
        .update(
            &item.id,
            LibraryConfig::Plugin(PluginConfig {
                run_hooks: true,
                ..config.clone()
            }),
        )
        .await
        .unwrap();
    let report = rt
        .kit_install(&path2, yes(&rt, &path2, false, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.installed), [("plugin", "house-tools")]);
    assert_eq!(plugin_item(&rt, "house-tools").await.unwrap(), on);
}

#[tokio::test]
async fn a_kit_cannot_replace_an_item_from_elsewhere() {
    let dir = dirs();
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, false).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &root_plugin(false), "identical");
    let allow = ["fetch:house-tools"];

    // One the person added by hand.
    let rt = start_on(dir.path(), "member", &fake).await;
    let folder = dir.path().join("mine");
    write(&folder, "skills/x/SKILL.md", SKILL_MD);
    let mine = LibraryConfig::Plugin(PluginConfig {
        path: folder.to_string_lossy().into_owned(),
        installed_id: None,
        run_hooks: true,
    });
    add(&rt, "house-tools", mine.clone()).await;
    let report = rt
        .kit_install(&path, yes(&rt, &path, true, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.skipped), [("plugin", "house-tools")]);
    assert!(
        report.skipped[0]
            .why
            .contains("you already have one of that name; yours was left as it is"),
        "{}",
        report.skipped[0].why
    );
    assert_eq!(plugin_item(&rt, "house-tools").await.unwrap().config, mine);
    assert!(fake.requests().is_empty());

    // One that came from another repository.
    let rt = start_on(dir.path(), "member-two", &fake).await;
    let folder = dir.path().join("theirs");
    write(&folder, "skills/x/SKILL.md", SKILL_MD);
    let elsewhere = rt
        .library()
        .add(
            "house-tools",
            LibraryConfig::Plugin(PluginConfig {
                path: folder.to_string_lossy().into_owned(),
                installed_id: None,
                run_hooks: true,
            }),
            None,
        )
        .await
        .unwrap();
    rt.store()
        .put_library_source(&dots_core::store::ItemSource {
            item_id: elsewhere.id.clone(),
            source: "https://github.com/acme/other".into(),
            item_key: "plugin:".into(),
            commit: SHA2.into(),
            folder: String::new(),
            ref_name: None,
            copy_path: folder.to_string_lossy().into_owned(),
            report: "{}".into(),
            added_at: "2026-12-11T00:00:00Z".into(),
        })
        .await
        .unwrap();
    let before = rt.store().library_source(&elsewhere.id).await.unwrap();
    let report = rt
        .kit_install(&path, yes(&rt, &path, true, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.skipped), [("plugin", "house-tools")]);
    assert!(
        report.skipped[0]
            .why
            .contains("you already have one of that name; yours was left as it is"),
        "{}",
        report.skipped[0].why
    );
    assert_eq!(plugin_item(&rt, "house-tools").await.unwrap(), elsewhere);
    assert_eq!(
        rt.store().library_source(&elsewhere.id).await.unwrap(),
        before
    );
    assert!(fake.requests().iter().all(|r| !r.contains("/house-tools")));
}

#[tokio::test]
async fn a_marketplace_plugin_of_claude_code_is_as_before() {
    let dir = dirs();
    let admin_rt = start(dir.path(), "admin").await;
    admin_rt
        .set_profile("Asha Rao", "admin@acme.com")
        .await
        .unwrap();
    let folder = dir.path().join("cr");
    write(&folder, "skills/s/SKILL.md", SKILL_MD);
    admin_rt
        .library()
        .add(
            "code-review",
            LibraryConfig::Plugin(PluginConfig {
                path: folder.to_string_lossy().into_owned(),
                installed_id: Some("code-review@claude-plugins-official".into()),
                run_hooks: false,
            }),
            None,
        )
        .await
        .unwrap();
    let picks = KitPicks {
        org_id: ORG.to_string(),
        plugins: vec![KitPluginPick {
            name: "code-review".into(),
            required: false,
            repo: None,
        }],
        ..KitPicks::default()
    };
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    let rt = start_on(dir.path(), "member", &fake).await;
    let offer = rt.kit_open(&path).await.unwrap();
    assert!(offer.code.iter().all(|c| !c.key.starts_with("fetch:")));
    let report = rt
        .kit_install(&path, yes(&rt, &path, true, &[]).await)
        .await
        .unwrap();
    assert_eq!(names(&report.waiting), [("plugin", "code-review")]);
    assert!(report.waiting[0].why.contains(
        "install code-review from the claude-plugins-official marketplace in Claude Code"
    ));
    assert!(fake.requests().is_empty());
}

#[tokio::test]
async fn a_plugin_the_person_added_from_the_same_repository_is_not_replaced() {
    let dir = dirs();
    let (admin_rt, mut picks) =
        repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, false).await;
    picks.plugins[0].repo.as_mut().unwrap().commit = SHA2.to_string();
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA2, &root_plugin(false), "identical");
    let rt = start_on(dir.path(), "member", &fake).await;
    // Added by a link to the branch, hooks switched on, not by any kit.
    let folder = dir.path().join("by-link");
    write(&folder, "skills/x/SKILL.md", SKILL_MD);
    let item = rt
        .library()
        .add(
            "house-tools",
            LibraryConfig::Plugin(PluginConfig {
                path: folder.to_string_lossy().into_owned(),
                installed_id: None,
                run_hooks: true,
            }),
            None,
        )
        .await
        .unwrap();
    rt.store()
        .put_library_source(&dots_core::store::ItemSource {
            item_id: item.id.clone(),
            source: HOUSE.into(),
            item_key: "plugin:".into(),
            commit: SHA.into(),
            folder: String::new(),
            ref_name: Some("main".into()),
            copy_path: folder.to_string_lossy().into_owned(),
            report: "{}".into(),
            added_at: "2026-12-11T00:00:00Z".into(),
        })
        .await
        .unwrap();
    let row = rt.store().library_source(&item.id).await.unwrap();
    let report = rt
        .kit_install(&path, yes(&rt, &path, true, &["fetch:house-tools"]).await)
        .await
        .unwrap();
    assert_eq!(names(&report.skipped), [("plugin", "house-tools")]);
    assert!(report.skipped[0]
        .why
        .contains("you already have one of that name"));
    assert_eq!(plugin_item(&rt, "house-tools").await.unwrap(), item);
    assert_eq!(rt.store().library_source(&item.id).await.unwrap(), row);
    assert!(folder.is_dir());
    assert!(fake.requests().is_empty(), "{:?}", fake.requests());
}

#[tokio::test]
async fn a_kit_does_not_swap_its_plugin_for_another_of_the_same_repository() {
    let dir = dirs();
    let (admin_rt, mut picks) = repo_admin(dir.path(), "admin", "a", HOUSE, SHA, false).await;
    let path1 = save(&admin_rt, &picks, dir.path(), "kit1").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &market(), "identical");
    serve(&fake, SHA2, &market(), "identical");
    let rt = start_on(dir.path(), "member", &fake).await;
    let allow = ["fetch:a"];
    let report = rt
        .kit_install(&path1, yes(&rt, &path1, true, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.installed), [("plugin", "a")]);
    let item = plugin_item(&rt, "a").await.unwrap();
    // Its row now says it is the other plugin of the marketplace.
    let mut row = rt.store().library_source(&item.id).await.unwrap().unwrap();
    row.item_key = "plugin:plugins/b".into();
    rt.store().put_library_source(&row).await.unwrap();

    // The same commit: not "done".
    let report = rt
        .kit_install(&path1, yes(&rt, &path1, false, &allow).await)
        .await
        .unwrap();
    assert!(report.installed.is_empty(), "{report:?}");
    assert_eq!(names(&report.skipped), [("plugin", "a")]);
    assert!(
        report.skipped[0]
            .why
            .contains("a in the Library is another plugin of that repository"),
        "{}",
        report.skipped[0].why
    );
    // Another commit.
    picks.plugins[0].repo.as_mut().unwrap().commit = SHA2.to_string();
    let path2 = save(&admin_rt, &picks, dir.path(), "kit2").await;
    let report = rt
        .kit_install(&path2, yes(&rt, &path2, false, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.skipped), [("plugin", "a")]);
    assert!(report.skipped[0]
        .why
        .contains("is another plugin of that repository"));
    assert_eq!(plugin_item(&rt, "a").await.unwrap(), item);
    assert_eq!(
        rt.store().library_source(&item.id).await.unwrap().unwrap(),
        row
    );
}

#[tokio::test]
async fn a_report_does_not_say_hooks_are_off_when_the_person_switched_them_on() {
    let dir = dirs();
    let (admin_rt, picks) = repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, true).await;
    let path = save(&admin_rt, &picks, dir.path(), "kit").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &root_plugin(true), "identical");
    let rt = start_on(dir.path(), "member", &fake).await;
    let allow = ["fetch:house-tools"];
    let report = rt
        .kit_install(&path, yes(&rt, &path, true, &allow).await)
        .await
        .unwrap();
    assert!(report.installed[0].why.contains("Its hooks are off"));
    let item = plugin_item(&rt, "house-tools").await.unwrap();
    let LibraryConfig::Plugin(config) = &item.config else {
        panic!("a plugin")
    };
    rt.library()
        .update(
            &item.id,
            LibraryConfig::Plugin(PluginConfig {
                run_hooks: true,
                ..config.clone()
            }),
        )
        .await
        .unwrap();
    let report = rt
        .kit_install(&path, yes(&rt, &path, false, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.installed), [("plugin", "house-tools")]);
    assert!(
        !report.installed[0].why.contains("hooks are off"),
        "{}",
        report.installed[0].why
    );
}

#[tokio::test]
async fn a_newer_kit_finds_the_plugin_the_kit_added_last() {
    let dir = dirs();
    let (admin_rt, mut picks) =
        repo_admin(dir.path(), "admin", "house-tools", HOUSE, SHA, false).await;
    let path1 = save(&admin_rt, &picks, dir.path(), "kit1").await;
    let fake = FakeGitHub::start().await;
    serve(&fake, SHA, &root_plugin(false), "identical");
    serve(&fake, SHA2, &root_plugin(false), "identical");
    let rt = start_on(dir.path(), "member", &fake).await;
    let allow = ["fetch:house-tools"];
    rt.kit_install(&path1, yes(&rt, &path1, true, &allow).await)
        .await
        .unwrap();
    // The person removes it; the same kit, opened again, adds it anew.
    let first = plugin_item(&rt, "house-tools").await.unwrap();
    rt.library().remove(&first.id, true).await.unwrap();
    assert!(plugin_item(&rt, "house-tools").await.is_none());
    let report = rt
        .kit_install(&path1, yes(&rt, &path1, false, &allow).await)
        .await
        .unwrap();
    assert_eq!(names(&report.installed), [("plugin", "house-tools")]);
    let second = plugin_item(&rt, "house-tools").await.unwrap();
    assert_ne!(second.id, first.id);
    // A newer kit with another commit replaces it.
    picks.plugins[0].repo.as_mut().unwrap().commit = SHA2.to_string();
    let path2 = save(&admin_rt, &picks, dir.path(), "kit2").await;
    let report = rt
        .kit_install(&path2, yes(&rt, &path2, false, &allow).await)
        .await
        .unwrap();
    assert_eq!(
        names(&report.installed),
        [("plugin", "house-tools")],
        "{report:?}"
    );
    assert!(report.skipped.is_empty());
    let item = plugin_item(&rt, "house-tools").await.unwrap();
    assert_eq!(item.id, second.id);
    let LibraryConfig::Plugin(config) = &item.config else {
        panic!("a plugin")
    };
    assert!(!config.run_hooks);
    let row = rt.store().library_source(&item.id).await.unwrap().unwrap();
    assert_eq!(row.commit, SHA2);
}
