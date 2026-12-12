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

fn ref_requests(fake: &FakeGitHub) -> Vec<String> {
    fake.requests()
        .into_iter()
        .filter(|r| r.contains("/git/ref/"))
        .collect()
}

fn sha_n(n: u64) -> String {
    format!("{n:040x}")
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
    fake.branch("acme", "house-tools", "trunk", SHA);
    let got = client(&fake).resolve(&link(LinkAt::Head)).await.unwrap();
    assert_eq!(got.owner, "acme");
    assert_eq!(got.repo, "house-tools");
    assert_eq!(got.commit, SHA);
    assert_eq!(got.ref_name.as_deref(), Some("trunk"));
    assert_eq!(got.folder, "");
    // No general `commits/<ref>` call exists any more.
    assert!(commit_requests(&fake).is_empty());
}

#[tokio::test]
async fn a_tree_link_tries_the_longest_ref_first() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.branch("acme", "house-tools", "feat/x", SHA);
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("feat/x/plugins/a".into())))
        .await
        .unwrap();
    assert_eq!(got.commit, SHA);
    assert_eq!(got.ref_name.as_deref(), Some("feat/x"));
    assert_eq!(got.folder, "plugins/a");
    let base = "GET /repos/acme/house-tools/git/ref";
    assert_eq!(
        ref_requests(&fake),
        vec![
            format!("{base}/heads/feat/x/plugins/a"),
            format!("{base}/tags/feat/x/plugins/a"),
            format!("{base}/heads/feat/x/plugins"),
            format!("{base}/tags/feat/x/plugins"),
            format!("{base}/heads/feat/x"),
        ]
    );
}

#[tokio::test]
async fn an_empty_repository_is_named() {
    // GitHub answers a ref of an empty repository with 409.
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.fail("/repos/acme/house-tools/git/ref/heads/main", 409, &[]);
    let err = client(&fake)
        .resolve(&link(LinkAt::Head))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::NotFound(ref m) if m == "This repository is empty."),
        "{err:?}"
    );
}

#[tokio::test]
async fn a_ref_github_cannot_process_is_not_a_ref() {
    // A 422 on one candidate: the shorter one is tried next.
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.branch("acme", "house-tools", "feat", SHA);
    fake.fail("/repos/acme/house-tools/git/ref/heads/feat/x", 422, &[]);
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("feat/x".into())))
        .await
        .unwrap();
    assert_eq!(got.ref_name.as_deref(), Some("feat"));
    assert_eq!(got.folder, "x");
}

#[tokio::test]
async fn an_answer_is_read_to_1_mib_at_most() {
    // 2 MiB of JSON for the repository, sent without a length.
    let fake = FakeGitHub::start().await;
    let big = format!(
        r#"{{"default_branch":"main","pad":"{}"}}"#,
        "x".repeat(2 * 1024 * 1024)
    );
    fake.body("/repos/acme/house-tools", big.into_bytes());
    fake.branch("acme", "house-tools", "main", SHA);
    let err = client(&fake)
        .resolve(&link(LinkAt::Head))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Other(ref m) if m.contains("cannot read")),
        "{err:?}"
    );
    // A commit id answer is 40 hex: 2 MiB of it is not read either.
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.body(
        "/repos/acme/house-tools/commits/0123456",
        "0".repeat(2 * 1024 * 1024).into_bytes(),
    );
    let err = client(&fake)
        .resolve(&link(LinkAt::Commit("0123456".into())))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Other(ref m) if m.contains("cannot read")),
        "{err:?}"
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
    let heads = ref_requests(&fake)
        .iter()
        .filter(|r| r.contains("/heads/"))
        .count();
    assert_eq!(heads, 6);
    assert!(commit_requests(&fake).is_empty());
}

