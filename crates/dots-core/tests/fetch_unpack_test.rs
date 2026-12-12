mod common;

use std::path::Path;

use common::fake_github::{tar_gz, tar_gz_commented, tar_gz_empty, Entry};
use dots_core::fetch::unpack::{name_problem, sweep_incoming, unpack, Limits, Unpacked};
use dots_core::fetch::{excerpt, Finding};
use dots_core::Error;

const SHA: &str = "1a2b3c4d5e6f1a2b3c4d5e6f1a2b3c4d5e6f1a2b";

/// Unpacks `bytes` into an empty `to` inside a fresh temp folder; `to` is returned with it.
fn run(
    bytes: &[u8],
    folder: &str,
    limits: &Limits,
) -> (
    tempfile::TempDir,
    std::path::PathBuf,
    Result<Unpacked, Error>,
) {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("a.tar.gz");
    std::fs::write(&archive, bytes).unwrap();
    let to = dir.path().join("to");
    std::fs::create_dir(&to).unwrap();
    let result = unpack(&archive, SHA, folder, &to, limits);
    (dir, to, result)
}

fn rules(unpacked: &Unpacked) -> Vec<(&str, &str)> {
    unpacked
        .blocks
        .iter()
        .map(|b| (b.rule.as_str(), b.path.as_str()))
        .collect()
}

fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).unwrap().next().is_none()
}

fn message(result: Result<Unpacked, Error>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(Error::Other(m)) | Err(Error::NotFound(m)) | Err(Error::Invalid(m)) => m,
        Err(other) => other.to_string(),
    }
}

#[test]
fn files_and_folders_land_without_the_first_part() {
    let bytes = tar_gz(
        SHA,
        &[
            Entry::Dir("skills"),
            Entry::Dir("skills/a"),
            Entry::File("skills/a/SKILL.md", b"hello"),
            Entry::File("README.md", b"top"),
        ],
    );
    let (_dir, to, result) = run(&bytes, "", &Limits::default());
    let unpacked = result.unwrap();
    assert_eq!(
        std::fs::read(to.join("skills/a/SKILL.md")).unwrap(),
        b"hello"
    );
    assert_eq!(std::fs::read(to.join("README.md")).unwrap(), b"top");
    assert!(unpacked.blocks.is_empty());
    assert_eq!(unpacked.files, 2);
    assert_eq!(unpacked.bytes, 8);
}

#[test]
fn only_the_linked_folder_is_written() {
    let bytes = tar_gz(
        SHA,
        &[
            Entry::Dir("plugins"),
            Entry::Dir("plugins/a"),
            Entry::File("plugins/a/SKILL.md", b"in"),
            Entry::File("plugins/ab/SKILL.md", b"sibling with the same start"),
            Entry::Dir("docs"),
            Entry::File("docs/x.md", b"out"),
        ],
    );
    let (dir, to, result) = run(&bytes, "plugins/a", &Limits::default());
    let unpacked = result.unwrap();
    assert_eq!(std::fs::read(to.join("SKILL.md")).unwrap(), b"in");
    assert_eq!(std::fs::read_dir(&to).unwrap().count(), 1);
    // Nothing beside `to`, in the holding folder, but the archive and `to`.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    assert_eq!(unpacked.files, 1);
    assert_eq!(unpacked.bytes, 2);
}

#[test]
fn the_folder_is_compared_by_exact_parts() {
    let bytes = tar_gz(SHA, &[Entry::File("Plugins/a/x.md", b"x")]);
    let (_dir, to, result) = run(&bytes, "plugins/a", &Limits::default());
    assert_eq!(
        message(result),
        "This folder is not in the repository at 1a2b3c4."
    );
    assert!(is_empty(&to));
}

