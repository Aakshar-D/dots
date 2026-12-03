//! Making a kit on an admin's PC (account kit spec §5 and §12): the items the admin picked, by
//! name, become a `Kit`, and everything it would give away is found before it can be signed.
//!
//! Nothing is gathered by itself. A Library item's folder, an app's working folder, a sol's
//! folder and its variables are never read into a kit: a skill gives its files under its
//! Library name, an app its command and `${NAME}` references, a plugin where it comes from.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::kit::{
    Device, Kit, KitApp, KitContext, KitPlugin, KitServer, KitSkill, KitSol, KitVariable, Leak,
    LeakKind, PluginFrom, MAX_KIT_BYTES, MAX_KIT_FILE_BYTES, MAX_SKILL_FILES,
};
use crate::kit::InstalledPlugin;
use crate::library::{LibraryConfig, LibraryItem, LibraryKind, McpServerConfig};
use crate::model::DotSpec;

/// How deep a skill's folder is read.
const MAX_SKILL_DEPTH: usize = 6;
/// Files of a skill's folder that are no part of the skill.
const NOT_A_SKILL_FILE: &[&str] = &[".ds_store", "thumbs.db", "desktop.ini"];

/// A Library item the admin picked, by its Library name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitPick {
    pub name: String,
    #[serde(default)]
    pub required: bool,
}

/// A plugin the admin picked. One installed from a marketplace is named by that marketplace;
/// any other needs the repository and the commit the admin looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitPluginPick {
    pub name: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub repo: Option<KitRepo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitRepo {
    pub source: String,
    pub commit: String,
}

/// What the admin picked for a kit of `org_id`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitPicks {
    pub org_id: String,
    #[serde(default)]
    pub skills: Vec<KitPick>,
    #[serde(default)]
    pub plugins: Vec<KitPluginPick>,
    /// MCP servers of the Library.
    #[serde(default)]
    pub apps: Vec<KitPick>,
    /// Instructions the admin wrote for the kit.
    #[serde(default)]
    pub context: Vec<KitContext>,
    /// Notes on variables. A variable an app needs is listed whether it has a note or not.
    #[serde(default)]
    pub env: Vec<KitVariable>,
    /// Sols, by id.
    #[serde(default)]
    pub sols: Vec<String>,
    /// The names of this PC the admin lets through, each exactly as the draft showed it.
    #[serde(default)]
    pub allowed: Vec<Leak>,
}

/// One thing the draft would give away, and whether the kit may still be saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DraftLeak {
    pub place: String,
    pub kind: LeakKind,
    /// A secret is never shown: only what kind it reads as.
    pub shown: String,
    /// Nothing lets it through: it must be taken out.
    pub blocks: bool,
    /// The admin let it through.
    pub allowed: bool,
}

/// The kit as it would be signed, with all that stands in the way of signing it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KitDraft {
    pub kit: Kit,
    /// The size of the kit's text.
    pub bytes: usize,
    pub leaks: Vec<DraftLeak>,
    /// What was left out on purpose, for the admin to know.
    pub notes: Vec<String>,
    /// Why the kit cannot be made as picked.
    pub problems: Vec<String>,
}

impl KitDraft {
    /// Whether the kit may be signed: no problem, and no leak the admin did not let through.
    pub fn ready(&self) -> bool {
        self.problems.is_empty() && self.leaks.iter().all(|leak| leak.allowed)
    }

    /// Why it may not be signed, in one line that quotes nothing of the kit.
    pub fn refusal(&self) -> Option<String> {
        if let Some(problem) = self.problems.first() {
            return Some(problem.clone());
        }
        let open: Vec<&DraftLeak> = self.leaks.iter().filter(|leak| !leak.allowed).collect();
        let first = open.first()?;
        Some(if first.blocks {
            format!(
                "{} holds {}; take it out before the kit is saved",
                first.place,
                describe(first.kind)
            )
        } else {
            format!(
                "{} holds {}; let it through or take it out",
                first.place,
                describe(first.kind)
            )
        })
    }
}

fn describe(kind: LeakKind) -> &'static str {
    match kind {
        LeakKind::Secret => "what reads as a secret",
        LeakKind::HomeFolder => "a home folder of a PC",
        LeakKind::InstallId => "this PC's install id",
        LeakKind::UserName => "this PC's user name",
        LeakKind::ComputerName => "this PC's name",
        LeakKind::Email => "your email address",
        LeakKind::LocalPath => "a folder of one PC",
        LeakKind::LocalAddress => "a machine of one network",
    }
}

