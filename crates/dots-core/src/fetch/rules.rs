//! The rule check: reads the holding folder of a fetched commit and says what a person should
//! know before letting it in. `blocks` are what cannot be added; `warnings` are what to look
//! at first. The report carries a hash that ties a "yes" to exactly what was shown.
//!
//! Everything here reads someone else's files. Nothing is executed or followed (links are
//! never entered), a file is read only up to 2 MiB, and every pattern is a `regex` one, which
//! has no backtracking. A report holds only paths relative to the linked folder, and text with
//! control and hidden characters shown as escapes.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::fetch::found::{hook_commands, server_config, Findings, FoundKind};
use crate::fetch::unpack::Unpacked;
use crate::fetch::{escape, is_hidden, Finding, Report};
use crate::kit::plugin;
use crate::library::McpServerConfig;

/// The groups of warnings, in the order they are shown.
pub const GROUPS: [&str; 9] = [
    "hooks",
    "server_commands",
    "programs",
    "scripts",
    "install_steps",
    "hidden_text",
    "secrets",
    "hosts",
    "rights",
];

/// The most of one file the text rules read.
const TEXT_MAX: u64 = 2 * 1024 * 1024;
/// The most of one JSON file read for a plugin's servers.
const JSON_MAX: u64 = 1024 * 1024;
const PER_RULE_AND_FILE: usize = 20;
const WARNINGS_MAX: usize = 500;
const HOSTS_MAX: usize = 50;
const LONG_LINE: usize = 5000;
const PLACEHOLDER: &str = "${CLAUDE_PLUGIN_ROOT}";

const NOTHING: &str = "Nothing to add was found in this folder. Sage looks for \
.claude-plugin/plugin.json, .claude-plugin/marketplace.json, .mcp.json and server.json.";

const SCRIPT_EXTS: [&str; 16] = [
    ".sh", ".bash", ".zsh", ".ps1", ".psm1", ".bat", ".cmd", ".py", ".js", ".mjs", ".cjs", ".ts",
    ".rb", ".pl", ".php", ".lua",
];
const PROGRAM_EXTS: [&str; 6] = [".exe", ".dll", ".so", ".dylib", ".node", ".jar"];
const CONFIG_EXTS: [&str; 4] = [".json", ".yml", ".yaml", ".toml"];

// ---- the rule table ----

/// What a rule found in one file: the first `cap` hits are kept, every hit is counted.
struct Hits {
    cap: usize,
    keep: Vec<(Option<u32>, String)>,
    total: usize,
}

impl Hits {
    fn new(cap: usize) -> Hits {
        Hits {
            cap,
            keep: Vec::new(),
            total: 0,
        }
    }

    /// `text` is cut to 200 characters here, so a hit of a huge line stays small.
    fn push(&mut self, line: Option<u32>, text: &str) {
        self.total += 1;
        if self.keep.len() < self.cap {
            self.keep.push((line, text.chars().take(200).collect()));
        }
    }
}

struct Rule {
    group: &'static str,
    rule: &'static str,
    /// The rule reads the text of the file (and so skips a program or a binary file).
    text: bool,
    cap: usize,
    /// Whether the rule looks at the file with this relative path.
    applies: fn(&str) -> bool,
    /// Hits for (path, text).
    find: fn(&str, &str, &mut Hits),
}

