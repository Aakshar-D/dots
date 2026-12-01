//! Claude Code agents found on this PC, and the dots they become (import agents spec): the scan
//! of the user's, the projects' and the installed plugins' agent folders, and the mapping of one
//! agent file to a `DotSpec`. The runtime re-scans and creates the dots.
//!
//! A scan also reads the places the person picked (spec section 9): another project's folder,
//! another app's agents, a single agent file, or a sol saved as a file (`sol_file`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::kit::{
    agent_files, agent_files_within, agent_model, agent_policy, device_name, dot_name,
    foreign_model, read_agent, AgentFile, NO_FRONTMATTER,
};
use crate::library::LibraryKind;
use crate::model::{Dot, DotSpec, WorkspaceMode};
use crate::sol_file::{fit, is_sol_file, read_sol_file};

/// Where, under a folder the person picked, agent files are looked for: the agents folder of
/// Claude Code and of the other apps that keep agents as markdown files with a frontmatter.
pub const AGENT_FOLDERS: &[&str] = &[
    ".claude/agents",
    ".cursor/agents",
    ".codex/agents",
    ".opencode/agent",
    ".opencode/agents",
    ".github/agents",
    ".github/chatmodes",
    ".gemini/agents",
    ".factory/droids",
    "agents",
];

/// The most places one scan reads for the person, and the most files it lists of one place.
pub const MAX_PICKED_PLACES: usize = 20;
pub const MAX_PICKED_FILES: usize = 200;

/// The most markdown files of one place a scan opens to see which are agent files.
const MAX_PICKED_READ: usize = 4 * MAX_PICKED_FILES;

/// Where an agent file was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentSourceKind {
    /// `~/.claude/agents`
    User,
    /// `<workdir>/.claude/agents` of a dot's workdir.
    Project,
    /// `agents/` of an installed Claude Code plugin.
    Plugin,
    /// A folder or a file the person picked.
    Picked,
}

/// What kind of file an agent was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentFormat {
    /// A markdown file with a frontmatter, as Claude Code and other apps write them.
    Agent,
    /// A sol saved as a file by Sage.
    Sol,
}

/// One agent file as the import dialog lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedAgent {
    pub source: AgentSourceKind,
    /// The plugin's name, for a plugin agent.
    pub plugin: Option<String>,
    /// The project folder, for a project agent; the folder or file picked, for a picked one.
    pub project: Option<String>,
    pub format: AgentFormat,
    /// The file; what `import_claude_agents` takes back.
    pub path: String,
    /// The dot name it would get (before a number is added to a taken one).
    pub name: String,
    pub description: Option<String>,
    /// The `model` as the file writes it.
    pub model: Option<String>,
    /// The `tools` the file lists; `None` when it lists none (it has them all).
    pub tools: Option<Vec<String>>,
    /// What the person should know: tools left out, tools that ask.
    pub warnings: Vec<String>,
    /// A dot has this name already (ignoring case).
    pub already_imported: bool,
    /// Why the file cannot be imported; `None` when it can.
    pub error: Option<String>,
}

/// An agent that was not imported, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportFailure {
    pub path: String,
    pub reason: String,
}

/// What an import did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentImport {
    pub created: Vec<Dot>,
    pub failed: Vec<ImportFailure>,
}

/// The folders a scan reads.
#[derive(Debug, Clone, Default)]
pub struct AgentSources {
    /// `~/.claude/agents`, when the home folder is known.
    pub user: Option<PathBuf>,
    /// Each project folder (a dot's workdir) and its workspace mode.
    pub projects: Vec<(PathBuf, WorkspaceMode)>,
    /// Each installed plugin's name and folder.
    pub plugins: Vec<(String, PathBuf)>,
    /// The folders and files the person picked.
    pub picked: Vec<PathBuf>,
    /// What the Library has, by kind and name: a sol file keeps only these.
    pub library: Vec<(LibraryKind, String)>,
}

/// One file of a scan, with what is needed to make its dot.
#[derive(Debug, Clone)]
pub struct Found {
    pub listed: ScannedAgent,
    pub agent: Option<AgentFile>,
    /// The sol a sol file holds, fitted to this PC's Library.
    pub sol: Option<DotSpec>,
    /// The project folder and its mode, for a project agent.
    pub project: Option<(PathBuf, WorkspaceMode)>,
}

