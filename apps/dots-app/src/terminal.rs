//! The Code screen's terminals: a shell in a sol's folder, on a pseudo terminal, with what it
//! prints sent to the screen as events and what the person types written to it.
//!
//! A terminal runs whatever is typed into it, as the person. So it is the one place where the
//! webview can make this PC run a command of its own choosing, and the first terminal in a
//! folder is opened only after the person's yes in a native dialog (`commands::terminal_open`),
//! like every other program the app starts for the webview (`confirm.rs`). The folder is the
//! sol's, from its record; the shell is this module's, never the webview's.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};

use crate::error::CmdError;

/// The event every terminal's output and end is sent as; the payload is a [`TerminalEvent`].
pub const TERMINAL_EVENT: &str = "terminal";
/// The most terminals open at once.
pub const MAX_TERMINALS: usize = 4;
/// The most text one write takes (a large paste).
pub const MAX_WRITE_BYTES: usize = 256 * 1024;
/// The title of the question before the first terminal in a folder.
pub const TITLE: &str = "Open a terminal?";

/// The question before the first terminal in a folder.
pub fn question(dir: &Path) -> String {
    format!(
        "Sage will open a terminal in this folder:\n\n{}\n\n\
         Commands typed there run on this PC as you.",
        dir.display()
    )
}

/// What a terminal tells the screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TerminalEvent {
    /// Text the shell printed, escape sequences and all.
    Output { id: String, data: String },
    /// The shell ended; `code` is its exit code when it has one.
    Exit { id: String, code: Option<u32> },
}

struct Session {
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

/// The open terminals, and the folders the person has allowed a terminal in since the app
/// started.
#[derive(Clone, Default)]
pub struct Terminals {
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    allowed: Arc<Mutex<HashSet<PathBuf>>>,
}

/// The shell a terminal runs: Windows PowerShell, or the person's login shell.
pub fn shell() -> CommandBuilder {
    #[cfg(windows)]
    {
        let mut cmd = CommandBuilder::new("powershell.exe");
        cmd.arg("-NoLogo");
        cmd
    }
    #[cfg(not(windows))]
    {
        let program = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "/bin/sh".into());
        let mut cmd = CommandBuilder::new(program);
        cmd.arg("-l");
        cmd
    }
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols: cols.clamp(2, 500),
        rows: rows.clamp(1, 200),
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// The text in `pending` plus `chunk`, as far as it is whole: the bytes of a character cut in
/// two by a read stay in `pending` for the next one.
fn decode(pending: &mut Vec<u8>, chunk: &[u8]) -> String {
    pending.extend_from_slice(chunk);
    let whole = match std::str::from_utf8(pending) {
        Ok(_) => pending.len(),
        // Cut short at the end: the rest comes with the next read.
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        // Not UTF-8 at all: shown as it can be.
        Err(_) => pending.len(),
    };
    let text = String::from_utf8_lossy(&pending[..whole]).into_owned();
    pending.drain(..whole);
    text
}

fn failed(what: &str, e: impl std::fmt::Display) -> CmdError {
    CmdError::internal(format!("{what}: {e}"))
}

fn no_terminal(id: &str) -> CmdError {
    dots_core::Error::NotFound(format!("terminal {id} is closed")).into()
}

impl Terminals {
    /// Whether the person has allowed a terminal in `dir` since the app started.
    pub fn is_allowed(&self, dir: &Path) -> bool {
        self.allowed.lock().unwrap().contains(dir)
    }

    pub fn allow(&self, dir: &Path) {
        self.allowed.lock().unwrap().insert(dir.to_path_buf());
    }

    /// Starts the shell in `dir` and answers the terminal's id. `emit` gets what it prints,
    /// then its end.
    pub fn open(
        &self,
        dir: &Path,
        cols: u16,
        rows: u16,
        emit: impl Fn(TerminalEvent) + Send + Sync + 'static,
    ) -> Result<String, CmdError> {
        self.open_with(shell(), dir, cols, rows, emit)
    }

