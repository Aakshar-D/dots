//! A file a run changed, as it was before the run and as the run left it, for the Code
//! screen: from a worktree and its base commit, and from a folder run's checkpoint.

mod common;

use std::path::PathBuf;

use common::{git_out, init_repo};
use dots_core::checkpoint::Checkpoints;
use dots_core::code_files::{CodeSide, FileSides, MAX_FILE_BYTES};
use dots_core::workspace::file_sides;
use dots_core::Error;
use tempfile::TempDir;

fn text(s: &str) -> CodeSide {
    CodeSide::Text { text: s.into() }
}

/// A repository with three committed files, and the commit they are in.
fn repo() -> (TempDir, PathBuf, String) {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    init_repo(&repo);
    git_out(&repo, &["config", "core.autocrlf", "false"]);
    std::fs::write(repo.join("old.txt"), "old\n").unwrap();
    std::fs::write(repo.join("logo.bin"), [0u8, 1, 2]).unwrap();
    git_out(&repo, &["add", "."]);
    git_out(&repo, &["commit", "-q", "-m", "more"]);
    let base = git_out(&repo, &["rev-parse", "HEAD"]);
    (dir, repo, base)
}

/// The work of a run: changes one file, creates one, deletes one.
fn do_the_work(dir: &std::path::Path) {
    std::fs::write(dir.join("README.md"), "hello, changed\n").unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/new.txt"), "made by the run\n").unwrap();
    std::fs::remove_file(dir.join("old.txt")).unwrap();
}

#[tokio::test]
async fn a_worktree_file_is_read_at_the_base_commit_and_from_the_disk() {
    let (_dir, repo, base) = repo();
    do_the_work(&repo);
    let changed = FileSides {
        before: text("hello\n"),
        after: text("hello, changed\n"),
    };
    assert_eq!(
        file_sides(&repo, &base, "README.md").await.unwrap(),
        changed
    );
    assert_eq!(
        file_sides(&repo, &base, "src/new.txt").await.unwrap(),
        FileSides {
            before: CodeSide::Absent,
            after: text("made by the run\n"),
        }
    );
    assert_eq!(
        file_sides(&repo, &base, "old.txt").await.unwrap(),
        FileSides {
            before: text("old\n"),
            after: CodeSide::Absent,
        }
    );
    assert_eq!(
        file_sides(&repo, &base, "logo.bin").await.unwrap(),
        FileSides {
            before: CodeSide::Binary,
            after: CodeSide::Binary,
        }
    );
    // The run committed its work: the base is still the commit it started from.
    git_out(&repo, &["add", "-A"]);
    git_out(&repo, &["commit", "-q", "-m", "the run"]);
    assert_eq!(
        file_sides(&repo, &base, "README.md").await.unwrap(),
        changed
    );
}

#[tokio::test]
async fn a_large_file_is_named_and_not_read() {
    let (_dir, repo, _) = repo();
    let big = vec![b'a'; MAX_FILE_BYTES as usize + 1];
    std::fs::write(repo.join("big.log"), &big).unwrap();
    git_out(&repo, &["add", "."]);
    git_out(&repo, &["commit", "-q", "-m", "big"]);
    let base = git_out(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(
        file_sides(&repo, &base, "big.log").await.unwrap(),
        FileSides {
            before: CodeSide::TooLarge,
            after: CodeSide::TooLarge,
        }
    );
    std::fs::remove_file(repo.join("big.log")).unwrap();
    assert_eq!(
        file_sides(&repo, &base, "big.log").await.unwrap().after,
        CodeSide::Absent
    );
}

#[tokio::test]
async fn a_path_that_leaves_the_worktree_is_refused() {
    let (dir, repo, base) = repo();
    std::fs::write(dir.path().join("secret.txt"), "outside").unwrap();
    for rel in [
        "../secret.txt",
        "src/../../secret.txt",
        "/etc/passwd",
        "C:/x",
        "",
    ] {
        match file_sides(&repo, &base, rel).await {
            Err(Error::Invalid(m)) => {
                assert!(m.ends_with("is not a path inside the folder"), "{m}")
            }
            other => panic!("{rel}: expected a refusal, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_folder_run_file_comes_from_its_checkpoint_not_from_the_disk() {
    let data = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let folder = work.path().join("plain");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("README.md"), "hello\n").unwrap();
    std::fs::write(folder.join("old.txt"), "old\n").unwrap();
    let cp = Checkpoints::new(data.path().join("checkpoints"));

    cp.begin("RUN1", &folder).await;
    do_the_work(&folder);
    cp.finish("RUN1").await;
    // Changed again after the run: the diff still shows what the run did.
    std::fs::write(folder.join("README.md"), "changed later\n").unwrap();

    assert_eq!(
        cp.file_sides("RUN1", "README.md").await.unwrap(),
        FileSides {
            before: text("hello\n"),
            after: text("hello, changed\n"),
        }
    );
    assert_eq!(
        cp.file_sides("RUN1", "src/new.txt").await.unwrap(),
        FileSides {
            before: CodeSide::Absent,
            after: text("made by the run\n"),
        }
    );
    assert_eq!(
        cp.file_sides("RUN1", "old.txt").await.unwrap(),
        FileSides {
            before: text("old\n"),
            after: CodeSide::Absent,
        }
    );
    // Only a file the run changed has two sides.
    for path in ["nope.txt", "../README.md"] {
        assert!(matches!(
            cp.file_sides("RUN1", path).await,
            Err(Error::NotFound(_))
        ));
    }
    assert!(matches!(
        cp.file_sides("RUN9", "README.md").await,
        Err(Error::NotFound(_))
    ));
}
