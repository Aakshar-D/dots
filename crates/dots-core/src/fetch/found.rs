//! What an unpacked folder can add to the Library: plugins (a root plugin or the folders a
//! `marketplace.json` lists) and MCP servers (a bare `.mcp.json`, a registry `server.json`).
//! Everything here is read from someone else's files: each JSON file is capped, wrong types
//! are never a panic, and no path from a file leaves the folder. Nothing in `Findings` holds
//! the folder's own path or name, only names from the repository and paths relative to it.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fetch::unpack::name_problem;
use crate::fetch::{is_hidden, show, NAME_SHOWN, TEXT_SHOWN};
use crate::kit::plugin::{self, with_root};
use crate::library::{check_name, LibraryConfig, LibraryKind, McpServerConfig};
use crate::{Error, Result};

/// A plugin folder over this cannot be added.
pub const PLUGIN_MAX: u64 = 50 * 1024 * 1024;
/// The most of one JSON file this module reads.
const JSON_MAX: u64 = 1024 * 1024;
/// The most servers read from one `.mcp.json` (or a manifest's `mcpServers`), entries read from
/// one `marketplace.json`, and `cannot_add` rows listed. What is past a cap is counted in one
/// last `cannot_add` row.
pub const LIST_MAX: usize = 200;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum FoundKind {
    Plugin,
    Server,
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Found {
    /// `plugin:<folder>` (`plugin:` at the root), `server:.mcp.json#<name>` or
    /// `server:server.json#<name>`.
    pub key: String,
    pub kind: FoundKind,
    /// The proposed Library name; it passes `check_name`.
    pub name: String,
    /// Counts for a plugin, the command line or the url for a server.
    pub summary: String,
    /// A plugin's folder, relative with `/`; empty for a server.
    pub folder: String,
    /// An npx or uvx server: its code is not in the repository.
    pub registry_package: bool,
}

#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
pub struct CannotAdd {
    pub name: String,
    pub why: String,
}

#[derive(Serialize, Clone, PartialEq, Debug, Default)]
pub struct Findings {
    pub found: Vec<Found>,
    pub cannot_add: Vec<CannotAdd>,
}

// ---- reading files ----

/// The JSON file at `path`: `Ok(None)` when there is none (or it is not a regular file), an
/// error text when it is over 1 MiB or does not parse.
fn read_capped(path: &Path) -> std::result::Result<Option<Value>, String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => return Ok(None),
    };
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > JSON_MAX {
        return Err("it is larger than 1 MiB".into());
    }
    let raw = fs::read_to_string(path).map_err(|_| "it cannot be read".to_string())?;
    serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map(Some)
        .map_err(|e| format!("it is not valid JSON ({e})"))
}

/// The parts of a relative path written with `/` or `\`, without empty and `.` parts. An error
/// text when it is absolute, names a drive, or has a `..` part.
fn relative_parts(text: &str) -> std::result::Result<Vec<String>, &'static str> {
    if text.contains(':') {
        return Err("is an address or names a drive");
    }
    if text.starts_with('/') || text.starts_with('\\') {
        return Err("is an absolute path");
    }
    let mut parts = Vec::new();
    for part in text.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return Err("leaves the repository"),
            p => parts.push(p.to_string()),
        }
    }
    Ok(parts)
}

/// Why a path is not taken as a folder of the repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotFolder {
    /// There is no such folder.
    Missing,
    /// A part is not written as the folder above lists it: `plug` or `Plug.` for `Plug` open the
    /// one folder on Windows, and would give it a second key.
    Misspelled,
    /// A part holds a control or hidden character, which would not show where the name is shown.
    Hidden,
}

/// `root` joined with `parts` when every step is a real folder (not a link) inside it, each
/// part written exactly, byte for byte, as the folder above it lists it, and a name Windows
/// reads as written (`unpack::name_problem`).
fn real_folder(root: &Path, parts: &[String]) -> std::result::Result<PathBuf, NotFolder> {
    let mut path = root.to_path_buf();
    for part in parts {
        if part.chars().any(|c| c.is_control() || is_hidden(c)) {
            return Err(NotFolder::Hidden);
        }
        if name_problem(part).is_some() {
            return Err(NotFolder::Misspelled);
        }
        let listed = fs::read_dir(&path)
            .map_err(|_| NotFolder::Missing)?
            .flatten()
            .any(|entry| entry.file_name() == OsStr::new(part));
        if !listed {
            // A name that opens all the same is another spelling of a folder that is there.
            return Err(if fs::symlink_metadata(path.join(part)).is_ok() {
                NotFolder::Misspelled
            } else {
                NotFolder::Missing
            });
        }
        path.push(part);
        let meta = fs::symlink_metadata(&path).map_err(|_| NotFolder::Missing)?;
        if !meta.is_dir() {
            return Err(NotFolder::Missing);
        }
    }
    Ok(path)
}

