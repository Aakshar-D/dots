//! Accounts: the Dots ID of this install, and (later) the members and workspaces built on it
//! (accounts design §5).

pub mod api_keys;
pub mod edit;
pub mod guardrails;
mod identity;
pub mod kit;
pub mod kit_install;
pub mod kit_make;
mod membership;
mod permissions;
mod request;
pub mod roster;
mod scope;
mod workspaces;

pub use guardrails::{
    dot_rails, enforced_rails, rails_in, rails_state, unknown_rails, ApprovalGuardrail, DotRails,
    GitAction, GuardRole, Guardrails, PolicyCeiling, PresetCeiling, RailsState,
};
pub use identity::{
    ensure_identity, identity, set_profile, sign_with_identity, Identity, IDENTITY_SECRET,
    MAX_EMAIL, MAX_PROFILE_NAME,
};
pub use kit::{
    device_details_in, kit_envelope, kit_hash, parse_kit, parse_kit_file, secrets_in, verify_kit,
    AcceptedKit, Device, Kit, KitApp, KitContext, KitError, KitFile, KitPlugin, KitServer,
    KitSkill, KitSol, KitVariable, Leak, LeakKind, PluginFrom, KIT_ENVELOPE_VERSION,
    KIT_FILE_SUFFIX, KIT_FILE_VERSION, KIT_VERSION, MAX_KIT_BYTES, MAX_KIT_FILE,
    MAX_KIT_FILE_BYTES, MAX_KIT_ITEMS, MAX_KIT_NOTE, MAX_SIGNER_NAME, MAX_SKILL_FILES,
};
pub use kit_install::{
    app_key, code_items, fetch_key, plugin_key, repo_label, sol_key, write_folder, AcceptedMark,
    CodeItem, ItemNote, KitAnswer, KitInstalled, KitItem, KitOffer, KnownSigner, OfferState,
    TrustedSigner,
};
pub use kit_make::{
    draft_kit, read_skill_files, DraftLeak, KitDraft, KitInputs, KitPick, KitPicks, KitPluginPick,
    KitRepo, KitSaved,
};
pub use membership::{Membership, NotMember};
pub use permissions::{
    access, access_dot, access_in, account_label, can, require, require_dot, require_in,
    require_team, role_matrix, workspace_name, Access, Permission, RoleRow,
};
pub use request::{make_request, parse_request, AccessRequest, RequestError, REQUEST_PREFIX};
pub use roster::{
    open_accepted_roster, parse_roster, roster_envelope, roster_hash, verify_roster, Accepted,
    Member, Role, Roster, RosterError, Workspace, WorkspaceRole, ROSTER_ENVELOPE_VERSION,
    ROSTER_VERSION,
};
pub use scope::{current_scope, set_current_scope, CurrentScope, DEFAULT_WORKSPACE, PERSONAL};
pub use workspaces::{
    refusals_in, visible_workspaces, workspace_id_for, DotAccess, Refusals, WorkspaceView,
};
