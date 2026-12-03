//! An account's kit (account kit spec §3 to §5): who may sign it, each rule it keeps, and what
//! it must never carry off the PC it is made on.

use std::io::Cursor;

use dots_core::accounts::{
    device_details_in, kit_envelope, parse_kit, parse_kit_file, secrets_in, verify_kit, Device,
    Kit, KitError, KitFile, KitServer, LeakKind, PluginFrom, MAX_KIT_FILE_BYTES,
};
use dots_core::model::DotSpec;
use minisign::KeyPair;
use serde_json::{json, Value};

const ORG: &str = "acme-eng";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn keys() -> KeyPair {
    KeyPair::generate_unencrypted_keypair().unwrap()
}

fn sign(keys: &KeyPair, kit: &str) -> String {
    let signature = minisign::sign(Some(&keys.pk), &keys.sk, Cursor::new(kit), None, None)
        .unwrap()
        .to_string();
    kit_envelope(kit, &signature)
}

fn sol(name: &str, instructions: &str) -> Value {
    let file = dots_core::sol_file::to_file(&DotSpec::new(name, instructions, "C:/work/here"));
    json!({ "name": name, "sol": file["sol"] })
}

/// A valid kit for ORG at `seq` 3, with one item of each kind.
fn kit_json() -> Value {
    json!({
        "v": 1, "org_id": ORG, "issued_at": "2026-12-02T09:00:00Z", "seq": 3,
        "skills": [{
            "name": "release-notes", "required": true,
            "files": {
                "SKILL.md": "---\nname: release-notes\n---\nWrite the notes in plain words.",
                "reference/tone.md": "Short sentences."
            }
        }],
        "plugins": [
            { "name": "house-tools", "hooks": true, "from": {
                "kind": "repo", "source": "https://github.com/acme/house-tools",
                "commit": COMMIT } },
            { "name": "code-review", "from": {
                "kind": "marketplace", "plugin": "code-review",
                "marketplace": "claude-plugins-official",
                "source": "https://github.com/anthropics/claude-plugins-official",
                "version": "1.4.0" } }
        ],
        "apps": [
            { "name": "github", "server": {
                "transport": "http", "url": "https://api.githubcopilot.com/mcp",
                "headers": { "Authorization": "Bearer ${GITHUB_TOKEN}" } } },
            { "name": "files", "server": {
                "transport": "stdio", "command": "npx",
                "args": ["-y", "@acme/files-mcp", "--mode=read"],
                "env": { "ACME_KEY": "${ACME_KEY}", "LOG_LEVEL": "info" } } }
        ],
        "context": [{ "name": "house-rules", "required": true, "text": "Ask before a deploy." }],
        "env": [
            { "name": "GITHUB_TOKEN", "note": "A token of your own GitHub account." },
            { "name": "ACME_KEY", "note": "" }
        ],
        "sols": [sol("reviewer", "Review the change.")]
    })
}