/// The size of the regular files under `dir`; stops once it is over `PLUGIN_MAX`.
fn folder_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.is_file() {
                total += meta.len();
                if total > PLUGIN_MAX {
                    return total;
                }
            } else if meta.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}

// ---- names ----

/// `name` made valid for `kind`: characters the rule does not allow become `-` (a run by one),
/// the ends are trimmed, it is cut to the rule's length; empty becomes `plugin` or `server`.
fn valid_name(kind: LibraryKind, name: &str) -> String {
    let server = kind == LibraryKind::McpServer;
    let (fallback, max) = if server {
        ("server", crate::library::MAX_SERVER_NAME)
    } else {
        ("plugin", crate::library::MAX_ITEM_NAME)
    };
    let mut out = String::new();
    let mut last_dash = false;
    for c in name.chars() {
        let c = if server { c.to_ascii_lowercase() } else { c };
        let ok = c.is_ascii_alphanumeric() || c == '-' || c == '_' || (!server && c == '.');
        if ok {
            // `__` is not allowed in a server name.
            if server && c == '_' && out.ends_with('_') {
                continue;
            }
            out.push(c);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trim = |s: &str| {
        s.trim_matches(|c| c == '-' || c == '_' || c == '.')
            .to_string()
    };
    let mut out = trim(&out);
    if out.len() > max {
        out.truncate(max);
        out = trim(&out);
    }
    if out.is_empty() {
        out = fallback.into();
    }
    if check_name(kind, &out).is_err() {
        // only the reserved `dots` can still fail
        out = format!("{out}-{fallback}");
    }
    out
}

/// ` (named "x")` when the proposed name differs from the original.
fn named(original: &str, proposed: &str) -> String {
    if original == proposed {
        String::new()
    } else {
        format!(" (named \"{}\")", original.escape_default())
    }
}

fn count(n: usize, one: &str, many: &str) -> Option<String> {
    match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {many}")),
    }
}

// ---- plugins ----

fn manifest_name(dir: &Path) -> Option<String> {
    let v = read_capped(&dir.join(".claude-plugin").join("plugin.json"))
        .ok()
        .flatten()?;
    let name = v.get("name")?.as_str()?.trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// A row of `cannot_add`, shown as a repository's text is: escaped and cut.
fn cannot(name: &str, why: impl Into<String>) -> CannotAdd {
    CannotAdd {
        name: show(name, NAME_SHOWN),
        why: show(&why.into(), TEXT_SHOWN),
    }
}

/// Why a name a repository wrote is not offered: it holds a control or hidden character, or it
/// is longer than the Library's limit `max` (a name is not cut into another one).
fn name_refused(name: &str, max: usize) -> Option<String> {
    if name.chars().any(|c| c.is_control() || is_hidden(c)) {
        return Some("its name holds a control or hidden character".into());
    }
    (name.chars().count() > max).then(|| format!("its name is longer than {max} characters"))
}

/// The plugin in `parts` below `root`. `fallback` is the name when its manifest has none;
/// `fallback_is_repo` says it is the repository's own name, which GitHub keeps plain, and not a
/// name the repository wrote.
fn plugin_found(
    root: &Path,
    parts: &[String],
    fallback: &str,
    fallback_is_repo: bool,
) -> std::result::Result<Found, CannotAdd> {
    let dir = real_folder(root, parts).unwrap_or_else(|_| root.to_path_buf());
    let manifest = manifest_name(&dir);
    let written = manifest.is_some() || !fallback_is_repo;
    let original = manifest.unwrap_or_else(|| fallback.to_string());
    if written {
        if let Some(why) = name_refused(&original, crate::library::MAX_ITEM_NAME) {
            return Err(cannot(&original, why));
        }
    }
    let name = valid_name(LibraryKind::Plugin, &original);
    if folder_size(&dir) > PLUGIN_MAX {
        return Err(cannot(&name, "it is larger than 50 MB"));
    }
    // `read_plugin` reads these two without a cap and follows links: check them first.
    for (label, file) in [
        (
            "plugin.json",
            dir.join(".claude-plugin").join("plugin.json"),
        ),
        (".mcp.json", dir.join(".mcp.json")),
    ] {
        let Ok(meta) = fs::symlink_metadata(&file) else {
            continue;
        };
        if !meta.is_file() {
            return Err(cannot(&name, format!("its {label} is not a plain file")));
        }
        if meta.len() > JSON_MAX {
            return Err(cannot(&name, format!("its {label} is larger than 1 MB")));
        }
    }
    // Every server of the plugin becomes a Library item of its own when it is added, so a
    // plugin that lists more than the cap is not offered at all.
    let manifest = read_capped(&dir.join(".claude-plugin").join("plugin.json"))
        .ok()
        .flatten();
    let listed = [
        (
            ".mcp.json",
            read_capped(&dir.join(".mcp.json")).ok().flatten(),
        ),
        (
            "plugin.json",
            manifest.and_then(|m| m.get("mcpServers").cloned()),
        ),
    ];
    for (label, value) in listed {
        let count = value
            .as_ref()
            .filter(|v| v.is_object())
            .and_then(plugin::servers_object)
            .map_or(0, |servers| servers.len());
        if count > LIST_MAX {
            return Err(cannot(
                &name,
                format!("its {label} lists more than {LIST_MAX} MCP servers"),
            ));
        }
    }
    let info = plugin::read_plugin(&dir).map_err(|_| cannot(&name, "its folder cannot be read"))?;
    let counts: Vec<String> = [
        count(info.skills.len(), "skill", "skills"),
        count(info.commands.len(), "command", "commands"),
        count(info.agents.len(), "agent", "agents"),
        count(info.servers.len(), "MCP server", "MCP servers"),
        info.has_hooks.then(|| "hooks".to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();
    let summary = if counts.is_empty() {
        "nothing listed".to_string()
    } else {
        counts.join(", ")
    };
    Ok(Found {
        key: format!("plugin:{}", parts.join("/")),
        kind: FoundKind::Plugin,
        name: name.clone(),
        summary: show(&format!("{summary}{}", named(&original, &name)), TEXT_SHOWN),
        folder: parts.join("/"),
        registry_package: false,
    })
}

fn is_plugin_folder(dir: &Path) -> bool {
    dir.join(".claude-plugin").join("plugin.json").is_file()
        || ["skills", "commands", "agents", "hooks"]
            .iter()
            .any(|d| dir.join(d).is_dir())
}

/// Reads the first `LIST_MAX` entries of `list`; returns how many were not read.
fn marketplace(root: &Path, repo: &str, list: &[Value], out: &mut Findings) -> usize {
    for entry in list.iter().take(LIST_MAX) {
        let entry_name = entry
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty());
        let label = entry_name.unwrap_or("(unnamed plugin)");
        let source = entry.get("source");
        let text = match source {
            Some(Value::String(s)) => s.as_str(),
            Some(Value::Object(o)) => {
                let address = ["repo", "url", "path"]
                    .iter()
                    .find_map(|k| o.get(*k).and_then(Value::as_str))
                    .map(String::from)
                    .unwrap_or_else(|| Value::Object(o.clone()).to_string());
                out.cannot_add.push(cannot(
                    label,
                    format!(
                        "its source is in another place ({address}), which Sage does not follow"
                    ),
                ));
                continue;
            }
            _ => {
                out.cannot_add.push(cannot(label, "it names no source"));
                continue;
            }
        };
        let parts = match relative_parts(text) {
            Ok(p) => p,
            Err(reason) => {
                out.cannot_add.push(cannot(
                    label,
                    format!(
                        "its source \"{text}\" {reason} and is not a folder of this repository"
                    ),
                ));
                continue;
            }
        };
        match real_folder(root, &parts) {
            Ok(_) => {}
            Err(NotFolder::Missing) => {
                out.cannot_add.push(cannot(
                    label,
                    format!("its source \"{text}\" is not a folder of this repository"),
                ));
                continue;
            }
            Err(NotFolder::Misspelled) => {
                out.cannot_add.push(cannot(
                    label,
                    format!(
                        "its source \"{text}\": its folder name is not spelled as in the \
                         repository"
                    ),
                ));
                continue;
            }
            Err(NotFolder::Hidden) => {
                out.cannot_add.push(cannot(
                    label,
                    format!(
                        "its source \"{text}\": its folder name holds a control or hidden \
                         character"
                    ),
                ));
                continue;
            }
        }
        let fallback = entry_name
            .map(String::from)
            .or_else(|| parts.last().cloned())
            .unwrap_or_else(|| repo.to_string());
        let key = format!("plugin:{}", parts.join("/"));
        if out.found.iter().any(|f| f.key == key) {
            continue;
        }
        match plugin_found(
            root,
            &parts,
            &fallback,
            entry_name.is_none() && parts.is_empty(),
        ) {
            Ok(f) => out.found.push(f),
            Err(c) => out.cannot_add.push(c),
        }
    }
    list.len().saturating_sub(LIST_MAX)
}

// ---- servers ----

fn command_line(config: &McpServerConfig) -> String {
    match config {
        McpServerConfig::Stdio { command, args, .. } => std::iter::once(command.as_str())
            .chain(args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" "),
        McpServerConfig::Http { url, .. } => url.clone(),
    }
}

fn runs_from_registry(config: &McpServerConfig) -> bool {
    match config {
        McpServerConfig::Stdio { command, .. } => {
            let file = command.rsplit(['/', '\\']).next().unwrap_or(command);
            let stem = file.split('.').next().unwrap_or(file).to_ascii_lowercase();
            stem == "npx" || stem == "uvx"
        }
        McpServerConfig::Http { .. } => false,
    }
}

/// Reads the first `LIST_MAX` servers of a bare `.mcp.json`; returns how many were not read.
fn mcp_json_servers(root: &Path, out: &mut Findings) -> usize {
    let value = match read_capped(&root.join(".mcp.json")) {
        Ok(Some(v)) => v,
        Ok(None) => return 0,
        Err(e) => {
            out.cannot_add.push(cannot(".mcp.json", e));
            return 0;
        }
    };
    let Some(map) = plugin::servers_object(&value) else {
        out.cannot_add
            .push(cannot(".mcp.json", "it is not an object"));
        return 0;
    };
    for (server, entry) in map.iter().take(LIST_MAX) {
        if let Some(why) = name_refused(server, crate::library::MAX_SERVER_NAME) {
            out.cannot_add.push(cannot(server, why));
            continue;
        }
        match plugin::server_config(entry) {
            Ok(config) => out.found.push(Found {
                key: format!("server:.mcp.json#{server}"),
                kind: FoundKind::Server,
                name: valid_name(LibraryKind::McpServer, server),
                summary: show(
                    &format!(
                        "{}{}",
                        command_line(&config),
                        named(server, &valid_name(LibraryKind::McpServer, server))
                    ),
                    TEXT_SHOWN,
                ),
                folder: String::new(),
                registry_package: runs_from_registry(&config),
            }),
            Err(e) => out.cannot_add.push(cannot(server, e)),
        }
    }
    map.len().saturating_sub(LIST_MAX)
}

/// Whether `id` is a name the package registry itself gives, so that `npx` or `uvx` reads it as
/// a registry package and not as a path or a GitHub repository (`./x`, `/x`, `user/repo`).
/// npm: lower case, an optional `@scope/`, at most 214 characters, no part starting with `.`,
/// `_` or `-`. PyPI: letters, digits, `.`, `_` and `-`, starting and ending with a letter or
/// digit.
fn registry_name(npm: bool, id: &str) -> bool {
    if npm {
        let part = |p: &str| {
            p.chars()
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '~')
                && p.chars().all(|c| {
                    c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '~' | '-')
                })
        };
        let ok = match id.strip_prefix('@') {
            Some(scoped) => scoped
                .split_once('/')
                .is_some_and(|(scope, name)| part(scope) && part(name)),
            None => part(id),
        };
        ok && id.len() <= 214
    } else {
        let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
        edge(id.chars().next())
            && edge(id.chars().last())
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    }
}

fn safe_token(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@/._+-".contains(c))
}

/// An environment-variable style name: upper case, `-` as `_`.
fn upper(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c == '-' {
                '_'
            } else {
                c.to_ascii_uppercase()
            }
        })
        .collect()
}

