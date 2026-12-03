//! Making a kit on an admin's PC (account kit spec §5 and §12): picks become a kit that holds
//! no folder of the PC, every leak is found before signing, and a saved file opens only as
//! what the admin's Sage ID signed.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dots_core::accounts::{
    draft_kit, parse_kit_file, read_skill_files, Device, KitContext, KitDraft, KitInputs, KitPick,
    KitPicks, KitPluginPick, KitRepo, KitServer, KitVariable, Leak, LeakKind, PluginFrom,
    MAX_KIT_FILE_BYTES, MAX_SKILL_FILES,
};
use dots_core::kit::InstalledPlugin;
use dots_core::library::{LibraryConfig, LibraryItem, McpServerConfig, PluginConfig, SkillConfig};
use dots_core::model::DotSpec;
use dots_core::{Config, Error, Runtime};
use tempfile::TempDir;

const ORG: &str = "acme-eng";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const ISSUED: &str = "2026-12-02T09:00:00Z";

fn device() -> Device {
    Device {
        user_name: "asha".into(),
        computer_name: "BLUE-PC7".into(),
        home: "C:\\Users\\asha".into(),
        install_id: "0b6f1c1e-77aa-4c0e-9d0b-2f7f8a1c5e11".into(),
        email: "admin@acme.com".into(),
    }
}

fn item(name: &str, config: LibraryConfig) -> LibraryItem {
    LibraryItem {
        id: format!("id-{name}"),
        name: name.to_string(),
        config,
        owner_id: None,
        created_at: ISSUED.to_string(),
        updated_at: ISSUED.to_string(),
    }
}

fn pick(name: &str) -> KitPick {
    KitPick {
        name: name.to_string(),
        required: false,
    }
}

fn write(dir: &Path, path: &str, text: &str) {
    let file = dir.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// A skill folder, in a folder whose name no kit may hold.
fn skill_folder() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let skill = dir.path().join("private-folder-9c41").join("notes");
    write(
        &skill,
        "SKILL.md",
        "---\nname: notes\ndescription: Writes release notes.\n---\nWrite them short.\n",
    );
    write(&skill, "reference/tone.md", "Plain words.\n");
    write(&skill, ".git/config", "[user]\n\temail = admin@acme.com\n");
    write(&skill, "Thumbs.db", "not a skill file");
    (dir, skill)
}

fn skill_item(name: &str, folder: &Path) -> LibraryItem {
    item(
        name,
        LibraryConfig::Skill(SkillConfig {
            path: folder.to_string_lossy().into_owned(),
        }),
    )
}

fn draft(picks: &KitPicks, library: &[LibraryItem], sols: &[(String, DotSpec)]) -> KitDraft {
    draft_with(picks, library, sols, &[])
}

fn draft_with(
    picks: &KitPicks,
    library: &[LibraryItem],
    sols: &[(String, DotSpec)],
    installed: &[InstalledPlugin],
) -> KitDraft {
    draft_kit(
        picks,
        &KitInputs {
            library,
            sols,
            installed,
            device: &device(),
            issued_at: ISSUED,
            seq: 4,
        },
    )
}

fn picks() -> KitPicks {
    KitPicks {
        org_id: ORG.to_string(),
        ..KitPicks::default()
    }
}

#[test]
fn a_skill_gives_its_files_and_not_its_folder() {
    let (dir, folder) = skill_folder();
    let library = [skill_item("release-notes", &folder)];
    let made = draft(
        &KitPicks {
            skills: vec![KitPick {
                name: "release-notes".into(),
                required: true,
            }],
            ..picks()
        },
        &library,
        &[],
    );
    assert_eq!(made.problems, Vec::<String>::new());
    assert!(made.ready(), "{:?}", made.leaks);
    assert_eq!((made.kit.org_id.as_str(), made.kit.seq), (ORG, 4));
    let skill = &made.kit.skills[0];
    // Under its Library name, with the files of the skill and nothing beside them.
    assert_eq!(
        (skill.name.as_str(), skill.required),
        ("release-notes", true)
    );
    assert_eq!(
        skill.files.keys().collect::<Vec<_>>(),
        ["SKILL.md", "reference/tone.md"]
    );
    let text = made.kit.to_text();
    for hidden in [
        "private-folder-9c41",
        &dir.path().to_string_lossy().replace('\\', "\\\\"),
        "admin@acme.com",
        "Thumbs",
    ] {
        assert!(!text.contains(hidden), "the kit holds {hidden:?}");
    }
}

