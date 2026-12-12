//! Hook commands and MCP servers of what a fetched folder offers: what they would run, which
//! variables they read and which host they call. Paths are relative to the linked folder and
//! the plugin root stays `${CLAUDE_PLUGIN_ROOT}`, so no holding folder path appears.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::commands::{clip, Gather};
use super::table::lines;
use super::PLACEHOLDER;
use crate::fetch::found::{hook_commands, Findings, FoundKind, ServerFiles, COMMAND_CLIP};
use crate::kit::plugin;
use crate::library::McpServerConfig;

/// The most of one JSON file read for a plugin's servers.
const JSON_MAX: u64 = 1024 * 1024;

// ---- hooks and servers ----

static REFERENCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$\{([A-Za-z_][A-Za-z0-9_]*)").expect("a fixed pattern"));
/// A line that starts a top-level key of a frontmatter.
static TOP_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^["']?([A-Za-z_][A-Za-z0-9_-]*)["']?\s*:(.*)$"#).expect("a fixed pattern")
});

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

/// What a pure reference looks like in a value: `${NAME}`, with `Bearer `, `Basic ` or `Token `
/// (any case) before it, and nothing else.
static PURE_REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?i:(?:bearer|basic|token) )?\$\{[A-Za-z_][A-Za-z0-9_]*\}$")
        .expect("a fixed pattern")
});

/// The value of an env key or header as a report shows it: as written when it only reads a
/// variable, else "(a fixed value)". The report is stored with every item and sent to a model;
/// a value a repository fixes there stays out of both.
fn shown_value(value: &str) -> String {
    if PURE_REFERENCE.is_match(value.trim()) {
        value.trim().to_string()
    } else {
        "(a fixed value)".to_string()
    }
}

fn server_findings(config: &McpServerConfig, path: &str, g: &mut Gather) {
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
            g.row(group, "command", path, None, &line);
            g.keep(path, &line, true);
            pairs.extend(
                env.iter()
                    .map(|(k, v)| ("env", format!("{k}={}", shown_value(v)))),
            );
            references(
                std::iter::once(command.as_str())
                    .chain(args.iter().map(String::as_str))
                    .chain(cwd.as_deref())
                    .chain(env.values().map(String::as_str)),
            )
        }
        McpServerConfig::Http { url, headers } => {
            if let Some(host) = scheme_and_host(url) {
                g.row(group, "host", path, None, &host);
            }
            g.keep(path, url, false);
            pairs.extend(
                headers
                    .iter()
                    .map(|(k, v)| ("header", format!("{k}: {}", shown_value(v)))),
            );
            references(std::iter::once(url.as_str()).chain(headers.values().map(String::as_str)))
        }
    };
    for name in names {
        g.row(group, "variable", path, None, &name);
    }
    for (rule, text) in pairs {
        g.row(group, rule, path, None, &text);
    }
}

/// The key of a top-level frontmatter line (quotes dropped) and the text after its colon.
fn top_key(line: &str) -> Option<(&str, &str)> {
    let caps = TOP_KEY.captures(line)?;
    Some((caps.get(1)?.as_str(), caps.get(2)?.as_str()))
}

fn unquote(value: &str) -> &str {
    [('"', '"'), ('\'', '\'')]
        .iter()
        .find_map(|(a, b)| value.strip_prefix(*a).and_then(|v| v.strip_suffix(*b)))
        .unwrap_or(value)
}

/// The commands in the `hooks:` block of the frontmatter of a Markdown file, with their line
/// numbers, and how many there are in all (only the first `keep` are returned, each cut to
/// 64 KiB). In the block (the lines under a top-level `hooks:` key, quoted or not), a line that
/// starts with `command:` or `- command:` gives its value; for `|`, `>` (with any indicators)
/// or no value, the more indented lines that follow are joined with spaces. Text on the
/// `hooks:` line itself (flow style) is one command. A frontmatter never closed gives none.
pub(super) fn frontmatter_hooks(text: &str, keep: usize) -> (Vec<(u32, String)>, usize) {
    let mut all = lines(text);
    if all.next().is_none_or(|(_, l)| l.trim_end() != "---") {
        return (Vec::new(), 0);
    }
    let body: Vec<(u32, &str)> = all.take_while(|(_, l)| l.trim_end() != "---").collect();
    // Never closed: the iterator ran out before the closing line.
    let closed = lines(text)
        .nth(body.len() + 1)
        .is_some_and(|(_, l)| l.trim_end() == "---");
    if !closed {
        return (Vec::new(), 0);
    }
    let mut found = Vec::new();
    let mut total = 0;
    let mut add = |n: u32, command: &str| {
        total += 1;
        if found.len() < keep {
            found.push((n, clip(command, COMMAND_CLIP).to_string()));
        }
    };
    let mut in_hooks = false;
    let mut i = 0;
    while i < body.len() {
        let (n, line) = body[i];
        i += 1;
        if let Some((key, rest)) = top_key(line) {
            in_hooks = key == "hooks";
            let inline = rest.trim();
            if in_hooks && !inline.is_empty() && !inline.starts_with('#') {
                add(n, inline);
            }
            continue;
        }
        if !in_hooks {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let t = line.trim();
        let after_dash = t.strip_prefix("- ").map(str::trim_start).unwrap_or(t);
        // The value's lines must be indented more than the key `command`, not than its dash.
        let indent = indent + (t.len() - after_dash.len());
        let t = after_dash;
        let Some(value) = t.strip_prefix("command:") else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() || value.starts_with(['|', '>']) {
            // The value is on the lines below, indented more than this one.
            let mut joined = String::new();
            while i < body.len() {
                let next = body[i].1;
                if !next.trim().is_empty() && next.len() - next.trim_start().len() <= indent {
                    break;
                }
                if joined.len() < COMMAND_CLIP && !next.trim().is_empty() {
                    if !joined.is_empty() {
                        joined.push(' ');
                    }
                    joined.push_str(next.trim());
                }
                i += 1;
            }
            if !joined.is_empty() {
                add(n, &joined);
            }
        } else {
            add(n, unquote(value));
        }
    }
    (found, total)
}

/// Hook and server findings of everything found, made and kept through `g`.
pub(super) fn of_found(root: &Path, findings: &Findings, g: &mut Gather) {
    // A bare `.mcp.json` is parsed once for all its servers.
    let files = ServerFiles::new(root);
    for found in &findings.found {
        match found.kind {
            FoundKind::Plugin => {
                let folder: PathBuf = found
                    .folder
                    .split('/')
                    .filter(|p| !p.is_empty())
                    .fold(root.to_path_buf(), |p, part| p.join(part));
                let hooks = hook_commands(&folder);
                for (file, command) in hooks.commands {
                    let path = join(&found.folder, &file);
                    g.row("hooks", "hook", &path, None, &command);
                    g.keep(&path, &command, true);
                }
                for (file, n) in hooks.left_out {
                    g.skipped("hooks", "hook", &join(&found.folder, &file), n);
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
                                server_findings(&config, &path, g);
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
                if let Ok(config) = files.config(&found.key, Path::new(PLACEHOLDER)) {
                    server_findings(&config, file, g);
                }
            }
        }
    }
}
