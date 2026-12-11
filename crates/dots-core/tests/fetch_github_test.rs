mod common;

use chrono::TimeZone;
use common::fake_github::{tar_gz, Entry, FakeGitHub};
use dots_core::fetch::{GitHub, LinkAt, RepoLink, Resolved};
use dots_core::Error;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const NOT_FOUND: &str = "Not found, or private. Sage reads public repositories only.";

fn link(at: LinkAt) -> RepoLink {
    RepoLink {
        owner: "acme".into(),
        repo: "house-tools".into(),
        at,
    }
}

fn client(fake: &FakeGitHub) -> GitHub {
    GitHub::at(&fake.api(), &fake.codeload())
}

fn commit_requests(fake: &FakeGitHub) -> Vec<String> {
    fake.requests()
        .into_iter()
        .filter(|r| r.contains("/commits/"))
        .collect()
}

fn resolved(commit: &str) -> Resolved {
    Resolved {
        owner: "acme".into(),
        repo: "house-tools".into(),
        commit: commit.into(),
        ref_name: Some("main".into()),
        folder: String::new(),
    }
}

#[tokio::test]
async fn head_resolves_the_default_tip() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "trunk");
    fake.commit("acme", "house-tools", "HEAD", SHA);
    let got = client(&fake).resolve(&link(LinkAt::Head)).await.unwrap();
    assert_eq!(got.owner, "acme");
    assert_eq!(got.repo, "house-tools");
    assert_eq!(got.commit, SHA);
    assert_eq!(got.ref_name.as_deref(), Some("trunk"));
    assert_eq!(got.folder, "");
}

#[tokio::test]
async fn a_tree_link_tries_the_longest_ref_first() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.commit("acme", "house-tools", "feat/x", SHA);
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("feat/x/plugins/a".into())))
        .await
        .unwrap();
    assert_eq!(got.commit, SHA);
    assert_eq!(got.ref_name.as_deref(), Some("feat/x"));
    assert_eq!(got.folder, "plugins/a");
    assert_eq!(
        commit_requests(&fake),
        vec![
            "GET /repos/acme/house-tools/commits/feat%2Fx%2Fplugins%2Fa",
            "GET /repos/acme/house-tools/commits/feat%2Fx%2Fplugins",
            "GET /repos/acme/house-tools/commits/feat%2Fx",
        ]
    );
}

#[tokio::test]
async fn at_most_six_refs_are_tried() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    let err = client(&fake)
        .resolve(&link(LinkAt::Tree("a/b/c/d/e/f/g/h/i".into())))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::NotFound(ref m) if m == NOT_FOUND),
        "{err:?}"
    );
    assert_eq!(commit_requests(&fake).len(), 6);
}

#[tokio::test]
async fn a_blob_link_gives_the_files_folder() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.commit("acme", "house-tools", "main", SHA);
    let got = client(&fake)
        .resolve(&link(LinkAt::Blob("main/plugins/a/.mcp.json".into())))
        .await
        .unwrap();
    assert_eq!(got.ref_name.as_deref(), Some("main"));
    assert_eq!(got.folder, "plugins/a");
    // The file name is never part of the ref.
    assert!(!commit_requests(&fake)
        .iter()
        .any(|r| r.contains(".mcp.json")));
}

#[tokio::test]
async fn a_commit_in_the_default_branch_is_taken() {
    for status in ["behind", "identical"] {
        let fake = FakeGitHub::start().await;
        fake.repo("acme", "house-tools", "main");
        fake.commit("acme", "house-tools", SHA, SHA);
        fake.compare("acme", "house-tools", SHA, status);
        let got = client(&fake)
            .resolve(&link(LinkAt::Commit(SHA.into())))
            .await
            .unwrap();
        assert_eq!(got.commit, SHA, "{status}");
        assert_eq!(got.ref_name, None, "{status}");
        assert_eq!(got.folder, "");
    }
}

