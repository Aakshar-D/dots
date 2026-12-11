//! One sample of every type the UI receives or sends, written to
//! `ui/src/api/__fixtures__/contract.json`. The UI's contract test parses each sample with its
//! schema, so a field renamed or added on one side fails the other side's tests.
//! Regenerate after changing a type: `UPDATE_CONTRACT=1 cargo test -p dots-app contract`.

use std::collections::BTreeMap;

use dots_core::accounts::api_keys::{ApiKeyView, CreatedApiKey};
use dots_core::accounts::edit::RosterEdit;
use dots_core::accounts::{
    CodeItem, CurrentScope, DotAccess, DraftLeak, Identity, ItemNote, Kit, KitApp, KitContext,
    KitDraft, KitInstalled, KitOffer, KitPlugin, KitSaved, KitServer, KitSkill, KitSol,
    KitVariable, KnownSigner, LeakKind, Membership, OfferState, PluginFrom, Refusals, Role,
    WorkspaceRole, WorkspaceView,
};
use dots_core::browser::BrowserStatus;
use dots_core::checkpoint::{
    ChangedFile, ChangesPreview, ChangesState, FileAction, PlannedFile, RunChanges, UndoOutcome,
};
use dots_core::claude_agents::{
    AgentFormat, AgentImport, AgentSourceKind, ImportFailure, ScannedAgent,
};
use dots_core::claude_usage::{ClaudeBlock, ClaudeProject, ClaudeScan, ClaudeTotals, ClaudeUsage};
use dots_core::code_files::{CodeEntry, CodeFile, CodeListing, CodeSaved, CodeSide, FileSides};
use dots_core::code_lsp::{LspEvent, ServerInfo};
use dots_core::code_work::{CodeStatus, GitMark, MarkedFile, SearchMatch, SearchResults};
use dots_core::context::Document;
use dots_core::engine::EngineEvent;
use dots_core::events::RuntimeEvent;
use dots_core::kit::InstalledPlugin;
use dots_core::library::{
    AppConfig, AppOrigin, CatalogStatus, ContextConfig, LibraryConfig, LibraryItem, LibraryKind,
    McpCatalog, McpServerConfig, PluginConfig, SkillConfig, Uses,
};
use dots_core::library_service::{
    ContextDetail, ContextDocuments, EntrySource, EnvVariable, LibraryEntry, McpProbe,
    PluginDetail, ScannedSkill, ScopedCatalog, SkillDetail,
};
use dots_core::managed_policy::ManagedPolicy;
use dots_core::mcp::McpTool;
use dots_core::model::*;
use dots_core::phone::{PairingView, PhoneStatus};
use dots_core::policy::guard::classify;
use dots_core::policy::{allow_candidates, Action, ApprovalGuard, Policy, Preset};
use dots_core::result_check::{CheckEvent, ResultCheck, Verdict};
use dots_core::schedule::Schedule;
use dots_core::scheduler::MAX_ATTEMPTS;
use dots_core::settings::{Settings, MAX_CONCURRENT_RUNS, MAX_GLOBAL_INSTRUCTIONS};
use dots_core::setup::{SetupAnswer, SetupApplied, SetupProposal, SetupRequest, SetupRound};
use dots_core::skill_creator::{DraftRequest, DraftSummary};
use dots_core::store::{HistoryRow, HistoryState, OpenDotUsage, PhoneAction, PhoneDevice};
use dots_core::usage_counts::{Report, UsageCountsState};
use dots_core::vault::audit::{AuditView, Event as AuditEvent, SendState};
use dots_core::vault::org::{
    BaoAuth, CreatedInvite, DraftView, EditOutcome, InviteOffer, InviteState, InviteView,
    JoinPreview, JoinsMember, KeyView, MemberView, MembersView, OrgEntry, OrgStatus, OrgSummary,
    PersonalMode, RequestPreview, SourceCreds, UseRules,
};
use dots_core::vault::{
    Consumer, EntryKind, EnvEntry, GrantState, GrantStatus, Missing, Unresolved, ValueSource,
};
use serde_json::{json, Value};

use crate::error::{CmdError, CmdErrorKind};
use crate::state::StartupError;
use crate::terminal::TerminalEvent;
use crate::update::UpdateNote;

mod teams;

const TS: &str = "2026-10-09T12:00:00.000Z";

fn ts(s: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(s)
        .expect("a sample time parses")
        .with_timezone(&chrono::Utc)
}

/// How the core refuses a Viewer in the Platform workspace of Acme Engineering.
fn viewer_in_platform(action: &str) -> String {
    format!(
        "Acme Engineering: a Viewer in the Platform workspace can't {action}. Ask an Admin or Owner."
    )
}

fn to(v: impl serde::Serialize) -> Value {
    serde_json::to_value(v).expect("sample serializes")
}

fn spec() -> DotSpec {
    let mut s = DotSpec::new(
        "nightly-tests",
        "Run the tests and summarize failures.",
        "C:/dev/app",
    );
    s.schedule = Some(Schedule::cron("0 0 2 * * *"));
    s.spend_cap = dots_core::spend::DotCaps {
        daily_usd: Some(2.0),
        daily_tokens: None,
    };
    s.context_rules = Some(dots_core::context_rules::ContextRules {
        enabled: true,
        compact_at: 50,
        clear_at: 75,
    });
    s.uses = Uses {
        mcp_servers: vec!["github".into()],
        skills: vec!["pdf".into()],
        plugins: vec!["pdf-tools".into()],
        context: vec!["company".into()],
        apps: vec!["projects".into()],
    };
    s
}

fn local_spec() -> DotSpec {
    let mut s = DotSpec::new("notes", "Tidy the notes folder.", "C:/notes");
    s.engine = EngineKind::Local;
    s.model = "google/gemma-4-12b-qat".into();
    s.endpoint_url = Some("http://127.0.0.1:1234".into());
    s.workspace_mode = WorkspaceMode::Folder;
    s.policy = Policy::preset(Preset::ReadOnly);
    s
}

fn dot() -> Dot {
    Dot {
        id: "01J0DOT".into(),
        has_webhook_token: true,
        created_at: TS.into(),
        updated_at: TS.into(),
        seen_at: Some(TS.into()),
        org_id: None,
        workspace_id: "default".into(),
        made: None,
        spec: spec(),
    }
}

fn stdio_server() -> McpServerConfig {
    McpServerConfig::Stdio {
        command: "npx".into(),
        args: vec!["-y".into(), "@modelcontextprotocol/server-github".into()],
        cwd: None,
        env: [("GITHUB_TOKEN".to_string(), "${GITHUB_TOKEN}".to_string())].into(),
    }
}

fn http_server() -> McpServerConfig {
    McpServerConfig::Http {
        url: "https://mcp.example.com/mcp".into(),
        headers: [(
            "Authorization".to_string(),
            "Bearer ${EXAMPLE_TOKEN}".to_string(),
        )]
        .into(),
    }
}

fn skill_config() -> LibraryConfig {
    LibraryConfig::Skill(SkillConfig {
        path: "C:/skills/pdf".into(),
    })
}

fn plugin_config() -> LibraryConfig {
    LibraryConfig::Plugin(PluginConfig {
        path: "C:/plugins/pdf-tools".into(),
        installed_id: Some("pdf-tools@market".into()),
        run_hooks: false,
    })
}

fn context_config() -> LibraryConfig {
    LibraryConfig::Context(ContextConfig {
        path: "C:/notes/company".into(),
        description: "How we work: style, people, runbooks".into(),
        every_dot: true,
    })
}

fn app_config() -> LibraryConfig {
    LibraryConfig::App(AppConfig {
        title: "Projects".into(),
        description: "Projects, tasks and to-dos, shared by you and your sols".into(),
        version: 3,
        previous_version: Some(2),
        last_version: 4,
        every_dot: true,
        can_start_dots: true,
        origin: AppOrigin::Bundled {
            release: "0.4.0".into(),
        },
        changed: false,
        start_asked: true,
    })
}

/// A config of every kind and transport, as `library_add` takes them.
fn library_configs() -> Vec<LibraryConfig> {
    vec![
        LibraryConfig::McpServer(stdio_server()),
        LibraryConfig::McpServer(http_server()),
        skill_config(),
        plugin_config(),
        context_config(),
        app_config(),
        LibraryConfig::App(AppConfig {
            origin: AppOrigin::Proposed,
            previous_version: None,
            ..match app_config() {
                LibraryConfig::App(c) => c,
                _ => unreachable!(),
            }
        }),
    ]
}

fn library_item(id: &str, name: &str, config: LibraryConfig) -> LibraryItem {
    LibraryItem {
        id: id.into(),
        name: name.into(),
        config,
        owner_id: None,
        created_at: TS.into(),
        updated_at: TS.into(),
    }
}

fn tool() -> McpTool {
    McpTool {
        name: "search_issues".into(),
        title: Some("Search issues".into()),
        description: Some("Search the issues of a repository.".into()),
        input_schema: json!({"type": "object", "properties": {"query": {"type": "string"}}}),
        annotations: Some(json!({"readOnlyHint": true})),
    }
}

fn catalog(status: CatalogStatus) -> McpCatalog {
    let tools = to([tool()]);
    McpCatalog {
        server_id: "01J0SRV".into(),
        status,
        accepted_fingerprint: Some("fp-accepted".into()),
        accepted_tools: Some(tools.clone()),
        seen_fingerprint: Some("fp-seen".into()),
        seen_tools: Some(tools),
        checked_at: Some(TS.into()),
        error: None,
    }
}

/// An entry of every kind: a server whose list changed, a plugin's own server, a skill that
/// could not be read, and a plugin with every part.
fn library_entries() -> Vec<LibraryEntry> {
    let users = vec![DotRef {
        id: "01J0DOT".into(),
        name: "nightly-tests".into(),
    }];
    let bare = |item: LibraryItem, used_by: Vec<DotRef>| LibraryEntry {
        item,
        used_by,
        catalog: None,
        catalogs: vec![],
        confirmed_origins: Default::default(),
        missing_variables: vec![],
        skill: None,
        plugin: None,
        context: None,
        problem: None,
        dots_folder: false,
        source: None,
    };
    let github = library_item(
        "01J0SRV",
        "github",
        LibraryConfig::McpServer(stdio_server()),
    );
    let mut owned = library_item(
        "01J0SRV2",
        "plugin-pdf-tools-render",
        LibraryConfig::McpServer(http_server()),
    );
    owned.owner_id = Some("01J0PLG".into());
    let skill = library_item("01J0SKL", "pdf", skill_config());
    let plugin = library_item("01J0PLG", "pdf-tools", plugin_config());
    let company = library_item("01J0CTX", "company", context_config());
    let projects = library_item("01J0APP", "projects", app_config());
    vec![
        LibraryEntry {
            catalog: Some(catalog(CatalogStatus::Changed)),
            // Its catalog in Personal and in the org joined.
            catalogs: vec![
                ScopedCatalog {
                    scope: "personal".into(),
                    catalog: catalog(CatalogStatus::Changed),
                    stored: true,
                    used_by: users.clone(),
                },
                // Checked in the org, and used by none of its dots.
                ScopedCatalog {
                    scope: "acme-eng".into(),
                    catalog: catalog(CatalogStatus::Accepted),
                    stored: true,
                    used_by: vec![],
                },
            ],
            missing_variables: vec!["GITHUB_TOKEN".into()],
            ..bare(github, users.clone())
        },
        LibraryEntry {
            catalog: Some(catalog(CatalogStatus::Accepted)),
            catalogs: vec![ScopedCatalog {
                scope: "personal".into(),
                catalog: catalog(CatalogStatus::Accepted),
                stored: true,
                used_by: users.clone(),
            }],
            // The origins confirmed for an http server, by scope.
            confirmed_origins: [
                (
                    "acme-eng".to_string(),
                    vec!["https://mcp.acme.example".to_string()],
                ),
                (
                    "personal".to_string(),
                    vec!["https://mcp.example.com".to_string()],
                ),
            ]
            .into(),
            ..bare(owned, users.clone())
        },
        LibraryEntry {
            skill: Some(SkillDetail {
                description: "Fill and read PDF forms.".into(),
            }),
            problem: Some("SKILL.md not found".into()),
            dots_folder: true,
            ..bare(skill, vec![])
        },
        LibraryEntry {
            plugin: Some(PluginDetail {
                version: Some("1.2.0".into()),
                description: Some("PDF tools.".into()),
                skills: vec!["pdf-tools:merge".into()],
                commands: vec!["split".into()],
                agents: vec!["reviewer".into()],
                servers: vec!["plugin-pdf-tools-render".into()],
                has_hooks: true,
                warnings: vec!["agents/broken.md: could not be read".into()],
            }),
            // Added from a repository: its source.
            source: Some(EntrySource {
                source: "https://github.com/acme/pdf-tools".into(),
                commit: "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d".into(),
                folder: "tools".into(),
                ref_name: Some("main".into()),
            }),
            ..bare(plugin, users.clone())
        },
        LibraryEntry {
            context: Some(ContextDetail {
                documents: 42,
                complete: true,
            }),
            ..bare(company, users.clone())
        },
        bare(projects, users),
    ]
}

/// A collection's first documents, more of them left out.
fn context_documents() -> ContextDocuments {
    ContextDocuments {
        documents: vec![Document {
            path: "people/ana.md".into(),
            title: "Ana Lima".into(),
            summary: "Owns billing".into(),
        }],
        total: 42,
        truncated: true,
        complete: true,
    }
}

/// A question that waits, an answered one, a dismissed one, and a note of Dots' own that was
/// read: every optional field of a message is set in one of them.
fn messages() -> Vec<Message> {
    let open = Message {
        id: "01J0MSG1".into(),
        dot_id: "01J0DOT".into(),
        dot_name: "nightly-tests".into(),
        run_id: Some("01J0RUN".into()),
        kind: MessageKind::Question,
        text: "Ship the release?".into(),
        choices: Some(vec!["yes".into(), "no".into()]),
        created_at: TS.into(),
        read_at: None,
        answered_at: None,
        answer_run_id: None,
        dismissed_at: None,
    };
    vec![
        open.clone(),
        Message {
            id: "01J0MSG2".into(),
            read_at: Some(TS.into()),
            answered_at: Some(TS.into()),
            answer_run_id: Some("01J0RUN3".into()),
            ..open.clone()
        },
        Message {
            id: "01J0MSG3".into(),
            choices: None,
            dismissed_at: Some(TS.into()),
            ..open.clone()
        },
        Message {
            id: "01J0MSG4".into(),
            run_id: None,
            kind: MessageKind::Note,
            text: "A follow-up was skipped because the sol is off. It was due Tue 21 Oct 09:00: \
                   check CI"
                .into(),
            choices: None,
            read_at: Some(TS.into()),
            ..open
        },
    ]
}

/// A pinned memory the dot saved in a run, and one the person wrote.
fn memories() -> Vec<Memory> {
    let dots = Memory {
        id: "01J0MEM1".into(),
        dot_id: "01J0DOT".into(),
        text: "Prefers invoices as PDF.".into(),
        pinned: true,
        source: MemorySource::Dot,
        run_id: Some("01J0RUN".into()),
        created_at: TS.into(),
        updated_at: TS.into(),
        kind: MemoryKind::Core,
        scope: MemoryScope::Dot,
        files: Vec::new(),
    };
    vec![
        dots.clone(),
        Memory {
            id: "01J0MEM2".into(),
            text: "The staging server is staging.example.com.".into(),
            pinned: false,
            source: MemorySource::Person,
            run_id: None,
            kind: MemoryKind::Semantic,
            ..dots
        },
    ]
}

/// A project's memory: a how-to a run saved about two files, and a line the capture step wrote.
fn project_memories() -> ProjectMemories {
    let how_to = Memory {
        id: "01J0PMEM1".into(),
        dot_id: String::new(),
        text: "Run the UI tests with bun x vitest run.".into(),
        pinned: false,
        source: MemorySource::Dot,
        run_id: Some("01J0RUN".into()),
        created_at: TS.into(),
        updated_at: TS.into(),
        kind: MemoryKind::Procedural,
        scope: MemoryScope::Project,
        files: vec!["ui/package.json".into(), "ui/vitest.config.ts".into()],
    };
    ProjectMemories {
        root: "C:/Users/me/code/shop".into(),
        dir: "C:/Users/me/code/shop/.sage/memory".into(),
        memories: vec![
            how_to.clone(),
            Memory {
                id: "01J0PMEM2".into(),
                text: "2026-10-10: Added the checkout page.".into(),
                source: MemorySource::Capture,
                kind: MemoryKind::Episodic,
                files: Vec::new(),
                ..how_to
            },
        ],
        skipped: 1,
    }
}

/// Weekdays, nine to six, in the computer's local time.
fn watch_hours() -> WatchHours {
    use chrono::{NaiveTime, Weekday};
    WatchHours {
        days: vec![
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
        ],
        start: NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
        end: NaiveTime::from_hms_opt(18, 0, 0).unwrap(),
    }
}

/// A folder watcher that is on, an email one Dots paused on an error, a GitHub one it paused on
/// a flood (watchers spec sections 3 and 4).
fn watchers() -> Vec<Watcher> {
    let folder = Watcher {
        id: "01J0WAT1".into(),
        dot_id: "01J0DOT".into(),
        name: "Invoices folder".into(),
        config: WatcherConfig::Folder(FolderConfig {
            path: r"C:\Users\u\Downloads\Invoices".into(),
            pattern: "*.pdf".into(),
            events: FolderEvent::ALL.to_vec(),
            recursive: true,
        }),
        hours: None,
        enabled: true,
        paused_reason: None,
        last_error: None,
        last_event_at: Some(TS.into()),
        created_at: TS.into(),
        updated_at: TS.into(),
        held_count: 0,
        next_opening: None,
    };
    vec![
        Watcher {
            hours: Some(watch_hours()),
            held_count: 4,
            next_opening: Some("2026-10-26T09:00:00+01:00".into()),
            ..folder.clone()
        },
        Watcher {
            id: "01J0WAT2".into(),
            name: "Billing mail".into(),
            config: WatcherConfig::Email(EmailConfig {
                address: "me@gmail.com".into(),
                secret: "GMAIL_APP_PASSWORD".into(),
                label: "Sage".into(),
                from: Some("billing@acme.com".into()),
                subject: Some("invoice".into()),
                has_attachment: None,
            }),
            paused_reason: Some(PausedReason::Error),
            last_error: Some(
                "Gmail refused the app password for me@gmail.com, or IMAP is off for it.".into(),
            ),
            last_event_at: None,
            ..folder.clone()
        },
        Watcher {
            id: "01J0WAT3".into(),
            name: "Repo events".into(),
            config: WatcherConfig::Github(GithubConfig {
                repos: vec!["owner/repo".into()],
                events: vec![GithubEvent::Issue, GithubEvent::PullRequest],
                secret: "GITHUB_TOKEN".into(),
                label: None,
                authors: Vec::new(),
                skip_bots: true,
                branches: Vec::new(),
            }),
            paused_reason: Some(PausedReason::Flood),
            ..folder
        },
    ]
}