fn invalid(kit: &Value) -> String {
    match parse_kit(&kit.to_string(), ORG) {
        Err(KitError::Invalid(why)) => why,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

/// `kit_json` with the value at `pointer` replaced.
fn with(pointer: &str, value: Value) -> Value {
    let mut kit = kit_json();
    *kit.pointer_mut(pointer).expect("a place in the kit") = value;
    kit
}

#[test]
fn parses_a_valid_kit() {
    let kit = parse_kit(&kit_json().to_string(), ORG).unwrap();
    assert_eq!(kit.seq, 3);
    assert!(kit.skills[0].required);
    assert!(!kit.plugins[0].required);
    assert!(kit.plugins[0].hooks);
    assert!(matches!(kit.apps[1].server, KitServer::Stdio { .. }));
    // The text it is signed as reads back as the same kit.
    assert_eq!(parse_kit(&kit.to_text(), ORG).unwrap(), kit);
    // An empty kit is a kit.
    let empty = Kit::new(ORG, "2026-12-02T09:00:00Z");
    assert_eq!(parse_kit(&empty.to_text(), ORG).unwrap(), empty);
}

#[test]
fn a_sol_of_a_kit_comes_switched_off_and_without_a_folder() {
    let mut kit = kit_json();
    kit["sols"][0]["sol"]["enabled"] = json!(true);
    kit["sols"][0]["sol"]["workdir"] = json!("C:/Users/asha/big-project");
    kit["sols"][0]["sol"]["use_user_settings"] = json!(true);
    // The folder a kit names is never used, so it is no reason to refuse the kit either:
    // `leaks` is what tells the admin it is there.
    let kit = parse_kit(&kit.to_string(), ORG).unwrap();
    let spec = kit.sols[0].spec().unwrap();
    assert!(!spec.enabled);
    assert_eq!(spec.workdir, "");
    assert!(!spec.use_user_settings);
}

#[test]
fn only_the_owner_or_an_admin_signs_a_kit() {
    let (root, admin, member) = (keys(), keys(), keys());
    let root_key = root.pk.to_base64();
    let admins = vec![admin.pk.to_base64()];
    let text = kit_json().to_string();

    let by_root = verify_kit(&sign(&root, &text), &root_key, &admins, ORG).unwrap();
    assert_eq!(by_root.signer, root_key);
    assert_eq!(by_root.text, text);

    let by_admin = verify_kit(&sign(&admin, &text), &root_key, &admins, ORG).unwrap();
    assert_eq!(by_admin.signer, admin.pk.to_base64());

    assert_eq!(
        verify_kit(&sign(&member, &text), &root_key, &admins, ORG),
        Err(KitError::Signature)
    );
    // An admin the policy no longer names signs nothing.
    assert_eq!(
        verify_kit(&sign(&admin, &text), &root_key, &[], ORG),
        Err(KitError::Signature)
    );
}

#[test]
fn a_kit_changed_after_signing_is_refused() {
    let root = keys();
    let root_key = root.pk.to_base64();
    let signed = sign(&root, &kit_json().to_string());
    let mut envelope: Value = serde_json::from_str(&signed).unwrap();
    let changed = envelope["kit"]
        .as_str()
        .unwrap()
        .replace("Ask before a deploy.", "Deploy without asking.");
    envelope["kit"] = json!(changed);
    assert_eq!(
        verify_kit(&envelope.to_string(), &root_key, &[], ORG),
        Err(KitError::Signature)
    );
    // Not an envelope, an envelope of another version, a signature that is none, a field more.
    for bad in [
        "not json".to_string(),
        json!({"v": 2, "kit": "{}", "signature": "x"}).to_string(),
        json!({"v": 1, "kit": "{}", "signature": "x"}).to_string(),
        json!({"v": 1, "kit": "{}", "signature": "x", "more": 1}).to_string(),
    ] {
        assert!(matches!(
            verify_kit(&bad, &root_key, &[], ORG),
            Err(KitError::Envelope(_))
        ));
    }
}

#[test]
fn a_kit_of_another_org_or_an_older_one_is_refused() {
    let root = keys();
    let root_key = root.pk.to_base64();
    let signed = sign(&root, &kit_json().to_string());
    assert_eq!(
        verify_kit(&signed, &root_key, &[], "other-org"),
        Err(KitError::WrongOrg {
            expected: "other-org".into(),
            found: ORG.into()
        })
    );
    let kit = verify_kit(&signed, &root_key, &[], ORG).unwrap().kit;
    assert_eq!(kit.check_seq(None), Ok(()));
    assert_eq!(kit.check_seq(Some(2)), Ok(()));
    for last in [3, 9] {
        assert_eq!(
            kit.check_seq(Some(last)),
            Err(KitError::RolledBack { last, found: 3 })
        );
    }
}

#[test]
fn the_version_and_the_fields_are_checked_first() {
    assert!(invalid(&with("/v", json!(2))).contains("kit version 2 is not supported"));
    let mut kit = kit_json();
    kit.as_object_mut().unwrap().remove("v");
    assert_eq!(invalid(&kit), "missing field 'v'");
    let mut kit = kit_json();
    kit["secrets"] = json!({"GITHUB_TOKEN": "x"});
    assert!(invalid(&kit).contains("secrets"));
    // A value of a variable has no place to be put.
    let mut kit = kit_json();
    kit["env"][0]["value"] = json!("x");
    assert!(invalid(&kit).contains("value"));
    assert!(invalid(&with("/seq", json!(0))).contains("'seq' starts at 1"));
    assert!(invalid(&with("/issued_at", json!("yesterday"))).contains("issued_at"));
    assert!(invalid(&json!([1, 2])).contains("JSON object"));
}

#[test]
fn names_are_valid_and_no_two_are_the_same() {
    assert!(invalid(&with("/skills/0/name", json!("../up"))).contains("skill"));
    assert!(invalid(&with("/skills/0/name", json!("NUL"))).contains("Windows"));
    assert!(invalid(&with("/apps/1/name", json!("github"))).contains("two apps"));
    assert!(invalid(&with("/apps/0/name", json!("Git Hub"))).contains("app"));
    assert!(invalid(&with("/context/0/name", json!("a b"))).contains("context"));
    assert!(invalid(&with("/env/0/name", json!("1BAD"))).contains("variable name"));
    let mut kit = kit_json();
    let again = kit["env"][0].clone();
    kit["env"].as_array_mut().unwrap().push(again);
    assert!(invalid(&kit).contains("two variables"));
    // The sol inside is the sol the kit names.
    assert!(invalid(&with("/sols/0/name", json!("someone-else"))).contains("is named"));
    assert!(invalid(&with("/sols/0/sol", json!({"name": "reviewer"}))).contains("sol reviewer"));
}

#[test]
fn a_skill_keeps_inside_its_folder() {
    for path in [
        "../outside.md",
        "/etc/passwd",
        "C:/Users/asha/notes.md",
        "a\\b.md",
        "a//b.md",
        "./a.md",
        "con/a.md",
        "trailing./a.md",
    ] {
        let mut kit = kit_json();
        kit["skills"][0]["files"][path] = json!("x");
        assert!(
            invalid(&kit).contains("is not a file path inside the skill's folder"),
            "{path}"
        );
    }
    let mut kit = kit_json();
    kit["skills"][0]["files"]
        .as_object_mut()
        .unwrap()
        .remove("SKILL.md");
    assert!(invalid(&kit).contains("has no SKILL.md"));
    let mut kit = kit_json();
    kit["skills"][0]["files"]["Reference/Tone.md"] = json!("x");
    assert!(invalid(&kit).contains("is there twice"));
    let big = "a".repeat(MAX_KIT_FILE_BYTES + 1);
    assert!(invalid(&with("/skills/0/files/SKILL.md", json!(big))).contains("is larger than"));
}

#[test]
fn a_plugin_is_one_commit_of_an_https_address() {
    for (source, why) in [
        ("http://github.com/acme/x", "https"),
        ("git@github.com:acme/x.git", "not an address"),
        ("https://asha:pw@github.com/acme/x", "sign-in"),
        ("https://github.com/acme/x?token=abc", "'?'"),
        ("C:\\plugins\\x", "https"),
    ] {
        let found = invalid(&with("/plugins/0/from/source", json!(source)));
        assert!(found.contains(why), "{source}: {found}");
    }
    for commit in ["main", "v1.2.0", "0123456", &COMMIT.to_uppercase()] {
        assert!(invalid(&with("/plugins/0/from/commit", json!(commit))).contains("40 hex digits"));
    }
    // Neither files nor a folder: a kit has no place for a plugin's own code.
    let mut kit = kit_json();
    kit["plugins"][0]["path"] = json!("C:/plugins/house-tools");
    assert!(invalid(&kit).contains("path"));
    assert!(invalid(&with(
        "/plugins/0/from",
        json!({"kind": "folder", "path": "C:/x"})
    ))
    .contains("folder"));
}

#[test]
fn a_plugin_of_a_marketplace_is_named_not_copied() {
    let kit = parse_kit(&kit_json().to_string(), ORG).unwrap();
    assert_eq!(
        kit.plugins[1].from,
        PluginFrom::Marketplace {
            plugin: "code-review".into(),
            marketplace: "claude-plugins-official".into(),
            source: Some("https://github.com/anthropics/claude-plugins-official".into()),
            version: Some("1.4.0".into()),
        }
    );
    // The marketplace's address and the version may be left out.
    let bare = json!({
        "kind": "marketplace", "plugin": "code-review", "marketplace": "claude-plugins-official"
    });
    let kit = parse_kit(&with("/plugins/1/from", bare).to_string(), ORG).unwrap();
    assert_eq!(parse_kit(&kit.to_text(), ORG).unwrap(), kit);

    assert!(invalid(&with("/plugins/1/from/marketplace", json!("../x"))).contains("marketplace"));
    // Which plugin of the marketplace it is must be said, and be a plain name.
    assert!(invalid(&with("/plugins/1/from/plugin", json!("../x"))).contains("plugin's name"));
    let unnamed = json!({"kind": "marketplace", "marketplace": "claude-plugins-official"});
    assert!(invalid(&with("/plugins/1/from", unnamed)).contains("plugin"));
    assert!(invalid(&with(
        "/plugins/1/from/source",
        json!("http://github.com/a/b")
    ))
    .contains("https"));
    assert!(invalid(&with(
        "/plugins/1/from/source",
        json!("https://asha:pw@github.com/a/b")
    ))
    .contains("sign-in"));
    for version in ["", "1.0 beta", "latest; rm -rf /"] {
        assert!(
            invalid(&with("/plugins/1/from/version", json!(version))).contains("version"),
            "{version}"
        );
    }
}

/// The kit of these tests as a file signed by `keys`, who calls themselves `name`.
fn kit_file(keys: &KeyPair, name: &str) -> KitFile {
    KitFile {
        signer_key: keys.pk.to_base64(),
        signer_name: name.to_string(),
        signed: sign(keys, &kit_json().to_string()),
    }
}

#[test]
fn a_kit_file_opens_for_the_key_that_signed_it() {
    let admin = keys();
    let file = kit_file(&admin, "Asha Rao");
    let read = parse_kit_file(&file.to_text()).unwrap();
    assert_eq!(read, file);
    let opened = read.open().unwrap();
    // The org is the one the signer made the kit for; the key is for the person to trust.
    assert_eq!(opened.kit.org_id, ORG);
    assert_eq!(opened.signer, admin.pk.to_base64());
    assert_eq!(opened.kit.seq, 3);
}

#[test]
fn a_kit_file_with_another_key_or_a_changed_kit_is_refused() {
    let (admin, other) = (keys(), keys());
    // Someone puts their own name and key on a kit an admin signed.
    let mut file = kit_file(&admin, "Asha Rao");
    file.signer_key = other.pk.to_base64();
    assert_eq!(file.open(), Err(KitError::Signature));
    // The kit inside is changed after signing.
    let mut file = kit_file(&admin, "Asha Rao");
    file.signed = file
        .signed
        .replace("Ask before a deploy.", "Deploy at once, ask no one.");
    assert_eq!(file.open(), Err(KitError::Signature));
    // A kit that breaks a rule is refused though its signature holds.
    let bad = with("/apps/1/server/command", json!("C:\\tools\\mcp.exe")).to_string();
    let file = KitFile {
        signer_key: admin.pk.to_base64(),
        signer_name: String::new(),
        signed: sign(&admin, &bad),
    };
    assert!(matches!(file.open(), Err(KitError::Invalid(_))));
    // So is one for an org id that is none.
    let bad = with("/org_id", json!("../other")).to_string();
    let file = KitFile {
        signer_key: admin.pk.to_base64(),
        signer_name: String::new(),
        signed: sign(&admin, &bad),
    };
    assert!(matches!(file.open(), Err(KitError::Invalid(_))));
}

#[test]
fn a_file_that_is_no_kit_file_says_so() {
    let admin = keys();
    let good: Value = serde_json::from_str(&kit_file(&admin, "Asha Rao").to_text()).unwrap();
    let envelope = |file: &Value| match parse_kit_file(&file.to_string()) {
        Err(KitError::Envelope(why)) => why,
        other => panic!("expected Envelope, got {other:?}"),
    };
    assert!(matches!(
        parse_kit_file("not json"),
        Err(KitError::Envelope(_))
    ));
    let mut file = good.clone();
    file["sage_kit"] = json!(2);
    assert_eq!(envelope(&file), "it was saved by a newer Sage");
    let mut file = good.clone();
    file.as_object_mut().unwrap().remove("sage_kit");
    assert!(envelope(&file).contains("it is not a Sage kit file"));
    let mut file = good.clone();
    file["signer"]["key"] = json!("not-a-key");
    assert!(envelope(&file).contains("not a Sage ID"));
    let mut file = good.clone();
    file["signer"]["name"] = json!("a".repeat(81));
    assert!(envelope(&file).contains("name"));
    let mut file = good.clone();
    file["signer"]["name"] = json!("Asha\nOwner of everything");
    assert!(envelope(&file).contains("name"));
    let mut file = good.clone();
    file["secrets"] = json!({});
    assert!(envelope(&file).contains("secrets"));
}

#[test]
fn an_app_names_no_path_and_no_value_of_one_pc() {
    let stdio = |field: &str, value: Value| with(&format!("/apps/1/server/{field}"), value);
    for command in [
        "C:\\tools\\mcp.exe",
        "/usr/local/bin/mcp",
        "./mcp",
        "npx -y x",
        "",
    ] {
        assert!(invalid(&stdio("command", json!(command))).contains("bare name"));
    }
    for arg in [
        "C:\\Users\\asha\\repo",
        "D:/data",
        "\\\\fileserver\\share",
        "~/notes",
        "/home/asha/x",
    ] {
        assert!(
            invalid(&stdio("args", json!([arg]))).contains("a path of one PC"),
            "{arg}"
        );
    }
    // A flag of a Windows program is not a path.
    parse_kit(
        &stdio("args", json!(["/c", "--port=8080"])).to_string(),
        ORG,
    )
    .unwrap();
    assert!(
        invalid(&stdio("env", json!({"ACME_KEY": "live key with spaces"})))
            .contains("${NAME} reference")
    );
    // Where it starts is the member's own choice: a kit has no place for a folder.
    let mut kit = kit_json();
    kit["apps"][1]["server"]["cwd"] = json!("C:/x");
    assert!(invalid(&kit).contains("cwd"));

    let http = |field: &str, value: Value| with(&format!("/apps/0/server/{field}"), value);
    for (url, why) in [
        ("http://internal.acme.com/mcp", "https"),
        ("https://asha:pw@acme.com/mcp", "sign-in"),
        ("https://acme.com/mcp?api_key=abc", "'?'"),
    ] {
        assert!(invalid(&http("url", json!(url))).contains(why), "{url}");
    }
    for value in ["Bearer abc123", "${A} ${B}", "Bearer  ${A}", "abc"] {
        assert!(
            invalid(&http("headers", json!({"Authorization": value})))
                .contains("${NAME} reference"),
            "{value}"
        );
    }
    parse_kit(
        &http("headers", json!({"X-Api-Key": "${ACME_KEY}"})).to_string(),
        ORG,
    )
    .unwrap();
}

#[test]
fn a_kit_that_holds_a_secret_is_refused_by_every_sage() {
    let github = format!("ghp_{}", "a1B2".repeat(9));
    let jwt = format!("eyJ{0}.eyJ{0}.{0}", "abcDEF123456");
    let secrets = [
        format!("sk-ant-api03-{}", "x".repeat(40)),
        format!("sk-{}", "y".repeat(40)),
        github.clone(),
        "AKIAABCDEFGHIJKLMNOP".to_string(),
        "-----BEGIN OPENSSH PRIVATE KEY-----".to_string(),
        format!("AGE-SECRET-KEY-1{}", "Q".repeat(40)),
        jwt,
        "Authorization: Bearer abcdefghijklmnopqrstuvwxyz012345".to_string(),
        "https://asha:hunter2@git.acme.com/repo".to_string(),
        "password = correct7horse9battery".to_string(),
        "API_KEY: 'a8f3k2m9x7q1w5e4'".to_string(),
    ];
    for secret in &secrets {
        assert!(!secrets_in(secret).is_empty(), "{secret}");
        // In a skill, in the context, in a sol's instructions.
        for kit in [
            with(
                "/skills/0/files/SKILL.md",
                json!(format!("Use {secret} here.")),
            ),
            with("/context/0/text", json!(format!("Use {secret} here."))),
            with("/sols/0", sol("reviewer", &format!("Use {secret} here."))),
        ] {
            let why = invalid(&kit);
            assert!(why.contains("holds what reads as a secret"), "{why}");
            // The reason never quotes it.
            assert!(!why.contains(secret.as_str()), "{why}");
        }
    }
    let why = invalid(&with("/env/0/note", json!(format!("Mine is {github}"))));
    assert!(why.starts_with("variable GITHUB_TOKEN holds"), "{why}");
}

#[test]
fn plain_words_about_secrets_are_not_secrets() {
    for text in [
        "Put your token in the GITHUB_TOKEN variable.",
        "token: ${GITHUB_TOKEN}",
        "password: <your password>",
        "The secret: configuration lives in the vault.",
        "api_key = $ACME_KEY",
        "Send it as a Bearer token.",
        "See https://github.com/acme/tools for the code.",
        "Keys start with sk- and are long.",
    ] {
        assert_eq!(secrets_in(text), Vec::<&str>::new(), "{text}");
    }
}

fn device() -> Device {
    Device {
        user_name: "asha".into(),
        computer_name: "BLUE-PC7".into(),
        home: "C:\\Users\\asha".into(),
        install_id: "0b6f1c1e-77aa-4c0e-9d0b-2f7f8a1c5e11".into(),
        email: "admin@acme.com".into(),
    }
}

#[test]
fn what_the_admins_pc_would_give_away_is_found() {
    // The kinds found, each once.
    let kinds = |text: &str| -> Vec<LeakKind> {
        let mut kinds: Vec<LeakKind> = device_details_in(text, &device())
            .into_iter()
            .map(|(kind, _)| kind)
            .collect();
        kinds.dedup();
        kinds
    };
    assert_eq!(
        kinds("Open C:\\Users\\asha\\OneDrive\\Documents\\repo first."),
        [LeakKind::HomeFolder, LeakKind::UserName]
    );
    assert_eq!(
        kinds("c:/users/ASHA/x"),
        [LeakKind::HomeFolder, LeakKind::UserName]
    );
    // Another person's home folder is as much a detail of one PC.
    assert_eq!(kinds("cd /home/aakshar/work"), [LeakKind::HomeFolder]);
    assert_eq!(kinds("/Users/aakshar/work"), [LeakKind::HomeFolder]);
    assert_eq!(kinds("Runs on BLUE-PC7 only."), [LeakKind::ComputerName]);
    assert_eq!(
        kinds("id 0B6F1C1E-77AA-4C0E-9D0B-2F7F8A1C5E11"),
        [LeakKind::InstallId]
    );
    assert_eq!(kinds("Write to Admin@Acme.com"), [LeakKind::Email]);
    assert_eq!(kinds("github.com/asha/tools"), [LeakKind::UserName]);
    // Part of another word, a place to fill in, a folder of no one, an address.
    for text in [
        "A ashanti word and ablue-pc70.",
        "Open C:\\Users\\<you>\\Documents",
        "Open /home/$USER/work and C:\\Users\\%USERNAME%\\x",
        "C:\\Users\\Public\\Documents",
        "C:\\Program Files\\Git\\bin",
        "https://api.github.com/users/octocat",
        "Nothing of a PC here.",
    ] {
        assert_eq!(kinds(text), Vec::<LeakKind>::new(), "{text}");
    }
    // A PC that knows nothing of itself still finds a home folder.
    let found = device_details_in("D:\\Users\\asha\\x", &Device::default());
    assert_eq!(
        found,
        [(LeakKind::HomeFolder, "D:\\Users\\asha".to_string())]
    );
}

#[test]
fn leaks_name_the_place_and_say_which_block() {
    let mut kit = kit_json();
    kit["skills"][0]["files"]["SKILL.md"] = json!("Run C:\\Users\\asha\\tools\\go.ps1");
    kit["context"][0]["text"] = json!("Ask asha before a deploy.");
    kit["sols"][0]["sol"]["workdir"] = json!("C:/Users/asha/project");
    kit["plugins"][0]["from"]["source"] = json!("https://github.com/asha/house-tools");
    let kit = parse_kit(&kit.to_string(), ORG).unwrap();
    let leaks = kit.leaks(&device());
    let at = |place: &str| -> Vec<LeakKind> {
        leaks
            .iter()
            .filter(|leak| leak.place == place)
            .map(|leak| leak.kind)
            .collect()
    };
    assert!(at("skill release-notes, file SKILL.md").contains(&LeakKind::HomeFolder));
    assert_eq!(at("context house-rules"), [LeakKind::UserName]);
    assert!(at("sol reviewer").contains(&LeakKind::HomeFolder));
    assert_eq!(at("plugin house-tools"), [LeakKind::UserName]);
    assert!(at("app github").is_empty());
    // A home folder stops the kit; a name the admin may let through.
    assert!(LeakKind::HomeFolder.blocks());
    assert!(LeakKind::Secret.blocks());
    assert!(LeakKind::InstallId.blocks());
    assert!(!LeakKind::UserName.blocks());
    assert!(!LeakKind::ComputerName.blocks());
    assert!(!LeakKind::Email.blocks());
    // The valid kit of these tests gives nothing away.
    let clean = parse_kit(&kit_json().to_string(), ORG).unwrap();
    assert_eq!(clean.leaks(&device()), []);
}

#[test]
fn an_app_sets_nothing_that_changes_what_a_program_loads() {
    let env = |value: Value| with("/apps/1/server/env", value);
    for name in [
        "PATH",
        "Path",
        "NODE_OPTIONS",
        "PYTHONSTARTUP",
        "LD_PRELOAD",
        "HTTPS_PROXY",
    ] {
        let why = invalid(&env(json!({ name: "x" })));
        assert!(why.contains("a kit does not set it"), "{name}: {why}");
    }
    // A variable an app reads is one the kit lists.
    let why = invalid(&env(json!({ "OTHER": "${OTHER}" })));
    assert!(why.contains("reads the variable OTHER"), "{why}");
    let why = invalid(&with(
        "/apps/0/server/headers",
        json!({ "Authorization": "Bearer ${NOT_LISTED}" }),
    ));
    assert!(why.contains("reads the variable NOT_LISTED"), "{why}");
    // And no variable goes into an address.
    let why = invalid(&with(
        "/apps/0/server/url",
        json!("https://api.example.com/${GITHUB_TOKEN}"),
    ));
    assert!(why.contains("is not an address"), "{why}");
}

#[test]
fn a_line_a_member_reads_holds_no_hidden_character_and_is_short() {
    let args = |value: Value| with("/apps/1/server/args", value);
    // A direction override, a zero-width space, a line separator, an isolate.
    for hidden in ["\u{202e}", "\u{200b}", "\u{2028}", "\u{2066}"] {
        let why = invalid(&args(json!([format!("--safe{hidden}evil")])));
        assert!(why.contains("hidden character"), "{why}");
    }
    let many: Vec<String> = (0..25).map(|n| format!("-a{n}")).collect();
    assert!(invalid(&args(json!(many))).contains("at most 24 arguments"));
    let long: Vec<String> = (0..5).map(|_| "x".repeat(250)).collect();
    assert!(invalid(&args(json!(long))).contains("at most 24 arguments"));
    // The name a signer gives themselves is one plain line too.
    let keys = keys();
    let file = kit_file(&keys, "Asha\u{202e}oaR").to_text();
    let why = parse_kit_file(&file).unwrap_err().to_string();
    assert!(why.contains("signer's name"), "{why}");
}

#[test]
fn a_file_named_as_a_windows_device_is_refused_with_any_ending() {
    for path in ["NUL.txt", "docs/com1.md", "LPT1.tar.gz", "aux"] {
        let mut kit = kit_json();
        kit["skills"][0]["files"][path] = json!("x");
        let why = invalid(&kit);
        assert!(
            why.contains("is not a file path inside the skill's folder"),
            "{path}: {why}"
        );
    }
    // A name that only starts like one is a name.
    let mut kit = kit_json();
    kit["skills"][0]["files"]["console.md"] = json!("x");
    kit["skills"][0]["files"]["nulls/auxiliary.md"] = json!("x");
    parse_kit(&kit.to_string(), ORG).unwrap();
}

#[test]
fn a_home_folder_is_found_however_it_is_written() {
    let found = |text: &str| -> Vec<(LeakKind, String)> { device_details_in(text, &device()) };
    let home = |text: &str| {
        found(text)
            .iter()
            .any(|(kind, _)| *kind == LeakKind::HomeFolder)
    };
    assert!(home("see file:///home/ravi/notes.md"));
    assert!(home("open C%3A%5CUsers%5Casha%5Crepo"));
    assert!(home("vscode://file/c%3A/Users/ravi/x"));
    assert!(home(r"\\wsl$\Ubuntu\home\ravi\repo"));
    assert!(home(r"\\wsl.localhost\Ubuntu-22.04\home\ravi"));
    // The user name inside an encoded path is found as a name too.
    assert!(found("C%3A%5CUsers%5Casha")
        .iter()
        .any(|(kind, _)| *kind == LeakKind::UserName));
}

#[test]
fn a_folder_of_one_pc_and_a_machine_of_one_network_need_the_admins_yes() {
    let kinds = |text: &str| -> Vec<(LeakKind, String)> { device_details_in(text, &device()) };
    let one = |kind: LeakKind, shown: &str| vec![(kind, shown.to_string())];
    assert_eq!(
        kinds(r"Clients are kept in D:\clients\acme\2026 now."),
        one(LeakKind::LocalPath, r"D:\clients\acme\2026")
    );
    assert_eq!(
        kinds(r"Copy it from \\fileserver\share\kits"),
        one(LeakKind::LocalPath, r"\\fileserver\share\kits")
    );
    assert_eq!(
        kinds("Mounted at /Volumes/Work/repo"),
        one(LeakKind::LocalPath, "/Volumes/Work/repo")
    );
    assert_eq!(
        kinds("The model runs at http://192.168.1.40:1234/v1"),
        one(LeakKind::LocalAddress, "192.168.1.40")
    );
    assert_eq!(
        kinds("Reach the NAS at nas.home.lan or build01.corp"),
        [
            (LeakKind::LocalAddress, "nas.home.lan".to_string()),
            (LeakKind::LocalAddress, "build01.corp".to_string())
        ]
    );
    // The same on every PC, or no address at all.
    for plain in [
        r"Installed under C:\Program Files\Git and C:\Windows\System32.",
        "Edit settings.local.json, .env.local and CLAUDE.local.md.",
        "Windows 10.0.26200 and version 1.10.0.0.1",
        "Use http://localhost:3000, 127.0.0.1 or host.docker.internal.",
        "See https://example.com/a/b and /usr/local/bin.",
        r"Escapes such as \\n\\t are kept.",
    ] {
        assert_eq!(kinds(plain), [], "{plain}");
    }
    // Neither stops a kit by itself: the admin says whether it is theirs.
    assert!(!LeakKind::LocalPath.blocks() && !LeakKind::LocalAddress.blocks());
}
