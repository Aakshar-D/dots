use std::path::Path;

use dots_core::fetch::found::{
    find, hook_commands, server_config, Findings, FoundKind, PLUGIN_MAX,
};
use dots_core::library::{check_name, LibraryKind, McpServerConfig};
use dots_core::Error;
use serde_json::json;

fn w(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn skill(root: &Path, dir: &str, name: &str) {
    w(
        root,
        &format!("{dir}/SKILL.md"),
        &format!("---\nname: {name}\ndescription: does {name}\n---\nbody\n"),
    );
}

fn keys(f: &Findings) -> Vec<String> {
    f.found.iter().map(|x| x.key.clone()).collect()
}

#[test]
fn a_plugin_at_the_root() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    w(r, ".claude-plugin/plugin.json", r#"{"name":"house-tools"}"#);
    skill(r, "skills/a", "a");
    skill(r, "skills/b", "b");
    skill(r, "skills/c", "c");
    w(r, "commands/x.md", "x");
    w(r, "commands/y.md", "y");
    w(
        r,
        ".mcp.json",
        r#"{"mcpServers":{"s":{"command":"node","args":["s.js"]}}}"#,
    );
    w(r, "hooks/hooks.json", "{}");
    let f = find(r, "repo");
    assert!(f.cannot_add.is_empty(), "{:?}", f.cannot_add);
    assert_eq!(f.found.len(), 1);
    let p = &f.found[0];
    assert_eq!(p.key, "plugin:");
    assert_eq!(p.kind, FoundKind::Plugin);
    assert_eq!(p.name, "house-tools");
    assert_eq!(p.summary, "3 skills, 2 commands, 1 MCP server, hooks");
    assert_eq!(p.folder, "");
    assert!(!p.registry_package);
}

#[test]
fn a_plugin_with_no_manifest_takes_the_repositorys_name() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join(".incoming-01ABC");
    skill(&root, "skills/a", "a");
    let f = find(&root, "house-tools");
    assert_eq!(f.found.len(), 1);
    assert_eq!(f.found[0].name, "house-tools");
    assert_eq!(f.found[0].summary, "1 skill");
    assert!(!serde_json::to_string(&f.found)
        .unwrap()
        .contains(".incoming"));
}

#[test]
fn a_marketplace_lists_its_own_folders() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    w(
        r,
        ".claude-plugin/marketplace.json",
        r#"{"name":"m","plugins":[
            {"name":"a","source":"./plugins/a"},
            {"name":"b-entry","source":"plugins/b"}]}"#,
    );
    w(
        r,
        "plugins/a/.claude-plugin/plugin.json",
        r#"{"name":"alpha"}"#,
    );
    skill(r, "plugins/a/skills/s", "s");
    skill(r, "plugins/b/skills/s", "s");
    let f = find(r, "repo");
    assert!(f.cannot_add.is_empty(), "{:?}", f.cannot_add);
    assert_eq!(keys(&f), vec!["plugin:plugins/a", "plugin:plugins/b"]);
    assert_eq!(f.found[0].name, "alpha");
    assert_eq!(f.found[0].folder, "plugins/a");
    assert_eq!(f.found[1].name, "b-entry");
}

#[test]
fn a_marketplace_entry_elsewhere_is_not_followed() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    w(
        r,
        ".claude-plugin/marketplace.json",
        &json!({"name":"m","plugins":[
            {"name":"gh","source":{"source":"github","repo":"x/y"}},
            {"name":"u","source":{"source":"url","url":"https://example.com/p.git"}},
            {"name":"up","source":"../x"},
            {"name":"abs","source":"/etc"},
            {"name":"addr","source":"https://github.com/x/z"},
            {"name":"missing","source":"./nope"},
            {"name":"ok","source":"./ok"}
        ]})
        .to_string(),
    );
    skill(r, "ok/skills/s", "s");
    let f = find(r, "repo");
    assert_eq!(keys(&f), vec!["plugin:ok"]);
    let why = |n: &str| {
        f.cannot_add
            .iter()
            .find(|c| c.name == n)
            .unwrap_or_else(|| panic!("no {n}: {:?}", f.cannot_add))
            .why
            .clone()
    };
    assert!(why("gh").contains("x/y"));
    assert!(why("u").contains("https://example.com/p.git"));
    assert!(why("up").contains("../x"));
    assert!(why("abs").contains("/etc"));
    assert!(why("addr").contains("https://github.com/x/z"));
    assert!(why("missing").contains("./nope"));
    assert_eq!(f.cannot_add.len(), 6);
}