#[test]
fn a_skill_folder_that_cannot_go_in_a_kit_says_why() {
    let why = |folder: &Path| read_skill_files(folder).unwrap_err();

    let (dir, folder) = skill_folder();
    assert_eq!(
        why(&dir.path().join("gone")),
        "its folder is no longer there"
    );
    std::fs::write(folder.join("logo.png"), [0xff_u8, 0xd8, 0x00, 0x9c]).unwrap();
    assert_eq!(
        why(&folder),
        "logo.png is not text; a kit holds text files only"
    );

    let (_dir, folder) = skill_folder();
    write(&folder, "big.md", &"x".repeat(MAX_KIT_FILE_BYTES + 1));
    assert_eq!(why(&folder), "big.md is larger than 64 KiB");

    let (_dir, folder) = skill_folder();
    for n in 0..MAX_SKILL_FILES {
        write(&folder, &format!("more/{n:02}.md"), "x");
    }
    assert_eq!(why(&folder), "it has more than 24 files");

    let (_dir, folder) = skill_folder();
    std::fs::remove_file(folder.join("SKILL.md")).unwrap();
    assert_eq!(why(&folder), "its folder has no SKILL.md");

    // No reason names the folder on this PC.
    let (dir, folder) = skill_folder();
    std::fs::write(folder.join("a.bin"), [0xff_u8]).unwrap();
    let library = [skill_item("release-notes", &folder)];
    let made = draft(
        &KitPicks {
            skills: vec![pick("release-notes"), pick("not-there")],
            ..picks()
        },
        &library,
        &[],
    );
    assert_eq!(
        made.problems,
        [
            "skill release-notes: a.bin is not text; a kit holds text files only",
            "the Library has no skill named not-there",
        ]
    );
    assert!(!made.ready());
    assert!(!format!("{made:?}").contains(&*dir.path().to_string_lossy()));
}

#[cfg(unix)]
#[test]
fn a_link_out_of_a_skill_folder_is_not_followed() {
    let (dir, folder) = skill_folder();
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, "what the kit must not read").unwrap();
    std::os::unix::fs::symlink(&outside, folder.join("notes.md")).unwrap();
    assert_eq!(
        read_skill_files(&folder).unwrap_err(),
        "notes.md is a link; a kit holds only files of the skill's own folder"
    );
}

#[test]
fn an_app_goes_without_its_working_folder_and_names_its_variables() {
    let library = [
        item(
            "files",
            LibraryConfig::McpServer(McpServerConfig::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@acme/files-mcp".into()],
                cwd: Some("C:\\Users\\asha\\work\\${WORK_DIR}".into()),
                env: BTreeMap::from([("FILES_KEY".to_string(), "${FILES_KEY}".to_string())]),
            }),
        ),
        item(
            "github",
            LibraryConfig::McpServer(McpServerConfig::Http {
                url: "https://api.githubcopilot.com/mcp".into(),
                headers: BTreeMap::from([(
                    "Authorization".to_string(),
                    "Bearer ${GITHUB_TOKEN}".to_string(),
                )]),
            }),
        ),
    ];
    let made = draft(
        &KitPicks {
            apps: vec![pick("files"), pick("github")],
            env: vec![KitVariable {
                name: "GITHUB_TOKEN".into(),
                note: "A token of your own GitHub account.".into(),
            }],
            ..picks()
        },
        &library,
        &[],
    );
    assert_eq!(made.problems, Vec::<String>::new());
    assert_eq!(
        made.notes,
        ["app files: its working folder is a folder of this PC and is not shared"]
    );
    assert!(made.ready(), "{:?}", made.leaks);
    assert_eq!(
        made.kit.apps[0].server,
        KitServer::Stdio {
            command: "npx".into(),
            args: vec!["-y".into(), "@acme/files-mcp".into()],
            env: BTreeMap::from([("FILES_KEY".to_string(), "${FILES_KEY}".to_string())]),
        }
    );
    // The note the admin wrote is kept; a variable an app needs is listed without one; the
    // working folder's variable is not needed, since the folder is not shared.
    let env: Vec<(&str, &str)> = made
        .kit
        .env
        .iter()
        .map(|v| (v.name.as_str(), v.note.as_str()))
        .collect();
    assert_eq!(
        env,
        [
            ("GITHUB_TOKEN", "A token of your own GitHub account."),
            ("FILES_KEY", ""),
        ]
    );
    let text = made.kit.to_text();
    assert!(
        !text.contains("asha") && !text.contains("WORK_DIR"),
        "{text}"
    );
}

