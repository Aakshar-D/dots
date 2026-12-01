//! Test language server for dots-core tests: `fake-lsp [args...]`.
//!
//! It speaks the framing of the Language Server Protocol on stdin and stdout and nothing of
//! the protocol itself. Each message it reads is answered with one message,
//! `{"echo": <the message>, "cwd": <its folder>, "args": [<its arguments>]}`. A message whose
//! `method` is `exit` ends it; one whose `method` is `garbage` makes it print a line that is no
//! message. It ends when its stdin does.

use std::io::{BufReader, Write};

use dots_core::code_lsp::{frame, read_frame};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cwd = std::env::current_dir()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut input = BufReader::new(std::io::stdin().lock());
    let mut output = std::io::stdout().lock();
    while let Ok(Some(message)) = read_frame(&mut input) {
        let value: serde_json::Value =
            serde_json::from_str(&message).unwrap_or(serde_json::Value::String(message));
        match value.get("method").and_then(|m| m.as_str()) {
            Some("exit") => return,
            Some("garbage") => {
                let _ = output.write_all(b"this is no message\r\n\r\n");
                let _ = output.flush();
                continue;
            }
            _ => {}
        }
        let answer = serde_json::json!({ "echo": value, "cwd": cwd, "args": args });
        if output.write_all(&frame(&answer.to_string())).is_err() || output.flush().is_err() {
            return;
        }
    }
}