#[tokio::test]
async fn a_commit_only_in_a_fork_is_refused() {
    for status in ["ahead", "diverged", "something-new"] {
        let fake = FakeGitHub::start().await;
        fake.repo("acme", "house-tools", "main");
        fake.commit("acme", "house-tools", SHA, SHA);
        fake.compare("acme", "house-tools", SHA, status);
        let err = client(&fake)
            .resolve(&link(LinkAt::Commit(SHA.into())))
            .await
            .unwrap_err();
        match err {
            Error::Invalid(m) => assert!(
                m.contains("is not in the main branch of acme/house-tools"),
                "{status}: {m}"
            ),
            other => panic!("{status}: {other:?}"),
        }
    }
    // The same check stands alone for a caller that holds the commit already.
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.compare("acme", "house-tools", SHA, "diverged");
    let err = client(&fake)
        .own_commit("acme", "house-tools", SHA)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err:?}");
    fake.compare("acme", "house-tools", SHA, "behind");
    client(&fake)
        .own_commit("acme", "house-tools", SHA)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_hex_ref_in_a_tree_link_is_checked_as_a_commit() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.commit("acme", "house-tools", "0123456", SHA);
    fake.compare("acme", "house-tools", SHA, "ahead");
    let err = client(&fake)
        .resolve(&link(LinkAt::Tree("0123456".into())))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err:?}");
    assert!(fake.requests().iter().any(|r| r.contains("/compare/")));

    fake.compare("acme", "house-tools", SHA, "behind");
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("0123456/plugins/a".into())))
        .await
        .unwrap();
    assert_eq!(got.commit, SHA);
    assert_eq!(got.ref_name, None);
    assert_eq!(got.folder, "plugins/a");
}

#[tokio::test]
async fn a_branch_named_like_hex_is_not_checked_when_the_sha_does_not_match() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.commit("acme", "house-tools", "deadbeef", SHA);
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("deadbeef".into())))
        .await
        .unwrap();
    assert_eq!(got.ref_name.as_deref(), Some("deadbeef"));
    assert!(!fake.requests().iter().any(|r| r.contains("/compare/")));
}

#[tokio::test]
async fn a_sha_that_is_not_forty_lower_case_hex_is_refused() {
    for bad in [
        "0123456789ABCDEF0123456789abcdef01234567",
        "0123456789abcdef0123456789abcdef0123456",
        "not-a-sha",
    ] {
        let fake = FakeGitHub::start().await;
        fake.repo("acme", "house-tools", "main");
        fake.commit("acme", "house-tools", "HEAD", bad);
        let err = client(&fake)
            .resolve(&link(LinkAt::Head))
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Other(_)), "{bad}: {err:?}");
    }
}

#[tokio::test]
async fn a_missing_repository_reads_not_found_or_private() {
    let fake = FakeGitHub::start().await;
    let err = client(&fake)
        .resolve(&link(LinkAt::Head))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::NotFound(ref m) if m == NOT_FOUND),
        "{err:?}"
    );

    // A 403 that is not the hourly limit reads the same.
    fake.fail("/repos/acme/house-tools/commits/HEAD", 403, &[]);
    let err = client(&fake)
        .resolve(&link(LinkAt::Head))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::NotFound(ref m) if m == NOT_FOUND),
        "{err:?}"
    );
    fake.fail(
        "/repos/acme/house-tools/commits/HEAD",
        403,
        &[("x-ratelimit-remaining", "12")],
    );
    let err = client(&fake)
        .resolve(&link(LinkAt::Head))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "{err:?}");
}

