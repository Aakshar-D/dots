//! An account's kit (account kit spec §3 to §5): the skills, plugins, apps, context, variable
//! names and sols an Owner or Admin shares with everyone in the account. It is signed like the
//! member list, by the root key or by an admin the policy names, and it fails closed: an unknown
//! field, a broken rule or anything that reads as a secret makes the whole kit invalid.
//!
//! `{"v":1,"kit":"<kit JSON text>","signature":"<the whole .minisig text>"}`
//!
//! A kit never holds a value of a variable, a sign-in, a folder of the PC it was made on, or
//! that PC's name. `parse_kit` refuses what every Sage can tell is a secret; `Kit::leaks` finds
//! what only the PC that makes the kit can tell: its own user name, folders and ids.

use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

use chrono::DateTime;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::library::{check_name, LibraryKind};
use crate::model::DotSpec;
use crate::vault::entries::check_variable_name;
use crate::vault::org::signed::verify_with_any;

/// The only kit version this Sage reads.
pub const KIT_VERSION: u32 = 1;
/// The only envelope version this Sage reads.
pub const KIT_ENVELOPE_VERSION: u32 = 1;
/// The longest kit text. A source's answer is read up to 1 MiB, and the text is escaped twice
/// on its way there: once in the envelope and once in the answer.
pub const MAX_KIT_BYTES: usize = 256 * 1024;
/// The longest file of a skill, and the longest context text.
pub const MAX_KIT_FILE_BYTES: usize = 64 * 1024;
/// The most files one skill brings.
pub const MAX_SKILL_FILES: usize = 24;
/// The most items of one kind.
pub const MAX_KIT_ITEMS: usize = 50;
/// The longest note on a variable, in characters.
pub const MAX_KIT_NOTE: usize = 300;
/// The longest argument of an app's command, in characters.
const MAX_ARG: usize = 300;
const MAX_ARGS: usize = 24;
const MAX_ARGS_CHARS: usize = 1000;

/// A skill: its files by their path inside the skill's folder, `SKILL.md` among them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitSkill {
    pub name: String,
    /// A member's Sage keeps it; an item that is not required may be removed.
    #[serde(default)]
    pub required: bool,
    pub files: BTreeMap<String, String>,
}

/// A plugin, by where a member's Sage gets it from. A kit never holds a plugin's files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitPlugin {
    pub name: String,
    #[serde(default)]
    pub required: bool,
    pub from: PluginFrom,
    /// The plugin has hooks. They run on a member's PC only after that member allows it.
    #[serde(default)]
    pub hooks: bool,
}

/// Where a plugin comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PluginFrom {
    /// One commit of a git repository: what the admin looked at, and nothing later.
    Repo {
        /// An `https` address of a git repository, with no sign-in in it.
        source: String,
        /// The commit, as 40 hex digits. A branch or a tag could move under the signature.
        commit: String,
    },
    /// A plugin of a Claude Code marketplace, by the marketplace's name. What a version holds
    /// is the marketplace's to say, so this is not pinned as a commit is.
    Marketplace {
        /// The plugin's own name in the marketplace, which need not be its Library name.
        plugin: String,
        marketplace: String,
        /// The `https` address of the marketplace's repository, for a member who does not
        /// have that marketplace yet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
}

/// How a member's Sage starts or reaches an app's MCP server. A value that differs from person
/// to person is a `${NAME}` reference to a variable, never the value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "snake_case", deny_unknown_fields)]
pub enum KitServer {
    Stdio {
        /// A program's bare name (`npx`), found on the member's own PATH.
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

/// An app: an MCP server each member connects with their own sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitApp {
    pub name: String,
    #[serde(default)]
    pub required: bool,
    pub server: KitServer,
}

/// Instructions every sol of the account works under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitContext {
    pub name: String,
    #[serde(default)]
    pub required: bool,
    pub text: String,
}

/// A variable the kit's items need: its name and what it is for. Its value comes from the
/// account's source or from the member, never from the kit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitVariable {
    pub name: String,
    #[serde(default)]
    pub note: String,
}

/// A sol, as a sol file holds one (import agents spec §9.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitSol {
    pub name: String,
    pub sol: Value,
}

impl KitSol {
    /// The sol as an import makes it: switched off, with no folder, no variables and no right
    /// to make sols, whatever the kit says.
    pub fn spec(&self) -> Result<DotSpec, String> {
        crate::sol_file::sol_from_value(self.sol.clone())
    }
}

/// A kit that parsed and passed every check except `seq` and trust, which need the last
/// accepted kit and the policy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kit {
    pub v: u32,
    pub org_id: String,
    /// For display only: kits are signed on different PCs whose clocks may differ.
    pub issued_at: String,
    pub seq: u64,
    #[serde(default)]
    pub skills: Vec<KitSkill>,
    #[serde(default)]
    pub plugins: Vec<KitPlugin>,
    #[serde(default)]
    pub apps: Vec<KitApp>,
    #[serde(default)]
    pub context: Vec<KitContext>,
    #[serde(default)]
    pub env: Vec<KitVariable>,
    #[serde(default)]
    pub sols: Vec<KitSol>,
}