fn str_field<'a>(obj: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| obj.get(*k).and_then(Value::as_str))
}

/// The server a registry `server.json` describes: its proposed name, its config and whether it
/// comes from a package registry. An error text says why it cannot be added.
fn registry_server(value: &Value) -> std::result::Result<(String, McpServerConfig, bool), String> {
    let full = value.get("name").and_then(Value::as_str).unwrap_or("");
    let original = full.rsplit('/').next().unwrap_or("");
    if let Some(why) = name_refused(original, crate::library::MAX_SERVER_NAME) {
        return Err(why);
    }
    let name = valid_name(LibraryKind::McpServer, original);
    let slot = upper(&name);

    let (config, registry) = if let Some(remote) = value
        .get("remotes")
        .and_then(Value::as_array)
        .and_then(|r| r.first())
    {
        let kind = str_field(remote, &["type"]).unwrap_or("");
        if kind != "streamable-http" && kind != "sse" {
            return Err(format!(
                "its remote uses {kind:?}, which Sage does not support"
            ));
        }
        let url = str_field(remote, &["url"]).ok_or("its remote has no url")?;
        let mut headers = BTreeMap::new();
        for h in remote
            .get("headers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(hname) = str_field(h, &["name"]) else {
                continue;
            };
            let value = match str_field(h, &["value"]) {
                Some(v) => v.to_string(),
                None => format!("${{{slot}_{}}}", upper(hname)),
            };
            headers.insert(hname.to_string(), value);
        }
        (
            McpServerConfig::Http {
                url: url.to_string(),
                headers,
            },
            false,
        )
    } else {
        let mut reason = String::from("it has no remote and no npm or pypi package");
        let mut chosen = None;
        for (i, pkg) in value
            .get("packages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let kind = str_field(pkg, &["registryType", "registry_type"]).unwrap_or("");
            let id = str_field(pkg, &["identifier", "name"]).unwrap_or("");
            let version = str_field(pkg, &["version"]).unwrap_or("");
            let problem = if kind != "npm" && kind != "pypi" {
                Some(format!("package {kind:?} is not an npm or pypi package"))
            } else if let Some(t) = pkg
                .get("transport")
                .and_then(|t| t.get("type"))
                .and_then(Value::as_str)
                .filter(|t| *t != "stdio")
            {
                Some(format!("package {id:?} uses the transport {t:?}"))
            } else if !safe_token(id) || !registry_name(kind == "npm", id) {
                Some(format!("package name {id:?} is not a plain package name"))
            } else if version.is_empty() {
                Some(format!("package {id:?} has no version"))
            } else if !safe_token(version) {
                Some(format!(
                    "package {id:?} has a version {version:?} that is not plain"
                ))
            } else {
                None
            };
            match problem {
                None => {
                    chosen = Some((kind == "npm", id, version, pkg));
                    break;
                }
                Some(p) if i == 0 => reason = p,
                Some(_) => {}
            }
        }
        let (npm, id, version, pkg) = chosen.ok_or(reason)?;
        let mut env = BTreeMap::new();
        for v in pkg
            .get("environmentVariables")
            .or_else(|| pkg.get("environment_variables"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(vname) = str_field(v, &["name"]) else {
                continue;
            };
            let value = str_field(v, &["value"])
                .map(String::from)
                .unwrap_or_else(|| format!("${{{vname}}}"));
            env.insert(vname.to_string(), value);
        }
        let (command, args) = if npm {
            ("npx", vec!["-y".to_string(), format!("{id}@{version}")])
        } else {
            ("uvx", vec![format!("{id}=={version}")])
        };
        (
            McpServerConfig::Stdio {
                command: command.into(),
                args,
                cwd: None,
                env,
            },
            true,
        )
    };
    LibraryConfig::McpServer(config.clone())
        .validate()
        .map_err(|e| e.to_string())?;
    Ok((name, config, registry))
}

