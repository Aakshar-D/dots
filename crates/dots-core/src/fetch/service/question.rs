//! What a yes would do, read from the offer alone: the names to add, the warnings by group, the
//! command line of each stdio server and where each http server sends what it reads. Nothing
//! is written, started or asked of anyone.

use std::path::Path;

use serde::Serialize;

use super::{Offer, Pick};
use crate::fetch::found::{Found, FoundKind, ServerFiles};
use crate::fetch::{show, GROUPS, NAME_SHOWN, TEXT_SHOWN};
use crate::kit::plugin::read_plugin;
use crate::library::{http_origin, LibraryKind, McpServerConfig};
use crate::vault::literals::hidden;

/// Where the copy's folder stands in what a person reads.
const ROOT: &str = "${CLAUDE_PLUGIN_ROOT}";

/// An http server and what it sends: the variables it reads, to the origin its address reaches.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Sends {
    pub server: String,
    pub variables: Vec<String>,
    pub origin: String,
}

/// The names of the env keys and headers of a server whose values the Library moves into
/// Personal when the server is added; the values are never shown.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Fixed {
    pub server: String,
    pub names: Vec<String>,
}

/// A group of the report and the number of its warnings.
#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
pub struct GroupCount {
    pub group: String,
    pub count: usize,
}

/// A stdio server and its command line: the command, then each argument.
#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
pub struct CommandLine {
    pub server: String,
    pub line: Vec<String>,
}

/// What a person is asked before the yes.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct AddQuestion {
    pub source: String,
    pub commit: String,
    /// The picked names with their kind: `plugin house-tools`, `MCP server one`.
    pub adds: Vec<String>,
    /// The report's warnings by group, in `GROUPS` order, zeros left out.
    pub warnings: Vec<GroupCount>,
    /// Each stdio server, a picked plugin's included: its name and its command line as it will
    /// be stored, with the copy's folder shown as `${CLAUDE_PLUGIN_ROOT}`.
    pub commands: Vec<CommandLine>,
    /// Each http server, a picked plugin's included.
    pub sends: Vec<Sends>,
    /// Each server (a picked plugin's included) with env keys or headers that are fixed text,
    /// sorted by name; a server with none is left out.
    pub fixed: Vec<Fixed>,
}

/// The names in `config`'s env or headers whose values the Library will move into Personal
/// when the server is added (its own `hidden` test: a secret-looking key and a value that reads
/// no variable), with `root` shown as `${CLAUDE_PLUGIN_ROOT}` first, which is a reference. The
/// report's wider test of what is shown as "a fixed value" is about what a person sees there,
/// not about what is moved.
fn fixed_names(config: &McpServerConfig, root: &str) -> Vec<String> {
    let (McpServerConfig::Stdio { env: map, .. } | McpServerConfig::Http { headers: map, .. }) =
        config;
    map.iter()
        .filter(|(name, value)| hidden(name, &rooted(value, root)))
        .map(|(name, _)| show(name, NAME_SHOWN))
        .collect()
}

/// Where `config` sends what it reads: the variable names it holds and the origin of its
/// address (`scheme://host[:port]`). An address that is only known once its variables are read
/// says so. `None` for a stdio server. Names and the origin are shown as a repository's text
/// is: escaped and cut.
pub(super) fn send_of(server: &str, config: &McpServerConfig) -> Option<Sends> {
    let McpServerConfig::Http { url, .. } = config else {
        return None;
    };
    let origin = match http_origin(url, &|_| None) {
        Ok(origin) => show(&origin.ascii, TEXT_SHOWN),
        Err(_) => "an address its variables decide".to_string(),
    };
    Some(Sends {
        server: show(server, NAME_SHOWN),
        variables: config
            .variables()
            .iter()
            .map(|v| show(v, NAME_SHOWN))
            .collect(),
        origin,
    })
}

/// `text` with the folder `root` shown as `${CLAUDE_PLUGIN_ROOT}`.
fn rooted(text: &str, root: &str) -> String {
    text.replace(root, ROOT)
}

/// The command line of a stdio server, `root` shown as `${CLAUDE_PLUGIN_ROOT}`, each part shown
/// as a repository's text is: escaped and cut.
fn command_line(config: &McpServerConfig, root: &str) -> Option<Vec<String>> {
    match config {
        McpServerConfig::Stdio { command, args, .. } => Some(
            std::iter::once(command)
                .chain(args.iter())
                .map(|part| show(&rooted(part, root), TEXT_SHOWN))
                .collect(),
        ),
        McpServerConfig::Http { .. } => None,
    }
}

/// The servers `pick` of `found` would add, as (name, config, folder shown as the root).
/// `files` are the server files of the offer's holding folder.
fn servers_of(
    offer: &Offer,
    files: &ServerFiles,
    pick: &Pick,
    found: &Found,
) -> Vec<(String, McpServerConfig, String)> {
    match found.kind {
        FoundKind::Server => match files.config(&found.key, Path::new(ROOT)) {
            Ok(config) => vec![(pick.name.clone(), config, ROOT.to_string())],
            Err(_) => Vec::new(),
        },
        FoundKind::Plugin => {
            let dir = found
                .folder
                .split('/')
                .filter(|part| !part.is_empty())
                .fold(offer.holding.clone(), |dir, part| dir.join(part));
            let Ok(info) = read_plugin(&dir) else {
                return Vec::new();
            };
            let root = dir.to_string_lossy().into_owned();
            info.server_items(&pick.name)
                .into_iter()
                .map(|(name, config)| (name, config, root.clone()))
                .collect()
        }
    }
}

/// The question for `picks` of `offer`. A pick that is not part of the offer is left out.
pub(super) fn build(offer: &Offer, picks: &[Pick]) -> AddQuestion {
    let mut adds = Vec::new();
    let mut commands = Vec::new();
    let mut sends = Vec::new();
    let mut fixed = Vec::new();
    let files = ServerFiles::new(&offer.holding);
    for pick in picks {
        let Some(found) = offer.findings.found.iter().find(|f| f.key == pick.key) else {
            continue;
        };
        let kind = match found.kind {
            FoundKind::Plugin => LibraryKind::Plugin,
            FoundKind::Server => LibraryKind::McpServer,
        };
        adds.push(format!("{} {}", kind.label(), show(&pick.name, NAME_SHOWN)));
        for (name, config, root) in servers_of(offer, &files, pick, found) {
            let names = fixed_names(&config, &root);
            if !names.is_empty() {
                fixed.push(Fixed {
                    server: show(&name, NAME_SHOWN),
                    names,
                });
            }
            if let Some(line) = command_line(&config, &root) {
                commands.push(CommandLine {
                    server: show(&name, NAME_SHOWN),
                    line,
                });
            } else if let Some(send) = send_of(&name, &config) {
                sends.push(send);
            }
        }
    }
    let warnings = GROUPS
        .iter()
        .filter_map(|group| {
            let count = offer
                .report
                .warnings
                .iter()
                .filter(|w| w.group == *group)
                .count();
            (count > 0).then(|| GroupCount {
                group: group.to_string(),
                count,
            })
        })
        .collect();
    AddQuestion {
        source: offer.source.clone(),
        commit: offer.commit.clone(),
        adds,
        warnings,
        commands,
        sends,
        fixed,
    }
}