#[test]
fn a_marketplace_source_cannot_go_through_a_link() {
    let d = tempfile::tempdir().unwrap();
    let outer = d.path();
    let r = outer.join("root");
    w(
        &r,
        ".claude-plugin/marketplace.json",
        r#"{"plugins":[{"name":"p","source":"a/../../other"}]}"#,
    );
    skill(outer, "other/skills/s", "s");
    let f = find(&r, "repo");
    assert!(f.found.is_empty());
    assert_eq!(f.cannot_add.len(), 1);
}

#[test]
fn servers_of_a_bare_mcp_json() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    w(
        r,
        ".mcp.json",
        r#"{"one":{"command":"node","args":["a.js","--x"]},"two":{"type":"http","url":"https://x.test/mcp"}}"#,
    );
    let f = find(r, "repo");
    assert_eq!(
        keys(&f),
        vec!["server:.mcp.json#one", "server:.mcp.json#two"]
    );
    assert_eq!(f.found[0].kind, FoundKind::Server);
    assert_eq!(f.found[0].summary, "node a.js --x");
    assert_eq!(f.found[1].summary, "https://x.test/mcp");
    assert_eq!(f.found[0].folder, "");
    assert!(!f.found[0].registry_package);
}

#[test]
fn a_plugins_mcp_json_is_not_listed_twice() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    w(r, ".claude-plugin/plugin.json", r#"{"name":"p"}"#);
    w(r, ".mcp.json", r#"{"mcpServers":{"s":{"command":"node"}}}"#);
    let f = find(r, "repo");
    assert_eq!(keys(&f), vec!["plugin:"]);
    assert_eq!(f.found[0].summary, "1 MCP server");
}

fn server_json(r: &Path, text: serde_json::Value) {
    w(r, "server.json", &text.to_string());
}

#[test]
fn server_json_remote() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    server_json(
        r,
        json!({"name":"io.github.acme/search","remotes":[{"type":"streamable-http","url":"https://s.test/mcp",
            "headers":[{"name":"X-Api-Key","isSecret":true},{"name":"X-Fixed","value":"1"}]}]}),
    );
    let f = find(r, "repo");
    assert_eq!(keys(&f), vec!["server:server.json#search"]);
    assert_eq!(f.found[0].name, "search");
    assert_eq!(f.found[0].summary, "https://s.test/mcp");
    assert!(!f.found[0].registry_package);
    let c = server_config(r, "server:server.json#search", Path::new("/copy")).unwrap();
    match c {
        McpServerConfig::Http { url, headers } => {
            assert_eq!(url, "https://s.test/mcp");
            assert_eq!(headers["X-Api-Key"], "${SEARCH_X_API_KEY}");
            assert_eq!(headers["X-Fixed"], "1");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn server_json_npm_and_pypi() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    server_json(
        r,
        json!({"name":"io.github.acme/s","packages":[{"registryType":"npm","identifier":"@acme/s","version":"2.1.0",
            "transport":{"type":"stdio"},"environmentVariables":[{"name":"TOKEN"},{"name":"MODE","value":"fast"}]}]}),
    );
    let f = find(r, "repo");
    assert_eq!(f.found.len(), 1, "{:?}", f.cannot_add);
    assert!(f.found[0].registry_package);
    assert_eq!(f.found[0].summary, "npx -y @acme/s@2.1.0");
    match server_config(r, "server:server.json#s", d.path()).unwrap() {
        McpServerConfig::Stdio {
            command,
            args,
            cwd,
            env,
        } => {
            assert_eq!(command, "npx");
            assert_eq!(args, vec!["-y", "@acme/s@2.1.0"]);
            assert_eq!(cwd, None);
            assert_eq!(env["TOKEN"], "${TOKEN}");
            assert_eq!(env["MODE"], "fast");
        }
        other => panic!("{other:?}"),
    }
    // the older spelling
    server_json(
        r,
        json!({"name":"acme/s","packages":[{"registry_type":"pypi","name":"acme-s","version":"0.3.1"}]}),
    );
    let f = find(r, "repo");
    assert!(f.found[0].registry_package);
    match server_config(r, "server:server.json#s", d.path()).unwrap() {
        McpServerConfig::Stdio { command, args, .. } => {
            assert_eq!(command, "uvx");
            assert_eq!(args, vec!["acme-s==0.3.1"]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn server_json_without_a_version_or_of_another_kind() {
    for (pkg, why) in [
        (json!({"registryType":"npm","identifier":"x"}), "version"),
        (
            json!({"registryType":"oci","identifier":"x","version":"1"}),
            "oci",
        ),
        (
            json!({"registryType":"npm","identifier":"--evil","version":"1"}),
            "--evil",
        ),
        (
            json!({"registryType":"npm","identifier":"x","version":"1 && rm"}),
            "version",
        ),
    ] {
        let d = tempfile::tempdir().unwrap();
        server_json(d.path(), json!({"name":"a/b","packages":[pkg]}));
        let f = find(d.path(), "repo");
        assert!(f.found.is_empty());
        assert_eq!(f.cannot_add.len(), 1, "{why}");
        assert!(f.cannot_add[0].why.contains(why), "{:?}", f.cannot_add);
    }
}

#[test]
fn a_package_name_must_be_one_the_registry_gives() {
    // A path, an absolute path or `user/repo` would make npx or uvx fetch something that is not
    // a registry package, while the item says it is one.
    for (kind, id) in [
        ("npm", "./x"),
        ("npm", "/x"),
        ("npm", "user/repo"),
        ("npm", "@scope/../x"),
        ("pypi", "./x"),
        ("pypi", "/x"),
        ("pypi", "user/repo"),
    ] {
        let d = tempfile::tempdir().unwrap();
        server_json(
            d.path(),
            json!({"name":"a/b","packages":[{"registryType":kind,"identifier":id,"version":"1.0.0"}]}),
        );
        let f = find(d.path(), "repo");
        assert!(f.found.is_empty(), "{kind} {id}: {:?}", f.found);
        assert_eq!(f.cannot_add.len(), 1, "{kind} {id}");
        assert!(
            f.cannot_add[0].why.contains("is not a plain package name"),
            "{:?}",
            f.cannot_add
        );
    }
    for (kind, id) in [
        ("npm", "@acme/s"),
        ("npm", "left-pad"),
        ("pypi", "acme-s"),
        ("pypi", "Acme.S_2"),
    ] {
        let d = tempfile::tempdir().unwrap();
        server_json(
            d.path(),
            json!({"name":"a/b","packages":[{"registryType":kind,"identifier":id,"version":"1.0.0"}]}),
        );
        let f = find(d.path(), "repo");
        assert_eq!(f.found.len(), 1, "{kind} {id}: {:?}", f.cannot_add);
    }
}

#[test]
fn a_plugin_over_50_mb_cannot_be_added() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    skill(r, "skills/a", "a");
    let big = std::fs::File::create(r.join("skills/a/big.bin")).unwrap();
    big.set_len(PLUGIN_MAX + 1).unwrap();
    let f = find(r, "repo");
    assert!(f.found.is_empty());
    assert_eq!(f.cannot_add.len(), 1);
    assert_eq!(f.cannot_add[0].name, "repo");
    assert!(f.cannot_add[0].why.contains("larger than 50 MB"));
}

#[test]
fn nothing_found() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "README.md", "hi");
    let f = find(d.path(), "repo");
    assert!(f.found.is_empty() && f.cannot_add.is_empty());
}

#[test]
fn no_path_of_the_folder_is_in_what_is_found() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path().join("holding-folder-name");
    w(
        &r,
        ".mcp.json",
        r#"{"mcpServers":{"s":{"command":"${CLAUDE_PLUGIN_ROOT}/x"}}}"#,
    );
    w(
        &r,
        "skills/a/SKILL.md",
        "---\nname: a\ndescription: d\n---\n",
    );
    w(&r, "hooks/hooks.json", "{}");
    let f = find(&r, "repo");
    let text =
        serde_json::to_string(&f.found).unwrap() + &serde_json::to_string(&f.cannot_add).unwrap();
    assert!(!text.contains("holding-folder-name"), "{text}");
    let slash = r.to_string_lossy().replace('\\', "/");
    assert!(!text.contains(&slash) && !text.contains(&*r.to_string_lossy()));
}

#[test]
fn hook_commands_from_hooks_json_and_the_manifest() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    w(
        r,
        "hooks/hooks.json",
        r#"{"hooks":{"PreToolUse":[{"matcher":"*","hooks":[{"type":"command","command":"a.sh"},{"type":"command","command":"b.sh"}]}]}}"#,
    );
    w(
        r,
        ".claude-plugin/plugin.json",
        r#"{"name":"p","hooks":{"Stop":[{"hooks":[{"type":"command","command":"c.sh"}]}]}}"#,
    );
    let got = hook_commands(r);
    assert!(got.left_out.is_empty());
    assert_eq!(
        got.commands,
        vec![
            ("hooks/hooks.json".to_string(), "a.sh".to_string()),
            ("hooks/hooks.json".to_string(), "b.sh".to_string()),
            (".claude-plugin/plugin.json".to_string(), "c.sh".to_string()),
        ]
    );
    let empty = tempfile::tempdir().unwrap();
    assert!(hook_commands(empty.path()).commands.is_empty());
}

#[test]
fn server_config_points_into_the_copy() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("root");
    let copy = d.path().join("copy");
    w(&root, "s.js", "x");
    w(&root, "server/index.js", "x");
    w(
        &root,
        ".mcp.json",
        &json!({"mcpServers":{
            "a":{"command":"node","args":["${CLAUDE_PLUGIN_ROOT}/s.js"],"env":{"R":"${CLAUDE_PLUGIN_ROOT}/d"}},
            "b":{"command":"node","args":["./s.js"]},
            "c":{"command":"node","args":["server/index.js"]},
            "d":{"command":"npx","args":["-y","x"]},
            "e":{"command":"node","args":["../x"]},
            "f":{"command":"node","args":["s.js"],"cwd":"sub"},
            "g":{"command":"node","cwd":"../up"},
            "h":{"command":"node","cwd":"/abs"},
            "i":{"command":"node","cwd":"${CLAUDE_PLUGIN_ROOT}/sub"}
        }})
        .to_string(),
    );
    let copy_text = copy.to_string_lossy().into_owned();
    let get = |n: &str| server_config(&root, &format!("server:.mcp.json#{n}"), &copy);
    let stdio = |c: McpServerConfig| match c {
        McpServerConfig::Stdio {
            command,
            args,
            cwd,
            env,
        } => (command, args, cwd, env),
        other => panic!("{other:?}"),
    };
    let (_, args, cwd, env) = stdio(get("a").unwrap());
    assert_eq!(args[0], format!("{copy_text}/s.js"));
    assert_eq!(cwd.as_deref(), Some(copy_text.as_str()));
    assert_eq!(env["R"], format!("{copy_text}/d"));
    let (_, args, cwd, _) = stdio(get("b").unwrap());
    assert_eq!(args, vec!["./s.js"]);
    assert_eq!(cwd.as_deref(), Some(copy_text.as_str()));
    assert!(stdio(get("c").unwrap()).2.is_some());
    assert_eq!(stdio(get("d").unwrap()).2, None);
    assert_eq!(stdio(get("e").unwrap()).2, None);
    assert_eq!(stdio(get("e").unwrap()).1, vec!["../x"]);
    assert_eq!(
        stdio(get("f").unwrap()).2.unwrap(),
        copy.join("sub").to_string_lossy()
    );
    assert!(matches!(get("g"), Err(Error::Invalid(_))));
    assert!(matches!(get("h"), Err(Error::Invalid(_))));
    assert_eq!(
        stdio(get("i").unwrap()).2.unwrap(),
        format!("{copy_text}/sub")
    );
    assert!(matches!(get("zz"), Err(Error::NotFound(_))));
    assert!(matches!(
        server_config(&root, "server:nope.json#a", &copy),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        server_config(&root, "plugin:", &copy),
        Err(Error::NotFound(_) | Error::Invalid(_))
    ));
}