/// A kit that was signed and written to a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KitSaved {
    pub org_id: String,
    pub seq: u64,
    /// The SHA-256 of the kit's text, as a member's Sage shows it.
    pub hash: String,
    /// The fingerprint of the Sage ID that signed: what the admin reads to a member.
    pub signer: String,
}

/// What this PC has that picks are read from.
pub struct KitInputs<'a> {
    pub library: &'a [LibraryItem],
    /// Sols, as id and settings.
    pub sols: &'a [(String, DotSpec)],
    pub installed: &'a [InstalledPlugin],
    pub device: &'a Device,
    pub issued_at: &'a str,
    pub seq: u64,
}

/// The kit `picks` make, with its leaks, notes and problems. Reads the picked skills' folders.
pub fn draft_kit(picks: &KitPicks, inputs: &KitInputs) -> KitDraft {
    let mut kit = Kit::new(&picks.org_id, inputs.issued_at);
    kit.seq = inputs.seq;
    let (mut notes, mut problems) = (Vec::new(), Vec::new());
    let find = |kind: LibraryKind, name: &str| {
        inputs
            .library
            .iter()
            .find(|item| item.kind() == kind && item.name == name)
    };

    for pick in &picks.skills {
        let Some(LibraryConfig::Skill(config)) =
            find(LibraryKind::Skill, &pick.name).map(|item| &item.config)
        else {
            problems.push(format!("the Library has no skill named {}", pick.name));
            continue;
        };
        match read_skill_files(Path::new(&config.path)) {
            Ok(files) => kit.skills.push(KitSkill {
                name: pick.name.clone(),
                required: pick.required,
                files,
            }),
            Err(why) => problems.push(format!("skill {}: {why}", pick.name)),
        }
    }

    for pick in &picks.plugins {
        let Some(LibraryConfig::Plugin(config)) =
            find(LibraryKind::Plugin, &pick.name).map(|item| &item.config)
        else {
            problems.push(format!("the Library has no plugin named {}", pick.name));
            continue;
        };
        let from = match (&pick.repo, &config.installed_id) {
            (Some(repo), _) => PluginFrom::Repo {
                source: repo.source.trim().to_string(),
                commit: repo.commit.trim().to_ascii_lowercase(),
            },
            (None, Some(id)) => match id.rsplit_once('@') {
                Some((plugin, marketplace)) if !marketplace.is_empty() => PluginFrom::Marketplace {
                    plugin: plugin.to_string(),
                    marketplace: marketplace.to_string(),
                    source: None,
                    version: inputs
                        .installed
                        .iter()
                        .find(|plugin| &plugin.id == id)
                        .and_then(|plugin| plugin.version.clone()),
                },
                _ => {
                    problems.push(format!(
                        "plugin {}: it names no marketplace; give its repository and commit",
                        pick.name
                    ));
                    continue;
                }
            },
            (None, None) => {
                problems.push(format!(
                    "plugin {}: it is a folder on this PC, and a kit holds no folder; give the \
                     repository it is kept in and the commit to share",
                    pick.name
                ));
                continue;
            }
        };
        // A plugin that cannot be read is taken to have hooks: the member is asked.
        let hooks = crate::kit::read_plugin(Path::new(&config.path))
            .map(|plugin| plugin.has_hooks)
            .unwrap_or(true);
        kit.plugins.push(KitPlugin {
            name: pick.name.clone(),
            required: pick.required,
            from,
            hooks,
        });
    }

    let mut needed = BTreeSet::new();
    for pick in &picks.apps {
        let Some(item) = find(LibraryKind::McpServer, &pick.name) else {
            problems.push(format!("the Library has no MCP server named {}", pick.name));
            continue;
        };
        let LibraryConfig::McpServer(config) = &item.config else {
            continue;
        };
        if item.owner_id.is_some() {
            problems.push(format!(
                "app {}: it comes with a plugin; share the plugin instead",
                pick.name
            ));
            continue;
        }
        let server = match config {
            McpServerConfig::Stdio {
                command,
                args,
                cwd,
                env,
            } => {
                if cwd.as_deref().is_some_and(|cwd| !cwd.trim().is_empty()) {
                    notes.push(format!(
                        "app {}: its working folder is a folder of this PC and is not shared",
                        pick.name
                    ));
                }
                KitServer::Stdio {
                    command: command.clone(),
                    args: args.clone(),
                    env: env.clone(),
                }
            }
            McpServerConfig::Http { url, headers } => KitServer::Http {
                url: url.clone(),
                headers: headers.clone(),
            },
        };
        // Only what the kit carries: a variable of the working folder is not needed.
        needed.extend(variables_of(&server));
        kit.apps.push(KitApp {
            name: pick.name.clone(),
            required: pick.required,
            server,
        });
    }

    kit.context = picks.context.clone();

    kit.env = picks.env.clone();
    for name in needed {
        if !kit.env.iter().any(|v| v.name.eq_ignore_ascii_case(&name)) {
            kit.env.push(KitVariable {
                name,
                note: String::new(),
            });
        }
    }

    for id in &picks.sols {
        let Some((_, spec)) = inputs.sols.iter().find(|(sol, _)| sol == id) else {
            problems.push("a picked sol is no longer there".to_string());
            continue;
        };
        let mut file = crate::sol_file::to_file(spec);
        let sol = file.get_mut("sol").map(serde_json::Value::take);
        kit.sols.push(KitSol {
            name: spec.name.clone(),
            sol: sol.unwrap_or_default(),
        });
    }

    if let Err(e) = kit.check() {
        problems.push(e.to_string());
    }
    let bytes = kit.to_text().len();
    if bytes > MAX_KIT_BYTES {
        problems.push(format!(
            "the kit is {} KiB; at most {} KiB. Pick fewer or smaller items",
            bytes.div_ceil(1024),
            MAX_KIT_BYTES / 1024
        ));
    }

    let mut leaks: Vec<DraftLeak> = Vec::new();
    for leak in kit.leaks(inputs.device) {
        let blocks = leak.kind.blocks();
        let draft = DraftLeak {
            allowed: !blocks && picks.allowed.contains(&leak),
            place: leak.place,
            kind: leak.kind,
            shown: leak.shown,
            blocks,
        };
        if !leaks.contains(&draft) {
            leaks.push(draft);
        }
    }

    KitDraft {
        kit,
        bytes,
        leaks,
        notes,
        problems,
    }
}

