//! Language servers for the Code screen: the programs that give an editor its completions,
//! its problems and its "go to definition" (rust-analyzer and the like).
//!
//! The screen talks to a server in the Language Server Protocol; this module only carries the
//! messages. It starts one of a fixed list of servers, found on this PC, in the sol's folder,
//! frames what the screen sends and unframes what the server answers.
//!
//! A language server reads the project and may build or run parts of it (rust-analyzer runs
//! build scripts, as `cargo check` does). So the app asks in a native dialog before the first
//! start of a server in a folder (`commands::lsp_start`), and the screen can start no program
//! that is not on the list here.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// The most servers running at once.
pub const MAX_SERVERS: usize = 4;
/// The longest message taken from the screen or from a server.
pub const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;

/// A language server the Code screen can use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerKind {
    pub id: &'static str,
    /// What the screen calls it.
    pub name: &'static str,
    /// The program, as it is named on `PATH` (without `.exe` or `.cmd`).
    pub program: &'static str,
    pub args: &'static [&'static str],
    /// The screen's names of the languages it serves (`ui/src/screens/code/languages.ts`).
    pub languages: &'static [&'static str],
}

/// Every server the screen can start. A program not named here is never run.
pub const SERVERS: &[ServerKind] = &[
    ServerKind {
        id: "rust",
        name: "rust-analyzer",
        program: "rust-analyzer",
        args: &[],
        languages: &["rust"],
    },
    ServerKind {
        id: "typescript",
        name: "TypeScript language server",
        program: "typescript-language-server",
        args: &["--stdio"],
        languages: &["javascript", "typescript", "tsx"],
    },
    ServerKind {
        id: "python",
        name: "Pyright",
        program: "pyright-langserver",
        args: &["--stdio"],
        languages: &["python"],
    },
    ServerKind {
        id: "go",
        name: "gopls",
        program: "gopls",
        args: &[],
        languages: &["go"],
    },
];

/// A server as the screen lists it: whether its program is on this PC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerInfo {
    pub id: String,
    pub name: String,
    pub languages: Vec<String>,
    pub found: bool,
}

/// What a server tells the screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LspEvent {
    /// One message of the server, as the JSON it sent.
    Message { id: String, message: String },
    /// The server ended.
    Exit { id: String },
}

/// The file `program` in the first of `dirs` that has it: with `.exe`, `.cmd` or `.bat` on
/// Windows, by its plain name elsewhere.
pub fn find_in(program: &str, dirs: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let names: Vec<String> = if cfg!(windows) {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|ext| format!("{program}.{ext}"))
            .collect()
    } else {
        vec![program.to_string()]
    };
    dirs.into_iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| path.is_file())
}

/// Where programs are looked for: `PATH`, then the folders where the usual installers put
/// them, which an app started from the Dock or the Start menu does not always have on `PATH`.
fn program_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|h| !h.as_os_str().is_empty());
    if let Some(home) = home {
        for sub in [
            ".cargo/bin",
            "go/bin",
            ".local/bin",
            ".npm-global/bin",
            ".bun/bin",
        ] {
            dirs.push(home.join(sub));
        }
    }
    if cfg!(target_os = "macos") {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
    }
    dirs
}

fn kind(id: &str) -> Result<&'static ServerKind> {
    SERVERS
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| Error::NotFound(format!("no language server named {id}")))
}

/// Every server, with whether its program is on this PC.
pub fn servers() -> Vec<ServerInfo> {
    let dirs = program_dirs();
    SERVERS
        .iter()
        .map(|s| ServerInfo {
            id: s.id.to_string(),
            name: s.name.to_string(),
            languages: s.languages.iter().map(|l| l.to_string()).collect(),
            found: find_in(s.program, dirs.iter().cloned()).is_some(),
        })
        .collect()
}

/// A message as the protocol sends it: its length in a header, a blank line, the JSON.
pub fn frame(message: &str) -> Vec<u8> {
    let mut bytes = format!("Content-Length: {}\r\n\r\n", message.len()).into_bytes();
    bytes.extend_from_slice(message.as_bytes());
    bytes
}