/// A pending follow-up that failed to start once, and one that fired.
fn follow_ups() -> Vec<FollowUp> {
    let pending = FollowUp {
        id: "01J0FUP1".into(),
        dot_id: "01J0DOT".into(),
        from_run_id: "01J0RUN".into(),
        due_at: "2026-10-21T08:00:00.000Z".into(),
        note: "Check the build.".into(),
        status: FollowUpStatus::Pending,
        fired_run_id: None,
        attempts: 1,
        retry_at: Some("2026-10-21T08:01:00.000Z".into()),
        created_at: TS.into(),
    };
    vec![
        pending.clone(),
        FollowUp {
            id: "01J0FUP2".into(),
            status: FollowUpStatus::Fired,
            fired_run_id: Some("01J0RUN4".into()),
            attempts: 0,
            retry_at: None,
            ..pending
        },
    ]
}

fn schedule_skip() -> ScheduleSkip {
    ScheduleSkip {
        id: "01J0SKIP".into(),
        dot_id: "01J0DOT".into(),
        slot_at: "2026-10-09T11:00:00Z".into(),
        reason: "busy".into(),
        run_id: Some("01J0RUN".into()),
        created_at: "2026-10-09T11:00:01Z".into(),
    }
}

fn run_changes() -> RunChanges {
    RunChanges {
        run_id: "01J0RUN".into(),
        state: ChangesState::Recorded,
        git: true,
        files: vec![
            ChangedFile {
                path: "src/lib.rs".into(),
                status: FileStatus::Modified,
                undoable: true,
                reason: None,
            },
            ChangedFile {
                path: "notes.md".into(),
                status: FileStatus::Added,
                undoable: true,
                reason: None,
            },
            ChangedFile {
                path: "data/dump.sql".into(),
                status: FileStatus::Deleted,
                undoable: false,
                reason: Some(
                    "Larger than 20 MB: Sage did not keep a copy, so it can't be put back.".into(),
                ),
            },
        ],
        note: None,
        undone_at: None,
    }
}

fn planned_files() -> Vec<PlannedFile> {
    vec![
        PlannedFile {
            path: "src/lib.rs".into(),
            status: FileStatus::Modified,
            action: FileAction::Ready,
            reason: None,
        },
        PlannedFile {
            path: "notes.md".into(),
            status: FileStatus::Added,
            action: FileAction::Conflict,
            reason: Some("The file changed after this run.".into()),
        },
        PlannedFile {
            path: "old.txt".into(),
            status: FileStatus::Deleted,
            action: FileAction::Done,
            reason: None,
        },
        PlannedFile {
            path: "data/dump.sql".into(),
            status: FileStatus::Deleted,
            action: FileAction::Cannot,
            reason: Some(
                "Larger than 20 MB: Sage did not keep a copy, so it can't be put back.".into(),
            ),
        },
    ]
}

fn run() -> Run {
    Run {
        id: "01J0RUN".into(),
        dot_id: "01J0DOT".into(),
        root_run_id: "01J0RUN".into(),
        parent_run_id: None,
        trigger: TriggerKind::Schedule,
        payload: Some(json!({"scheduled_for": "2026-10-09T02:00:00+01:00"})),
        status: RunStatus::Succeeded,
        session_id: Some("sess-1".into()),
        workspace_path: Some("C:/Users/u/AppData/Local/dots/worktrees/01J0RUN".into()),
        branch: Some("dots/nightly-tests/01J0RUN".into()),
        base_commit: Some("0123abcd".into()),
        summary: Some("All tests pass.".into()),
        error: None,
        tokens_in: 1200,
        tokens_out: 340,
        queued_at: TS.into(),
        started_at: Some(TS.into()),
        ended_at: Some(TS.into()),
        reviewed_at: None,
        retry_of: None,
        cost_usd: Some(1.32),
        hold_released: false,
        workflow_step_run_id: None,
        tokens_cache_read: 0,
        quiet_since: None,
        quiet_limit_secs: None,
        quiet_stopped: false,
        delivered_at: Some(TS.into()),
        undelivered_at: None,
        undelivered_reason: None,
        dismissed_at: None,
        delivery: Some(dots_core::model::Delivery::Delivered),
        wait_reason: None,
        wait_detail: None,
        cap_released: false,
        model: Some("sonnet".into()),
        model_tier: Some(ModelTier::Standard),
        model_reason: Some("code work: refactor".into()),
        model_fallback_from: Some("opus".into()),
        context_fill: Some(92_000),
        context_window: Some(200_000),
        result_check: Some(ResultCheck::Done {
            model: "haiku".into(),
            verdict: Verdict::HasConcerns,
            concerns: vec!["The summary says all tests pass, but two were skipped.".into()],
            confidence: Some(0.7),
        }),
    }
}

/// Every state of a result check (result check spec).
fn result_checks() -> Value {
    to([
        ResultCheck::Checking {
            model: "haiku".into(),
        },
        ResultCheck::Done {
            model: "haiku".into(),
            verdict: Verdict::LooksGood,
            concerns: vec![],
            confidence: None,
        },
        ResultCheck::Done {
            model: "haiku".into(),
            verdict: Verdict::FailedTask,
            concerns: vec!["No tests were run.".into()],
            confidence: Some(0.9),
        },
        ResultCheck::Skipped {
            reason: "The check took too long.".into(),
        },
    ])
}

/// A chat message that did not get there.
fn run_not_delivered() -> Run {
    Run {
        trigger: TriggerKind::Chat,
        payload: None,
        status: RunStatus::Failed,
        error: Some("claude CLI not found".into()),
        summary: None,
        delivered_at: None,
        undelivered_at: Some(TS.into()),
        undelivered_reason: Some("claude CLI not found".into()),
        delivery: Some(Delivery::NotDelivered),
        ..run()
    }
}

/// A chat message still waiting because the dot is busy.
fn run_waiting() -> Run {
    Run {
        trigger: TriggerKind::Chat,
        payload: None,
        status: RunStatus::Queued,
        summary: None,
        started_at: None,
        ended_at: None,
        delivered_at: None,
        delivery: Some(Delivery::Waiting),
        wait_reason: Some(WaitReason::Busy),
        ..run()
    }
}

/// A chat message waiting for its dot's spending cap (spend caps design).
fn run_capped() -> Run {
    Run {
        wait_reason: Some(WaitReason::SpendCap),
        wait_detail: Some("nightly-tests reached its $2.00 daily cap".into()),
        ..run_waiting()
    }
}

/// Today's spend: every dot under a $10.00 daily cap at 85%, one dot at its own cap.
fn spend_today() -> dots_core::spend::SpendToday {
    use dots_core::spend::{DotCaps, DotSpend, GlobalCaps, Spend, SpendToday};
    SpendToday {
        day_start: "2026-10-08T23:00:00.000Z".into(),
        day_end: "2026-10-09T23:00:00.000Z".into(),
        month_start: "2026-09-30T23:00:00.000Z".into(),
        today: Spend {
            cost_usd: 8.5,
            tokens: 1_250_000,
        },
        month: Spend {
            cost_usd: 61.25,
            tokens: 9_400_000,
        },
        caps: GlobalCaps {
            daily_usd: Some(10.0),
            daily_tokens: None,
            monthly_usd: Some(200.0),
        },
        dots: vec![
            DotSpend {
                dot_id: "01J0DOT".into(),
                dot_name: "nightly-tests".into(),
                today: Spend {
                    cost_usd: 2.0,
                    tokens: 400_000,
                },
                caps: DotCaps {
                    daily_usd: Some(2.0),
                    daily_tokens: Some(1_000_000),
                },
                shared_today: None,
            },
            DotSpend {
                dot_id: "01J0DOT2".into(),
                dot_name: "local-summarizer".into(),
                today: Spend {
                    cost_usd: 0.0,
                    tokens: 850_000,
                },
                caps: DotCaps::default(),
                shared_today: None,
            },
        ],
    }
}

/// All Claude use over a week: the person's two projects and the dots' row, with a block;
/// then a PC with no Claude Code folder.
fn claude_usage() -> Vec<ClaudeUsage> {
    let totals = |messages, sessions, input, created, read, output| ClaudeTotals {
        messages,
        sessions,
        input_tokens: input,
        cache_creation_tokens: created,
        cache_read_tokens: read,
        output_tokens: output,
    };
    let own = totals(3_900, 58, 120_000, 2_400_000, 48_000_000, 610_000);
    let dots = totals(310, 5, 9_000, 400_000, 3_100_000, 52_000);
    vec![
        ClaudeUsage {
            period: UsagePeriod::Week,
            since: TS.into(),
            folder: Some("C:/Users/u/.claude/projects".into()),
            available: true,
            scanned_at: Some(TS.into()),
            own: own.clone(),
            dots: dots.clone(),
            projects: vec![
                ClaudeProject {
                    cwd: Some("C:/Users/u/code/dots".into()),
                    name: "dots".into(),
                    totals: totals(3_000, 40, 100_000, 2_000_000, 40_000_000, 500_000),
                },
                ClaudeProject {
                    cwd: None,
                    name: dots_core::claude_usage::DOTS_ROW.into(),
                    totals: dots,
                },
                ClaudeProject {
                    cwd: Some("C:/Users/u/code/site".into()),
                    name: "site".into(),
                    totals: totals(900, 18, 20_000, 400_000, 8_000_000, 110_000),
                },
            ],
            block: Some(ClaudeBlock {
                started_at: "2026-10-09T10:10:00.000Z".into(),
                resets_at: "2026-10-09T15:10:00.000Z".into(),
                messages: 212,
                tokens: 1_400_000,
            }),
        },
        ClaudeUsage {
            period: UsagePeriod::Week,
            since: TS.into(),
            folder: Some("C:/Users/u/.claude/projects".into()),
            available: false,
            scanned_at: None,
            own: ClaudeTotals::default(),
            dots: ClaudeTotals::default(),
            projects: vec![],
            block: None,
        },
    ]
}

/// The Usage page's week: a Claude dot and a local one, and Open Dot's requests.
fn usage_summary() -> UsageSummary {
    UsageSummary {
        period: UsagePeriod::Week,
        since: TS.into(),
        rows: vec![
            UsageRow {
                dot_id: "01J0DOT".into(),
                dot_name: "nightly-tests".into(),
                engine: EngineKind::Claude,
                runs: 14,
                tokens_in: 2_000_000,
                tokens_out: 100_000,
                run_secs: 11_520,
                cost_usd: Some(18.4),
                heaviest: vec![UsageRun {
                    run_id: "01J0RUN".into(),
                    trigger: TriggerKind::Schedule,
                    started_at: TS.into(),
                    tokens_in: 170_000,
                    tokens_out: 12_000,
                    run_secs: Some(724),
                    cost_usd: Some(1.32),
                }],
            },
            UsageRow {
                dot_id: "01J0DOT2".into(),
                dot_name: "local-summarizer".into(),
                engine: EngineKind::Local,
                runs: 22,
                tokens_in: 250_000,
                tokens_out: 50_000,
                run_secs: 3_900,
                cost_usd: None,
                heaviest: vec![UsageRun {
                    run_id: "01J0RUN2".into(),
                    trigger: TriggerKind::Watcher,
                    started_at: TS.into(),
                    tokens_in: 20_000,
                    tokens_out: 4_000,
                    run_secs: None,
                    cost_usd: None,
                }],
            },
        ],
        open_dot: Some(OpenDotUsage {
            requests: 38,
            tokens_in: 152_000,
            tokens_out: 4_100,
            cost_usd: Some(0.21),
        }),
    }
}

/// A schedule run held for Claude usage until 15:10, and a watcher run held for a role.
fn held_runs() -> Vec<HeldRun> {
    vec![
        HeldRun {
            run_id: "01J0RUN4".into(),
            dot_id: "01J0DOT".into(),
            dot_name: "nightly-tests".into(),
            trigger: TriggerKind::Schedule,
            queued_at: TS.into(),
            starts_after: Some("2026-10-09T15:10:00.000Z".into()),
            reason: HoldReason::Usage,
        },
        HeldRun {
            run_id: "01J0RUN5".into(),
            dot_id: "01J0DOT2".into(),
            dot_name: "triage".into(),
            trigger: TriggerKind::Watcher,
            queued_at: TS.into(),
            starts_after: None,
            reason: HoldReason::Role {
                account: "Acme Engineering".into(),
                text: "Acme Engineering: your role no longer allows running sols".into(),
            },
        },
        HeldRun {
            run_id: "01J0RUN6".into(),
            dot_id: "01J0DOT".into(),
            dot_name: "nightly-tests".into(),
            trigger: TriggerKind::Chat,
            queued_at: TS.into(),
            starts_after: None,
            reason: HoldReason::SpendCap {
                text: "nightly-tests reached its $2.00 daily cap".into(),
                scope: dots_core::spend::CapScope::Dot,
            },
        },
    ]
}

/// A reading of `window` at `u`, resetting at 15:10 (usage and limits spec section 3).
fn limit_reading(window: &str, u: f64) -> dots_core::limits::LimitReading {
    dots_core::limits::LimitReading {
        window: window.into(),
        utilization: u,
        resets_at: "2026-10-09T15:10:00.000Z".into(),
        status: "allowed".into(),
        read_at: TS.into(),
    }
}

/// Holding two runs at 64% of the 5-hour window, then nothing held.
fn limits_states() -> [dots_core::limits::LimitsState; 2] {
    use dots_core::limits::{HoldShares, LimitsState};
    let five = limit_reading("five_hour", 0.64);
    let week = limit_reading("seven_day", 0.55);
    let holding = LimitsState {
        windows: vec![
            five.clone(),
            week.clone(),
            limit_reading("seven_day_opus", 0.2),
        ],
        five_hour: Some(five),
        weekly: Some(week),
        shares: HoldShares {
            enabled: true,
            five_hour: 60,
            weekly: 70,
        },
        holding: true,
        draining: false,
        rejected_until: None,
        held_run_ids: vec!["01J0RUN4".into(), "01J0RUN5".into()],
        hold_until: Some("2026-10-09T15:10:00.000Z".into()),
    };
    let quiet = LimitsState {
        five_hour: Some(limit_reading("five_hour", 0.12)),
        holding: false,
        held_run_ids: vec![],
        hold_until: None,
        ..holding.clone()
    };
    [holding, quiet]
}

fn approval() -> Approval {
    Approval {
        id: "01J0APR".into(),
        run_id: "01J0RUN".into(),
        tool: "Bash".into(),
        input: json!({"command": "git push origin main"}),
        input_hash: "h1".into(),
        status: ApprovalStatus::Pending,
        note: None,
        parked: false,
        resolved: false,
        created_at: TS.into(),
        decided_at: None,
        self_apply: false,
        apply_state: None,
        applied_at: None,
        mcp_fingerprint: None,
        decided_via: None,
    }
}

fn event() -> RunEventRecord {
    RunEventRecord {
        run_id: "01J0RUN".into(),
        seq: 3,
        ts: TS.into(),
        kind: "tool_call".into(),
        data: json!({"kind": "tool_call", "id": "t1", "tool": "Read", "input": {"file_path": "a.rs"}}),
    }
}

fn status() -> Status {
    Status {
        port: 47321,
        server_error: None,
        claude: ClaudeStatus {
            program: Some("C:/Users/u/AppData/Roaming/npm/claude.exe".into()),
            version: Some("2.1.300".into()),
            tested_version: "2.1.295".into(),
            mismatch: true,
        },
        schedules_paused: false,
        restart_required: false,
        data_dir: "C:/Users/u/AppData/Local/dots".into(),
    }
}

/// The sample of `e`'s own variant. The match has no wildcard arm and the array's length is
/// part of its type, so a new `EngineEvent` variant does not compile until it has a name
/// here and a sample in `engine_events`.
fn engine_event_sample<'a>(samples: &'a [EngineEvent; 13], e: &EngineEvent) -> &'a EngineEvent {
    let [started, text, call, result, usage, limits, raw, message, finished, failed, notice, context, compacted] =
        samples;
    match e {
        EngineEvent::SessionStarted { .. } => started,
        EngineEvent::AssistantText { .. } => text,
        EngineEvent::ToolCall { .. } => call,
        EngineEvent::ToolResult { .. } => result,
        EngineEvent::Usage { .. } => usage,
        EngineEvent::Limits { .. } => limits,
        EngineEvent::Raw { .. } => raw,
        EngineEvent::Message { .. } => message,
        EngineEvent::Finished { .. } => finished,
        EngineEvent::Failed { .. } => failed,
        EngineEvent::Notice { .. } => notice,
        EngineEvent::Context { .. } => context,
        EngineEvent::Compacted { .. } => compacted,
    }
}

/// One sample of every engine event, as stored in a run event's `data`, in the order
/// `engine_event_sample` names them.
fn engine_events() -> Value {
    let samples = [
        EngineEvent::SessionStarted {
            session_id: "s-1".into(),
        },
        EngineEvent::AssistantText {
            text: "Running the tests.".into(),
        },
        EngineEvent::ToolCall {
            id: "t1".into(),
            tool: "Bash".into(),
            input: json!({"command": "cargo test"}),
            // A helper's call names the call that started it; the dot's own has no key.
            parent: Some("task-1".into()),
        },
        EngineEvent::ToolResult {
            id: "t1".into(),
            output: "test result: ok".into(),
            is_error: false,
        },
        EngineEvent::Usage {
            tokens_in: 1200,
            tokens_out: 340,
            cache_read: 900,
            cost_usd: Some(1.32),
        },
        EngineEvent::Limits {
            status: "allowed".into(),
            windows: vec![dots_core::store::LimitReading {
                window: "five_hour".into(),
                utilization: 0.42,
                resets_at: TS.into(),
                status: "allowed".into(),
                read_at: TS.into(),
            }],
            resets_at: Some(TS.into()),
        },
        EngineEvent::Raw {
            line: "{\"type\":\"future\"}".into(),
        },
        EngineEvent::Message {
            message: json!({"role": "user", "content": "Run the tests."}),
        },
        EngineEvent::Finished {
            summary: "All tests pass.".into(),
        },
        EngineEvent::Failed {
            error: "timeout".into(),
        },
        EngineEvent::Notice {
            text: "skill pdf: folder not found".into(),
        },
        EngineEvent::Context {
            fill: Some(92_000),
            window: None,
        },
        EngineEvent::Compacted {
            trigger: "auto".into(),
            before: 124_000,
            after: 36_000,
        },
    ];
    for sample in &samples {
        assert!(
            std::ptr::eq(engine_event_sample(&samples, sample), sample),
            "the `{}` sample is not at its variant's place in `engine_events`",
            sample.kind()
        );
    }
    let mut events = to(samples);
    // Not an engine's event: the result check's record, with what the checker used.
    let checked = CheckEvent {
        kind: dots_core::result_check::EVENT_KIND.into(),
        model: "haiku".into(),
        verdict: Some(Verdict::LooksGood),
        skipped: None,
        tokens_in: 900,
        tokens_out: 40,
        cache_read: 0,
        cost_usd: Some(0.002),
    };
    // Nor is this one: the capture step's record, with what its model used.
    let captured = dots_core::memory::capture::CaptureEvent {
        kind: dots_core::memory::capture::EVENT_KIND.into(),
        model: Some("haiku".into()),
        episodic: true,
        saved: 2,
        skipped: None,
        tokens_in: 1200,
        tokens_out: 90,
        cache_read: 0,
        cost_usd: Some(0.002),
    };
    let list = events.as_array_mut().expect("the samples are a list");
    list.push(to(checked));
    list.push(to(captured));
    events
}

