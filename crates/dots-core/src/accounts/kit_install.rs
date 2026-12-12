//! Opening a kit file on a member's PC (account kit spec §7 and §12): what the person is
//! shown before they say yes, what they answer, and what was done.
//!
//! A kit is installed only when the person said its signer is their admin, it is not older
//! than the last one, and it is the same file they looked at. Code that would run on this PC
//! (a stdio app's command, a plugin's hooks) waits for a yes by name. Nothing the person
//! already has is overwritten.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::kit::{device_part, Kit, KitServer, PluginFrom};
use crate::model::{DotSpec, EngineKind};
use crate::policy::Preset;
use crate::{Error, Result};

/// A Sage ID the person said is their admin's, for one org id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedSigner {
    pub key: String,
    /// What the signer called themselves when the person said yes.
    pub name: String,
    pub at: String,
}

/// The last kit installed for an org id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptedMark {
    pub seq: u64,
    pub hash: String,
    pub signer: String,
}

/// Something a kit put on this PC: a Library item or a sol, by its id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KitItem {
    pub kind: String,
    pub name: String,
    pub id: String,
}

/// How a kit file stands to the last kit installed for its org id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferState {
    /// No kit of this org id was installed yet.
    New,
    /// The kit that is installed.
    Same,
    Newer,
    /// Older than the installed one, or another kit of its number: it is refused.
    Older,
}

/// Code of a kit that would run on this PC, which the person allows by `key`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CodeItem {
    /// `app:<name>`, `plugin:<name>`, `fetch:<name>` or `sol:<name>`.
    pub key: String,
    pub kind: String,
    pub name: String,
    /// What would run, in words.
    pub what: String,
}

/// Another signer the person trusts for the org id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KnownSigner {
    pub fingerprint: String,
    pub name: String,
}

/// A kit file as the person is shown it. Nothing was installed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KitOffer {
    pub kit: Kit,
    /// The SHA-256 of the kit's text: an install names it, so what is installed is what was
    /// looked at.
    pub hash: String,
    pub signer_key: String,
    /// What the person compares with what their admin reads to them.
    pub signer_fingerprint: String,
    /// What the signer calls themselves. It proves nothing.
    pub signer_name: String,
    /// The person said before that this signer is their admin for this org id.
    pub trusted: bool,
    /// The signers already trusted for this org id. Not empty while `trusted` is false: the
    /// kit is from someone new, a second admin or someone who is none.
    pub other_signers: Vec<KnownSigner>,
    pub last_seq: Option<u64>,
    pub state: OfferState,
    pub code: Vec<CodeItem>,
}

/// The person's yes to a kit they were shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitAnswer {
    /// `KitOffer::hash` of what they looked at.
    pub hash: String,
    /// `KitOffer::signer_key` of what they looked at.
    pub signer_key: String,
    /// "This signer is my admin", for a signer not trusted yet.
    #[serde(default)]
    pub trust_signer: bool,
    /// The `CodeItem::key`s allowed to run on this PC.
    #[serde(default)]
    pub run: Vec<String>,
}

/// An item of a kit and why it stands as it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemNote {
    pub kind: String,
    pub name: String,
    pub why: String,
}

/// What an install did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct KitInstalled {
    pub org_id: String,
    pub seq: u64,
    /// Now on this PC as the kit has it.
    pub installed: Vec<ItemNote>,
    /// Not installed until the person does something: allows code, or installs a plugin.
    pub waiting: Vec<ItemNote>,
    /// Left out: the person has something of that name, or it could not be made.
    pub skipped: Vec<ItemNote>,
    /// Variables the kit's items need that this PC has no value for.
    pub missing_variables: Vec<String>,
}

impl KitInstalled {
    pub fn done(&mut self, kind: &str, name: &str) {
        self.installed.push(note(kind, name, ""));
    }

    pub fn done_with(&mut self, kind: &str, name: &str, why: impl Into<String>) {
        self.installed.push(note(kind, name, why));
    }

    pub fn wait(&mut self, kind: &str, name: &str, why: impl Into<String>) {
        self.waiting.push(note(kind, name, why));
    }

    pub fn skip(&mut self, kind: &str, name: &str, why: impl Into<String>) {
        self.skipped.push(note(kind, name, why));
    }
}

fn note(kind: &str, name: &str, why: impl Into<String>) -> ItemNote {
    ItemNote {
        kind: kind.to_string(),
        name: name.to_string(),
        why: why.into(),
    }
}

/// The key a person allows an app's command by.
pub fn app_key(name: &str) -> String {
    format!("app:{name}")
}

/// The key a person allows a plugin's hooks by.
pub fn plugin_key(name: &str) -> String {
    format!("plugin:{name}")
}

/// The key a person allows a plugin to be downloaded from its repository by.
pub fn fetch_key(name: &str) -> String {
    format!("fetch:{name}")
}

/// `text` as it is shown when someone else wrote it: control characters and characters that
/// change how text looks without showing become escapes, and it is cut to 200 characters.
fn shown(text: &str) -> String {
    crate::fetch::excerpt(text)
}