#[tokio::test]
async fn a_blob_link_gives_the_files_folder() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.branch("acme", "house-tools", "main", SHA);
    let got = client(&fake)
        .resolve(&link(LinkAt::Blob("main/plugins/a/.mcp.json".into())))
        .await
        .unwrap();
    assert_eq!(got.ref_name.as_deref(), Some("main"));
    assert_eq!(got.folder, "plugins/a");
    // The file name is never part of the ref.
    assert!(!fake.requests().iter().any(|r| r.contains(".mcp.json")));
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
    fake.branch("acme", "house-tools", "deadbeef", SHA);
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("deadbeef".into())))
        .await
        .unwrap();
    assert_eq!(got.ref_name.as_deref(), Some("deadbeef"));
    assert_eq!(got.commit, SHA);
    let requests = fake.requests();
    assert!(!requests.iter().any(|r| r.contains("/compare/")));
    assert!(!requests.iter().any(|r| r.contains("/commits/")));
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
        fake.branch("acme", "house-tools", "main", bad);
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
    fake.fail("/repos/acme/house-tools", 403, &[]);
    let err = client(&fake)
        .resolve(&link(LinkAt::Head))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::NotFound(ref m) if m == NOT_FOUND),
        "{err:?}"
    );
    fake.fail(
        "/repos/acme/house-tools",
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
        "/repos/acme/house-tools",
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
        fake.fail("/repos/acme/house-tools", status, &headers);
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
    let start = "/repos/acme/house-tools/git/ref/heads/main";
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    // What the redirects lead to answers for `main`, as the ref asked about.
    fake.ref_answering(
        "acme",
        "house-tools",
        "refs/heads/landed",
        "refs/heads/main",
        SHA,
    );

    // Up to three hops, each to an allowed host: followed.
    fake.redirect(start, &format!("{}/h1", fake.api()));
    fake.redirect("/h1", &format!("{}/h2", fake.codeload()));
    fake.redirect("/h2", "/repos/acme/house-tools/git/ref/heads/landed");
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("main".into())))
        .await
        .unwrap();
    assert_eq!(got.commit, SHA);

    // A fourth hop is refused.
    fake.redirect("/h2", &format!("{}/h3", fake.api()));
    fake.redirect("/h3", "/repos/acme/house-tools/git/ref/heads/landed");
    let err = client(&fake)
        .resolve(&link(LinkAt::Tree("main".into())))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Other(_)), "{err:?}");
    // `landed` was reached once, by the first chain, and not by the refused one.
    let landed = fake
        .requests()
        .iter()
        .filter(|r| r.ends_with("/heads/landed"))
        .count();
    assert_eq!(landed, 1);
}

