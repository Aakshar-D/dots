//! The orgs joined on this PC, held in memory (env vault spec §6.1, §6.2 and §6.4): joining one
//! with a join code, changing its settings, leaving it, and fetching its entries and policy,
//! with what each outcome of a fetch does to the offline copy. The resolver reads org values
//! from here with `view`: the policy and the values of one fetch, together.
//!
//! Each org has a status. A fetch that works makes it `Connected`. A source that refuses the
//! person's sign-in details makes it `Revoked`, and wipes its values. A source that cannot be
//! reached makes it `Offline`, and one that answers with something Dots cannot use, or with a
//! policy Dots refuses, makes it `PolicyInvalid`: both keep the last good copy until
//! `offline_hours` after the last good fetch, when it becomes `Expired`. A Connected org's values
//! do not run out: a run's start refreshes an org whose last good fetch is older than
//! `refresh_minutes` first, and a failed fetch then applies the expiry.
//!
//! The values sit behind a `RwLock` that no one holds across an `await`. Changes to one org
//! (join, update, refresh, remove) take that org's own async lock, so two of them never
//! interleave, while lookups and listings go on during a fetch.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

use super::join::{
    check_org_id, key_fingerprint, parse_join_code, same_policy_key, shown_address, BaoAuth,
    InviteOffer, JoinCode,
};
use super::members::{changed_text, draft_stand, DraftStand};
use super::offline::{delete_offline, read_offline, write_offline, OfflineCopy, Protector};
use super::policy::{AuditTarget, OrgPolicy, PersonalMode, PolicyError, RosterMode, UseRules};
use super::row::{MemberRow, OrgRow, PendingRequest};
use super::signed::verify_policy;
use super::sources::sops::{self, NOT_A_RECIPIENT};
use super::sources::{source_for, Fetched, Source, SourceCreds, SourceError};
use super::SourceSettings;
use crate::accounts::{
    make_request, open_accepted_roster, roster_hash, verify_roster, Membership, NotMember, Role,
    Roster, RosterError, WorkspaceRole,
};
use crate::model::DotRef;
use crate::scheduler::Clock;
use crate::store::Store;
use crate::vault::audit::record::{REASON_DENIED, REASON_OFFLINE_COPY, REASON_REMOVED};
use crate::vault::audit::{Audit, Event, Happened, OrgAudit, Usage};
use crate::vault::entries::EntryKind;
use crate::vault::grants::dots_granting;
use crate::vault::redact;
use crate::vault::resolve::DotScope;
use crate::vault::secrets::SecretStore;
use crate::{Error, Result};

/// Makes the source adapter for an org's settings. The default is `source_for` with the
/// service's HTTP client; a test can pass a source that answers as it likes.
pub type SourceFactory = Arc<dyn Fn(&SourceSettings) -> Box<dyn Source> + Send + Sync>;

/// What `status_text` says for a SOPS join that waits for the admin.
const PENDING_TEXT: &str = "waiting for the admin to add this PC's key";

/// How long `refresh_if_stale` waits after a failed fetch before it tries again. Without it, a
/// source that hangs would make every run start wait for the HTTP timeout. **Refresh** and the
/// timers do not wait.
pub const RETRY_AFTER: Duration = Duration::minutes(5);

/// How the line of `JoinPreview::changes` that warns of a new policy key starts. The app asks
/// the person before an Update that brings one.
pub const KEY_CHANGE: &str = "the policy key changes";

/// How far ahead of the clock a saved copy's fetch time may be at load. Further ahead, the clock
/// was wrong when the copy was written (or has been put back since), so `offline_hours` can't be
/// counted from it and the copy is treated as expired.
const COPY_CLOCK_SKEW: Duration = Duration::minutes(5);

/// Where an org stands. It is tagged `status`, so an `OrgSummary` reads
/// `"status": "offline", "until": "…"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum OrgStatus {
    /// The last fetch worked.
    Connected,
    /// The source could not be reached. The org resolves from its offline copy until `until`,
    /// RFC 3339; `None` when there is no copy.
    Offline { until: Option<String> },
    /// The source refused the person's sign-in details. The copy and the values are wiped.
    Revoked,
    /// The source answered with something Dots cannot use, the policy was refused, or the org's
    /// settings are damaged. The last good copy, if any, is used until it expires.
    PolicyInvalid { error: String },
    /// The offline copy ran out: `offline_hours` passed since the last good fetch.
    Expired,
    /// A SOPS join waiting for the admin to add this PC's key as a recipient. The org is not
    /// joined, so `summaries` leaves it out.
    Pending,
}

/// An org as Settings shows it. It never holds a value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgSummary {
    pub id: String,
    pub name: String,
    /// `openbao`, `infisical` or `sops`; empty when the org's settings are damaged.
    pub source_kind: String,
    /// The address, the site or the file location, as `shown_address` shows it: no URL's user
    /// name, password, query or fragment.
    pub address: String,
    /// The policy key's fingerprint (`key_fingerprint`): a digest of the whole key, 32
    /// upper-case hex digits in groups of 4.
    pub key_fingerprint: String,
    #[serde(flatten)]
    pub status: OrgStatus,
    /// The status in plain words, with why the last fetch failed.
    pub status_text: String,
    /// The last good fetch, RFC 3339.
    pub last_fetch_at: Option<String>,
    /// Until when the offline copy may be used, RFC 3339; `None` when there is no copy.
    pub copy_until: Option<String>,
    /// The accepted policy in plain words (`OrgPolicy::summary`).
    pub policy_summary: Vec<String>,
    /// The accepted policy's `personal` mode, which says whether a dot of the org may read a
    /// Personal entry (the dot editor's name pickers); `None` while no policy is accepted.
    pub personal_mode: Option<PersonalMode>,
    /// The accepted policy's `shell_secrets`: whether a dot's shell may be given a secret.
    /// False while no policy is accepted.
    pub shell_secrets: bool,
    /// The accepted policy's `use` globs, which say which names a dot of the org may be granted
    /// (the shell's name picker leaves out the rest); `None` while no policy is accepted.
    pub use_rules: Option<UseRules>,
    /// This PC's place on the account's member list (members spec §6.4).
    pub membership: Membership,
    /// This PC's role on the list, while `active`.
    pub role: Option<Role>,
    /// The `seq` of the last member list accepted; `None` before the first.
    pub roster_seq: Option<u64>,
    /// Why the last member list fetched was not accepted, while the one before it is kept.
    pub roster_error: Option<String>,
    /// How many members the kept list has; `None` when no list is kept.
    pub member_count: Option<u32>,
    /// The words a run of the account's dots is refused with while this PC is not on the member
    /// list (waiting, its Dots ID changed, or removed); `None` otherwise.
    pub not_member_text: Option<String>,
    /// The request code this PC made for the account, while it waits to be added (accounts
    /// spec §6.5): the person sends it to an Admin. `None` otherwise.
    pub request_code: Option<String>,
}

/// What a join code would join or change, shown before anything is fetched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinPreview {
    pub org_id: String,
    pub name: String,
    pub source_kind: String,
    pub address: String,
    pub key_fingerprint: String,
    /// How an OpenBao code signs in, so the UI asks for a token or a username and password.
    /// `None` for Infisical (a machine identity) and SOPS (this PC's key).
    pub auth: Option<BaoAuth>,
    /// The org is joined already: the code goes through **Update**.
    pub existing: bool,
    /// For **Update**, what the code changes, in plain words. A new policy key gets a warning.
    pub changes: Vec<String>,
    /// For **Update**, the code brings another policy key: the last line of `changes` warns of
    /// it.
    pub key_changed: bool,
    /// For **Update**, the code changes an OpenBao or Infisical source's settings, or the kind
    /// of source: the saved sign-in details are not sent to it, so the person gives them again.
    /// A SOPS file's new location keeps this PC's key.
    pub source_changed: bool,
    /// The role this code offers as a personal invite; `None` for a plain code.
    pub invite: Option<InviteOffer>,
}

/// One org entry for the Env tab. A secret's `value` is always `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgEntry {
    pub name: String,
    pub kind: EntryKind,
    pub value: Option<String>,
    /// A Personal entry of the same name can't take its place: the policy's `personal` is
    /// `deny`, or `fallback` (the org has the name).
    pub locked: bool,
    /// The org's dots that grant this name (the Env tab's "used by").
    pub used_by: Vec<DotRef>,
}

/// An org's answer for one name, for the resolver. Every case but `Value` and `NotDefined` is
/// why the org can't give values at all, one per `Unresolved` reason.
#[derive(Clone, PartialEq, Eq)]
pub enum OrgLookup {
    /// The org's value, and whether its policy makes the entry plain.
    Value {
        value: Zeroizing<String>,
        is_plain: bool,
    },
    /// The org gives values, but has no entry of that name.
    NotDefined,
    /// The offline copy ran out.
    Expired,
    /// The source refused the person's sign-in details.
    Revoked,
    /// No accepted policy and no good copy: the error, for "policy invalid: <error>".
    PolicyInvalid(String),
    /// The source can't be reached and there is no copy.
    Offline,
    /// No org of that id is joined on this PC.
    Removed,
    /// This PC is not on the account's member list, and why (members spec §6.4).
    NotMember(NotMember),
}

impl std::fmt::Debug for OrgLookup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Value { is_plain, .. } => f
                .debug_struct("Value")
                .field("is_plain", is_plain)
                .finish_non_exhaustive(),
            Self::NotDefined => f.write_str("NotDefined"),
            Self::Expired => f.write_str("Expired"),
            Self::Revoked => f.write_str("Revoked"),
            Self::PolicyInvalid(error) => f.debug_tuple("PolicyInvalid").field(error).finish(),
            Self::Offline => f.write_str("Offline"),
            Self::Removed => f.write_str("Removed"),
            Self::NotMember(why) => f.debug_tuple("NotMember").field(why).finish(),
        }
    }
}

/// An org's accepted policy and its answers for some names, read together (`Orgs::view`), so
/// a refresh can't pair a value of one fetch with the policy of another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgView {
    /// The policy accepted with the values; `None` when the org has none (not joined, or its
    /// settings are damaged).
    pub policy: Option<OrgPolicy>,
    /// One answer per name asked, in the order asked, as `lookup` gives it.
    pub lookups: Vec<OrgLookup>,
}

/// The orgs joined on this PC. Cheap to clone: every clone shares one state.
#[derive(Clone)]
pub struct Orgs {
    inner: Arc<Inner>,
}

struct Inner {
    store: Store,
    secrets: Arc<dyn SecretStore>,
    protector: Arc<dyn Protector>,
    /// `data_dir/vault`, where the offline copies are.
    dir: PathBuf,
    clock: Arc<dyn Clock>,
    sources: RwLock<SourceFactory>,
    orgs: RwLock<BTreeMap<String, Slot>>,
    /// One lock per org id, taken by whatever changes that org.
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// When each org's last fetch failed, if the last one did. In memory only.
    failed_at: Mutex<HashMap<String, DateTime<Utc>>>,
    /// The audit writer: a record for each fetch outcome, and for each resolution in an org.
    audit: Audit,
    /// Who each org's source knows this PC as, from the sign-in details last used.
    identities: Mutex<HashMap<String, Option<String>>>,
    /// The `audit` of each org's last accepted policy, as the store keeps it (`audit_target`):
    /// what its records go by while no policy is in memory (no saved copy after a restart, or
    /// damaged settings).
    audit_targets: Mutex<HashMap<String, AuditTarget>>,
}