/// One schedule of every rule kind, with every kind of bound. The `every` without an anchor is
/// what the UI sends; the core fills the anchor when the dot is saved. Read through the core's
/// type, so a sample in a form the core does not accept fails here.
fn schedules() -> Value {
    let samples = [
        json!({"rule": {"kind": "once", "at": "2026-10-20T09:00"}, "catch_up": true, "until": null}),
        json!({
            "rule": {"kind": "every", "minutes": 90, "anchor": "2026-10-09T12:00:00Z"},
            "catch_up": true,
            "until": {"count": 10}
        }),
        json!({"rule": {"kind": "every", "minutes": 30}, "catch_up": false, "until": null}),
        json!({
            "rule": {"kind": "daily", "time": "09:00"},
            "catch_up": true,
            "until": {"date": "2026-12-31T18:00"}
        }),
        json!({
            "rule": {"kind": "weekly", "days": ["mon", "fri"], "time": "07:30"},
            "catch_up": true,
            "until": null
        }),
        to(Schedule::cron("0 0 2 * * *")),
    ];
    let read: Vec<Schedule> = samples
        .into_iter()
        .map(|v| serde_json::from_value(v).expect("sample schedule"))
        .collect();
    to(read)
}

/// One note of each state (`UpdateNote`).
fn update_notes() -> Vec<UpdateNote> {
    vec![
        UpdateNote::None,
        UpdateNote::Ready {
            version: "0.2.0".into(),
            working: vec!["Daily digest".into()],
            error: Some("The backup failed: disk full".into()),
        },
        UpdateNote::Waiting {
            version: "0.2.0".into(),
            waiting_for: vec!["Daily digest".into()],
            purpose: crate::update::Purpose::Update,
        },
        UpdateNote::Installing {
            version: "0.2.0".into(),
            purpose: crate::update::Purpose::Update,
        },
        UpdateNote::Failed {
            error: "The backup failed: disk full".into(),
        },
        UpdateNote::Waiting {
            version: "0.2.0".into(),
            waiting_for: vec!["Daily digest".into()],
            purpose: crate::update::Purpose::Repair,
        },
        UpdateNote::Installing {
            version: "0.1.0".into(),
            purpose: crate::update::Purpose::GoBack,
        },
        UpdateNote::Unhealthy {
            version: "0.2.0".into(),
            back_to: Some("0.1.0".into()),
        },
        UpdateNote::Withdrawn {
            version: "0.2.0".into(),
            back_to: None,
        },
        UpdateNote::UpdatedItself {
            version: "0.2.0".into(),
            at: TS.into(),
        },
    ]
}

/// Settings › Updates: one status with every field, one of a copy without checks.
fn update_statuses() -> Vec<crate::update_service::UpdateStatus> {
    use crate::update_service::UpdateStatus;
    vec![
        UpdateStatus {
            version: "0.2.0".into(),
            checks_on: true,
            checked_at: Some(TS.into()),
            ready: Some("0.2.1".into()),
            last_error: Some("GitHub could not be reached".into()),
            go_back: Some("0.1.0".into()),
            auto_install: true,
            publisher: true,
            install_error: Some("The update could not start: access denied".into()),
        },
        UpdateStatus {
            version: "0.2.0".into(),
            checks_on: false,
            checked_at: None,
            ready: None,
            last_error: None,
            go_back: None,
            auto_install: false,
            publisher: false,
            install_error: None,
        },
    ]
}

/// The publisher's states.
fn publisher_statuses() -> Vec<crate::publishing::PublisherStatus> {
    use crate::publishing::{PublisherState, PublisherStatus};
    let token = Some("GITHUB_PUBLISH".to_string());
    vec![
        PublisherStatus {
            token: None,
            state: PublisherState::None,
        },
        PublisherStatus {
            token: token.clone(),
            state: PublisherState::Checking,
        },
        PublisherStatus {
            token: token.clone(),
            state: PublisherState::Publisher {
                login: "shraddesh".into(),
            },
        },
        PublisherStatus {
            token,
            state: PublisherState::Refused {
                reason: "This token needs the repo and workflow scopes.".into(),
            },
        },
    ]
}

/// The Releases page: not set up; half set up; a live release with a trial building and a
/// promotion that failed.
fn page_states() -> Vec<dots_core::publish::flow::PageState> {
    use dots_core::publish::flow::{PageState, Promotion, Setup, Stage, Trial};
    use dots_core::publish::github::{JobInfo, MergedPull, ReleaseInfo, RunInfo};
    let live = ReleaseInfo {
        id: 41,
        tag: "v0.2.0".into(),
        name: "Sage 0.2.0".into(),
        body: "- Watchers".into(),
        prerelease: false,
        draft: false,
        url: "https://github.com/Aakshar-D/dots/releases/tag/v0.2.0".into(),
        published_at: Some(TS.into()),
    };
    let run = RunInfo {
        id: 7,
        status: "in_progress".into(),
        conclusion: None,
        url: "https://github.com/Aakshar-D/dots/actions/runs/7".into(),
        jobs: vec![JobInfo {
            name: "test".into(),
            status: "in_progress".into(),
            conclusion: None,
            steps: vec![("Run the core tests".into(), "in_progress".into(), None)],
        }],
    };
    let changes = vec![MergedPull {
        number: 26,
        title: "Usage and limits".into(),
    }];
    vec![
        PageState {
            setup: Setup::Needed,
            live: None,
            trial: None,
            promotion: None,
            changes: changes.clone(),
            suggested: "0.2.0".into(),
            next_rcs: Default::default(),
        },
        PageState {
            setup: Setup::KeyPending,
            live: None,
            trial: None,
            promotion: None,
            changes: vec![],
            suggested: "0.2.0".into(),
            next_rcs: Default::default(),
        },
        PageState {
            setup: Setup::HalfDone {
                secrets: 2,
                pubkey: false,
            },
            live: None,
            trial: None,
            promotion: None,
            changes: vec![],
            suggested: "0.2.0".into(),
            next_rcs: Default::default(),
        },
        PageState {
            setup: Setup::Done,
            live: Some(live),
            trial: Some(Trial {
                version: "0.3.0".into(),
                rc: 1,
                tag: "v0.3.0-rc.1".into(),
                release: None,
                run: Some(run.clone()),
                stage: Stage::Testing,
                newer_on_master: 2,
                notes: "- Usage and limits (#26)".into(),
            }),
            promotion: Some(Promotion {
                version: "0.2.1".into(),
                tag: "v0.2.1".into(),
                run: Some(run),
                stage: Stage::Failed {
                    step: "Build the installer".into(),
                },
            }),
            changes,
            suggested: "0.3.0".into(),
            next_rcs: [("0.3.0".to_string(), 2)].into(),
        },
    ]
}

/// One outcome of each kind of "Check for updates".
fn check_outcomes() -> Vec<crate::update_service::CheckOutcome> {
    use crate::update_service::CheckOutcome;
    vec![
        CheckOutcome::Off,
        CheckOutcome::UpToDate,
        CheckOutcome::Ready {
            version: "0.2.1".into(),
        },
        CheckOutcome::Failed {
            error: "GitHub could not be reached".into(),
        },
    ]
}

