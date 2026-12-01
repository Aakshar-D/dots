//! The Code screen's language servers: finding the program, the framing of the messages, and
//! a server started in the sol's folder, talked to and ended.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;

use dots_core::code_lsp::{
    find_in, frame, read_frame, servers, LspEvent, LspServers, MAX_SERVERS, SERVERS,
};
use dots_core::Error;

const FAKE: &str = env!("CARGO_BIN_EXE_fake-lsp");

#[test]
fn a_message_is_framed_with_its_length_in_bytes_and_read_back() {
    let message = r#"{"jsonrpc":"2.0","method":"héllo"}"#;
    let framed = frame(message);
    assert!(framed.starts_with(format!("Content-Length: {}\r\n\r\n", message.len()).as_bytes()));
    // Two messages in a row, the second after a header that is not the length.
    let mut both = framed.clone();
    both.extend_from_slice(
        b"Content-Type: application/vscode-jsonrpc\r\ncontent-length: 2\r\n\r\n{}",
    );
    let mut reader = Cursor::new(both);
    assert_eq!(read_frame(&mut reader).unwrap().as_deref(), Some(message));
    assert_eq!(read_frame(&mut reader).unwrap().as_deref(), Some("{}"));
    assert_eq!(read_frame(&mut reader).unwrap(), None);
}

