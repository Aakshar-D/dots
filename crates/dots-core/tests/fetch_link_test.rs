use dots_core::fetch::{parse_link, LinkAt, RepoLink};
use dots_core::Error;

fn ok(text: &str) -> RepoLink {
    parse_link(text).unwrap_or_else(|e| panic!("{text:?} should parse: {e}"))
}

fn refused(text: &str, part: &str) {
    match parse_link(text) {
        Err(Error::Invalid(m)) => assert!(
            m.contains(part),
            "{text:?}: message {m:?} should contain {part:?}"
        ),
        other => panic!("{text:?} should be refused, got {other:?}"),
    }
}

fn link(owner: &str, repo: &str, at: LinkAt) -> RepoLink {
    RepoLink {
        owner: owner.into(),
        repo: repo.into(),
        at,
    }
}

#[test]
fn accepts_the_four_forms() {
    let root = "https://github.com/acme/tools";
    assert_eq!(ok(root), link("acme", "tools", LinkAt::Head));
    assert_eq!(
        ok(&format!("{root}.git")),
        link("acme", "tools", LinkAt::Head)
    );
    assert_eq!(ok(&format!("{root}/")), link("acme", "tools", LinkAt::Head));
    assert_eq!(
        ok(&format!("{root}/tree/main")),
        link("acme", "tools", LinkAt::Tree("main".into()))
    );
    assert_eq!(
        ok(&format!("{root}/tree/feat/x/plugins/a")),
        link("acme", "tools", LinkAt::Tree("feat/x/plugins/a".into()))
    );
    assert_eq!(
        ok(&format!("{root}/tree/main/")),
        link("acme", "tools", LinkAt::Tree("main".into()))
    );
    assert_eq!(
        ok(&format!("{root}/blob/main/plugins/a/.mcp.json")),
        link(
            "acme",
            "tools",
            LinkAt::Blob("main/plugins/a/.mcp.json".into())
        )
    );
    assert_eq!(
        ok(&format!("{root}/commit/1A2B3C4")),
        link("acme", "tools", LinkAt::Commit("1a2b3c4".into()))
    );
    assert_eq!(ok(root).source(), "https://github.com/acme/tools");
    // Normalised, then plainly github.com.
    assert_eq!(
        ok("HTTPS://GitHub.COM/acme/tools"),
        link("acme", "tools", LinkAt::Head)
    );
    assert_eq!(
        ok("https://github.com:443/acme/tools"),
        link("acme", "tools", LinkAt::Head)
    );
    // Percent-encoded names are decoded before they are judged.
    assert_eq!(
        ok("https://github.com/acme/tree%2Dx"),
        link("acme", "tree-x", LinkAt::Head)
    );
}

#[test]
fn refuses_another_scheme() {
    refused("http://github.com/a/b", "must start with https://");
    refused("ftp://github.com/a/b", "must start with https://");
    refused("github.com/a/b", "must start with https://");
    refused("git@github.com:a/b.git", "must start with https://");
    refused("", "must start with https://");
}

#[test]
fn refuses_another_host() {
    for text in [
        "https://github.com.evil.example/a/b",
        "https://www.github.com/a/b",
        "https://gist.github.com/a/b",
        "https://evil.example\\@github.com/a/b",
        "https://github.com@evil.example/a/b",
        // A trailing dot is a different name to the client.
        "https://github.com./a/b",
        // An internationalised look-alike resolves to a punycode host.
        "https://gіthub.com/a/b",
        "https://githu\u{0431}.com/a/b",
        "https://127.0.0.1/a/b",
        "https://[::1]/a/b",
    ] {
        refused(text, "is not on github.com");
    }
}

#[test]
fn refuses_sign_in_port_query_fragment() {
    refused("https://user:pw@github.com/a/b", "sign-in");
    refused("https://user@github.com/a/b", "sign-in");
    refused("https://github.com:8443/a/b", "port");
    refused("https://github.com/a/b?x=1", "? part");
    refused("https://github.com/a/b?", "? part");
    refused("https://github.com/a/b#frag", "# part");
    refused("https://github.com/a/b/tree/main#readme", "# part");
}