#[test]
fn an_app_started_from_a_path_or_owned_by_a_plugin_is_not_shared() {
    let mut owned = item(
        "house-tools-db",
        LibraryConfig::McpServer(McpServerConfig::Stdio {
            command: "npx".into(),
            args: vec![],
            cwd: None,
            env: BTreeMap::new(),
        }),
    );
    owned.owner_id = Some("id-house-tools".into());
    let library = [
        owned,
        item(
            "local",
            LibraryConfig::McpServer(McpServerConfig::Stdio {
                command: "C:\\Users\\asha\\tools\\mcp.exe".into(),
                args: vec![],
                cwd: None,
                env: BTreeMap::new(),
            }),
        ),
    ];
    let made = draft(
        &KitPicks {
            apps: vec![pick("house-tools-db"), pick("local")],
            ..picks()
        },
        &library,
        &[],
    );
    assert_eq!(made.problems.len(), 2, "{:?}", made.problems);
    assert_eq!(
        made.problems[0],
        "app house-tools-db: it comes with a plugin; share the plugin instead"
    );
    assert!(
        made.problems[1].contains("bare name"),
        "{:?}",
        made.problems
    );
    assert!(!made.ready());
}

#[test]
fn a_plugin_is_named_by_where_it_comes_from() {
    let plugin = |name: &str, installed_id: Option<&str>| {
        item(
            name,
            LibraryConfig::Plugin(PluginConfig {
                path: format!("C:\\Users\\asha\\.claude\\plugins\\cache\\{name}"),
                installed_id: installed_id.map(str::to_string),
                run_hooks: false,
            }),
        )
    };
    let library = [
        plugin("code-review", Some("code-review@claude-plugins-official")),
        plugin("house-tools", None),
        plugin("only-here", None),
    ];
    let installed = [InstalledPlugin {
        id: "code-review@claude-plugins-official".into(),
        name: "code-review".into(),
        marketplace: Some("claude-plugins-official".into()),
        scope: Some("user".into()),
        install_path: PathBuf::from("C:\\Users\\asha\\.claude\\plugins\\cache\\code-review"),
        version: Some("1.4.0".into()),
        exists: true,
    }];
    let plugin_pick = |name: &str, repo: Option<KitRepo>| KitPluginPick {
        name: name.to_string(),
        required: false,
        repo,
    };
    let made = draft_with(
        &KitPicks {
            plugins: vec![
                plugin_pick("code-review", None),
                plugin_pick(
                    "house-tools",
                    Some(KitRepo {
                        source: " https://github.com/acme/house-tools ".into(),
                        commit: COMMIT.to_uppercase(),
                    }),
                ),
                plugin_pick("only-here", None),
            ],
            ..picks()
        },
        &library,
        &[],
        &installed,
    );
    // A plugin kept only as a folder is not shared, and the reason shows no folder.
    assert_eq!(made.problems.len(), 1, "{:?}", made.problems);
    assert!(made.problems[0].starts_with("plugin only-here: it is a folder on this PC"));
    assert!(!made.problems[0].contains("asha"));
    assert_eq!(
        made.kit.plugins[0].from,
        PluginFrom::Marketplace {
            plugin: "code-review".into(),
            marketplace: "claude-plugins-official".into(),
            source: None,
            version: Some("1.4.0".into()),
        }
    );
    assert_eq!(
        made.kit.plugins[1].from,
        PluginFrom::Repo {
            source: "https://github.com/acme/house-tools".into(),
            commit: COMMIT.into(),
        }
    );
    // A plugin whose folder cannot be read is taken to have hooks: the member is asked.
    assert!(made.kit.plugins.iter().all(|plugin| plugin.hooks));
    assert!(!made.kit.to_text().contains("asha"));
}

