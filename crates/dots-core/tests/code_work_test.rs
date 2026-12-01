//! The Code screen's search, git marks, and making, renaming and deleting of files, all kept
//! inside the sol's folder.

mod common;

use std::fs;
use std::path::PathBuf;

use common::{git_out, init_repo};
use dots_core::code_work::{
    create, delete, doomed, mark_of, parse_status, rename, search, status, Doomed, GitMark,
    MAX_MATCHES,
};
use dots_core::Error;
use tempfile::TempDir;

/// A folder `root` with a few files, beside a file outside it.
fn project() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    fs::create_dir_all(root.join("src/deep")).unwrap();
    fs::write(
        root.join("README.md"),
        "# Hello\nSay Hello twice: hello hello\n",
    )
    .unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {\n    hello();\n}\n").unwrap();
    fs::write(root.join("src/deep/b.txt"), "nothing here\n").unwrap();
    fs::write(root.join("logo.bin"), [b'h', b'e', b'l', b'l', b'o', 0, 1]).unwrap();
    fs::write(dir.path().join("secret.txt"), "hello outside").unwrap();
    (dir, root)
}

fn found(root: &std::path::Path, query: &str, case: bool) -> Vec<(String, u32, u32, String)> {
    search(root, query, case)
        .unwrap()
        .matches
        .into_iter()
        .map(|m| (m.path, m.line, m.column, m.text))
        .collect()
}

fn invalid(result: dots_core::Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(Error::Invalid(m)) => m,
        other => panic!("expected an invalid-input refusal, got {other:?}"),
    }
}

#[test]
fn search_finds_lines_in_text_files_in_path_order_one_match_a_line() {
    let (_dir, root) = project();
    assert_eq!(
        found(&root, "hello", false),
        [
            ("README.md".to_string(), 1, 3, "# Hello".to_string()),
            (
                "README.md".to_string(),
                2,
                5,
                "Say Hello twice: hello hello".to_string()
            ),
            ("src/main.rs".to_string(), 2, 5, "hello();".to_string()),
        ]
    );
    // With case, only the lower-case ones; the column is where that one starts.
    assert_eq!(
        found(&root, "hello", true),
        [
            (
                "README.md".to_string(),
                2,
                18,
                "Say Hello twice: hello hello".to_string()
            ),
            ("src/main.rs".to_string(), 2, 5, "hello();".to_string()),
        ]
    );
    assert!(found(&root, "no such text", false).is_empty());
}

#[test]
fn search_skips_what_git_ignores_and_git_itself_with_or_without_a_repository() {
    let (_dir, root) = project();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join(".git/config"), "hello = in git\n").unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    fs::write(root.join("target/out.txt"), "hello built\n").unwrap();
    fs::write(root.join(".env"), "GREETING=hello\n").unwrap();
    // Not ignored yet: both are found, and a hidden file is searched too.
    let paths = |root: &std::path::Path| -> Vec<String> {
        found(root, "hello", true)
            .into_iter()
            .map(|m| m.0)
            .collect()
    };
    assert_eq!(
        paths(&root),
        [".env", "README.md", "src/main.rs", "target/out.txt"]
    );
    fs::write(root.join(".gitignore"), "target/\n.env\n").unwrap();
    assert_eq!(paths(&root), ["README.md", "src/main.rs"]);
}

#[test]
fn search_refuses_an_empty_or_endless_query_and_stops_at_its_limit() {
    let (_dir, root) = project();
    assert_eq!(
        invalid(search(&root, "   ", false)),
        "type something to search for"
    );
    assert!(invalid(search(&root, &"a".repeat(201), false)).starts_with("search for at most"));

    let many = "needle\n".repeat(MAX_MATCHES + 10);
    fs::write(root.join("many.txt"), many).unwrap();
    let results = search(&root, "needle", true).unwrap();
    assert_eq!(results.matches.len(), MAX_MATCHES);
    assert!(results.truncated);
    assert!(!search(&root, "hello", true).unwrap().truncated);
}