#[tokio::test]
async fn the_hourly_limit_names_its_end() {
    let fake = FakeGitHub::start().await;
    fake.fail(
        "/repos/acme/house-tools/commits/HEAD",
        403,
        &[
            ("x-ratelimit-remaining", "0"),
            ("x-ratelimit-reset", "1800000000"),
        ],
    );
    let at = chrono::Local
        .timestamp_opt(1_800_000_000, 0)
        .unwrap()
        .format("%H:%M")
        .to_string();
    let err = client(&fake)
        .resolve(&link(LinkAt::Head))
        .await
        .unwrap_err();
    match err {
        Error::Other(m) => assert_eq!(
            m,
            format!("GitHub's limit for this hour is used up; try again at {at}")
        ),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_hourly_limit_without_a_time() {
    let cases: [(u16, Vec<(&str, &str)>); 4] = [
        (403, vec![("x-ratelimit-remaining", "0")]),
        (
            403,
            vec![("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "abc")],
        ),
        (429, vec![]),
        (429, vec![("x-ratelimit-reset", "abc")]),
    ];
    for (status, headers) in cases {
        let fake = FakeGitHub::start().await;
        fake.fail("/repos/acme/house-tools/commits/HEAD", status, &headers);
        let err = client(&fake)
            .resolve(&link(LinkAt::Head))
            .await
            .unwrap_err();
        match err {
            Error::Other(m) => assert_eq!(
                m, "GitHub's limit for this hour is used up; try again later",
                "{status} {headers:?}"
            ),
            other => panic!("{status} {headers:?}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn redirects_stay_on_githubs_hosts() {
    let start = "/repos/acme/house-tools/commits/main";
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.commit("acme", "house-tools", "landed", SHA);

    // Up to three hops, each to an allowed host: followed.
    fake.redirect(start, &format!("{}/h1", fake.api()));
    fake.redirect("/h1", &format!("{}/h2", fake.codeload()));
    fake.redirect("/h2", "/repos/acme/house-tools/commits/landed");
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("main".into())))
        .await
        .unwrap();
    assert_eq!(got.commit, SHA);

    // A fourth hop is refused.
    fake.redirect("/h2", &format!("{}/h3", fake.api()));
    fake.redirect("/h3", "/repos/acme/house-tools/commits/landed");
    let err = client(&fake)
        .resolve(&link(LinkAt::Tree("main".into())))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Other(_)), "{err:?}");
    // `landed` was reached once, by the first chain, and not by the refused one.
    let landed = fake
        .requests()
        .iter()
        .filter(|r| r.ends_with("/commits/landed"))
        .count();
    assert_eq!(landed, 1);
}

#[tokio::test]
async fn a_redirect_to_another_place_is_not_requested() {
    let start = "/repos/acme/house-tools/commits/main";
    let fake = FakeGitHub::start().await;
    let other = FakeGitHub::start().await;
    other.repo("acme", "house-tools", "main");
    other.commit("acme", "house-tools", "main", SHA);
    let port = |base: String| base.rsplit(':').next().unwrap().to_string();
    let targets = [
        // another host
        format!(
            "http://localhost:{}/repos/acme/house-tools/commits/main",
            port(fake.api())
        ),
        // the same host on another port
        format!("{}/repos/acme/house-tools/commits/main", other.api()),
        // the same host and port over https
        format!(
            "https://127.0.0.1:{}/repos/acme/house-tools/commits/main",
            port(fake.api())
        ),
        // a user-info that makes another host look like ours
        format!(
            "http://127.0.0.1:{}@127.0.0.1:{}/x",
            port(fake.api()),
            port(other.api())
        ),
    ];
    for to in targets {
        fake.redirect(start, &to);
        let err = client(&fake)
            .resolve(&link(LinkAt::Tree("main".into())))
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Other(_)), "{to}: {err:?}");
        assert!(other.requests().is_empty(), "{to}: {:?}", other.requests());
    }
}

#[test]
fn the_real_client_allows_only_githubs_hosts_over_https() {
    let real = GitHub::new();
    for yes in [
        "https://api.github.com/repos/a/b",
        "https://codeload.github.com/a/b/tar.gz/x",
        "https://github.com/a/b",
        "https://api.github.com:443/x",
    ] {
        assert!(real.allows_url(yes), "{yes}");
    }
    for no in [
        "http://api.github.com/repos/a/b",
        "https://api.github.com:8443/x",
        "https://evil.example/x",
        "https://api.github.com.evil.example/x",
        "https://evil.example\\@api.github.com/x",
        "https://api.github.com@evil.example/x",
        "https://raw.githubusercontent.com/a/b/c",
        "ftp://api.github.com/x",
        "not a url",
    ] {
        assert!(!real.allows_url(no), "{no}");
    }
    let fake_api = "http://127.0.0.1:4000";
    let tests = GitHub::at(fake_api, "http://127.0.0.1:4001");
    assert!(tests.allows_url("http://127.0.0.1:4001/x"));
    assert!(!tests.allows_url("http://127.0.0.1:4002/x"));
    assert!(!tests.allows_url("https://api.github.com/x"));
}

#[tokio::test]
async fn no_request_carries_a_sign_in() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.commit("acme", "house-tools", "HEAD", SHA);
    fake.commit("acme", "house-tools", SHA, SHA);
    fake.compare("acme", "house-tools", SHA, "identical");
    fake.archive("acme", "house-tools", SHA, vec![1, 2, 3]);
    let gh = client(&fake);
    gh.resolve(&link(LinkAt::Head)).await.unwrap();
    gh.resolve(&link(LinkAt::Commit(SHA.into()))).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    gh.download(&resolved(SHA), &dir.path().join("a.tar.gz"), 1000)
        .await
        .unwrap();
    let requests = fake.requests();
    assert!(requests.len() >= 6, "{requests:?}");
    assert!(
        requests.iter().all(|r| !r.contains("authorization")),
        "{requests:?}"
    );
}