fn server_json(root: &Path, out: &mut Findings) {
    let value = match read_capped(&root.join("server.json")) {
        Ok(Some(v)) => v,
        Ok(None) => return,
        Err(e) => {
            out.cannot_add.push(cannot("server.json", e));
            return;
        }
    };
    match registry_server(&value) {
        Ok((name, config, registry_package)) => out.found.push(Found {
            key: format!("server:server.json#{name}"),
            kind: FoundKind::Server,
            summary: show(&command_line(&config), TEXT_SHOWN),
            name,
            folder: String::new(),
            registry_package,
        }),
        Err(why) => {
            let original = value
                .get("name")
                .and_then(Value::as_str)
                .and_then(|n| n.rsplit('/').next())
                .unwrap_or("server.json");
            out.cannot_add.push(cannot(original, why));
        }
    }
}

// ---- find ----

/// What the unpacked folder `root` can add. `repo` is the repository's name, the proposed name
/// of a plugin at the root that has no manifest name. Order: `marketplace.json`'s entries, else
/// a plugin at the root, else a bare `.mcp.json`; a registry `server.json` besides any of them.
/// At most `LIST_MAX` marketplace entries or servers are read and `LIST_MAX` rows of
/// `cannot_add` listed; one last row counts the rest ("and N more were not read").
pub fn find(root: &Path, repo: &str) -> Findings {
    let mut out = Findings::default();
    let mut listed = false;
    let mut not_read = 0;
    let mut list_name = ".mcp.json";
    match read_capped(&root.join(".claude-plugin").join("marketplace.json")) {
        Ok(Some(v)) => match v.get("plugins").and_then(Value::as_array) {
            Some(list) => {
                not_read += marketplace(root, repo, list, &mut out);
                listed = true;
                list_name = "marketplace.json";
            }
            None => out
                .cannot_add
                .push(cannot("marketplace.json", "it lists no plugins")),
        },
        Ok(None) => {}
        Err(e) => out.cannot_add.push(cannot("marketplace.json", e)),
    }
    if !listed {
        if is_plugin_folder(root) {
            match plugin_found(root, &[], repo, true) {
                Ok(f) => out.found.push(f),
                Err(c) => out.cannot_add.push(c),
            }
        } else {
            not_read += mcp_json_servers(root, &mut out);
        }
    }
    server_json(root, &mut out);
    if out.cannot_add.len() > LIST_MAX {
        not_read += out.cannot_add.len() - LIST_MAX;
        out.cannot_add.truncate(LIST_MAX);
    }
    if not_read > 0 {
        out.cannot_add.push(cannot(
            list_name,
            format!("and {not_read} more were not read"),
        ));
    }
    out
}