#[test]
fn a_status_entry_is_marked_by_its_two_letters() {
    assert_eq!(mark_of('?', '?'), GitMark::Untracked);
    assert_eq!(mark_of(' ', 'M'), GitMark::Modified);
    assert_eq!(mark_of('M', ' '), GitMark::Modified);
    assert_eq!(mark_of('A', ' '), GitMark::Added);
    assert_eq!(mark_of(' ', 'D'), GitMark::Deleted);
    assert_eq!(mark_of('D', ' '), GitMark::Deleted);
    assert_eq!(mark_of('R', ' '), GitMark::Modified);
    for (x, y) in [('U', 'U'), ('A', 'A'), ('D', 'D'), ('A', 'U'), ('U', 'D')] {
        assert_eq!(mark_of(x, y), GitMark::Conflict, "{x}{y}");
    }
}

#[test]
fn status_output_is_read_with_renames_and_the_folders_prefix() {
    let out = " M app/src/a.rs\0?? app/new.txt\0R  app/to.rs\0app/from.rs\0 M other/x.rs\0";
    let status = parse_status(out, "app/");
    let marks: Vec<(&str, GitMark)> = status
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.mark))
        .collect();
    // The path a rename came from is no entry of its own; a file outside the folder is left out.
    assert_eq!(
        marks,
        [
            ("new.txt", GitMark::Untracked),
            ("src/a.rs", GitMark::Modified),
            ("to.rs", GitMark::Modified),
        ]
    );
    assert!(status.git && !status.truncated);
    assert!(parse_status("", "").files.is_empty());
}

#[tokio::test]
async fn status_reads_a_repository_and_a_folder_inside_one_and_is_quiet_outside_git() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    fs::create_dir_all(repo.join("app")).unwrap();
    fs::write(repo.join("app/kept.txt"), "kept\n").unwrap();
    fs::write(repo.join("app/gone.txt"), "gone\n").unwrap();
    git_out(&repo, &["add", "."]);
    git_out(&repo, &["commit", "-q", "-m", "app"]);

    fs::write(repo.join("README.md"), "changed\n").unwrap();
    fs::write(repo.join("app/kept.txt"), "kept, changed\n").unwrap();
    fs::remove_file(repo.join("app/gone.txt")).unwrap();
    fs::write(repo.join("app/new file.txt"), "new\n").unwrap();

    let marks = |s: dots_core::code_work::CodeStatus| -> Vec<(String, GitMark)> {
        s.files.into_iter().map(|f| (f.path, f.mark)).collect()
    };
    let whole = status(&repo).await.unwrap();
    assert!(whole.git);
    assert_eq!(
        marks(whole),
        [
            ("README.md".to_string(), GitMark::Modified),
            ("app/gone.txt".to_string(), GitMark::Deleted),
            ("app/kept.txt".to_string(), GitMark::Modified),
            ("app/new file.txt".to_string(), GitMark::Untracked),
        ]
    );
    // A sol whose folder is a folder of the repository sees its own files, by its own paths.
    assert_eq!(
        marks(status(&repo.join("app")).await.unwrap()),
        [
            ("gone.txt".to_string(), GitMark::Deleted),
            ("kept.txt".to_string(), GitMark::Modified),
            ("new file.txt".to_string(), GitMark::Untracked),
        ]
    );

    let plain = dir.path().join("plain");
    fs::create_dir_all(&plain).unwrap();
    // A temporary folder may itself sit inside a repository of the machine: only `git` and
    // an empty list are sure when it does not.
    let outside = status(&plain).await.unwrap();
    if !outside.git {
        assert!(outside.files.is_empty());
    }
    let gone = status(&dir.path().join("gone")).await.unwrap();
    assert!(!gone.git && gone.files.is_empty());
}

