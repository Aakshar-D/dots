//! Opening and installing a kit file on a member's PC (account kit spec §7 and §12): nothing
//! is installed before the person says the signer is their admin, an older kit and a changed
//! file are refused, code waits for a yes by name, and nothing of the person's own is
//! overwritten.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_core::accounts::{KitAnswer, KitContext, KitInstalled, KitPick, KitPicks, OfferState};
use dots_core::library::{LibraryConfig, LibraryKind, McpServerConfig, SkillConfig};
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