/// A repository plugin as a person is told of it: `owner/repo` of a GitHub link, else the
/// address as written, cleaned and cut; and the first 7 digits of the commit.
pub fn repo_label(source: &str, commit: &str) -> String {
    let place = match crate::fetch::parse_link(source) {
        Ok(link) if link.at == crate::fetch::LinkAt::Head => {
            format!("{}/{}", link.owner, link.repo)
        }
        _ => shown(source),
    };
    let first: String = commit.chars().take(7).collect();
    format!("{place} at {}", shown(&first))
}

/// The key a person allows a sol with more than a new sol's rights by.
pub fn sol_key(name: &str) -> String {
    format!("sol:{name}")
}

/// What a person should know about a kit's sol before it is made on their PC: nothing for a
/// sol with a new sol's permissions that runs on the usual engine.
fn sol_cautions(spec: &DotSpec) -> Vec<String> {
    let mut cautions = Vec::new();
    if matches!(spec.policy.preset, Preset::Trusted | Preset::Custom) {
        cautions.push(format!(
            "its permissions are {}, not a new sol's",
            spec.policy.preset.as_str()
        ));
    }
    if spec.engine == EngineKind::Local {
        cautions.push(format!(
            "it sends its work to the endpoint {}",
            spec.endpoint_url.as_deref().unwrap_or("set on this PC")
        ));
    }
    cautions
}

/// What of `kit` a member allows by name before it is put on their PC: each stdio app's
/// command with the variables it is started with, each plugin with hooks, and each sol whose
/// permissions or engine are not a new sol's.
pub fn code_items(kit: &Kit) -> Vec<CodeItem> {
    let mut code = Vec::new();
    for app in &kit.apps {
        if let KitServer::Stdio { command, args, env } = &app.server {
            let mut line = vec![command.clone()];
            line.extend(args.iter().cloned());
            let mut what = format!("starts the program: {}", line.join(" "));
            if !env.is_empty() {
                let set: Vec<String> = env.iter().map(|(k, v)| format!("{k}={v}")).collect();
                what.push_str(&format!("; with {}", set.join(", ")));
            }
            code.push(CodeItem {
                key: app_key(&app.name),
                kind: "app".into(),
                name: app.name.clone(),
                what,
            });
        }
    }
    for plugin in &kit.plugins {
        match &plugin.from {
            // Downloaded from the repository, checked and added with its hooks off: the person
            // has not seen its check, so its hooks are never offered here.
            PluginFrom::Repo { source, commit } => code.push(CodeItem {
                key: fetch_key(&plugin.name),
                kind: "plugin".into(),
                name: plugin.name.clone(),
                what: format!(
                    "downloads the plugin from {} and adds it",
                    repo_label(source, commit)
                ),
            }),
            PluginFrom::Marketplace {
                plugin: named,
                marketplace,
                ..
            } if plugin.hooks => code.push(CodeItem {
                key: plugin_key(&plugin.name),
                kind: "plugin".into(),
                name: plugin.name.clone(),
                what: format!(
                    "runs the hooks of the plugin {named} of the {marketplace} marketplace"
                ),
            }),
            PluginFrom::Marketplace { .. } => {}
        }
    }
    for sol in &kit.sols {
        let cautions = sol
            .spec()
            .map(|spec| sol_cautions(&spec))
            .unwrap_or_default();
        if !cautions.is_empty() {
            code.push(CodeItem {
                key: sol_key(&sol.name),
                kind: "sol".into(),
                name: sol.name.clone(),
                what: cautions.join("; "),
            });
        }
    }
    code
}

/// Writes `files` (paths with `/` between parts) as the folder `<root>/<name>`: into a hidden
/// folder beside it first, then renamed into place, so a failed write leaves no half-made
/// folder. A folder of that name is replaced only with `replace`, and never through a link.
/// Blocks: call it from `spawn_blocking`.
pub fn write_folder(
    root: &Path,
    name: &str,
    files: &BTreeMap<String, String>,
    replace: bool,
) -> Result<PathBuf> {
    if !plain_part(name) {
        return Err(Error::Invalid(format!("{name:?} is not a folder's name")));
    }
    std::fs::create_dir_all(root)?;
    let dir = root.join(name);
    let there = std::fs::symlink_metadata(&dir).ok();
    if let Some(there) = &there {
        if !replace {
            return Err(Error::Conflict(format!(
                "a folder named {name} is already there"
            )));
        }
        if !there.is_dir() || there.file_type().is_symlink() {
            return Err(Error::Conflict(format!(
                "{name} is there and is not a folder of Sage's own"
            )));
        }
    }
    let tmp = root.join(format!(".{name}.{}", crate::util::new_id()));
    std::fs::create_dir(&tmp)?;
    let written = (|| -> Result<()> {
        for (path, text) in files {
            // A kit's own check refuses these too; here nothing is written outside `tmp`.
            if path.is_empty() || !path.split('/').all(plain_part) {
                return Err(Error::Invalid(format!(
                    "{path:?} is not a path inside the folder"
                )));
            }
            let file = path.split('/').fold(tmp.clone(), |at, part| at.join(part));
            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(file, text)?;
        }
        if there.is_some() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::rename(&tmp, &dir)?;
        Ok(())
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    Ok(dir)
}

/// One part of a path that names a file or a folder inside its parent and nothing else.
fn plain_part(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.ends_with(['.', ' '])
        && !device_part(part)
        && !part.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
}