#[test]
fn a_file_or_folder_is_made_where_nothing_is_yet() {
    let (_dir, root) = project();
    create(&root, "notes.md", false).unwrap();
    assert_eq!(fs::read_to_string(root.join("notes.md")).unwrap(), "");
    create(&root, "src/new", true).unwrap();
    assert!(root.join("src/new").is_dir());
    create(&root, "src/new/inside.txt", false).unwrap();
    assert!(root.join("src/new/inside.txt").is_file());

    for taken in ["README.md", "src", "src/main.rs"] {
        assert!(
            matches!(create(&root, taken, false), Err(Error::Conflict(_))),
            "{taken}"
        );
    }
    // Nothing was written over.
    assert!(fs::read_to_string(root.join("README.md"))
        .unwrap()
        .starts_with("# Hello"));
    // The folder a new file goes in must be there.
    assert!(matches!(
        create(&root, "nowhere/x.txt", false),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn a_name_that_is_no_plain_name_or_a_path_that_leaves_the_folder_is_refused() {
    let (dir, root) = project();
    for bad in [
        "",
        "..",
        "../escaped.txt",
        "src/../../escaped.txt",
        "/etc/escaped.txt",
        "C:/escaped.txt",
        "a:b.txt",
        "what?.txt",
        " padded.txt",
        ".git",
        "src/.GIT",
    ] {
        assert!(create(&root, bad, false).is_err(), "{bad:?} was made");
        assert!(
            rename(&root, "README.md", bad).is_err(),
            "{bad:?} was renamed to"
        );
        assert!(delete(&root, bad).is_err(), "{bad:?} was deleted");
    }
    assert!(!dir.path().join("escaped.txt").exists());
    assert!(root.join("README.md").is_file());
    assert_eq!(
        fs::read_to_string(dir.path().join("secret.txt")).unwrap(),
        "hello outside"
    );
    // The folder itself is no entry of its own.
    assert!(delete(&root, "").is_err());
    assert!(root.is_dir());
}

#[test]
fn an_entry_is_renamed_or_moved_but_never_over_another_or_into_itself() {
    let (_dir, root) = project();
    rename(&root, "README.md", "GUIDE.md").unwrap();
    assert!(!root.join("README.md").exists() && root.join("GUIDE.md").is_file());
    rename(&root, "GUIDE.md", "src/GUIDE.md").unwrap();
    assert!(root.join("src/GUIDE.md").is_file());
    rename(&root, "src/deep", "deep").unwrap();
    assert!(root.join("deep/b.txt").is_file());
    // Another spelling of its own name is a rename.
    rename(&root, "deep", "Deep").unwrap();
    assert!(root.join("Deep/b.txt").is_file());

    assert!(matches!(
        rename(&root, "src/GUIDE.md", "src/main.rs"),
        Err(Error::Conflict(_))
    ));
    assert!(fs::read_to_string(root.join("src/main.rs"))
        .unwrap()
        .starts_with("fn main"));
    assert_eq!(
        invalid(rename(&root, "src", "src/inner")),
        "src cannot be moved into itself"
    );
    assert!(matches!(
        rename(&root, "nope.txt", "x.txt"),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn a_delete_says_first_what_would_go_and_then_removes_it() {
    let (_dir, root) = project();
    assert_eq!(
        doomed(&root, "README.md").unwrap(),
        Doomed {
            dir: false,
            files: 1
        }
    );
    assert_eq!(
        doomed(&root, "src").unwrap(),
        Doomed {
            dir: true,
            files: 2
        }
    );
    // Asking removed nothing.
    assert!(root.join("src/main.rs").is_file());

    delete(&root, "README.md").unwrap();
    assert!(!root.join("README.md").exists());
    delete(&root, "src").unwrap();
    assert!(!root.join("src").exists());
    assert!(matches!(delete(&root, "src"), Err(Error::NotFound(_))));
    assert!(matches!(doomed(&root, "src"), Err(Error::NotFound(_))));
}

/// A link inside the folder to a file outside it. `None` where this PC may not make links
/// (Windows without developer mode).
fn link_out(dir: &TempDir, root: &std::path::Path) -> Option<()> {
    let target = dir.path().join("secret.txt");
    let link = root.join("link.txt");
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&target, &link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&target, &link);
    made.ok()
}

#[test]
fn a_link_is_renamed_and_deleted_itself_and_what_it_leads_to_stays() {
    let (dir, root) = project();
    if link_out(&dir, &root).is_none() {
        return;
    }
    rename(&root, "link.txt", "moved.txt").unwrap();
    assert!(fs::symlink_metadata(root.join("moved.txt"))
        .unwrap()
        .file_type()
        .is_symlink());
    delete(&root, "moved.txt").unwrap();
    assert!(fs::symlink_metadata(root.join("moved.txt")).is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("secret.txt")).unwrap(),
        "hello outside"
    );
}