enum Slot {
    Joined(Box<Joined>),
    /// A row whose settings don't read, or one a Remove did not finish. It gives no values
    /// until it is removed. `source` is its source kind, when that reads, for its records.
    Damaged {
        name: String,
        error: String,
        source: Option<String>,
    },
    /// A SOPS join that waits for the admin, with the code it was tried with. In memory only.
    Pending(Box<JoinCode>),
}

struct Joined {
    row: OrgRow,
    /// Kept, so a source's login is reused from one fetch to the next.
    source: Arc<dyn Source>,
    /// The policy accepted with `entries`, or with the last good fetch.
    policy: Option<OrgPolicy>,
    /// The values the org gives now; `None` when it gives none.
    entries: Option<BTreeMap<String, Zeroizing<String>>>,
    /// When the offline copy on disk runs out; `None` when there is none. Only set with
    /// `entries`.
    copy_until: Option<DateTime<Utc>>,
    status: OrgStatus,
    /// Why the last fetch failed, for `Offline` and `Revoked`.
    reason: Option<String>,
    /// The last member list accepted, kept while a newer one is missing or refused (members
    /// spec §6.4); `None` when there is none, or under a policy that asks for none.
    roster: Option<KeptRoster>,
    /// Why the last member list fetched was not accepted.
    roster_error: Option<String>,
}

/// A member list accepted for an org: the signed text, kept in the offline copy, and what it
/// says.
#[derive(Clone)]
struct KeptRoster {
    signed: String,
    roster: Roster,
    /// The roster's text inside `signed`, as it was signed.
    text: String,
}

/// A joined org as `members.rs` reads it (`Orgs::member_state`).
pub(super) struct MemberState {
    pub row: OrgRow,
    pub source: Arc<dyn Source>,
    pub policy: Option<OrgPolicy>,
    /// The list accepted last and its text as it was signed; `None` when there is none.
    pub roster: Option<(Roster, String)>,
}

/// This PC's place on the member list after a fetch: the row's member columns, the list to
/// keep, and why the fetched list was not accepted.
struct Evaluated {
    member: MemberRow,
    roster: Option<KeptRoster>,
    error: Option<String>,
}

/// What one fetch came to.
enum Outcome {
    Accepted(Fetched, Box<OrgPolicy>),
    Denied(String),
    Unreachable(String),
    Invalid(String),
}

impl std::fmt::Debug for Orgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ids: Vec<String> = self.read().keys().cloned().collect();
        f.debug_struct("Orgs").field("orgs", &ids).finish()
    }
}

impl Orgs {
    /// The service, with no org loaded yet: `load` reads them. `dir` is `data_dir/vault`.
    pub fn new(
        store: Store,
        secrets: Arc<dyn SecretStore>,
        protector: Arc<dyn Protector>,
        dir: PathBuf,
        http: reqwest::Client,
        clock: Arc<dyn Clock>,
    ) -> Orgs {
        let sources: SourceFactory =
            Arc::new(move |settings: &SourceSettings| source_for(settings, http.clone()));
        let audit = Audit::new(store.clone(), clock.clone());
        Orgs {
            inner: Arc::new(Inner {
                store,
                secrets,
                protector,
                dir,
                clock,
                sources: RwLock::new(sources),
                orgs: RwLock::default(),
                locks: Mutex::default(),
                failed_at: Mutex::default(),
                audit,
                identities: Mutex::default(),
                audit_targets: Mutex::default(),
            }),
        }
    }

    /// Makes every org's source with `sources` from now on, for tests.
    pub fn with_sources(self, sources: SourceFactory) -> Orgs {
        *self
            .inner
            .sources
            .write()
            .unwrap_or_else(PoisonError::into_inner) = sources;
        self
    }

    /// The audit writer, which the resolver and the sender use too.
    pub fn audit(&self) -> &Audit {
        &self.inner.audit
    }