/// The samples, keyed by the UI schema that parses them. `Enums` lists every variant of every
/// shared enum and `Limits` the validation limits the editor mirrors, with the attempts of a
/// scheduled occurrence that the Dots list and the run view name: the UI parses live data
/// with its schemas, so a variant or limit it does not know must fail a test, not a screen.
/// `NewDotSpec` is the answer of the `new_dot_spec` command, the blank dot of the UI's tests,
/// and `Commands` names every registered command.
pub fn samples() -> Value {
    let settings = Settings {
        local_endpoints: vec!["http://127.0.0.1:1234".into()],
        global_instructions: "Use British spelling.".into(),
        spend_daily_usd: Some(10.0),
        spend_monthly_usd: Some(200.0),
        ..Settings::default()
    };
    let mut samples = json!({
        "DotSpec": to(local_spec()),
        "Schedule": schedules(),
        "Dot": to(dot()),
        "Run": to(run()),
        "RunEventRecord": to(event()),
        "Approval": to(approval()),
        "RuntimeEvent": [
            // A retry, queued: it names the run it retries.
            to(RuntimeEvent::RunUpdated { run: Run {
                id: "01J0RUN2".into(),
                root_run_id: "01J0RUN2".into(),
                payload: Some(json!({"scheduled_for": "2026-10-09T02:00:00+01:00", "attempt": 2})),
                status: RunStatus::Queued,
                session_id: None,
                workspace_path: None,
                branch: None,
                base_commit: None,
                summary: None,
                tokens_in: 0,
                tokens_out: 0,
                started_at: None,
                ended_at: None,
                retry_of: Some("01J0RUN".into()),
                ..run()
            }}),
            to(RuntimeEvent::RunEvent { event: event() }),
            to(RuntimeEvent::ApprovalRequested { approval: approval() }),
            to(RuntimeEvent::ApprovalDecided { approval: Approval {
                status: ApprovalStatus::Denied,
                note: Some("not on main".into()),
                parked: true,
                decided_at: Some(TS.into()),
                ..approval()
            }}),
            to(RuntimeEvent::ApprovalUpdated { approval: Approval {
                status: ApprovalStatus::Approved,
                parked: true,
                resolved: true,
                decided_at: Some(TS.into()),
                self_apply: true,
                apply_state: Some(ApplyState::Applied),
                applied_at: Some(TS.into()),
                ..approval()
            }}),
            to(RuntimeEvent::ScheduleUpdated { dot_id: "01J0DOT".into() }),
            to(RuntimeEvent::LibraryUpdated { item_id: "01J0SRV".into() }),
            to(RuntimeEvent::ScheduleAttention {
                dot_id: "01J0DOT".into(),
                run_id: "01J0RUN".into(),
                error: Some("model server unreachable".into()),
            }),
        ],
        // What `approval_rule_candidates` answers for the `Approval` sample.
        "RuleCandidate": to(allow_candidates(
            &approval().tool,
            &approval().input,
            Some(std::path::Path::new("C:/Users/u/AppData/Local/dots/worktrees/01J0RUN")),
        )),
        "Status": to(status()),
        "Settings": to(&settings),
        "SettingsSaved": to(SettingsSaved { settings: settings.clone(), restart_required: true }),
        // Every field of the schedule's view is set, so the UI's schema checks each one.
        "DotOverview": to(DotOverview {
            dot: dot(),
            active_run: None,
            last_run: Some(run()),
            schedule_state: Some(ScheduleView {
                status: ScheduleStatus::Active,
                fired_count: 3,
                next_fire: Some("2026-10-10T02:00:00+01:00".into()),
                retry_at: Some("2026-10-09T13:02:00+01:00".into()),
                retry_attempt: Some(2),
                attention: Some(AttentionRun {
                    run_id: "01J0RUN0".into(),
                    error: Some("model server unreachable".into()),
                }),
                last_skipped_at: Some("2026-10-09T11:00:00Z".into()),
                skipped_since_run: 2,
            }),
            needs_you: 0,
            unread: 0,
            made_dots: 2,
        }),
        "Inbox": to(Inbox {
            approvals: vec![PendingApproval {
                approval: approval(),
                dot_id: "01J0DOT".into(),
                dot_name: "nightly-tests".into(),
            }],
            review_runs: vec![ReviewRun {
                run: run(),
                dot_name: "nightly-tests".into(),
                worktree_exists: true,
            }],
            attention: vec![NeedsAttention {
                dot_id: "01J0DOT".into(),
                dot_name: "nightly-tests".into(),
                run_id: "01J0RUN".into(),
                error: Some("model server unreachable".into()),
                failed_at: TS.into(),
            }],
            tools_changed: tools_changed()[..1].to_vec(),
            watchers: vec![PausedWatcher {
                watcher_id: "01J0WAT2".into(),
                dot_id: "01J0DOT".into(),
                dot_name: "nightly-tests".into(),
                kind: WatcherKind::Email,
                name: "Billing mail".into(),
                reason: PausedReason::Error,
                error: Some(
                    "Gmail refused the app password for me@gmail.com, or IMAP is off for it."
                        .into(),
                ),
                at: TS.into(),
            }],
            held: held_runs(),
            instructions: vec![dots_core::instructions::PendingInstructions {
                proposal: instruction_proposal(
                    "01J0INS",
                    dots_core::instructions::InstructionStatus::Pending,
                ),
                dot_name: "shopper".into(),
            }],
            // Filled in by `app_samples`, which has a proposal.
            app_reviews: vec![],
            team_scope: vec![TeamScopeIssue {
                team_id: "01J0TEAM".into(),
                team_name: "crew".into(),
                dot_id: "01J0DOT".into(),
                dot_name: "nightly-tests".into(),
                reason: "nightly-tests is in another workspace than the crew team.".into(),
            }],
            not_delivered: vec![],
            back: vec![],
            snoozed: vec![],
            done: vec![],
            hidden_messages: vec![],
            workflows: vec![WaitingWorkflowRun {
                id: "01J0WFR".into(),
                team_id: "01J0TEAM".into(),
                team_name: "crew".into(),
                workflow_id: Some("01J0WFL".into()),
                workflow_name: Some("Fix and ship".into()),
                task: "The tray icon is invisible on a light taskbar.".into(),
                waiting_on: WaitingOn::Check,
                step_name: Some("Review".into()),
                origin_dot_id: Some("01J0DOT".into()),
                test: false,
                started_at: TS.into(),
            }],
            // A request for a new dot, as the ask card titles and lines it.
            make_requests: vec![dots_core::making::requests::PendingMakeRequest {
                id: "01J0MRQ".into(),
                dot_id: "01J0DOT".into(),
                dot_name: "Researcher".into(),
                root_run_id: "01J0RUN".into(),
                kind: dots_core::making::requests::RequestKind::Make,
                name: "Blog Watcher".into(),
                purpose: "Reads the feeds".into(),
                title: "Researcher wants to make a sol with more than it has".into(),
                lines: vec![
                    "The browser".into(),
                    "4th sol in this run; the limit is 3".into(),
                ],
                shown: Some(dots_core::util::json_hash(&serde_json::json!(["The browser"]))),
                status: dots_core::making::requests::RequestStatus::Waiting,
                created_at: TS.into(),
            }],
        }),
        // What `library_add` takes and the Library commands answer: a config of every kind and
        // transport, and entries of every kind (a plugin's own server among them).
        "LibraryConfig": to(library_configs()),
        "McpServerConfig": to([stdio_server(), http_server()]),
        "LibraryItem": to([
            library_item("01J0SRV", "github", LibraryConfig::McpServer(stdio_server())),
            library_item("01J0SKL", "pdf", skill_config()),
        ]),
        "LibraryEntry": to(library_entries()),
        "McpCatalog": to(catalog(CatalogStatus::Changed)),
        "McpProbe": to(McpProbe { tools: vec![tool()], fingerprint: "fp-seen".into() }),
        "ScannedSkill": to([
            ScannedSkill {
                name: "pdf".into(),
                description: "Fill and read PDF forms.".into(),
                path: "C:/skills/pdf".into(),
                name_error: None,
            },
            ScannedSkill {
                name: "bad name".into(),
                description: String::new(),
                path: "C:/skills/bad".into(),
                name_error: Some("skill name \"bad name\": use A-Z, a-z, 0-9".into()),
            },
        ]),
        "InstalledPlugin": to([InstalledPlugin {
            id: "pdf-tools@market".into(),
            name: "pdf-tools".into(),
            marketplace: Some("market".into()),
            scope: Some("user".into()),
            install_path: "C:/Users/u/.claude/plugins/cache/market/pdf-tools/1.2.0".into(),
            version: Some("1.2.0".into()),
            exists: true,
        }]),
        "EnvVariable": to([
            EnvVariable { name: "GITHUB_TOKEN".into(), set: false },
            EnvVariable { name: "PATH".into(), set: true },
        ]),
        "WorktreeDiff": to(WorktreeDiff {
            files: vec![
                FileDiff {
                    path: "src/lib.rs".into(),
                    status: FileStatus::Modified,
                    patch: "diff --git a/src/lib.rs b/src/lib.rs\n@@ -1 +1 @@\n-a\n+b\n".into(),
                    binary: false,
                },
                FileDiff {
                    path: "logo.png".into(),
                    status: FileStatus::Added,
                    patch: String::new(),
                    binary: true,
                },
            ],
            truncated: false,
            exists: true,
        }),
        "CmdError": to(CmdError { kind: CmdErrorKind::Conflict, message: "run 01J0RUN is already succeeded".into() }),
        "RunEventData": engine_events(),
        "NewDotSpec": to(dots_core::models::new_dot_spec(&Settings::default(), "", "", "")),
        "Commands": crate::COMMANDS,
        "Enums": {
            "EngineKind": EngineKind::ALL,
            "WorkspaceMode": WorkspaceMode::ALL,
            "TriggerKind": TriggerKind::ALL,
            "RunStatus": RunStatus::ALL,
            "ApprovalStatus": ApprovalStatus::ALL,
            "ApplyState": ApplyState::ALL,
            "Action": Action::ALL,
            "Preset": Preset::ALL,
            "FileStatus": FileStatus::ALL,
            "ScheduleStatus": ScheduleStatus::ALL,
            "CmdErrorKind": CmdErrorKind::ALL,
            "LibraryKind": LibraryKind::ALL,
            "CatalogStatus": CatalogStatus::ALL,
        },
        "Limits": {
            "max_timeout_secs": MAX_TIMEOUT_SECS,
            "min_quiet_limit_secs": MIN_QUIET_LIMIT_SECS,
            "max_quiet_limit_secs": MAX_QUIET_LIMIT_SECS,
            "max_approval_wait_secs": MAX_APPROVAL_WAIT_SECS,
            "max_concurrent_runs": MAX_CONCURRENT_RUNS,
            "max_schedule_attempts": MAX_ATTEMPTS,
            "max_global_instructions": MAX_GLOBAL_INSTRUCTIONS,
            "max_memories": dots_core::memory::MAX_PER_DOT,
            "max_memory_text": dots_core::memory::MAX_TEXT,
            "max_core_memory_text": dots_core::memory::CORE_MAX_TEXT,
            "max_project_memories": dots_core::memory::MAX_PER_PROJECT,
            "max_watcher_name": dots_core::watchers::MAX_NAME_CHARS,
            "max_make_per_run": MAKE_PER_RUN_MAX,
            "max_make_total": MAKE_TOTAL_MAX,
        },
        "StartupError": to(StartupError {
            message: "Sage could not start: database disk image is malformed".into(),
            log_dir: "C:/Users/u/AppData/Local/dots/logs".into(),
            backup: "C:/Users/u/AppData/Local/dots/backups/dots-0.1.0-2026-10-20-091700.db".into(),
            go_back: Some("0.1.0".into()),
        }),
    });
    // Past the `json!` macro's recursion limit, so added here.
    samples["ScheduleSkip"] = to(schedule_skip());
    samples["CodeListing"] = to(CodeListing {
        entries: vec![
            CodeEntry {
                name: "src".into(),
                dir: true,
                size: 0,
            },
            CodeEntry {
                name: "README.md".into(),
                dir: false,
                size: 1204,
            },
        ],
        truncated: false,
    });
    samples["CodeFile"] = to(vec![
        CodeFile::Text {
            text: "# Notes\n".into(),
            stamp: "1760011200000000000-8".into(),
        },
        CodeFile::Binary { size: 20480 },
        CodeFile::TooLarge { size: 5_000_000 },
    ]);
    samples["CodeSaved"] = to(CodeSaved {
        stamp: "1760011260000000000-9".into(),
    });
    samples["FileSides"] = to(vec![
        FileSides {
            before: CodeSide::Text {
                text: "old\n".into(),
            },
            after: CodeSide::Text {
                text: "new\n".into(),
            },
        },
        FileSides {
            before: CodeSide::Absent,
            after: CodeSide::Binary,
        },
        FileSides {
            before: CodeSide::TooLarge,
            after: CodeSide::Absent,
        },
    ]);
    samples["TerminalEvent"] = to(vec![
        TerminalEvent::Output {
            id: "01J0TERM".into(),
            data: "PS C:/work/app> ".into(),
        },
        TerminalEvent::Exit {
            id: "01J0TERM".into(),
            code: Some(0),
        },
        TerminalEvent::Exit {
            id: "01J0TERM".into(),
            code: None,
        },
    ]);
    samples["SearchResults"] = to(SearchResults {
        matches: vec![SearchMatch {
            path: "src/main.rs".into(),
            line: 12,
            column: 9,
            text: "let count = 42;".into(),
        }],
        truncated: false,
    });
    samples["CodeStatus"] = to(vec![
        CodeStatus {
            git: true,
            files: [
                ("README.md", GitMark::Modified),
                ("src/new.rs", GitMark::Added),
                ("old.txt", GitMark::Deleted),
                ("notes.md", GitMark::Untracked),
                ("merge.rs", GitMark::Conflict),
            ]
            .into_iter()
            .map(|(path, mark)| MarkedFile {
                path: path.into(),
                mark,
            })
            .collect(),
            truncated: false,
        },
        CodeStatus {
            git: false,
            files: vec![],
            truncated: false,
        },
    ]);
    samples["ServerInfo"] = to(vec![
        ServerInfo {
            id: "rust".into(),
            name: "rust-analyzer".into(),
            languages: vec!["rust".into()],
            found: true,
        },
        ServerInfo {
            id: "typescript".into(),
            name: "TypeScript language server".into(),
            languages: vec!["javascript".into(), "typescript".into(), "tsx".into()],
            found: false,
        },
    ]);
    samples["LspEvent"] = to(vec![
        LspEvent::Message {
            id: "01J0LSP".into(),
            message: "{}".into(),
        },
        LspEvent::Exit {
            id: "01J0LSP".into(),
        },
    ]);
    samples["RunChanges"] = to(run_changes());
    samples["RunChangesNone"] = to(None::<RunChanges>);
    samples["RunChangesUnavailable"] = to(RunChanges {
            run_id: "01J0RUN".into(),
            state: ChangesState::Unavailable,
            git: false,
            files: vec![],
            note: Some("This folder has more than 20000 files to back up, so Sage did not back it up and this run can't be undone.".into()),
            undone_at: None,
        });
    samples["ChangesPreview"] = to(ChangesPreview {
        run_id: "01J0RUN".into(),
        redo: false,
        files: planned_files(),
        diff: WorktreeDiff {
            files: vec![FileDiff {
                path: "src/lib.rs".into(),
                status: FileStatus::Modified,
                patch: "diff --git a/src/lib.rs b/src/lib.rs
@@ -1 +1 @@
-a
+b
"
                .into(),
                binary: false,
            }],
            truncated: false,
            exists: true,
        },
        later_runs: vec!["01J0LATER".into()],
    });
    samples["UndoOutcome"] = to(UndoOutcome {
        redo: false,
        restored: vec!["src/lib.rs".into()],
        skipped: planned_files().into_iter().skip(1).collect(),
        changes: RunChanges {
            undone_at: Some(TS.into()),
            ..run_changes()
        },
    });
    samples["TopicInfo"] = to(TopicInfo {
        root_run_id: "01J0RUN".into(),
        dot_id: "01J0DOT".into(),
        title: Some("Trip plans".into()),
        archived_at: Some("2026-11-04T09:00:00.000Z".into()),
    });
    samples["ScannedAgent"] = to(scanned_agents());
    samples["AgentImport"] = to(AgentImport {
        created: vec![dot()],
        failed: vec![ImportFailure {
            path: "C:/Users/u/.claude/agents/empty.md".into(),
            reason: "it has no instructions".into(),
        }],
    });
    samples["KitDraft"] = to(KitDraft {
        kit: sample_kit(),
        bytes: 2048,
        leaks: vec![
            DraftLeak {
                place: "context house-rules".into(),
                kind: LeakKind::UserName,
                shown: "asha".into(),
                blocks: false,
                allowed: true,
            },
            DraftLeak {
                place: "skill release-notes, file SKILL.md".into(),
                kind: LeakKind::Secret,
                shown: "a GitHub token".into(),
                blocks: true,
                allowed: false,
            },
        ],
        notes: vec!["The file carries your Sage ID.".into()],
        problems: vec!["the Library has no skill named gone".into()],
    });
    samples["KitSaved"] = to(KitSaved {
        org_id: "acme-eng".into(),
        seq: 3,
        hash: "9f2c".repeat(16),
        signer: "A1B2 C3D4 E5F6 0718".into(),
    });
    samples["KitOffer"] = to(KitOffer {
        kit: sample_kit(),
        hash: "9f2c".repeat(16),
        signer_key: "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3".into(),
        signer_fingerprint: "A1B2 C3D4 E5F6 0718".into(),
        signer_name: "Asha Rao".into(),
        trusted: false,
        other_signers: vec![KnownSigner {
            fingerprint: "0F1E 2D3C 4B5A 6978".into(),
            name: "Ben".into(),
        }],
        last_seq: Some(2),
        state: OfferState::Newer,
        code: vec![CodeItem {
            key: "app:files".into(),
            kind: "app".into(),
            name: "files".into(),
            what: "starts the program: npx -y @acme/files-mcp".into(),
        }],
    });
    samples["KitOfferFirst"] = to(KitOffer {
        kit: Kit::new("acme-eng", "2026-12-02T09:00:00Z"),
        hash: "9f2c".repeat(16),
        signer_key: "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3".into(),
        signer_fingerprint: "A1B2 C3D4 E5F6 0718".into(),
        signer_name: String::new(),
        trusted: true,
        other_signers: vec![],
        last_seq: None,
        state: OfferState::New,
        code: vec![],
    });
    let item_note = |kind: &str, name: &str, why: &str| ItemNote {
        kind: kind.into(),
        name: name.into(),
        why: why.into(),
    };
    samples["KitInstalled"] = to(KitInstalled {
        org_id: "acme-eng".into(),
        seq: 3,
        installed: vec![item_note("skill", "release-notes", "")],
        waiting: vec![item_note(
            "app",
            "files",
            "it starts a program on this PC; allow it by name to install it",
        )],
        skipped: vec![item_note(
            "sol",
            "reviewer",
            "you already have one of that name; yours was left as it is",
        )],
        missing_variables: vec!["GITHUB_TOKEN".into()],
    });
    samples["RunNotDelivered"] = to(run_not_delivered());
    samples["RunWaiting"] = to(run_waiting());
    samples["RunCapped"] = to(run_capped());
    // The spending caps' limits (spend caps design), past the `json!` macro's recursion limit.
    samples["Limits"]["min_cap_usd"] = json!(dots_core::spend::MIN_CAP_USD);
    samples["Limits"]["max_cap_usd"] = json!(dots_core::spend::MAX_CAP_USD);
    samples["Limits"]["max_cap_tokens"] = json!(dots_core::spend::MAX_CAP_TOKENS);
    samples["Limits"]["spend_warn_at"] = json!(dots_core::spend::WARN_AT);
    samples["SpendToday"] = to(spend_today());
    samples["DeliveryCounts"] = to(DeliveryCounts {
        sent: 5,
        delivered: 4,
        not_delivered: 1,
    });
    samples["Enums"]["Delivery"] = to(Delivery::ALL);
    samples["Enums"]["WaitReason"] = to(WaitReason::ALL);
    samples["Enums"]["DoneNotices"] = to(dots_core::settings::DoneNotices::ALL);
    samples["ContextDocuments"] = to(context_documents());
    samples["Message"] = to(messages());
    samples["FollowUp"] = to(follow_ups());
    samples["Memory"] = to(memories());
    samples["ProjectMemories"] = to(project_memories());
    samples["Watcher"] = to(watchers());
    samples["WatchHours"] = to(watch_hours());
    // Usage and limits (spec sections 5 and 6).
    samples["LimitsState"] = to(limits_states());
    samples["UsageSummary"] = to(usage_summary());
    // All Claude use (usage tab spec section 7): a week, and a PC with no Claude Code folder.
    samples["ClaudeUsage"] = to(claude_usage());
    samples["ClaudeScan"] = to(ClaudeScan {
        scanned_at: Some(TS.into()),
        files: 12,
        bytes: 482_113,
        more: false,
    });
    // Hourly usage counts (usage counts spec): the state, on and never turned on, and a report.
    samples["UsageCountsState"] = to(vec![
        UsageCountsState {
            enabled: true,
            url: Some("https://counts.example.com/v1/hourly".into()),
            install_id: Some("3f2b8c1e-5d4a-4b6f-9e7d-0a1b2c3d4e5f".into()),
            first_hour: Some(ts("2026-10-09T11:00:00Z")),
            last_sent_hour: Some(ts("2026-10-09T11:00:00Z")),
            last_sent_at: Some(ts("2026-10-09T12:02:00Z")),
            last_error: Some("the server answered 503".into()),
        },
        UsageCountsState::default(),
    ]);
    samples["UsageCountsReport"] = to(vec![
        Report {
            schema: dots_core::usage_counts::SCHEMA,
            install_id: Some("3f2b8c1e-5d4a-4b6f-9e7d-0a1b2c3d4e5f".into()),
            app_version: "0.3.0".into(),
            hour_start: ts("2026-10-09T11:00:00Z"),
            runs_started: 4,
            runs_succeeded: 3,
            runs_failed: 1,
            messages_sent: 2,
            approvals_asked: 1,
            dots: 5,
        },
        Report {
            schema: dots_core::usage_counts::SCHEMA,
            install_id: None,
            app_version: "0.3.0".into(),
            hour_start: ts("2026-10-09T13:00:00Z"),
            runs_started: 0,
            runs_succeeded: 0,
            runs_failed: 0,
            messages_sent: 0,
            approvals_asked: 0,
            dots: 5,
        },
    ]);
    samples["Enums"]["MessageKind"] = to(MessageKind::ALL);
    samples["Enums"]["FollowUpStatus"] = to(FollowUpStatus::ALL);
    samples["Enums"]["MemorySource"] = to(MemorySource::ALL);
    samples["Enums"]["MemoryKind"] = to(MemoryKind::ALL);
    samples["Enums"]["MemoryScope"] = to(MemoryScope::ALL);
    samples["Enums"]["WatcherKind"] = to(WatcherKind::ALL);
    samples["Enums"]["PausedReason"] = to(PausedReason::ALL);
    samples["Enums"]["UsagePeriod"] = to(UsagePeriod::ALL);
    samples["Enums"]["FolderEvent"] = to(FolderEvent::ALL);
    samples["Enums"]["GithubEvent"] = to(GithubEvent::ALL);
    samples["Enums"]["WaitingOn"] = to(WaitingOn::ALL);
    samples["RuntimeEvent"]
        .as_array_mut()
        .expect("the RuntimeEvent samples")
        .extend([
            to(RuntimeEvent::MessagePosted {
                message: messages()[0].clone(),
            }),
            to(RuntimeEvent::MessageUpdated {
                message: messages()[1].clone(),
            }),
            to(RuntimeEvent::FollowUpsUpdated {
                dot_id: "01J0DOT".into(),
            }),
            to(RuntimeEvent::ScheduleSkipped {
                dot_id: "01J0DOT".into(),
                skip: schedule_skip(),
            }),
            to(RuntimeEvent::TopicsChanged {
                dot_id: "01J0DOT".into(),
            }),
            to(RuntimeEvent::DotSeen {
                dot_id: "01J0DOT".into(),
            }),
            to(RuntimeEvent::MemoriesUpdated {
                dot_id: "01J0DOT".into(),
            }),
            to(RuntimeEvent::ProjectMemoriesUpdated {
                root: "C:/Users/me/code/shop".into(),
            }),
            to(RuntimeEvent::AppDataChanged {
                app: "projects".into(),
            }),
            to(RuntimeEvent::AppProposalChanged {
                id: "01J0PROPOSAL".into(),
                dot_id: "01J0DOT".into(),
            }),
            to(RuntimeEvent::InstructionProposalChanged {
                id: "01J0INSTRUCTIONS".into(),
                dot_id: "01J0DOT".into(),
            }),
            to(RuntimeEvent::MakingUpdated {
                dot_id: "01J0DOT".into(),
                root_run_id: "01J0RUN".into(),
            }),
            to(RuntimeEvent::MakeRequested {
                request_id: "01J0MAKEREQ".into(),
                dot_id: "01J0DOT".into(),
                root_run_id: "01J0RUN".into(),
                title: "Researcher wants to make a sol with more than it has".into(),
                name: "Blog Watcher".into(),
                purpose: "Reads the feeds".into(),
            }),
            to(RuntimeEvent::DotMade {
                dot_id: "01J0DOT".into(),
                root_run_id: "01J0RUN".into(),
                maker_name: "Researcher".into(),
                made_dot_id: "01J0MADE".into(),
                name: "Blog Watcher".into(),
                purpose: "Reads the feeds".into(),
                typed: false,
            }),
            to(RuntimeEvent::WatcherUpdated {
                dot_id: "01J0DOT".into(),
                watcher_id: "01J0WAT1".into(),
            }),
            to(RuntimeEvent::LimitsUpdated {
                limits: limits_states()[0].clone(),
                change: Some(dots_core::limits::HoldChange::Started {
                    window: "five_hour".into(),
                    utilization: 0.64,
                }),
            }),
            to(RuntimeEvent::LimitsUpdated {
                limits: limits_states()[1].clone(),
                change: Some(dots_core::limits::HoldChange::Ended),
            }),
            to(RuntimeEvent::LimitsUpdated {
                limits: limits_states()[1].clone(),
                change: None,
            }),
            to(RuntimeEvent::WatcherPaused {
                dot_id: "01J0DOT".into(),
                watcher_id: "01J0WAT3".into(),
                name: "Repo events".into(),
                reason: PausedReason::Flood,
                error: None,
            }),
            to(RuntimeEvent::RunUpdated {
                run: Run {
                    id: "01J0RUN3".into(),
                    root_run_id: "01J0RUN3".into(),
                    trigger: TriggerKind::Watcher,
                    payload: Some(json!({
                        "source": "folder",
                        "event": "created",
                        "path": r"C:\Users\u\Downloads\Invoices\invoice-12.pdf",
                        "relative": "invoice-12.pdf",
                        "size": 1200,
                        "watcher_id": "01J0WAT1",
                        "watcher_name": "Invoices folder",
                    })),
                    ..run()
                },
            }),
            to(RuntimeEvent::RunQuiet {
                run_id: "01J0RUN3".into(),
                dot_id: "01J0DOT".into(),
                quiet_since: Some("2026-10-20T09:10:00Z".into()),
                quiet_limit_secs: Some(600),
            }),
            to(RuntimeEvent::RunQuiet {
                run_id: "01J0RUN3".into(),
                dot_id: "01J0DOT".into(),
                quiet_since: None,
                quiet_limit_secs: Some(600),
            }),
            to(RuntimeEvent::RunUpdated {
                run: Run {
                    id: "01J0RUN4".into(),
                    root_run_id: "01J0RUN4".into(),
                    status: RunStatus::Running,
                    quiet_since: Some("2026-10-20T09:10:00Z".into()),
                    quiet_limit_secs: Some(600),
                    ..run()
                },
            }),
            to(RuntimeEvent::OrgUpdated {
                org_id: "acme-eng".into(),
            }),
        ]);
    samples["ChatGptStatus"] = to([
        dots_core::chatgpt::ChatGptStatus {
            configured: false,
            signing_in: false,
            account: None,
            expires_at: None,
            setup_error: Some(
                "Sign in with ChatGPT is not available in this version of Sage yet.".into(),
            ),
        },
        dots_core::chatgpt::ChatGptStatus {
            configured: true,
            signing_in: true,
            account: None,
            expires_at: None,
            setup_error: None,
        },
        dots_core::chatgpt::ChatGptStatus {
            configured: true,
            signing_in: false,
            account: Some(dots_core::chatgpt::ChatGptAccount {
                name: Some("Alex".into()),
                email: Some("alex@example.com".into()),
            }),
            expires_at: Some("2026-10-23T00:00:00Z".into()),
            setup_error: None,
        },
    ]);
    samples["UpdateNote"] = to(update_notes());
    samples["UpdateStatus"] = to(update_statuses());
    samples["CheckOutcome"] = to(check_outcomes());
    samples["PublisherStatus"] = to(publisher_statuses());
    samples["PageState"] = to(page_states());
    samples["PullOpened"] = to(crate::publishing::PullOpened {
        number: 31,
        url: "https://github.com/Aakshar-D/dots/pull/31".into(),
    });
    samples["ReleaseNotes"] = to(vec![
        Some(crate::update_service::ReleaseNotes {
            version: "0.2.0".into(),
            body: "- Sage holds background runs when your Claude usage is high.".into(),
            url: "https://github.com/Aakshar-D/dots/releases/tag/v0.2.0".into(),
        }),
        None,
    ]);
    let managed = ManagedPolicy {
        path: Some("C:/Program Files/ClaudeCode/managed-settings.json".into()),
        blocks_skipping_asks: true,
        forced_ask: vec!["Bash(git push:*)".into()],
        forced_deny: vec!["WebFetch".into()],
        managed_rules_only: false,
        error: None,
    };
    samples["ManagedPolicy"] = to(&managed);
    samples["ManagedPolicyUnread"] = to(ManagedPolicy {
        path: Some("C:/Program Files/ClaudeCode/managed-settings.json".into()),
        error: Some(
            "Couldn't read your company's Claude Code policy at C:/Program Files/ClaudeCode/managed-settings.json: expected value at line 1 column 3".into(),
        ),
        ..Default::default()
    });
    samples["ManagedCheck"] = to(dots_core::managed_policy::ManagedCheck {
        conflicts: dots_core::managed_policy::conflicts(
            EngineKind::Claude,
            &Policy::preset(Preset::Trusted),
            &managed,
        ),
        managed,
    });
    samples["BrowserStatus"] = to(BrowserStatus {
        edge: Some("C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe".into()),
        npx: Some("C:/Program Files/nodejs/npx.cmd".into()),
    });
    // The Claude list (Auto first), then a model a local endpoint lists (no hint).
    samples["ModelOption"] = to({
        let mut models = vec![dots_core::models::auto_option()];
        models.extend(dots_core::models::claude_models());
        models.push(dots_core::models::ModelOption {
            id: "qwen2.5-coder-7b".into(),
            label: "qwen2.5-coder-7b".into(),
            hint: String::new(),
        });
        models
    });
    samples["DraftRequest"] = to([
        DraftRequest {
            idea: "Check a PR for missing tests".into(),
            model: "sonnet".into(),
            current: None,
            change: None,
        },
        DraftRequest {
            idea: "Check a PR for missing tests".into(),
            model: "sonnet".into(),
            current: Some("---\nname: pr-tests\n---\nList the changed functions.\n".into()),
            change: Some("Mention snapshot tests".into()),
        },
    ]);
    let proposal = SetupProposal {
        name: "Downloads digest".into(),
        instructions: "Read the Downloads folder and tell me what is new.".into(),
        folder: Some("C:/Users/me/Dots/downloads-digest".into()),
        schedule: Some(Schedule::cron("0 0 9 * * 1-5")),
        preset: Preset::ReadOnly,
        extras: vec!["web".into(), "mcp:github".into()],
        uses: Uses {
            mcp_servers: vec!["github".into()],
            ..Uses::default()
        },
        first_message: "Start with today's new files.".into(),
        notes: "Runs on weekdays at 9.".into(),
    };
    samples["SetupRequest"] = to([
        SetupRequest {
            description: "Every weekday at 9, read my Downloads folder".into(),
            rounds: vec![SetupRound {
                questions: vec!["Which folder?".into()],
                answers: vec!["Downloads".into()],
            }],
            current: None,
            change: None,
            skip: false,
        },
        SetupRequest {
            description: "Every weekday at 9, read my Downloads folder".into(),
            rounds: vec![],
            current: Some(proposal.clone()),
            change: Some("Run at 8 instead".into()),
            skip: true,
        },
    ]);
    let voice_proposal = proposal.clone();
    samples["SetupAnswer"] = to([
        SetupAnswer::Questions {
            questions: vec!["Which folder?".into(), "How often?".into()],
        },
        SetupAnswer::Proposal {
            proposal,
            new_dot_root: "C:/Users/me/Dots".into(),
        },
    ]);
    samples["SetupApplied"] = to([
        SetupApplied {
            dot: dot(),
            run_id: Some("01J0RUN".into()),
            run_error: None,
            notes: String::new(),
        },
        SetupApplied {
            dot: dot(),
            run_id: None,
            run_error: Some("The first run could not start.".into()),
            notes: "Left out the extra telepathy: Sage does not know it.".into(),
        },
    ]);
    samples["EnvEntry"] = to([
        EnvEntry {
            name: "GITHUB_TOKEN".into(),
            kind: EntryKind::Secret,
            value: None,
            created_at: TS.into(),
            updated_at: TS.into(),
            used_by: vec![DotRef {
                id: "01J0DOT".into(),
                name: "nightly-tests".into(),
            }],
            value_missing: false,
        },
        EnvEntry {
            name: "LOG_LEVEL".into(),
            kind: EntryKind::Plain,
            value: Some("debug".into()),
            created_at: TS.into(),
            updated_at: TS.into(),
            used_by: vec![],
            value_missing: false,
        },
        // A secret whose credential was deleted outside Dots.
        EnvEntry {
            name: "NPM_TOKEN".into(),
            kind: EntryKind::Secret,
            value: None,
            created_at: TS.into(),
            updated_at: TS.into(),
            used_by: vec![],
            value_missing: true,
        },
    ]);
    samples["Enums"]["EntryKind"] = to(EntryKind::ALL);
    connector_samples(&mut samples);
    apps_samples(&mut samples);
    making_samples(&mut samples);
    teams::teams_samples(&mut samples);
    // What `approval_guard` answers for the `Approval` sample (`git push origin main`).
    let guarded = classify(&approval().tool, &approval().input).expect("git push is guarded");
    samples["ApprovalGuard"] = to(ApprovalGuard {
        kind: guarded.kind,
        summary: guarded.summary,
        always_asks: true,
    });
    samples["InstructionProposal"] = to(dots_core::instructions::InstructionStatus::ALL
        .iter()
        .enumerate()
        .map(|(i, s)| instruction_proposal(&format!("01J0INS{i}"), *s))
        .collect::<Vec<_>>());
    samples["Enums"]["InstructionStatus"] = to(dots_core::instructions::InstructionStatus::ALL);
    samples["DraftSummary"] = to(DraftSummary {
        name: "pr-tests".into(),
        description: "Checks a PR for missing tests.".into(),
    });
    // The Inbox's sample keeps one, Personal's; these are one of each scope.
    samples["ToolsChanged"] = to(tools_changed());
    samples["OrgSummary"] = to(org_summaries());
    samples["Identity"] = to(Identity {
        public_key: "q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq8s=".into(),
        fingerprint: "AB12 CD34 EF56 7890".into(),
        name: "Asha Rao".into(),
        email: "asha@acme.com".into(),
    });
    samples["CurrentScope"] = to(CurrentScope {
        account: "personal".into(),
        workspace: "default".into(),
    });
    samples["JoinPreview"] = to(join_previews());
    samples["MembersView"] = to(members_view());
    samples["CreatedInvite"] = to(CreatedInvite {
        invite: invite_view(InviteState::Open),
        code: "dotsorg_c2FtcGxlLWludml0ZS1jb2Rl".into(),
    });
    samples["RequestPreview"] = to(request_previews());
    samples["EditOutcome"] = to(edit_outcomes());
    samples["OrgEntry"] = to([
        OrgEntry {
            name: "API_BASE_URL".into(),
            kind: EntryKind::Plain,
            value: Some("https://api.acme.example".into()),
            locked: true,
            used_by: vec![DotRef {
                id: "01J0DOTACME".into(),
                name: "acme-release".into(),
            }],
        },
        OrgEntry {
            name: "GITHUB_TOKEN".into(),
            kind: EntryKind::Secret,
            value: None,
            locked: false,
            used_by: vec![],
        },
    ]);
    // What `org_audit` answers: an account whose last send failed, with a row of each state, and
    // one that sends no records.
    samples["AuditView"] = to([
        AuditView {
            endpoint: Some("https://audit.acme.example/dots".into()),
            queued: 2,
            send: SendState {
                last_sent_at: Some("2026-10-22T09:00:00Z".into()),
                last_error: Some("the endpoint answered 503".into()),
                failed_at: Some("2026-10-22T09:05:00Z".into()),
                next_try_at: Some("2026-10-22T09:05:30Z".into()),
            },
            history: vec![
                HistoryRow {
                    id: "01J0AUDIT0003".into(),
                    at: "2026-10-22T09:05:00Z".into(),
                    event: AuditEvent::Denied,
                    name: Some("PROD_TOKEN".into()),
                    consumer: Some("mcp:github".into()),
                    dot_name: Some("acme-release".into()),
                    reason: Some("denied_by_policy".into()),
                    state: HistoryState::Queued,
                },
                HistoryRow {
                    id: "01J0AUDIT0002".into(),
                    at: "2026-10-22T09:00:00Z".into(),
                    event: AuditEvent::Resolved,
                    name: Some("GITHUB_TOKEN".into()),
                    consumer: Some("mcp:github".into()),
                    dot_name: Some("acme-release".into()),
                    reason: None,
                    state: HistoryState::Sent,
                },
                HistoryRow {
                    id: "01J0AUDIT0001".into(),
                    at: "2026-10-21T18:00:00Z".into(),
                    event: AuditEvent::Expired,
                    name: None,
                    consumer: None,
                    dot_name: None,
                    reason: Some("queue_full".into()),
                    state: HistoryState::Dropped,
                },
            ],
        },
        AuditView {
            endpoint: None,
            queued: 0,
            send: SendState::default(),
            history: vec![HistoryRow {
                id: "01J0AUDIT0004".into(),
                at: "2026-10-22T09:00:00Z".into(),
                event: AuditEvent::Offline,
                name: None,
                consumer: None,
                dot_name: None,
                reason: None,
                state: HistoryState::Local,
            }],
        },
    ]);
    samples["SourceCreds"] = source_creds();
    samples["GrantStatus"] = to(grant_statuses());
    samples["Enums"]["GrantState"] = to(GrantState::ALL);
    samples["Enums"]["AuditEvent"] = to(AuditEvent::ALL);
    samples["Enums"]["HistoryState"] = to(HistoryState::ALL);
    samples["Enums"]["ValueSource"] = to(ValueSource::ALL);
    samples["Enums"]["PersonalMode"] = to(PersonalMode::ALL);
    samples["Enums"]["InviteState"] = to(InviteState::ALL);
    samples["Enums"]["WorkspaceRole"] = to(WorkspaceRole::ALL);
    // What `workspace_list` and `personal_workspace_add` answer: a workspace with use rules of its
    // own and one without.
    samples["WorkspaceView"] = to([
        WorkspaceView {
            scope: "acme-eng".into(),
            id: "platform".into(),
            name: "Platform".into(),
            use_rules: Some(UseRules {
                allow: vec!["GITHUB_*".into()],
                deny: vec!["GITHUB_ADMIN".into()],
            }),
            my_role: Some(WorkspaceRole::Viewer),
            can_manage: false,
            refusals: Refusals {
                edit: Some(viewer_in_platform("create or change sols")),
                run: Some(viewer_in_platform("run sols")),
                answer: Some(viewer_in_platform("answer approvals")),
                create_api_keys: Some(viewer_in_platform("create API keys")),
            },
        },
        WorkspaceView {
            scope: "personal".into(),
            id: "default".into(),
            name: "Default".into(),
            use_rules: None,
            my_role: None,
            can_manage: true,
            refusals: Refusals::default(),
        },
    ]);
    // What the phone view's commands answer (phone view spec section 10): listening, and off
    // with a reason; a pairing; the paired phones; what they did.
    samples["ApprovalFromPhone"] = to(Approval {
        status: ApprovalStatus::Approved,
        decided_at: Some(TS.into()),
        decided_via: Some("phone: iPhone".into()),
        ..approval()
    });
    samples["PhoneStatus"] = to([
        PhoneStatus {
            running: true,
            port: 47323,
            addresses: vec!["https://192.168.1.20:47323".into()],
            fingerprint: Some("AB:CD:EF:01".into()),
            error: None,
            pairing: true,
        },
        PhoneStatus {
            running: false,
            port: 47323,
            addresses: Vec::new(),
            fingerprint: None,
            error: Some("This PC has no private network address.".into()),
            pairing: false,
        },
    ]);
    samples["PairingView"] = to(PairingView {
        url: "https://192.168.1.20:47323/#t=abc&fp=ABCDEF01".into(),
        code: "ABCD-EFGH".into(),
        address: "https://192.168.1.20:47323".into(),
        fingerprint: "AB:CD:EF:01".into(),
        expires_at: TS.into(),
        qr_size: 37,
        qr_path: "M4 4h1v1h-1z".into(),
    });
    samples["PhoneDevice"] = to([
        PhoneDevice {
            id: "01J0PHN".into(),
            name: "iPhone".into(),
            created_at: TS.into(),
            last_seen_at: Some(TS.into()),
            last_ip: Some("192.168.1.31".into()),
        },
        PhoneDevice {
            id: "01J0PHN2".into(),
            name: "Pixel".into(),
            created_at: TS.into(),
            last_seen_at: None,
            last_ip: None,
        },
    ]);
    samples["PhoneAction"] = to([PhoneAction {
        device_id: "01J0PHN".into(),
        device_name: "iPhone".into(),
        action: "approve".into(),
        target: "01J0APR".into(),
        summary: "Approved Bash".into(),
        at: TS.into(),
    }]);
    // What `api_key_list` answers: a live key, a revoked one, and one in an account's
    // workspace. None carries the key text.
    let live_key = ApiKeyView {
        id: "01J0KEY".into(),
        scope: "personal".into(),
        workspace_id: "default".into(),
        workspace_name: "Default".into(),
        name: "CI".into(),
        prefix: "dots_sk_a1b2".into(),
        created_at: TS.into(),
        last_used_at: Some(TS.into()),
        revoked_at: None,
    };
    samples["ApiKeyView"] = to([
        live_key.clone(),
        ApiKeyView {
            id: "01J0KEY2".into(),
            name: "Old script".into(),
            last_used_at: None,
            revoked_at: Some(TS.into()),
            ..live_key.clone()
        },
        ApiKeyView {
            id: "01J0KEY3".into(),
            scope: "acme-eng".into(),
            workspace_id: "platform".into(),
            workspace_name: "Platform".into(),
            name: "Deploy bot".into(),
            last_used_at: None,
            ..live_key.clone()
        },
    ]);
    // What `api_key_create` answers: the key and its text, which is shown once.
    samples["CreatedApiKey"] = to(CreatedApiKey {
        key: live_key,
        secret: "dots_sk_a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0".into(),
    });
    // What `dot_access` answers: a dot in a workspace this PC isn't in, and one it may do all
    // with.
    let outside =
        "Acme Engineering: you aren't in the Platform workspace. Ask an Admin or Owner to add you.";
    samples["DotAccess"] = to([
        DotAccess {
            edit: Some(outside.into()),
            run: Some(outside.into()),
            answer: Some(outside.into()),
            create_api_keys: Some(outside.into()),
        },
        DotAccess::default(),
    ]);
    // What `member_edit` takes: one of every kind.
    samples["RosterEdit"] = to([
        RosterEdit::Approve {
            request: "dotsreq_c2FtcGxl".into(),
            role: Some(Role::Member),
            confirm_no_invite: false,
        },
        RosterEdit::SetRole {
            member_id: "01J0MEM".into(),
            role: Role::Admin,
        },
        RosterEdit::Remove {
            member_id: "01J0MEM".into(),
        },
        RosterEdit::RemoveKey {
            member_id: "01J0MEM".into(),
            key: "q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq8s=".into(),
        },
        RosterEdit::AddWorkspace {
            name: "Platform".into(),
        },
        RosterEdit::RenameWorkspace {
            id: "platform".into(),
            name: "Platform team".into(),
        },
        RosterEdit::DeleteWorkspace {
            id: "platform".into(),
        },
        RosterEdit::SetWorkspaces {
            member_id: "01J0MEM".into(),
            workspaces: BTreeMap::from([("platform".to_string(), WorkspaceRole::Admin)]),
        },
        RosterEdit::SetGuardrails {
            workspace_id: "platform".into(),
            guardrails: Some(dots_core::accounts::Guardrails::defaults()),
        },
        RosterEdit::SetGuardrails {
            workspace_id: "platform".into(),
            guardrails: None,
        },
    ]);
    inbox_marks_samples(&mut samples);
    send_later_samples(&mut samples);
    attachments_samples(&mut samples);
    intents_samples(&mut samples);
    search_samples(&mut samples);
    context_rules_samples(&mut samples);
    samples["ResultCheck"] = result_checks();
    graph_samples(&mut samples);
    guardrails_samples(&mut samples);
    voice_samples(&mut samples, voice_proposal);
    samples
}