// ---- hooks ----

/// The most hook files of one plugin that are read.
const HOOK_FILES_MAX: usize = 16;
/// The most commands `hook_commands` returns for one plugin.
const HOOK_COMMANDS_MAX: usize = 200;
/// A returned command is cut to this many bytes.
pub const COMMAND_CLIP: usize = 64 * 1024;

/// What `hook_commands` found: the commands (each with the file that holds it) and, per file, how
/// many more there were than it returned.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HookCommands {
    pub commands: Vec<(String, String)>,
    pub left_out: Vec<(String, usize)>,
}

/// `command` cut to `COMMAND_CLIP` bytes at a character boundary.
fn clip(command: &str) -> &str {
    let mut end = command.len().min(COMMAND_CLIP);
    while !command.is_char_boundary(end) {
        end -= 1;
    }
    &command[..end]
}

impl HookCommands {
    fn add(&mut self, file: &str, command: &str) {
        if self.commands.len() < HOOK_COMMANDS_MAX {
            self.commands
                .push((file.to_string(), clip(command).to_string()));
        } else if let Some(entry) = self.left_out.iter_mut().find(|(f, _)| f == file) {
            entry.1 += 1;
        } else {
            self.left_out.push((file.to_string(), 1));
        }
    }

    /// A note counts as one of the 200 commands and is cut like one; the same note for the
    /// same file is added once.
    fn note(&mut self, file: &str, text: String) {
        let text = clip(&text);
        if self.commands.len() < HOOK_COMMANDS_MAX
            && self.commands.iter().any(|(f, c)| f == file && c == text)
        {
            return;
        }
        self.add(file, text);
    }
}