    /// What a record of the org `org_id` says about it; `None` when it is not joined: no record
    /// is written for it. A damaged org (settings that don't read, or a Remove that did not
    /// finish) still has its records, queued when its last accepted policy had `audit`.
    pub fn org_audit(&self, org_id: &str) -> Option<OrgAudit> {
        let (row, policy) = match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => (joined.row.clone(), joined.policy.clone()),
            Some(Slot::Damaged { source, .. }) => {
                return Some(OrgAudit {
                    org_id: org_id.to_string(),
                    source: source.clone(),
                    source_identity: self.identity_of(org_id),
                    queue: self.saved_target(org_id).is_some(),
                })
            }
            Some(Slot::Pending(_)) | None => return None,
        };
        Some(self.audit_of(&row, policy.as_ref()))
    }

    /// What a record says about the org of `row` under `policy`: its records are queued only
    /// while the policy has `audit`. With no policy in memory (no saved copy after a restart),
    /// the last accepted one decides.
    fn audit_of(&self, row: &OrgRow, policy: Option<&OrgPolicy>) -> OrgAudit {
        let queue = match policy {
            Some(policy) => policy.audit.is_some(),
            None => self.saved_target(&row.id).is_some(),
        };
        OrgAudit {
            org_id: row.id.clone(),
            source: Some(row.source.kind().to_string()),
            source_identity: self.identity_of(&row.id),
            queue,
        }
    }

    /// Where the org `org_id`'s records go: its accepted policy's `audit`, or the last accepted
    /// one's while no policy is in memory, or while it is damaged. `None` when it is not joined
    /// or sends no records. It names the token entry, never holds the token.
    pub fn audit_target(&self, org_id: &str) -> Option<AuditTarget> {
        match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => match &joined.policy {
                Some(policy) => policy.audit.clone(),
                None => self.saved_target(org_id),
            },
            Some(Slot::Damaged { .. }) => self.saved_target(org_id),
            Some(Slot::Pending(_)) | None => None,
        }
    }

    /// The last accepted policy's `audit` of the org, as the store keeps it.
    fn saved_target(&self, org_id: &str) -> Option<AuditTarget> {
        self.audit_targets().get(org_id).cloned()
    }

    /// Keeps `target` as the org's last accepted `audit`, after the store has.
    fn keep_target(&self, org_id: &str, target: Option<&AuditTarget>) {
        let mut targets = self.audit_targets();
        match target {
            Some(target) => targets.insert(org_id.to_string(), target.clone()),
            None => targets.remove(org_id),
        };
    }

    fn audit_targets(&self) -> std::sync::MutexGuard<'_, HashMap<String, AuditTarget>> {
        self.inner
            .audit_targets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Who the org's source knows this PC as, from its saved sign-in details, read once.
    fn identity_of(&self, org_id: &str) -> Option<String> {
        if let Some(known) = self.identities().get(org_id) {
            return known.clone();
        }
        let identity = match SourceCreds::load(self.inner.secrets.as_ref(), org_id) {
            Ok(Some(creds)) => creds.identity(),
            _ => None,
        };
        self.identities()
            .insert(org_id.to_string(), identity.clone());
        identity
    }

    /// Keeps who `creds` sign in as, for the org's records.
    fn remember_identity(&self, org_id: &str, creds: &SourceCreds) {
        self.identities()
            .insert(org_id.to_string(), creds.identity());
    }

    /// Records a fetch outcome of the org of `row`, under `policy`.
    async fn record_fetch(
        &self,
        row: &OrgRow,
        policy: Option<&OrgPolicy>,
        event: Event,
        reason: Option<&str>,
    ) {
        let org = self.audit_of(row, policy);
        let what = Happened::fetch(event, reason);
        self.inner.audit.record(&org, &Usage::default(), what).await;
    }

    /// Records a fetch outcome of the joined org `org_id`, under its accepted policy.
    async fn record_outcome(&self, org_id: &str, event: Event, reason: Option<&str>) {
        if let Some(org) = self.org_audit(org_id) {
            let what = Happened::fetch(event, reason);
            self.inner.audit.record(&org, &Usage::default(), what).await;
        }
    }

    /// Records a fetch that failed with `event`, then the copy running out if it did.
    async fn record_failed(&self, org_id: &str, event: Event, ran_out: bool) {
        self.record_outcome(org_id, event, None).await;
        if ran_out {
            self.record_outcome(org_id, Event::Expired, Some(REASON_OFFLINE_COPY))
                .await;
        }
    }

    fn identities(&self) -> std::sync::MutexGuard<'_, HashMap<String, Option<String>>> {
        self.inner
            .identities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads every joined org and its offline copy, at start. A copy that ran out is deleted,
    /// and its org is `Expired`; one that holds is used, `Offline` until the first fetch. Each
    /// row is read on its own, so a damaged one shows as `PolicyInvalid` and does not stop the
    /// others. Temp files a crash left beside the copies are deleted. Every secret value read
    /// is added to the redactor.
    pub async fn load(&self) -> Result<()> {
        let dir = self.inner.dir.clone();
        blocking(move || {
            sweep_temp(&dir);
            Ok(())
        })
        .await?;
        let targets: HashMap<String, AuditTarget> = self
            .inner
            .store
            .audit_targets()
            .await?
            .into_iter()
            .collect();
        *self.audit_targets() = targets;
        let mut loaded = BTreeMap::new();
        for (id, name) in self.inner.store.list_org_names().await? {
            let slot = match self.inner.store.get_org(&id).await {
                Ok(Some(row)) => Slot::Joined(Box::new(self.load_one(row).await)),
                Ok(None) => continue,
                Err(e) => {
                    tracing::warn!("org {id:?} is not loaded: {e}");
                    Slot::Damaged {
                        name,
                        error: format!("its settings are damaged: {e}"),
                        source: self.inner.store.org_source_kind(&id).await.ok().flatten(),
                    }
                }
            };
            loaded.insert(id, slot);
        }
        *self.write() = loaded;
        Ok(())
    }

    /// What `code` would join, or change for an org already joined. Nothing is fetched.
    pub fn preview_join(&self, code: &str) -> Result<JoinPreview> {
        let code = parse_join_code(code)?;
        let (existing, changes, key_changed, source_changed) = match self.read().get(&code.org_id) {
            Some(Slot::Joined(joined)) => (
                true,
                changes(&joined.row, &code),
                !same_policy_key(&joined.row.policy_key, &code.policy_key),
                source_changed(&joined.row.source, &code.source),
            ),
            Some(Slot::Damaged { .. }) => (true, vec![damaged_text(&code.org_id)], false, false),
            Some(Slot::Pending(_)) | None => (false, Vec::new(), false, false),
        };
        Ok(JoinPreview {
            key_fingerprint: key_fingerprint(&code.policy_key)?,
            source_kind: code.source.kind().to_string(),
            address: code.source.shown_address(),
            auth: match &code.source {
                SourceSettings::OpenBao(s) => Some(s.auth),
                _ => None,
            },
            invite: code.invite,
            org_id: code.org_id,
            name: code.name,
            existing,
            changes,
            key_changed,
            source_changed,
        })
    }

    /// This PC's age public key for the SOPS org `org_id`, for the person to send to the admin.
    /// The first call makes the identity and keeps it as the org's sign-in details; later calls
    /// give the same key.
    pub async fn sops_identity(&self, org_id: &str) -> Result<String> {
        check_org_id(org_id)?;
        let _guard = self.lock(org_id).await;
        let not_sops = matches!(
            self.read().get(org_id),
            Some(Slot::Joined(j)) if !matches!(j.row.source, SourceSettings::Sops(_))
        );
        if not_sops {
            return Err(Error::Invalid(format!(
                "org '{org_id}' does not read a SOPS file, so it has no age key"
            )));
        }
        let secrets = self.inner.secrets.as_ref();
        if let Some(SourceCreds::Age { identity }) = SourceCreds::load(secrets, org_id)? {
            return sops::public_key(&identity);
        }
        let (identity, public) = sops::new_identity();
        SourceCreds::Age { identity }.save(secrets, org_id)?;
        Ok(public)
    }

    /// Joins the org of `code` with the person's sign-in details, in this order: the org must
    /// not be joined yet, the details are stored, the source is fetched, the policy verified,
    /// and the row, the copy and the values are kept. If the fetch or the policy fails, the
    /// details are taken out again and nothing is kept, except a SOPS org's age key, which the
    /// person has already sent to the admin. `creds` may be `None` only for a SOPS org, which
    /// uses its stored key. A SOPS file not yet encrypted to that key is not an error: the
    /// answer's status is `Pending`, and nothing is joined until a later join opens the file. A
    /// dot left by an earlier join of the same id belongs to it again.
    pub async fn join(&self, code: &str, creds: Option<SourceCreds>) -> Result<OrgSummary> {
        let code = parse_join_code(code)?;
        let id = code.org_id.clone();
        let _guard = self.lock(&id).await;
        let names = self.inner.store.list_org_names().await?;
        if names.iter().any(|(joined, _)| *joined == id) {
            return Err(Error::Conflict(format!(
                "the org '{id}' is already joined on this PC; use Update to change its settings"
            )));
        }
        let sops = matches!(code.source, SourceSettings::Sops(_));
        let secrets = self.inner.secrets.as_ref();
        let creds = match creds {
            Some(creds) => {
                check_creds_fit(&code.source, &creds)?;
                creds.save(secrets, &id)?;
                creds
            }
            None if sops => match SourceCreds::load(secrets, &id)? {
                Some(creds @ SourceCreds::Age { .. }) => creds,
                _ => {
                    return Err(Error::Invalid(format!(
                        "this PC has no age key for org '{id}' yet; make one, send it to your \
                         admin, then join"
                    )))
                }
            },
            None => {
                return Err(Error::Invalid(format!(
                    "joining {} needs your sign-in details for its {}",
                    code.name,
                    kind_name(&code.source)
                )))
            }
        };

        self.remember_identity(&id, &creds);
        let source = self.source(&code.source);
        let fetched = match source.fetch(&creds).await {
            Ok(fetched) => fetched,
            Err(SourceError::Denied(why)) if sops && why == NOT_A_RECIPIENT => {
                let slot = Slot::Pending(Box::new(code));
                let summary = summary_of(&id, &slot);
                self.write().insert(id, slot);
                return Ok(summary);
            }
            Err(e) => return Err(self.join_failed(&code, e.to_string())),
        };
        let policy = match verify(&code.policy_key, &id, None, &fetched) {
            Ok(policy) => policy,
            Err(e) => return Err(self.join_failed(&code, format!("policy invalid: {e}"))),
        };

        let now = self.inner.clock.now();
        let mut row = OrgRow {
            id: id.clone(),
            name: code.name.clone(),
            source: code.source.clone(),
            policy_key: code.policy_key.clone(),
            last_issued_at: Some(policy.issued_at.clone()),
            last_fetch_at: Some(stamp(now)),
            joined_at: stamp(now),
            member: MemberRow::default(),
            pending_request: None,
        };
        let evaluated = self.evaluate(&row, None, &policy, &fetched).await;
        row.member = evaluated.member.clone();
        let target = policy.audit.as_ref();
        if let Err(e) = self.inner.store.add_org_with_audit(&row, target).await {
            self.forget_creds(&code);
            return Err(e);
        }
        self.keep_target(&id, target);
        self.keep_fetch(row, source, fetched, policy, evaluated, now)
            .await;
        if let Some(invite) = &code.invite {
            self.request_for_invite(&id, &creds, &invite.id).await;
        }
        self.summary_now(&id).ok_or_else(|| not_joined(&id))
    }

    /// Replaces a joined org's settings with those of a new join code for the same id (§6.4,
    /// **Update**). It fetches with the new settings first, with `creds`, or the stored details
    /// when `None`, and checks the policy as a refresh does. Only when that works are the
    /// settings and the details replaced. A failure leaves the old ones, and their values,
    /// working. Dots and grants are not touched. The stored details are never sent to a changed
    /// source: when the code changes an OpenBao or Infisical source's settings, or the kind of
    /// source, `creds` must be given, and nothing is sent without them. A SOPS file's new
    /// location keeps this PC's age key, which goes nowhere.
    pub async fn update(
        &self,
        org_id: &str,
        code: &str,
        creds: Option<SourceCreds>,
    ) -> Result<OrgSummary> {
        let code = parse_join_code(code)?;
        if code.org_id != org_id {
            return Err(Error::Invalid(format!(
                "this join code is for org '{}', not '{org_id}'",
                code.org_id
            )));
        }
        let _guard = self.lock(org_id).await;
        let (old, kept) = match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => (joined.row.clone(), joined.roster.clone()),
            Some(Slot::Damaged { .. }) => return Err(Error::Invalid(damaged_text(org_id))),
            Some(Slot::Pending(_)) | None => return Err(not_joined(org_id)),
        };
        // No SOPS details exist for an org that was OpenBao or Infisical, whatever `creds` say.
        if old.source.kind() != "sops" && code.source.kind() == "sops" {
            return Err(Error::Invalid(format!(
                "{}: the source moved to a SOPS file; remove the org and join it again",
                old.name
            )));
        }
        // The saved details were given for the old source: a new address (or anything else
        // about where and how they are sent) must not receive them before the policy's
        // signature is checked.
        if creds.is_none() && source_changed(&old.source, &code.source) {
            return Err(Error::Invalid(format!(
                "{}: the source changed; enter the sign-in details again",
                old.name
            )));
        }
        let secrets = self.inner.secrets.as_ref();
        let given = creds.is_some();
        // Damaged saved details don't stop an Update that brings new ones.
        let old_creds = match SourceCreds::load(secrets, org_id) {
            Ok(old) => old,
            Err(e) if given => {
                tracing::warn!("org {org_id:?}: its saved sign-in details are replaced: {e}");
                None
            }
            Err(e) => return Err(e),
        };
        let creds = match creds.or_else(|| old_creds.clone()) {
            Some(creds) => creds,
            None => {
                return Err(Error::Invalid(format!(
                    "{} has no saved sign-in details; give them with the new code",
                    old.name
                )))
            }
        };
        check_creds_fit(&code.source, &creds)?;

        let failed = |why: String| Error::Other(format!("could not update {}: {why}", code.name));
        let source = self.source(&code.source);
        let fetched = source
            .fetch(&creds)
            .await
            .map_err(|e| failed(e.to_string()))?;
        let policy = verify(
            &code.policy_key,
            org_id,
            old.last_issued_at.as_deref(),
            &fetched,
        )
        .map_err(|e| failed(format!("policy invalid: {e}")))?;

        if given {
            creds.save(secrets, org_id)?;
        }
        self.remember_identity(org_id, &creds);
        let now = self.inner.clock.now();
        let mut row = OrgRow {
            name: code.name.clone(),
            source: code.source.clone(),
            policy_key: code.policy_key.clone(),
            last_issued_at: Some(policy.issued_at.clone()),
            last_fetch_at: Some(stamp(now)),
            ..old.clone()
        };
        // A list signed for the old key is not carried over to a new one, nor known by its hash:
        // the list is checked against the new key.
        let same_key = same_policy_key(&old.policy_key, &row.policy_key);
        let kept = kept.filter(|_| same_key);
        if !same_key {
            row.member.roster_hash = None;
            row.member.owners_hash = None;
        }
        let evaluated = self.evaluate(&row, kept.as_ref(), &policy, &fetched).await;
        row.member = evaluated.member.clone();
        self.settle_requests(&mut row).await;
        if let Err(e) = self.store_settings(&row, &old, policy.audit.as_ref()).await {
            if given {
                restore_creds(secrets, org_id, old_creds.as_ref());
            }
            return Err(e);
        }
        self.keep_target(org_id, policy.audit.as_ref());
        self.keep_fetch(row, source, fetched, policy, evaluated, now)
            .await;
        self.summary_now(org_id).ok_or_else(|| not_joined(org_id))
    }

    /// Leaves an org (§6.4, **Remove**): deletes its row, then wipes its offline copy and its
    /// sign-in details. Its dots keep their `org_id`, and resolve as removed until it is joined again. It
    /// also takes back the age key of a SOPS org that was never joined.
    pub async fn remove(&self, org_id: &str) -> Result<()> {
        check_org_id(org_id)?;
        let _guard = self.lock(org_id).await;
        let names = self.inner.store.list_org_names().await?;
        let has_row = names.iter().any(|(id, _)| id == org_id);
        let has_creds = self
            .inner
            .secrets
            .get(&SourceCreds::store_key(org_id))?
            .is_some();
        if !has_row && !has_creds && !self.read().contains_key(org_id) {
            return Err(not_joined(org_id));
        }
        // The values go first: a step below that fails must not leave them served.
        let source = match self.write().remove(org_id) {
            Some(Slot::Joined(joined)) => Some(joined.row.source.kind().to_string()),
            Some(Slot::Damaged { source, .. }) => source,
            Some(Slot::Pending(_)) | None => None,
        };
        self.failed_at().remove(org_id);
        self.identities().remove(org_id);
        if let Err(e) = self.finish_remove(org_id, has_row).await {
            // A joined org that is half removed stays listed for this session, giving no
            // values, so the person sees it and can remove it again. Its row is gone, so the
            // next start does not load it.
            if let Some((_, name)) = names.into_iter().find(|(id, _)| id == org_id) {
                let error = format!("removing it did not finish ({e}); remove it again");
                let slot = Slot::Damaged {
                    name,
                    error,
                    source,
                };
                self.write().insert(org_id.to_string(), slot);
            }
            return Err(e);
        }
        self.keep_target(org_id, None);
        Ok(())
    }

    /// What Remove deletes after the values: the row, the copy, then the sign-in details. The
    /// row goes first, so a step that fails after it leaves nothing for the next start to load:
    /// the account does not come back. Details left behind are listed by `leftover_keys`, and
    /// a Remove of them deletes the copy and the details.
    async fn finish_remove(&self, org_id: &str, has_row: bool) -> Result<()> {
        if has_row {
            self.inner.store.remove_org(org_id).await?;
        } else {
            // The row went in an earlier Remove, which took its History; the attempts the
            // damaged account recorded since are History too.
            self.inner.store.delete_audit_history(org_id).await?;
        }
        let (dir, id) = (self.inner.dir.clone(), org_id.to_string());
        blocking(move || delete_offline(&dir, &id)).await?;
        SourceCreds::forget(self.inner.secrets.as_ref(), org_id)?;
        Ok(())
    }

    /// The org ids this PC keeps sign-in details for while no such org is joined: a SOPS key
    /// made for a join that never finished, one waiting for the admin, or the details a Remove
    /// that did not finish left behind. Settings lists them,
    /// and **Remove** takes them back. Never a value.
    pub fn leftover_keys(&self) -> Result<Vec<String>> {
        let keys = self.inner.secrets.keys("org/")?;
        let slots = self.read();
        Ok(keys
            .iter()
            .filter_map(|key| key.strip_prefix("org/")?.strip_suffix("/source"))
            .filter(|id| !matches!(slots.get(*id), Some(Slot::Joined(_) | Slot::Damaged { .. })))
            .map(str::to_string)
            .collect())
    }

    /// Fetches the org now (**Refresh**, the timer) and applies the outcome: `Connected` with
    /// the new values and copy; `Revoked` with the copy and values wiped; `Offline` or
    /// `PolicyInvalid` with the last good copy kept until it expires. A failed fetch is not an
    /// error: the summary's status says what happened.
    pub async fn refresh(&self, org_id: &str) -> Result<OrgSummary> {
        self.refresh_org(org_id, false).await?;
        self.summary_now(org_id).ok_or_else(|| not_joined(org_id))
    }

    /// Fetches every joined org at once, at start, after `load`. A failure is logged. The
    /// fetches belong to this call: when it is dropped (the app shuts down while a source
    /// hangs), they stop with it.
    pub async fn refresh_all(&self) {
        let ids: Vec<String> = self
            .read()
            .iter()
            .filter(|(_, slot)| matches!(slot, Slot::Joined(_)))
            .map(|(id, _)| id.clone())
            .collect();
        let mut tasks = tokio::task::JoinSet::new();
        for id in ids {
            let orgs = self.clone();
            tasks.spawn(async move {
                if let Err(e) = orgs.refresh(&id).await {
                    tracing::warn!("org {id:?} was not refreshed: {e}");
                }
            });
        }
        while let Some(done) = tasks.join_next().await {
            if let Err(e) = done {
                tracing::warn!("an org refresh did not finish: {e}");
            }
        }
    }

    /// Fetches the org only if its last good fetch is older than its policy's
    /// `refresh_minutes`, or if it has no accepted policy: before a run starts (§6.4). It does
    /// not fetch within `RETRY_AFTER` of a failed fetch. Whether it fetched.
    pub async fn refresh_if_stale(&self, org_id: &str) -> Result<bool> {
        self.refresh_org(org_id, true).await
    }

    /// Every joined org, by name without regard to case. A SOPS org waiting for its key is not
    /// joined, so it is not listed.
    pub async fn summaries(&self) -> Vec<OrgSummary> {
        let ids: Vec<String> = self.read().keys().cloned().collect();
        for id in &ids {
            self.expire_if_due(id).await;
        }
        let mut out: Vec<OrgSummary> = self
            .read()
            .iter()
            .filter(|(_, slot)| !matches!(slot, Slot::Pending(_)))
            .map(|(id, slot)| summary_of(id, slot))
            .collect();
        out.sort_by(|a, b| {
            let (x, y) = (a.name.to_lowercase(), b.name.to_lowercase());
            x.cmp(&y).then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// The org `org_id`, joined or waiting for its SOPS key.
    pub async fn summary(&self, org_id: &str) -> Option<OrgSummary> {
        self.expire_if_due(org_id).await;
        self.summary_now(org_id)
    }

    /// The org's entries for the Env tab: plain ones with their values, secrets by name only,
    /// each with the org's dots that grant it. Empty while the org gives no values.
    pub async fn entries(&self, org_id: &str) -> Result<Vec<OrgEntry>> {
        self.expire_if_due(org_id).await;
        let mut entries = match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => joined.listing(),
            Some(Slot::Damaged { .. }) => Vec::new(),
            Some(Slot::Pending(_)) | None => return Err(not_joined(org_id)),
        };
        if !entries.is_empty() {
            let dots = self.inner.store.list_dots().await?;
            let scope = DotScope::Org(org_id.to_string());
            for entry in &mut entries {
                entry.used_by = dots_granting(&dots, &scope, &entry.name);
            }
        }
        Ok(entries)
    }

    /// Whether `org_id` is joined on this PC: its row was loaded, even a damaged one. A SOPS
    /// join that waits for the admin is not joined yet.
    pub fn is_joined(&self, org_id: &str) -> bool {
        matches!(
            self.read().get(org_id),
            Some(Slot::Joined(_) | Slot::Damaged { .. })
        )
    }

    /// The org's accepted policy, if one was.
    pub fn policy(&self, org_id: &str) -> Option<OrgPolicy> {
        match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => joined.policy.clone(),
            _ => None,
        }
    }

    /// This PC's place on the org's member list and its role there, for the permission checks
    /// (members spec §6.3, §6.4). `None` when the org is not joined. A damaged org's list
    /// can't be read, so it fails closed: `waiting`, with no role.
    pub fn access(&self, org_id: &str) -> Option<(Membership, Option<Role>)> {
        match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => {
                Some((joined.row.member.membership, joined.row.member.role))
            }
            Some(Slot::Damaged { .. }) => Some((Membership::Waiting, None)),
            Some(Slot::Pending(_)) | None => None,
        }
    }

    /// This PC's entries on the org's member list: the workspaces it was put in, with its role in
    /// each (members spec §6.3). `None` when the org is not joined; empty for a damaged one.
    pub fn my_workspaces(&self, org_id: &str) -> Option<BTreeMap<String, WorkspaceRole>> {
        match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => Some(joined.row.member.workspaces.clone()),
            Some(Slot::Damaged { .. }) => Some(BTreeMap::new()),
            Some(Slot::Pending(_)) | None => None,
        }
    }

    /// The name the org's accepted member list gives the workspace `id`, for the texts that
    /// name it (members spec §6.3). `None` when the org is not joined, keeps no list, or the
    /// list has no such workspace.
    pub fn workspace_name(&self, org_id: &str, id: &str) -> Option<String> {
        match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => joined
                .roster
                .as_ref()?
                .roster
                .workspaces
                .iter()
                .find(|w| w.id == id)
                .map(|w| w.name.clone()),
            _ => None,
        }
    }

    /// The guardrails the org's accepted member list gives the workspace `id` (guardrails spec
    /// §3). `None` when the org is not joined, keeps no list, the list has no such workspace, or
    /// the workspace has none.
    pub fn workspace_guardrails(
        &self,
        org_id: &str,
        id: &str,
    ) -> Option<crate::accounts::Guardrails> {
        match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => joined
                .roster
                .as_ref()?
                .roster
                .workspaces
                .iter()
                .find(|w| w.id == id)?
                .guardrails
                .clone(),
            _ => None,
        }
    }

    /// What the org's accepted member list says of the guardrails of workspace `id` (guardrails
    /// spec §4.4): none, the guardrails, or why they are unknown.
    pub fn workspace_guard(
        &self,
        org_id: &str,
        id: &str,
    ) -> crate::accounts::guardrails::GuardLookup {
        use crate::accounts::guardrails::GuardLookup;
        use crate::accounts::Membership;
        match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => match &joined.roster {
                Some(kept) => match kept.roster.workspaces.iter().find(|w| w.id == id) {
                    Some(w) => match &w.guardrails {
                        Some(g) => GuardLookup::Rails(g.clone()),
                        None => GuardLookup::None,
                    },
                    None => GuardLookup::Unknown(format!(
                        "the workspace '{id}' isn't on the member list"
                    )),
                },
                None if joined.row.member.membership == Membership::Legacy => GuardLookup::None,
                None => GuardLookup::Unknown("no member list has been accepted on this PC".into()),
            },
            Some(Slot::Damaged { .. }) => {
                GuardLookup::Unknown("its settings on this PC can't be read".into())
            }
            Some(Slot::Pending(_)) | None => GuardLookup::NotJoined,
        }
    }

    /// Why this PC gets nothing from the org, when it is not on its member list: waiting,
    /// its Dots ID changed, or removed (members spec §6.4). `None` otherwise.
    pub fn not_member(&self, org_id: &str) -> Option<NotMember> {
        match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => joined.not_member(),
            _ => None,
        }
    }

    /// The org's value of `name`, compared without regard to case, or why there is none.
    pub async fn lookup(&self, org_id: &str, name: &str) -> OrgLookup {
        self.expire_if_due(org_id).await;
        match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => joined.lookup(name),
            Some(Slot::Damaged { error, .. }) => OrgLookup::PolicyInvalid(error.clone()),
            Some(Slot::Pending(_)) | None => OrgLookup::Removed,
        }
    }

    /// The org's accepted policy and its answer for each of `names`, from one read of the org:
    /// for the resolver, which applies the policy to the values it was accepted with. The
    /// expiry is that of `lookup`.
    pub async fn view(&self, org_id: &str, names: &[String]) -> OrgView {
        self.expire_if_due(org_id).await;
        let orgs = self.read();
        let each = |answer: &dyn Fn(&str) -> OrgLookup| names.iter().map(|n| answer(n)).collect();
        match orgs.get(org_id) {
            Some(Slot::Joined(joined)) => OrgView {
                policy: joined.policy.clone(),
                lookups: each(&|name| joined.lookup(name)),
            },
            Some(Slot::Damaged { error, .. }) => OrgView {
                policy: None,
                lookups: each(&|_| OrgLookup::PolicyInvalid(error.clone())),
            },
            Some(Slot::Pending(_)) | None => OrgView {
                policy: None,
                lookups: each(&|_| OrgLookup::Removed),
            },
        }
    }

    /// Fetches the org and applies the outcome; with `only_if_stale`, only when it is stale.
    /// Whether it fetched.
    async fn refresh_org(&self, org_id: &str, only_if_stale: bool) -> Result<bool> {
        // A run's start does not wait behind a fetch under way (a timer's, a Refresh) for an
        // org that is fresh: only a stale one waits for the lock, and is looked at again then.
        if only_if_stale && !self.wants_refresh(org_id) {
            return Ok(false);
        }
        let _guard = self.lock(org_id).await;
        let (row, source, refresh_minutes, kept) = match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => (
                joined.row.clone(),
                joined.source.clone(),
                joined.policy.as_ref().map(|p| p.refresh_minutes),
                joined.roster.clone(),
            ),
            Some(Slot::Damaged { .. }) => return Ok(false),
            Some(Slot::Pending(_)) | None => return Err(not_joined(org_id)),
        };
        // A PC removed from the member list stays removed until the person joins again
        // (members spec §6.4): nothing is fetched for it.
        if row.member.membership == Membership::Removed {
            return Ok(false);
        }
        if only_if_stale && !self.due(&row, refresh_minutes) {
            return Ok(false);
        }
        let outcome = self.fetch(&row, source.as_ref()).await;
        let denied = matches!(outcome, Outcome::Denied(_));
        let failed = !matches!(outcome, Outcome::Accepted(..));
        match outcome {
            Outcome::Accepted(fetched, policy) => {
                let now = self.inner.clock.now();
                let evaluated = self.evaluate(&row, kept.as_ref(), &policy, &fetched).await;
                self.inner
                    .store
                    .record_org_fetch_and_membership(
                        org_id,
                        &stamp(now),
                        &policy.issued_at,
                        &evaluated.member,
                        policy.audit.as_ref(),
                    )
                    .await?;
                self.keep_target(org_id, policy.audit.as_ref());
                let mut row = OrgRow {
                    last_issued_at: Some(policy.issued_at.clone()),
                    last_fetch_at: Some(stamp(now)),
                    member: evaluated.member.clone(),
                    ..row
                };
                self.settle_requests(&mut row).await;
                self.keep_fetch(row, source, fetched, *policy, evaluated, now)
                    .await;
            }
            // A PC waiting to be added (a SOPS file before the admin adds its key) stays
            // waiting, not revoked (members spec §6.4). Its values and copy are wiped all the
            // same: a PC whose Dots ID changed still holds real ones, and a refused sign-in
            // must not leave them on disk.
            Outcome::Denied(reason) if row.member.membership == Membership::Waiting => {
                self.with_joined(org_id, |joined| {
                    joined.entries = None;
                    joined.copy_until = None;
                    joined.status = OrgStatus::Offline { until: None };
                    joined.reason = Some(reason);
                });
                self.delete_copy(org_id).await;
            }
            Outcome::Denied(reason) => {
                self.with_joined(org_id, |joined| {
                    joined.entries = None;
                    joined.copy_until = None;
                    joined.status = OrgStatus::Revoked;
                    joined.reason = Some(reason);
                });
                self.delete_copy(org_id).await;
            }
            Outcome::Unreachable(reason) => {
                let ran_out = self.fall_back(org_id, None, Some(reason)).await;
                self.record_failed(org_id, Event::Offline, ran_out).await;
            }
            Outcome::Invalid(error) => {
                let ran_out = self.fall_back(org_id, Some(error), None).await;
                self.record_failed(org_id, Event::PolicyInvalid, ran_out)
                    .await;
            }
        }
        // Only now that the outcome is in the slot: a run start that finds the failure (and so
        // does not wait for this lock) must read the slot after the answer, never before it.
        if failed {
            self.failed_at()
                .insert(org_id.to_string(), self.inner.clock.now());
        }
        if denied {
            self.record_outcome(org_id, Event::Revoked, Some(REASON_DENIED))
                .await;
        }
        Ok(true)
    }

    /// Whether a run's start should fetch the org: it is joined, on the member list or never
    /// was, and `due`. Read without the org's lock, so a fetch under way doesn't hold it up; an
    /// org that is not joined says yes, and the locked path gives the error.
    fn wants_refresh(&self, org_id: &str) -> bool {
        let (row, refresh_minutes) = match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => (
                joined.row.clone(),
                joined.policy.as_ref().map(|p| p.refresh_minutes),
            ),
            Some(Slot::Damaged { .. }) => return false,
            Some(Slot::Pending(_)) | None => return true,
        };
        row.member.membership != Membership::Removed && self.due(&row, refresh_minutes)
    }

    /// Whether the org of `row` is stale, and not within `RETRY_AFTER` of a failed fetch.
    fn due(&self, row: &OrgRow, refresh_minutes: Option<u32>) -> bool {
        let now = self.inner.clock.now();
        let failed = self.failed_at().get(&row.id).copied();
        is_stale(row, refresh_minutes, now) && failed.is_none_or(|at| now - at >= RETRY_AFTER)
    }

    /// One fetch with the org's stored sign-in details, and the policy checked against the
    /// row: its key, its org and the last `issued_at` accepted.
    async fn fetch(&self, row: &OrgRow, source: &dyn Source) -> Outcome {
        let creds = match SourceCreds::load(self.inner.secrets.as_ref(), &row.id) {
            Ok(Some(creds)) => {
                self.remember_identity(&row.id, &creds);
                creds
            }
            Ok(None) => {
                return Outcome::Invalid(
                    "its sign-in details are missing; give them again with Update".into(),
                )
            }
            Err(e) => return Outcome::Invalid(e.to_string()),
        };
        match source.fetch(&creds).await {
            Ok(fetched) => {
                let last = row.last_issued_at.as_deref();
                match verify(&row.policy_key, &row.id, last, &fetched) {
                    Ok(policy) => Outcome::Accepted(fetched, Box::new(policy)),
                    Err(e) => Outcome::Invalid(e.to_string()),
                }
            }
            Err(SourceError::Denied(why)) => Outcome::Denied(why),
            Err(SourceError::Unreachable(why)) => Outcome::Unreachable(why),
            Err(SourceError::Invalid(why)) => Outcome::Invalid(why),
        }
    }

    /// After a fetch that failed but did not revoke: the values stay while the copy holds.
    /// `error` makes the org `PolicyInvalid`; otherwise it is offline for `reason`. Whether the
    /// copy ran out with it, taking the values it gave.
    async fn fall_back(&self, org_id: &str, error: Option<String>, reason: Option<String>) -> bool {
        let now = self.inner.clock.now();
        let expired = self.with_joined(org_id, |joined| {
            let kept = joined.copy_until.filter(|until| now < *until);
            let expired = joined.copy_until.is_some() && kept.is_none();
            let had = joined.entries.is_some();
            if kept.is_none() {
                joined.entries = None;
                joined.copy_until = None;
            }
            let was_expired = joined.status == OrgStatus::Expired;
            let was_revoked = joined.status == OrgStatus::Revoked;
            joined.status = match error {
                Some(error) => OrgStatus::PolicyInvalid { error },
                None if was_revoked => OrgStatus::Revoked,
                None if kept.is_some() => OrgStatus::Offline {
                    until: kept.map(stamp),
                },
                None if expired || was_expired => OrgStatus::Expired,
                None => OrgStatus::Offline { until: None },
            };
            // An unreachable source says nothing new about a revocation: keep its reason.
            if !was_revoked || joined.status != OrgStatus::Revoked {
                joined.reason = reason;
            }
            (expired, expired && had)
        });
        let (expired, ran_out) = expired.unwrap_or_default();
        if expired {
            self.delete_copy(org_id).await;
        }
        ran_out
    }

    /// Lets an org that is not `Connected` lose its copy once `offline_hours` have passed since
    /// its last good fetch. An offline org becomes `Expired`.
    async fn expire_if_due(&self, org_id: &str) {
        let now = self.inner.clock.now();
        let due = |joined: &Joined| {
            joined.status != OrgStatus::Connected
                && joined.copy_until.is_some_and(|until| now >= until)
        };
        if !matches!(self.read().get(org_id), Some(Slot::Joined(j)) if due(j)) {
            return;
        }
        // The file is only deleted by whoever has the org's lock, so a fresh copy is never
        // taken for an old one. Without the lock the values are dropped now but `copy_until`
        // stays: the holder's `fall_back` deletes the due copy, or the next call retries.
        let guard = self.try_lock(org_id);
        let locked = guard.is_some();
        let expired = self.with_joined(org_id, |joined| {
            if !due(joined) {
                return (false, false);
            }
            let had = joined.entries.take().is_some();
            if locked {
                joined.copy_until = None;
            }
            if matches!(joined.status, OrgStatus::Offline { .. }) {
                joined.status = OrgStatus::Expired;
            }
            (true, had)
        });
        let (expired, had) = expired.unwrap_or_default();
        if expired && locked {
            self.delete_copy(org_id).await;
        }
        if had {
            self.record_outcome(org_id, Event::Expired, Some(REASON_OFFLINE_COPY))
                .await;
        }
    }

    /// This PC's place on the member list after a fetch whose policy was accepted (members
    /// spec §6.4), from the row's last place and `kept`, the last list accepted:
    /// - Under a policy that asks for no list, `legacy`.
    /// - Under `required`, the list accepted last, fetched again, is known by its hash and not
    ///   checked against the current admins again (§6.1). A new list must verify (signed by the
    ///   root key or an admin the policy names) and be newer than the last.
    /// - On the list by this PC's Dots ID: `active`. Not on it: `waiting`, unless this PC was
    ///   on it. Then, if its Dots ID changed and the old ID or the member is still listed, it
    ///   waits for the new ID to be added; otherwise it is `removed`.
    /// - A list missing or refused keeps the last one and this PC's place, with the error; with
    ///   none accepted before, the PC is `waiting`.
    /// - Without a readable Dots ID nothing changes (an account not yet on lists waits): never
    ///   `removed`. A removed PC stays removed.
    async fn evaluate(
        &self,
        row: &OrgRow,
        kept: Option<&KeptRoster>,
        policy: &OrgPolicy,
        fetched: &Fetched,
    ) -> Evaluated {
        let last = &row.member;
        let left = |membership: Membership| MemberRow {
            membership,
            last_roster_seq: last.last_roster_seq,
            roster_hash: last.roster_hash.clone(),
            owners_hash: last.owners_hash.clone(),
            ..MemberRow::default()
        };
        // The last place and list, unchanged, with why nothing new was taken. An account that
        // was not on lists yet waits instead: `legacy` gives access a list must grant.
        let unchanged = |error: String| {
            if last.membership == Membership::Legacy {
                Evaluated {
                    member: left(Membership::Waiting),
                    roster: None,
                    error: Some(error),
                }
            } else {
                Evaluated {
                    member: last.clone(),
                    roster: kept.cloned(),
                    error: Some(error),
                }
            }
        };
        if last.membership == Membership::Removed {
            return Evaluated {
                member: last.clone(),
                roster: None,
                error: None,
            };
        }
        if policy.roster == RosterMode::Off {
            return Evaluated {
                member: left(Membership::Legacy),
                roster: None,
                error: None,
            };
        }
        let checked = match (fetched.roster.as_deref(), &fetched.roster_note) {
            (None, None) => Err("the account has no member list".to_string()),
            // The source would not let the list be read: say why, so the admin can fix it.
            (None, Some(note)) => Err(format!("the account has no member list: {note}")),
            (Some(signed), _) => check_roster(row, policy, signed).map_err(|e| e.to_string()),
        };
        let list = match checked {
            Ok(list) => list,
            Err(error) => return unchanged(error),
        };
        let my_key = match crate::accounts::identity(&self.inner.store).await {
            Ok(identity) => identity.public_key,
            Err(e) => {
                tracing::warn!(
                    "org {:?}: no Sage ID to look for on its member list: {e}",
                    row.id
                );
                return unchanged(format!("this PC's Sage ID can't be read: {e}"));
            }
        };
        let roster = &list.roster;
        let place = |membership: Membership| MemberRow {
            membership,
            last_roster_seq: Some(roster.seq),
            roster_hash: Some(roster_hash(&list.text)),
            owners_hash: Some(roster.owners_hash()),
            ..MemberRow::default()
        };
        let was_on = last.membership == Membership::Active || last.id_changed();
        let member = if let Some(mine) = roster.member_with_key(&my_key) {
            MemberRow {
                membership: Membership::Active,
                member_id: Some(mine.id.clone()),
                role: Some(mine.role),
                workspaces: mine.workspaces.clone(),
                key: Some(my_key.clone()),
                ..place(Membership::Active)
            }
        } else if !was_on {
            place(Membership::Waiting)
        } else {
            let old_key = last.key.as_deref().filter(|key| *key != my_key);
            let old_key_listed = old_key.is_some_and(|key| roster.member_with_key(key).is_some());
            let member_listed = last
                .member_id
                .as_deref()
                .is_some_and(|id| roster.members.iter().any(|m| m.id == id));
            if old_key.is_some() && (old_key_listed || member_listed) {
                MemberRow {
                    key: last.key.clone(),
                    member_id: last.member_id.clone(),
                    ..place(Membership::Waiting)
                }
            } else {
                place(Membership::Removed)
            }
        };
        Evaluated {
            member,
            roster: Some(list),
            error: None,
        }
    }

    /// Keeps what a good fetch came to, at `at`: the values, the policy and the member list,
    /// or, for a PC just removed from the list, the same wipe as a revoked one (members spec
    /// §6.4): no values, no copy.
    async fn keep_fetch(
        &self,
        row: OrgRow,
        source: Arc<dyn Source>,
        fetched: Fetched,
        policy: OrgPolicy,
        evaluated: Evaluated,
        at: DateTime<Utc>,
    ) {
        if row.member.membership != Membership::Removed {
            self.record_fetch(&row, Some(&policy), Event::Fetched, None)
                .await;
            return self
                .settle(row, source, fetched, policy, evaluated, at)
                .await;
        }
        self.record_fetch(&row, Some(&policy), Event::Revoked, Some(REASON_REMOVED))
            .await;
        self.failed_at().remove(&row.id);
        let id = row.id.clone();
        let joined = Joined {
            row,
            source,
            policy: Some(policy),
            entries: None,
            copy_until: None,
            status: OrgStatus::Revoked,
            reason: None,
            roster: None,
            roster_error: None,
        };
        self.write()
            .insert(id.clone(), Slot::Joined(Box::new(joined)));
        self.delete_copy(&id).await;
    }

    /// Keeps the values, policy and member list of a good fetch, at `at`, as the org's `row`:
    /// writes the copy, adds the secrets to the redactor, and makes the org `Connected`. A
    /// failed fetch before it no longer holds `refresh_if_stale` back.
    async fn settle(
        &self,
        row: OrgRow,
        source: Arc<dyn Source>,
        fetched: Fetched,
        policy: OrgPolicy,
        evaluated: Evaluated,
        at: DateTime<Utc>,
    ) {
        self.failed_at().remove(&row.id);
        self.mirror_workspaces(&row.id, &evaluated).await;
        let roster = evaluated.roster.as_ref().map(|kept| kept.signed.as_str());
        let copy_until = self.save_copy(&row.id, &policy, &fetched, roster, at).await;
        add_secrets(&policy, &fetched.entries);
        let id = row.id.clone();
        let joined = Joined {
            row,
            source,
            policy: Some(policy),
            entries: Some(fetched.entries),
            copy_until,
            status: OrgStatus::Connected,
            reason: None,
            roster: evaluated.roster,
            roster_error: evaluated.error,
        };
        self.write().insert(id, Slot::Joined(Box::new(joined)));
    }

    /// Makes the org's workspaces those of the member list a fetch has just accepted (accounts
    /// design §6.3). A fetch that kept the old list (it refused the new one) and an account
    /// without a list change nothing: a legacy account keeps its Default workspace alone. A
    /// failure is logged; the next fetch mirrors again.
    async fn mirror_workspaces(&self, org_id: &str, evaluated: &Evaluated) {
        let (Some(kept), None) = (&evaluated.roster, &evaluated.error) else {
            return;
        };
        if let Err(e) = self
            .inner
            .store
            .mirror_workspaces(org_id, &kept.roster.workspaces)
            .await
        {
            tracing::warn!("org {org_id:?}: its workspaces were not updated: {e}");
        }
    }

    /// Writes the copy of a good fetch, and says until when it may be used. Under
    /// `offline_hours: 0` nothing is written and an old copy is deleted. A copy that cannot be
    /// written is logged, and the old one deleted, so the copy on disk is always the newest.
    async fn save_copy(
        &self,
        org_id: &str,
        policy: &OrgPolicy,
        fetched: &Fetched,
        roster: Option<&str>,
        at: DateTime<Utc>,
    ) -> Option<DateTime<Utc>> {
        if policy.offline_hours == 0 {
            self.delete_copy(org_id).await;
            return None;
        }
        let copy = OfflineCopy {
            fetched_at: stamp(at),
            entries: fetched.entries.clone(),
            policy: fetched.policy.clone(),
            roster: roster.map(str::to_string),
        };
        let (dir, protector, id) = (
            self.inner.dir.clone(),
            self.inner.protector.clone(),
            org_id.to_string(),
        );
        match blocking(move || write_offline(&dir, protector.as_ref(), &id, &copy)).await {
            Ok(()) => Some(copy_end(at, policy.offline_hours)),
            Err(e) => {
                tracing::warn!("org {org_id:?}: its offline copy was not written: {e}");
                self.delete_copy(org_id).await;
                None
            }
        }
    }

    /// Deletes the org's copy; a failure is logged.
    async fn delete_copy(&self, org_id: &str) {
        let (dir, id) = (self.inner.dir.clone(), org_id.to_string());
        if let Err(e) = blocking(move || delete_offline(&dir, &id)).await {
            tracing::warn!("org {org_id:?}: its offline copy was not deleted: {e}");
        }
    }

    /// The org of a row at start, with its offline copy if that still holds.
    async fn load_one(&self, row: OrgRow) -> Joined {
        let mut joined = Joined {
            source: self.source(&row.source),
            row,
            policy: None,
            entries: None,
            copy_until: None,
            status: OrgStatus::Offline { until: None },
            reason: None,
            roster: None,
            roster_error: None,
        };
        // A PC removed from the member list had its copy wiped, and stays removed.
        if joined.row.member.membership == Membership::Removed {
            let id = joined.row.id.clone();
            self.delete_copy(&id).await;
            joined.status = OrgStatus::Revoked;
            return joined;
        }
        let row = &joined.row;
        let (dir, protector, id) = (
            self.inner.dir.clone(),
            self.inner.protector.clone(),
            row.id.clone(),
        );
        let copy = match blocking(move || read_offline(&dir, protector.as_ref(), &id)).await {
            Ok(copy) => copy,
            Err(e) => {
                tracing::warn!("org {:?}: its offline copy is not used: {e}", row.id);
                let id = row.id.clone();
                self.delete_copy(&id).await;
                None
            }
        };
        let Some(copy) = copy else {
            return joined;
        };
        let last = row.last_issued_at.as_deref();
        let policy = match verify_policy(&copy.policy, &row.policy_key, &row.id)
            .and_then(|policy| policy.check_not_rolled_back(last).map(|()| policy))
        {
            Ok(policy) => policy,
            Err(e) => {
                let id = row.id.clone();
                self.delete_copy(&id).await;
                joined.status = OrgStatus::PolicyInvalid {
                    error: format!("its offline copy was refused: {e}"),
                };
                return joined;
            }
        };
        let fetched_at = parse_time(&copy.fetched_at).unwrap_or(DateTime::<Utc>::MIN_UTC);
        let until = copy_end(fetched_at, policy.offline_hours);
        let now = self.inner.clock.now();
        if policy.offline_hours == 0 || now >= until || fetched_at > now + COPY_CLOCK_SKEW {
            let id = row.id.clone();
            self.delete_copy(&id).await;
            self.record_fetch(
                row,
                Some(&policy),
                Event::Expired,
                Some(REASON_OFFLINE_COPY),
            )
            .await;
            joined.policy = Some(policy);
            joined.status = OrgStatus::Expired;
            return joined;
        }
        // The list kept with the copy must be the one the row accepted last: its `seq` and its
        // hash. Its signer was checked when it was accepted, and is not again (members spec
        // §6.1). If it doesn't match, this PC keeps its place from the row, and the summary says
        // why.
        if let Some(signed) = copy.roster {
            match open_saved_roster(&signed, row) {
                Ok((roster, text)) => {
                    joined.roster = Some(KeptRoster {
                        signed,
                        roster,
                        text,
                    })
                }
                Err(e) => {
                    joined.roster_error = Some(format!("its saved member list was refused: {e}"))
                }
            }
        }
        add_secrets(&policy, &copy.entries);
        joined.entries = Some(copy.entries);
        joined.policy = Some(policy);
        joined.copy_until = Some(until);
        joined.status = OrgStatus::Offline {
            until: Some(stamp(until)),
        };
        joined
    }

    /// After a join with an invite code, while this PC waits to be added: makes its request
    /// code answering the invite and keeps it, for the person to send (accounts spec §7). A
    /// SOPS account's code carries this PC's age key. A failure (no profile yet) is logged: the
    /// join stands, and **Request access** makes a code later.
    async fn request_for_invite(&self, org_id: &str, creds: &SourceCreds, invite_id: &str) {
        if !matches!(self.access(org_id), Some((Membership::Waiting, _))) {
            return;
        }
        let age = match creds {
            SourceCreds::Age { identity } => sops::public_key(identity).ok(),
            _ => None,
        };
        let (store, secrets) = (&self.inner.store, self.inner.secrets.as_ref());
        let now = self.inner.clock.now();
        let made = make_request(store, secrets, org_id, Some(invite_id), age.as_deref(), now)
            .await
            .map(|code| PendingRequest {
                code,
                invite_id: Some(invite_id.to_string()),
            });
        let kept = match made {
            Ok(request) => self.set_pending(org_id, Some(request)).await,
            Err(e) => Err(e),
        };
        if let Err(e) = kept {
            tracing::warn!("org {org_id:?}: no request code was made for its invite: {e}");
        }
    }

    /// What an accepted list answers (accounts spec §6.5): once this PC is `active` its request
    /// code is done with, and a draft whose very list the account has reached (published, or
    /// copied into a SOPS file: the same `seq` and text) is dropped. A draft another list took
    /// the place of is kept with why, for Retry or Discard. A failure is logged.
    async fn settle_requests(&self, row: &mut OrgRow) {
        let store = &self.inner.store;
        if row.member.membership == Membership::Active && row.pending_request.is_some() {
            match store.set_pending_request(&row.id, None).await {
                Ok(()) => row.pending_request = None,
                Err(e) => tracing::warn!("org {:?}: its request code was not cleared: {e}", row.id),
            }
        }
        let Some(accepted) = row.member.last_roster_seq else {
            return;
        };
        let hash = row.member.roster_hash.as_deref();
        let settled = match store.draft(&row.id).await {
            Ok(Some(mut draft)) => match draft_stand(accepted, hash, &draft) {
                DraftStand::Reached => store.delete_draft(&row.id).await,
                // Another list took its place: the draft stays, saying so, until Retry or
                // Discard drops it (and makes its invite open again).
                DraftStand::Overtaken => {
                    let why = changed_text(&row.name, accepted);
                    if draft.error == why {
                        Ok(())
                    } else {
                        draft.error = why;
                        store.put_draft(&draft).await
                    }
                }
                DraftStand::Waiting => Ok(()),
            },
            Ok(None) => Ok(()),
            Err(e) => Err(e),
        };
        if let Err(e) = settled {
            tracing::warn!(
                "org {:?}: its member list draft was not settled: {e}",
                row.id
            );
        }
    }

    /// Keeps (or with `None` clears) the request code this PC waits on, in the row and here.
    pub(super) async fn set_pending(
        &self,
        org_id: &str,
        request: Option<PendingRequest>,
    ) -> Result<()> {
        self.inner
            .store
            .set_pending_request(org_id, request.as_ref())
            .await?;
        self.with_joined(org_id, |joined| joined.row.pending_request = request);
        Ok(())
    }

    /// A joined org as the member service needs it: its row, source, policy and the list
    /// accepted last. A damaged org is `Invalid`; one not joined is `NotFound`.
    pub(super) fn member_state(&self, org_id: &str) -> Result<MemberState> {
        match self.read().get(org_id) {
            Some(Slot::Joined(joined)) => Ok(MemberState {
                row: joined.row.clone(),
                source: joined.source.clone(),
                policy: joined.policy.clone(),
                roster: joined
                    .roster
                    .as_ref()
                    .map(|kept| (kept.roster.clone(), kept.text.clone())),
            }),
            Some(Slot::Damaged { .. }) => Err(Error::Invalid(damaged_text(org_id))),
            Some(Slot::Pending(_)) | None => Err(not_joined(org_id)),
        }
    }

    /// Signs `text` with this PC's Sage ID (`sign_with_identity`): the secret key stays in the
    /// secret store this service holds.
    pub(crate) async fn sign(&self, text: &str, trusted_comment: &str) -> crate::Result<String> {
        crate::accounts::sign_with_identity(self.store(), self.secrets(), text, trusted_comment)
            .await
    }

    pub(super) fn store(&self) -> &Store {
        &self.inner.store
    }

    pub(super) fn secrets(&self) -> &dyn SecretStore {
        self.inner.secrets.as_ref()
    }

    pub(super) fn now(&self) -> DateTime<Utc> {
        self.inner.clock.now()
    }

    /// Writes an Update's settings, then its fetch. If the fetch can't be recorded, the old
    /// settings are put back.
    async fn store_settings(
        &self,
        row: &OrgRow,
        old: &OrgRow,
        audit: Option<&AuditTarget>,
    ) -> Result<()> {
        let store = &self.inner.store;
        store
            .update_org_settings(&row.id, &row.name, &row.source, &row.policy_key)
            .await?;
        let last_fetch_at = row.last_fetch_at.as_deref().unwrap_or_default();
        let last_issued_at = row.last_issued_at.as_deref().unwrap_or_default();
        let recorded = store
            .record_org_fetch_and_membership(
                &row.id,
                last_fetch_at,
                last_issued_at,
                &row.member,
                audit,
            )
            .await;
        if let Err(e) = recorded {
            let restored = store
                .update_org_settings(&old.id, &old.name, &old.source, &old.policy_key)
                .await;
            if let Err(again) = restored {
                tracing::warn!(
                    "org {:?}: its old settings were not put back: {again}",
                    old.id
                );
            }
            return Err(e);
        }
        Ok(())
    }

    /// The error of a join whose fetch or policy failed, after taking out what it stored.
    fn join_failed(&self, code: &JoinCode, why: String) -> Error {
        self.forget_creds(code);
        Error::Other(format!("could not join {}: {why}", code.name))
    }

    /// Takes out the sign-in details a failed join stored. A SOPS org keeps its age key: the
    /// person has sent its public half to the admin.
    fn forget_creds(&self, code: &JoinCode) {
        if matches!(code.source, SourceSettings::Sops(_)) {
            return;
        }
        if let Err(e) = SourceCreds::forget(self.inner.secrets.as_ref(), &code.org_id) {
            tracing::warn!(
                "org {:?}: its sign-in details were not taken out: {e}",
                code.org_id
            );
        }
    }

    fn source(&self, settings: &SourceSettings) -> Arc<dyn Source> {
        let make = self
            .inner
            .sources
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        Arc::from(make(settings))
    }

    fn summary_now(&self, org_id: &str) -> Option<OrgSummary> {
        self.read().get(org_id).map(|slot| summary_of(org_id, slot))
    }

    fn with_joined<T>(&self, org_id: &str, change: impl FnOnce(&mut Joined) -> T) -> Option<T> {
        match self.write().get_mut(org_id) {
            Some(Slot::Joined(joined)) => Some(change(joined)),
            _ => None,
        }
    }

    fn failed_at(&self) -> std::sync::MutexGuard<'_, HashMap<String, DateTime<Utc>>> {
        self.inner
            .failed_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The lock for changes to `org_id`.
    async fn lock(&self, org_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        self.org_lock(org_id).lock_owned().await
    }

    /// The lock for changes to `org_id`, if nothing holds it now.
    fn try_lock(&self, org_id: &str) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        self.org_lock(org_id).try_lock_owned().ok()
    }

    fn org_lock(&self, org_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.inner
            .locks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(org_id.to_string())
            .or_default()
            .clone()
    }

    /// The orgs, whether or not a panic poisoned the lock: each change is made whole.
    fn read(&self) -> RwLockReadGuard<'_, BTreeMap<String, Slot>> {
        self.inner
            .orgs
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, BTreeMap<String, Slot>> {
        self.inner
            .orgs
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Joined {
    /// Why this PC is not on the account's member list, when it is not: the org then gives no
    /// values, whatever it holds (members spec §6.4).
    fn not_member(&self) -> Option<NotMember> {
        let member = &self.row.member;
        match member.membership {
            Membership::Removed => Some(NotMember::Removed),
            Membership::Waiting if member.id_changed() => Some(NotMember::IdChanged),
            Membership::Waiting => Some(NotMember::Waiting),
            Membership::Legacy | Membership::Active => None,
        }
    }

    fn lookup(&self, name: &str) -> OrgLookup {
        if let Some(why) = self.not_member() {
            return OrgLookup::NotMember(why);
        }
        if let Some(entries) = &self.entries {
            return match entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)) {
                Some((key, value)) => OrgLookup::Value {
                    value: value.clone(),
                    is_plain: self.policy.as_ref().is_some_and(|p| p.is_plain(key)),
                },
                None => OrgLookup::NotDefined,
            };
        }
        match &self.status {
            OrgStatus::Revoked => OrgLookup::Revoked,
            OrgStatus::Expired => OrgLookup::Expired,
            OrgStatus::PolicyInvalid { error } => OrgLookup::PolicyInvalid(error.clone()),
            OrgStatus::Connected | OrgStatus::Offline { .. } | OrgStatus::Pending => {
                OrgLookup::Offline
            }
        }
    }

    fn listing(&self) -> Vec<OrgEntry> {
        let (Some(entries), Some(policy)) = (&self.entries, &self.policy) else {
            return Vec::new();
        };
        if self.not_member().is_some() {
            return Vec::new();
        }
        let locked = policy.personal != PersonalMode::Override;
        let mut out: Vec<OrgEntry> = entries
            .iter()
            .map(|(name, value)| {
                let plain = policy.is_plain(name);
                OrgEntry {
                    name: name.clone(),
                    kind: if plain {
                        EntryKind::Plain
                    } else {
                        EntryKind::Secret
                    },
                    value: plain.then(|| value.to_string()),
                    locked,
                    used_by: Vec::new(),
                }
            })
            .collect();
        out.sort_by_key(|entry| entry.name.to_lowercase());
        out
    }

    /// The status in plain words, with why the last member list was not accepted.
    fn status_text(&self) -> String {
        let text = self.fetch_text();
        match &self.roster_error {
            Some(error) => format!("{text}; member list not accepted: {error}"),
            None => text,
        }
    }

    fn fetch_text(&self) -> String {
        match (self.not_member(), &self.reason) {
            (Some(NotMember::Removed), _) => return format!("Removed from {}", self.row.name),
            (Some(why @ (NotMember::IdChanged | NotMember::Waiting)), Some(reason)) => {
                return format!("{} ({reason})", why.text(&self.row.name))
            }
            (Some(why @ NotMember::IdChanged), None) => return why.text(&self.row.name),
            (Some(NotMember::Waiting), None) | (None, _) => {}
        }
        let with_reason = |text: &str| match &self.reason {
            Some(reason) => format!("{text} ({reason})"),
            None => text.to_string(),
        };
        let copy = self
            .copy_until
            .filter(|_| self.entries.is_some())
            .map(stamp);
        match (&self.status, copy) {
            (OrgStatus::Connected, _) => "connected".into(),
            // The time the copy holds until is the summary's `copy_until`, which the UI shows in
            // local time beside the status: the words don't repeat it in UTC.
            (OrgStatus::Offline { until: Some(_) }, _) => {
                format!("{}; using the saved copy", with_reason("offline"))
            }
            (OrgStatus::Offline { until: None }, _) => {
                format!("{}, with no saved copy", with_reason("offline"))
            }
            (OrgStatus::Revoked, _) => with_reason("access revoked"),
            (OrgStatus::PolicyInvalid { error }, Some(_)) => {
                format!("policy invalid: {error}; using the saved copy")
            }
            (OrgStatus::PolicyInvalid { error }, None) => format!("policy invalid: {error}"),
            (OrgStatus::Expired, _) => "secrets expired offline; reconnect to refresh".into(),
            (OrgStatus::Pending, _) => PENDING_TEXT.into(),
        }
    }
}

