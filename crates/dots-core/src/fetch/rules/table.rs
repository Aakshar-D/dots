//! The file rules of the check: one table of rules, each with the files it applies to and a
//! function that finds hits in their text. Every pattern is a `regex` one (no backtracking).

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::fetch::is_hidden;

pub(super) const PER_RULE_AND_FILE: usize = 20;
const LONG_LINE: usize = 5000;
pub(crate) const SCRIPT_EXTS: [&str; 16] = [
    ".sh", ".bash", ".zsh", ".ps1", ".psm1", ".bat", ".cmd", ".py", ".js", ".mjs", ".cjs", ".ts",
    ".rb", ".pl", ".php", ".lua",
];
pub(super) const CONFIG_EXTS: [&str; 4] = [".json", ".yml", ".yaml", ".toml"];

// ---- the rule table ----

/// What a rule found in one file: the first `cap` hits are kept, every hit is counted.
pub(super) struct Hits {
    pub(super) cap: usize,
    pub(super) keep: Vec<(Option<u32>, String)>,
    pub(super) total: usize,
}

impl Hits {
    pub(super) fn new(cap: usize) -> Hits {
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

pub(super) struct Rule {
    pub(super) group: &'static str,
    pub(super) rule: &'static str,
    /// The rule reads the text of the file (and so skips a binary file).
    pub(super) text: bool,
    pub(super) cap: usize,
    /// Whether the rule looks at the file with this relative path; the flag says the file is
    /// a script (by name, a `#!` line or because a hook or server command names it).
    pub(super) applies: fn(&str, bool) -> bool,
    /// Hits for (path, text).
    pub(super) find: fn(&str, &str, &mut Hits),
}

pub(super) const RULES: [Rule; 11] = [
    Rule {
        group: "install_steps",
        rule: "npm_script",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |p, _| file_name(p) == "package.json",
        find: npm_scripts,
    },
    Rule {
        group: "install_steps",
        rule: "setup_py",
        text: false,
        cap: 1,
        applies: |p, _| file_name(p) == "setup.py",
        find: |_, _, h| h.push(None, ""),
    },
    Rule {
        group: "install_steps",
        rule: "makefile",
        text: false,
        cap: 1,
        applies: |p, _| matches!(file_name(p), "Makefile" | "makefile" | "GNUmakefile"),
        find: |_, _, h| h.push(None, ""),
    },
    Rule {
        group: "hidden_text",
        rule: "long_line",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_, _| true,
        find: long_lines,
    },
    Rule {
        group: "hidden_text",
        rule: "eval_decode",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_, _| true,
        find: eval_decode,
    },
    Rule {
        group: "hidden_text",
        rule: "pipe_to_shell",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_, _| true,
        find: |_, t, h| matching_lines(t, &PIPE_TO_SHELL, h),
    },
    Rule {
        group: "hidden_text",
        rule: "encoded_command",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_, _| true,
        find: |_, t, h| matching_lines(t, &ENCODED_COMMAND, h),
    },
    Rule {
        group: "hidden_text",
        rule: "hidden_unicode",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_, _| true,
        find: hidden_unicode,
    },
    Rule {
        group: "secrets",
        rule: "secret_place",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |_, _| true,
        find: secret_places,
    },
    Rule {
        group: "hosts",
        rule: "host",
        text: true,
        // Every distinct host counts toward the report's list; the report cuts it at 50.
        cap: usize::MAX,
        applies: |p, script| script || ends_with_any(p, &CONFIG_EXTS) || ends_with_any(p, &[".md"]),
        find: hosts,
    },
    Rule {
        group: "rights",
        rule: "frontmatter",
        text: true,
        cap: PER_RULE_AND_FILE,
        applies: |p, _| ends_with_any(p, &[".md"]),
        find: frontmatter,
    },
];

fn rx(pattern: &str) -> Regex {
    // `@b` is an ASCII word boundary.
    Regex::new(&pattern.replace("@b", r"(?-u:\b)")).expect("a fixed pattern")
}

/// What may stand between a pipe and a shell: `sudo -E`, `env A=1`, a path.
const SHELL: &str = r"(?:(?:sudo|env)(?:\s+(?:-\S+|\w+=\S*))*\s+)*(?:\S*/)?(?:sh|bash|zsh|dash|ksh|python3?|node|pwsh|powershell)@b";
const FETCH_PS: &str = r"(?:iwr|irm|invoke-webrequest|invoke-restmethod)";

static PIPE_TO_SHELL: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r"(?i)(?:(?:curl|wget)@b[^\n]*\|\s*{SHELL}|@b(?:{FETCH_PS}|downloadstring)@b[^\n]*\|\s*(?:iex|invoke-expression)@b|(?:sh|bash|zsh|dash|ksh|source|\.)\s+<\(\s*(?:curl|wget)@b|@b(?:iex|invoke-expression)@b[\s(\x22'$]*(?:{FETCH_PS}|new-object\s+(?:system\.)?net\.webclient)@b)"
    ))
});
static ENCODED_COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    // PowerShell takes any prefix of -EncodedCommand (and -EC).
    let word = "encodedcommand";
    let mut flags: Vec<&str> = (1..=word.len()).map(|n| &word[..n]).collect();
    flags.push("ec");
    rx(&format!(
        r"(?i)@b(?:powershell|pwsh)@b.*\s-(?:{})@b",
        flags.join("|")
    ))
});
static EVAL: LazyLock<Regex> = LazyLock::new(|| rx(r#"@b(?:eval(?:\s|["'(])|Function\s*\()"#));
static DECODE: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r#"atob\s*\(|Buffer\.from\s*\(.*['"]base64['"]|base64\s+(?:-d|-D|--decode)@b|FromBase64String|b64decode|[A-Za-z0-9+/]{200,}"#,
    )
});
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r#"(?i)(?:^|[^A-Za-z0-9])\.(?:ssh|aws)@b|id_rsa|id_ed25519|(?:^|\W)\.env(?:\W|$)|@bcredentials@b|\.npmrc|\.netrc|(?-i:Login Data)|logins\.json|key4\.db|["'`/\\](?:user|login) data(?:["'`/\\,;)\]]|$)|@b(?:user|login) data(?:["`/\\]|'(?:[^A-Za-z]|$))|Application Support[/\\]Google[/\\]Chrome|\.mozilla[/\\]firefox|BraveSoftware|Microsoft(?:[/\\]|["']\s*,\s*["'])Edge|Credential Manager|@b(?:CredRead|CredEnumerate|Get-StoredCredential|cmdkey)@b|keychain|secret-tool|security\s+find-(?:generic|internet)-password"#,
    )
});
static COOKIES: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)@bcookies@b"));
static BROWSER: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)@b(?:chrome|edge|firefox)@b"));
static URL: LazyLock<Regex> = LazyLock::new(|| rx(r#"(?i)@bhttps?://([^\s/?#"'<>\\)\]}`,;|]+)"#));
static FRONT_KEY: LazyLock<Regex> =
    LazyLock::new(|| rx(r"^(?:allowed-tools|permissionMode|mcpServers|hooks)\s*:"));

pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub(crate) fn ends_with_any(path: &str, exts: &[&str]) -> bool {
    let name = file_name(path).to_lowercase();
    exts.iter().any(|e| name.ends_with(e))
}

/// `(line number, line)` of a text: lines split on `\n`, a trailing `\r` removed.
pub(super) fn lines(text: &str) -> impl Iterator<Item = (u32, &str)> {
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
        let cookies = COOKIES.is_match(line) && BROWSER.is_match(line);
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
pub(super) fn hosts_in(text: &str, mut each: impl FnMut(String)) {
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