#[test]
fn refuses_bad_names() {
    for text in [
        "https://github.com/a..b/c",
        "https://github.com/-a/c",
        "https://github.com/a_b/c",
        // After the `.git` strip these are the repository names `.` and `..`.
        "https://github.com/a/..git",
        "https://github.com/a/...git",
        "https://github.com/a/.git",
        "https://github.com/a/b%20c",
        &format!("https://github.com/a/{}", "r".repeat(101)),
        &format!("https://github.com/{}/r", "o".repeat(40)),
    ] {
        refused(text, "GitHub does not allow");
    }
    // The URL parser collapses dot segments first, so fewer than two segments remain.
    for text in [
        "https://github.com/a/.",
        "https://github.com/a/..",
        "https://github.com/a/%2e%2e",
        "https://github.com/a/%2E",
    ] {
        refused(text, "not a repository, folder, file or commit link");
    }
    // Exact edges are fine.
    ok(&format!("https://github.com/a/{}", "r".repeat(100)));
    ok(&format!("https://github.com/{}/r", "o".repeat(39)));
    // A decoded separator or control character inside a segment is refused.
    refused(
        "https://github.com/a/b/tree/main/x%2Fy",
        "not a repository, folder, file or commit link",
    );
    refused(
        "https://github.com/a/b/tree/main/x%5Cy",
        "not a repository, folder, file or commit link",
    );
    refused(
        "https://github.com/a/b/tree/main/x%00y",
        "not a repository, folder, file or commit link",
    );
    refused(
        "https://github.com/a/b/tree/main/x%0Ay",
        "not a repository, folder, file or commit link",
    );
    refused(
        "https://github.com/a/b/tree/main/%ff",
        "not a repository, folder, file or commit link",
    );
    refused(
        "https://github.com/a/b/tree/main//x",
        "not a repository, folder, file or commit link",
    );
    // A character that changes how text looks without showing: bidi, zero-width, a tag.
    for hidden in [
        "https://github.com/a/b/tree/main/x%E2%80%AEy",
        "https://github.com/a/b/tree/ma%E2%80%8Bin/x",
        "https://github.com/a/b/blob/main/x/%F3%A0%81%81.md",
        "https://github.com/a/b/tree/main/x\u{2066}y",
    ] {
        refused(hidden, "not a repository, folder, file or commit link");
    }
}

#[test]
fn refuses_other_paths() {
    let msg = "not a repository, folder, file or commit link";
    refused("https://github.com/", msg);
    refused("https://github.com", msg);
    refused("https://github.com/a", msg);
    refused("https://github.com/a/b/issues/1", msg);
    refused("https://github.com/a/b/tree", msg);
    refused("https://github.com/a/b/tree/", msg);
    refused("https://github.com/a/b/blob", msg);
    refused("https://github.com/a/b/blob/main", msg);
    refused("https://github.com/a/b/commit", msg);
    refused("https://github.com/a/b/commit/xyz", msg);
    refused("https://github.com/a/b/commit/abc", msg);
    refused("https://github.com/a/b/commit/1a2b3c4/extra", msg);
    refused(
        &format!("https://github.com/a/b/commit/{}", "a".repeat(41)),
        msg,
    );
    ok(&format!("https://github.com/a/b/commit/{}", "a".repeat(40)));
    ok("https://github.com/a/b/commit/abcdef1");
}

#[test]
fn trims_surrounding_space() {
    assert_eq!(
        ok("  https://github.com/acme/tools \n"),
        link("acme", "tools", LinkAt::Head)
    );
    // Whitespace inside is not repaired by the URL parser; it is refused.
    refused(
        "https://github.com/acme/to\nols",
        "not a repository, folder, file or commit link",
    );
    refused(
        "https://github.com/acme/to ols",
        "not a repository, folder, file or commit link",
    );
}