    /// [`Terminals::open`] with the program to run, for the tests.
    pub fn open_with(
        &self,
        mut cmd: CommandBuilder,
        dir: &Path,
        cols: u16,
        rows: u16,
        emit: impl Fn(TerminalEvent) + Send + Sync + 'static,
    ) -> Result<String, CmdError> {
        if !dir.is_dir() {
            return Err(dots_core::Error::NotFound(format!(
                "folder {} no longer exists",
                dir.display()
            ))
            .into());
        }
        if self.sessions.lock().unwrap().len() >= MAX_TERMINALS {
            return Err(CmdError::conflict(format!(
                "{MAX_TERMINALS} terminals are open already. Close one first."
            )));
        }
        let pair = native_pty_system()
            .openpty(size(cols, rows))
            .map_err(|e| failed("could not open a terminal", e))?;
        cmd.cwd(dir);
        cmd.env("TERM", "xterm-256color");
        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| failed("could not start the shell", e))?;
        // Only the shell holds its end now, so its exit ends the reads.
        drop(pair.slave);
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| failed("could not read the terminal", e))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| failed("could not write to the terminal", e))?;
        let id = dots_core::util::new_id();
        self.sessions.lock().unwrap().insert(
            id.clone(),
            Session {
                writer,
                master: pair.master,
                killer: child.clone_killer(),
            },
        );

        let emit = Arc::new(emit);
        let (out, out_id) = (emit.clone(), id.clone());
        let reading = std::thread::spawn(move || {
            let mut pending = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let data = decode(&mut pending, &buf[..n]);
                        if !data.is_empty() {
                            out(TerminalEvent::Output {
                                id: out_id.clone(),
                                data,
                            });
                        }
                    }
                }
            }
        });
        let (sessions, end_id) = (self.sessions.clone(), id.clone());
        std::thread::spawn(move || {
            let code = child.wait().ok().map(|status| status.exit_code());
            // Dropping the terminal closes it, which ends a read still waiting (Windows).
            drop(sessions.lock().unwrap().remove(&end_id));
            let _ = reading.join();
            emit(TerminalEvent::Exit { id: end_id, code });
        });
        Ok(id)
    }

    /// Writes what the person typed or pasted to the shell.
    pub fn write(&self, id: &str, data: &str) -> Result<(), CmdError> {
        if data.len() > MAX_WRITE_BYTES {
            return Err(CmdError::invalid("that is too much text to paste at once"));
        }
        let mut sessions = self.sessions.lock().unwrap();
        let session = sessions.get_mut(id).ok_or_else(|| no_terminal(id))?;
        session
            .writer
            .write_all(data.as_bytes())
            .and_then(|()| session.writer.flush())
            .map_err(|e| failed("could not write to the terminal", e))
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), CmdError> {
        let sessions = self.sessions.lock().unwrap();
        let session = sessions.get(id).ok_or_else(|| no_terminal(id))?;
        session
            .master
            .resize(size(cols, rows))
            .map_err(|e| failed("could not resize the terminal", e))
    }

    /// Ends the shell and forgets the terminal. A terminal already closed is not an error.
    pub fn close(&self, id: &str) {
        let session = self.sessions.lock().unwrap().remove(id);
        if let Some(mut session) = session {
            let _ = session.killer.kill();
        }
    }

    /// How many terminals are open.
    pub fn count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::error::CmdErrorKind;

    /// A shell that reads commands and has no profile to print.
    fn plain_shell() -> CommandBuilder {
        #[cfg(windows)]
        {
            let mut cmd = CommandBuilder::new("cmd.exe");
            cmd.arg("/Q");
            cmd
        }
        #[cfg(not(windows))]
        {
            CommandBuilder::new("/bin/sh")
        }
    }

    /// A terminal with `plain_shell` in a temporary folder, and the events it sends.
    fn start(terminals: &Terminals) -> (tempfile::TempDir, String, mpsc::Receiver<TerminalEvent>) {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let screen = terminals.clone();
        let id = terminals
            .open_with(plain_shell(), dir.path(), 80, 24, move |event| {
                // Windows asks the screen where its cursor is and waits for the answer, which
                // xterm.js gives in the app. Here the test is the screen.
                if let TerminalEvent::Output { id, data } = &event {
                    if data.contains("[6n") {
                        let _ = screen.write(id, "[1;1R");
                    }
                }
                let _ = tx.lock().unwrap().send(event);
            })
            .unwrap();
        (dir, id, rx)
    }

    /// Everything printed until `wanted` shows up in it.
    fn read_until(rx: &mpsc::Receiver<TerminalEvent>, wanted: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut seen = String::new();
        while !seen.contains(wanted) {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(TerminalEvent::Output { data, .. }) => seen.push_str(&data),
                Ok(TerminalEvent::Exit { .. }) => panic!("the shell ended; it printed: {seen}"),
                Err(_) => panic!("no {wanted:?} in what the shell printed: {seen}"),
            }
        }
        seen
    }

    #[test]
    fn what_is_typed_runs_in_the_folder_and_what_it_prints_comes_back() {
        let terminals = Terminals::default();
        let (dir, id, rx) = start(&terminals);
        std::fs::write(dir.path().join("marker-file.txt"), "x").unwrap();
        // The answer is not in what was typed, so an echo of the keys does not pass for it.
        let (sum, list) = if cfg!(windows) {
            ("set /a 6*7\r\n", "dir /b\r\n")
        } else {
            ("echo $((6*7))\n", "ls\n")
        };
        terminals.write(&id, sum).unwrap();
        read_until(&rx, "42");
        terminals.write(&id, list).unwrap();
        read_until(&rx, "marker-file.txt");
        terminals.resize(&id, 120, 40).unwrap();
        terminals.close(&id);
    }

    #[test]
    fn the_end_of_the_shell_is_told_with_its_exit_code_and_the_terminal_is_forgotten() {
        let terminals = Terminals::default();
        let (_dir, id, rx) = start(&terminals);
        assert_eq!(terminals.count(), 1);
        terminals
            .write(
                &id,
                if cfg!(windows) {
                    "exit 3\r\n"
                } else {
                    "exit 3\n"
                },
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let code = loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(TerminalEvent::Exit { id: ended, code }) => {
                    assert_eq!(ended, id);
                    break code;
                }
                Ok(_) => {}
                Err(_) => panic!("the shell did not end"),
            }
        };
        assert_eq!(code, Some(3));
        assert_eq!(terminals.count(), 0);
        assert_eq!(
            terminals.write(&id, "x").unwrap_err().kind,
            CmdErrorKind::NotFound
        );
        assert_eq!(
            terminals.resize(&id, 80, 24).unwrap_err().kind,
            CmdErrorKind::NotFound
        );
        // Closing it again is not an error.
        terminals.close(&id);
    }

    #[test]
    fn only_so_many_terminals_are_open_at_once_and_closing_one_makes_room() {
        let terminals = Terminals::default();
        let open: Vec<_> = (0..MAX_TERMINALS).map(|_| start(&terminals)).collect();
        let dir = tempfile::tempdir().unwrap();
        let refused = terminals
            .open_with(plain_shell(), dir.path(), 80, 24, |_| {})
            .unwrap_err();
        assert_eq!(refused.kind, CmdErrorKind::Conflict);
        terminals.close(&open[0].1);
        let again = terminals
            .open_with(plain_shell(), dir.path(), 80, 24, |_| {})
            .unwrap();
        terminals.close(&again);
        for (_, id, _) in &open {
            terminals.close(id);
        }
    }

    #[test]
    fn a_folder_that_is_gone_and_too_large_a_paste_are_refused() {
        let terminals = Terminals::default();
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let refused = terminals
            .open_with(plain_shell(), &gone, 80, 24, |_| {})
            .unwrap_err();
        assert_eq!(refused.kind, CmdErrorKind::NotFound);
        assert_eq!(terminals.count(), 0);

        let (_dir, id, _rx) = start(&terminals);
        let paste = "a".repeat(MAX_WRITE_BYTES + 1);
        assert_eq!(
            terminals.write(&id, &paste).unwrap_err().kind,
            CmdErrorKind::Invalid
        );
        terminals.close(&id);
    }

    #[test]
    fn a_folder_is_allowed_once_the_person_said_yes() {
        let terminals = Terminals::default();
        let dir = Path::new("C:/work/app");
        assert!(!terminals.is_allowed(dir));
        terminals.allow(dir);
        assert!(terminals.is_allowed(dir));
        assert!(!terminals.is_allowed(Path::new("C:/work/other")));
        assert!(question(dir).contains("C:/work/app"));
    }

    #[test]
    fn a_character_cut_in_two_by_a_read_is_put_together_again() {
        let mut pending = Vec::new();
        let bytes = "aé€b".as_bytes();
        // Cut inside the two bytes of "é", then inside the three of "€".
        assert_eq!(decode(&mut pending, &bytes[..2]), "a");
        assert_eq!(decode(&mut pending, &bytes[2..4]), "é");
        assert_eq!(decode(&mut pending, &bytes[4..]), "€b");
        assert!(pending.is_empty());
        // Bytes that are no text at all are shown, not kept back for ever.
        assert_eq!(decode(&mut pending, &[b'x', 0xFF, b'y']), "x\u{FFFD}y");
        assert!(pending.is_empty());
    }
}
