//! The Code screen's file access stays inside the sol's folder, reads only text, and does not
//! overwrite a file that changed on disk since it was opened.

use std::fs;
use std::path::Path;

use dots_core::code_files::{list, read, resolve, write, CodeFile, MAX_FILE_BYTES};
use dots_core::Error;
use tempfile::TempDir;

/// A folder `root` with a few files, beside a file outside it.
fn project() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    fs::create_dir_all(root.join("src/deep")).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join("README.md"), "# Hello\n").unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(root.join("src/deep/b.txt"), "b").unwrap();
    fs::write(root.join("Zeta.txt"), "z").unwrap();
    fs::write(root.join("alpha.txt"), "a").unwrap();
    fs::write(dir.path().join("secret.txt"), "outside").unwrap();
    dir
}

fn root(dir: &TempDir) -> std::path::PathBuf {
    dir.path().join("root")
}

fn invalid(result: dots_core::Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(Error::Invalid(m)) => m,
        other => panic!("expected an invalid-input refusal, got {other:?}"),
    }
}

#[test]
fn lists_folders_first_then_names_without_case_and_hides_git() {
    let dir = project();
    let listing = list(&root(&dir), "").unwrap();
    let names: Vec<(&str, bool)> = listing
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e.dir))
        .collect();
    assert_eq!(
        names,
        [
            ("src", true),
            ("alpha.txt", false),
            ("README.md", false),
            ("Zeta.txt", false)
        ]
    );
    assert!(!listing.truncated);
    assert_eq!(listing.entries[2].size, 8);
    assert_eq!(listing.entries[0].size, 0);
}

#[test]
fn lists_a_folder_inside_and_refuses_a_file_as_a_folder() {
    let dir = project();
    let names: Vec<String> = list(&root(&dir), "src")
        .unwrap()
        .entries
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, ["deep", "main.rs"]);
    assert_eq!(
        invalid(list(&root(&dir), "README.md")),
        "README.md is not a folder"
    );
}

#[test]
fn a_path_that_leaves_the_folder_is_refused() {
    let dir = project();
    let root = root(&dir);
    let outside = dir.path().join("secret.txt");
    let absolute = outside.to_string_lossy().replace('\\', "/");
    for rel in [
        "../secret.txt",
        "src/../../secret.txt",
        "/etc/passwd",
        "C:/Windows/win.ini",
        "README.md:stream",
        absolute.as_str(),
    ] {
        let refusal = invalid(resolve(&root, rel));
        assert!(
            refusal.ends_with("is not inside the sol's folder"),
            "{rel}: {refusal}"
        );
        assert!(read(&root, rel).is_err(), "{rel} was read");
        assert!(write(&root, rel, "x", None).is_err(), "{rel} was written");
    }
    assert_eq!(fs::read_to_string(outside).unwrap(), "outside");
}

/// A link inside the folder that leads out of it. `None` where this PC may not make links
/// (Windows without developer mode).
fn link_out(dir: &TempDir) -> Option<()> {
    let target = dir.path().join("secret.txt");
    let link = root(dir).join("link.txt");
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&target, &link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&target, &link);
    made.ok()
}

#[test]
fn a_link_that_leads_out_of_the_folder_is_refused() {
    let dir = project();
    if link_out(&dir).is_none() {
        return;
    }
    let root = root(&dir);
    assert!(invalid(read(&root, "link.txt")).ends_with("is not inside the sol's folder"));
    assert!(write(&root, "link.txt", "changed", None).is_err());
    assert_eq!(
        fs::read_to_string(dir.path().join("secret.txt")).unwrap(),
        "outside"
    );
}

#[test]
fn a_missing_file_or_folder_is_not_found() {
    let dir = project();
    assert!(matches!(
        read(&root(&dir), "nope.txt"),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        list(&dir.path().join("gone"), ""),
        Err(Error::NotFound(_))
    ));
    assert_eq!(invalid(list(Path::new(""), "")), "this sol has no folder");
}