#[test]
fn a_bad_proposed_name_is_made_valid() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    w(
        r,
        ".claude-plugin/plugin.json",
        r#"{"name":"House Tools!"}"#,
    );
    skill(r, "skills/a", "a");
    let f = find(r, "repo");
    check_name(LibraryKind::Plugin, &f.found[0].name).unwrap();
    assert_eq!(f.found[0].name, "House-Tools");

    let d = tempfile::tempdir().unwrap();
    w(
        d.path(),
        ".mcp.json",
        r#"{"My Server!!":{"command":"x"},"___":{"command":"y"},"a__b":{"command":"z"}}"#,
    );
    let f = find(d.path(), "repo");
    for x in &f.found {
        check_name(LibraryKind::McpServer, &x.name).unwrap();
    }
    let names: Vec<_> = f.found.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, vec!["my-server", "server", "a_b"]);
    let long = "x".repeat(100);
    let d = tempfile::tempdir().unwrap();
    w(
        d.path(),
        ".claude-plugin/plugin.json",
        &json!({"name": long}).to_string(),
    );
    skill(d.path(), "skills/a", "a");
    // A name longer than the Library allows is not cut into another name: it cannot be added.
    let f = find(d.path(), "repo");
    assert!(f.found.is_empty(), "{:?}", f.found);
    assert_eq!(f.cannot_add.len(), 1);
    assert!(
        f.cannot_add[0].why.contains("longer than 64 characters"),
        "{:?}",
        f.cannot_add
    );
    // A repository's own name is no name the repository wrote: it is made valid.
    let d = tempfile::tempdir().unwrap();
    skill(d.path(), "skills/a", "a");
    let f = find(d.path(), &"r".repeat(100));
    check_name(LibraryKind::Plugin, &f.found[0].name).unwrap();
}