fn entry(
    path: &Path,
    source: AgentSourceKind,
    plugin: Option<&str>,
    project: Option<&(PathBuf, WorkspaceMode)>,
    taken: &BTreeSet<String>,
) -> Found {
    let read = read_agent(path);
    let mut listed = ScannedAgent {
        source,
        plugin: plugin.map(String::from),
        project: project.map(|(p, _)| p.to_string_lossy().into_owned()),
        format: AgentFormat::Agent,
        path: path.to_string_lossy().into_owned(),
        name: String::new(),
        description: None,
        model: None,
        tools: None,
        warnings: Vec::new(),
        already_imported: false,
        error: None,
    };
    match &read {
        Ok(agent) => {
            listed.name = dot_name(&agent.name);
            listed.description = agent.description.clone();
            listed.model = agent.model.clone();
            listed.tools = agent.tools.shown();
            listed.warnings = agent_policy(&agent.tools).1;
            listed.already_imported = taken.contains(&listed.name.to_lowercase());
        }
        Err(reason) => {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
            listed.name = dot_name(&stem.unwrap_or_default());
            listed.error = Some(reason.clone());
        }
    }
    Found {
        listed,
        agent: read.ok(),
        sol: None,
        project: project.cloned(),
    }
}

/// A file name without `.md`, and without the `.agent` or `.chatmode` some apps put before it.
fn plain_stem(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for extra in [".agent", ".chatmode"] {
        if let Some(cut) = stem.strip_suffix(extra).filter(|cut| !cut.is_empty()) {
            return cut.to_string();
        }
    }
    stem
}

/// One file of the place `place` the person picked: a sol file, or an agent file of any app.
/// The sol works in a folder of its own, never in the project the file was found in.
fn picked_entry(
    path: &Path,
    place: &Path,
    library: &[(LibraryKind, String)],
    taken: &BTreeSet<String>,
) -> Found {
    let mut listed = ScannedAgent {
        source: AgentSourceKind::Picked,
        plugin: None,
        project: Some(place.to_string_lossy().into_owned()),
        format: AgentFormat::Agent,
        path: path.to_string_lossy().into_owned(),
        name: dot_name(&plain_stem(path)),
        description: None,
        model: None,
        tools: None,
        warnings: Vec::new(),
        already_imported: false,
        error: None,
    };
    let mut agent = None;
    let mut sol = None;
    let json = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if json {
        listed.format = AgentFormat::Sol;
        match read_sol_file(path) {
            Ok(mut spec) => {
                listed.warnings = fit(&mut spec, library);
                // A name Windows keeps for a device would give a folder that cannot be used.
                if device_name(&spec.name) {
                    spec.name.push_str("-sol");
                }
                listed.name = spec.name.clone();
                listed.model = Some(spec.model.clone());
                sol = Some(spec);
            }
            Err(reason) => listed.error = Some(reason),
        }
    } else {
        match read_agent(path) {
            Ok(mut read) => {
                // A file named `x.agent.md` that gives no name is `x`.
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                if stem.as_deref() == Some(read.name.as_str()) {
                    read.name = plain_stem(path);
                }
                listed.name = dot_name(&read.name);
                listed.description = read.description.clone();
                listed.model = read.model.clone();
                listed.tools = read.tools.shown();
                listed.warnings = agent_policy(&read.tools).1;
                listed
                    .warnings
                    .extend(foreign_model(read.model.as_deref()).1);
                agent = Some(read);
            }
            Err(reason) => listed.error = Some(reason),
        }
    }
    listed.already_imported = listed.error.is_none() && taken.contains(&listed.name.to_lowercase());
    Found {
        listed,
        agent,
        sol,
        project: None,
    }
}

/// The sol files directly in `dir`, sorted.
fn sol_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|e| e.path())
        .filter(|path| is_sol_file(path))
        .collect();
    out.sort();
    out
}