#[test]
fn a_sol_goes_without_its_folder_and_its_variables() {
    let mut spec = DotSpec::new("reviewer", "Review each change.", "C:/Users/asha/work/repo");
    spec.enabled = true;
    let sols = [("dot-1".to_string(), spec)];
    let made = draft(
        &KitPicks {
            sols: vec!["dot-1".into(), "dot-gone".into()],
            ..picks()
        },
        &[],
        &sols,
    );
    assert_eq!(made.problems, ["a picked sol is no longer there"]);
    assert_eq!(made.leaks, []);
    let sol = &made.kit.sols[0];
    assert_eq!(sol.name, "reviewer");
    assert!(!made.kit.to_text().contains("asha"));
    let read = sol.spec().unwrap();
    assert_eq!(read.instructions, "Review each change.");
    assert_eq!(read.workdir, "");
    assert!(!read.enabled);
}

#[test]
fn what_would_give_the_pc_away_stops_the_kit_until_the_admin_decides() {
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    let context = |text: &str| KitContext {
        name: "house-rules".into(),
        required: true,
        text: text.to_string(),
    };
    let leak = |kind: LeakKind, shown: &str| Leak {
        place: "context house-rules".into(),
        kind,
        shown: shown.to_string(),
    };

    // A name of this PC: the admin lets it through, or takes it out.
    let mut asked = KitPicks {
        context: vec![context("Ask asha before a deploy.")],
        ..picks()
    };
    let made = draft(&asked, &[], &[]);
    assert_eq!(made.problems, Vec::<String>::new());
    assert_eq!(made.leaks.len(), 1);
    let found = &made.leaks[0];
    assert_eq!(
        (found.kind, found.blocks, found.allowed),
        (LeakKind::UserName, false, false)
    );
    assert!(!made.ready());
    assert_eq!(
        made.refusal().unwrap(),
        "context house-rules holds this PC's user name; let it through or take it out"
    );
    asked.allowed = vec![leak(found.kind, &found.shown)];
    let made = draft(&asked, &[], &[]);
    assert!(made.leaks[0].allowed);
    assert!(made.ready());
    assert_eq!(made.refusal(), None);
    // A yes to one place is no yes to another.
    asked.context.push(KitContext {
        name: "second".into(),
        required: false,
        text: "asha signs releases.".into(),
    });
    assert!(!draft(&asked, &[], &[]).ready());

    // A secret, a home folder and the install id: nothing lets them through.
    for (text, kind) in [
        (format!("Use {secret} for GitHub."), LeakKind::Secret),
        (
            "Notes are in C:\\Users\\asha\\notes.".to_string(),
            LeakKind::HomeFolder,
        ),
        (
            "This is 0b6f1c1e-77aa-4c0e-9d0b-2f7f8a1c5e11.".to_string(),
            LeakKind::InstallId,
        ),
    ] {
        let mut blocked = KitPicks {
            context: vec![context(&text)],
            ..picks()
        };
        let made = draft(&blocked, &[], &[]);
        let found: Vec<&_> = made.leaks.iter().filter(|l| l.kind == kind).collect();
        assert_eq!(found.len(), 1, "{kind:?}: {:?}", made.leaks);
        assert!(found[0].blocks && !found[0].allowed);
        // Sent back as allowed, it still stops the kit.
        blocked.allowed = made.leaks.iter().map(|l| leak(l.kind, &l.shown)).collect();
        let made = draft(&blocked, &[], &[]);
        assert!(!made.ready(), "{kind:?}");
        let why = made.refusal().unwrap();
        assert!(why.contains("take it out before the kit is saved"), "{why}");
        // The secret itself is in no reason and no leak.
        assert!(!format!("{why} {:?}", made.leaks).contains(&secret));
    }
}

async fn start() -> (TempDir, Runtime) {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::new(dir.path().join("data"));
    cfg.port = 0;
    cfg.claude_path = Some(PathBuf::from(env!("CARGO_BIN_EXE_fake-claude")));
    let rt = Runtime::start(cfg).await.unwrap();
    (dir, rt)
}