/// Open Dot's voice (Open Dot design spec, step 3): every `voice` event kind, each card and
/// deed and place to open, the status off and ready, the devices and the view.
fn voice_samples(samples: &mut Value, proposal: SetupProposal) {
    use crate::voice::events::{VoiceDevice, VoiceDevices, VoiceEvent, VoiceSetup, VoiceStatus};
    use dots_core::open_dot::act::{Deed, OpenTarget};
    use dots_core::open_dot::picture::View;
    use dots_core::open_dot::Card;
    use dots_voice::State;

    let off = VoiceStatus {
        enabled: false,
        installed: false,
        downloading: false,
        ready: false,
        state: State::Off,
        mic_open: false,
        download_bytes: dots_voice::Manifest::pinned().total_bytes(),
        hotkey_error: None,
        trouble: None,
    };
    let ready = VoiceStatus {
        enabled: true,
        installed: true,
        ready: true,
        state: State::Listening,
        mic_open: true,
        hotkey_error: Some("Another app uses Ctrl+Shift+Space.".into()),
        trouble: Some("The speaker could not be opened. Check your sound settings.".into()),
        ..off.clone()
    };
    let deeds = [
        Deed::Approve {
            approval_id: "ap_1".into(),
            dot_name: "Research".into(),
            tool: "Bash".into(),
            target: "ls -la".into(),
        },
        Deed::Deny {
            approval_id: "ap_1".into(),
            dot_name: "Research".into(),
            tool: "Bash".into(),
            target: "ls -la".into(),
        },
        Deed::Run {
            dot_id: "dot_1".into(),
            dot_name: "Deploy watcher".into(),
        },
        Deed::Answer {
            message_id: "msg_1".into(),
            dot_name: "Release helper".into(),
            text: "main".into(),
        },
        Deed::Send {
            dot_id: "dot_1".into(),
            dot_name: "Research".into(),
            text: "look at the build".into(),
            topic_root: Some("msg_2".into()),
        },
        Deed::Send {
            dot_id: "dot_1".into(),
            dot_name: "Research".into(),
            text: "and the tests".into(),
            topic_root: None,
        },
        Deed::Command {
            command: "Stop-Process -Name chrome".into(),
            why: "This closes every Chrome window.".into(),
        },
    ];
    let targets = [
        OpenTarget::Dot {
            dot_id: "dot_1".into(),
        },
        OpenTarget::Approval {
            approval_id: "ap_1".into(),
        },
        OpenTarget::Inbox,
        OpenTarget::Settings,
        OpenTarget::Usage,
        OpenTarget::Home,
        OpenTarget::Connectors,
        OpenTarget::Apps,
        OpenTarget::Library,
        OpenTarget::Teams,
        OpenTarget::Intents,
    ];
    let mut events = vec![
        VoiceEvent::State {
            state: State::Idle,
            mic_open: false,
        },
        VoiceEvent::Level {
            mic: 0.5,
            voice: 0.0,
        },
        VoiceEvent::Hearing {
            text: "what needs".into(),
        },
        VoiceEvent::Heard {
            text: "what needs me".into(),
        },
        VoiceEvent::Saying {
            text: "One question.".into(),
        },
        VoiceEvent::Step {
            text: "Looking at your workspace".into(),
        },
        VoiceEvent::Ask {
            question: "Approve it?".into(),
            options: vec!["Yes".into(), "No".into()],
            seq: 1,
        },
        VoiceEvent::Ask {
            question: "What should it be called?".into(),
            options: vec![],
            seq: 2,
        },
        VoiceEvent::Card {
            card: Card::Proposal { proposal },
        },
        VoiceEvent::Card {
            card: Card::List {
                title: "What needs you".into(),
                lines: vec!["Research asks: which branch?".into()],
            },
        },
        VoiceEvent::Cleared,
        VoiceEvent::Woke,
        VoiceEvent::SettingUp { take: 2, of: 5 },
        VoiceEvent::Trouble {
            message: "Open Sage is off. Turn it on in Settings, under Voice.".into(),
        },
        VoiceEvent::Download {
            done_bytes: 1_000_000,
            total_bytes: 258_311_120,
        },
        VoiceEvent::Status {
            status: off.clone(),
        },
    ];
    for state in [
        State::Off,
        State::Listening,
        State::Thinking,
        State::Speaking,
        State::Asking,
    ] {
        events.push(VoiceEvent::State {
            state,
            mic_open: true,
        });
    }
    events.extend(deeds.map(|deed| VoiceEvent::Card {
        card: Card::Confirm { deed },
    }));
    events.extend(targets.map(|target| VoiceEvent::Open { target }));
    samples["VoiceEvent"] = to(events);
    samples["VoiceStatus"] = to([off, ready]);
    samples["VoiceMemory"] = to([
        dots_core::open_dot::memory::Learned {
            learning: true,
            notes: vec![
                "Prefers answers in one sentence.".into(),
                "Calls the research sol Scout.".into(),
            ],
        },
        dots_core::open_dot::memory::Learned {
            learning: false,
            notes: Vec::new(),
        },
    ]);
    samples["VoiceSetup"] = to([
        VoiceSetup {
            takes: 5,
            heard: 5,
            faint: false,
            message: "Sage heard you 5 times out of 5 and is set up for your voice.".into(),
        },
        VoiceSetup {
            takes: 5,
            heard: 2,
            faint: true,
            message: "Sage heard you only 2 times out of 5.".into(),
        },
    ]);
    samples["VoiceDevices"] = to([
        VoiceDevices::default(),
        VoiceDevices {
            microphones: vec![VoiceDevice {
                id: "{0.0.1.00000000}.{mic}".into(),
                name: "Desk microphone".into(),
                default: true,
            }],
            speakers: vec![VoiceDevice {
                id: "{0.0.0.00000000}.{out}".into(),
                name: "Speakers".into(),
                default: false,
            }],
        },
    ]);
    samples["View"] = to([
        View::default(),
        View {
            account: "personal".into(),
            workspace: "default".into(),
            screen: "dot".into(),
            dot_id: Some("dot_1".into()),
            topic_root: Some("msg_2".into()),
        },
    ]);
}