#[test]
fn reads_text_and_tells_binary_and_too_large_apart() {
    let dir = project();
    let root = root(&dir);
    let CodeFile::Text { text, stamp } = read(&root, "src/main.rs").unwrap() else {
        panic!("main.rs is text");
    };
    assert_eq!(text, "fn main() {}\n");
    assert!(!stamp.is_empty());

    fs::write(root.join("image.png"), [0x89, b'P', 0, 1, 2]).unwrap();
    assert_eq!(
        read(&root, "image.png").unwrap(),
        CodeFile::Binary { size: 5 }
    );
    // Not UTF-8, with no NUL byte.
    fs::write(root.join("latin1.txt"), [b'c', b'a', b'f', 0xE9]).unwrap();
    assert_eq!(
        read(&root, "latin1.txt").unwrap(),
        CodeFile::Binary { size: 4 }
    );
    let big = vec![b'a'; MAX_FILE_BYTES as usize + 1];
    fs::write(root.join("big.log"), &big).unwrap();
    assert_eq!(
        read(&root, "big.log").unwrap(),
        CodeFile::TooLarge {
            size: MAX_FILE_BYTES + 1
        }
    );
    assert_eq!(invalid(read(&root, "src")), "src is not a file");
}

#[test]
fn a_save_writes_the_text_as_given_and_answers_the_new_stamp() {
    let dir = project();
    let root = root(&dir);
    let CodeFile::Text { stamp, .. } = read(&root, "README.md").unwrap() else {
        panic!("README.md is text");
    };
    let saved = write(&root, "README.md", "# Hello\r\nmore\r\n", Some(&stamp)).unwrap();
    assert_eq!(
        fs::read(root.join("README.md")).unwrap(),
        b"# Hello\r\nmore\r\n"
    );
    // The next save goes through with the stamp the first one answered.
    write(&root, "README.md", "third", Some(&saved.stamp)).unwrap();
    assert_eq!(fs::read_to_string(root.join("README.md")).unwrap(), "third");
}

#[test]
fn a_file_changed_on_disk_since_it_was_opened_is_not_overwritten() {
    let dir = project();
    let root = root(&dir);
    let CodeFile::Text { stamp, .. } = read(&root, "README.md").unwrap() else {
        panic!("README.md is text");
    };
    fs::write(root.join("README.md"), "a sol wrote this meanwhile").unwrap();
    match write(&root, "README.md", "mine", Some(&stamp)) {
        Err(Error::Conflict(m)) => {
            assert_eq!(m, "README.md changed on disk since it was opened")
        }
        other => panic!("expected a conflict, got {other:?}"),
    }
    assert_eq!(
        fs::read_to_string(root.join("README.md")).unwrap(),
        "a sol wrote this meanwhile"
    );
    // Without a stamp the person has chosen to overwrite.
    write(&root, "README.md", "mine", None).unwrap();
    assert_eq!(fs::read_to_string(root.join("README.md")).unwrap(), "mine");
}

#[test]
fn a_save_makes_no_new_file_and_refuses_a_read_only_or_oversized_one() {
    let dir = project();
    let root = root(&dir);
    assert!(matches!(
        write(&root, "new.txt", "x", None),
        Err(Error::NotFound(_))
    ));
    assert!(!root.join("new.txt").exists());
    assert_eq!(invalid(write(&root, "src", "x", None)), "src is not a file");

    let big = "a".repeat(MAX_FILE_BYTES as usize + 1);
    assert!(invalid(write(&root, "alpha.txt", &big, None)).contains("more than this screen saves"));
    assert_eq!(fs::read_to_string(root.join("alpha.txt")).unwrap(), "a");

    let locked = root.join("Zeta.txt");
    let mut perms = fs::metadata(&locked).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&locked, perms.clone()).unwrap();
    assert_eq!(
        invalid(write(&root, "Zeta.txt", "x", None)),
        "Zeta.txt is read-only"
    );
    // So the temporary folder can be removed.
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(&locked, perms).unwrap();
}