/// The `${NAME}` references of a kit's app.
fn variables_of(server: &KitServer) -> Vec<String> {
    let config = match server {
        KitServer::Stdio { command, args, env } => McpServerConfig::Stdio {
            command: command.clone(),
            args: args.clone(),
            cwd: None,
            env: env.clone(),
        },
        KitServer::Http { url, headers } => McpServerConfig::Http {
            url: url.clone(),
            headers: headers.clone(),
        },
    };
    config.variables()
}

/// The text files of the skill folder `dir`, by their path inside it with `/` between parts.
/// A link is not followed, so nothing outside the folder is read. The error is a reason for
/// the admin and names no folder of this PC.
pub fn read_skill_files(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    if !dir.is_dir() {
        return Err("its folder is no longer there".into());
    }
    let mut files = BTreeMap::new();
    collect(dir, "", 0, &mut files)?;
    if !files.contains_key("SKILL.md") {
        return Err("its folder has no SKILL.md".into());
    }
    Ok(files)
}

fn collect(
    dir: &Path,
    prefix: &str,
    depth: usize,
    files: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    if depth > MAX_SKILL_DEPTH {
        return Err(format!(
            "its folders go deeper than {MAX_SKILL_DEPTH} levels"
        ));
    }
    let unreadable = || "its folder could not be read".to_string();
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|_| unreadable())?
        .collect::<Result<_, _>>()
        .map_err(|_| unreadable())?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            return Err("a file's name is not text".into());
        };
        // `.env`, `.git`, `.claude`: a hidden file or folder holds settings and secrets of this
        // PC, not the skill. None goes into a kit.
        if name.starts_with('.') {
            continue;
        }
        let inside = format!("{prefix}{name}");
        // The entry itself, never what a link points at.
        let kind = entry.file_type().map_err(|_| unreadable())?;
        if kind.is_symlink() {
            return Err(format!(
                "{inside} is a link; a kit holds only files of the skill's own folder"
            ));
        }
        if kind.is_dir() {
            if name != ".git" {
                collect(&entry.path(), &format!("{inside}/"), depth + 1, files)?;
            }
            continue;
        }
        if NOT_A_SKILL_FILE.contains(&name.to_ascii_lowercase().as_str()) {
            continue;
        }
        if files.len() >= MAX_SKILL_FILES {
            return Err(format!("it has more than {MAX_SKILL_FILES} files"));
        }
        let size = entry.metadata().map_err(|_| unreadable())?.len();
        if size > MAX_KIT_FILE_BYTES as u64 {
            return Err(format!(
                "{inside} is larger than {} KiB",
                MAX_KIT_FILE_BYTES / 1024
            ));
        }
        let bytes = std::fs::read(entry.path()).map_err(|_| unreadable())?;
        let text = String::from_utf8(bytes)
            .map_err(|_| format!("{inside} is not text; a kit holds text files only"))?;
        files.insert(inside, text);
    }
    Ok(())
}