#[tokio::test]
async fn a_redirect_to_another_place_is_not_requested() {
    let start = "/repos/acme/house-tools/git/ref/heads/main";
    let fake = FakeGitHub::start().await;
    let other = FakeGitHub::start().await;
    other.repo("acme", "house-tools", "main");
    other.branch("acme", "house-tools", "main", SHA);
    let port = |base: String| base.rsplit(':').next().unwrap().to_string();
    let targets = [
        // another host
        format!(
            "http://localhost:{}/repos/acme/house-tools/git/ref/heads/main",
            port(fake.api())
        ),
        // the same host on another port
        format!("{}/repos/acme/house-tools/git/ref/heads/main", other.api()),
        // the same host and port over https
        format!(
            "https://127.0.0.1:{}/repos/acme/house-tools/git/ref/heads/main",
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
    fake.branch("acme", "house-tools", "main", SHA);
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
    // Codeload sends the archive chunked, with no length: the count of the bytes that arrive is
    // what stops it, after part of it is already on disk.
    let fake = FakeGitHub::start().await;
    let cap: u64 = 40_000;
    fake.archive_streamed("acme", "house-tools", SHA, vec![7u8; 100_000]);
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.tar.gz");
    let err = client(&fake)
        .download(&resolved(SHA), &to, cap)
        .await
        .unwrap_err();
    match err {
        Error::Other(m) => assert!(m.contains("MB"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(!to.exists(), "the partial file should be removed");

    // One byte over the cap stops it; exactly the cap does not.
    fake.archive_streamed("acme", "house-tools", SHA, vec![7u8; cap as usize + 1]);
    assert!(client(&fake)
        .download(&resolved(SHA), &to, cap)
        .await
        .is_err());
    assert!(!to.exists());
    fake.archive_streamed("acme", "house-tools", SHA, vec![7u8; cap as usize]);
    let written = client(&fake)
        .download(&resolved(SHA), &to, cap)
        .await
        .unwrap();
    assert_eq!(written, cap);
    assert_eq!(std::fs::metadata(&to).unwrap().len(), cap);
}

#[tokio::test]
async fn a_download_over_the_cap_by_its_length_is_refused_before_any_file() {
    // The default limit reads "50 MB". The body is zeros, so the memory is not touched.
    let fake = FakeGitHub::start().await;
    let cap: u64 = 50 * 1024 * 1024;
    fake.archive("acme", "house-tools", SHA, vec![0u8; cap as usize + 1]);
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
}

#[tokio::test]
async fn a_download_that_breaks_leaves_no_file() {
    let fake = FakeGitHub::start().await;
    fake.archive_broken("acme", "house-tools", SHA, vec![7u8; 50_000]);
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("a.tar.gz");
    let err = client(&fake)
        .download(&resolved(SHA), &to, 1_000_000)
        .await
        .unwrap_err();
    match err {
        Error::Other(m) => assert!(m.contains("Could not reach GitHub"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(!to.exists());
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

#[tokio::test]
async fn a_pull_request_head_is_not_a_ref() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    // GitHub serves a pull request's head, a fork's commit, under the parent's name.
    fake.git_ref("acme", "house-tools", "refs/pull/7/head", SHA, "commit");
    fake.commit("acme", "house-tools", "pull/7/head", SHA);
    fake.commit("acme", "house-tools", "refs/pull/7/head", SHA);
    for text in ["pull/7/head/plugins/a", "refs/pull/7/head"] {
        let err = client(&fake)
            .resolve(&link(LinkAt::Tree(text.into())))
            .await
            .unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{text}: {err:?}");
    }
    let requests = fake.requests();
    assert!(
        !requests.iter().any(|r| r.contains("/commits/")),
        "{requests:?}"
    );
    assert!(
        !requests.iter().any(|r| r.contains("/git/ref/pull")),
        "{requests:?}"
    );
    assert!(
        !requests.iter().any(|r| r.contains("/git/ref/refs")),
        "{requests:?}"
    );
}

#[tokio::test]
async fn revision_syntax_is_not_a_ref() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.branch("acme", "house-tools", "main", SHA);
    for name in ["main~1", "main^0", "abcd"] {
        fake.commit("acme", "house-tools", name, SHA);
        let err = client(&fake)
            .resolve(&link(LinkAt::Tree(name.into())))
            .await
            .unwrap_err();
        assert!(matches!(err, Error::NotFound(_)), "{name}: {err:?}");
    }
    assert!(commit_requests(&fake).is_empty(), "{:?}", fake.requests());
}

#[tokio::test]
async fn a_ref_answer_with_another_name_is_not_taken() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.ref_answering(
        "acme",
        "house-tools",
        "refs/heads/main",
        "refs/heads/main-old",
        SHA,
    );
    let err = client(&fake)
        .resolve(&link(LinkAt::Tree("main".into())))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "{err:?}");
}

#[tokio::test]
async fn an_annotated_tag_is_followed_to_its_commit() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.annotated_tag("acme", "house-tools", "v1.0.0", &sha_n(1), SHA, "commit");
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("v1.0.0/plugins/a".into())))
        .await
        .unwrap();
    assert_eq!(got.commit, SHA);
    assert_eq!(got.ref_name.as_deref(), Some("v1.0.0"));
    assert_eq!(got.folder, "plugins/a");
    assert!(fake.requests().contains(&format!(
        "GET /repos/acme/house-tools/git/tags/{}",
        sha_n(1)
    )));
}

#[tokio::test]
async fn a_tag_chain_longer_than_three_is_refused() {
    // The ref points at tag object 1; each hop reads one tag object.
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.annotated_tag("acme", "house-tools", "v1", &sha_n(1), &sha_n(2), "tag");
    fake.tag_object("acme", "house-tools", &sha_n(2), &sha_n(3), "tag");
    // Three hops reach a commit: taken.
    fake.tag_object("acme", "house-tools", &sha_n(3), SHA, "commit");
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("v1".into())))
        .await
        .unwrap();
    assert_eq!(got.commit, SHA);
    // A fourth hop is refused.
    fake.tag_object("acme", "house-tools", &sha_n(3), &sha_n(4), "tag");
    fake.tag_object("acme", "house-tools", &sha_n(4), SHA, "commit");
    let err = client(&fake)
        .resolve(&link(LinkAt::Tree("v1".into())))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Other(_)), "{err:?}");
    // A tag of something that is not a commit is refused too.
    fake.annotated_tag(
        "acme",
        "house-tools",
        "blobby",
        &sha_n(9),
        &sha_n(8),
        "blob",
    );
    let err = client(&fake)
        .resolve(&link(LinkAt::Tree("blobby".into())))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Other(_)), "{err:?}");
}

#[tokio::test]
async fn a_tag_is_tried_after_a_branch() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.tag("acme", "house-tools", "v1.0.0", SHA);
    let got = client(&fake)
        .resolve(&link(LinkAt::Tree("v1.0.0".into())))
        .await
        .unwrap();
    assert_eq!(got.commit, SHA);
    assert_eq!(got.ref_name.as_deref(), Some("v1.0.0"));
    let base = "GET /repos/acme/house-tools/git/ref";
    assert_eq!(
        ref_requests(&fake),
        vec![
            format!("{base}/heads/v1.0.0"),
            format!("{base}/tags/v1.0.0")
        ]
    );
}

#[tokio::test]
async fn resolve_has_one_budget() {
    let fake = FakeGitHub::start().await;
    fake.repo("acme", "house-tools", "main");
    fake.delay(300);
    let gh = client(&fake).with_budget(std::time::Duration::from_millis(700));
    let started = std::time::Instant::now();
    let err = gh
        .resolve(&link(LinkAt::Tree("a/b/c/d/e/f".into())))
        .await
        .unwrap_err();
    match err {
        Error::Other(m) => assert!(m.contains("Could not reach GitHub"), "{m}"),
        other => panic!("{other:?}"),
    }
    // Twelve requests of 300 ms would take far longer than the budget.
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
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
