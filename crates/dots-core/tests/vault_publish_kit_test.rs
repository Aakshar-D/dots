//! Reading and publishing an account's signed kit (account kit spec §3), against the fakes:
//! OpenBao and Infisical keep it beside the member list, SOPS can't be written, a kit is never
//! an entry, and no error holds the signed text or a token.

mod common;

use common::fake_infisical::FakeInfisical;
use common::fake_openbao::{Failure, FakeOpenBao};
use dots_core::vault::org::{
    http_client, BaoAuth, Infisical, InfisicalSettings, OpenBao, OpenBaoSettings, PublishError,
    Sops, SopsSettings, Source, SourceCreds, KIT_ENTRY,
};
use serde_json::json;
use zeroize::Zeroizing;

const TOKEN: &str = "hvs.tok-2c7d9e41";
const CLIENT_ID: &str = "ci-3b8e5d02";
const CLIENT_SECRET: &str = "cs-7a1f4c96";
const POLICY: &str = "signed-policy-4e19a7";
const ROSTER: &str = "signed-roster-90b3f2";
const KIT: &str = "signed-kit-6d02c8";
const KIT_2: &str = "signed-kit-second-a47e15";

fn z(s: &str) -> Zeroizing<String> {
    Zeroizing::new(s.to_string())
}

fn token() -> SourceCreds {
    SourceCreds::Token { token: z(TOKEN) }
}

fn machine() -> SourceCreds {
    SourceCreds::Machine {
        client_id: z(CLIENT_ID),
        client_secret: z(CLIENT_SECRET),
    }
}

fn assert_clean(e: &PublishError) {
    let text = format!("{e} {e:?}");
    for value in [TOKEN, CLIENT_SECRET, KIT, KIT_2] {
        assert!(!text.contains(value), "{text:?} holds {value:?}");
    }
}

async fn bao_fake() -> (FakeOpenBao, OpenBao) {
    let fake = FakeOpenBao::start().await;
    fake.put_env("secret", "dots", json!({ "API_KEY": "v" }));
    fake.put_policy("secret", "dots", POLICY);
    fake.allow_token(TOKEN, false);
    let bao = OpenBao::new(
        OpenBaoSettings {
            address: fake.address(),
            mount: "secret".into(),
            path: "dots".into(),
            auth: BaoAuth::Token,
            auth_mount: None,
            namespace: None,
        },
        http_client(),
    );
    (fake, bao)
}

async fn inf_fake() -> (FakeInfisical, Infisical) {
    let fake = FakeInfisical::start().await;
    fake.put_secret("proj", "dev", "/dots", "API_KEY", json!("v"));
    fake.put_policy("proj", "dev", "/dots", POLICY);
    fake.add_identity(CLIENT_ID, CLIENT_SECRET, 3600);
    let inf = Infisical::new(
        InfisicalSettings {
            site_url: fake.address(),
            project_id: "proj".into(),
            environment: "dev".into(),
            secret_path: "/dots".into(),
        },
        http_client(),
    );
    (fake, inf)
}

#[tokio::test]
async fn a_source_without_a_kit_has_none() {
    let (_fake, bao) = bao_fake().await;
    assert_eq!(bao.fetch(&token()).await.unwrap().kit, None);
    let (_fake, inf) = inf_fake().await;
    assert_eq!(inf.fetch(&machine()).await.unwrap().kit, None);
}

#[tokio::test]
async fn openbao_publish_then_fetch_reads_it() {
    let (fake, bao) = bao_fake().await;
    fake.put_roster("secret", "dots", ROSTER);
    bao.publish_kit(&token(), KIT).await.unwrap();
    let fetched = bao.fetch(&token()).await.unwrap();
    assert_eq!(fetched.kit.as_deref(), Some(KIT));
    // The member list is where it was, and the kit is not taken for a variable.
    assert_eq!(fetched.roster.as_deref(), Some(ROSTER));
    assert_eq!(fetched.entries.keys().collect::<Vec<_>>(), ["API_KEY"]);

    let write = fake
        .requests()
        .into_iter()
        .find(|s| s.method == "POST")
        .unwrap();
    assert_eq!(write.path, "/v1/secret/data/dots/kit");
    assert_eq!(write.token.as_deref(), Some(TOKEN));
    assert_eq!(write.body, Some(json!({ "data": { "DOTS_KIT": KIT } })));

    // A second publish replaces the first.
    bao.publish_kit(&token(), KIT_2).await.unwrap();
    let fetched = bao.fetch(&token()).await.unwrap();
    assert_eq!(fetched.kit.as_deref(), Some(KIT_2));
}