/// Workspace guardrails (guardrails spec §7): the Guardrails tab of an Admin who may sign and of
/// a Member, what each role can do, the ceiling of a Member's Trusted dot and of a workspace
/// with none, and the approval cards of a protected call.
fn guardrails_samples(samples: &mut Value) {
    use dots_core::accounts::guardrails::{preset_label, COMPAT_NOTE};
    use dots_core::accounts::{
        role_matrix, ApprovalGuardrail, GitAction, GuardRole, Guardrails, Permission,
        PolicyCeiling, PresetCeiling,
    };
    use dots_core::vault::org::{GitActionView, GuardrailsView};
    let git_actions: Vec<GitActionView> = GitAction::ALL
        .iter()
        .map(|a| GitActionView {
            action: *a,
            label: a.label().to_string(),
        })
        .collect();
    let member_refusal =
        "Acme Engineering: a Member can't change guardrails. Ask an Admin or Owner.";
    samples["GuardrailsView"] = to([
        GuardrailsView {
            org_id: "acme-eng".into(),
            workspace_id: "platform".into(),
            workspace_name: "Platform".into(),
            seq: 7,
            guardrails: Some(Guardrails::defaults()),
            defaults: Guardrails::defaults(),
            git_actions: git_actions.clone(),
            edit_refusal: None,
            sign_blocker: None,
            applies_as: Some(GuardRole::Admin),
            compat_note: COMPAT_NOTE.into(),
        },
        GuardrailsView {
            org_id: "acme-eng".into(),
            workspace_id: "default".into(),
            workspace_name: "Default".into(),
            seq: 7,
            guardrails: None,
            defaults: Guardrails::defaults(),
            git_actions,
            edit_refusal: Some(member_refusal.into()),
            sign_blocker: Some(member_refusal.into()),
            applies_as: None,
            compat_note: COMPAT_NOTE.into(),
        },
    ]);
    samples["Guardrails"] = to(Guardrails {
        protected_paths: vec!["db/**".into()],
        protected_git: vec![GitAction::ForcePush],
        protected_commands: vec!["make deploy".into()],
        member_max_preset: Preset::ReadOnly,
    });
    samples["RoleRow"] = to(role_matrix());
    let too_high = format!(
        "Acme Engineering: a Member's sol in the Platform workspace may use up to {}, and this policy is Trusted. Ask an Admin or Owner.",
        preset_label(Preset::Sandboxed)
    );
    let preset = |p: Preset, refusal: Option<&str>| PresetCeiling {
        preset: p,
        refusal: refusal.map(str::to_string),
    };
    samples["PolicyCeiling"] = to([
        PolicyCeiling {
            applies_as: Some(GuardRole::Member),
            workspace_name: Some("Platform".into()),
            max_preset: Some(Preset::Sandboxed),
            presets: vec![
                preset(Preset::ReadOnly, None),
                preset(Preset::Sandboxed, None),
                preset(Preset::Trusted, Some(&too_high)),
                preset(Preset::Custom, None),
            ],
            policy_refusal: Some(too_high.clone()),
            held: Some(
                "Acme Engineering: this sol's tool policy is past what a Member may use in the Platform workspace (this policy is Trusted). Change the policy, or ask an Admin."
                    .into(),
            ),
            protected: Some(Guardrails::defaults()),
        },
        PolicyCeiling {
            applies_as: None,
            workspace_name: None,
            max_preset: None,
            presets: [Preset::ReadOnly, Preset::Sandboxed, Preset::Trusted, Preset::Custom]
                .into_iter()
                .map(|p| preset(p, None))
                .collect(),
            policy_refusal: None,
            held: None,
            protected: None,
        },
    ]);
    samples["ApprovalGuardrail"] = to([
        ApprovalGuardrail {
            what: "pushing to main or master".into(),
            workspace_name: "Platform".into(),
            needs_admin: true,
            text: "This needs an Admin: pushing to main or master is protected in the Platform workspace."
                .into(),
        },
        ApprovalGuardrail {
            what: "the file migrations/0001.sql".into(),
            workspace_name: "Platform".into(),
            needs_admin: false,
            text: "The file migrations/0001.sql is protected in the Platform workspace, so it always asks."
                .into(),
        },
    ]);
    samples["Enums"]["GitAction"] = to(GitAction::ALL);
    samples["Enums"]["GuardRole"] = to([GuardRole::Member, GuardRole::Admin]);
    samples["Enums"]["RolePermission"] = to(Permission::ALL);
}

/// Attachments in chat (attachments spec section 5): a staged file, a chat run with a file,
/// two rows of the Files panel (one gone) and their source.
fn attachments_samples(samples: &mut Value) {
    samples["StagedAttachment"] = to(StagedAttachment {
        id: "01J0ATT".into(),
        name: "report.pdf".into(),
        size: 2458,
    });
    samples["RunWithAttachments"] = to(Run {
        id: "01J0RUN6".into(),
        trigger: TriggerKind::Chat,
        payload: Some(json!({
            "message": "Shorten the report.",
            "typed": true,
            "attachments": [{ "id": "01J0ATT", "name": "report.pdf", "size": 2458 }],
        })),
        ..run()
    });
    samples["ConversationFile"] = to(ConversationFile {
        path: "C:\\work\\attachments\\01J0RUN6\\report.pdf".into(),
        name: "report.pdf".into(),
        source: FileSource::Attached,
        run_id: "01J0RUN6".into(),
        at: TS.into(),
        exists: true,
        can_open: true,
    });
    samples["ConversationFileGone"] = to(ConversationFile {
        path: "C:\\work\\out\\summary.md".into(),
        name: "summary.md".into(),
        source: FileSource::Written,
        run_id: "01J0RUN6".into(),
        at: TS.into(),
        exists: false,
        can_open: true,
    });
    samples["Enums"]["FileSource"] = to(FileSource::ALL);
}

/// Send later (send later spec section 5): a scheduled message waiting for its topic, one that
/// failed, their enums and event, and a chat run a scheduled message became, sent late.
fn send_later_samples(samples: &mut Value) {
    let waiting = ScheduledMessage {
        id: "01J0SCHED".into(),
        dot_id: "01J0DOT".into(),
        root_run_id: Some("01J0RUN".into()),
        text: "Ship the release notes.".into(),
        due_at: "2026-11-05T09:00:00.000Z".into(),
        status: ScheduledStatus::Scheduled,
        waiting: Some(ScheduledWait::Busy),
        error: None,
        run_id: None,
        sent_at: None,
        created_at: TS.into(),
        updated_at: TS.into(),
        attachments: vec![StagedAttachment {
            id: "01J0ATT2".into(),
            name: "notes.pdf".into(),
            size: 31_457,
        }],
    };
    let failed = ScheduledMessage {
        id: "01J0SCHED2".into(),
        root_run_id: None,
        status: ScheduledStatus::Failed,
        waiting: None,
        error: Some("sol 'builder': its org 'acme' was removed".into()),
        ..waiting.clone()
    };
    let sent_late = Run {
        id: "01J0RUN5".into(),
        trigger: TriggerKind::Chat,
        payload: Some(json!({
            "message": "Ship the release notes.",
            "typed": true,
            "send_later": to(SentLater {
                id: "01J0SCHED".into(),
                due_at: "2026-11-05T09:00:00.000Z".into(),
                late: true,
                new_topic: false,
            }),
        })),
        ..run()
    };
    samples["ScheduledMessage"] = to(&waiting);
    samples["ScheduledMessageFailed"] = to(&failed);
    samples["RunSentLate"] = to(sent_late);
    samples["Enums"]["ScheduledStatus"] = to(ScheduledStatus::ALL);
    samples["Enums"]["ScheduledWait"] = to(ScheduledWait::ALL);
    samples["RuntimeEvent"]
        .as_array_mut()
        .expect("the RuntimeEvent samples")
        .extend([
            to(RuntimeEvent::ScheduledMessageUpdated { message: waiting }),
            to(RuntimeEvent::ScheduledMessageUpdated { message: failed }),
        ]);
}

/// Snooze and Done (snooze and done spec section 5): the Inbox's new sections, its marks and
/// keys, the two events, and `InboxKeys`, the keys the core gives the Inbox and messages of
/// these samples, so the UI's own key rules are checked against the core's. Last, because
/// the Inbox sample is complete only once `apps_samples` added its app review.
fn inbox_marks_samples(samples: &mut Value) {
    use dots_core::inbox::{entries, InboxKind, InboxMark};

    let mut inbox: Inbox =
        serde_json::from_value(samples["Inbox"].clone()).expect("the Inbox sample");
    inbox.not_delivered = vec![UndeliveredMessage {
        run: run_not_delivered(),
        dot_name: "nightly-tests".into(),
    }];
    let messages = messages();
    let all = entries(&inbox, &messages);
    let mark = |kind: InboxKind| {
        let e = all
            .iter()
            .find(|e| e.key.kind == kind)
            .expect("an item of the kind");
        InboxMark {
            kind,
            id: e.key.id.clone(),
            title: e.title.clone(),
            dot_id: e.dot_id.clone(),
            snoozed_until: None,
            done_at: None,
            back_at: None,
        }
    };
    let back = InboxMark {
        back_at: Some(TS.into()),
        ..mark(InboxKind::Review)
    };
    let snoozed = InboxMark {
        snoozed_until: Some("2026-10-21T09:00:00Z".into()),
        ..mark(InboxKind::Message)
    };
    // A mark of an item that has no dot.
    let done = InboxMark {
        done_at: Some(TS.into()),
        ..mark(InboxKind::Tools)
    };
    inbox.hidden_messages = vec![snoozed.id.clone()];
    inbox.back = vec![back.clone()];
    inbox.snoozed = vec![snoozed.clone()];
    inbox.done = vec![done.clone()];
    samples["InboxKeys"] = to(all.iter().map(|e| &e.key).collect::<Vec<_>>());
    samples["InboxKey"] = to([back.key(), snoozed.key(), done.key()]);
    samples["InboxMark"] = to([back.clone(), snoozed, done]);
    samples["Inbox"] = to(&inbox);
    samples["Enums"]["InboxKind"] = to(InboxKind::ALL);
    samples["RuntimeEvent"]
        .as_array_mut()
        .expect("the RuntimeEvent samples")
        .extend([
            to(RuntimeEvent::InboxUpdated),
            to(RuntimeEvent::SnoozeEnded { items: vec![back] }),
        ]);
}

/// Sols that make sols (dots-make-dots design section 11): a made sol, a request of each kind
/// as stored, its ask card with the buttons on, off and gone, and a card of every kind of a
/// maker's chat topic.
fn making_samples(samples: &mut Value) {
    use dots_core::making::cards::{CardWhat, JobCard, MakingCard};
    use dots_core::making::jobs::{JobEnd, JobStatus};
    use dots_core::making::manage::ChangeDot;
    use dots_core::making::reach::{Extra, Wanted};
    use dots_core::making::requests::{
        job_result_line, MakeDecision, MakeRequest, MakeRequestCard, RequestKind, RequestStatus,
    };
    use dots_core::making::service::OverLimit;

    samples["DotMade"] = to(Dot {
        id: "01J0MADE".into(),
        made: Some(Made {
            by_dot_id: Some("01J0DOT".into()),
            by_name: "Researcher".into(),
            run_id: "01J0RUN".into(),
            purpose: "Reads the feeds".into(),
            spend_parent_dot_id: None,
        }),
        ..dot()
    });
    let mut asked = spec();
    asked.name = "Blog Watcher".into();
    asked.instructions = "Read the feeds each morning.\nReport what is new.".into();
    asked.browser = true;
    let mut without = asked.clone();
    without.browser = false;
    let request = |id: &str, kind: RequestKind, status: RequestStatus| MakeRequest {
        id: id.into(),
        maker_dot_id: "01J0DOT".into(),
        run_id: "01J0RUN".into(),
        root_run_id: "01J0RUN".into(),
        kind,
        dot_id: (kind != RequestKind::Make).then(|| "01J0MADE".into()),
        name: "Blog Watcher".into(),
        purpose: "Reads the feeds".into(),
        spec: asked.clone(),
        without: without.clone(),
        extras: vec![Extra::Browser],
        over: (kind == RequestKind::Make).then_some(OverLimit::PerRun { nth: 4, limit: 3 }),
        create_folder: None,
        first_job: (kind != RequestKind::Change).then(|| "Read today's feeds.".into()),
        status,
        gone_reason: (status == RequestStatus::Gone)
            .then(|| "The folder C:\\feeds no longer exists.".into()),
        created_at: TS.into(),
        decided_at: matches!(status, RequestStatus::Allowed | RequestStatus::Refused)
            .then(|| TS.into()),
        made_dot_id: (status == RequestStatus::Allowed).then(|| "01J0MADE".into()),
        ask: (kind == RequestKind::Change).then(|| ChangeDot {
            dot: "Blog Watcher".into(),
            purpose: None,
            wanted: Wanted {
                browser: Some(true),
                instructions: Some(asked.instructions.clone()),
                ..Wanted::default()
            },
        }),
        make_ask: None,
    };
    let browser = dots_core::util::json_hash(&json!(["The browser"]));
    let limit = "4th sol in this run; the limit is 3".to_string();
    let card = |request: MakeRequest| MakeRequestCard {
        maker_name: "Researcher".into(),
        name: "Blog Watcher".into(),
        title: request.title("Researcher"),
        lines: request.lines("Researcher"),
        asked: Vec::new(),
        instructions: Some(asked.instructions.clone()),
        schedule: None,
        limit: (request.kind == RequestKind::Make).then(|| limit.clone()),
        shown: Some(browser.clone()),
        can_allow: request.status == RequestStatus::Waiting,
        can_without: request.status == RequestStatus::Waiting && request.kind != RequestKind::Job,
        blocked: request.gone_reason.clone(),
        request,
    };
    let mut change = card(request(
        "01J0MRQ2",
        RequestKind::Change,
        RequestStatus::Waiting,
    ));
    change.asked = vec!["New instructions".into(), "The browser".into()];
    change.schedule = Some("daily at 09:00".into());
    let mut job = card(request(
        "01J0MRQ3",
        RequestKind::Job,
        RequestStatus::Waiting,
    ));
    job.instructions = None;
    assert_eq!(job.lines.last(), Some(&job_result_line("Researcher")));
    // Allow is off for this PC's role; making it without the extras is off with it.
    let mut blocked = card(request(
        "01J0MRQ4",
        RequestKind::Make,
        RequestStatus::Waiting,
    ));
    blocked.can_allow = false;
    blocked.can_without = false;
    blocked.blocked = Some("Acme: a Viewer can't change sols. Ask an Admin or Owner.".into());
    let cards = [
        card(request(
            "01J0MRQ",
            RequestKind::Make,
            RequestStatus::Waiting,
        )),
        change,
        job,
        blocked,
        card(request("01J0MRQ5", RequestKind::Make, RequestStatus::Gone)),
        card(request(
            "01J0MRQ6",
            RequestKind::Make,
            RequestStatus::Allowed,
        )),
        card(request(
            "01J0MRQ7",
            RequestKind::Make,
            RequestStatus::Refused,
        )),
    ];
    samples["MakeRequest"] = to(cards.iter().map(|c| &c.request).collect::<Vec<_>>());
    samples["MakeRequestCard"] = to(&cards);

    let making = |id: &str, dot_id: Option<&str>, what: CardWhat| MakingCard {
        id: id.into(),
        maker_dot_id: "01J0DOT".into(),
        maker_name: "Researcher".into(),
        run_id: "01J0RUN".into(),
        root_run_id: "01J0RUN".into(),
        dot_id: dot_id.map(Into::into),
        dot_name: "Blog Watcher".into(),
        created_at: TS.into(),
        what,
    };
    let job_card = |status: Option<JobStatus>, how: Option<JobEnd>| JobCard {
        job_id: "01J0JOB".into(),
        message: "Read today's feeds.".into(),
        job_run_id: Some("01J0RUN2".into()),
        run_exists: status.is_some(),
        status,
        how,
    };
    let made = Some("01J0MADE");
    samples["MakingCard"] = to([
        making(
            "01J0MEV1",
            made,
            CardWhat::Made {
                purpose: "Reads the feeds".into(),
                schedule: Some("daily at 09:00".into()),
                uses: Some("Uses: the browser, folder research/blogs. No secrets.".into()),
            },
        ),
        // The made sol is gone: the purpose it was made with, and nothing of what it used.
        making(
            "01J0MEV2",
            None,
            CardWhat::Made {
                purpose: "Reads the feeds".into(),
                schedule: None,
                uses: None,
            },
        ),
        making(
            "01J0MEV3",
            None,
            CardWhat::Asked {
                request_id: "01J0MRQ".into(),
                card: Some(cards[0].clone()),
            },
        ),
        // The request went with the made sol a change was asked for.
        making(
            "01J0MEV4",
            None,
            CardWhat::Asked {
                request_id: "01J0MRQ8".into(),
                card: None,
            },
        ),
        making(
            "01J0MEV5",
            made,
            CardWhat::Changed {
                what: vec!["New instructions".into(), "Schedule: daily at 09:00".into()],
            },
        ),
        making("01J0MEV6", None, CardWhat::Deleted),
        making(
            "01J0MEV7",
            made,
            CardWhat::JobStarted(job_card(Some(JobStatus::Working), None)),
        ),
        making(
            "01J0MEV8",
            made,
            CardWhat::JobWaiting(job_card(Some(JobStatus::WaitingAnswer), None)),
        ),
        making(
            "01J0MEV9",
            made,
            CardWhat::JobEnded(job_card(Some(JobStatus::Ended), Some(JobEnd::Succeeded))),
        ),
        // The job went with its made sol: only the entry of its end says how it ended.
        making(
            "01J0MEV10",
            None,
            CardWhat::JobEnded(job_card(None, Some(JobEnd::Deleted))),
        ),
    ]);
    samples["Enums"]["MakeDecision"] = to(MakeDecision::ALL);
    samples["Enums"]["RequestStatus"] = to(RequestStatus::ALL);
    samples["Enums"]["RequestKind"] = to(RequestKind::ALL);
    samples["Enums"]["JobStatus"] = to(JobStatus::ALL);
    samples["Enums"]["JobEnd"] = to(JobEnd::ALL);
}

