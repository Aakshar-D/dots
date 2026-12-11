//! Hook commands and MCP servers of what a fetched folder offers: what they would run, which
//! variables they read and which host they call. Paths are relative to the linked folder and
//! the plugin root stays `${CLAUDE_PLUGIN_ROOT}`, so no holding folder path appears.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{finding, PLACEHOLDER};
use crate::fetch::found::{hook_commands, server_config, Findings, FoundKind};
use crate::fetch::Finding;
use crate::kit::plugin;
use crate::library::McpServerConfig;

/// The most of one JSON file read for a plugin's servers.
const JSON_MAX: u64 = 1024 * 1024;

// ---- hooks and servers ----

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

fn server_findings(
    config: &McpServerConfig,
    path: &str,
    out: &mut Vec<Finding>,
    commands: &mut Vec<Command>,
    hosts: &mut Vec<(String, String)>,
) {
    let group = "server_commands";
    match config {
        McpServerConfig::Stdio {
            command, args, env, ..
        } => {
            let line = std::iter::once(command.as_str())
                .chain(args.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" ");
            out.push(finding(group, "command", path, None, &line));
            commands.push((path.to_string(), line));
            for key in env.keys() {
                out.push(finding(group, "variable", path, None, key));
            }
        }
        McpServerConfig::Http { url, headers } => {
            if let Some(host) = scheme_and_host(url) {
                out.push(finding(group, "host", path, None, &host));
            }
            hosts.push((path.to_string(), url.clone()));
            for name in headers.keys() {
                out.push(finding(group, "variable", path, None, name));
            }
        }
    }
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