const RULES: [Rule; 12] = [
    Rule {
        group: "scripts",
        rule: "script",
        text: false,
        cap: 1,
        applies: |p| ends_with_any(p, &SCRIPT_EXTS),
        find: |_, _, h| h.push(None, ""),
    },
    Rule {
        group: "install_steps",
        rule: "npm_script",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |p| file_name(p) == "package.json",
        find: npm_scripts,
    },
    Rule {
        group: "install_steps",
        rule: "setup_py",
        text: false,
        cap: 1,
        applies: |p| file_name(p) == "setup.py",
        find: |_, _, h| h.push(None, ""),
    },
    Rule {
        group: "install_steps",
        rule: "makefile",
        text: false,
        cap: 1,
        applies: |p| matches!(file_name(p), "Makefile" | "makefile" | "GNUmakefile"),
        find: |_, _, h| h.push(None, ""),
    },
    Rule {
        group: "hidden_text",
        rule: "long_line",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_| true,
        find: long_lines,
    },
    Rule {
        group: "hidden_text",
        rule: "eval_decode",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_| true,
        find: eval_decode,
    },
    Rule {
        group: "hidden_text",
        rule: "pipe_to_shell",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_| true,
        find: |_, t, h| matching_lines(t, &PIPE_TO_SHELL, h),
    },
    Rule {
        group: "hidden_text",
        rule: "encoded_command",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_| true,
        find: |_, t, h| matching_lines(t, &ENCODED_COMMAND, h),
    },
    Rule {
        group: "hidden_text",
        rule: "hidden_unicode",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_| true,
        find: hidden_unicode,
    },
    Rule {
        group: "secrets",
        rule: "secret_place",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_| true,
        find: secret_places,
    },
    Rule {
        group: "hosts",
        rule: "host",
        text: true,
        // Every distinct host counts toward the report's list; the report cuts it at 50.
        cap: usize::MAX,
        applies: |p| {
            ends_with_any(p, &SCRIPT_EXTS)
                || ends_with_any(p, &CONFIG_EXTS)
                || ends_with_any(p, &[".md"])
        },
        find: hosts,
    },
    Rule {
        group: "rights",
        rule: "frontmatter",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |p| ends_with_any(p, &[".md"]),
        find: frontmatter,
    },
];