#[test]
fn a_link_outside_the_folder_blocks_nothing() {
    let bytes = tar_gz(
        SHA,
        &[
            Entry::Dir("plugins/a"),
            Entry::File("plugins/a/SKILL.md", b"in"),
            Entry::Dir("docs"),
            Entry::Symlink("docs/link", "/etc/passwd"),
            Entry::Hardlink("docs/hard", "plugins/a/SKILL.md"),
            Entry::Fifo("docs/pipe"),
            Entry::File("docs/NUL.txt", b"x"),
        ],
    );
    let (_dir, to, result) = run(&bytes, "plugins/a", &Limits::default());
    let unpacked = result.unwrap();
    assert!(unpacked.blocks.is_empty());
    assert_eq!(unpacked.files, 1);
    assert!(to.join("SKILL.md").is_file());
}

#[test]
fn links_and_special_entries_inside_block() {
    let bytes = tar_gz(
        SHA,
        &[
            Entry::File("ok.md", b"ok"),
            Entry::Symlink("s", "ok.md"),
            Entry::Hardlink("h", "ok.md"),
            Entry::Fifo("p"),
        ],
    );
    let (_dir, to, result) = run(&bytes, "", &Limits::default());
    let unpacked = result.unwrap();
    assert_eq!(
        rules(&unpacked),
        vec![("link", "s"), ("link", "h"), ("special", "p")]
    );
    assert!(unpacked.blocks.iter().all(|b| b.group == "block"));
    assert!(unpacked.blocks.iter().all(|b| b.line.is_none()));
    assert!(to.join("ok.md").is_file());
    for name in ["s", "h", "p"] {
        assert!(std::fs::symlink_metadata(to.join(name)).is_err());
    }
}

#[test]
fn trick_names_block_and_are_not_written() {
    let bytes = tar_gz(
        SHA,
        &[
            Entry::Dir("hooks."),
            Entry::File("hooks./a.md", b"under a blocked folder"),
            Entry::File("SKILL.md ", b"x"),
            Entry::File("NUL.txt", b"x"),
            Entry::File("a:b", b"x"),
            Entry::File("x\u{1}", b"x"),
            Entry::File("fine.md", b"x"),
        ],
    );
    let (_dir, to, result) = run(&bytes, "", &Limits::default());
    let unpacked = result.unwrap();
    assert_eq!(
        rules(&unpacked),
        vec![
            ("name", "hooks."),
            ("name", "SKILL.md "),
            ("name", "NUL.txt"),
            ("name", "a:b"),
            ("name", "x\u{1}"),
        ]
    );
    assert_eq!(unpacked.files, 1);
    assert_eq!(std::fs::read_dir(&to).unwrap().count(), 1);
    assert!(to.join("fine.md").is_file());
}

#[test]
fn name_problem_knows_the_names() {
    for bad in [
        "a.",
        "a ",
        "con",
        "CON",
        "Nul.txt",
        "aux.tar.gz",
        "COM1",
        "lpt9.x",
        "a:b",
        "a\\b",
        "a\u{1f}",
        "a\u{7f}x",
    ] {
        // U+007F is not below U+0020, so it is allowed.
        if bad == "a\u{7f}x" {
            assert!(name_problem(bad).is_none(), "{bad:?}");
        } else {
            assert!(name_problem(bad).is_some(), "{bad:?}");
        }
    }
    for fine in [
        "a", "console", "COM0", "COM10", "LPT", "a.b", ".hidden", "é.md",
    ] {
        assert!(name_problem(fine).is_none(), "{fine:?}");
    }
    // Characters Windows refuses in a name, and the console and superscript device names.
    for bad in [
        "what?.md",
        "a<b",
        "a>b",
        "a\"b",
        "a|b",
        "a*b",
        "CONIN$",
        "conout$.txt",
        "COM¹",
        "lpt².md",
        "COM³",
    ] {
        assert!(name_problem(bad).is_some(), "{bad:?}");
    }
    for fine in ["CONIN", "COM⁴", "a$b"] {
        assert!(name_problem(fine).is_none(), "{fine:?}");
    }
}