/// Why a kit, or the signed text that carries it, was refused. The text is in plain words and
/// never quotes what was taken for a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KitError {
    /// The signed text is not the `{"v":1,"kit":…,"signature":…}` envelope.
    #[error("the signed kit is not readable: {0}")]
    Envelope(String),
    /// The signature is by neither the root key nor an admin the policy names, or it is not
    /// over this text.
    #[error("the kit is not signed by the owner or an admin")]
    Signature,
    /// The kit text itself: bad JSON, an unknown field, a value out of range, a broken rule.
    #[error("{0}")]
    Invalid(String),
    /// The kit names another org than the join code.
    #[error("the kit is for org '{found}', not '{expected}'")]
    WrongOrg { expected: String, found: String },
    /// The kit is older than the last one accepted for this org.
    #[error("this kit (#{found}) is older than the one already accepted (#{last})")]
    RolledBack { last: u64, found: u64 },
}

/// A kit whose signature and rules checked out, with the exact text that was signed and the key
/// that signed it.
#[derive(Debug, Clone, PartialEq)]
pub struct AcceptedKit {
    pub kit: Kit,
    pub text: String,
    pub signer: String,
}

// What a part of a kit gives away.
str_enum!(LeakKind {
    Secret => "secret",
    HomeFolder => "home_folder",
    InstallId => "install_id",
    UserName => "user_name",
    ComputerName => "computer_name",
    Email => "email",
    LocalPath => "local_path",
    LocalAddress => "local_address",
});

impl LeakKind {
    /// Whether the kit cannot be published with it. A user name, a computer name or an email
    /// can be a word that means something else (a GitHub account of the same name), so the
    /// admin may let those through one by one; nothing else.
    pub fn blocks(&self) -> bool {
        matches!(self, Self::Secret | Self::HomeFolder | Self::InstallId)
    }
}

/// One thing a kit would give away: where it is, what kind it is, and what to show the admin.
/// `shown` of a secret says only what kind of secret it reads as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leak {
    pub place: String,
    pub kind: LeakKind,
    pub shown: String,
}

/// What the PC that makes a kit knows about itself. An empty field is not looked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Device {
    pub user_name: String,
    pub computer_name: String,
    pub home: String,
    pub install_id: String,
    pub email: String,
}

impl Device {
    /// This PC, from its environment, with the install id and the Sage ID's email given.
    pub fn of_this_pc(install_id: &str, email: &str) -> Device {
        let var = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| std::env::var(name).ok().filter(|v| !v.trim().is_empty()))
                .unwrap_or_default()
        };
        Device {
            user_name: var(&["USERNAME", "USER"]),
            computer_name: var(&["COMPUTERNAME", "HOSTNAME"]),
            home: var(&["USERPROFILE", "HOME"]),
            install_id: install_id.to_string(),
            email: email.to_string(),
        }
    }
}

/// Parses and checks a kit's JSON text against the join code's `org_id`. The version is checked
/// before anything else, so a newer kit says it is newer. `seq` and trust are not checked here.
pub fn parse_kit(text: &str, org_id: &str) -> Result<Kit, KitError> {
    if text.len() > MAX_KIT_BYTES {
        return Err(invalid(format!(
            "the kit is larger than {} KiB",
            MAX_KIT_BYTES / 1024
        )));
    }
    let value: Value = serde_json::from_str(text)
        .map_err(|e| invalid(format!("not JSON: {}", plain_serde(&e))))?;
    let Value::Object(fields) = &value else {
        return Err(invalid("the kit must be a JSON object"));
    };
    match fields.get("v") {
        None => return Err(invalid("missing field 'v'")),
        Some(v) if v.as_u64() == Some(u64::from(KIT_VERSION)) => {}
        Some(v) => {
            return Err(invalid(format!(
                "kit version {v} is not supported; this Sage reads version {KIT_VERSION}"
            )))
        }
    }
    let kit: Kit = serde_json::from_value(value).map_err(|e| invalid(plain_serde(&e)))?;
    if kit.org_id != org_id {
        return Err(KitError::WrongOrg {
            found: kit.org_id,
            expected: org_id.to_string(),
        });
    }
    if DateTime::parse_from_rfc3339(&kit.issued_at).is_err() {
        return Err(invalid("'issued_at' is not a date and time"));
    }
    kit.check()?;
    // Last, so a broken rule is named before a secret is: every Sage refuses a kit that holds
    // what reads as one, whoever signed it.
    for (place, text) in kit.pieces() {
        if let Some(what) = secrets_in(&text).into_iter().next() {
            return Err(invalid(format!(
                "{place} holds what reads as a secret ({what}); a kit never holds one"
            )));
        }
    }
    Ok(kit)
}

impl Kit {
    /// An empty kit for `org_id`, the first one (`seq` 1).
    pub fn new(org_id: &str, issued_at: &str) -> Kit {
        Kit {
            v: KIT_VERSION,
            org_id: org_id.to_string(),
            issued_at: issued_at.to_string(),
            seq: 1,
            skills: Vec::new(),
            plugins: Vec::new(),
            apps: Vec::new(),
            context: Vec::new(),
            env: Vec::new(),
            sols: Vec::new(),
        }
    }

    /// The text that is signed.
    pub fn to_text(&self) -> String {
        serde_json::to_string(self).expect("a kit serializes")
    }

    /// The rollback check against the last accepted kit's `seq`, if there was one.
    pub fn check_seq(&self, last: Option<u64>) -> Result<(), KitError> {
        match last {
            Some(last) if self.seq <= last => Err(KitError::RolledBack {
                last,
                found: self.seq,
            }),
            _ => Ok(()),
        }
    }