fn rx(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

static PIPE_TO_SHELL: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r"(?i)\b(?:(?:curl|wget)\b[^|\n]*\|\s*(?:sudo\s+)?(?:sh|bash)\b|(?:iwr|irm|invoke-webrequest|invoke-restmethod)\b[^|\n]*\|\s*(?:iex|invoke-expression)\b)",
    )
});
static ENCODED_COMMAND: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)\b(?:powershell|pwsh)\b.*\s-(?:e|ec|enc|encodedcommand)\b"));
static EVAL: LazyLock<Regex> = LazyLock::new(|| rx(r"\b(?:eval|Function)\("));
static DECODE: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r#"atob\(|Buffer\.from\([^)]*,\s*['"]base64['"]|base64\s+-d|FromBase64String|[A-Za-z0-9+/]{200,}"#,
    )
});
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r"\.ssh/|id_rsa|id_ed25519|\.aws[/\\]credentials|(?:^|\W)\.env(?:\W|$)|credentials\.json|\.npmrc|\.netrc|Login Data|logins\.json|key4\.db|\b(?:CredRead|CredEnumerate|Get-StoredCredential|cmdkey)\b|security\s+find-(?:generic|internet)-password|secret-tool",
    )
});
static URL: LazyLock<Regex> = LazyLock::new(|| rx(r#"(?i)\bhttps?://([^\s/?#"'<>\\)\]}`,;|]+)"#));
static FRONT_KEY: LazyLock<Regex> =
    LazyLock::new(|| rx(r"^(?:allowed-tools|permissionMode|mcpServers|hooks)\s*:"));

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn ends_with_any(path: &str, exts: &[&str]) -> bool {
    let name = file_name(path).to_lowercase();
    exts.iter().any(|e| name.ends_with(e))
}

/// `(line number, line)` of a text: lines split on `\n`, a trailing `\r` removed.
fn lines(text: &str) -> impl Iterator<Item = (u32, &str)> {
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .enumerate()
        .map(|(i, l)| (i as u32 + 1, l))
}

fn matching_lines(text: &str, re: &Regex, hits: &mut Hits) {
    for (n, line) in lines(text) {
        if re.is_match(line) {
            hits.push(Some(n), line);
        }
    }
}

fn long_lines(_: &str, text: &str, hits: &mut Hits) {
    for (n, line) in lines(text) {
        if line.len() > LONG_LINE && line.chars().count() > LONG_LINE {
            hits.push(Some(n), line);
        }
    }
}

fn eval_decode(_: &str, text: &str, hits: &mut Hits) {
    let all: Vec<&str> = lines(text).map(|(_, l)| l).collect();
    let decodes: Vec<bool> = all.iter().map(|l| DECODE.is_match(l)).collect();
    for (i, line) in all.iter().enumerate() {
        if !EVAL.is_match(line) {
            continue;
        }
        let from = i.saturating_sub(3);
        let to = (i + 3).min(all.len() - 1);
        if decodes[from..=to].iter().any(|d| *d) {
            hits.push(Some(i as u32 + 1), line);
        }
    }
}

fn hidden_unicode(_: &str, text: &str, hits: &mut Hits) {
    for (n, line) in lines(text) {
        if let Some((at, _)) = line.char_indices().find(|(_, c)| is_hidden(*c)) {
            // Start a little before the character, so a long line still shows it.
            let start = line[..at]
                .char_indices()
                .rev()
                .nth(59)
                .map(|(i, _)| i)
                .unwrap_or(0);
            hits.push(Some(n), &line[start..]);
        }
    }
}

fn secret_places(_: &str, text: &str, hits: &mut Hits) {
    for (n, line) in lines(text) {
        let cookies = line.contains("Cookies")
            && ["Chrome", "Edge", "Firefox"]
                .iter()
                .any(|b| line.contains(b));
        if cookies || SECRET.is_match(line) {
            hits.push(Some(n), line);
        }
    }
}

fn npm_scripts(_: &str, text: &str, hits: &mut Hits) {
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let Some(Value::Object(scripts)) = root.get("scripts") else {
        return;
    };
    for key in ["preinstall", "install", "postinstall", "prepare"] {
        if let Some(Value::String(command)) = scripts.get(key) {
            hits.push(None, &format!("{key}: {command}"));
        }
    }
}

/// The lower-cased host names of the `http://` and `https://` addresses in `text`.
fn hosts_in(text: &str, mut each: impl FnMut(String)) {
    for caps in URL.captures_iter(text) {
        let authority = &caps[1];
        let authority = authority.rsplit('@').next().unwrap_or(authority);
        let host = authority
            .split(':')
            .next()
            .unwrap_or("")
            .trim_end_matches('.')
            .to_lowercase();
        if !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
        {
            each(host);
        }
    }
}

fn hosts(path: &str, text: &str, hits: &mut Hits) {
    let markdown = ends_with_any(path, &[".md"]);
    let mut fenced = false;
    let mut seen = HashSet::new();
    for (n, line) in lines(text) {
        if markdown {
            let t = line.trim_start();
            if t.starts_with("```") || t.starts_with("~~~") {
                fenced = !fenced;
                continue;
            }
            if !fenced {
                continue;
            }
        }
        hosts_in(line, |h| {
            if seen.insert(h.clone()) {
                hits.push(Some(n), &h);
            }
        });
    }
}

fn frontmatter(_: &str, text: &str, hits: &mut Hits) {
    let mut all = lines(text);
    if all.next().is_none_or(|(_, l)| l.trim_end() != "---") {
        return;
    }
    let mut found = Vec::new();
    for (n, line) in all {
        if line.trim_end() == "---" {
            for (n, line) in found {
                hits.push(Some(n), line);
            }
            return;
        }
        if FRONT_KEY.is_match(line) {
            found.push((n, line));
        }
    }
}

// ---- reading the folder ----

/// Regular files below `root`, as (relative path with `/`, full path), sorted by path. Links
/// are never followed or listed.
fn walk(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new(), 0usize)];
    while let Some((dir, rel, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let here = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if depth < 64 {
                    stack.push((entry.path(), here, depth + 1));
                }
            } else if kind.is_file() {
                out.push((here, entry.path()));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// The first 2 MiB of a file.
fn read_head(path: &Path) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Ok(file) = File::open(path) {
        let _ = file.take(TEXT_MAX).read_to_end(&mut buf);
    }
    buf
}

fn program_magic(bytes: &[u8]) -> Option<&'static str> {
    let starts = |m: &[u8]| bytes.starts_with(m);
    if starts(b"MZ") {
        Some("starts like a Windows program (MZ)")
    } else if starts(b"\x7fELF") {
        Some("starts like a Linux program (ELF)")
    } else if starts(&[0xFE, 0xED, 0xFA, 0xCE])
        || starts(&[0xFE, 0xED, 0xFA, 0xCF])
        || starts(&[0xCE, 0xFA, 0xED, 0xFE])
        || starts(&[0xCF, 0xFA, 0xED, 0xFE])
        || starts(&[0xCA, 0xFE, 0xBA, 0xBE])
    {
        Some("starts like a macOS program (Mach-O)")
    } else if starts(b"\0asm") {
        Some("starts like a WebAssembly module")
    } else {
        None
    }
}

fn finding(group: &str, rule: &str, path: &str, line: Option<u32>, excerpt: &str) -> Finding {
    Finding {
        rule: rule.to_string(),
        group: group.to_string(),
        path: path.to_string(),
        line,
        excerpt: excerpt.to_string(),
    }
}

fn more(group: &str, rule: &str, path: &str, n: usize) -> Finding {
    finding(group, rule, path, None, &format!("and {n} more"))
}

// ---- hooks and servers ----

/// A command a hook or a server would run: where it is written and its text.
type Command = (String, String);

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

// ---- check ----

/// The report for the folder `root`, which holds the files of `commit`.
pub fn check(root: &Path, commit: &str, unpacked: &Unpacked, findings: &Findings) -> Report {
    let mut blocks = unpacked.blocks.clone();
    if findings.found.is_empty() {
        blocks.push(finding("block", "nothing", "", None, NOTHING));
    }

    let mut out: Vec<Finding> = Vec::new();
    let mut commands: Vec<Command> = Vec::new();
    // Text whose addresses count for the host list: (file it is written in, text).
    let mut host_texts: Vec<(String, String)> = Vec::new();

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
                                server_findings(
                                    &config,
                                    &path,
                                    &mut out,
                                    &mut commands,
                                    &mut host_texts,
                                );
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
                    server_findings(&config, file, &mut out, &mut commands, &mut host_texts);
                }
            }
        }
    }

    let mut host_map: BTreeMap<String, (String, Option<u32>)> = BTreeMap::new();
    let mut note_host = |host: String, path: &str, line: Option<u32>| {
        let new = (path.to_string(), line);
        host_map
            .entry(host)
            .and_modify(|old| {
                if new < *old {
                    *old = new.clone();
                }
            })
            .or_insert(new);
    };
    for (path, text) in &host_texts {
        hosts_in(text, |h| note_host(h, path, None));
    }

    for (rel, full) in walk(root) {
        let bytes = read_head(&full);
        let magic = program_magic(&bytes);
        if let Some(label) = magic {
            out.push(finding("programs", "magic", &rel, None, label));
        } else if ends_with_any(&rel, &PROGRAM_EXTS) {
            out.push(finding(
                "programs",
                "extension",
                &rel,
                None,
                "its name is that of a program",
            ));
        }
        let is_text = magic.is_none() && !bytes[..bytes.len().min(8192)].contains(&0);
        let decoded = String::from_utf8_lossy(if is_text { &bytes[..] } else { &[][..] });
        let text = decoded.strip_prefix('\u{feff}').unwrap_or(&decoded);
        for rule in RULES.iter() {
            if (rule.text && !is_text) || !(rule.applies)(&rel) {
                continue;
            }
            let mut hits = Hits::new(rule.cap);
            (rule.find)(&rel, text, &mut hits);
            if rule.group == "hosts" {
                for (line, host) in hits.keep {
                    note_host(host, &rel, line);
                }
                continue;
            }
            for (line, excerpt) in &hits.keep {
                out.push(finding(rule.group, rule.rule, &rel, *line, excerpt));
            }
            if hits.total > hits.keep.len() {
                out.push(more(rule.group, "more", &rel, hits.total - hits.keep.len()));
            }
        }
    }

    // A script a hook or a server command names is shown first.
    for f in out.iter_mut().filter(|f| f.rule == "script") {
        let name = file_name(&f.path).to_string();
        if let Some((_, command)) = commands
            .iter()
            .find(|(_, c)| c.contains(f.path.as_str()) || c.contains(name.as_str()))
        {
            f.rule = "script_run".to_string();
            f.excerpt = command.chars().take(200).collect();
        }
    }

    let total_hosts = host_map.len();
    for (host, (path, line)) in host_map.into_iter().take(HOSTS_MAX) {
        out.push(finding("hosts", "host", &path, line, &host));
    }
    if total_hosts > HOSTS_MAX {
        out.push(more("hosts", "more_hosts", "", total_hosts - HOSTS_MAX));
    }

    let root_text = root.to_string_lossy().into_owned();
    let clean = |text: &str, cap: Option<usize>| {
        let text = if root_text.is_empty() {
            text.to_string()
        } else {
            text.replace(&root_text, PLACEHOLDER)
        };
        escape(&text, cap)
    };
    for f in out.iter_mut().chain(blocks.iter_mut()) {
        f.path = clean(&f.path, None);
        f.excerpt = clean(&f.excerpt, Some(200));
    }
    let warnings = order_and_cap(out);

    let mut report = Report {
        commit: escape(commit, None),
        files: unpacked.files,
        bytes: unpacked.bytes,
        blocks,
        warnings,
        hash: String::new(),
    };
    report.hash = report_hash(&report);
    report
}