/// The files a place the person picked gives. A file is itself. A folder gives the agent files
/// of each app's agents folder under it (`AGENT_FOLDERS`), or, when it has none of those, the
/// markdown files in it and one folder down (it is an agents folder itself); and the sol files
/// in it. A markdown file with no frontmatter is no agent file and is left out of a folder,
/// which may hold a README. At most `MAX_PICKED_FILES`, sol files first, and at most
/// `MAX_PICKED_READ` markdown files are opened to tell: a huge folder is never read through.
fn picked_files(place: &Path) -> Vec<PathBuf> {
    if !place.is_dir() {
        return vec![place.to_path_buf()];
    }
    let mut sols = sol_files(place);
    let mut agents: Vec<PathBuf> = Vec::new();
    for sub in AGENT_FOLDERS {
        let dir = sub
            .split('/')
            .fold(place.to_path_buf(), |p, part| p.join(part));
        let room = MAX_PICKED_READ.saturating_sub(agents.len());
        agents.extend(agent_files_within(&dir, usize::MAX, room));
        sols.extend(sol_files(&dir));
    }
    if agents.is_empty() {
        agents = agent_files_within(place, 1, MAX_PICKED_READ);
    }
    agents.retain(|path| read_agent(path) != Err(NO_FRONTMATTER.to_string()));
    sols.truncate(MAX_PICKED_FILES);
    agents.truncate(MAX_PICKED_FILES - sols.len());
    agents.extend(sols);
    agents
}

/// Every agent file of `sources`, user first, then projects, then plugins. A file found twice
/// (a project folder that is the home folder) is listed once, where it was found first.
/// `dot_names` are the names of the dots there are.
pub fn scan(sources: &AgentSources, dot_names: &[String]) -> Vec<Found> {
    let taken: BTreeSet<String> = dot_names.iter().map(|n| n.to_lowercase()).collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut add = |path: PathBuf, found: &mut dyn FnMut(&Path) -> Found| {
        let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if seen.insert(key) {
            out.push(found(&path));
        }
    };
    if let Some(dir) = &sources.user {
        for path in agent_files(dir) {
            add(path, &mut |p| {
                entry(p, AgentSourceKind::User, None, None, &taken)
            });
        }
    }
    for project in &sources.projects {
        let dir = project.0.join(".claude").join("agents");
        for path in agent_files(&dir) {
            add(path, &mut |p| {
                entry(p, AgentSourceKind::Project, None, Some(project), &taken)
            });
        }
    }
    for (name, root) in &sources.plugins {
        for path in agent_files(&root.join("agents")) {
            add(path, &mut |p| {
                entry(p, AgentSourceKind::Plugin, Some(name), None, &taken)
            });
        }
    }
    for place in sources.picked.iter().take(MAX_PICKED_PLACES) {
        for path in picked_files(place) {
            add(path, &mut |p| {
                picked_entry(p, place, &sources.library, &taken)
            });
        }
    }
    out
}

/// `name`, or `name-2`, `name-3`, … : the first not in `taken` (lower case), which it joins.
pub fn free_name(name: &str, taken: &mut BTreeSet<String>) -> String {
    let mut pick = name.to_string();
    let mut n = 2;
    while taken.contains(&pick.to_lowercase()) {
        let suffix = format!("-{n}");
        // A sol file's name may hold spaces: none is left before the number.
        let keep = name.len().min(64 - suffix.len());
        let cut = name.get(..keep).unwrap_or(name);
        pick = format!("{}{suffix}", cut.trim_end_matches(['-', ' ']));
        n += 1;
    }
    taken.insert(pick.to_lowercase());
    pick
}

/// The model of the sol an agent found in `source` becomes; `None` for the default one. An
/// agent the person picked may be another app's, on another provider's model (`foreign_model`).
pub fn spec_model(agent: &AgentFile, source: AgentSourceKind) -> Option<String> {
    match source {
        AgentSourceKind::Picked => foreign_model(agent.model.as_deref()).0,
        _ => agent_model(agent.model.as_deref()),
    }
}

/// The dot an agent becomes, named `name`, working in `workdir` with `mode`. Its model is the
/// one `spec_model` gives for where it was found, else the one of `DotSpec::new`.
pub fn agent_spec(
    agent: &AgentFile,
    source: AgentSourceKind,
    name: &str,
    workdir: &str,
    mode: WorkspaceMode,
) -> DotSpec {
    let mut spec = DotSpec::new(name, &agent.prompt, workdir);
    if let Some(model) = spec_model(agent, source) {
        spec.model = model;
    }
    spec.workspace_mode = mode;
    spec.policy = agent_policy(&agent.tools).0;
    spec
}