fn summary_of(id: &str, slot: &Slot) -> OrgSummary {
    match slot {
        Slot::Joined(joined) => OrgSummary {
            id: id.to_string(),
            name: joined.row.name.clone(),
            source_kind: joined.row.source.kind().to_string(),
            address: joined.row.source.shown_address(),
            key_fingerprint: key_fingerprint(&joined.row.policy_key).unwrap_or_default(),
            status_text: joined.status_text(),
            status: joined.status.clone(),
            last_fetch_at: joined.row.last_fetch_at.clone(),
            copy_until: joined
                .copy_until
                .filter(|_| joined.entries.is_some())
                .map(stamp),
            policy_summary: joined
                .policy
                .as_ref()
                .map(OrgPolicy::summary)
                .unwrap_or_default(),
            personal_mode: joined.policy.as_ref().map(|p| p.personal),
            shell_secrets: joined.policy.as_ref().is_some_and(|p| p.shell_secrets),
            use_rules: joined.policy.as_ref().map(|p| p.use_rules.clone()),
            membership: joined.row.member.membership,
            role: joined.row.member.role,
            roster_seq: joined.row.member.last_roster_seq,
            roster_error: joined.roster_error.clone(),
            member_count: joined
                .roster
                .as_ref()
                .map(|kept| u32::try_from(kept.roster.members.len()).unwrap_or(u32::MAX)),
            not_member_text: joined.not_member().map(|why| why.text(&joined.row.name)),
            request_code: joined
                .row
                .pending_request
                .as_ref()
                .filter(|_| joined.row.member.membership == Membership::Waiting)
                .map(|request| request.code.clone()),
        },
        Slot::Damaged { name, error, .. } => OrgSummary {
            id: id.to_string(),
            name: name.clone(),
            source_kind: String::new(),
            address: String::new(),
            key_fingerprint: String::new(),
            status: OrgStatus::PolicyInvalid {
                error: error.clone(),
            },
            status_text: format!("policy invalid: {error}"),
            last_fetch_at: None,
            copy_until: None,
            policy_summary: Vec::new(),
            personal_mode: None,
            shell_secrets: false,
            use_rules: None,
            // Its member list can't be read, so it fails closed as `Orgs::access` does: waiting.
            membership: Membership::Waiting,
            role: None,
            roster_seq: None,
            roster_error: None,
            member_count: None,
            not_member_text: Some(NotMember::Waiting.text(name)),
            request_code: None,
        },
        Slot::Pending(code) => OrgSummary {
            id: id.to_string(),
            name: code.name.clone(),
            source_kind: code.source.kind().to_string(),
            address: code.source.shown_address(),
            key_fingerprint: key_fingerprint(&code.policy_key).unwrap_or_default(),
            status: OrgStatus::Pending,
            status_text: PENDING_TEXT.into(),
            last_fetch_at: None,
            copy_until: None,
            policy_summary: Vec::new(),
            personal_mode: None,
            shell_secrets: false,
            use_rules: None,
            membership: Membership::Legacy,
            role: None,
            roster_seq: None,
            roster_error: None,
            member_count: None,
            not_member_text: None,
            request_code: None,
        },
    }
}