/// Sorted by (group, scripts that run first, notes of a cut last, path, line, rule), without
/// repeats, cut to 500. Sorting comes before every cut, so the same folder gives the same list.
fn order_and_cap(mut list: Vec<Finding>) -> Vec<Finding> {
    let key = |f: &Finding| {
        let group = GROUPS
            .iter()
            .position(|g| *g == f.group)
            .unwrap_or(usize::MAX);
        let first = u8::from(!(f.group == "scripts" && f.rule == "script_run"));
        let note = u8::from(f.rule == "more" || f.rule == "more_hosts");
        (group, first, note)
    };
    list.sort_by(|a, b| {
        key(a)
            .cmp(&key(b))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.rule.cmp(&b.rule))
            .then_with(|| a.excerpt.cmp(&b.excerpt))
    });
    list.dedup_by(|b, a| a == b && a.rule != "more");

    let mut kept: Vec<Finding> = Vec::new();
    let mut seen: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    let mut cut: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for f in list {
        // The host list is cut at 50 on its own.
        if f.rule == "more" || f.rule == "more_hosts" || f.group == "hosts" {
            kept.push(f);
            continue;
        }
        let id = (f.group.clone(), f.rule.clone(), f.path.clone());
        let count = seen.entry(id.clone()).or_default();
        *count += 1;
        if *count > PER_RULE_AND_FILE {
            *cut.entry(id).or_default() += 1;
        } else {
            kept.push(f);
        }
    }
    for ((group, _, path), n) in cut {
        kept.push(more(&group, "more", &path, n));
    }
    kept.sort_by(|a, b| {
        key(a)
            .cmp(&key(b))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.rule.cmp(&b.rule))
            .then_with(|| a.excerpt.cmp(&b.excerpt))
    });

    if kept.len() > WARNINGS_MAX {
        let n = kept.len() - (WARNINGS_MAX - 1);
        let group = kept[WARNINGS_MAX - 1].group.clone();
        kept.truncate(WARNINGS_MAX - 1);
        kept.push(more(&group, "more", "", n));
    }
    kept
}

// ---- the hash ----

fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                canonical(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// SHA-256 (lower hex) of the report as JSON with `hash` empty and object keys sorted.
pub fn report_hash(report: &Report) -> String {
    let mut plain = report.clone();
    plain.hash = String::new();
    let value = serde_json::to_value(&plain).expect("a report is JSON");
    let mut text = String::new();
    canonical(&value, &mut text);
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