#[tokio::test]
async fn a_download_writes_the_archive() {
    let fake = FakeGitHub::start().await;
    let bytes = tar_gz(
        SHA,
        &[Entry::File("README.md", b"hello"), Entry::Dir("docs")],
    );
    fake.archive("acme", "house-tools", SHA, bytes.clone());
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.tar.gz");
    let written = client(&fake)
        .download(&resolved(SHA), &to, 1_000_000)
        .await
        .unwrap();
    assert_eq!(written, bytes.len() as u64);
    assert_eq!(std::fs::read(&to).unwrap(), bytes);
    assert!(fake
        .requests()
        .contains(&format!("GET /acme/house-tools/tar.gz/{SHA}")));
}

#[tokio::test]
async fn a_download_stops_at_the_cap() {
    let fake = FakeGitHub::start().await;
    let cap: u64 = 50 * 1024 * 1024;
    fake.archive("acme", "house-tools", SHA, vec![7u8; cap as usize + 1]);
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.tar.gz");
    let err = client(&fake)
        .download(&resolved(SHA), &to, cap)
        .await
        .unwrap_err();
    match err {
        Error::Other(m) => assert!(m.contains("50 MB"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(!to.exists());

    // Exactly the cap is accepted.
    fake.archive("acme", "house-tools", SHA, vec![7u8; cap as usize]);
    let written = client(&fake)
        .download(&resolved(SHA), &to, cap)
        .await
        .unwrap();
    assert_eq!(written, cap);
}

#[tokio::test]
async fn a_server_that_is_not_there_reads_could_not_reach_github() {
    let fake = FakeGitHub::start().await;
    let gh = client(&fake);
    drop(fake);
    let err = gh.resolve(&link(LinkAt::Head)).await.unwrap_err();
    match err {
        Error::Other(m) => assert!(m.contains("Could not reach GitHub"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_helper_writes_an_archive_as_codeload_does() {
    let long = "d/".repeat(70);
    let bytes = tar_gz(
        SHA,
        &[
            Entry::File("a.txt", b"hi"),
            Entry::Dir("docs"),
            Entry::Symlink("ln", "a.txt"),
            Entry::Hardlink("hl", "a.txt"),
            Entry::Fifo("pipe"),
            Entry::File("../evil", b"x"),
            Entry::File(&long, b"y"),
        ],
    );
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(&bytes[..]));
    let mut seen = Vec::new();
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        let kind = entry.header().entry_type();
        if kind == tar::EntryType::XGlobalHeader {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut entry, &mut text).unwrap();
            assert!(text.ends_with(&format!(" comment={SHA}\n")), "{text:?}");
            let (len, _) = text.split_once(' ').unwrap();
            assert_eq!(len.parse::<usize>().unwrap(), text.len());
        }
        seen.push((kind, entry.path_bytes().to_vec()));
    }
    let root = format!("repo-{SHA}");
    assert_eq!(seen[0].0, tar::EntryType::XGlobalHeader);
    assert_eq!(
        seen[1],
        (tar::EntryType::Directory, format!("{root}/").into_bytes())
    );
    assert_eq!(
        seen[2],
        (
            tar::EntryType::Regular,
            format!("{root}/a.txt").into_bytes()
        )
    );
    assert_eq!(seen[4].0, tar::EntryType::Symlink);
    assert_eq!(seen[5].0, tar::EntryType::Link);
    assert_eq!(seen[6].0, tar::EntryType::Fifo);
    assert_eq!(seen[7].1, format!("{root}/../evil").into_bytes());
    assert_eq!(seen[8].1, format!("{root}/{long}").into_bytes());
}