/// The person's goals: an urgent one handed to a dot, one with a due date, and a done one;
/// the list a Viewer gets, read-only; and what the person writes for a goal.
fn intents_samples(samples: &mut Value) {
    use dots_core::intents::{IntentFields, IntentsView};

    let urgent = Intent {
        id: "01J0GOAL1".into(),
        org_id: Some("acme-eng".into()),
        workspace_id: "platform".into(),
        text: "Ship the spring report".into(),
        due_date: None,
        urgent: true,
        dot_id: Some("01J0DOT".into()),
        created_at: TS.into(),
        done_at: None,
    };
    let dated = Intent {
        id: "01J0GOAL2".into(),
        text: "Book the venue".into(),
        due_date: Some("2026-10-14".into()),
        urgent: false,
        dot_id: None,
        ..urgent.clone()
    };
    let done = Intent {
        id: "01J0GOAL3".into(),
        text: "Renew the passport".into(),
        done_at: Some(TS.into()),
        ..dated.clone()
    };
    samples["Intent"] = to([urgent.clone(), dated, done]);
    samples["IntentsView"] = to(IntentsView {
        intents: vec![urgent],
        refusal: Some(viewer_in_platform("change goals")),
    });
    samples["IntentFields"] = to(IntentFields {
        text: "Book the venue".into(),
        due_date: Some("2026-10-14".into()),
        urgent: false,
        dot_id: Some("01J0DOT".into()),
    });
    samples["RuntimeEvent"]
        .as_array_mut()
        .expect("the RuntimeEvent samples")
        .push(to(RuntimeEvent::IntentsUpdated {
            org_id: None,
            workspace_id: "default".into(),
        }));
}

/// The context meter and rules (context rules spec): a topic that asks "start fresh?", one
/// with a request, and a run's records.
fn context_rules_samples(samples: &mut Value) {
    use dots_core::context_rules::{
        Choice, ContextRules, EventKind, Request, RunContextReport, ThreadContext, MAX_PCT, MIN_PCT,
    };
    samples["ThreadContext"] = to([
        ThreadContext {
            root_run_id: "01J0RUN".into(),
            fill: Some(164_000),
            window: 200_000,
            rules: ContextRules::default(),
            keep_going: false,
            request: None,
            asks_fresh: true,
        },
        ThreadContext {
            root_run_id: "01J0RUN".into(),
            fill: None,
            window: 1_000_000,
            rules: ContextRules::default(),
            keep_going: true,
            request: Some(Request::Fresh),
            asks_fresh: false,
        },
    ]);
    samples["RunContextReport"] = to(RunContextReport {
        events: vec![
            dots_core::store::ContextEvent {
                id: "01J0CTX1".into(),
                run_id: "01J0RUN".into(),
                dot_id: "01J0DOT".into(),
                root_run_id: "01J0RUN".into(),
                kind: EventKind::Compact,
                trigger: "auto".into(),
                fill_before: 124_000,
                fill_after: Some(36_000),
                from_session: Some("sess-1".into()),
                tokens: Some(3_200),
                ok: true,
                at: TS.into(),
            },
            dots_core::store::ContextEvent {
                id: "01J0CTX2".into(),
                run_id: "01J0RUN".into(),
                dot_id: "01J0DOT".into(),
                root_run_id: "01J0RUN".into(),
                kind: EventKind::Clear,
                trigger: "manual".into(),
                fill_before: 168_000,
                fill_after: None,
                from_session: Some("sess-1".into()),
                tokens: None,
                ok: true,
                at: TS.into(),
            },
        ],
        dot_compactions: 4,
        dot_clears: 1,
        rules: ContextRules::default(),
    });
    samples["Enums"]["ContextChoice"] = to(Choice::ALL);
    samples["Limits"]["context_min_pct"] = json!(MIN_PCT);
    samples["Limits"]["context_max_pct"] = json!(MAX_PCT);
}

/// Search (search spec section 3): what the search box asks, and a hit of each place one
/// opens, the matched words between the snippet's marks.
fn search_samples(samples: &mut Value) {
    use dots_core::search::{SearchHit, SearchKind, SearchQuery, SearchTarget};

    samples["SearchQuery"] = to(SearchQuery {
        text: "lisbon ho".into(),
        kinds: vec![SearchKind::Chat, SearchKind::Reply],
        dot_id: Some("01J0DOT".into()),
        limit: Some(30),
    });
    let mark = |w: &str| format!("\u{E000}{w}\u{E001}");
    let hit = |kind, target, snippet: String| SearchHit {
        kind,
        dot_id: Some("01J0DOT".into()),
        dot_name: Some("planner".into()),
        target,
        at: TS.into(),
        snippet,
    };
    samples["SearchHit"] = to([
        hit(
            SearchKind::Chat,
            SearchTarget::Topic {
                dot_id: "01J0DOT".into(),
                root_run_id: "01J0ROOT".into(),
                run_id: Some("01J0RUN".into()),
            },
            format!("Plan the {} trip", mark("Lisbon")),
        ),
        hit(
            SearchKind::Reply,
            SearchTarget::Run {
                run_id: "01J0RUN2".into(),
            },
            format!("…booked a {} hotel by the river", mark("Lisbon")),
        ),
        hit(
            SearchKind::Note,
            SearchTarget::Dot {
                dot_id: "01J0DOT".into(),
            },
            format!("{} restarted", mark("Lisbon")),
        ),
        hit(
            SearchKind::Memory,
            SearchTarget::Memory {
                dot_id: "01J0DOT".into(),
                memory_id: "01J0MEM".into(),
            },
            format!("Likes {} in spring", mark("Lisbon")),
        ),
        SearchHit {
            dot_id: None,
            dot_name: None,
            ..hit(
                SearchKind::Intent,
                SearchTarget::Intent {
                    intent_id: "01J0GOAL1".into(),
                },
                format!("Book the {} venue", mark("Lisbon")),
            )
        },
    ]);
    samples["Enums"]["SearchKind"] = to(SearchKind::ALL);
}

/// Instructions a dot proposed (conversational chat spec section 4), with `status`.
fn instruction_proposal(
    id: &str,
    status: dots_core::instructions::InstructionStatus,
) -> dots_core::instructions::InstructionProposal {
    use dots_core::instructions::{InstructionProposal, InstructionStatus};
    let decided = status != InstructionStatus::Pending;
    InstructionProposal {
        id: id.into(),
        dot_id: "01J0DOT".into(),
        run_id: "01J0RUN".into(),
        root_run_id: "01J0RUN".into(),
        base: "Order the usual groceries.".into(),
        instructions: "Order the usual groceries.\nIf an item is out of stock, buy the \
                       closest brand and say so in the summary."
            .into(),
        reason: "Buy the closest brand when an item is out of stock.".into(),
        status,
        answer_run_id: (decided && status != InstructionStatus::Replaced)
            .then(|| "01J0RUN2".into()),
        created_at: TS.into(),
        decided_at: decided.then(|| TS.into()),
    }
}

/// The apps' samples (app library spec): a row of the Apps screen, files, a logged call of each
/// actor, and a proposal of each status.
fn apps_samples(samples: &mut Value) {
    use dots_core::apps::call::Actor;
    use dots_core::apps::manifest::Permission;
    use dots_core::apps::propose::{AppProposal, ProposalStatus, ProposalSummary, ToolSummary};
    use dots_core::apps::screen::{AppFile, AppRow};
    use dots_core::apps::tests::{TestReport, TestResult};
    use dots_core::apps::AppCall;

    samples["AppRow"] = to([
        AppRow {
            item: library_item("01J0APP", "projects", app_config()),
            dots: vec!["builder".into(), "nightly-tests".into()],
            error: None,
            tools: vec![
                ToolSummary {
                    name: "get_task".into(),
                    description: "A task with its spec, subtasks and recent activity".into(),
                    writes: false,
                },
                ToolSummary {
                    name: "update_task".into(),
                    description: "Change a task".into(),
                    writes: true,
                },
            ],
            permissions: vec![Permission::StartDots],
        },
        AppRow {
            item: library_item("01J0APP2", "expenses", app_config()),
            dots: vec![],
            error: Some("invalid input: app.json: EOF while parsing an object".into()),
            tools: vec![],
            permissions: vec![],
        },
    ]);
    samples["KeptData"] = to([dots_core::apps::kept::KeptData {
        id: "01J0APP0".into(),
        name: "expenses".into(),
        title: "Expenses".into(),
        removed_at: TS.into(),
        bytes: 24_576,
    }]);
    samples["BundledOffer"] = to([
        dots_core::apps::bundled::BundledOffer {
            name: "projects".into(),
            title: "Projects".into(),
            description: "Projects, tasks and to-dos, shared by you and your sols".into(),
            kept: Some(dots_core::apps::kept::KeptOffer {
                id: "01J0APP0".into(),
                title: "Projects".into(),
                removed_at: TS.into(),
                bytes: 24_576,
                migrations: vec!["0002_labels.sql".into()],
            }),
        },
        dots_core::apps::bundled::BundledOffer {
            name: "projects".into(),
            title: "Projects".into(),
            description: "Projects, tasks and to-dos, shared by you and your sols".into(),
            kept: None,
        },
    ]);
    samples["RunLink"] = to(dots_core::apps::wake::RunLink {
        dot_id: "01J0DOT".into(),
        root_run_id: "01J0RUN".into(),
    });
    samples["AppFile"] = to([
        AppFile {
            path: "app.json".into(),
            text: Some("{}".into()),
            base64: None,
        },
        AppFile {
            path: "ui/logo.png".into(),
            text: None,
            base64: Some("iVBORw0KGgo=".into()),
        },
    ]);
    let call = |actor: Actor, error: Option<&str>| AppCall {
        id: "01J0CALL".into(),
        app_id: "01J0APP".into(),
        tool: "update_task".into(),
        run_id: match &actor {
            Actor::Dot { run_id, .. } => Some(run_id.clone()),
            _ => None,
        },
        actor,
        input: json!({"id": "t1", "status": "in_review"}),
        now: "2026-10-23T09:12:00+05:30".into(),
        ids: vec!["01J0ID".into()],
        result: error.is_none().then(|| json!({"ok": true})),
        error: error.map(str::to_string),
        changes: if error.is_none() { 1 } else { 0 },
        took_ms: 3,
        at: TS.into(),
    };
    samples["AppCall"] = to([
        call(Actor::Person, None),
        call(
            Actor::Dot {
                id: "01J0DOT".into(),
                name: "builder".into(),
                run_id: "01J0RUN".into(),
            },
            Some("input.status must be one of todo, in_progress, in_review"),
        ),
        call(Actor::Dots, None),
    ]);
    let summary = ProposalSummary {
        title: "Expenses".into(),
        description: "Logs expenses and totals them by month".into(),
        tools: vec![ToolSummary {
            name: "add_expense".into(),
            description: "Log an expense".into(),
            writes: true,
        }],
        permissions: vec![Permission::StartDots],
        tests: TestReport {
            results: vec![TestResult {
                file: "tests/expenses.test.js".into(),
                name: "a month's total adds its expenses".into(),
                passed: true,
                error: None,
            }],
        },
        files: 7,
        bytes: 2_048,
        migrations: vec!["0001_expenses.sql".into()],
        update_from: None,
        kept_data: None,
    };
    let proposal = |id: &str, status: ProposalStatus| AppProposal {
        id: id.into(),
        dot_id: "01J0DOT".into(),
        run_id: "01J0RUN".into(),
        root_run_id: "01J0RUN".into(),
        app_name: "expenses".into(),
        app_id: None,
        base_version: None,
        note: "Tracks expenses by month.".into(),
        summary: summary.clone(),
        status,
        answer: (status == ProposalStatus::ChangesAsked).then(|| "Add a category.".into()),
        answer_run_id: (status != ProposalStatus::Pending).then(|| "01J0RUN2".into()),
        created_at: TS.into(),
        decided_at: (status != ProposalStatus::Pending).then(|| TS.into()),
    };
    let mut update = proposal("01J0PROP3", ProposalStatus::Added);
    update.app_id = Some("01J0APP2".into());
    update.base_version = Some(1);
    update.summary.update_from = Some(1);
    update.summary.migrations = vec!["0002_category.sql".into()];
    let mut on_kept = proposal("01J0PROP5", ProposalStatus::Pending);
    on_kept.summary.kept_data = Some(dots_core::apps::kept::KeptOffer {
        id: "01J0APP0".into(),
        title: "Expenses".into(),
        removed_at: TS.into(),
        bytes: 24_576,
        migrations: vec!["0002_category.sql".into()],
    });
    samples["AppProposal"] = to([
        proposal("01J0PROP", ProposalStatus::Pending),
        proposal("01J0PROP2", ProposalStatus::ChangesAsked),
        update,
        proposal("01J0PROP4", ProposalStatus::Discarded),
        on_kept,
    ]);
    samples["Inbox"]["app_reviews"] = to([PendingAppReview {
        dot_id: "01J0DOT".into(),
        dot_name: "builder".into(),
        proposal: proposal("01J0PROP", ProposalStatus::Pending),
    }]);
    samples["Enums"]["ProposalStatus"] = to([
        ProposalStatus::Pending,
        ProposalStatus::Added,
        ProposalStatus::ChangesAsked,
        ProposalStatus::Discarded,
    ]);
}

/// What `dot_variables` answers for acme-release, a dot of Acme Engineering (`personal:
/// fallback`, `shell_secrets: false`): a secret from the org; a plain value from Personal; a
/// name the org lacks; a name its `use` rules deny; a secret its shell may not have. Then a
/// grant of a dot whose org was removed. The texts are the core's own.
fn grant_statuses() -> Vec<GrantStatus> {
    let text = |name: &str, consumer: Consumer, why: Unresolved, org: &str| {
        Missing {
            name: name.into(),
            consumer,
            why,
            org: Some(org.into()),
        }
        .text("acme-release")
    };
    let acme = "Acme Engineering";
    let github = || Consumer::Mcp("github".into());
    let status = |consumer: &Consumer, name: &str, status: GrantState| GrantStatus {
        consumer: consumer.key(),
        name: name.into(),
        status,
        text: None,
        source: None,
        secret: false,
    };
    vec![
        GrantStatus {
            source: Some(ValueSource::Org),
            secret: true,
            ..status(&github(), "GITHUB_TOKEN", GrantState::Ok)
        },
        GrantStatus {
            source: Some(ValueSource::Personal),
            ..status(&Consumer::Shell, "LOG_LEVEL", GrantState::Ok)
        },
        GrantStatus {
            text: Some(text("API_KEY", github(), Unresolved::NotDefined, acme)),
            ..status(&github(), "API_KEY", GrantState::NotDefined)
        },
        GrantStatus {
            text: Some(text(
                "PROD_DB_URL",
                github(),
                Unresolved::DeniedByPolicy,
                acme,
            )),
            ..status(&github(), "PROD_DB_URL", GrantState::DeniedByPolicy)
        },
        GrantStatus {
            text: Some(text(
                "GITHUB_TOKEN",
                Consumer::Shell,
                Unresolved::ShellSecretsForbidden,
                acme,
            )),
            source: Some(ValueSource::Org),
            secret: true,
            ..status(
                &Consumer::Shell,
                "GITHUB_TOKEN",
                GrantState::ShellSecretsForbidden,
            )
        },
        GrantStatus {
            text: Some(text(
                "LOG_LEVEL",
                Consumer::Shell,
                Unresolved::OrgRemoved,
                "acme-eng",
            )),
            ..status(&Consumer::Shell, "LOG_LEVEL", GrantState::OrgRemoved)
        },
    ]
}

/// A changed tool list in Personal, with the dot that uses it, and the same server's in an
/// org, used by no dot of that org.
fn tools_changed() -> Vec<ToolsChanged> {
    let personal = ToolsChanged {
        server_id: "01J0SRV".into(),
        name: "github".into(),
        scope: "personal".into(),
        dots: vec![DotRef {
            id: "01J0DOT".into(),
            name: "nightly-tests".into(),
        }],
    };
    vec![
        personal.clone(),
        ToolsChanged {
            scope: "acme-eng".into(),
            dots: vec![],
            ..personal
        },
    ]
}