fn collect_commands(value: &Value, file: &str, out: &mut HookCommands) {
    match value {
        Value::Object(o) => {
            if let Some(Value::String(c)) = o.get("command") {
                out.add(file, c);
            }
            for (k, v) in o {
                if k != "command" {
                    collect_commands(v, file, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|v| collect_commands(v, file, out)),
        _ => {}
    }
}

/// The commands a plugin's hooks would run, each with the file (relative, with `/`) that holds
/// it: `hooks/hooks.json` and the manifest's `hooks`, which is an object or the path (or paths)
/// of files inside the plugin. A file that cannot be read is listed with a note in place of a
/// command. Each file is read once (a path repeated, in any case, is not read again), at most
/// 16 files, one at a time; a path that is not there counts as one of the 16, and the entries
/// after the 16th are only counted, in a note. At most 200 commands and notes are returned, each
/// cut to 64 KiB, and the rest are counted in `left_out`.
pub fn hook_commands(plugin: &Path) -> HookCommands {
    let mut out = HookCommands::default();
    let mut seen: HashSet<String> = HashSet::new();
    let mut read = 0usize;
    let manifest_rel = ".claude-plugin/plugin.json";

    hook_file(
        plugin,
        "hooks/hooks.json",
        manifest_rel,
        &mut seen,
        &mut read,
        &mut out,
    );

    match read_capped(&plugin.join(manifest_rel)) {
        Ok(Some(m)) => match m.get("hooks") {
            Some(Value::String(p)) => {
                hook_file(plugin, p, manifest_rel, &mut seen, &mut read, &mut out)
            }
            Some(Value::Array(a)) => {
                let mut not_looked_at = 0usize;
                for p in a.iter().filter_map(Value::as_str) {
                    if read >= HOOK_FILES_MAX {
                        not_looked_at += 1;
                        continue;
                    }
                    hook_file(plugin, p, manifest_rel, &mut seen, &mut read, &mut out);
                }
                if not_looked_at > 0 {
                    out.note(
                        manifest_rel,
                        format!(
                            "(only the first {HOOK_FILES_MAX} hook files are read; \
                             {not_looked_at} more entries were not looked at)"
                        ),
                    );
                }
                for inline in a.iter().filter(|v| v.is_object()) {
                    collect_commands(inline, manifest_rel, &mut out);
                }
            }
            Some(obj @ Value::Object(_)) => collect_commands(obj, manifest_rel, &mut out),
            _ => {}
        },
        Ok(None) => {}
        Err(e) => out.note(manifest_rel, format!("(file not read: {e})")),
    }
    out
}

/// Reads the hook file `path` (when it stays inside the plugin and was not tried before) and
/// adds its commands; its parsed value is dropped on return. Every path tried counts in `read`,
/// whether or not it is there, except the default `hooks/hooks.json` when it is missing; the
/// caller stops at `HOOK_FILES_MAX`.
fn hook_file(
    plugin: &Path,
    path: &str,
    manifest: &str,
    seen: &mut HashSet<String>,
    read: &mut usize,
    out: &mut HookCommands,
) {
    let parts = match relative_parts(path) {
        Ok(parts) if !parts.is_empty() => parts,
        _ => {
            if path != "hooks/hooks.json" {
                out.note(
                    manifest,
                    format!("(hooks file {path:?} is outside the plugin and not read)"),
                );
            }
            return;
        }
    };
    let rel = parts.join("/");
    if !seen.insert(rel.to_lowercase()) {
        return;
    }
    match read_capped(&plugin.join(&rel)) {
        Ok(Some(v)) => {
            *read += 1;
            collect_commands(&v, &rel, out);
        }
        Ok(None) => {
            if path != "hooks/hooks.json" {
                *read += 1;
            }
        }
        Err(e) => {
            *read += 1;
            out.note(&rel, format!("(file not read: {e})"));
        }
    }
}

// ---- server_config ----

fn leaves(path: &str) -> bool {
    relative_parts(path).is_err()
}

fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

/// The server files at the root of a folder, each read and parsed at most once, when a server
/// of it is first asked for: a caller that looks at many servers reads a 1 MiB `.mcp.json` once,
/// not once a server.
pub struct ServerFiles {
    root: PathBuf,
    mcp: OnceLock<Option<Value>>,
    registry: OnceLock<Option<Value>>,
}

impl ServerFiles {
    /// Nothing is read yet.
    pub fn new(root: &Path) -> ServerFiles {
        ServerFiles {
            root: root.to_path_buf(),
            mcp: OnceLock::new(),
            registry: OnceLock::new(),
        }
    }

    fn file<'a>(&'a self, cell: &'a OnceLock<Option<Value>>, name: &str) -> Option<&'a Value> {
        cell.get_or_init(|| read_capped(&self.root.join(name)).ok().flatten())
            .as_ref()
    }

    /// As `server_config`, from the files of this folder.
    pub fn config(&self, key: &str, copy: &Path) -> Result<McpServerConfig> {
        let root = self.root.as_path();
        let not_found = || {
            Error::NotFound(format!(
                "{} is not in this repository",
                show(key, NAME_SHOWN)
            ))
        };
        let (file, name) = key
            .strip_prefix("server:")
            .and_then(|k| k.split_once('#'))
            .ok_or_else(|| Error::Invalid(format!("{} is not a server", show(key, NAME_SHOWN))))?;
        match file {
            "server.json" => {
                let value = self
                    .file(&self.registry, "server.json")
                    .ok_or_else(not_found)?;
                match registry_server(value) {
                    Ok((n, config, _)) if n == name => Ok(config),
                    _ => Err(not_found()),
                }
            }
            ".mcp.json" => {
                let value = self.file(&self.mcp, ".mcp.json").ok_or_else(not_found)?;
                let entry = plugin::servers_object(value)
                    .and_then(|m| m.get(name))
                    .ok_or_else(not_found)?;
                let copy_text = copy.to_string_lossy();
                let config = plugin::server_config(&with_root(entry, &copy_text)).map_err(|e| {
                    Error::Invalid(format!(
                        "server {}: {}",
                        show(name, NAME_SHOWN),
                        show(&e, TEXT_SHOWN)
                    ))
                })?;
                place(root, copy, config)
            }
            _ => Err(not_found()),
        }
    }
}

/// The config of the server `key` names, read again from `root`, for the folder `copy` it will
/// run from: `${CLAUDE_PLUGIN_ROOT}` is `copy`; a relative file the server starts from `root`
/// makes `copy` its folder. `NotFound` when the key or the server is not there, `Invalid` for
/// a folder of its own that is absolute or leaves `copy`. It reads the server's file each time;
/// a caller that asks for many servers keeps one `ServerFiles`.
pub fn server_config(root: &Path, key: &str, copy: &Path) -> Result<McpServerConfig> {
    ServerFiles::new(root).config(key, copy)
}

fn place(root: &Path, copy: &Path, config: McpServerConfig) -> Result<McpServerConfig> {
    let McpServerConfig::Stdio {
        command,
        args,
        cwd,
        env,
    } = config
    else {
        return Ok(config);
    };
    let cwd = match cwd {
        Some(own) => {
            let path = Path::new(&own);
            let inside = if path.is_absolute() {
                path.starts_with(copy)
                    && !path
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
            } else {
                !leaves(&own)
            };
            if !inside {
                return Err(Error::Invalid(format!(
                    "the server's folder {own:?} is not inside its plugin folder"
                )));
            }
            Some(if path.is_absolute() {
                own
            } else {
                let parts = relative_parts(&own).unwrap_or_default();
                parts
                    .iter()
                    .fold(copy.to_path_buf(), |p, part| p.join(part))
                    .to_string_lossy()
                    .into_owned()
            })
        }
        None => {
            let starts_here = std::iter::once(&command).chain(args.iter()).any(|part| {
                if part.starts_with('-') {
                    return false;
                }
                let as_path = Path::new(part);
                // `${CLAUDE_PLUGIN_ROOT}/s.js` is already under `copy`: look for `s.js` in `root`.
                let relative = if as_path.is_absolute() {
                    match as_path.strip_prefix(copy) {
                        Ok(rest) => rest.to_string_lossy().into_owned(),
                        Err(_) => return false,
                    }
                } else {
                    part.clone()
                };
                match relative_parts(&relative) {
                    Ok(parts) if !parts.is_empty() => {
                        is_file(&parts.iter().fold(root.to_path_buf(), |p, x| p.join(x)))
                    }
                    _ => false,
                }
            });
            starts_here.then(|| copy.to_string_lossy().into_owned())
        }
    };
    Ok(McpServerConfig::Stdio {
        command,
        args,
        cwd,
        env,
    })
}