/// The next message from `reader`: `None` at its end. A header other than the length is
/// skipped; a message with no length, or one over [`MAX_MESSAGE_BYTES`], is an error.
pub fn read_frame(reader: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let bad = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_string());
    let mut length: Option<usize> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = Some(
                    value
                        .trim()
                        .parse()
                        .map_err(|_| bad("a length that is no number"))?,
                );
            }
        }
    }
    let length = length.ok_or_else(|| bad("a message without its length"))?;
    if length > MAX_MESSAGE_BYTES {
        return Err(bad("a message that is too long"));
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    Ok(Some(String::from_utf8_lossy(&body).into_owned()))
}

struct Session {
    stdin: ChildStdin,
    child: Child,
}

/// The running servers, and the folders the person has allowed each one in since the app
/// started.
#[derive(Clone, Default)]
pub struct LspServers {
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    allowed: Arc<Mutex<HashSet<(PathBuf, String)>>>,
}

impl LspServers {
    /// Whether the person has allowed the server `id` in `dir` since the app started.
    pub fn is_allowed(&self, dir: &Path, id: &str) -> bool {
        let key = (dir.to_path_buf(), id.to_string());
        self.allowed.lock().unwrap().contains(&key)
    }

    pub fn allow(&self, dir: &Path, id: &str) {
        let key = (dir.to_path_buf(), id.to_string());
        self.allowed.lock().unwrap().insert(key);
    }

    /// The program of the server `id` on this PC, and what the screen calls the server.
    pub fn program(id: &str) -> Result<(PathBuf, &'static ServerKind)> {
        let kind = kind(id)?;
        let program = find_in(kind.program, program_dirs()).ok_or_else(|| {
            Error::NotFound(format!(
                "{} is not installed on this PC ({} was not found)",
                kind.name, kind.program
            ))
        })?;
        Ok((program, kind))
    }

    /// Starts the server `id` in `dir` and answers its session's id. `emit` gets each of its
    /// messages, then its end.
    pub fn start(
        &self,
        id: &str,
        dir: &Path,
        emit: impl Fn(LspEvent) + Send + Sync + 'static,
    ) -> Result<String> {
        let (program, kind) = Self::program(id)?;
        self.start_with(&program, kind.args, dir, emit)
    }

    /// [`LspServers::start`] with the program to run, for the tests.
    pub fn start_with(
        &self,
        program: &Path,
        args: &[&str],
        dir: &Path,
        emit: impl Fn(LspEvent) + Send + Sync + 'static,
    ) -> Result<String> {
        if !dir.is_dir() {
            return Err(Error::NotFound(format!(
                "folder {} no longer exists",
                dir.display()
            )));
        }
        if self.sessions.lock().unwrap().len() >= MAX_SERVERS {
            return Err(Error::Conflict(format!(
                "{MAX_SERVERS} language servers are running already"
            )));
        }
        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(crate::proc::CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| Error::Other(format!("could not start {}: {e}", program.display())))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(Error::Other("the language server has no pipes".into()));
        };
        let id = crate::util::new_id();
        self.sessions
            .lock()
            .unwrap()
            .insert(id.clone(), Session { stdin, child });

        let (sessions, session_id) = (self.sessions.clone(), id.clone());
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            // Until the server ends, closes its output, or sends what is no message.
            while let Ok(Some(message)) = read_frame(&mut reader) {
                emit(LspEvent::Message {
                    id: session_id.clone(),
                    message,
                });
            }
            let ended = sessions.lock().unwrap().remove(&session_id);
            if let Some(mut session) = ended {
                let _ = session.child.kill();
                let _ = session.child.wait();
            }
            emit(LspEvent::Exit { id: session_id });
        });
        Ok(id)
    }

    /// Sends one message, the JSON alone, to the server.
    pub fn send(&self, id: &str, message: &str) -> Result<()> {
        if message.len() > MAX_MESSAGE_BYTES {
            return Err(Error::Invalid("that message is too long".into()));
        }
        let mut sessions = self.sessions.lock().unwrap();
        let session = sessions
            .get_mut(id)
            .ok_or_else(|| Error::NotFound(format!("language server {id} has ended")))?;
        session
            .stdin
            .write_all(&frame(message))
            .and_then(|()| session.stdin.flush())
            .map_err(|e| Error::Other(format!("could not write to the language server: {e}")))
    }

    /// Ends a server. One that has ended already is not an error.
    pub fn stop(&self, id: &str) {
        let session = self.sessions.lock().unwrap().remove(id);
        if let Some(mut session) = session {
            let _ = session.child.kill();
            let _ = session.child.wait();
        }
    }

    /// How many servers are running.
    pub fn count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }
}