#[tokio::test]
async fn openbao_publish_denied_is_denied() {
    let (fake, bao) = bao_fake().await;
    fake.deny_writes("secret", "dots/kit");
    let e = bao.publish_kit(&token(), KIT).await.unwrap_err();
    assert_clean(&e);
    match e {
        PublishError::Denied(why) => assert!(why.contains("secret/data/dots/kit"), "{why}"),
        other => panic!("expected Denied, got {other:?}"),
    }
    // A member list may still be written: the two are apart.
    bao.publish_roster(&token(), ROSTER).await.unwrap();
}

#[tokio::test]
async fn openbao_trouble_is_not_a_missing_kit() {
    let (fake, bao) = bao_fake().await;
    bao.publish_kit(&token(), KIT).await.unwrap();
    fake.fail_next(Failure::Status(503), 1);
    let e = bao.publish_kit(&token(), KIT_2).await.unwrap_err();
    assert_clean(&e);
    assert!(matches!(e, PublishError::Unreachable(_)), "{e:?}");
    assert_eq!(bao.fetch(&token()).await.unwrap().kit.as_deref(), Some(KIT));
}

#[tokio::test]
async fn infisical_publish_creates_then_updates() {
    let (fake, inf) = inf_fake().await;
    fake.put_roster("proj", "dev", "/dots", ROSTER);
    inf.publish_kit(&machine(), KIT).await.unwrap();
    let fetched = inf.fetch(&machine()).await.unwrap();
    assert_eq!(fetched.kit.as_deref(), Some(KIT));
    assert_eq!(fetched.roster.as_deref(), Some(ROSTER));
    assert_eq!(fetched.entries.keys().collect::<Vec<_>>(), ["API_KEY"]);

    let calls = fake.calls();
    let writes: Vec<&String> = calls.iter().filter(|c| !c.starts_with("GET")).collect();
    assert_eq!(
        writes,
        [
            "POST /api/v1/auth/universal-auth/login",
            "PATCH /api/v4/secrets/DOTS_KIT",
            "POST /api/v4/secrets/DOTS_KIT",
        ]
    );
    let post = fake
        .requests()
        .into_iter()
        .rfind(|s| s.method == "POST" && s.path.ends_with("/DOTS_KIT"))
        .unwrap();
    assert_eq!(
        post.body,
        Some(json!({
            "projectId": "proj",
            "environment": "dev",
            "secretPath": "/dots/policy",
            "secretValue": KIT,
            "type": "shared",
        }))
    );

    // Now it exists: the next publish is a PATCH alone.
    fake.clear_requests();
    inf.publish_kit(&machine(), KIT_2).await.unwrap();
    assert_eq!(fake.calls(), ["PATCH /api/v4/secrets/DOTS_KIT"]);
    let fetched = inf.fetch(&machine()).await.unwrap();
    assert_eq!(fetched.kit.as_deref(), Some(KIT_2));
}

#[tokio::test]
async fn infisical_publish_denied_is_denied() {
    let (fake, inf) = inf_fake().await;
    fake.deny_writes();
    let e = inf.publish_kit(&machine(), KIT).await.unwrap_err();
    assert_clean(&e);
    assert!(matches!(e, PublishError::Denied(_)), "{e:?}");
}

#[tokio::test]
async fn a_kit_kept_among_the_entries_is_no_variable() {
    // An admin who put DOTS_KIT in the wrong folder gives no sol a variable of that name.
    let (fake, inf) = inf_fake().await;
    fake.put_secret("proj", "dev", "/dots", KIT_ENTRY, json!(KIT));
    let fetched = inf.fetch(&machine()).await.unwrap();
    assert_eq!(fetched.entries.keys().collect::<Vec<_>>(), ["API_KEY"]);
    assert_eq!(fetched.kit, None);

    let (fake, bao) = bao_fake().await;
    fake.put_env("secret", "dots", json!({ "API_KEY": "v", "dots_kit": KIT }));
    let fetched = bao.fetch(&token()).await.unwrap();
    assert_eq!(fetched.entries.keys().collect::<Vec<_>>(), ["API_KEY"]);
    assert_eq!(fetched.kit, None);
}

#[tokio::test]
async fn sops_publish_is_unsupported() {
    let sops = Sops::new(
        SopsSettings {
            location: "C:/nowhere/org.sops.json".into(),
        },
        http_client(),
    );
    let creds = SourceCreds::Age {
        identity: z("AGE-SECRET-KEY-1QQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQQ"),
    };
    let e = sops.publish_kit(&creds, KIT).await.unwrap_err();
    assert_eq!(e, PublishError::Unsupported);
}