/// The policy of a fetch, verified against the org's key and id, and not older than the last
/// one accepted.
fn verify(
    policy_key: &str,
    org_id: &str,
    last_issued_at: Option<&str>,
    fetched: &Fetched,
) -> std::result::Result<OrgPolicy, PolicyError> {
    let policy = verify_policy(&fetched.policy, policy_key, org_id)?;
    policy.check_not_rolled_back(last_issued_at)?;
    Ok(policy)
}

/// The member list of a fetch, if it can be taken. The list accepted last, fetched again, is
/// known by its hash (`last_roster_hash`) and taken as it is: its signer was checked when it was
/// accepted, and a key dropped from `admins` since does not undo that (members spec §6.1). Any
/// other list must be signed by the root key or an admin the policy names now, and be newer
/// than the last: a list of the same `seq` with another text is refused.
fn check_roster(
    row: &OrgRow,
    policy: &OrgPolicy,
    signed: &str,
) -> std::result::Result<KeptRoster, RosterError> {
    if let Some(hash) = &row.member.roster_hash {
        if let Ok((roster, text)) = open_accepted_roster(signed, &row.id) {
            if roster_hash(&text) == *hash {
                return Ok(KeptRoster {
                    signed: signed.to_string(),
                    roster,
                    text,
                });
            }
        }
    }
    let accepted = verify_roster(signed, &row.policy_key, &policy.admins, &row.id)?;
    accepted.roster.check_seq(row.member.last_roster_seq)?;
    accepted.roster.check_owners(
        accepted.signer == row.policy_key,
        row.member.owners_hash.as_deref(),
    )?;
    Ok(KeptRoster {
        signed: signed.to_string(),
        roster: accepted.roster,
        text: accepted.text,
    })
}