    /// What the kit would give away about the PC it is made on, and what reads as a secret,
    /// each with its place. A kit is published only when nothing here `blocks`, and the admin
    /// has let through each one that does not.
    pub fn leaks(&self, device: &Device) -> Vec<Leak> {
        let mut leaks = Vec::new();
        for (place, text) in self.pieces() {
            for what in secrets_in(&text) {
                leaks.push(Leak {
                    place: place.clone(),
                    kind: LeakKind::Secret,
                    shown: what.to_string(),
                });
            }
            for (kind, shown) in device_details_in(&text, device) {
                leaks.push(Leak {
                    place: place.clone(),
                    kind,
                    shown,
                });
            }
        }
        leaks
    }

    /// Every text of the kit a person wrote, with where it is.
    fn pieces(&self) -> Vec<(String, String)> {
        let mut pieces = Vec::new();
        for skill in &self.skills {
            let place = format!("skill {}", skill.name);
            pieces.push((place.clone(), skill.name.clone()));
            for (path, text) in &skill.files {
                pieces.push((format!("{place}, file {path}"), format!("{path}\n{text}")));
            }
        }
        for plugin in &self.plugins {
            let from = match &plugin.from {
                PluginFrom::Repo { source, .. } => source.clone(),
                PluginFrom::Marketplace {
                    plugin,
                    marketplace,
                    source,
                    version,
                } => [
                    Some(plugin.clone()),
                    Some(marketplace.clone()),
                    source.clone(),
                    version.clone(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("\n"),
            };
            pieces.push((
                format!("plugin {}", plugin.name),
                format!("{}\n{from}", plugin.name),
            ));
        }
        for app in &self.apps {
            let mut text = vec![app.name.clone()];
            match &app.server {
                KitServer::Stdio { command, args, env } => {
                    text.push(command.clone());
                    text.extend(args.iter().cloned());
                    text.extend(env.iter().map(|(k, v)| format!("{k}={v}")));
                }
                KitServer::Http { url, headers } => {
                    text.push(url.clone());
                    text.extend(headers.iter().map(|(k, v)| format!("{k}: {v}")));
                }
            }
            pieces.push((format!("app {}", app.name), text.join("\n")));
        }
        for context in &self.context {
            pieces.push((
                format!("context {}", context.name),
                format!("{}\n{}", context.name, context.text),
            ));
        }
        for variable in &self.env {
            pieces.push((
                format!("variable {}", variable.name),
                format!("{}\n{}", variable.name, variable.note),
            ));
        }
        for sol in &self.sols {
            // Every text of the sol, its instructions among them, without JSON's escapes.
            let mut text = vec![sol.name.clone()];
            strings_of(&sol.sol, &mut text);
            pieces.push((format!("sol {}", sol.name), text.join("\n")));
        }
        pieces
    }

    /// Every rule but the org, the date and the secrets.
    /// Every rule of spec §4 but the secrets (`leaks` names those one by one).
    pub fn check(&self) -> Result<(), KitError> {
        if self.seq == 0 {
            return Err(invalid("'seq' starts at 1"));
        }
        for (kind, count) in [
            ("skills", self.skills.len()),
            ("plugins", self.plugins.len()),
            ("apps", self.apps.len()),
            ("context", self.context.len()),
            ("env", self.env.len()),
            ("sols", self.sols.len()),
        ] {
            if count > MAX_KIT_ITEMS {
                return Err(invalid(format!(
                    "'{kind}' holds {count} items; at most {MAX_KIT_ITEMS}"
                )));
            }
        }
        check_names(
            LibraryKind::Skill,
            "skill",
            self.skills.iter().map(|s| &s.name),
        )?;
        check_names(
            LibraryKind::Plugin,
            "plugin",
            self.plugins.iter().map(|p| &p.name),
        )?;
        check_names(
            LibraryKind::McpServer,
            "app",
            self.apps.iter().map(|a| &a.name),
        )?;
        // A context's name follows a skill's rule: it becomes a file name on a member's PC.
        check_names(
            LibraryKind::Skill,
            "context",
            self.context.iter().map(|c| &c.name),
        )?;

        for skill in &self.skills {
            check_skill(skill)?;
        }
        for plugin in &self.plugins {
            check_plugin(plugin)?;
        }
        for app in &self.apps {
            check_app(app)?;
        }
        for context in &self.context {
            let place = format!("context {}", context.name);
            check_text(&place, &context.text)?;
            if context.text.trim().is_empty() {
                return Err(invalid(format!("{place} is empty")));
            }
        }
        let mut seen = HashSet::new();
        for variable in &self.env {
            check_variable_name(&variable.name).map_err(|e| invalid(e.to_string()))?;
            if !seen.insert(variable.name.to_ascii_uppercase()) {
                return Err(invalid(format!(
                    "two variables are named {:?}",
                    variable.name
                )));
            }
            if variable.note.chars().count() > MAX_KIT_NOTE || variable.note.chars().any(hidden) {
                return Err(invalid(format!(
                    "variable {}: its note is one line of at most {MAX_KIT_NOTE} characters",
                    variable.name
                )));
            }
        }
        // A variable an app reads is one the kit lists, so a member sees every name whose
        // value an app would be given.
        for app in &self.apps {
            let values: Vec<&String> = match &app.server {
                KitServer::Stdio { env, .. } => env.values().collect(),
                KitServer::Http { headers, .. } => headers.values().collect(),
            };
            for name in values.into_iter().filter_map(|value| referenced(value)) {
                if !self.env.iter().any(|v| v.name.eq_ignore_ascii_case(name)) {
                    return Err(invalid(format!(
                        "app {}: it reads the variable {name}, which the kit's 'env' does not list",
                        app.name
                    )));
                }
            }
        }
        let mut seen = HashSet::new();
        for sol in &self.sols {
            let spec = sol
                .spec()
                .map_err(|why| invalid(format!("sol {}: {why}", sol.name)))?;
            if spec.name != sol.name {
                return Err(invalid(format!(
                    "sol {}: the sol inside is named {:?}",
                    sol.name, spec.name
                )));
            }
            if !seen.insert(sol.name.to_ascii_lowercase()) {
                return Err(invalid(format!("two sols are named {:?}", sol.name)));
            }
        }
        Ok(())
    }
}

/// The names of one kind of item: each valid as a Library item's of `kind`, none a name Windows
/// keeps for a device, no two the same without case. `label` is the kind as the kit calls it.
fn check_names<'a>(
    kind: LibraryKind,
    label: &str,
    names: impl Iterator<Item = &'a String>,
) -> Result<(), KitError> {
    let mut seen = HashSet::new();
    for name in names {
        check_name(kind, name).map_err(|e| invalid(format!("{label} {name:?}: {e}")))?;
        if device_part(name) {
            return Err(invalid(format!(
                "{label} {name:?}: it is a name Windows keeps for a device"
            )));
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(invalid(format!("two {label}s are named {name:?}")));
        }
    }
    Ok(())
}

fn check_skill(skill: &KitSkill) -> Result<(), KitError> {
    let place = format!("skill {}", skill.name);
    if !skill.files.contains_key("SKILL.md") {
        return Err(invalid(format!("{place} has no SKILL.md")));
    }
    if skill.files.len() > MAX_SKILL_FILES {
        return Err(invalid(format!(
            "{place} has {} files; at most {MAX_SKILL_FILES}",
            skill.files.len()
        )));
    }
    let mut seen = HashSet::new();
    for (path, text) in &skill.files {
        if !is_kit_path(path) {
            return Err(invalid(format!(
                "{place}: {path:?} is not a file path inside the skill's folder"
            )));
        }
        // Two paths that differ only in case are one file on Windows and on a Mac.
        if !seen.insert(path.to_ascii_lowercase()) {
            return Err(invalid(format!("{place}: {path:?} is there twice")));
        }
        check_text(&format!("{place}, file {path}"), text)?;
    }
    Ok(())
}

fn check_plugin(plugin: &KitPlugin) -> Result<(), KitError> {
    let place = format!("plugin {}", plugin.name);
    match &plugin.from {
        PluginFrom::Repo { source, commit } => {
            check_address(&place, "source", source)?;
            let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
            if commit.len() != 40 || !commit.chars().all(hex) {
                return Err(invalid(format!(
                    "{place}: its commit must be the 40 hex digits of one commit"
                )));
            }
        }
        PluginFrom::Marketplace {
            plugin: named,
            marketplace,
            source,
            version,
        } => {
            let word = !named.is_empty()
                && named.len() <= 64
                && named
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
            if !word {
                return Err(invalid(format!(
                    "{place}: the plugin's name in its marketplace is 1 to 64 characters of                      A-Z, a-z, 0-9, '.', '_' or '-'"
                )));
            }
            check_name(LibraryKind::Plugin, marketplace)
                .map_err(|e| invalid(format!("{place}: its marketplace: {e}")))?;
            if let Some(source) = source {
                check_address(&place, "marketplace's source", source)?;
            }
            if let Some(version) = version {
                let ok = !version.is_empty()
                    && version.len() <= 64
                    && version
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'));
                if !ok {
                    return Err(invalid(format!(
                        "{place}: its version is 1 to 64 characters of A-Z, a-z, 0-9, '.', \
                         '_', '-' or '+'"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// An address a kit may hold: `https`, with a host, no sign-in, and no `?` or `#`, where a key
/// is often put.
fn check_address(place: &str, what: &str, address: &str) -> Result<(), KitError> {
    // No `${NAME}`: a variable's value never goes into an address.
    if address.contains(['$', '{', '}']) || address.chars().any(hidden) {
        return Err(invalid(format!("{place}: its {what} is not an address")));
    }
    let url = reqwest::Url::parse(address)
        .map_err(|_| invalid(format!("{place}: its {what} is not an address")))?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(invalid(format!(
            "{place}: its {what} must be an https address"
        )));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid(format!(
            "{place}: its {what} must not hold a sign-in"
        )));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(invalid(format!(
            "{place}: its {what} must not hold a '?' or a '#'"
        )));
    }
    Ok(())
}

fn check_app(app: &KitApp) -> Result<(), KitError> {
    let place = format!("app {}", app.name);
    let word = |text: &str| {
        !text.is_empty()
            && text.len() <= 64
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    match &app.server {
        KitServer::Stdio { command, args, env } => {
            if !word(command) {
                return Err(invalid(format!(
                    "{place}: its command must be a program's bare name, such as npx, not a path"
                )));
            }
            // Short enough to be read whole in the question a member is asked.
            let length: usize = args.iter().map(|arg| arg.chars().count()).sum();
            if args.len() > MAX_ARGS || length > MAX_ARGS_CHARS {
                return Err(invalid(format!(
                    "{place}: at most {MAX_ARGS} arguments, of {MAX_ARGS_CHARS} characters together"
                )));
            }
            for arg in args {
                if arg.chars().count() > MAX_ARG || arg.chars().any(hidden) {
                    return Err(invalid(format!(
                        "{place}: an argument is longer than {MAX_ARG} characters or holds a \
                         control or hidden character"
                    )));
                }
                if is_absolute(arg) {
                    return Err(invalid(format!(
                        "{place}: an argument is a path of one PC ({arg:?})"
                    )));
                }
            }
            for (name, value) in env {
                check_variable_name(name).map_err(|e| invalid(format!("{place}: {e}")))?;
                if loader_variable(name) {
                    return Err(invalid(format!(
                        "{place}: {name} changes what a program loads or where it looks; a kit \
                         does not set it"
                    )));
                }
                if !is_reference(value, false) && !word(value) {
                    return Err(invalid(format!(
                        "{place}: {name} must be a ${{NAME}} reference to a variable, or one \
                         short plain word"
                    )));
                }
            }
        }
        KitServer::Http { url, headers } => {
            check_address(&place, "address", url)?;
            for (name, value) in headers {
                let name_ok = !name.is_empty()
                    && name.len() <= 64
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
                if !name_ok {
                    return Err(invalid(format!("{place}: {name:?} is not a header name")));
                }
                if !is_reference(value, true) {
                    return Err(invalid(format!(
                        "{place}: the header {name} must be a ${{NAME}} reference to a \
                         variable, with at most one word such as Bearer before it"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// A text of a kit: no NUL, at most `MAX_KIT_FILE_BYTES`.
fn check_text(place: &str, text: &str) -> Result<(), KitError> {
    if text.len() > MAX_KIT_FILE_BYTES {
        return Err(invalid(format!(
            "{place} is larger than {} KiB",
            MAX_KIT_FILE_BYTES / 1024
        )));
    }
    if text.contains('\0') {
        return Err(invalid(format!("{place} is not text")));
    }
    Ok(())
}

/// A file path inside a skill's folder: `/` between its parts, no `.` or `..` part, no drive,
/// no name Windows keeps for a device, and only characters every file system takes.
fn is_kit_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 200
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.starts_with(' ')
                && !part.ends_with(' ')
                && !part.ends_with('.')
                && !device_part(part)
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
        })
}

/// Whether an argument is a path that holds only on one PC: a drive, a share, the home folder,
/// or a path from the root with a folder in it. `/c`, a flag, is not one.
/// Whether `c` could make a line read other than it is: a control character, a line or
/// paragraph separator, or a character that draws nothing or turns the order of the text
/// (zero-width ones, the direction marks, embeddings, overrides and isolates, the tags).
pub(crate) fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

/// Whether a file or a folder named `part` would be a device on Windows: `NUL`, and `NUL.txt`
/// or `com1.tar.gz` too, since Windows looks only at what stands before the first dot.
pub(crate) fn device_part(part: &str) -> bool {
    crate::kit::device_name(part.split('.').next().unwrap_or(part))
}

/// Whether the variable `name` changes what a program loads, where it looks for programs, or
/// where its traffic goes. A kit's app sets none of these on a member's PC.
fn loader_variable(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    const NAMES: &[&str] = &[
        "PATH",
        "PATHEXT",
        "COMSPEC",
        "SHELL",
        "ENV",
        "BASH_ENV",
        "IFS",
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMDATA",
        "TEMP",
        "TMP",
        "TMPDIR",
        "SYSTEMROOT",
        "WINDIR",
        "CLASSPATH",
        "PSMODULEPATH",
        "NODE_OPTIONS",
        "NODE_PATH",
        "NODE_EXTRA_CA_CERTS",
        "JAVA_TOOL_OPTIONS",
        "_JAVA_OPTIONS",
        "JDK_JAVA_OPTIONS",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "REQUESTS_CA_BUNDLE",
        "CURL_CA_BUNDLE",
        "EDITOR",
        "VISUAL",
        "PAGER",
        "BROWSER",
    ];
    const STARTS: &[&str] = &[
        "LD_",
        "DYLD_",
        "PYTHON",
        "PERL",
        "RUBY",
        "GEM_",
        "BUNDLE_",
        "GIT_",
        "NPM_",
        "YARN_",
        "PNPM_",
        "BUN_",
        "DENO_",
        "UV_",
        "PIP_",
        "CARGO_",
        "RUST",
        "DOTNET_",
        "COREHOST_",
        "COMPLUS_",
        "CORECLR_",
        "ELECTRON_",
        "XDG_",
    ];
    NAMES.contains(&name.as_str()) || STARTS.iter().any(|start| name.starts_with(start))
}

/// The variable a `${NAME}` in `value` names.
fn referenced(value: &str) -> Option<&str> {
    let rest = &value[value.find("${")? + 2..];
    Some(&rest[..rest.find('}')?])
}

/// `text` with each `%41` turned into the character it stands for, so a path written as part
/// of an address (`C%3A%5CUsers%5Casha`) is read as the path it is.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let pair = (bytes[at] == b'%' && at + 2 < bytes.len())
            .then(|| hex(bytes[at + 1]).zip(hex(bytes[at + 2])))
            .flatten();
        match pair {
            Some((high, low)) => {
                out.push(high * 16 + low);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_absolute(arg: &str) -> bool {
    let bytes = arg.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    drive
        || arg.starts_with("\\\\")
        || arg.starts_with('~')
        || (arg.starts_with('/') && arg[1..].contains('/'))
}

/// `${NAME}`, and with `scheme`, also one word and a space before it (`Bearer ${TOKEN}`).
fn is_reference(value: &str, scheme: bool) -> bool {
    static PLAIN: OnceLock<Regex> = OnceLock::new();
    static WITH_SCHEME: OnceLock<Regex> = OnceLock::new();
    let re = if scheme {
        WITH_SCHEME.get_or_init(|| {
            Regex::new(r"^(?:[A-Za-z]{1,16} )?\$\{[A-Za-z_][A-Za-z0-9_]{0,63}\}$").expect("a regex")
        })
    } else {
        PLAIN.get_or_init(|| Regex::new(r"^\$\{[A-Za-z_][A-Za-z0-9_]{0,63}\}$").expect("a regex"))
    };
    re.is_match(value)
}

/// Every string inside a JSON value, its field names too, in order.
fn strings_of(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings_of(item, out)),
        Value::Object(fields) => {
            for (key, item) in fields {
                out.push(key.clone());
                strings_of(item, out);
            }
        }
        _ => {}
    }
}

/// What reads as a secret in `text`: the kinds found, each once, in the words a person is told.
/// Nothing of the text itself is given back.
pub fn secrets_in(text: &str) -> Vec<&'static str> {
    static PATTERNS: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    let patterns = PATTERNS.get_or_init(|| {
        [
            ("an Anthropic key", r"sk-ant-[A-Za-z0-9_-]{20,}"),
            ("an API key", r"\bsk-[A-Za-z0-9_-]{20,}"),
            (
                "a GitHub token",
                r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,}",
            ),
            ("a GitHub token", r"\bgithub_pat_[A-Za-z0-9_]{30,}"),
            ("an AWS key", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
            ("a Slack token", r"\bxox[abprs]-[A-Za-z0-9-]{10,}"),
            ("a Google key", r"\bAIza[0-9A-Za-z_-]{35}"),
            ("a private key", r"-----BEGIN [A-Z ]*PRIVATE KEY-----"),
            ("an age key", r"AGE-SECRET-KEY-1[0-9A-Z]{20,}"),
            ("a vault token", r"\bhvs\.[A-Za-z0-9_-]{20,}"),
            ("a signing key", r"(?i)minisign (?:encrypted )?secret key"),
            (
                "a sign-in token",
                r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
            ),
            ("a sign-in token", r"(?i)\bbearer\s+[A-Za-z0-9._~+/-]{20,}"),
            (
                "an address with a sign-in",
                r"[A-Za-z][A-Za-z0-9+.-]*://[^/\s:@]+:[^/\s@]+@",
            ),
        ]
        .into_iter()
        .map(|(what, pattern)| (what, Regex::new(pattern).expect("a regex")))
        .collect()
    });
    let mut kinds: Vec<&'static str> = Vec::new();
    for (what, pattern) in patterns {
        if pattern.is_match(text) && !kinds.contains(what) {
            kinds.push(what);
        }
    }
    // `password = hunter2hunter2`: a name of a secret given a value that is no reference and
    // no word of a sentence (it holds a letter and a digit).
    static ASSIGNED: OnceLock<Regex> = OnceLock::new();
    let assigned = ASSIGNED.get_or_init(|| {
        Regex::new(
            r#"(?i)\b(?:password|passwd|secret|token|api[_-]?key|access[_-]?key)\b["']?\s*[:=]\s*["']?([^\s"'$<{\[(][^\s"']{11,})"#,
        )
        .expect("a regex")
    });
    let valued = assigned.captures_iter(text).any(|hit| {
        let value = &hit[1];
        value.chars().any(|c| c.is_ascii_digit()) && value.chars().any(|c| c.is_ascii_alphabetic())
    });
    if valued {
        kinds.push("a password or a key with its value");
    }
    kinds
}

/// What `text` gives away about `device`, and any home folder of any PC: each kind with what
/// to show the admin, each once.
pub fn device_details_in(text: &str, device: &Device) -> Vec<(LeakKind, String)> {
    // `C:\Users\asha`, and `/Users/asha` or `/home/asha` where a path starts: not inside an
    // address such as `api.github.com/users/asha`. Each gives the folder, then the name.
    static HOMES: OnceLock<[Regex; 3]> = OnceLock::new();
    let homes = HOMES.get_or_init(|| {
        [
            r#"(?i)\b([a-z]:[\\/]+(?:users|documents and settings)[\\/]+([^\\/\s"'`)\]>,;:]+))"#,
            r#"(?im)(?:^|[\s"'`=(\[,;]|file://)(/(?:users|home)/([^\\/\s"'`)\]>,;:]+))"#,
            // A Linux home as Windows names it: `\\wsl$\Ubuntu\home\asha`.
            r#"(?i)(\\\\wsl[$.][^\\/\s]*[\\/]+[^\\/\s]+[\\/]+home[\\/]+([^\\/\s"'`)\]>,;:]+))"#,
        ]
        .map(|pattern| Regex::new(pattern).expect("a regex"))
    });
    // The text as written, and as it reads once `%5C` and the like are decoded.
    let decoded = percent_decoded(text);
    let both = if decoded == text {
        text.to_string()
    } else {
        format!("{text}\n{decoded}")
    };
    let text = both.as_str();
    let mut found: Vec<(LeakKind, String)> = Vec::new();
    let mut add = |kind: LeakKind, shown: String| {
        if !found.iter().any(|(k, s)| *k == kind && *s == shown) {
            found.push((kind, shown));
        }
    };
    for home in homes.iter().flat_map(|re| re.captures_iter(text)) {
        let (folder, name) = (&home[1], &home[2]);
        // `C:\Users\<you>`, `/home/$USER`: a place to fill in, of no PC.
        let stand_in = name.starts_with(['<', '%', '$', '{', '['])
            || [
                "public", "default", "shared", "user", "username", "you", "me", "name",
            ]
            .contains(&name.to_ascii_lowercase().as_str());
        let ours = !device.user_name.is_empty() && name.eq_ignore_ascii_case(&device.user_name);
        if ours || !stand_in {
            add(LeakKind::HomeFolder, folder.to_string());
        }
    }
    // A folder of one PC that is no home folder, and a machine of one network: the admin
    // says whether each is theirs.
    static PATHS: OnceLock<[Regex; 2]> = OnceLock::new();
    let paths = PATHS.get_or_init(|| {
        [
            r#"(?i)(\b[a-z]:[\\/]+[^\s"'`)\]>,;]+|\\\\[a-z0-9._$-]{2,}\\[a-z0-9$][^\s"'`)\]>,;]*)"#,
            r#"(?im)(?:^|[\s"'`=(\[,;])(/(?:volumes|mnt|media)/[^\s"'`)\]>,;]+)"#,
        ]
        .map(|pattern| Regex::new(pattern).expect("a regex"))
    });
    for path in paths.iter().flat_map(|re| re.captures_iter(text)) {
        let path = &path[1];
        let inside = path
            .trim_start_matches(|c: char| c.is_ascii_alphabetic())
            .trim_start_matches([':', '\\', '/'])
            .to_ascii_lowercase();
        // A home folder is named above; these are the same on every PC.
        let common = [
            "users",
            "documents and settings",
            "windows",
            "program",
            "programdata",
        ]
        .iter()
        .any(|start| inside.starts_with(start));
        if !common && !inside.is_empty() {
            add(LeakKind::LocalPath, path.chars().take(80).collect());
        }
    }
    static ADDRESSES: OnceLock<[Regex; 2]> = OnceLock::new();
    let addresses = ADDRESSES.get_or_init(|| {
        [
            r"\b(?:10\.\d{1,3}|192\.168|172\.(?:1[6-9]|2\d|3[01])|169\.254)\.\d{1,3}\.\d{1,3}\b",
            r"(?i)\b[a-z0-9][a-z0-9.-]*\.(?:local|lan|internal|corp|home\.arpa)\b",
        ]
        .map(|pattern| Regex::new(pattern).expect("a regex"))
    });
    for hit in addresses.iter().flat_map(|re| re.find_iter(text)) {
        // Not a part of something longer: `1.10.0.0.1`, `.env.local`, `settings.local.json`.
        let before = text[..hit.start()].chars().next_back();
        let mut after = text[hit.end()..].chars();
        let goes_on = after.next() == Some('.') && after.next().is_some_and(char::is_alphanumeric);
        let joined = before.is_some_and(|c| matches!(c, '.' | '-' | '_'));
        let shown = hit.as_str();
        if !goes_on && !joined && !shown.eq_ignore_ascii_case("host.docker.internal") {
            add(LeakKind::LocalAddress, shown.to_string());
        }
    }
    let lower = text.to_lowercase();
    let holds = |needle: &str| !needle.is_empty() && lower.contains(&needle.to_lowercase());
    if device.home.len() >= 4
        && (holds(&device.home)
            || holds(&device.home.replace('\\', "/"))
            || holds(&device.home.replace('/', "\\")))
    {
        add(LeakKind::HomeFolder, device.home.clone());
    }
    if device.install_id.len() >= 8 && holds(&device.install_id) {
        add(LeakKind::InstallId, "this PC's install id".to_string());
    }
    if device.email.contains('@') && holds(&device.email) {
        add(LeakKind::Email, device.email.clone());
    }
    for (kind, name) in [
        (LeakKind::UserName, &device.user_name),
        (LeakKind::ComputerName, &device.computer_name),
    ] {
        if name.chars().count() >= 3 && holds_word(&lower, &name.to_lowercase()) {
            add(kind, name.clone());
        }
    }
    found
}

/// Whether `word` stands in `text` with no letter or digit against either end of it.
fn holds_word(text: &str, word: &str) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find(word) {
        let start = from + at;
        let end = start + word.len();
        let before = text[..start].chars().next_back();
        let after = text[end..].chars().next();
        if !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric) {
            return true;
        }
        from = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    v: u32,
    kit: String,
    signature: String,
}

#[derive(Serialize)]
struct EnvelopeRef<'a> {
    v: u32,
    kit: &'a str,
    signature: &'a str,
}

/// Wraps a kit text and its minisign signature box into the signed text. `kit_text` goes in
/// unchanged: the signature is over its exact bytes.
pub fn kit_envelope(kit_text: &str, signature_box: &str) -> String {
    serde_json::to_string(&EnvelopeRef {
        v: KIT_ENVELOPE_VERSION,
        kit: kit_text,
        signature: signature_box,
    })
    .expect("an envelope serializes")
}

/// Verifies the signed text fetched from an account's source, in this order: the envelope, the
/// signature (by `root_key` or one of `admins`, prehashed `ED` only), then the kit and its org.
/// The kit is not read until its signature checks out. Rollback is the caller's check,
/// `Kit::check_seq`, since it needs the `orgs` row.
pub fn verify_kit(
    signed: &str,
    root_key: &str,
    admins: &[String],
    org_id: &str,
) -> Result<AcceptedKit, KitError> {
    verify(signed, root_key, admins, Some(org_id))
}

/// `verify_kit`, for `org_id` or, with none, for the org the kit names itself.
fn verify(
    signed: &str,
    root_key: &str,
    admins: &[String],
    org_id: Option<&str>,
) -> Result<AcceptedKit, KitError> {
    let envelope: Envelope =
        serde_json::from_str(signed).map_err(|e| KitError::Envelope(plain_serde(&e)))?;
    if envelope.v != KIT_ENVELOPE_VERSION {
        return Err(KitError::Envelope(format!(
            "version {} is not supported; this Sage reads version {KIT_ENVELOPE_VERSION}",
            envelope.v
        )));
    }
    minisign_verify::Signature::decode(&envelope.signature)
        .map_err(|_| KitError::Envelope("the signature is not a minisign signature".into()))?;
    let keys: Vec<&str> = std::iter::once(root_key)
        .chain(admins.iter().map(String::as_str))
        .collect();
    let signer = verify_with_any(&envelope.kit, &envelope.signature, &keys)
        .map_err(|()| KitError::Signature)?;

    let org_id = match org_id {
        Some(org_id) => org_id.to_string(),
        // Read only now that the signature holds: the org the signer made the kit for.
        None => serde_json::from_str::<Value>(&envelope.kit)
            .ok()
            .and_then(|kit| kit.get("org_id")?.as_str().map(str::to_string))
            .ok_or_else(|| invalid("the kit names no org"))?,
    };
    crate::vault::org::check_org_id(&org_id).map_err(|e| invalid(e.to_string()))?;
    let kit = parse_kit(&envelope.kit, &org_id)?;
    Ok(AcceptedKit {
        kit,
        text: envelope.kit,
        signer: keys[signer].to_string(),
    })
}

/// The version of a kit file this Sage reads and writes.
pub const KIT_FILE_VERSION: u64 = 1;
/// What a kit file's name ends with: `acme-eng.sage-kit.json`.
pub const KIT_FILE_SUFFIX: &str = ".sage-kit.json";
/// The largest kit file read.
pub const MAX_KIT_FILE: usize = 1024 * 1024;
/// The longest name a signer gives, in characters.
pub const MAX_SIGNER_NAME: usize = 80;

/// A kit as a file, for an account that has no source to keep one in (account kit spec §12):
/// the signed kit, and the Sage ID that signed it.
///
/// `{"sage_kit":1,"signer":{"key":"<Sage ID>","name":"Asha Rao"},"signed":"<the signed kit>"}`
///
/// The file proves only that `signer.key` signed the kit. Whether that key is an admin's is
/// for the person to say, by its fingerprint, the first time; `signer.name` is what the signer
/// calls themselves and proves nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KitFile {
    pub signer_key: String,
    pub signer_name: String,
    pub signed: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawKitFile {
    sage_kit: u64,
    signer: RawSigner,
    signed: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSigner {
    key: String,
    #[serde(default)]
    name: String,
}

impl KitFile {
    /// The file's text.
    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(&RawKitFile {
            sage_kit: KIT_FILE_VERSION,
            signer: RawSigner {
                key: self.signer_key.clone(),
                name: self.signer_name.clone(),
            },
            signed: self.signed.clone(),
        })
        .expect("a kit file serializes")
    }

    /// The kit, when `signer_key` signed it and it keeps every rule, for the org it names. That
    /// the key is one this person trusts, and that the kit is not older than the last one, are
    /// the caller's checks.
    pub fn open(&self) -> Result<AcceptedKit, KitError> {
        verify(&self.signed, &self.signer_key, &[], None)
    }
}

/// Reads a kit file's text. The kit inside is not read here: `KitFile::open` does that, after
/// its signature.
pub fn parse_kit_file(text: &str) -> Result<KitFile, KitError> {
    let not_one = |why: &str| KitError::Envelope(format!("it is not a Sage kit file: {why}"));
    if text.len() > MAX_KIT_FILE {
        return Err(not_one("it is larger than 1 MiB"));
    }
    let value: Value = serde_json::from_str(text).map_err(|_| not_one("it is not JSON"))?;
    match value.get("sage_kit").and_then(Value::as_u64) {
        Some(KIT_FILE_VERSION) => {}
        Some(_) => {
            return Err(KitError::Envelope(
                "it was saved by a newer Sage".to_string(),
            ))
        }
        None => return Err(not_one("it has no 'sage_kit'")),
    }
    let raw: RawKitFile = serde_json::from_value(value).map_err(|e| not_one(&plain_serde(&e)))?;
    if minisign_verify::PublicKey::from_base64(&raw.signer.key).is_err() {
        return Err(not_one("its signer's key is not a Sage ID"));
    }
    let name = raw.signer.name.trim();
    if name.chars().count() > MAX_SIGNER_NAME || name.chars().any(hidden) {
        return Err(not_one("its signer's name is too long or not one line"));
    }
    Ok(KitFile {
        signer_key: raw.signer.key,
        signer_name: name.to_string(),
        signed: raw.signed,
    })
}

/// The SHA-256 of a kit's text (the text that was signed), in lower-case hex.
pub fn kit_hash(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn invalid(message: impl Into<String>) -> KitError {
    KitError::Invalid(message.into())
}

fn plain_serde(e: &serde_json::Error) -> String {
    crate::vault::org::policy::plain_serde(e)
}
