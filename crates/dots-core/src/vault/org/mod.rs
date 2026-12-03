//! Orgs (env vault spec §6): entries an admin's service holds for a team, under a policy signed
//! with the org's minisign key, joined with a join code.

pub mod join;
mod members;
pub mod offline;
pub mod policy;
pub mod row;
pub mod service;
pub mod signed;
pub mod sources;
pub mod timers;

pub use join::{
    check_org_id, key_fingerprint, parse_join_code, same_policy_key, shown_address, BaoAuth,
    InfisicalSettings, InviteOffer, JoinCode, OpenBaoSettings, SopsSettings, SourceSettings,
};
pub use members::{
    CreatedInvite, DraftView, EditOutcome, GitActionView, GuardrailsView, InviteState, InviteView,
    JoinsMember, KeyView, MemberView, MembersView, RequestPreview,
};
#[cfg(windows)]
pub use offline::Dpapi;
#[cfg(target_os = "macos")]
pub use offline::KeychainProtector;
#[cfg(feature = "test-support")]
pub use offline::TestProtector;
pub use offline::{
    delete_offline, offline_path, os_protector, read_offline, write_offline, NoProtector,
    OfflineCopy, Protector, OFFLINE_DIR,
};
pub use policy::{
    may_use_in, parse_policy, AuditTarget, OrgPolicy, PersonalMode, PolicyError, RosterMode,
    UseRules, DEFAULT_REFRESH_MINUTES, POLICY_V1, POLICY_VERSION, POLICY_VERSIONS,
};
pub use row::{MemberRow, OrgRow, PendingRequest};
pub use service::{
    JoinPreview, OrgEntry, OrgLookup, OrgStatus, OrgSummary, OrgView, Orgs, SourceFactory,
    KEY_CHANGE, RETRY_AFTER,
};
pub use signed::{envelope, verify_policy};
pub use sources::{
    http_client, http_client_with_timeout, source_for, Fetched, Infisical, OpenBao, PublishError,
    Sops, Source, SourceCreds, SourceError, KIT_ENTRY, POLICY_ENTRY,
};
pub use timers::OrgTimers;