/// The list saved in an offline copy, if it is the one the row accepted last: the same `seq`
/// and the same hash.
fn open_saved_roster(signed: &str, row: &OrgRow) -> std::result::Result<(Roster, String), String> {
    let (roster, text) = open_accepted_roster(signed, &row.id).map_err(|e| e.to_string())?;
    let member = &row.member;
    if Some(roster.seq) != member.last_roster_seq || Some(roster_hash(&text)) != member.roster_hash
    {
        return Err("it is not the list accepted last".into());
    }
    Ok((roster, text))
}

/// Scrubs every secret value of a fetch from what Dots writes from now on. Plain values are
/// shown anyway, so they are left alone.
fn add_secrets(policy: &OrgPolicy, entries: &BTreeMap<String, Zeroizing<String>>) {
    for (name, value) in entries {
        if !policy.is_plain(name) {
            redact::global().add(name, value);
        }
    }
}

/// Whether the org should be fetched before a run: no policy accepted, no good fetch, or the
/// last one at least `refresh_minutes` ago.
fn is_stale(row: &OrgRow, refresh_minutes: Option<u32>, now: DateTime<Utc>) -> bool {
    let last = row.last_fetch_at.as_deref().and_then(parse_time);
    match (refresh_minutes, last) {
        (Some(minutes), Some(last)) => now - last >= Duration::minutes(minutes.into()),
        _ => true,
    }
}