#[test]
fn a_name_with_a_hidden_character_cannot_be_added() {
    let d = tempfile::tempdir().unwrap();
    w(
        d.path(),
        ".mcp.json",
        &json!({"a\u{202e}b": {"command": "x"}, "c\u{200b}": {"command": "x"},
                "d\ne": {"command": "x"}, "ok": {"command": "x"}})
        .to_string(),
    );
    let f = find(d.path(), "repo");
    assert_eq!(keys(&f), vec!["server:.mcp.json#ok"]);
    assert_eq!(f.cannot_add.len(), 3, "{:?}", f.cannot_add);
    for c in &f.cannot_add {
        assert!(c.why.contains("hidden character"), "{c:?}");
        assert!(!c
            .name
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\u{202e}' | '\u{200b}')));
    }
    let d = tempfile::tempdir().unwrap();
    w(
        d.path(),
        ".claude-plugin/plugin.json",
        &json!({"name": "house\u{202e}tools"}).to_string(),
    );
    skill(d.path(), "skills/a", "a");
    let f = find(d.path(), "repo");
    assert!(f.found.is_empty(), "{:?}", f.found);
    assert_eq!(f.cannot_add.len(), 1);
}

/// `json` padded with spaces to exactly `len` bytes.
fn padded(json: &str, len: usize) -> String {
    format!("{json}{}", " ".repeat(len - json.len()))
}

#[test]
fn a_plugin_with_an_oversized_mcp_json_cannot_be_added() {
    const MIB: usize = 1024 * 1024;
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    skill(r, "skills/a", "a");
    w(r, ".mcp.json", &padded(r#"{"mcpServers":{}}"#, MIB + 1));
    let f = find(r, "repo");
    assert!(f.found.is_empty(), "{:?}", f.found);
    assert_eq!(f.cannot_add.len(), 1, "{:?}", f.cannot_add);
    assert!(f.cannot_add[0].why.contains(".mcp.json"));
    assert!(f.cannot_add[0].why.contains("larger than 1 MB"));
    // exactly 1 MiB passes
    w(r, ".mcp.json", &padded(r#"{"mcpServers":{}}"#, MIB));
    let f = find(r, "repo");
    assert_eq!(keys(&f), vec!["plugin:"], "{:?}", f.cannot_add);
}

#[test]
fn a_plugin_with_an_oversized_plugin_json_cannot_be_added() {
    const MIB: usize = 1024 * 1024;
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    skill(r, "skills/a", "a");
    w(
        r,
        ".claude-plugin/plugin.json",
        &padded(r#"{"name":"p"}"#, MIB + 1),
    );
    let f = find(r, "repo");
    assert!(f.found.is_empty(), "{:?}", f.found);
    assert_eq!(f.cannot_add.len(), 1, "{:?}", f.cannot_add);
    assert!(f.cannot_add[0].why.contains("plugin.json"));
    assert!(f.cannot_add[0].why.contains("larger than 1 MB"));
    w(
        r,
        ".claude-plugin/plugin.json",
        &padded(r#"{"name":"p"}"#, MIB),
    );
    let f = find(r, "repo");
    assert_eq!(keys(&f), vec!["plugin:"], "{:?}", f.cannot_add);
}

#[test]
fn hook_commands_reads_each_file_once_and_returns_at_most_200() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let many: Vec<String> = (0..300)
        .map(|i| format!(r#"{{"command":"c{i}"}}"#))
        .collect();
    w(r, "hooks/hooks.json", &format!("[{}]", many.join(",")));
    w(
        r,
        ".claude-plugin/plugin.json",
        r#"{"name":"p","hooks":["hooks/hooks.json","./hooks/HOOKS.json","hooks\\hooks.json"]}"#,
    );
    let got = hook_commands(r);
    assert_eq!(got.commands.len(), 200);
    assert_eq!(got.left_out, vec![("hooks/hooks.json".to_string(), 100)]);
    assert_eq!(got.commands[0].1, "c0");
}

#[test]
fn hook_commands_reads_at_most_16_hook_files() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let mut paths = Vec::new();
    for i in 0..20 {
        w(
            r,
            &format!("h/f{i}.json"),
            &format!(r#"{{"command":"f{i}"}}"#),
        );
        paths.push(format!("\"h/f{i}.json\""));
    }
    w(
        r,
        ".claude-plugin/plugin.json",
        &format!(r#"{{"name":"p","hooks":[{}]}}"#, paths.join(",")),
    );
    let got = hook_commands(r);
    let files: Vec<&str> = got
        .commands
        .iter()
        .filter(|(_, c)| c.starts_with('f'))
        .map(|(f, _)| f.as_str())
        .collect();
    assert_eq!(files.len(), 16);
    assert!(got
        .commands
        .iter()
        .any(|(_, c)| c.contains("only the first 16")));
}

#[test]
fn a_hook_command_is_cut_to_64_kib() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    w(
        r,
        "hooks/hooks.json",
        &format!(r#"{{"command":"{}"}}"#, "x".repeat(200_000)),
    );
    assert_eq!(hook_commands(r).commands[0].1.len(), 64 * 1024);
}

/// A manifest whose `hooks` array names `missing` paths that are not there, then `h/real.json`.
fn missing_then_real(r: &Path, missing: usize) {
    w(r, "h/real.json", r#"{"command":"real"}"#);
    let mut paths: Vec<String> = (0..missing)
        .map(|i| format!("\"h/missing{i}.json\""))
        .collect();
    paths.push("\"h/real.json\"".to_string());
    w(
        r,
        ".claude-plugin/plugin.json",
        &format!(r#"{{"name":"p","hooks":[{}]}}"#, paths.join(",")),
    );
}

#[test]
fn missing_hook_paths_count_toward_the_16_files() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    missing_then_real(r, 5_000);
    let start = std::time::Instant::now();
    let got = hook_commands(r);
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
    assert!(
        !got.commands.iter().any(|(_, c)| c == "real"),
        "{:?}",
        got.commands
    );
    assert!(
        got.commands
            .iter()
            .any(|(f, c)| f == ".claude-plugin/plugin.json"
                && c.contains("only the first 16")
                && c.contains("4985 more")),
        "{:?}",
        got.commands
    );

    let d = tempfile::tempdir().unwrap();
    missing_then_real(d.path(), 15);
    let got = hook_commands(d.path());
    assert!(
        got.commands
            .iter()
            .any(|(f, c)| f == "h/real.json" && c == "real"),
        "{:?}",
        got.commands
    );
    assert!(!got
        .commands
        .iter()
        .any(|(_, c)| c.contains("only the first 16")));
}

#[test]
fn notes_on_hook_paths_outside_the_plugin_are_once_each_clipped_and_within_200() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let mut paths = vec![format!("../{}", "\u{e9}".repeat(40_000))];
    paths.extend((0..49).map(|_| "../same".to_string()));
    paths.extend((0..250).map(|i| format!("../o{i}")));
    assert_eq!(paths.len(), 300);
    w(
        r,
        ".claude-plugin/plugin.json",
        &json!({"name": "p", "hooks": paths}).to_string(),
    );
    let got = hook_commands(r);
    assert!(got.commands.len() <= 200, "{}", got.commands.len());
    let mut texts = std::collections::HashSet::new();
    for (_, c) in &got.commands {
        assert!(texts.insert(c.clone()), "{c} twice");
        assert!(c.len() <= 64 * 1024, "{}", c.len());
    }
    assert!(got.commands[0].1.starts_with("(hooks file \"../\u{e9}"));
    assert_eq!(
        got.commands
            .iter()
            .filter(|(_, c)| c.contains("\"../same\""))
            .count(),
        1
    );
    // 252 distinct notes: 200 are kept and the rest are counted.
    assert_eq!(
        got.left_out,
        vec![(".claude-plugin/plugin.json".to_string(), 52)]
    );
}

// ---- bounds on what one file can offer ----

/// An `.mcp.json` of about 1 MiB holding `n` tiny servers: `{"s0":{"command":"x"},...}`.
fn tiny_servers(n: usize) -> String {
    let mut text = String::from("{");
    for i in 0..n {
        if i > 0 {
            text.push(',');
        }
        text.push_str(&format!(r#""s{i}":{{"command":"x"}}"#));
    }
    text.push('}');
    text
}

#[test]
fn a_big_mcp_json_offers_at_most_200_servers_and_is_read_quickly() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    // Just under 1 MiB: the file is read, every server in it is valid.
    let mut n = 40_000;
    while tiny_servers(n + 1000).len() < 1024 * 1024 {
        n += 1000;
    }
    let text = tiny_servers(n);
    assert!(text.len() <= 1024 * 1024);
    w(r, ".mcp.json", &text);
    let started = std::time::Instant::now();
    let f = find(r, "repo");
    assert_eq!(f.found.len(), 200, "found {}", f.found.len());
    assert_eq!(f.cannot_add.len(), 1, "{:?}", &f.cannot_add[..3]);
    assert_eq!(f.cannot_add[0].name, ".mcp.json");
    assert_eq!(
        f.cannot_add[0].why,
        format!("and {} more were not read", n - 200)
    );
    let unpacked = dots_core::fetch::unpack::Unpacked {
        files: 1,
        bytes: text.len() as u64,
        blocks: Vec::new(),
    };
    let report = dots_core::fetch::check(r, &"a".repeat(40), &unpacked, &f);
    assert!(report.warnings.len() <= 500);
    let took = started.elapsed();
    assert!(took.as_secs() < 20, "find and check took {took:?}");
}

#[test]
fn a_plugin_with_more_than_200_servers_cannot_be_added() {
    for (n, offered) in [(200, true), (201, false)] {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        w(r, ".claude-plugin/plugin.json", r#"{"name":"p"}"#);
        w(r, ".mcp.json", &tiny_servers(n));
        let f = find(r, "repo");
        assert_eq!(f.found.len() == 1, offered, "{n}: {:?}", f.cannot_add);
        if !offered {
            assert_eq!(f.cannot_add.len(), 1, "{:?}", f.cannot_add);
            assert!(
                f.cannot_add[0].why.contains("more than 200 MCP servers"),
                "{:?}",
                f.cannot_add
            );
        }
        // The same in the manifest's `mcpServers`.
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        let servers: serde_json::Value = serde_json::from_str(&tiny_servers(n)).unwrap();
        w(
            r,
            ".claude-plugin/plugin.json",
            &json!({"name": "p", "mcpServers": servers}).to_string(),
        );
        let f = find(r, "repo");
        assert_eq!(f.found.len() == 1, offered, "{n}: {:?}", f.cannot_add);
    }
}

#[test]
fn a_marketplace_names_one_folder_in_one_spelling_only() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    w(
        r,
        ".claude-plugin/marketplace.json",
        &json!({"name":"m","plugins":[
            {"name":"a","source":"./Plug"},
            {"name":"b","source":"./plug"},
            {"name":"c","source":"./Plug."},
            {"name":"d","source":"./Plug "}
        ]})
        .to_string(),
    );
    skill(r, "Plug/skills/s", "s");
    let f = find(r, "repo");
    assert_eq!(keys(&f), vec!["plugin:Plug"], "{:?}", f.cannot_add);
    let names: Vec<&str> = f.cannot_add.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["b", "c", "d"], "{:?}", f.cannot_add);
    // On Windows all four open the one folder; only its own spelling is taken.
    #[cfg(windows)]
    for c in &f.cannot_add {
        assert!(
            c.why
                .contains("its folder name is not spelled as in the repository"),
            "{c:?}"
        );
    }
    // `Plug/...` opens `Plug` on Windows too.
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    w(
        r,
        ".claude-plugin/marketplace.json",
        r#"{"plugins":[{"name":"a","source":"./Plug"},{"name":"e","source":"Plug/..."}]}"#,
    );
    skill(r, "Plug/skills/s", "s");
    let f = find(r, "repo");
    assert_eq!(keys(&f), vec!["plugin:Plug"], "{:?}", f.cannot_add);
    assert_eq!(f.cannot_add.len(), 1, "{:?}", f.cannot_add);
}

#[test]
fn a_marketplace_of_5000_entries_is_read_to_200() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let entries: Vec<serde_json::Value> = (0..5000)
        .map(|i| json!({"name": format!("p{i}"), "source": format!("./nope{i}")}))
        .collect();
    w(
        r,
        ".claude-plugin/marketplace.json",
        &json!({"name": "m", "plugins": entries}).to_string(),
    );
    let f = find(r, "repo");
    assert!(f.found.is_empty());
    assert_eq!(f.cannot_add.len(), 201, "{}", f.cannot_add.len());
    assert_eq!(f.cannot_add[199].name, "p199");
    let last = f.cannot_add.last().unwrap();
    assert_eq!(last.name, "marketplace.json");
    assert_eq!(last.why, "and 4800 more were not read");
}
