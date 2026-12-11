//! Hook commands and MCP servers of what a fetched folder offers: what they would run, which
//! variables they read and which host they call. Paths are relative to the linked folder and
//! the plugin root stays `${CLAUDE_PLUGIN_ROOT}`, so no holding folder path appears.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::table::lines;
use super::{finding, PLACEHOLDER};
use crate::fetch::found::{hook_commands, server_config, Findings, FoundKind};
use crate::fetch::Finding;
use crate::kit::plugin;
use crate::library::McpServerConfig;

/// The most of one JSON file read for a plugin's servers.
const JSON_MAX: u64 = 1024 * 1024;

// ---- hooks and servers ----

static REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)").expect("a fixed pattern"));
/// A line that starts a top-level key of a frontmatter.
static TOP_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_-]*\s*:").expect("a fixed pattern"));

/// A command a hook or a server would run: where it is written and its text.
pub(super) type Command = (String, String);

fn join(folder: &str, rel: &str) -> String {
    if folder.is_empty() {
        rel.to_string()
    } else {
        format!("{folder}/{rel}")
    }
}

fn read_json(path: &Path) -> Option<Value> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > JSON_MAX {
        return None;
    }
    let raw = fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&raw);
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// The address of an http server: its scheme and host (with a port when there is one).
fn scheme_and_host(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if scheme.is_empty() || authority.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{authority}").to_lowercase())
}

/// Names of `${NAME}` references in `texts`, sorted and without repeats; the plugin root is the
/// one every plugin has and is not listed.
fn references<'a>(texts: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for text in texts {
        for caps in REFERENCE.captures_iter(text) {
            if &caps[1] != "CLAUDE_PLUGIN_ROOT" {
                names.insert(caps[1].to_string());
            }
        }
    }
    names
}

fn server_findings(
    config: &McpServerConfig,
    path: &str,
    out: &mut Vec<Finding>,
    commands: &mut Vec<Command>,
    hosts: &mut Vec<(String, String)>,
) {
    let group = "server_commands";
    let mut pairs: Vec<(&str, String)> = Vec::new();
    let names = match config {
        McpServerConfig::Stdio {
            command,
            args,
            cwd,
            env,
        } => {
            let line = std::iter::once(command.as_str())
                .chain(args.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" ");
            out.push(finding(group, "command", path, None, &line));
            commands.push((path.to_string(), line));
            pairs.extend(env.iter().map(|(k, v)| ("env", format!("{k}={v}"))));
            references(
                std::iter::once(command.as_str())
                    .chain(args.iter().map(String::as_str))
                    .chain(cwd.as_deref())
                    .chain(env.values().map(String::as_str)),
            )
        }
        McpServerConfig::Http { url, headers } => {
            if let Some(host) = scheme_and_host(url) {
                out.push(finding(group, "host", path, None, &host));
            }
            hosts.push((path.to_string(), url.clone()));
            pairs.extend(headers.iter().map(|(k, v)| ("header", format!("{k}: {v}"))));
            references(std::iter::once(url.as_str()).chain(headers.values().map(String::as_str)))
        }
    };
    for name in names {
        out.push(finding(group, "variable", path, None, &name));
    }
    for (rule, text) in pairs {
        out.push(finding(group, rule, path, None, &text));
    }
}

/// The commands in the `hooks:` block of the frontmatter of a Markdown file, with their line
/// numbers: inside the block (the lines under a top-level `hooks:` key), any line that starts
/// with `command:` or `- command:`. A frontmatter that is never closed gives none.
pub(super) fn frontmatter_hooks(text: &str) -> Vec<(u32, String)> {
    let mut all = lines(text);
    if all.next().is_none_or(|(_, l)| l.trim_end() != "---") {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut in_hooks = false;
    for (n, line) in all {
        if line.trim_end() == "---" {
            return found;
        }
        if TOP_KEY.is_match(line) {
            in_hooks = line.starts_with("hooks");
            continue;
        }
        if !in_hooks {
            continue;
        }
        let t = line.trim();
        let t = t.strip_prefix("- ").map(str::trim_start).unwrap_or(t);
        if let Some(value) = t.strip_prefix("command:") {
            let value = value.trim();
            let value = [('"', '"'), ('\'', '\'')]
                .iter()
                .find_map(|(a, b)| value.strip_prefix(*a).and_then(|v| v.strip_suffix(*b)))
                .unwrap_or(value);
            if !value.is_empty() && !value.starts_with(['|', '>']) {
                found.push((n, value.to_string()));
            }
        }
    }
    Vec::new()
}

/// Hook and server findings of everything found. Commands (where written, text) and the texts
/// whose addresses count for the host list are collected on the way.
pub(super) fn of_found(
    root: &Path,
    findings: &Findings,
    out: &mut Vec<Finding>,
    commands: &mut Vec<Command>,
    host_texts: &mut Vec<(String, String)>,
) {
    for found in &findings.found {
        match found.kind {
            FoundKind::Plugin => {
                let folder: PathBuf = found
                    .folder
                    .split('/')
                    .filter(|p| !p.is_empty())
                    .fold(root.to_path_buf(), |p, part| p.join(part));
                for (file, command) in hook_commands(&folder) {
                    let path = join(&found.folder, &file);
                    out.push(finding("hooks", "hook", &path, None, &command));
                    host_texts.push((path.clone(), command.clone()));
                    commands.push((path, command));
                }
                // The servers the Library would add: `.mcp.json` first, then the manifest's
                // `mcpServers`; a name already listed is kept, as `read_plugin` does. The
                // placeholder stays as written, so no folder path is shown.
                let mut names: HashSet<String> = HashSet::new();
                let manifest = read_json(&folder.join(".claude-plugin").join("plugin.json"))
                    .and_then(|m| m.get("mcpServers").cloned())
                    .filter(Value::is_object);
                let sources = [
                    (".mcp.json", read_json(&folder.join(".mcp.json"))),
                    (".claude-plugin/plugin.json", manifest),
                ];
                for (file, value) in sources {
                    let path = join(&found.folder, file);
                    let Some(servers) = value.as_ref().and_then(plugin::servers_object) else {
                        continue;
                    };
                    for (name, entry) in servers {
                        if let Ok(config) = plugin::server_config(entry) {
                            if names.insert(name.clone()) {
                                server_findings(&config, &path, out, commands, host_texts);
                            }
                        }
                    }
                }
            }
            FoundKind::Server => {
                let file = found
                    .key
                    .strip_prefix("server:")
                    .and_then(|k| k.split_once('#'))
                    .map(|(f, _)| f)
                    .unwrap_or("");
                // The placeholder stands where the clean copy's folder will be.
                if let Ok(config) = server_config(root, &found.key, Path::new(PLACEHOLDER)) {
                    server_findings(&config, file, out, commands, host_texts);
                }
            }
        }
    }
}