/// Checks that `creds` are the kind of sign-in details the source takes, before they are
/// stored.
fn check_creds_fit(source: &SourceSettings, creds: &SourceCreds) -> Result<()> {
    let (fits, needs) = match source {
        SourceSettings::OpenBao(s) if s.auth == BaoAuth::Token => (
            matches!(creds, SourceCreds::Token { .. }),
            "this org's OpenBao signs in with a token",
        ),
        SourceSettings::OpenBao(_) => (
            matches!(creds, SourceCreds::Login { .. }),
            "this org's OpenBao signs in with a username and password",
        ),
        SourceSettings::Infisical(_) => (
            matches!(creds, SourceCreds::Machine { .. }),
            "this org's Infisical signs in with a machine identity's client id and secret",
        ),
        SourceSettings::Sops(_) => (
            matches!(creds, SourceCreds::Age { .. }),
            "this org's SOPS file is opened with this PC's age key",
        ),
    };
    if !fits {
        return Err(Error::Invalid(needs.to_string()));
    }
    Ok(())
}

/// Whether an Update from `old` to `new` needs the sign-in details given again: any change to an
/// OpenBao or Infisical source's settings (its address or site, auth method, mounts, namespace,
/// path, project, environment or folder), or a change of kind. A SOPS file's new location
/// keeps this PC's age key, which is never sent anywhere.
fn source_changed(old: &SourceSettings, new: &SourceSettings) -> bool {
    match (old, new) {
        (SourceSettings::Sops(_), SourceSettings::Sops(_)) => false,
        _ => old != new,
    }
}