#[test]
fn case_twins_block() {
    let bytes = tar_gz(
        SHA,
        &[
            Entry::File("Readme.md", b"one"),
            Entry::File("README.md", b"two"),
            Entry::Dir("Docs"),
            Entry::File("docs", b"a file twin of a folder"),
            Entry::Dir("sub"),
            Entry::File("sub/A.md", b"x"),
            Entry::File("sub/a.md", b"y"),
            Entry::File("Sub/b.md", b"z"),
        ],
    );
    let (_dir, to, result) = run(&bytes, "", &Limits::default());
    let unpacked = result.unwrap();
    assert_eq!(
        rules(&unpacked),
        vec![
            ("twin", "README.md"),
            ("twin", "docs"),
            ("twin", "sub/a.md"),
            ("twin", "Sub"),
        ]
    );
    assert_eq!(std::fs::read(to.join("Readme.md")).unwrap(), b"one");
    assert!(to.join("Docs").is_dir());
    assert_eq!(std::fs::read(to.join("sub/A.md")).unwrap(), b"x");
    assert!(!to.join("sub/b.md").exists());
}

#[test]
fn a_path_that_leaves_is_refused() {
    let root = format!("repo-{SHA}");
    for raw in [
        format!("{root}/../x"),
        "/abs".to_string(),
        format!("{root}/a/../../x"),
        "\\abs".to_string(),
        format!("{root}/a\\..\\x"),
    ] {
        let bytes = tar_gz(SHA, &[Entry::File("ok.md", b"ok"), Entry::Raw(&raw, b"x")]);
        let (dir, to, result) = run(&bytes, "", &Limits::default());
        match result {
            Err(Error::Invalid(_)) => {}
            other => panic!("{raw:?}: {:?}", other.map(|u| u.files)),
        }
        assert!(is_empty(&to), "{raw:?}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        assert!(!dir.path().join("x").exists());
    }
}

#[test]
fn a_path_that_leaves_is_refused_outside_the_folder_too() {
    let root = format!("repo-{SHA}");
    let raw = format!("{root}/docs/../../x");
    let bytes = tar_gz(
        SHA,
        &[
            Entry::File("plugins/a/ok.md", b"ok"),
            Entry::Raw(&raw, b"x"),
        ],
    );
    let (_dir, to, result) = run(&bytes, "plugins/a", &Limits::default());
    assert!(matches!(result, Err(Error::Invalid(_))));
    assert!(is_empty(&to));
}

#[test]
fn each_limit_stops_the_unpack() {
    let defaults = Limits::default();
    assert_eq!(defaults.packed, 50 * 1024 * 1024);
    assert_eq!(defaults.unpacked, 200 * 1024 * 1024);
    assert_eq!(defaults.entries, 10_000);
    assert_eq!(defaults.file, 20 * 1024 * 1024);
    assert_eq!(defaults.path_chars, 240);
    assert_eq!(defaults.depth, 16);

    // Entries: 10,001 folders, counted over the whole archive although the folder holds one.
    let names: Vec<String> = (0..10_000).map(|i| format!("d{i}")).collect();
    let mut entries: Vec<Entry> = vec![Entry::File("plugins/a/x.md", b"x")];
    entries.extend(names.iter().map(|n| Entry::Dir(n)));
    let (_dir, to, result) = run(&tar_gz(SHA, &entries), "plugins/a", &defaults);
    assert_eq!(
        message(result),
        "This repository has more than 10,000 files and folders."
    );
    assert!(is_empty(&to));

    // Unpacked bytes: files that are each in the limit but together past it, one of them
    // outside the folder. Compressed they are tiny.
    let zeros = vec![0u8; 2 * 1024 * 1024];
    let bytes = tar_gz(
        SHA,
        &[
            Entry::File("docs/z1", &zeros),
            Entry::File("docs/z2", &zeros),
            Entry::File("p/x.md", b"x"),
        ],
    );
    assert!(bytes.len() < 20 * 1024);
    let limits = Limits {
        unpacked: 3 * 1024 * 1024,
        ..Limits::default()
    };
    let (_dir, to, result) = run(&bytes, "p", &limits);
    assert_eq!(
        message(result),
        "This repository is larger than 3 MB unpacked."
    );
    assert!(is_empty(&to));

    // One file, by what is read: the header says 1, the stream holds more than the limit. Here a
    // plain file over the limit, outside the folder.
    let big = vec![b'a'; 21 * 1024 * 1024];
    let bytes = tar_gz(
        SHA,
        &[
            Entry::File("docs/big.bin", &big),
            Entry::File("p/x.md", b"x"),
        ],
    );
    let (_dir, to, result) = run(&bytes, "p", &defaults);
    assert_eq!(
        message(result),
        "This repository holds a file larger than 20 MB."
    );
    assert!(is_empty(&to));

    // Path characters: 241 outside the folder.
    let long = format!("docs/{}", "a".repeat(236));
    assert_eq!(long.chars().count(), 241);
    let bytes = tar_gz(
        SHA,
        &[Entry::File(&long, b"x"), Entry::File("p/x.md", b"x")],
    );
    let (_dir, to, result) = run(&bytes, "p", &defaults);
    assert_eq!(
        message(result),
        "This repository holds a path longer than 240 characters."
    );
    assert!(is_empty(&to));
    // 240 is fine.
    let ok = format!("docs/{}", "a".repeat(235));
    let bytes = tar_gz(SHA, &[Entry::File(&ok, b"x"), Entry::File("p/x.md", b"x")]);
    assert!(run(&bytes, "p", &defaults).2.is_ok());

    // Depth: 17 folders, outside the folder; 16 is fine.
    let deep = vec!["d"; 17].join("/");
    let bytes = tar_gz(SHA, &[Entry::Dir(&deep), Entry::File("p/x.md", b"x")]);
    let (_dir, to, result) = run(&bytes, "p", &defaults);
    assert_eq!(
        message(result),
        "This repository holds folders more than 16 deep."
    );
    assert!(is_empty(&to));
    let deep16 = vec!["d"; 16].join("/");
    let bytes = tar_gz(SHA, &[Entry::Dir(&deep16), Entry::File("p/x.md", b"x")]);
    assert!(run(&bytes, "p", &defaults).2.is_ok());
    // A file in the 16th folder is 16 deep; in the 17th it is not allowed.
    let file16 = format!("{deep16}/f.md");
    let bytes = tar_gz(
        SHA,
        &[Entry::File(&file16, b"x"), Entry::File("p/x.md", b"x")],
    );
    assert!(run(&bytes, "p", &defaults).2.is_ok());
    let file17 = format!("{deep}/f.md");
    let bytes = tar_gz(SHA, &[Entry::File(&file17, b"x")]);
    assert!(run(&bytes, "p", &defaults).2.is_err());
}

#[test]
fn small_limits_name_themselves_and_a_file_is_counted_by_what_is_read() {
    let limits = Limits {
        file: 4,
        ..Limits::default()
    };
    let bytes = tar_gz(SHA, &[Entry::File("a.md", b"12345")]);
    let (_dir, to, result) = run(&bytes, "", &limits);
    assert!(message(result).contains("holds a file larger than"));
    assert!(is_empty(&to));

    let limits = Limits {
        unpacked: 2048,
        ..Limits::default()
    };
    let bytes = tar_gz(SHA, &[Entry::File("a.md", &[b'x'; 4096])]);
    let (_dir, to, result) = run(&bytes, "", &limits);
    assert!(message(result).contains("unpacked"));
    assert!(is_empty(&to));
}

#[test]
fn the_archives_commit_must_match() {
    let other = "ffffffffffffffffffffffffffffffffffffffff";
    for bytes in [
        tar_gz_commented(Some(other), SHA, &[Entry::File("a.md", b"x")]),
        tar_gz_commented(None, SHA, &[Entry::File("a.md", b"x")]),
    ] {
        let (_dir, to, result) = run(&bytes, "", &Limits::default());
        assert!(message(result).contains("is not the commit that was asked for"));
        assert!(is_empty(&to));
    }
}

#[test]
fn a_folder_that_is_not_there() {
    let bytes = tar_gz(SHA, &[Entry::File("a.md", b"x")]);
    let (_dir, to, result) = run(&bytes, "nope", &Limits::default());
    match result {
        Err(Error::NotFound(m)) => {
            assert_eq!(m, "This folder is not in the repository at 1a2b3c4.")
        }
        other => panic!("{:?}", other.map(|u| u.files)),
    }
    assert!(is_empty(&to));

    let (_dir, _to, result) = run(&tar_gz_empty(SHA), "", &Limits::default());
    match result {
        Err(Error::NotFound(m)) => {
            assert_eq!(m, "This folder is not in the repository at 1a2b3c4.")
        }
        other => panic!("{:?}", other.map(|u| u.files)),
    }
    let (_dir, _to, result) = run(&tar_gz_empty(SHA), "nope", &Limits::default());
    assert!(matches!(result, Err(Error::NotFound(_))));
}

#[test]
fn a_file_in_place_of_the_folder_is_not_the_folder() {
    let bytes = tar_gz(SHA, &[Entry::File("plugins", b"x")]);
    let (_dir, _to, result) = run(&bytes, "plugins", &Limits::default());
    assert!(matches!(result, Err(Error::NotFound(_))));
}

#[test]
fn an_archive_that_is_not_a_gzip_is_an_error_and_leaves_nothing() {
    let (_dir, to, result) = run(b"not an archive", "", &Limits::default());
    assert!(result.is_err());
    assert!(is_empty(&to));
}

#[test]
fn sweep_removes_only_incoming_folders() {
    let dir = tempfile::tempdir().unwrap();
    let fetched = dir.path().join("fetched");
    std::fs::create_dir_all(fetched.join(".incoming-01ABC/sub")).unwrap();
    std::fs::write(fetched.join(".incoming-01ABC/sub/f"), b"x").unwrap();
    std::fs::write(fetched.join(".incoming-01ABC.tar.gz"), b"x").unwrap();
    std::fs::create_dir_all(fetched.join("acme-tools-0123456789ab")).unwrap();
    std::fs::write(fetched.join("acme-tools-0123456789ab/f"), b"x").unwrap();
    std::fs::write(fetched.join("incoming-x"), b"x").unwrap();
    std::fs::write(fetched.join(".other"), b"x").unwrap();
    sweep_incoming(&fetched);
    let mut left: Vec<String> = std::fs::read_dir(&fetched)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    left.sort();
    assert_eq!(
        left,
        vec![".other", "acme-tools-0123456789ab", "incoming-x"]
    );
    assert!(fetched.join("acme-tools-0123456789ab/f").is_file());
    // A missing folder is not an error.
    sweep_incoming(&dir.path().join("missing"));
}

#[test]
fn an_excerpt_escapes_controls_and_stops_at_200_characters() {
    assert_eq!(excerpt("a\nb\t\u{1b}[0m"), "a\\nb\\t\\u{1b}[0m");
    let long = "x".repeat(500);
    assert_eq!(excerpt(&long).chars().count(), 200);
    let escapes = "\n".repeat(150);
    assert_eq!(excerpt(&escapes).chars().count(), 200);
    let finding = Finding {
        rule: "link".into(),
        group: "block".into(),
        path: "a".into(),
        line: None,
        excerpt: String::new(),
    };
    let json = serde_json::to_string(&finding).unwrap();
    assert_eq!(serde_json::from_str::<Finding>(&json).unwrap(), finding);
}