/// An org of every status (`org_list`, and what `org_join`, `org_update` and `org_refresh`
/// answer): every optional field is set in one of them.
fn org_summaries() -> Vec<OrgSummary> {
    let connected = OrgSummary {
        id: "acme-eng".into(),
        name: "Acme Engineering".into(),
        source_kind: "openbao".into(),
        address: "https://bao.acme.internal".into(),
        key_fingerprint: "6E2F 0A1B 9C3D 4E5F 7A81 B2C3 D4E5 F607".into(),
        status: OrgStatus::Connected,
        status_text: "connected".into(),
        last_fetch_at: Some(TS.into()),
        copy_until: Some("2026-10-10T12:00:00.000Z".into()),
        policy_summary: vec![
            "org: acme-eng".into(),
            "personal: fallback (a personal entry is used when the org has none)".into(),
        ],
        personal_mode: Some(PersonalMode::Fallback),
        shell_secrets: false,
        use_rules: Some(UseRules {
            allow: vec!["*".into()],
            deny: vec!["PROD_*".into()],
        }),
        membership: Membership::Active,
        role: Some(Role::Admin),
        roster_seq: Some(3),
        roster_error: None,
        member_count: Some(4),
        not_member_text: None,
        request_code: None,
    };
    let status = |status: OrgStatus, text: &str| OrgSummary {
        status,
        status_text: text.into(),
        ..connected.clone()
    };
    vec![
        connected.clone(),
        status(
            OrgStatus::Offline {
                until: Some("2026-10-10T12:00:00.000Z".into()),
            },
            "offline (connection refused); using the saved copy",
        ),
        OrgSummary {
            copy_until: None,
            membership: Membership::Waiting,
            role: None,
            not_member_text: Some(
                "Acme Engineering: you aren't on its member list yet. Send your Sage ID to an Admin."
                    .into(),
            ),
            request_code: Some("dotsreq_c2FtcGxlLXJlcXVlc3Q".into()),
            ..status(
                OrgStatus::Offline { until: None },
                "offline, with no saved copy",
            )
        },
        OrgSummary {
            copy_until: None,
            ..status(OrgStatus::Revoked, "access revoked (permission denied)")
        },
        OrgSummary {
            roster_error: Some("the member list is not signed by the owner or an admin".into()),
            ..status(
                OrgStatus::PolicyInvalid {
                    error: "signature does not match".into(),
                },
                "policy invalid: signature does not match; using the saved copy; member list \
                 not accepted: the member list is not signed by the owner or an admin",
            )
        },
        OrgSummary {
            copy_until: None,
            ..status(
                OrgStatus::Expired,
                "secrets expired offline; reconnect to refresh",
            )
        },
        OrgSummary {
            id: "design".into(),
            name: "Design".into(),
            source_kind: "sops".into(),
            address: "C:/Users/u/Sync/acme/design.enc.json".into(),
            last_fetch_at: None,
            copy_until: None,
            policy_summary: vec![],
            personal_mode: None,
            use_rules: None,
            membership: Membership::Legacy,
            role: None,
            roster_seq: None,
            member_count: None,
            ..status(
                OrgStatus::Pending,
                "waiting for the admin to add this PC's key",
            )
        },
        OrgSummary {
            copy_until: None,
            membership: Membership::Removed,
            role: None,
            member_count: None,
            not_member_text: Some("Acme Engineering: you were removed from it.".into()),
            ..status(OrgStatus::Revoked, "Removed from Acme Engineering")
        },
    ]
}

/// A code for a new org, and one that changes a joined org's path and key (`org_preview`).
fn join_previews() -> Vec<JoinPreview> {
    let new = JoinPreview {
        org_id: "acme-eng".into(),
        name: "Acme Engineering".into(),
        source_kind: "openbao".into(),
        address: "https://bao.acme.internal".into(),
        key_fingerprint: "6E2F 0A1B 9C3D 4E5F 7A81 B2C3 D4E5 F607".into(),
        auth: Some(BaoAuth::Token),
        existing: false,
        changes: vec![],
        key_changed: false,
        source_changed: false,
        invite: None,
    };
    vec![
        new.clone(),
        JoinPreview {
            existing: true,
            key_fingerprint: "0A1B 2C3D 4E5F 6071 8293 A4B5 C6D7 E8F9".into(),
            changes: vec![
                "path changes from sols to dots2".into(),
                "the policy key changes from 6E2F 0A1B 9C3D 4E5F 7A81 B2C3 D4E5 F607 to 0A1B \
                 2C3D 4E5F 6071 8293 A4B5 C6D7 E8F9: the key that signs the org's policy is new, \
                 so accept this code only if your admin told you the key changed"
                    .into(),
            ],
            key_changed: true,
            source_changed: true,
            ..new.clone()
        },
        JoinPreview {
            invite: Some(InviteOffer {
                id: "inv-1".into(),
                role: Role::Member,
                expires_at: "2026-10-17T12:00:00.000Z".into(),
            }),
            ..new
        },
    ]
}

/// An invite made on this PC, in `state`.
fn invite_view(state: InviteState) -> InviteView {
    InviteView {
        id: "inv-1".into(),
        email: "ben@acme.com".into(),
        role: Role::Member,
        created_at: TS.into(),
        expires_at: "2026-10-17T12:00:00.000Z".into(),
        state,
    }
}

/// An Admin's Members tab (`member_list`): an Owner, an Admin with two PCs, an open and a used
/// invite, and a signed list that could not be published.
fn members_view() -> MembersView {
    let key = |key: &str, fingerprint: &str, is_me: bool, signs: bool| KeyView {
        key: key.into(),
        fingerprint: fingerprint.into(),
        is_me,
        signs,
    };
    MembersView {
        seq: 3,
        members: vec![
            MemberView {
                id: "m-owner".into(),
                name: "Olu Owner".into(),
                email: "olu@acme.com".into(),
                role: Role::Owner,
                keys: vec![key(
                    "b3d1sampleOwnerKey",
                    "11AA 22BB 33CC 44DD",
                    false,
                    true,
                )],
                workspaces: BTreeMap::new(),
                added_at: TS.into(),
                owner_locked: true,
            },
            MemberView {
                id: "m-asha".into(),
                name: "Asha Rao".into(),
                email: "asha@acme.com".into(),
                role: Role::Admin,
                keys: vec![
                    key(
                        "q83vEjRWeJq83vEjRWeJq83vEjRWeJq83vEjRWeJq8s=",
                        "AB12 CD34 EF56 7890",
                        true,
                        true,
                    ),
                    key(
                        "c3NhbXBsZS1zZWNvbmQtcGM",
                        "99FF 88EE 77DD 66CC",
                        false,
                        false,
                    ),
                ],
                workspaces: BTreeMap::from([("platform".to_string(), WorkspaceRole::Admin)]),
                added_at: TS.into(),
                owner_locked: false,
            },
        ],
        can_manage: true,
        can_sign: true,
        sign_blocker: None,
        publishes: true,
        invites: vec![invite_view(InviteState::Open), {
            let mut used = invite_view(InviteState::Used);
            used.id = "inv-0".into();
            used.email = "cy@acme.com".into();
            used
        }],
        draft: Some(draft_view()),
    }
}

/// A signed list the source refused (`DraftView`).
fn draft_view() -> DraftView {
    DraftView {
        base_seq: 3,
        seq: 4,
        summary: "Remove Ben Okoye".into(),
        error: "the source could not be reached (connection refused)".into(),
        created_at: TS.into(),
        signed: "{\"sample\":\"signed member list\"}".into(),
    }
}

/// A request that answers an invite, and one from a PC of a member already listed that cannot
/// be approved (`request_inspect`).
fn request_previews() -> Vec<RequestPreview> {
    let invited = RequestPreview {
        name: "Ben Okoye".into(),
        email: "ben@acme.com".into(),
        key: "c3NhbXBsZS1iZW4ta2V5".into(),
        fingerprint: "5A5A 6B6B 7C7C 8D8D".into(),
        invite: Some(invite_view(InviteState::Open)),
        role: Some(Role::Member),
        joins_member: None,
        age_recipient: None,
        problem: None,
    };
    vec![
        invited.clone(),
        RequestPreview {
            email: "asha@acme.com".into(),
            invite: None,
            role: Some(Role::Admin),
            joins_member: Some(JoinsMember {
                id: "m-asha".into(),
                name: "Asha Rao".into(),
                role: Role::Admin,
            }),
            age_recipient: Some("age1samplerecipient".into()),
            problem: Some("this request is older than the list".into()),
            ..invited
        },
    ]
}

/// An edit that was published, and one kept as a draft (`member_edit`, `roster_draft_retry`).
fn edit_outcomes() -> Vec<EditOutcome> {
    let summary = org_summaries().remove(0);
    vec![
        EditOutcome::Published {
            summary: Box::new(summary),
        },
        EditOutcome::Draft {
            draft: draft_view(),
        },
    ]
}

/// A kit with one item of each kind, both kinds of plugin and both kinds of app.
fn sample_kit() -> Kit {
    let mut kit = Kit::new("acme-eng", "2026-12-02T09:00:00Z");
    kit.seq = 3;
    kit.skills = vec![KitSkill {
        name: "release-notes".into(),
        required: true,
        files: [("SKILL.md".to_string(), "Write them short.".to_string())].into(),
    }];
    kit.plugins = vec![
        KitPlugin {
            name: "house-tools".into(),
            required: false,
            from: PluginFrom::Repo {
                source: "https://github.com/acme/house-tools".into(),
                commit: "0123456789abcdef0123456789abcdef01234567".into(),
            },
            hooks: true,
        },
        KitPlugin {
            name: "code-review".into(),
            required: false,
            from: PluginFrom::Marketplace {
                plugin: "code-review".into(),
                marketplace: "claude-plugins-official".into(),
                source: Some("https://github.com/anthropics/claude-plugins-official".into()),
                version: Some("1.4.0".into()),
            },
            hooks: false,
        },
        KitPlugin {
            name: "bare".into(),
            required: false,
            from: PluginFrom::Marketplace {
                plugin: "bare".into(),
                marketplace: "claude-plugins-official".into(),
                source: None,
                version: None,
            },
            hooks: false,
        },
    ];
    kit.apps = vec![
        KitApp {
            name: "github".into(),
            required: true,
            server: KitServer::Http {
                url: "https://api.githubcopilot.com/mcp".into(),
                headers: [(
                    "Authorization".to_string(),
                    "Bearer ${GITHUB_TOKEN}".to_string(),
                )]
                .into(),
            },
        },
        KitApp {
            name: "files".into(),
            required: false,
            server: KitServer::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@acme/files-mcp".into()],
                env: [("FILES_KEY".to_string(), "${FILES_KEY}".to_string())].into(),
            },
        },
    ];
    kit.context = vec![KitContext {
        name: "house-rules".into(),
        required: true,
        text: "Ask before a deploy.".into(),
    }];
    kit.env = vec![KitVariable {
        name: "GITHUB_TOKEN".into(),
        note: "A token of your own GitHub account.".into(),
    }];
    kit.sols = vec![KitSol {
        name: "reviewer".into(),
        sol: dots_core::sol_file::to_file(&dot().spec)["sol"].clone(),
    }];
    kit
}

/// An agent of each source, one with warnings, one already a dot, one that can't be read and
/// a sol file.
fn scanned_agents() -> Vec<ScannedAgent> {
    let agent = |source, path: &str, name: &str| ScannedAgent {
        source,
        plugin: None,
        project: None,
        format: AgentFormat::Agent,
        path: path.into(),
        name: name.into(),
        description: Some(format!("The {name} agent")),
        model: Some("sonnet".into()),
        tools: None,
        warnings: Vec::new(),
        already_imported: false,
        error: None,
    };
    vec![
        ScannedAgent {
            tools: Some(vec!["Read".into(), "Bash".into(), "Frob".into()]),
            warnings: vec![
                "Bash asks before each use.".into(),
                "Frob is left out: Sage does not know this tool.".into(),
            ],
            ..agent(
                AgentSourceKind::User,
                "C:/Users/u/.claude/agents/reviewer.md",
                "reviewer",
            )
        },
        ScannedAgent {
            project: Some("C:/code/app".into()),
            already_imported: true,
            ..agent(
                AgentSourceKind::Project,
                "C:/code/app/.claude/agents/tester.md",
                "tester",
            )
        },
        ScannedAgent {
            plugin: Some("pdf-tools".into()),
            description: None,
            model: None,
            error: Some("it has no instructions".into()),
            ..agent(
                AgentSourceKind::Plugin,
                "C:/plugins/pdf-tools/agents/pdf.md",
                "pdf",
            )
        },
        ScannedAgent {
            project: Some("C:/code/other".into()),
            format: AgentFormat::Sol,
            description: None,
            warnings: vec!["It starts switched off.".into()],
            ..agent(
                AgentSourceKind::Picked,
                "C:/code/other/helper.sage-sol.json",
                "helper",
            )
        },
    ]
}

/// Sign-in details of every kind, as `org_join` and `org_update` take them. Read through the
/// core's type, so a sample in a form the core does not accept fails here. No value is real.
fn source_creds() -> Value {
    let samples = [
        json!({"kind": "token", "token": "hvs.sample-token"}),
        json!({"kind": "login", "username": "jdoe", "password": "sample-password"}),
        json!({"kind": "machine", "client_id": "sample-id", "client_secret": "sample-secret"}),
        json!({"kind": "age", "identity": "AGE-SECRET-KEY-1SAMPLE"}),
    ];
    let read: Vec<SourceCreds> = samples
        .into_iter()
        .map(|v| serde_json::from_value(v).expect("sample sign-in details"))
        .collect();
    to(read)
}

/// Every connector of the catalog, in every state the screen shows, and the runtime checks.
fn connector_samples(samples: &mut Value) {
    use dots_core::connectors::{
        catalog, AuthKind, Category, ConnectorEntry, ConnectorState, RuntimeCheck, Trust,
    };
    let dot = DotRef {
        id: "01J0DOT".into(),
        name: "nightly-tests".into(),
    };
    let entries: Vec<ConnectorEntry> = catalog()
        .into_iter()
        .map(|connector| {
            let (state, error) = match connector.id.as_str() {
                _ if connector.auth == AuthKind::ComingSoon => (ConnectorState::ComingSoon, None),
                "gmail" | "linear" => (ConnectorState::Connected, None),
                "github" => (
                    ConnectorState::Error,
                    Some("the server answered HTTP 401 Unauthorized".to_string()),
                ),
                "notion" => (
                    ConnectorState::NeedsSignIn,
                    Some("Notion needs you to sign in again.".to_string()),
                ),
                "slack" => (
                    ConnectorState::NameTaken,
                    Some("The Library already has an MCP server named slack of your own.".into()),
                ),
                _ => (ConnectorState::NotConnected, None),
            };
            let connected = !matches!(
                state,
                ConnectorState::NotConnected
                    | ConnectorState::ComingSoon
                    | ConnectorState::NameTaken
            );
            ConnectorEntry {
                server_id: connected.then(|| format!("01J0C{}", connector.id.len())),
                used_by: if connected { vec![dot.clone()] } else { vec![] },
                tools: connected.then_some(12),
                catalog_status: connected.then_some(if state == ConnectorState::Error {
                    CatalogStatus::Unreachable
                } else {
                    CatalogStatus::Accepted
                }),
                state,
                error,
                connector,
            }
        })
        .collect();
    samples["ConnectorEntry"] = to(entries);
    let node = catalog()
        .into_iter()
        .find_map(|c| c.runtime)
        .expect("a connector needs Node.js");
    samples["RuntimeCheck"] = to([
        RuntimeCheck {
            needed: None,
            found: None,
            ok: true,
        },
        RuntimeCheck {
            needed: Some(node.clone()),
            found: Some("v24.18.0".into()),
            ok: true,
        },
        RuntimeCheck {
            needed: Some(node),
            found: None,
            ok: false,
        },
    ]);
    samples["Enums"]["ConnectorState"] = to(ConnectorState::ALL);
    samples["Enums"]["AuthKind"] = to(AuthKind::ALL);
    samples["Enums"]["Trust"] = to(Trust::ALL);
    samples["Enums"]["Category"] = to(Category::ALL);
}

/// The project graph (project graph spec section 10): a ready graph, one building and one
/// whose build failed; a whole view, a collapsed one; a node's side panel; search hits; and the
/// event that says a graph changed.
fn graph_samples(samples: &mut Value) {
    use dots_core::graph::{
        Community, GraphState, GraphStatus, GraphView, NeighbourGroup, NodeDetail, ViewEdge,
        ViewNode,
    };

    let ready = GraphStatus {
        key: "3f2a9c0d1e4b5a6f".into(),
        root: "C:/code/shop".into(),
        state: GraphState::Ready,
        built_at: Some(TS.into()),
        files: 412,
        nodes: 5_210,
        edges: 14_877,
        skipped: 3,
        duration_ms: 2_840,
        progress: None,
        error: None,
        parse_errors: 1,
        truncated: false,
        git: true,
    };
    let building = GraphStatus {
        state: GraphState::Building,
        progress: Some(42),
        ..ready.clone()
    };
    let none = GraphStatus {
        state: GraphState::None,
        git: false,
        built_at: None,
        files: 0,
        nodes: 0,
        edges: 0,
        skipped: 0,
        duration_ms: 0,
        ..ready.clone()
    };
    let failed = GraphStatus {
        state: GraphState::Failed,
        error: Some("the graph file cannot be opened: disk full".into()),
        ..ready.clone()
    };
    samples["GraphStatus"] = to([ready.clone(), building.clone(), none, failed]);
    let start = ViewNode {
        id: "src/runner.rs#Runner.start".into(),
        label: "Runner.start".into(),
        kind: "method".into(),
        community: 0,
        file: Some("src/runner.rs".into()),
        line: 120,
        weight: 14,
    };
    let file = ViewNode {
        id: "file:src/runner.rs".into(),
        label: "runner.rs".into(),
        kind: "file".into(),
        community: 0,
        file: Some("src/runner.rs".into()),
        line: 0,
        weight: 30,
    };
    let package = ViewNode {
        id: "pkg:tokio".into(),
        label: "tokio".into(),
        kind: "package".into(),
        community: 1,
        file: None,
        line: 0,
        weight: 8,
    };
    let communities = vec![
        Community {
            id: 0,
            name: "src".into(),
            nodes: 3_100,
            files: 240,
        },
        Community {
            id: 1,
            name: "ui/src".into(),
            nodes: 2_110,
            files: 172,
        },
    ];
    let whole = GraphView {
        status: ready.clone(),
        collapsed: false,
        community: Some(0),
        nodes: vec![file.clone(), start.clone(), package.clone()],
        edges: vec![ViewEdge {
            source: file.id.clone(),
            target: start.id.clone(),
            kind: "contains".into(),
            weight: 1,
        }],
        communities: communities.clone(),
    };
    let collapsed = GraphView {
        status: building,
        collapsed: true,
        community: None,
        nodes: vec![ViewNode {
            id: "community:0".into(),
            label: "src (240 files)".into(),
            kind: "community".into(),
            community: 0,
            file: None,
            line: 0,
            weight: 3_100,
        }],
        edges: vec![ViewEdge {
            source: "community:0".into(),
            target: "community:1".into(),
            kind: "links".into(),
            weight: 37,
        }],
        communities,
    };
    samples["GraphView"] = to([whole, collapsed]);
    samples["NodeDetail"] = to(NodeDetail {
        node: start.clone(),
        signature: "pub async fn start(&self, run: &Run) -> Result<()>".into(),
        community_name: "src".into(),
        groups: vec![
            NeighbourGroup {
                label: "calls".into(),
                nodes: vec![package.clone()],
                more: 0,
            },
            NeighbourGroup {
                label: "contained in".into(),
                nodes: vec![file.clone()],
                more: 3,
            },
        ],
    });
    samples["ViewNode"] = to([start, file, package]);
    samples["RuntimeEvent"]
        .as_array_mut()
        .expect("the RuntimeEvent samples")
        .push(to(RuntimeEvent::GraphUpdated { status: ready }));
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    fn fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../ui/src/api/__fixtures__/contract.json")
    }

    #[test]
    fn contract_fixture_is_up_to_date() {
        let text = serde_json::to_string_pretty(&super::samples()).unwrap() + "\n";
        if std::env::var_os("UPDATE_CONTRACT").is_some() {
            std::fs::create_dir_all(fixture().parent().unwrap()).unwrap();
            std::fs::write(fixture(), &text).unwrap();
        }
        let on_disk = std::fs::read_to_string(fixture())
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            on_disk == text,
            "ui/src/api/__fixtures__/contract.json is stale; run \
             `UPDATE_CONTRACT=1 cargo test -p dots-app contract` and fix ui/src/api/types.ts"
        );
    }
}