/// Puts the sign-in details an Update replaced back; a failure is logged.
fn restore_creds(secrets: &dyn SecretStore, org_id: &str, old: Option<&SourceCreds>) {
    let restored = match old {
        Some(creds) => creds.save(secrets, org_id),
        None => SourceCreds::forget(secrets, org_id),
    };
    if let Err(e) = restored {
        tracing::warn!("org {org_id:?}: its old sign-in details were not put back: {e}");
    }
}

/// What a new join code changes for a joined org, in plain words.
fn changes(old: &OrgRow, code: &JoinCode) -> Vec<String> {
    let mut out = Vec::new();
    if old.name != code.name {
        out.push(format!("name changes from {} to {}", old.name, code.name));
    }
    if old.source.kind() != code.source.kind() {
        out.push(format!(
            "source changes from {} at {} to {} at {}",
            kind_name(&old.source),
            old.source.shown_address(),
            kind_name(&code.source),
            code.source.shown_address()
        ));
    } else {
        let (before, after) = (fields(&old.source), fields(&code.source));
        let keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
        for key in keys.into_iter().filter(|key| *key != "kind") {
            let (was, will) = (before.get(key), after.get(key));
            if was != will {
                out.push(format!(
                    "{key} changes from {} to {}",
                    shown(key, was),
                    shown(key, will)
                ));
            }
        }
    }
    if !same_policy_key(&old.policy_key, &code.policy_key) {
        let fingerprint = |key: &str| key_fingerprint(key).unwrap_or_default();
        out.push(format!(
            "{KEY_CHANGE} from {} to {}: the key that signs the org's policy is new, so accept \
             this code only if your admin told you the key changed",
            fingerprint(&old.policy_key),
            fingerprint(&code.policy_key)
        ));
    }
    out
}

/// The settings' fields by name, as the join code spells them.
fn fields(source: &SourceSettings) -> serde_json::Map<String, Value> {
    match serde_json::to_value(source) {
        Ok(Value::Object(fields)) => fields,
        _ => serde_json::Map::new(),
    }
}

/// A setting's value as a line of `changes` shows it. An address, a site or a location is shown
/// as `shown_address` shows it: a URL's query may carry a token.
fn shown(key: &str, value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "(none)".into(),
        Some(Value::String(text)) if matches!(key, "address" | "site_url" | "location") => {
            shown_address(text)
        }
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

/// The kind of source as the person reads it.
fn kind_name(source: &SourceSettings) -> &'static str {
    match source {
        SourceSettings::OpenBao(_) => "OpenBao",
        SourceSettings::Infisical(_) => "Infisical",
        SourceSettings::Sops(_) => "SOPS file",
    }
}

fn damaged_text(org_id: &str) -> String {
    format!("the settings of org '{org_id}' are damaged; remove it and join it again")
}

pub(super) fn not_joined(org_id: &str) -> Error {
    Error::NotFound(format!("no org '{org_id}' is joined on this PC"))
}

/// When a copy fetched `at` runs out, `offline_hours` later.
fn copy_end(at: DateTime<Utc>, offline_hours: u32) -> DateTime<Utc> {
    at.checked_add_signed(Duration::hours(offline_hours.into()))
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

/// A time as the orgs table keeps it: RFC 3339, UTC, to the millisecond.
pub(super) fn stamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub(super) fn parse_time(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

/// Runs file work on the blocking pool: the offline copy's reads, writes and renames block.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| Error::Other(format!("an offline copy task failed: {e}")))?
}

/// Deletes the temp files a crash left beside the offline copies. They hold only protected
/// bytes, but no stray copy of an org's secrets should stay.
fn sweep_temp(dir: &Path) {
    let Ok(listing) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in listing.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "tmp") && path.is_file() {
            if let Err(e) = std::fs::remove_file(&path) {
                tracing::warn!("{} was not deleted: {e}", path.display());
            }
        }
    }
}