#[test]
fn what_is_no_message_is_an_error_not_a_message() {
    for bad in [
        "no header at all\r\n\r\n{}",
        "Content-Length: many\r\n\r\n{}",
        "Content-Length: 99999999999\r\n\r\n{}",
        // Shorter than it says.
        "Content-Length: 10\r\n\r\n{}",
    ] {
        assert!(
            read_frame(&mut Cursor::new(bad.as_bytes())).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn a_program_is_found_in_the_first_folder_that_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let name = if cfg!(windows) { "gopls.cmd" } else { "gopls" };
    std::fs::write(b.join(name), "").unwrap();
    assert_eq!(find_in("gopls", [a.clone(), b.clone()]), Some(b.join(name)));
    std::fs::write(a.join(name), "").unwrap();
    assert_eq!(find_in("gopls", [a.clone(), b.clone()]), Some(a.join(name)));
    assert_eq!(find_in("rust-analyzer", [a, b]), None);
    // A folder of that name is no program.
    let c = dir.path().join("c");
    std::fs::create_dir_all(c.join(name)).unwrap();
    assert_eq!(find_in("gopls", [c]), None);
}

#[test]
fn the_list_of_servers_names_each_once_with_its_languages() {
    let listed = servers();
    assert_eq!(listed.len(), SERVERS.len());
    let ids: Vec<&str> = listed.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["rust", "typescript", "python", "go"]);
    // No language is served by two servers: the screen picks by language.
    let mut languages: Vec<&str> = SERVERS
        .iter()
        .flat_map(|s| s.languages.iter().copied())
        .collect();
    let all = languages.len();
    languages.sort();
    languages.dedup();
    assert_eq!(languages.len(), all);
    assert!(matches!(
        LspServers::program("cobol"),
        Err(Error::NotFound(_))
    ));
}

/// The fake server in a temporary folder, and what it sends.
fn start(servers: &LspServers) -> (tempfile::TempDir, String, mpsc::Receiver<LspEvent>) {
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let id = servers
        .start_with(Path::new(FAKE), &["--stdio"], dir.path(), move |event| {
            let _ = tx.lock().unwrap().send(event);
        })
        .unwrap();
    (dir, id, rx)
}

fn next(rx: &mpsc::Receiver<LspEvent>) -> LspEvent {
    rx.recv_timeout(Duration::from_secs(30))
        .expect("the server sent nothing")
}

#[test]
fn a_server_runs_in_the_folder_with_its_arguments_and_answers_each_message() {
    let servers = LspServers::default();
    let (dir, id, rx) = start(&servers);
    assert_eq!(servers.count(), 1);
    servers
        .send(&id, r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#)
        .unwrap();
    let LspEvent::Message { id: from, message } = next(&rx) else {
        panic!("expected a message");
    };
    assert_eq!(from, id);
    let answer: serde_json::Value = serde_json::from_str(&message).unwrap();
    assert_eq!(answer["echo"]["method"], "initialize");
    assert_eq!(answer["args"], serde_json::json!(["--stdio"]));
    let cwd = PathBuf::from(answer["cwd"].as_str().unwrap());
    assert_eq!(
        std::fs::canonicalize(cwd).unwrap(),
        std::fs::canonicalize(dir.path()).unwrap()
    );
    // A second message gets its own answer.
    servers.send(&id, r#"{"n":2}"#).unwrap();
    let LspEvent::Message { message, .. } = next(&rx) else {
        panic!("expected a message");
    };
    assert!(message.contains(r#""n":2"#), "{message}");
    servers.stop(&id);
}

#[test]
fn the_end_of_a_server_is_told_and_it_is_forgotten() {
    let servers = LspServers::default();
    let (_dir, id, rx) = start(&servers);
    servers.send(&id, r#"{"method":"exit"}"#).unwrap();
    assert_eq!(next(&rx), LspEvent::Exit { id: id.clone() });
    assert_eq!(servers.count(), 0);
    assert!(matches!(servers.send(&id, "{}"), Err(Error::NotFound(_))));
    // Stopping it again is not an error.
    servers.stop(&id);

    // Stopped by the screen: it ends too, and says so.
    let (_dir, id, rx) = start(&servers);
    servers.stop(&id);
    assert_eq!(next(&rx), LspEvent::Exit { id });
    assert_eq!(servers.count(), 0);
}

#[test]
fn a_server_that_sends_what_is_no_message_is_ended() {
    let servers = LspServers::default();
    let (_dir, id, rx) = start(&servers);
    servers.send(&id, r#"{"method":"garbage"}"#).unwrap();
    assert_eq!(next(&rx), LspEvent::Exit { id });
    assert_eq!(servers.count(), 0);
}

#[test]
fn only_so_many_servers_run_at_once_and_a_gone_folder_starts_none() {
    let servers = LspServers::default();
    let running: Vec<_> = (0..MAX_SERVERS).map(|_| start(&servers)).collect();
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        servers.start_with(Path::new(FAKE), &[], dir.path(), |_| {}),
        Err(Error::Conflict(_))
    ));
    for (_, id, _) in &running {
        servers.stop(id);
    }
    assert!(matches!(
        servers.start_with(Path::new(FAKE), &[], &dir.path().join("gone"), |_| {}),
        Err(Error::NotFound(_))
    ));
    assert_eq!(servers.count(), 0);
}

#[test]
fn a_server_is_allowed_per_folder_once_the_person_said_yes() {
    let servers = LspServers::default();
    let (app, blog) = (Path::new("C:/work/app"), Path::new("C:/work/blog"));
    assert!(!servers.is_allowed(app, "rust"));
    servers.allow(app, "rust");
    assert!(servers.is_allowed(app, "rust"));
    // Another server in that folder, or that server in another folder, is asked about again.
    assert!(!servers.is_allowed(app, "python"));
    assert!(!servers.is_allowed(blog, "rust"));
}

/// With a real rust-analyzer on this PC: it answers the greeting through this carrier. Not run
/// by default, since the machines that run the tests need not have it:
/// `cargo test -p dots-core --test code_lsp_test -- --ignored`.
#[test]
#[ignore = "needs rust-analyzer installed"]
fn a_real_rust_analyzer_answers_the_greeting() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("src/main.rs"), "fn main() {}\n").unwrap();
    let servers = LspServers::default();
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let id = servers
        .start("rust", dir.path(), move |event| {
            let _ = tx.lock().unwrap().send(event);
        })
        .unwrap();
    let hello = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "processId": null, "rootUri": null, "capabilities": {} },
    });
    servers.send(&id, &hello.to_string()).unwrap();
    let answer = loop {
        match rx.recv_timeout(Duration::from_secs(60)).expect("no answer") {
            LspEvent::Message { message, .. } => {
                let value: serde_json::Value = serde_json::from_str(&message).unwrap();
                if value["id"] == 1 {
                    break value;
                }
            }
            LspEvent::Exit { .. } => panic!("rust-analyzer ended"),
        }
    };
    assert!(answer["result"]["capabilities"].is_object(), "{answer}");
    servers.stop(&id);
}