#[tokio::test]
async fn a_saved_kit_opens_as_what_this_sage_id_signed() {
    let (dir, rt) = start().await;
    let (_skills, folder) = skill_folder();
    rt.library()
        .add(
            "release-notes",
            LibraryConfig::Skill(SkillConfig {
                path: folder.to_string_lossy().into_owned(),
            }),
            None,
        )
        .await
        .unwrap();
    rt.set_profile("Asha Rao", "admin@acme.com").await.unwrap();
    let me = rt.identity().await.unwrap();
    let mut asked = KitPicks {
        skills: vec![pick("release-notes")],
        context: vec![KitContext {
            name: "house-rules".into(),
            required: true,
            text: "Ask before a deploy.".into(),
        }],
        ..picks()
    };

    // The draft says what the file will carry of the admin, and signs nothing.
    let made = rt.kit_draft(asked.clone()).await.unwrap();
    assert!(made.ready(), "{:?} {:?}", made.problems, made.leaks);
    assert_eq!(made.kit.seq, 1);
    assert_eq!(
        made.notes,
        ["The file carries your Sage ID and the name of your profile, Asha Rao."]
    );

    // A kit file is named as one.
    let e = rt
        .kit_save(asked.clone(), &dir.path().join("kit.json"))
        .await
        .unwrap_err();
    assert!(matches!(e, Error::Invalid(_)), "{e:?}");

    let path = dir.path().join("acme-eng.sage-kit.json");
    let saved = rt.kit_save(asked.clone(), &path).await.unwrap();
    assert_eq!((saved.org_id.as_str(), saved.seq), (ORG, 1));
    assert_eq!(saved.signer, me.fingerprint);
    let text = std::fs::read_to_string(&path).unwrap();
    let file = parse_kit_file(&text).unwrap();
    assert_eq!(file.signer_key, me.public_key);
    assert_eq!(file.signer_name, "Asha Rao");
    let opened = file.open().unwrap();
    assert_eq!(opened.signer, me.public_key);
    assert_eq!(opened.kit.seq, 1);
    assert_eq!(opened.kit.context[0].text, "Ask before a deploy.");
    assert!(opened.kit.skills[0].files.contains_key("reference/tone.md"));
    // Nothing of this PC but what the admin was told: no folder, no email, no install id.
    let install_id = rt.store().install_id().await.unwrap();
    for hidden in ["private-folder-9c41", "admin@acme.com", install_id.as_str()] {
        assert!(!text.contains(hidden), "the file holds {hidden:?}");
    }

    // The next kit is a later one.
    let saved = rt.kit_save(asked.clone(), &path).await.unwrap();
    assert_eq!(saved.seq, 2);
    let again = parse_kit_file(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(again.open().unwrap().kit.seq, 2);

    // A kit that would give a home folder away is not signed, and the file stays as it was.
    asked.context[0].text = "Notes are in C:\\Users\\asha\\notes.".into();
    let e = rt.kit_save(asked.clone(), &path).await.unwrap_err();
    match e {
        Error::Invalid(why) => assert!(why.contains("a home folder of a PC"), "{why}"),
        other => panic!("expected Invalid, got {other:?}"),
    }
    let kept = parse_kit_file(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(kept.open().unwrap().kit.seq, 2);
    assert_eq!(rt.kit_draft(asked.clone()).await.unwrap().kit.seq, 3);

    // An org id that is none is refused before anything is read.
    asked.org_id = "../other".into();
    assert!(matches!(
        rt.kit_draft(asked).await.unwrap_err(),
        Error::Invalid(_)
    ));
    rt.shutdown();
}

#[test]
fn hidden_files_of_a_skills_folder_stay_on_the_pc() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("notes");
    write(&folder, "SKILL.md", "---\nname: notes\n---\nShort.\n");
    write(&folder, ".env", "API_KEY=abc123abc123abc123\n");
    write(&folder, ".claude/settings.local.json", "{}");
    write(&folder, "docs/.secret", "x");
    write(&folder, "docs/tone.md", "Plain.\n");
    let files = read_skill_files(&folder).unwrap();
    let paths: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(paths, ["SKILL.md", "docs/tone.md"]);
}
