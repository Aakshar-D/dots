//! Tauri commands: one-line wrappers over `Runtime`. Runs, dots and approvals are addressed by
//! id, so the UI cannot make the backend open, read or delete an arbitrary path. Two values
//! from the UI are paths, both checked in the core and never opened here: a dot's `workdir`
//! (`DotSpec::validate`, then the runner requires an existing folder) and the `claude_path`
//! setting (`Settings::validate`; the runtime runs that program as the Claude CLI from the
//! next start). A folder watcher's `path` is checked in the core (`watchers::check_config`:
//! absolute, an existing folder) and only watched; its files are opened by the dot's run under
//! the dot's policy. A team project's `repo_path` is checked in the core (`teams::check_repo`:
//! a git repo) and opened by "Open folder" only from the stored project, by id. The Library
//! commands take more: a skill or plugin folder, a folder to scan for
//! skills, and the command of an MCP server, which `library_probe` starts and a dot's runs
//! start. Like `claude_path`, a new command line or env (and a plugin's servers and hooks) is confirmed in
//! a native dialog from Rust before it is run or stored (`confirm.rs`). The UI is first-party
//! code under a `default-src 'self'` policy.
//!
//! The Code screen reads and saves files by a sol id and a path inside that sol's folder,
//! checked in the core (`code_files::resolve`). Its terminal (`terminal_open`) runs what is
//! typed into it, so the first terminal in a folder is confirmed in a native dialog too
//! (`terminal.rs`); the shell and the folder are never the webview's to choose. A language
//! server (`lsp_start`) is one of a fixed list in the core (`code_lsp::SERVERS`), found on this
//! PC, and its first start in a folder is confirmed the same way. A delete on the Code screen
//! (`code_delete`) is for good, and is confirmed too.

use dots_core::accounts::api_keys::{ApiKeyView, CreatedApiKey};
use dots_core::accounts::edit::RosterEdit;
use dots_core::accounts::{CurrentScope, Identity, Role};
use dots_core::accounts::{DotAccess, WorkspaceView};
use dots_core::accounts::{KitAnswer, KitDraft, KitInstalled, KitOffer, KitPicks, KitSaved};
use dots_core::apps::bundled::BundledOffer;
use dots_core::apps::kept::KeptData;
use dots_core::apps::propose::{AppProposal, Decision};
use dots_core::apps::screen::{AppFile, AppRow};
use dots_core::apps::wake::RunLink;
use dots_core::apps::AppCall;
use dots_core::browser::BrowserStatus;
use dots_core::checkpoint::{ChangesPreview, RunChanges, UndoOutcome};
use dots_core::claude_agents::{AgentImport, ScannedAgent};
use dots_core::code_files::{CodeFile, CodeListing, CodeSaved, FileSides};
use dots_core::code_lsp::{self, LspServers, ServerInfo};
use dots_core::code_work::{CodeStatus, Doomed, SearchResults};
use dots_core::connectors::{self, ConnectorEntry, RuntimeCheck};
use dots_core::inbox::InboxKey;
use dots_core::intents::{IntentFields, IntentsView};
use dots_core::kit::InstalledPlugin;
use dots_core::library::{LibraryConfig, LibraryItem, McpCatalog, McpServerConfig};
use dots_core::library_service::{
    ContextDocuments, EnvVariable, LibraryEntry, McpProbe, ScannedSkill,
};
use dots_core::making::cards::MakingCard;
use dots_core::making::requests::{MakeDecision, MakeRequest, MakeRequestCard};
use dots_core::model::{
    Approval, ConversationFile, DeliveryCounts, Dot, DotOverview, DotSpec, EngineKind, FollowUp,
    Inbox, Intent, Memory, MemoryKind, Message, Project, ProjectMemories, ProjectSpec, Run,
    RunEventRecord, ScheduleSkip, ScheduledMessage, SettingsSaved, StagedAttachment, Status,
    StepDotRun, Team, TeamSpec, TopicInfo, WatchHours, Watcher, WatcherConfig, Workflow,
    WorkflowRun, WorkflowRunFilter, WorkflowSpec, WorkflowTrigger, WorktreeDiff,
};
use dots_core::phone::{PairingView, PhoneStatus};
use dots_core::policy::{Policy, Preset, RuleCandidate};
use dots_core::schedule::Schedule;
use dots_core::search::{SearchHit, SearchQuery};
use dots_core::settings::Settings;
use dots_core::setup::{SetupAnswer, SetupApplied, SetupProposal, SetupRequest};
use dots_core::skill_creator::{check_draft, DraftRequest, DraftSummary};
use dots_core::store::{PhoneAction, PhoneDevice};
use dots_core::usage_counts::{Report, UsageCountsState};
use dots_core::vault::audit::AuditView;
use dots_core::vault::org::{
    CreatedInvite, EditOutcome, JoinPreview, MembersView, OrgEntry, OrgSummary, RequestPreview,
    SourceCreds,
};
use dots_core::vault::{EntryKind, EnvEntry, GrantStatus};
use dots_core::workflow::WorkflowProblem;
use dots_core::workflows::{CheckTip, CheckView, SeenChat, StartRequest};
use dots_core::Runtime;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::confirm;
use crate::error::CmdError;
use crate::phone::PhoneHandle;
use crate::state::{AppState, StartupError};
use crate::terminal::{self, Terminals};
use crate::tray::Tray;
use crate::update::{Next, UpdateNote};
use crate::update_service;
use crate::voice::events::{VoiceDevices, VoiceSetup, VoiceStatus};
use crate::voice::VoiceHandle;
use dots_core::open_dot::memory::Learned;
use dots_core::open_dot::picture::View;

type Res<T> = Result<T, CmdError>;

#[tauri::command]
pub fn startup_error(state: State<'_, AppState>) -> Option<StartupError> {
    state.startup_error()
}

#[tauri::command]
pub async fn status(state: State<'_, AppState>) -> Res<Status> {
    Ok(state.rt()?.status().await)
}

/// The problem report's text (report a problem spec §4), for the preview, Copy and Save.
#[tauri::command]
pub async fn problem_report(
    state: State<'_, AppState>,
    description: String,
    include_logs: bool,
) -> Res<String> {
    let rt = state.rt()?;
    Ok(dots_core::report::build(
        rt.store(),
        env!("CARGO_PKG_VERSION"),
        state.log_dir(),
        &description,
        include_logs,
    )
    .await?)
}

/// Settings › Share usage counts: on or off, the destination, the install id, the last send
/// and the last error (usage counts spec).
#[tauri::command]
pub async fn usage_counts_state(state: State<'_, AppState>) -> Res<UsageCountsState> {
    Ok(state.rt()?.usage_counts().state().await?)
}

/// Turns the usage counts on or off and sets their destination (when `url` is given). Turning
/// on is refused without a valid `https://` destination; turning off stops sending at once.
#[tauri::command]
pub async fn set_usage_counts(
    state: State<'_, AppState>,
    enabled: bool,
    url: Option<String>,
) -> Res<UsageCountsState> {
    Ok(state.rt()?.usage_counts().set(enabled, url).await?)
}

/// Makes a new random install id for the usage counts.
#[tauri::command]
pub async fn reset_usage_counts_id(state: State<'_, AppState>) -> Res<UsageCountsState> {
    Ok(state.rt()?.usage_counts().reset_id().await?)
}

/// "Show what gets sent": the next usage counts report, exactly as it would be posted.
#[tauri::command]
pub async fn usage_counts_preview(state: State<'_, AppState>) -> Res<Report> {
    Ok(state.rt()?.usage_counts().preview().await?)
}

/// Saves the previewed report where the person chooses in the native save dialog; the path, or
/// none when cancelled. The UI gives the text, never the place.
#[tauri::command]
pub async fn save_problem_report(app: AppHandle, text: String) -> Res<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let name = dots_core::report::file_name(chrono::Local::now().fixed_offset());
    let Some(path) = app
        .dialog()
        .file()
        .set_file_name(&name)
        .add_filter("Text", &["txt"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = path
        .into_path()
        .map_err(|e| CmdError::internal(format!("that place cannot be written: {e}")))?;
    std::fs::write(&path, text)
        .map_err(|e| CmdError::internal(format!("could not write {}: {e}", path.display())))?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn mark_claude_tested(state: State<'_, AppState>) -> Res<Status> {
    Ok(state.rt()?.mark_claude_tested().await?)
}

#[tauri::command]
pub fn chatgpt_account(
    auth: State<'_, dots_core::chatgpt::ChatGptAuth>,
) -> dots_core::chatgpt::ChatGptStatus {
    auth.status()
}

#[tauri::command]
pub async fn chatgpt_sign_in(
    app: AppHandle,
    auth: State<'_, dots_core::chatgpt::ChatGptAuth>,
) -> Res<dots_core::chatgpt::ChatGptStatus> {
    auth.sign_in(|url| {
        app.opener().open_url(url, None::<&str>).map_err(|_| {
            dots_core::Error::Other(
                "Could not open your browser. Check your default browser and try again.".into(),
            )
        })
    })
    .await
    .map_err(|error| match error {
        dots_core::Error::Conflict(message) if message == "ChatGPT sign-in cancelled." => {
            CmdError::cancelled(message)
        }
        other => other.into(),
    })
}

#[tauri::command]
pub async fn chatgpt_sign_out(
    auth: State<'_, dots_core::chatgpt::ChatGptAuth>,
) -> Res<dots_core::chatgpt::ChatGptStatus> {
    Ok(auth.sign_out().await)
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Res<Settings> {
    Ok(state.rt()?.settings().await)
}

#[tauri::command]
pub async fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    phone: State<'_, PhoneHandle>,
    voice: State<'_, VoiceHandle>,
    settings: Settings,
) -> Res<SettingsSaved> {
    let rt = state.rt()?;
    // Pointing Dots at another program needs the user's own yes, in a dialog the webview
    // cannot answer. Only the Voice switch (`voice_enable`) turns voice on or off: the save
    // keeps the stored `voice_enabled`, read as it stores, so a draft (or a dialog left open)
    // cannot undo a turn-on still downloading or a failed download's turn-off.
    let saved = confirm::save_settings_confirmed(&rt, settings, |title, message| {
        confirm::ask(&app, title, message)
    })
    .await?;
    crate::autostart::apply(
        &app,
        saved.settings.autostart,
        !crate::startup::single_instance(std::env::var_os(crate::startup::DATA_DIR_ENV)),
    );
    if let Some(tray) = app.try_state::<Tray>() {
        tray.set_paused(saved.settings.schedules_paused);
    }
    // "Answer from my phone" applies at once: on starts the listener, off closes it.
    phone.get()?.apply(&saved.settings).await;
    // So does voice: a new voice or hotkey at once; a new device rebuilds the session in the
    // background (its outcome comes as `Status` events), so the save does not wait for it.
    // A missing voice service never holds the save back.
    voice.apply_saved(&saved.settings);
    Ok(saved)
}

#[tauri::command]
pub async fn set_schedules_paused(
    app: AppHandle,
    state: State<'_, AppState>,
    paused: bool,
) -> Res<Status> {
    let status = state.rt()?.set_schedules_paused(paused).await?;
    if let Some(tray) = app.try_state::<Tray>() {
        tray.set_paused(status.schedules_paused);
    }
    Ok(status)
}

/// Restarts the app so port, concurrency and `claude` path changes apply. Active runs are
/// interrupted; the UI warns first. The restart passes the old arguments on, `--hidden` of a
/// start at login included, so a mark in the data folder tells the new process to show its
/// window: the person who clicked is waiting for it.
#[tauri::command]
pub fn restart_app(app: AppHandle, state: State<'_, AppState>, voice: State<'_, VoiceHandle>) {
    // The microphone and speaker are let go before the new process wants them.
    voice.shutdown();
    if let Ok(rt) = state.rt() {
        rt.shutdown();
    }
    if let Some(data_dir) = state.data_dir() {
        crate::startup::mark_restart(data_dir);
    }
    app.restart();
}

#[tauri::command]
pub async fn update_note(app: AppHandle, state: State<'_, AppState>) -> Res<UpdateNote> {
    update_service::note(&app, &state.rt()?).await
}

/// "What's new": opens the release page of the update that is ready. The page is the core's
/// choice, so the webview cannot open an address of its own.
#[tauri::command]
pub fn update_open_notes(app: AppHandle) -> Res<()> {
    let page = update_service::release_page(&app)?;
    app.opener()
        .open_url(&page, None::<&str>)
        .map_err(|e| CmdError::internal(format!("could not open {page}: {e}")))
}

/// Settings › Updates: the version, the last check, a ready update, Go back's version and the
/// idle-install switch. Answers after a failed start too.
#[tauri::command]
pub async fn update_status(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Res<update_service::UpdateStatus> {
    update_service::status(&app, state.rt().ok().as_ref()).await
}

/// "Check for updates": checks now and says what it found.
#[tauri::command]
pub async fn update_check_now(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Res<update_service::CheckOutcome> {
    Ok(update_service::check_now(&app, &state.rt()?).await)
}

/// "What's new": a version's notes from its release, `None` when it has none.
#[tauri::command]
pub async fn update_release_notes(version: String) -> Res<Option<update_service::ReleaseNotes>> {
    update_service::release_notes(&version).await
}

/// "Repair Dots": reinstalls this version, waiting for working runs.
#[tauri::command]
pub async fn update_repair(app: AppHandle, state: State<'_, AppState>) -> Res<UpdateNote> {
    update_service::repair(&app, &state.rt()?).await
}

/// "Go back": installs the version before the last update with that update's backup. Works on
/// the fatal page too.
#[tauri::command]
pub async fn update_go_back(app: AppHandle, state: State<'_, AppState>) -> Res<UpdateNote> {
    update_service::go_back(&app, state.rt().ok()).await
}

/// The window had keyboard or pointer input, or its composer's text changed (the idle install,
/// updates UI spec section 4.2).
#[tauri::command]
pub fn report_activity(app: AppHandle, composer_has_text: bool) -> Res<()> {
    if let Some(updates) = app.try_state::<update_service::Updates>() {
        updates.report_activity(composer_has_text);
    }
    Ok(())
}

/// The window rendered after this start: the health check's last condition.
#[tauri::command]
pub fn app_rendered(app: AppHandle) -> Res<()> {
    if let Some(updates) = app.try_state::<update_service::Updates>() {
        updates.report_rendered();
    }
    Ok(())
}

/// "Dismiss" of "Dots updated itself".
#[tauri::command]
pub fn update_dismiss_updated(app: AppHandle) -> Res<UpdateNote> {
    update_service::dismiss_updated(&app)
}

/// Whether this Dots publishes (updates UI spec section 5.1).
#[tauri::command]
pub fn publisher_status(app: AppHandle) -> Res<crate::publishing::PublisherStatus> {
    crate::publishing::status(&app)
}

/// Checks the chosen token again (after the person chose one).
#[tauri::command]
pub async fn publisher_check(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Res<crate::publishing::PublisherStatus> {
    crate::publishing::check(&app, &state.rt()?).await
}

/// The Releases page.
#[tauri::command]
pub async fn releases_page(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Res<dots_core::publish::flow::PageState> {
    let gh = crate::publishing::hub(&app, &state.rt()?).await?;
    Ok(dots_core::publish::flow::page_state(&gh).await?)
}

/// Setup step 1: makes the signing key; its public half.
#[tauri::command]
pub async fn release_make_key(app: AppHandle, password: String) -> Res<String> {
    // scrypt takes a moment: off the main thread, so the window stays responsive.
    let made =
        tauri::async_runtime::spawn_blocking(move || dots_core::publish::keys::make_key(&password))
            .await
            .map_err(|e| CmdError::internal(e.to_string()))??;
    crate::publishing::keep_key(&app, made)
}

/// Setup step 2: saves the private key where the person chooses; the path, or none.
#[tauri::command]
pub async fn release_save_key(app: AppHandle) -> Res<Option<String>> {
    crate::publishing::save_key(&app)
}

/// Setup step 3: both secrets on GitHub.
#[tauri::command]
pub async fn release_put_secrets(
    app: AppHandle,
    state: State<'_, AppState>,
    password: String,
) -> Res<()> {
    crate::publishing::put_secrets(&app, &state.rt()?, &password).await
}

/// Setup step 4: the pull request with the public key.
#[tauri::command]
pub async fn release_open_key_pull(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Res<crate::publishing::PullOpened> {
    crate::publishing::open_key_pull(&app, &state.rt()?).await
}

#[tauri::command]
pub async fn release_publish_trial(
    app: AppHandle,
    state: State<'_, AppState>,
    version: String,
) -> Res<dots_core::publish::flow::Trial> {
    let gh = crate::publishing::hub(&app, &state.rt()?).await?;
    Ok(dots_core::publish::flow::publish_trial(&gh, &version).await?)
}

#[tauri::command]
pub async fn release_save_notes(
    app: AppHandle,
    state: State<'_, AppState>,
    version: String,
    notes: String,
) -> Res<()> {
    let gh = crate::publishing::hub(&app, &state.rt()?).await?;
    Ok(dots_core::publish::flow::save_notes(&gh, &version, &notes).await?)
}

#[tauri::command]
pub async fn release_promote(
    app: AppHandle,
    state: State<'_, AppState>,
    version: String,
) -> Res<()> {
    let gh = crate::publishing::hub(&app, &state.rt()?).await?;
    Ok(dots_core::publish::flow::promote(&gh, &version).await?)
}

#[tauri::command]
pub async fn release_retry(app: AppHandle, state: State<'_, AppState>, tag: String) -> Res<()> {
    let gh = crate::publishing::hub(&app, &state.rt()?).await?;
    Ok(dots_core::publish::flow::retry(&gh, &tag).await?)
}

#[tauri::command]
pub async fn release_drop_trial(
    app: AppHandle,
    state: State<'_, AppState>,
    version: String,
) -> Res<()> {
    let gh = crate::publishing::hub(&app, &state.rt()?).await?;
    Ok(dots_core::publish::flow::drop_trial(&gh, &version).await?)
}

/// Withdraws the live release `version`.
#[tauri::command]
pub async fn release_withdraw(
    app: AppHandle,
    state: State<'_, AppState>,
    version: String,
) -> Res<()> {
    let gh = crate::publishing::hub(&app, &state.rt()?).await?;
    let tag = format!("v{version}");
    let release = gh
        .releases()
        .await?
        .into_iter()
        .find(|r| r.tag == tag)
        .ok_or_else(|| dots_core::Error::NotFound(format!("no release {tag}")))?;
    Ok(dots_core::publish::flow::withdraw(&gh, &release).await?)
}

/// "Later": the note is hidden until Dots next starts.
#[tauri::command]
pub async fn update_later(app: AppHandle, state: State<'_, AppState>) -> Res<UpdateNote> {
    update_service::press(&app, &state.rt()?, |s, _| {
        s.later();
        Ok(Next::Nothing)
    })
    .await
}

/// "Restart to update" and "Restart when it's done": installs now when no dot has a run
/// working, else once the last of them has ended; no queued run starts meanwhile.
#[tauri::command]
pub async fn update_restart(app: AppHandle, state: State<'_, AppState>) -> Res<UpdateNote> {
    update_service::press(&app, &state.rt()?, |s, working| s.restart(working)).await
}

/// "Stop it and restart": installs now. A run that is working ends as failed ("interrupted")
/// at the next start, as after "Restart Dots"; the UI asks first. `working`: the dots the
/// confirm named. When another dot is working now, nothing is installed and the note that
/// follows names the dots working now.
#[tauri::command]
pub async fn update_stop_and_restart(
    app: AppHandle,
    state: State<'_, AppState>,
    working: Vec<String>,
) -> Res<UpdateNote> {
    update_service::press(&app, &state.rt()?, |s, now| {
        s.stop_and_restart(&working, now)
    })
    .await
}

/// "Cancel" of a waiting install: the queue starts again.
#[tauri::command]
pub async fn update_cancel_wait(app: AppHandle, state: State<'_, AppState>) -> Res<UpdateNote> {
    let note = update_service::press(&app, &state.rt()?, |s, _| {
        s.cancel_wait();
        Ok(Next::Nothing)
    })
    .await?;
    // A cancelled Repair or Go back leaves its download behind; it is never installed.
    update_service::clear_stale_download(&app);
    Ok(note)
}

#[tauri::command]
pub async fn dot_overview(state: State<'_, AppState>) -> Res<Vec<DotOverview>> {
    Ok(state.rt()?.dot_overview().await?)
}

#[tauri::command]
pub async fn list_dots(state: State<'_, AppState>) -> Res<Vec<Dot>> {
    Ok(state.rt()?.list_dots().await?)
}

#[tauri::command]
pub async fn get_dot(state: State<'_, AppState>, id: String) -> Res<Dot> {
    Ok(state.rt()?.get_dot(&id).await?)
}

/// The status of each of the dot's grants in its scope, for its editor's Variables: whether
/// it resolves now, from where, and why not. No value is in it, and no org is fetched.
#[tauri::command]
pub async fn dot_variables(state: State<'_, AppState>, dot_id: String) -> Res<Vec<GrantStatus>> {
    Ok(state.rt()?.dot_variables(&dot_id).await?)
}

/// `org_id`, the UI's `orgId`: the org the new dot belongs to, `None` for Personal.
/// `workspace_id`, the UI's `workspaceId`: the workspace of that account it starts in, `None`
/// for the default one.
#[tauri::command]
pub async fn create_dot(
    state: State<'_, AppState>,
    spec: DotSpec,
    org_id: Option<String>,
    workspace_id: Option<String>,
) -> Res<Dot> {
    Ok(state.rt()?.create_dot(spec, org_id, workspace_id).await?)
}

/// The kit the admin's picks make, with its problems and what it would give away of this PC
/// (account kit spec §13). Nothing is signed or written.
#[tauri::command]
pub async fn kit_draft(state: State<'_, AppState>, picks: KitPicks) -> Res<KitDraft> {
    Ok(state.rt()?.kit_draft(picks).await?)
}

/// Signs the kit the picks make and writes it to the kit file `path`. A name of this PC the
/// picks let through is asked about in a native dialog first.
#[tauri::command]
pub async fn kit_save(
    app: AppHandle,
    state: State<'_, AppState>,
    picks: KitPicks,
    path: String,
) -> Res<KitSaved> {
    let rt = state.rt()?;
    confirm::kit_save_confirmed(&rt, picks, std::path::Path::new(&path), |message| {
        confirm::ask(&app, "Save this kit?", message)
    })
    .await
}

/// The kit file `path` as the person is shown it (spec §14). Nothing is installed.
#[tauri::command]
pub async fn kit_open(state: State<'_, AppState>, path: String) -> Res<KitOffer> {
    Ok(state.rt()?.kit_open(std::path::Path::new(&path)).await?)
}

/// Installs the kit file `path`. Trusting a signer who is new, and each piece of code the
/// answer allows to run, are asked about in a native dialog the webview cannot answer.
#[tauri::command]
pub async fn kit_install(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    answer: KitAnswer,
) -> Res<KitInstalled> {
    let rt = state.rt()?;
    confirm::kit_install_confirmed(&rt, std::path::Path::new(&path), answer, |message| {
        confirm::ask_in_dialog(&app, "Install this kit?", message)
    })
    .await
}

/// The Claude Code agents on this PC (user, project and plugin folders), each with the dot it
/// would become; with the agents and sol files of the folders and files the person picked.
#[tauri::command]
pub async fn scan_claude_agents(
    state: State<'_, AppState>,
    picked: Option<Vec<String>>,
) -> Res<Vec<ScannedAgent>> {
    Ok(state
        .rt()?
        .scan_claude_agents(picked.unwrap_or_default())
        .await?)
}

/// Makes a dot of each agent file in `paths`, which a fresh scan must find; in the account
/// `org_id` (`None` for Personal) and its workspace `workspace_id` (`None` for the default one).
/// `picked` are the folders and files the person picked, as the scan was given them.
#[tauri::command]
pub async fn import_claude_agents(
    state: State<'_, AppState>,
    paths: Vec<String>,
    picked: Option<Vec<String>>,
    org_id: Option<String>,
    workspace_id: Option<String>,
) -> Res<AgentImport> {
    Ok(state
        .rt()?
        .import_claude_agents(paths, picked.unwrap_or_default(), org_id, workspace_id)
        .await?)
}

/// Writes the sol to the file `path`, which the person picked.
#[tauri::command]
pub async fn export_dot(state: State<'_, AppState>, id: String, path: String) -> Res<()> {
    Ok(state
        .rt()?
        .export_dot(&id, std::path::Path::new(&path))
        .await?)
}

/// Asks the setup agent for the setup view `id` (setup agent spec §6): its questions, or a
/// checked proposal. A newer request of the same id cancels the one before.
#[tauri::command]
pub async fn setup_ask(
    state: State<'_, AppState>,
    id: String,
    request: SetupRequest,
) -> Res<SetupAnswer> {
    Ok(state.rt()?.setup_ask(&id, request).await?)
}

/// Ends the setup's request, if one is being answered; its `setup_ask` then fails.
#[tauri::command]
pub fn setup_cancel(state: State<'_, AppState>, id: String) -> Res<()> {
    state.rt()?.setup_cancel(&id);
    Ok(())
}

/// Creates the proposed dot and starts its first chat. `org_id` and `workspace_id` are as
/// for `create_dot`.
#[tauri::command]
pub async fn setup_apply(
    state: State<'_, AppState>,
    proposal: SetupProposal,
    org_id: Option<String>,
    workspace_id: Option<String>,
) -> Res<SetupApplied> {
    Ok(state
        .rt()?
        .setup_apply(proposal, org_id, workspace_id)
        .await?)
}

/// Moves a dot to another workspace of its account.
#[tauri::command]
pub async fn dot_move(
    state: State<'_, AppState>,
    dot_id: String,
    workspace_id: String,
) -> Res<Dot> {
    Ok(state.rt()?.move_dot(&dot_id, &workspace_id).await?)
}

/// What this PC may not do with the dot (change it, run it, answer its approvals), each in
/// the core's words; null is allowed. The editor's and approval cards' buttons follow it.
#[tauri::command]
pub async fn dot_access(state: State<'_, AppState>, dot_id: String) -> Res<DotAccess> {
    Ok(state.rt()?.dot_access(&dot_id).await?)
}

/// The policy ceiling of the dot: the highest preset this PC's dots may use in its workspace,
/// why each preset or its own policy may not be used, and the text its runs are held with.
#[tauri::command]
pub async fn dot_ceiling(
    state: State<'_, AppState>,
    dot_id: String,
) -> Res<dots_core::accounts::PolicyCeiling> {
    Ok(state.rt()?.dot_ceiling(&dot_id).await?)
}

/// The policy ceiling of a workspace (`orgId` null: Personal) for a dot not yet made, with
/// `policy` judged when given.
#[tauri::command]
pub async fn policy_ceiling(
    state: State<'_, AppState>,
    org_id: Option<String>,
    workspace_id: String,
    policy: Option<dots_core::policy::Policy>,
) -> Res<dots_core::accounts::PolicyCeiling> {
    Ok(state
        .rt()?
        .policy_ceiling(org_id.as_deref(), &workspace_id, policy.as_ref())
        .await?)
}

/// The workspaces of `scope` (`personal`, or an org's id) this PC may see.
#[tauri::command]
pub async fn workspace_list(state: State<'_, AppState>, scope: String) -> Res<Vec<WorkspaceView>> {
    Ok(state.rt()?.workspaces(&scope).await?)
}

/// Adds a workspace to Personal.
#[tauri::command]
pub async fn personal_workspace_add(
    state: State<'_, AppState>,
    name: String,
) -> Res<WorkspaceView> {
    Ok(state.rt()?.personal_workspace_add(&name).await?)
}

/// Renames a Personal workspace.
#[tauri::command]
pub async fn personal_workspace_rename(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> Res<()> {
    Ok(state.rt()?.personal_workspace_rename(&id, &name).await?)
}

/// Deletes a Personal workspace.
#[tauri::command]
pub async fn personal_workspace_delete(state: State<'_, AppState>, id: String) -> Res<()> {
    Ok(state.rt()?.personal_workspace_delete(&id).await?)
}

/// The API keys of the workspaces of `scope` this PC may see; never carries a key's text.
#[tauri::command]
pub async fn api_key_list(state: State<'_, AppState>, scope: String) -> Res<Vec<ApiKeyView>> {
    Ok(state.rt()?.api_keys(&scope).await?)
}

/// Makes an API key in a workspace. The answer carries the key's text, the only time it exists.
#[tauri::command]
pub async fn api_key_create(
    state: State<'_, AppState>,
    scope: String,
    workspace_id: String,
    name: String,
) -> Res<CreatedApiKey> {
    Ok(state
        .rt()?
        .create_api_key(&scope, &workspace_id, &name)
        .await?)
}

/// Revokes an API key.
#[tauri::command]
pub async fn api_key_revoke(state: State<'_, AppState>, id: String) -> Res<ApiKeyView> {
    Ok(state.rt()?.revoke_api_key(&id).await?)
}

/// The address the API answers on; an error when the local server is not running.
#[tauri::command]
pub fn api_base_url(state: State<'_, AppState>) -> Res<String> {
    Ok(state.rt()?.api_base_url()?)
}

/// Where the phone view stands: listening or not, on which addresses, and its certificate's
/// fingerprint (phone view spec section 10).
#[tauri::command]
pub async fn phone_status(phone: State<'_, PhoneHandle>) -> Res<PhoneStatus> {
    Ok(phone.get()?.status().await)
}

/// Starts pairing a phone: the QR code's link with a one-time token, and the short code.
/// `address` is one of the status's addresses; the first when `None`.
#[tauri::command]
pub async fn phone_pair_start(
    phone: State<'_, PhoneHandle>,
    address: Option<String>,
) -> Res<PairingView> {
    Ok(phone.get()?.start_pairing(address.as_deref()).await?)
}

/// Ends the pairing in progress.
#[tauri::command]
pub fn phone_pair_cancel(phone: State<'_, PhoneHandle>) -> Res<()> {
    phone.get()?.cancel_pairing();
    Ok(())
}

/// The paired phones, newest first.
#[tauri::command]
pub async fn phone_devices(phone: State<'_, PhoneHandle>) -> Res<Vec<PhoneDevice>> {
    Ok(phone.get()?.devices().await?)
}

/// Removes a paired phone: its next request is refused.
#[tauri::command]
pub async fn phone_device_remove(phone: State<'_, PhoneHandle>, id: String) -> Res<()> {
    Ok(phone.get()?.remove_device(&id).await?)
}

/// What phones did lately, newest first (the audit trail).
#[tauri::command]
pub async fn phone_actions(phone: State<'_, PhoneHandle>) -> Res<Vec<PhoneAction>> {
    Ok(phone.get()?.actions(20).await?)
}

#[tauri::command]
pub async fn update_dot(state: State<'_, AppState>, id: String, spec: DotSpec) -> Res<Dot> {
    Ok(state.rt()?.update_dot(&id, spec).await?)
}

#[tauri::command]
pub async fn delete_dot(state: State<'_, AppState>, id: String) -> Res<()> {
    Ok(state.rt()?.delete_dot(&id).await?)
}

#[tauri::command]
pub async fn set_dot_enabled(state: State<'_, AppState>, id: String, enabled: bool) -> Res<Dot> {
    Ok(state.rt()?.set_dot_enabled(&id, enabled).await?)
}

#[tauri::command]
pub async fn regenerate_webhook_token(state: State<'_, AppState>, id: String) -> Res<String> {
    Ok(state.rt()?.regenerate_webhook_token(&id).await?)
}

#[tauri::command]
pub async fn webhook_url(state: State<'_, AppState>, id: String) -> Res<String> {
    let rt = state.rt()?;
    let dot = rt.get_dot(&id).await?;
    Ok(rt.webhook_url(&dot)?)
}

#[tauri::command]
pub fn preview_schedule(schedule: Schedule, count: usize) -> Res<Vec<String>> {
    Ok(Runtime::preview_schedule(&schedule, count)?)
}

/// The rules of a policy preset, for the editor's preset picker.
#[tauri::command]
pub fn policy_preset(preset: Preset) -> Policy {
    Policy::preset(preset)
}

/// What the company's Claude Code managed settings say, read fresh each time.
#[tauri::command]
pub fn managed_policy() -> dots_core::managed_policy::ManagedPolicy {
    dots_core::managed_policy::read()
}

/// The company's managed settings, and where `policy` (of a dot run by `engine`) would skip
/// an ask or a refusal they keep.
#[tauri::command]
pub fn managed_policy_check(
    engine: dots_core::model::EngineKind,
    policy: Policy,
) -> dots_core::managed_policy::ManagedCheck {
    dots_core::managed_policy::check(&dots_core::managed_policy::system_dir(), engine, &policy)
}

/// For each rule pattern, whether it names or covers a private folder (approval guards spec
/// section 4): such an allow rule never allows without asking, and the editor says so.
#[tauri::command]
pub fn rules_touch_private(patterns: Vec<String>) -> Vec<bool> {
    patterns
        .iter()
        .map(|p| dots_core::policy::pattern_touches_private(p))
        .collect()
}

/// A dot with the core's defaults and nothing filled in, for the "New dot" form. Its model is
/// the default model of Settings (model switcher spec section 2.2).
#[tauri::command]
pub async fn new_dot_spec(state: State<'_, AppState>) -> Res<DotSpec> {
    Ok(state.rt()?.new_dot_spec("", "", "").await)
}

/// The models a dot of `engine` can pick: the Claude list, or what the local `endpoint` lists
/// (model switcher spec section 2.1). The error says why an endpoint's list could not be read.
#[tauri::command]
pub async fn list_models(
    engine: EngineKind,
    endpoint: Option<String>,
) -> Res<Vec<dots_core::models::ModelOption>> {
    Ok(dots_core::models::list_models(engine, endpoint.as_deref()).await?)
}

#[tauri::command]
pub async fn test_endpoint(
    state: State<'_, AppState>,
    endpoint: String,
    model: String,
) -> Res<String> {
    Ok(state.rt()?.test_endpoint(&endpoint, &model).await?)
}

#[tauri::command]
pub async fn run_now(state: State<'_, AppState>, dot_id: String) -> Res<Run> {
    Ok(state.rt()?.run_now(&dot_id).await?)
}

/// A chat message, with the staged files it carries (attachments spec section 5).
#[tauri::command]
pub async fn chat(
    state: State<'_, AppState>,
    dot_id: String,
    message: String,
    parent_run_id: Option<String>,
    attachment_ids: Option<Vec<String>>,
) -> Res<Run> {
    Ok(state
        .rt()?
        .chat_with_files(
            &dot_id,
            &message,
            parent_run_id.as_deref(),
            &attachment_ids.unwrap_or_default(),
        )
        .await?)
}

/// "Ask the dot to fix this": sends the concerns of the run's result check to the dot as the
/// next message of its conversation (result check spec section 4).
#[tauri::command]
pub async fn result_check_fix(state: State<'_, AppState>, run_id: String) -> Res<Run> {
    Ok(state.rt()?.ask_to_fix(&run_id).await?)
}

/// "Send again": queues a failed chat message once more in its topic.
#[tauri::command]
pub async fn resend_run(state: State<'_, AppState>, run_id: String) -> Res<Run> {
    Ok(state.rt()?.resend(&run_id).await?)
}

/// Stages a picked or dropped file for a chat message to `dot_id` (attachments spec section
/// 4.2). The path is what the person picked or dropped.
#[tauri::command]
pub async fn attachment_add_path(
    state: State<'_, AppState>,
    dot_id: String,
    path: String,
) -> Res<StagedAttachment> {
    Ok(state
        .rt()?
        .add_attachment_path(&dot_id, std::path::Path::new(&path))
        .await?)
}

/// Stages pasted bytes: the raw body is the file, the headers `x-dots-dot` (the dot) and
/// `x-dots-name` (its name, percent-encoded) say what it is.
#[tauri::command]
pub async fn attachment_add_bytes(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Res<StagedAttachment> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err(invalid("expected the file's bytes"));
    };
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .and_then(percent_decode)
            .ok_or_else(|| invalid(&format!("missing the {name} header")))
    };
    let dot_id = header("x-dots-dot")?;
    let name = header("x-dots-name")?;
    Ok(state
        .rt()?
        .add_attachment_bytes(&dot_id, &name, bytes)
        .await?)
}

/// Removes a staged file (its chip's ×, or a chat box that went away unsent).
#[tauri::command]
pub async fn attachment_remove(state: State<'_, AppState>, id: String) -> Res<()> {
    Ok(state.rt()?.remove_attachment(&id).await?)
}

/// The Files panel of the conversation made of the topics `root_run_ids`.
#[tauri::command]
pub async fn conversation_files(
    state: State<'_, AppState>,
    dot_id: String,
    root_run_ids: Vec<String>,
) -> Res<Vec<ConversationFile>> {
    Ok(state
        .rt()?
        .conversation_files(&dot_id, &root_run_ids)
        .await?)
}

/// Opens a file of the Files panel with its default app. The core answers the path from its
/// own list, so the webview cannot open a path of its own, and it opens only documents, images
/// and media.
#[tauri::command]
pub async fn conversation_file_open(
    app: AppHandle,
    state: State<'_, AppState>,
    dot_id: String,
    root_run_ids: Vec<String>,
    path: String,
) -> Res<()> {
    let path = state
        .rt()?
        .conversation_file_target(&dot_id, &root_run_ids, &path, true)
        .await?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| CmdError::internal(format!("could not open {}: {e}", path.display())))
}

/// Shows a file of the Files panel in its folder.
#[tauri::command]
pub async fn conversation_file_reveal(
    app: AppHandle,
    state: State<'_, AppState>,
    dot_id: String,
    root_run_ids: Vec<String>,
    path: String,
) -> Res<()> {
    let path = state
        .rt()?
        .conversation_file_target(&dot_id, &root_run_ids, &path, false)
        .await?;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| CmdError::internal(format!("could not show {}: {e}", path.display())))
}

fn invalid(message: &str) -> CmdError {
    CmdError {
        kind: crate::error::CmdErrorKind::Invalid,
        message: message.to_string(),
    }
}

#[cfg(test)]
mod attachment_tests {
    use super::percent_decode;

    #[test]
    fn names_come_percent_decoded() {
        assert_eq!(
            percent_decode("Pasted%20image.png").as_deref(),
            Some("Pasted image.png")
        );
        assert_eq!(
            percent_decode("r%C3%A9sum%C3%A9.pdf").as_deref(),
            Some("résumé.pdf")
        );
        assert_eq!(percent_decode("plain").as_deref(), Some("plain"));
        assert_eq!(percent_decode("bad%2"), None);
        assert_eq!(percent_decode("bad%zz"), None);
        assert_eq!(percent_decode("%FF"), None);
    }
}

/// `%XX` escapes decoded, as UTF-8; `None` for a bad escape or text that is not UTF-8.
pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[tauri::command]
pub async fn cancel_run(state: State<'_, AppState>, run_id: String) -> Res<Run> {
    Ok(state.rt()?.cancel_run(&run_id).await?)
}

/// "Keep waiting" on a run that has gone quiet: restarts its quiet clock.
#[tauri::command]
pub async fn keep_waiting(state: State<'_, AppState>, run_id: String) -> Res<()> {
    Ok(state.rt()?.keep_waiting(&run_id).await?)
}

/// Send again a chat message that did not get there.
#[tauri::command]
pub async fn retry_delivery(state: State<'_, AppState>, run_id: String) -> Res<Run> {
    Ok(state.rt()?.retry_delivery(&run_id).await?)
}

/// Give up on a chat message that did not get there.
#[tauri::command]
pub async fn discard_delivery(state: State<'_, AppState>, run_id: String) -> Res<Run> {
    Ok(state.rt()?.discard_delivery(&run_id).await?)
}

/// Today's sends to `dot_id`, whatever started them (a resume continues a send and is left
/// out): sent, delivered and not delivered.
#[tauri::command]
pub async fn delivery_today(state: State<'_, AppState>, dot_id: String) -> Res<DeliveryCounts> {
    Ok(state.rt()?.delivery_today(&dot_id).await?)
}

/// Schedules `text` to `dot_id` at `due_at` (RFC 3339), in the topic of `root_run_id` or as a
/// new topic (send later spec section 4.4), with the staged files `attachment_ids`.
#[tauri::command]
pub async fn schedule_message(
    state: State<'_, AppState>,
    dot_id: String,
    text: String,
    root_run_id: Option<String>,
    due_at: String,
    attachment_ids: Option<Vec<String>>,
) -> Res<ScheduledMessage> {
    Ok(state
        .rt()?
        .schedule_message_with_files(
            &dot_id,
            &text,
            root_run_id.as_deref(),
            &due_at,
            &attachment_ids.unwrap_or_default(),
        )
        .await?)
}

/// The dot's pending scheduled messages, in due order.
#[tauri::command]
pub async fn scheduled_messages(
    state: State<'_, AppState>,
    dot_id: String,
) -> Res<Vec<ScheduledMessage>> {
    Ok(state.rt()?.scheduled_messages(&dot_id).await?)
}

/// **Send now** on a scheduled message.
#[tauri::command]
pub async fn send_scheduled_now(state: State<'_, AppState>, id: String) -> Res<ScheduledMessage> {
    Ok(state.rt()?.send_scheduled_now(&id).await?)
}

/// **Edit** of a scheduled message: its text and time.
#[tauri::command]
pub async fn edit_scheduled_message(
    state: State<'_, AppState>,
    id: String,
    text: String,
    due_at: String,
) -> Res<ScheduledMessage> {
    Ok(state
        .rt()?
        .edit_scheduled_message(&id, &text, &due_at)
        .await?)
}

/// **Cancel** of a scheduled message.
#[tauri::command]
pub async fn cancel_scheduled_message(
    state: State<'_, AppState>,
    id: String,
) -> Res<ScheduledMessage> {
    Ok(state.rt()?.cancel_scheduled_message(&id).await?)
}

#[tauri::command]
pub async fn list_runs(
    state: State<'_, AppState>,
    dot_id: Option<String>,
    limit: i64,
) -> Res<Vec<Run>> {
    Ok(state.rt()?.list_runs(dot_id.as_deref(), limit).await?)
}

/// The slots of `dot_id`'s schedule that were skipped because the dot was busy, newest first.
#[tauri::command]
pub async fn schedule_skips(
    state: State<'_, AppState>,
    dot_id: String,
    limit: Option<u32>,
) -> Res<Vec<ScheduleSkip>> {
    Ok(state.rt()?.schedule_skips(&dot_id, limit).await?)
}

#[tauri::command]
pub async fn get_run(state: State<'_, AppState>, id: String) -> Res<Run> {
    Ok(state.rt()?.get_run(&id).await?)
}

/// The rows of `dot_id`'s topics: their titles and archive marks (topic tools spec section 5).
#[tauri::command]
pub async fn list_topics(state: State<'_, AppState>, dot_id: String) -> Res<Vec<TopicInfo>> {
    Ok(state.rt()?.list_topics(&dot_id).await?)
}

/// Names the topic whose root is `root_run_id`; `None` or blank clears the name.
#[tauri::command]
pub async fn rename_topic(
    state: State<'_, AppState>,
    root_run_id: String,
    title: Option<String>,
) -> Res<TopicInfo> {
    Ok(state
        .rt()?
        .rename_topic(&root_run_id, title.as_deref())
        .await?)
}

/// Archives or unarchives the topic whose root is `root_run_id`.
#[tauri::command]
pub async fn set_topic_archived(
    state: State<'_, AppState>,
    root_run_id: String,
    archived: bool,
) -> Res<TopicInfo> {
    Ok(state
        .rt()?
        .set_topic_archived(&root_run_id, archived)
        .await?)
}

/// Moves the run and its replies to the topic `to_root_run_id`, or to a new topic; returns the
/// root of the topic the run is now in.
#[tauri::command]
pub async fn move_run(
    state: State<'_, AppState>,
    run_id: String,
    to_root_run_id: Option<String>,
) -> Res<String> {
    Ok(state
        .rt()?
        .move_run(&run_id, to_root_run_id.as_deref())
        .await?)
}

/// Merges the topic `from_root_run_id` into the topic `into_root_run_id` of the same dot.
#[tauri::command]
pub async fn merge_topics(
    state: State<'_, AppState>,
    from_root_run_id: String,
    into_root_run_id: String,
) -> Res<()> {
    Ok(state
        .rt()?
        .merge_topics(&from_root_run_id, &into_root_run_id)
        .await?)
}

#[tauri::command]
pub async fn run_thread(state: State<'_, AppState>, run_id: String) -> Res<Vec<Run>> {
    Ok(state.rt()?.run_thread(&run_id).await?)
}

#[tauri::command]
pub async fn list_run_events(
    state: State<'_, AppState>,
    run_id: String,
    after_seq: i64,
) -> Res<Vec<RunEventRecord>> {
    Ok(state.rt()?.list_run_events(&run_id, after_seq).await?)
}

#[tauri::command]
pub async fn approvals_for_run(state: State<'_, AppState>, run_id: String) -> Res<Vec<Approval>> {
    Ok(state.rt()?.approvals_for_run(&run_id).await?)
}

#[tauri::command]
pub async fn decide_approval(
    state: State<'_, AppState>,
    id: String,
    approved: bool,
    note: Option<String>,
    allow_rule: Option<String>,
) -> Res<Approval> {
    Ok(state
        .rt()?
        .decide_approval(&id, approved, note, allow_rule)
        .await?)
}

#[tauri::command]
pub async fn approval_rule_candidates(
    state: State<'_, AppState>,
    id: String,
) -> Res<Vec<RuleCandidate>> {
    Ok(state.rt()?.approval_rule_candidates(&id).await?)
}

/// True when the call touches a private folder: it always asks, and no rule can be saved with
/// its approval (approval guards spec section 3.3).
#[tauri::command]
pub async fn approval_touches_private(state: State<'_, AppState>, id: String) -> Res<bool> {
    Ok(state.rt()?.approval_touches_private(&id).await?)
}

/// What the send-and-delete guard finds in the call (it sends or deletes, and how), and
/// whether the dot's "Always ask before sending or deleting" is on; null when the call
/// neither sends nor deletes as far as Dots can tell.
#[tauri::command]
pub async fn approval_guard(
    state: State<'_, AppState>,
    id: String,
) -> Res<Option<dots_core::policy::ApprovalGuard>> {
    Ok(state.rt()?.approval_guard(&id).await?)
}

/// What the guardrails of the dot's workspace find in the call of this approval: what it hits,
/// and whether this PC needs an Admin to approve it. Null when it hits none.
#[tauri::command]
pub async fn approval_guardrail(
    state: State<'_, AppState>,
    id: String,
) -> Res<Option<dots_core::accounts::ApprovalGuardrail>> {
    Ok(state.rt()?.approval_guardrail(&id).await?)
}

#[tauri::command]
pub async fn decide_run_approvals(
    state: State<'_, AppState>,
    run_id: String,
    ids: Vec<String>,
    approved: bool,
    note: Option<String>,
) -> Res<Vec<Approval>> {
    Ok(state
        .rt()?
        .decide_run_approvals(&run_id, Some(&ids), approved, note)
        .await?)
}

#[tauri::command]
pub async fn inbox(state: State<'_, AppState>) -> Res<Inbox> {
    Ok(state.rt()?.inbox().await?)
}

#[tauri::command]
pub async fn inbox_count(state: State<'_, AppState>) -> Res<usize> {
    Ok(state.rt()?.inbox_count().await?)
}

/// Hides Inbox items until `until`, an RFC 3339 time (snooze and done spec section 5).
#[tauri::command]
pub async fn inbox_snooze(
    state: State<'_, AppState>,
    items: Vec<InboxKey>,
    until: String,
) -> Res<()> {
    let until = chrono::DateTime::parse_from_rfc3339(&until)
        .map_err(|_| dots_core::Error::Invalid("Pick a time in the future.".into()))?
        .with_timezone(&chrono::Utc);
    Ok(state.rt()?.inbox_snooze(&items, until).await?)
}

/// **Unsnooze**: puts a snoozed item back.
#[tauri::command]
pub async fn inbox_unsnooze(state: State<'_, AppState>, item: InboxKey) -> Res<()> {
    Ok(state.rt()?.inbox_unsnooze(&item).await?)
}

/// Marks an Inbox item done (not an approval).
#[tauri::command]
pub async fn inbox_done(state: State<'_, AppState>, item: InboxKey) -> Res<()> {
    Ok(state.rt()?.inbox_done(&item).await?)
}

/// **Undo** on a done item.
#[tauri::command]
pub async fn inbox_undo_done(state: State<'_, AppState>, item: InboxKey) -> Res<()> {
    Ok(state.rt()?.inbox_undo_done(&item).await?)
}

/// Clears the "Needs attention" of the dot's schedule.
#[tauri::command]
pub async fn dismiss_schedule_attention(state: State<'_, AppState>, dot_id: String) -> Res<()> {
    Ok(state.rt()?.dismiss_schedule_attention(&dot_id).await?)
}

#[tauri::command]
pub async fn worktree_diff(state: State<'_, AppState>, run_id: String) -> Res<WorktreeDiff> {
    Ok(state.rt()?.worktree_diff(&run_id).await?)
}

#[tauri::command]
pub async fn discard_worktree(state: State<'_, AppState>, run_id: String) -> Res<Run> {
    Ok(state.rt()?.discard_worktree(&run_id).await?)
}

/// What a folder run changed in its folder (undo spec section 3); `null` for a run with no
/// checkpoint.
#[tauri::command]
pub async fn run_changes(state: State<'_, AppState>, run_id: String) -> Res<Option<RunChanges>> {
    Ok(state.rt()?.run_changes(&run_id).await?)
}

/// Each changed file with what undo (or redo) would do to it now, and the run's diff.
#[tauri::command]
pub async fn run_changes_preview(
    state: State<'_, AppState>,
    run_id: String,
) -> Res<ChangesPreview> {
    Ok(state.rt()?.run_changes_preview(&run_id).await?)
}

/// **Undo these changes**: the run's files as they were before it; files changed since are
/// skipped unless `overwrite`.
#[tauri::command]
pub async fn undo_run(
    state: State<'_, AppState>,
    run_id: String,
    overwrite: bool,
) -> Res<UndoOutcome> {
    Ok(state.rt()?.undo_run(&run_id, overwrite).await?)
}

/// **Redo**: an undone run's files as the run left them.
#[tauri::command]
pub async fn redo_run(
    state: State<'_, AppState>,
    run_id: String,
    overwrite: bool,
) -> Res<UndoOutcome> {
    Ok(state.rt()?.redo_run(&run_id, overwrite).await?)
}

#[tauri::command]
pub async fn mark_reviewed(state: State<'_, AppState>, run_id: String) -> Res<Run> {
    Ok(state.rt()?.mark_reviewed(&run_id).await?)
}

/// Opens the run's folder in Explorer. The path comes from the run record, never the UI.
#[tauri::command]
pub async fn open_run_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    run_id: String,
) -> Res<()> {
    let path = state.rt()?.run_folder(&run_id).await?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| CmdError::internal(format!("could not open {}: {e}", path.display())))
}

/// One folder of a sol's folder, for the Code screen's tree. `dir` is relative to the sol's
/// folder ("" is the folder itself); the folder comes from the sol's record, never the UI.
#[tauri::command]
pub async fn code_list(
    state: State<'_, AppState>,
    dot_id: String,
    dir: String,
) -> Res<CodeListing> {
    Ok(state.rt()?.code_list(&dot_id, &dir).await?)
}

/// One file of a sol's folder as text, or why the Code screen does not open it.
#[tauri::command]
pub async fn code_read(state: State<'_, AppState>, dot_id: String, path: String) -> Res<CodeFile> {
    Ok(state.rt()?.code_read(&dot_id, &path).await?)
}

/// Saves one file of a sol's folder. `stamp` is what the read (or the last save) answered: a
/// file changed on disk since answers `conflict` and is left as it is; null overwrites.
#[tauri::command]
pub async fn code_write(
    state: State<'_, AppState>,
    dot_id: String,
    path: String,
    text: String,
    stamp: Option<String>,
) -> Res<CodeSaved> {
    Ok(state.rt()?.code_write(&dot_id, &path, text, stamp).await?)
}

/// One file a run changed, as it was before the run and as the run left it, for the Code
/// screen. `path` is one of the paths the run's diff lists.
#[tauri::command]
pub async fn run_file_sides(
    state: State<'_, AppState>,
    run_id: String,
    path: String,
) -> Res<FileSides> {
    Ok(state.rt()?.run_file_sides(&run_id, &path).await?)
}

/// The lines of a sol's files that hold `query`, for the Code screen's search.
#[tauri::command]
pub async fn code_search(
    state: State<'_, AppState>,
    dot_id: String,
    query: String,
    case_sensitive: bool,
) -> Res<SearchResults> {
    Ok(state
        .rt()?
        .code_search(&dot_id, &query, case_sensitive)
        .await?)
}

/// What git says changed in a sol's folder, for the marks in the Code screen's tree.
#[tauri::command]
pub async fn code_status(state: State<'_, AppState>, dot_id: String) -> Res<CodeStatus> {
    Ok(state.rt()?.code_status(&dot_id).await?)
}

/// Makes an empty file (or, with `dir`, a folder) in a sol's folder. Nothing is written over.
#[tauri::command]
pub async fn code_create(
    state: State<'_, AppState>,
    dot_id: String,
    path: String,
    dir: bool,
) -> Res<()> {
    Ok(state.rt()?.code_create(&dot_id, &path, dir).await?)
}

/// Renames or moves a file or folder inside a sol's folder. Nothing is written over.
#[tauri::command]
pub async fn code_rename(
    state: State<'_, AppState>,
    dot_id: String,
    from: String,
    to: String,
) -> Res<()> {
    Ok(state.rt()?.code_rename(&dot_id, &from, &to).await?)
}

/// The question before a delete on the Code screen: what goes, and that it is gone for good.
pub fn code_delete_question(root: &std::path::Path, path: &str, doomed: &Doomed) -> String {
    let what = match (doomed.dir, doomed.files) {
        (false, _) => "this file".to_string(),
        (true, 0) => "this empty folder".to_string(),
        (true, 1) => "this folder and the file in it".to_string(),
        (true, n) if n >= 1000 => "this folder and the more than 999 files in it".to_string(),
        (true, n) => format!("this folder and the {n} files in it"),
    };
    format!(
        "Sage will delete {what} for good:\n\n{}\n\nIt does not go to the Recycle Bin or the Trash.",
        root.join(path).display()
    )
}

/// The title of the question before a delete on the Code screen.
pub const CODE_DELETE_TITLE: &str = "Delete for good?";

/// Deletes a file or a folder of a sol's folder for good. It cannot be undone, so it is asked
/// about in a native dialog first, and a refusal answers `cancelled` with nothing deleted.
#[tauri::command]
pub async fn code_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    dot_id: String,
    path: String,
) -> Res<()> {
    let rt = state.rt()?;
    let (root, doomed) = rt.code_doomed(&dot_id, &path).await?;
    let question = code_delete_question(&root, &path, &doomed);
    if !confirm::ask(&app, CODE_DELETE_TITLE, question).await {
        return Err(CmdError::cancelled("nothing was deleted"));
    }
    Ok(rt.code_delete(&dot_id, &path).await?)
}

/// The language servers the Code screen can use, each with whether its program is on this PC.
#[tauri::command]
pub async fn lsp_servers() -> Res<Vec<ServerInfo>> {
    tokio::task::spawn_blocking(code_lsp::servers)
        .await
        .map_err(|e| CmdError::internal(format!("looking for language servers failed: {e}")))
}

/// The event every language server's messages and end are sent as; the payload is an
/// `LspEvent`.
pub const LSP_EVENT: &str = "lsp";
/// The title of the question before a language server's first start in a folder.
pub const LSP_TITLE: &str = "Start a language server?";

/// The question before a language server's first start in a folder.
pub fn lsp_question(name: &str, program: &std::path::Path, dir: &std::path::Path) -> String {
    format!(
        "Sage will run {name} in this folder:\n\n{}\n\nThe program:\n\n{}\n\n\
         It reads the project to give completions and show problems, and may build or run \
         parts of it. Allow this only for a project you trust.",
        dir.display(),
        program.display()
    )
}

/// Starts the language server `server` (one of `lsp_servers`) in a sol's folder and answers
/// its session id; its messages, and its end, come as `lsp` events. The program is the one
/// found on this PC for that server, and the folder is the sol's: neither is the webview's to
/// choose. A language server may build or run parts of the project, so the first start of a
/// server in a folder since the app started is asked about in a native dialog, and a refusal
/// answers `cancelled` with nothing started.
#[tauri::command]
pub async fn lsp_start(
    app: AppHandle,
    state: State<'_, AppState>,
    servers: State<'_, LspServers>,
    dot_id: String,
    server: String,
) -> Res<String> {
    let dot = state.rt()?.get_dot(&dot_id).await?;
    let dir = std::path::PathBuf::from(dot.spec.workdir.trim());
    if dir.as_os_str().is_empty() || !dir.is_dir() {
        return Err(dots_core::Error::NotFound(format!(
            "folder {} no longer exists",
            dir.display()
        ))
        .into());
    }
    let (program, kind) = LspServers::program(&server)?;
    if !servers.is_allowed(&dir, kind.id) {
        let question = lsp_question(kind.name, &program, &dir);
        if !confirm::ask(&app, LSP_TITLE, question).await {
            return Err(CmdError::cancelled("no language server was started"));
        }
        servers.allow(&dir, kind.id);
    }
    let events = app.clone();
    Ok(servers.start_with(&program, kind.args, &dir, move |event| {
        let _ = events.emit(LSP_EVENT, &event);
    })?)
}

/// Sends one message of the Language Server Protocol (the JSON alone) to a language server.
#[tauri::command]
pub fn lsp_send(servers: State<'_, LspServers>, id: String, message: String) -> Res<()> {
    Ok(servers.send(&id, &message)?)
}

/// Ends a language server. One that has ended already is not an error.
#[tauri::command]
pub fn lsp_stop(servers: State<'_, LspServers>, id: String) -> Res<()> {
    servers.stop(&id);
    Ok(())
}

/// Opens a terminal in a sol's folder and answers its id; what the shell prints, and its end,
/// come as `terminal` events. The folder is the sol's, from its record. A terminal runs what is
/// typed into it, so the first one in a folder since the app started is asked about in a native
/// dialog, and a refusal answers `cancelled` with nothing started.
#[tauri::command]
pub async fn terminal_open(
    app: AppHandle,
    state: State<'_, AppState>,
    terminals: State<'_, Terminals>,
    dot_id: String,
    cols: u16,
    rows: u16,
) -> Res<String> {
    let dot = state.rt()?.get_dot(&dot_id).await?;
    let dir = std::path::PathBuf::from(dot.spec.workdir.trim());
    if dir.as_os_str().is_empty() || !dir.is_dir() {
        return Err(dots_core::Error::NotFound(format!(
            "folder {} no longer exists",
            dir.display()
        ))
        .into());
    }
    if !terminals.is_allowed(&dir) {
        if !confirm::ask(&app, terminal::TITLE, terminal::question(&dir)).await {
            return Err(CmdError::cancelled("no terminal was opened"));
        }
        terminals.allow(&dir);
    }
    let events = app.clone();
    terminals.open(&dir, cols, rows, move |event| {
        let _ = events.emit(terminal::TERMINAL_EVENT, &event);
    })
}

/// Writes what the person typed or pasted to a terminal.
#[tauri::command]
pub fn terminal_write(terminals: State<'_, Terminals>, id: String, data: String) -> Res<()> {
    terminals.write(&id, &data)
}

/// Tells a terminal the size the screen shows it at.
#[tauri::command]
pub fn terminal_resize(
    terminals: State<'_, Terminals>,
    id: String,
    cols: u16,
    rows: u16,
) -> Res<()> {
    terminals.resize(&id, cols, rows)
}

/// Ends a terminal's shell. One that is closed already is not an error.
#[tauri::command]
pub fn terminal_close(terminals: State<'_, Terminals>, id: String) -> Res<()> {
    terminals.close(&id);
    Ok(())
}

/// Every connector with its state (connectors spec §6). No value, token or grant is in it.
#[tauri::command]
pub async fn connector_list(state: State<'_, AppState>) -> Res<Vec<ConnectorEntry>> {
    Ok(state.rt()?.connectors().await?)
}

/// Whether this PC has the program a stdio connector needs (Node.js).
#[tauri::command]
pub async fn connector_runtime(id: String) -> Res<RuntimeCheck> {
    let connector = connectors::find(&id)
        .ok_or_else(|| dots_core::Error::NotFound(format!("no connector named {id}")))?;
    Ok(connectors::runtime_check(&connector).await)
}

/// Opens a connector's page in the browser: its instructions (`instructions`), its maker's
/// code or guide (`source`), or where to get the program it needs (`runtime`). The address is
/// the catalog's, so the webview cannot open one of its own.
#[tauri::command]
pub fn connector_open_page(app: AppHandle, id: String, page: String) -> Res<()> {
    let connector = connectors::find(&id)
        .ok_or_else(|| dots_core::Error::NotFound(format!("no connector named {id}")))?;
    let url = match page.as_str() {
        "instructions" => connector.instructions.open_url.clone(),
        "source" => connector.source_url.clone(),
        "runtime" => connector
            .runtime
            .as_ref()
            .map(|r| r.download_url.clone())
            .ok_or_else(|| invalid("this connector needs no program"))?,
        _ => return Err(invalid("unknown page")),
    };
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| CmdError::internal(format!("could not open {url}: {e}")))
}

/// Connects a key connector with `values` (field key to text) and gives it to the Personal
/// dots `dot_ids`. The values are checked first; then the Library's question is asked in a
/// native dialog (`confirm::connector_confirmed`), and a refusal answers `cancelled` with
/// nothing stored or run.
#[tauri::command]
pub async fn connector_connect(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    values: std::collections::BTreeMap<String, String>,
    dot_ids: Vec<String>,
) -> Res<ConnectorEntry> {
    let rt = state.rt()?;
    let (connector, config) = connectors::plan(&id, connectors::AuthKind::Key)?;
    connectors::check_values(&connector, &values)?;
    confirm::connector_confirmed(&rt, &connector, config, |title, message| {
        confirm::ask(&app, title, message)
    })
    .await?;
    Ok(rt.connector_connect(&id, &values, &dot_ids).await?)
}

/// Signs in to a sign-in connector in the system browser and gives it to the Personal dots
/// `dot_ids`, after the Library's question in a native dialog. Ends when the person finishes
/// in the browser, after 5 minutes, or on `connector_sign_in_cancel` (`cancelled`).
#[tauri::command]
pub async fn connector_sign_in(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    dot_ids: Vec<String>,
) -> Res<ConnectorEntry> {
    let rt = state.rt()?;
    let (connector, config) = connectors::plan(&id, connectors::AuthKind::OAuth)?;
    confirm::connector_confirmed(&rt, &connector, config, |title, message| {
        confirm::ask(&app, title, message)
    })
    .await?;
    rt.connector_sign_in(&id, &dot_ids, |url| {
        app.opener().open_url(url, None::<&str>).map_err(|_| {
            dots_core::Error::Other(
                "Could not open your browser. Check your default browser and try again.".into(),
            )
        })
    })
    .await
    .map_err(|error| match error {
        dots_core::Error::Conflict(message) if message == "Sign-in cancelled." => {
            CmdError::cancelled(message)
        }
        other => other.into(),
    })
}

/// Cancels the sign-in to `id` in progress, if any.
#[tauri::command]
pub fn connector_sign_in_cancel(id: String) {
    connectors::cancel_sign_in(&id);
}

/// Gives a connected connector to exactly the Personal dots `dot_ids`.
#[tauri::command]
pub async fn connector_set_dots(
    state: State<'_, AppState>,
    id: String,
    dot_ids: Vec<String>,
) -> Res<ConnectorEntry> {
    Ok(state.rt()?.connector_set_dots(&id, &dot_ids).await?)
}

/// Disconnects a connector: its dots stop using it, its Library server is removed, and its
/// values and sign-in are forgotten.
#[tauri::command]
pub async fn connector_disconnect(state: State<'_, AppState>, id: String) -> Res<ConnectorEntry> {
    Ok(state.rt()?.connector_disconnect(&id).await?)
}

/// Every Library item with its users, catalog and, for a skill or plugin, what its folder holds.
#[tauri::command]
pub async fn library_list(state: State<'_, AppState>) -> Res<Vec<LibraryEntry>> {
    Ok(state.rt()?.library().list().await?)
}

/// `accept`: the fingerprint `library_probe` answered. The tool list the server gives now is
/// accepted only when it has that fingerprint; without it, a server is saved unchecked.
#[tauri::command]
pub async fn library_add(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    config: LibraryConfig,
    accept: Option<String>,
) -> Res<LibraryItem> {
    let rt = state.rt()?;
    confirm::add_confirmed(&rt, &name, config, accept.as_deref(), |message| {
        confirm::ask(&app, confirm::library_title(&message), message)
    })
    .await
}

#[tauri::command]
pub async fn library_update(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    config: LibraryConfig,
) -> Res<LibraryItem> {
    let rt = state.rt()?;
    confirm::update_confirmed(&rt, &id, config, |message| {
        confirm::ask(&app, confirm::library_title(&message), message)
    })
    .await
}

/// Refused with kind `conflict`, naming the dots, while dots use the item and `confirm` is not set.
#[tauri::command]
pub async fn library_remove(state: State<'_, AppState>, id: String, confirm: bool) -> Res<()> {
    Ok(state.rt()?.library().remove(&id, confirm).await?)
}

/// Starts the server, lists its tools and stops it again; nothing is saved. A stdio server needs the
/// person's yes in a native dialog first (`confirm::library_confirmation`), as do `library_add`
/// and `library_update` for a stdio command line or env they do not already hold, for the
/// stdio servers of a new plugin (or a new plugin path) and for plugin hooks switched on; a refusal answers `cancelled` and nothing is started or stored.
#[tauri::command]
pub async fn library_probe(
    app: AppHandle,
    state: State<'_, AppState>,
    config: McpServerConfig,
) -> Res<McpProbe> {
    let rt = state.rt()?;
    confirm::probe_confirmed(&rt, config, |message| {
        confirm::ask(&app, confirm::library_title(&message), message)
    })
    .await
}

/// Checks the server in `scope`, an org id (none for Personal): "Check now" and "Check as". A
/// server whose URL reaches an origin not confirmed in that scope asks in a native dialog first
/// (`confirm::check_confirmed`); a refusal answers `cancelled` and nothing is sent.
#[tauri::command]
pub async fn library_check(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    scope: Option<String>,
) -> Res<McpCatalog> {
    let rt = state.rt()?;
    confirm::check_confirmed(&rt, &id, &confirm::scope_of(scope), |message| {
        confirm::ask(&app, confirm::library_title(&message), message)
    })
    .await
}

/// Confirms, in a native dialog, the origin the http server `server_id` reaches in `scope`, and
/// records it: a run in that scope then starts the server there. Nothing is asked when it is
/// confirmed already; a refusal answers `cancelled`. A plugin's own server takes it too.
#[tauri::command]
pub async fn confirm_origin(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: String,
    scope: Option<String>,
) -> Res<()> {
    let rt = state.rt()?;
    confirm::origin_confirmed(&rt, &server_id, &confirm::scope_of(scope), |message| {
        confirm::ask(&app, confirm::library_title(&message), message)
    })
    .await
}

/// Accepts the list last seen in `scope` (none for Personal). Refused with kind `conflict` when
/// the fingerprint is no longer the one last seen there.
#[tauri::command]
pub async fn library_accept(
    state: State<'_, AppState>,
    id: String,
    fingerprint: String,
    scope: Option<String>,
) -> Res<McpCatalog> {
    Ok(state
        .rt()?
        .library()
        .accept(&id, &confirm::scope_of(scope), &fingerprint)
        .await?)
}

#[tauri::command]
pub async fn library_scan_skills(
    state: State<'_, AppState>,
    path: String,
) -> Res<Vec<ScannedSkill>> {
    Ok(state.rt()?.library().scan_skills(&path).await?)
}

/// Drafts a skill with the `claude` CLI for the Create skill dialog `dialog` (skill creator
/// spec §5): no tools, no MCP servers, none of the person's settings. A draft the same dialog
/// asked for before is cancelled.
#[tauri::command]
pub async fn skill_draft(
    state: State<'_, AppState>,
    dialog: String,
    request: DraftRequest,
) -> Res<String> {
    Ok(state.rt()?.skill_drafts().draft(&dialog, &request).await?)
}

/// Ends the dialog's draft, if one is being written; its `skill_draft` then fails.
#[tauri::command]
pub fn skill_draft_cancel(state: State<'_, AppState>, dialog: String) -> Res<()> {
    state.rt()?.skill_drafts().cancel(&dialog);
    Ok(())
}

/// The name and description a draft would be saved with, or, as `invalid`, what to change.
#[tauri::command]
pub fn skill_check(text: String) -> Res<DraftSummary> {
    Ok(check_draft(&text)?)
}

/// Saves a draft as a new skill in Dots' skills folder and the Library (skill creator spec §6).
#[tauri::command]
pub async fn skill_create(state: State<'_, AppState>, text: String) -> Res<LibraryItem> {
    Ok(state.rt()?.library().create_skill(&text).await?)
}

/// The first documents of a context collection, with their titles and summaries.
#[tauri::command]
pub async fn context_documents(state: State<'_, AppState>, id: String) -> Res<ContextDocuments> {
    Ok(state.rt()?.library().context_documents(&id).await?)
}

#[tauri::command]
pub fn installed_claude_plugins(state: State<'_, AppState>) -> Res<Vec<InstalledPlugin>> {
    Ok(state.rt()?.library().installed_plugins())
}

/// Which of the names Personal has. Never a value.
#[tauri::command]
pub async fn environment_variables(
    state: State<'_, AppState>,
    names: Vec<String>,
) -> Res<Vec<EnvVariable>> {
    Ok(state.rt()?.library().environment_variables(&names).await?)
}

/// The personal variables of the Env tab. A secret's value is never in the answer.
#[tauri::command]
pub async fn env_list(state: State<'_, AppState>) -> Res<Vec<EnvEntry>> {
    Ok(state.rt()?.vault().list().await?)
}

/// Adds a personal variable; a secret's value goes to Credential Manager.
#[tauri::command]
pub async fn env_add(
    state: State<'_, AppState>,
    name: String,
    kind: EntryKind,
    value: String,
) -> Res<EnvEntry> {
    Ok(state.rt()?.vault().add(&name, kind, &value).await?)
}

/// Edits a plain value, or replaces a secret's without showing it.
#[tauri::command]
pub async fn env_set(state: State<'_, AppState>, name: String, value: String) -> Res<EnvEntry> {
    Ok(state.rt()?.vault().set_value(&name, &value).await?)
}

#[tauri::command]
pub async fn env_remove(state: State<'_, AppState>, name: String) -> Res<()> {
    Ok(state.rt()?.vault().remove(&name).await?)
}

/// The names Library servers read that Dots' Windows environment sets and Personal lacks,
/// until the offer is answered. Never a value.
#[tauri::command]
pub async fn env_import_candidates(state: State<'_, AppState>) -> Res<Vec<String>> {
    Ok(state.rt()?.vault().import_candidates().await?)
}

/// Copies the names from Dots' Windows environment into Personal as secrets; answers the offer.
#[tauri::command]
pub async fn env_import(state: State<'_, AppState>, names: Vec<String>) -> Res<Vec<String>> {
    Ok(state.rt()?.vault().import(&names).await?)
}

#[tauri::command]
pub async fn env_import_dismiss(state: State<'_, AppState>) -> Res<()> {
    Ok(state.rt()?.vault().dismiss_import().await?)
}

/// The update backups made before the vault, by file name, until the offer is answered.
#[tauri::command]
pub async fn env_old_backups(state: State<'_, AppState>) -> Res<Vec<String>> {
    Ok(state.rt()?.old_backups().await?)
}

/// Deletes them when `delete`, and answers the offer. Returns the file names that could not be
/// deleted: then the offer stays.
#[tauri::command]
pub async fn env_old_backups_answer(state: State<'_, AppState>, delete: bool) -> Res<Vec<String>> {
    Ok(state.rt()?.answer_old_backups(delete).await?)
}

/// This install's Dots ID, with the name and email the person set (accounts spec §5).
#[tauri::command]
pub async fn identity_get(state: State<'_, AppState>) -> Res<Identity> {
    Ok(state.rt()?.identity().await?)
}

/// Sets the name and email others see for this Dots ID, and answers the identity.
#[tauri::command]
pub async fn profile_set(state: State<'_, AppState>, name: String, email: String) -> Res<Identity> {
    Ok(state.rt()?.set_profile(&name, &email).await?)
}

/// The account and workspace the person works in now.
#[tauri::command]
pub async fn scope_get(state: State<'_, AppState>) -> Res<CurrentScope> {
    Ok(state.rt()?.current_scope().await?)
}

/// Switches to `account` and `workspace`, and answers the scope now current.
#[tauri::command]
pub async fn scope_set(
    state: State<'_, AppState>,
    account: String,
    workspace: String,
) -> Res<CurrentScope> {
    Ok(state.rt()?.set_current_scope(&account, &workspace).await?)
}

/// The orgs joined on this PC, for Settings → Organisations (env vault spec §9). Never a value.
#[tauri::command]
pub async fn org_list(state: State<'_, AppState>) -> Res<Vec<OrgSummary>> {
    Ok(state.rt()?.orgs().summaries().await)
}

/// What the join code `code` (its text, or a `.dotsorg` file's) would join, or change for an
/// org joined already. Nothing is fetched.
#[tauri::command]
pub fn org_preview(state: State<'_, AppState>, code: String) -> Res<JoinPreview> {
    Ok(state.rt()?.preview_org(&code)?)
}

/// This PC's age public key for the SOPS org `org_id`, made on the first call, for the person
/// to send to their admin. Never the private key.
#[tauri::command]
pub async fn org_sops_key(state: State<'_, AppState>, org_id: String) -> Res<String> {
    Ok(state.rt()?.orgs().sops_identity(&org_id).await?)
}

/// Joins the org of `code` with the person's sign-in details `creds` (`SourceCreds`, tagged
/// `kind`), none for a SOPS org whose key is made. Answers the org; the details are never
/// answered or logged.
#[tauri::command]
pub async fn org_join(
    state: State<'_, AppState>,
    code: String,
    creds: Option<serde_json::Value>,
) -> Res<OrgSummary> {
    let creds = creds_of(creds)?;
    Ok(state.rt()?.join_org(&code, creds).await?)
}

/// Replaces the org's settings with those of a new join code, with new sign-in details or the
/// saved ones. A code that brings a new policy key asks in a native dialog first
/// (`confirm::update_org_confirmed`); a refusal answers `cancelled` and nothing changes.
#[tauri::command]
pub async fn org_update(
    app: AppHandle,
    state: State<'_, AppState>,
    org_id: String,
    code: String,
    creds: Option<serde_json::Value>,
) -> Res<OrgSummary> {
    let creds = creds_of(creds)?;
    let rt = state.rt()?;
    confirm::update_org_confirmed(&rt, &org_id, &code, creds, |message| {
        confirm::ask(&app, confirm::KEY_TITLE, message)
    })
    .await
}

/// Fetches the org now (**Refresh**). A failed fetch is not an error: the org's status says it.
#[tauri::command]
pub async fn org_refresh(state: State<'_, AppState>, org_id: String) -> Res<OrgSummary> {
    Ok(state.rt()?.refresh_org(&org_id).await?)
}

/// The org's member list for the Members tab, with its invites and any unpublished draft.
#[tauri::command]
pub async fn member_list(state: State<'_, AppState>, org_id: String) -> Res<MembersView> {
    Ok(state.rt()?.member_list(&org_id).await?)
}

/// Makes a personal invite for `email` with `role`; answers it and the join code to send.
#[tauri::command]
pub async fn invite_create(
    state: State<'_, AppState>,
    org_id: String,
    email: String,
    role: Role,
) -> Res<CreatedInvite> {
    Ok(state.rt()?.invite_create(&org_id, &email, role).await?)
}

/// Revokes an invite made on this PC.
#[tauri::command]
pub async fn invite_revoke(
    state: State<'_, AppState>,
    org_id: String,
    invite_id: String,
) -> Res<()> {
    Ok(state.rt()?.invite_revoke(&org_id, &invite_id).await?)
}

/// What a request `code` from a person's PC asks, checked against the invites and the list.
#[tauri::command]
pub async fn request_inspect(
    state: State<'_, AppState>,
    org_id: String,
    code: String,
) -> Res<RequestPreview> {
    Ok(state.rt()?.request_inspect(&org_id, &code).await?)
}

/// Makes one change to the member list, made against `base_seq`: published, or kept as a
/// draft when the source can't be reached.
#[tauri::command]
pub async fn member_edit(
    state: State<'_, AppState>,
    org_id: String,
    base_seq: u64,
    edit: RosterEdit,
) -> Res<EditOutcome> {
    Ok(state.rt()?.member_edit(&org_id, base_seq, edit).await?)
}

/// The guardrails of a workspace of the org for the Guardrails tab, with what this PC may do
/// to them (guardrails spec §7).
#[tauri::command]
pub async fn workspace_guardrails(
    state: State<'_, AppState>,
    org_id: String,
    workspace_id: String,
) -> Res<dots_core::vault::org::GuardrailsView> {
    Ok(state
        .rt()?
        .workspace_guardrails(&org_id, &workspace_id)
        .await?)
}

/// Sets a workspace's guardrails, or removes them with `null`: signed and published like any
/// member-list edit, or kept as a draft.
#[tauri::command]
pub async fn workspace_guardrails_set(
    state: State<'_, AppState>,
    org_id: String,
    base_seq: u64,
    workspace_id: String,
    guardrails: Option<dots_core::accounts::Guardrails>,
) -> Res<EditOutcome> {
    Ok(state
        .rt()?
        .workspace_guardrails_set(&org_id, base_seq, &workspace_id, guardrails)
        .await?)
}

/// What each role can do: the permission table as the core checks it.
#[tauri::command]
pub async fn role_matrix() -> Res<Vec<dots_core::accounts::RoleRow>> {
    Ok(dots_core::accounts::role_matrix())
}

/// Publishes the org's waiting signed member list again.
#[tauri::command]
pub async fn roster_draft_retry(state: State<'_, AppState>, org_id: String) -> Res<EditOutcome> {
    Ok(state.rt()?.roster_draft_retry(&org_id).await?)
}

/// Drops the org's waiting signed member list.
#[tauri::command]
pub async fn roster_draft_discard(state: State<'_, AppState>, org_id: String) -> Res<()> {
    Ok(state.rt()?.roster_draft_discard(&org_id).await?)
}

/// Makes the request code of a PC that waits to be added, for the person to send to an Admin.
#[tauri::command]
pub async fn org_request_access(state: State<'_, AppState>, org_id: String) -> Res<OrgSummary> {
    Ok(state.rt()?.org_request_access(&org_id).await?)
}

/// Leaves the org (**Remove**): its offline copy, sign-in details and row go; its dots stay,
/// "org removed". The UI confirms first.
#[tauri::command]
pub async fn org_remove(state: State<'_, AppState>, org_id: String) -> Res<()> {
    Ok(state.rt()?.remove_org(&org_id).await?)
}

/// The org's entries for the Env tab: plain ones with their values, secrets by name only.
#[tauri::command]
pub async fn org_entries(state: State<'_, AppState>, org_id: String) -> Res<Vec<OrgEntry>> {
    Ok(state.rt()?.orgs().entries(&org_id).await?)
}

/// The org ids this PC keeps sign-in details for while none such is joined (a SOPS key for a
/// join that never finished); `org_remove` takes them back.
#[tauri::command]
pub fn org_leftover_keys(state: State<'_, AppState>) -> Res<Vec<String>> {
    Ok(state.rt()?.orgs().leftover_keys()?)
}

/// The account's History on this PC and how sending its audit records stands (env vault spec
/// section 10). Never a value.
#[tauri::command]
pub async fn org_audit(state: State<'_, AppState>, org_id: String) -> Res<AuditView> {
    Ok(state.rt()?.org_audit(&org_id).await?)
}

/// Every message that waits for the person and the newest others, newest first; of one dot
/// with `dot_id` (check-ins spec section 10).
#[tauri::command]
pub async fn messages_list(
    state: State<'_, AppState>,
    dot_id: Option<String>,
) -> Res<Vec<Message>> {
    Ok(state
        .rt()?
        .checkins()
        .list_messages(dot_id.as_deref())
        .await?)
}

/// Answers a dot's question: a run continues the question's thread.
#[tauri::command]
pub async fn message_reply(state: State<'_, AppState>, id: String, text: String) -> Res<Run> {
    Ok(state.rt()?.reply(&id, &text).await?)
}

#[tauri::command]
pub async fn message_dismiss(state: State<'_, AppState>, id: String) -> Res<Message> {
    Ok(state.rt()?.checkins().dismiss(&id).await?)
}

#[tauri::command]
pub async fn message_mark_read(state: State<'_, AppState>, id: String) -> Res<Message> {
    Ok(state.rt()?.checkins().mark_read(&id).await?)
}

/// The pending follow-ups, soonest first; of one dot with `dot_id`.
#[tauri::command]
pub async fn follow_ups_list(
    state: State<'_, AppState>,
    dot_id: Option<String>,
) -> Res<Vec<FollowUp>> {
    Ok(state.rt()?.follow_ups().list(dot_id.as_deref()).await?)
}

#[tauri::command]
pub async fn follow_up_cancel(state: State<'_, AppState>, id: String) -> Res<FollowUp> {
    Ok(state.rt()?.follow_ups().cancel(&id).await?)
}

/// "Open the browser" (browser spec section 7): the dot's Edge, for the person to log in ahead
/// of time. It stays open until they close it.
#[tauri::command]
pub async fn browser_open(state: State<'_, AppState>, dot_id: String) -> Res<()> {
    Ok(state.rt()?.browser_open(&dot_id).await?)
}

/// Where Microsoft Edge and Node.js (`npx`) were found, for Settings.
#[tauri::command]
pub async fn browser_status(state: State<'_, AppState>) -> Res<BrowserStatus> {
    Ok(state.rt()?.browser_status().await)
}

/// A screenshot of a run's browser as a `data:` URL: only a file Playwright named in the run's
/// `downloads/` folder (`page-<time>.png`), so the UI cannot read any other file.
#[tauri::command]
pub async fn browser_screenshot(
    state: State<'_, AppState>,
    run_id: String,
    name: String,
) -> Res<String> {
    Ok(state.rt()?.browser_screenshot(&run_id, &name).await?)
}

/// The person looked at the dot's conversation (needs-you spec section 4.1): its `unread` drops
/// to what needs them.
#[tauri::command]
pub async fn mark_dot_seen(state: State<'_, AppState>, dot_id: String) -> Res<()> {
    Ok(state.rt()?.mark_dot_seen(&dot_id).await?)
}

/// The dot whose conversation is open in the focused window, or none: nothing notifies about
/// it, and what it does while viewed is not new.
#[tauri::command]
pub async fn set_viewing(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    dot_id: Option<String>,
) -> Res<()> {
    state.rt()?;
    // Held while the window is really in front (`viewing`): a minimized window is not.
    crate::viewing::report(&app, dot_id);
    Ok(())
}

/// The sum of every dot's `unread`, for the Home link of the rail.
#[tauri::command]
pub async fn unread_total(state: State<'_, AppState>) -> Res<u32> {
    Ok(state.rt()?.unread_total().await?)
}

/// What the dot remembers, pinned first, then newest (dot memory spec section 4).
#[tauri::command]
pub async fn memories_list(state: State<'_, AppState>, dot_id: String) -> Res<Vec<Memory>> {
    Ok(state.rt()?.memories_list(&dot_id).await?)
}

/// The person's memory of the dot, `semantic` unless `kind` says otherwise. Refused, with the
/// core's sentence, when the text is blank, longer than 500 characters (160 for a core
/// memory), a duplicate, past the 200 or a secret.
#[tauri::command]
pub async fn memory_add(
    state: State<'_, AppState>,
    dot_id: String,
    text: String,
    kind: Option<MemoryKind>,
) -> Res<Memory> {
    let kind = kind.unwrap_or(MemoryKind::Semantic);
    Ok(state.rt()?.memory_add_as(&dot_id, &text, kind).await?)
}

/// Changes any memory's text, its pin and/or its kind; the text rules of `memory_add` apply.
#[tauri::command]
pub async fn memory_update(
    state: State<'_, AppState>,
    id: String,
    text: Option<String>,
    pinned: Option<bool>,
    kind: Option<MemoryKind>,
) -> Res<Memory> {
    Ok(state
        .rt()?
        .memory_update_as(&id, text.as_deref(), pinned, kind)
        .await?)
}

/// What the project the dot works in remembers, read from its memory files as they are now
/// (memory spec section 4); null when the dot's folder is missing.
#[tauri::command]
pub async fn project_memories(
    state: State<'_, AppState>,
    dot_id: String,
) -> Res<Option<ProjectMemories>> {
    Ok(state.rt()?.project_memories(&dot_id).await?)
}

/// The person's memory of the project the dot works in, written to a file of its own. The
/// text rules of `memory_add` apply; `files` are paths inside the project.
#[tauri::command]
pub async fn project_memory_add(
    state: State<'_, AppState>,
    dot_id: String,
    text: String,
    kind: Option<MemoryKind>,
    files: Option<Vec<String>>,
) -> Res<Memory> {
    let kind = kind.unwrap_or(MemoryKind::Semantic);
    Ok(state
        .rt()?
        .project_memory_add(&dot_id, &text, kind, &files.unwrap_or_default())
        .await?)
}

/// Changes a memory of the project the dot works in: its text, its pin and/or its kind.
#[tauri::command]
pub async fn project_memory_update(
    state: State<'_, AppState>,
    dot_id: String,
    id: String,
    text: Option<String>,
    pinned: Option<bool>,
    kind: Option<MemoryKind>,
) -> Res<Memory> {
    Ok(state
        .rt()?
        .project_memory_update(&dot_id, &id, text.as_deref(), pinned, kind)
        .await?)
}

#[tauri::command]
pub async fn project_memory_delete(
    state: State<'_, AppState>,
    dot_id: String,
    id: String,
) -> Res<()> {
    Ok(state.rt()?.project_memory_delete(&dot_id, &id).await?)
}

/// Opens the folder the memory files of the dot's project are in, made when missing. The path
/// comes from the core's records, never the UI.
#[tauri::command]
pub async fn open_memory_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    dot_id: String,
) -> Res<()> {
    let path = state.rt()?.project_memory_folder(&dot_id).await?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| CmdError::internal(format!("could not open {}: {e}", path.display())))
}

#[tauri::command]
pub async fn memory_delete(state: State<'_, AppState>, id: String) -> Res<()> {
    Ok(state.rt()?.memory_delete(&id).await?)
}

/// The hits of `query` in the workspace `workspace` of `scope` (`personal` or an org id): what
/// the person and the dots said, memory, goals, topic titles and chat file names, best first
/// (search spec section 3).
#[tauri::command]
pub async fn search(
    state: State<'_, AppState>,
    scope: String,
    workspace: String,
    query: SearchQuery,
) -> Res<Vec<SearchHit>> {
    Ok(state.rt()?.search(&scope, &workspace, &query).await?)
}

/// The goals of the workspace `workspace` of `scope` (`personal` or an org id), and why this
/// PC may not change them (Intents).
#[tauri::command]
pub async fn intents_list(
    state: State<'_, AppState>,
    scope: String,
    workspace: String,
) -> Res<IntentsView> {
    Ok(state.rt()?.intents_list(&scope, &workspace).await?)
}

/// Adds a goal. Refused, with the core's sentence, for a blank or too long text, a date that
/// isn't one, a dot that is gone or in another workspace, or a role that can't change goals.
#[tauri::command]
pub async fn intent_create(
    state: State<'_, AppState>,
    scope: String,
    workspace: String,
    fields: IntentFields,
) -> Res<Intent> {
    Ok(state
        .rt()?
        .intent_create(&scope, &workspace, fields)
        .await?)
}

/// Replaces a goal's text, due date, urgency and dot; the rules of `intent_create` apply.
#[tauri::command]
pub async fn intent_update(
    state: State<'_, AppState>,
    id: String,
    fields: IntentFields,
) -> Res<Intent> {
    Ok(state.rt()?.intent_update(&id, fields).await?)
}

/// Marks a goal done, or open again.
#[tauri::command]
pub async fn intent_set_done(state: State<'_, AppState>, id: String, done: bool) -> Res<Intent> {
    Ok(state.rt()?.intent_set_done(&id, done).await?)
}

#[tauri::command]
pub async fn intent_delete(state: State<'_, AppState>, id: String) -> Res<()> {
    Ok(state.rt()?.intent_delete(&id).await?)
}

/// The installed apps, with the dots that use each and the error that keeps one out of runs
/// (app library spec section 10).
#[tauri::command]
pub async fn apps_list(state: State<'_, AppState>) -> Res<Vec<AppRow>> {
    Ok(state.rt()?.apps().rows().await?)
}

/// A call from the app's screen, as the person (app library spec section 5).
#[tauri::command]
pub async fn app_call(
    state: State<'_, AppState>,
    name: String,
    tool: String,
    input: serde_json::Value,
) -> Res<serde_json::Value> {
    Ok(state.rt()?.apps().screen_call(&name, &tool, input).await?)
}

/// The active version's files: the frame's `ui/` and the Code view.
#[tauri::command]
pub async fn app_files(state: State<'_, AppState>, name: String) -> Res<Vec<AppFile>> {
    Ok(state.rt()?.apps().files(&name).await?)
}

/// The newest logged calls of the app (at most 500), newest first.
#[tauri::command]
pub async fn app_calls(state: State<'_, AppState>, name: String, limit: u32) -> Res<Vec<AppCall>> {
    Ok(state.rt()?.apps().calls(&name, limit).await?)
}

#[tauri::command]
pub async fn app_set_every_dot(
    state: State<'_, AppState>,
    name: String,
    on: bool,
) -> Res<LibraryItem> {
    Ok(state.rt()?.apps().set_every_dot(&name, on).await?)
}

/// "Can start dots" (app library spec section 7): refused for an app that does not ask for it.
#[tauri::command]
pub async fn app_set_can_start_dots(
    state: State<'_, AppState>,
    name: String,
    on: bool,
) -> Res<LibraryItem> {
    Ok(state.rt()?.apps().set_can_start_dots(&name, on).await?)
}

/// Back to the version before, offered while the update after it ran no migrations.
#[tauri::command]
pub async fn app_roll_back(state: State<'_, AppState>, name: String) -> Res<LibraryItem> {
    Ok(state.rt()?.apps().roll_back(&name).await?)
}

/// Removes the app's code, and its data too with `delete_data`; `confirm` is the person's yes
/// to "dots use it".
#[tauri::command]
pub async fn app_remove(
    state: State<'_, AppState>,
    name: String,
    confirm: bool,
    delete_data: bool,
) -> Res<()> {
    Ok(state
        .rt()?
        .apps()
        .remove(&name, confirm, delete_data)
        .await?)
}

/// The apps dots proposed, of one dot or of all, newest first (app library spec section 6.2).
#[tauri::command]
pub async fn app_proposals_list(
    state: State<'_, AppState>,
    dot_id: Option<String>,
) -> Res<Vec<AppProposal>> {
    Ok(state
        .rt()?
        .store()
        .list_app_proposals(dot_id.as_deref())
        .await?)
}

/// A waiting proposal's files, for the card's Code tab.
#[tauri::command]
pub async fn app_proposal_files(state: State<'_, AppState>, id: String) -> Res<Vec<AppFile>> {
    Ok(state.rt()?.apps().proposal_files(&id).await?)
}

/// The Code tab's diff: against the active version for a change, every file for a new app.
#[tauri::command]
pub async fn app_proposal_diff(state: State<'_, AppState>, id: String) -> Res<WorktreeDiff> {
    Ok(state.rt()?.apps().proposal_diff(&id).await?)
}

/// Opens the card's preview: the proposal's code on a database built from its migrations and
/// `sample.sql` (app library spec section 6.2). Returns the preview's id, which its frame's
/// address and calls name.
#[tauri::command]
pub async fn app_preview_open(state: State<'_, AppState>, id: String) -> Res<String> {
    Ok(state.rt()?.apps().preview_open(&id).await?)
}

/// A call from the preview's frame, as the person; no dot can be started from it.
#[tauri::command]
pub async fn app_preview_call(
    state: State<'_, AppState>,
    preview: String,
    tool: String,
    input: serde_json::Value,
) -> Res<serde_json::Value> {
    Ok(state
        .rt()?
        .apps()
        .preview_call(&preview, &tool, input)
        .await?)
}

/// Closes the preview: its changes are gone.
#[tauri::command]
pub async fn app_preview_close(state: State<'_, AppState>, preview: String) -> Res<()> {
    state.rt()?.apps().preview_close(&preview);
    Ok(())
}

/// The data removed apps kept, newest first (app library spec section 10).
#[tauri::command]
pub async fn apps_kept_list(state: State<'_, AppState>) -> Res<Vec<KeptData>> {
    Ok(state.rt()?.apps().kept().await?)
}

/// Deletes data a removed app kept.
#[tauri::command]
pub async fn app_kept_delete(state: State<'_, AppState>, id: String) -> Res<()> {
    Ok(state.rt()?.apps().delete_kept(&id).await?)
}

/// The apps that come with Dots and are not installed, with the kept data each may start on
/// (app library spec section 8, "Install Projects").
#[tauri::command]
pub async fn apps_bundled_offers(state: State<'_, AppState>) -> Res<Vec<BundledOffer>> {
    Ok(state.rt()?.apps().bundled_offers().await?)
}

/// Installs an app that comes with Dots again: on the kept data `kept_id`, or fresh.
#[tauri::command]
pub async fn app_install_bundled(
    state: State<'_, AppState>,
    name: String,
    kept_id: Option<String>,
) -> Res<LibraryItem> {
    Ok(state
        .rt()?
        .apps()
        .install_bundled(&name, kept_id.as_deref())
        .await?)
}

/// The person's answer to the one-time prompt to let the app start dots: "Switch on" or
/// "Not now" (app library spec section 8).
#[tauri::command]
pub async fn app_answer_start_prompt(
    state: State<'_, AppState>,
    name: String,
    on: bool,
) -> Res<LibraryItem> {
    Ok(state.rt()?.apps().answer_start_prompt(&name, on).await?)
}

/// Where the app's screen opens a run it started (`dots.openRun`); refused for any other run.
#[tauri::command]
pub async fn app_run_link(
    state: State<'_, AppState>,
    name: String,
    run_id: String,
) -> Res<RunLink> {
    Ok(state.rt()?.apps().run_link(&name, &run_id).await?)
}

/// A file an app's screen saves (`dots.saveFile`): the person picks where in the Save dialog.
/// False when they cancel; rejects with kind `invalid` for a bad name or data over 20 MB.
#[tauri::command]
pub async fn app_save_file(app: AppHandle, name: String, data: String) -> Res<bool> {
    crate::app_save::save(&app, &name, &data)
}

/// The person's answer on the card: add (or update), ask for changes, or discard.
#[tauri::command]
pub async fn app_proposal_decide(
    state: State<'_, AppState>,
    id: String,
    decision: Decision,
) -> Res<AppProposal> {
    Ok(state.rt()?.decide_app_proposal(&id, decision).await?.0)
}

/// The ask card of a maker's request, waiting or answered (dots-make-dots design section 7.2),
/// built against the maker as it is now. Anyone may read it; the card itself says which answers
/// this PC's role allows. Reading may mark a waiting request gone: `making_updated` says so.
#[tauri::command]
pub async fn make_request_card(state: State<'_, AppState>, id: String) -> Res<MakeRequestCard> {
    Ok(state.rt()?.make_request_card(&id).await?)
}

/// The ask cards of every request that waits for the person, newest first: the Inbox's section
/// (dots-make-dots design section 11). The Inbox's own items are slim; these carry the buttons.
#[tauri::command]
pub async fn make_requests_waiting(state: State<'_, AppState>) -> Res<Vec<MakeRequestCard>> {
    Ok(state.rt()?.waiting_make_requests().await?)
}

/// The person's answer on the ask card: `allow`, `without` or `refuse`. `limit` and `shown` are
/// those of the card the person answered, exactly as it was read: the core refuses an answer
/// (kind `conflict`) when the request would now give something that card did not show. The
/// core checks the rights too: allowing needs the right to change sols, refusing needs none.
#[tauri::command]
pub async fn make_request_decide(
    state: State<'_, AppState>,
    id: String,
    decision: MakeDecision,
    limit: Option<String>,
    shown: Option<String>,
) -> Res<MakeRequest> {
    Ok(state
        .rt()?
        .decide_make_request(&id, decision, limit.as_deref(), shown.as_deref())
        .await?)
}

/// The making cards of the chat topic `root_run_id`, oldest first (dots-make-dots design
/// section 11): made, the ask, working and finished, changed and deleted. Empty for a topic no
/// maker did anything in.
#[tauri::command]
pub async fn making_cards(state: State<'_, AppState>, root_run_id: String) -> Res<Vec<MakingCard>> {
    Ok(state.rt()?.making_cards(&root_run_id).await?)
}

/// The instructions dots proposed, of one dot or of all, newest first (conversational chat
/// spec section 4).
#[tauri::command]
pub async fn instruction_proposals_list(
    state: State<'_, AppState>,
    dot_id: Option<String>,
) -> Res<Vec<dots_core::instructions::InstructionProposal>> {
    Ok(state
        .rt()?
        .store()
        .list_instruction_proposals(dot_id.as_deref())
        .await?)
}

/// The person's answer on the card: approve (save the instructions) or reject.
#[tauri::command]
pub async fn instruction_proposal_decide(
    state: State<'_, AppState>,
    id: String,
    approve: bool,
) -> Res<dots_core::instructions::InstructionProposal> {
    Ok(state
        .rt()?
        .decide_instruction_proposal(&id, approve)
        .await?
        .0)
}

/// The dot's watchers, oldest first (watchers spec section 8).
#[tauri::command]
pub async fn watchers_list(state: State<'_, AppState>, dot_id: String) -> Res<Vec<Watcher>> {
    Ok(state.rt()?.watchers_list(&dot_id).await?)
}

/// Adds a watcher to the dot; the core checks its name and config.
#[tauri::command]
pub async fn watcher_add(
    state: State<'_, AppState>,
    dot_id: String,
    name: String,
    config: WatcherConfig,
    hours: Option<WatchHours>,
) -> Res<Watcher> {
    Ok(state
        .rt()?
        .watcher_add(&dot_id, &name, config, hours)
        .await?)
}

/// Changes a watcher's name and config; a new config starts it again from now.
#[tauri::command]
pub async fn watcher_update(
    state: State<'_, AppState>,
    id: String,
    name: String,
    config: WatcherConfig,
    hours: Option<WatchHours>,
) -> Res<Watcher> {
    Ok(state
        .rt()?
        .watcher_update(&id, &name, config, hours)
        .await?)
}

#[tauri::command]
pub async fn watcher_delete(state: State<'_, AppState>, id: String) -> Res<()> {
    Ok(state.rt()?.watcher_delete(&id).await?)
}

/// The person's pause switch of a watcher.
#[tauri::command]
pub async fn watcher_set_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Res<Watcher> {
    Ok(state.rt()?.watcher_set_enabled(&id, enabled).await?)
}

/// Claude's limit readings and what is held (usage and limits spec section 6).
#[tauri::command]
pub async fn limits_get(state: State<'_, AppState>) -> Res<dots_core::limits::LimitsState> {
    Ok(state.rt()?.limits_get().await?)
}

/// The Usage page's table for the period.
#[tauri::command]
pub async fn usage_summary(
    state: State<'_, AppState>,
    period: dots_core::model::UsagePeriod,
) -> Res<dots_core::model::UsageSummary> {
    Ok(state.rt()?.usage_summary(period).await?)
}

/// The Usage page's All Claude use for the period (usage tab spec section 7).
#[tauri::command]
pub async fn claude_usage(
    state: State<'_, AppState>,
    period: dots_core::model::UsagePeriod,
) -> Res<dots_core::claude_usage::ClaudeUsage> {
    Ok(state.rt()?.claude_usage(period).await?)
}

/// Reads what Claude Code wrote to its transcripts since the last scan.
#[tauri::command]
pub async fn claude_usage_scan(
    state: State<'_, AppState>,
) -> Res<dots_core::claude_usage::ClaudeScan> {
    Ok(state.rt()?.claude_usage_scan().await?)
}

/// **Run anyway**: releases a held background run from the hold.
#[tauri::command]
pub async fn run_release_hold(state: State<'_, AppState>, run_id: String) -> Res<Run> {
    Ok(state.rt()?.run_release_hold(&run_id).await?)
}

/// **Run once anyway**: lets one of the person's own runs start past the spending cap that
/// holds it (spend caps design).
#[tauri::command]
pub async fn run_release_cap(state: State<'_, AppState>, run_id: String) -> Res<Run> {
    Ok(state.rt()?.run_release_cap(&run_id).await?)
}

/// Today's spend against the spending caps (spend caps design).
#[tauri::command]
pub async fn spend_today(state: State<'_, AppState>) -> Res<dots_core::spend::SpendToday> {
    Ok(state.rt()?.spend_today().await?)
}

/// A topic's context meter and its "start fresh?" question (context rules spec).
#[tauri::command]
pub async fn thread_context(
    state: State<'_, AppState>,
    root_run_id: String,
) -> Res<dots_core::context_rules::ThreadContext> {
    Ok(state.rt()?.thread_context(&root_run_id).await?)
}

/// Compact now, Start fresh or Keep going, for a topic's next turn.
#[tauri::command]
pub async fn thread_context_choose(
    state: State<'_, AppState>,
    root_run_id: String,
    choice: dots_core::context_rules::Choice,
) -> Res<dots_core::context_rules::ThreadContext> {
    Ok(state
        .rt()?
        .thread_context_choose(&root_run_id, choice)
        .await?)
}

/// A run's compactions and fresh starts, with its dot's totals.
#[tauri::command]
pub async fn run_context_report(
    state: State<'_, AppState>,
    run_id: String,
) -> Res<dots_core::context_rules::RunContextReport> {
    Ok(state.rt()?.run_context_report(&run_id).await?)
}

/// Resumes a watcher Dots paused (too many runs, or an error).
#[tauri::command]
pub async fn watcher_resume(state: State<'_, AppState>, id: String) -> Res<Watcher> {
    Ok(state.rt()?.watcher_resume(&id).await?)
}

/// Every team with its members and projects (teams spec section 10.1).
#[tauri::command]
pub async fn teams_list(state: State<'_, AppState>) -> Res<Vec<Team>> {
    Ok(state.rt()?.teams().list().await?)
}

#[tauri::command]
pub async fn team_get(state: State<'_, AppState>, id: String) -> Res<Team> {
    Ok(state.rt()?.teams().get(&id).await?)
}

#[tauri::command]
pub async fn team_create(state: State<'_, AppState>, spec: TeamSpec) -> Res<Team> {
    Ok(state.rt()?.teams().create(&spec).await?)
}

/// Its name, description and members; its account and workspace stay as they are.
#[tauri::command]
pub async fn team_update(state: State<'_, AppState>, id: String, spec: TeamSpec) -> Res<Team> {
    Ok(state.rt()?.teams().update(&id, &spec).await?)
}

/// Stops the team's runs in flight, then deletes it with its projects and workflows.
#[tauri::command]
pub async fn team_delete(state: State<'_, AppState>, id: String) -> Res<()> {
    Ok(state.rt()?.workflows().delete_team(&id).await?)
}

/// Adds a project to the team; the core checks that its folder is a git repo.
#[tauri::command]
pub async fn project_add(
    state: State<'_, AppState>,
    team_id: String,
    spec: ProjectSpec,
) -> Res<Project> {
    Ok(state.rt()?.teams().add_project(&team_id, &spec).await?)
}

#[tauri::command]
pub async fn project_update(
    state: State<'_, AppState>,
    id: String,
    spec: ProjectSpec,
) -> Res<Project> {
    Ok(state.rt()?.teams().update_project(&id, &spec).await?)
}

#[tauri::command]
pub async fn project_delete(state: State<'_, AppState>, id: String) -> Res<()> {
    Ok(state.rt()?.teams().delete_project(&id).await?)
}

/// Opens a folder in Explorer: the project `project_id`'s repo, or, with `workflow_run_id` and
/// `branch`, the worktree of a branch that run's deploy listed as ready. The path comes from
/// the core's records, never the UI.
#[tauri::command]
pub async fn open_project_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: Option<String>,
    workflow_run_id: Option<String>,
    branch: Option<String>,
) -> Res<()> {
    let rt = state.rt()?;
    let path = match (project_id, workflow_run_id, branch) {
        (Some(project), None, None) => rt.workflows().project_folder(&project).await?,
        (None, Some(run), Some(branch)) => rt.workflows().branch_folder(&run, &branch).await?,
        _ => {
            return Err(CmdError::from(dots_core::Error::Invalid(
                "name a project, or a workflow run and its branch".into(),
            )))
        }
    };
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| CmdError::internal(format!("could not open {}: {e}", path.display())))
}

/// The team's workflows, by name.
#[tauri::command]
pub async fn workflows_list(state: State<'_, AppState>, team_id: String) -> Res<Vec<Workflow>> {
    Ok(state.rt()?.teams().list_workflows(&team_id).await?)
}

#[tauri::command]
pub async fn workflow_get(state: State<'_, AppState>, id: String) -> Res<Workflow> {
    Ok(state.rt()?.teams().get_workflow(&id).await?)
}

#[tauri::command]
pub async fn workflow_create(
    state: State<'_, AppState>,
    team_id: String,
    spec: WorkflowSpec,
) -> Res<Workflow> {
    Ok(state.rt()?.teams().create_workflow(&team_id, &spec).await?)
}

/// Makes a workflow for the person to finish in the builder: turned off, and kept even while
/// its steps break a rule (one drafted, or started from a template).
#[tauri::command]
pub async fn workflow_create_draft(
    state: State<'_, AppState>,
    team_id: String,
    spec: WorkflowSpec,
) -> Res<Workflow> {
    Ok(state
        .rt()?
        .teams()
        .create_workflow_draft(&team_id, &spec)
        .await?)
}

/// Drafts the workflow `description` asks for, for the team. Nothing is saved.
#[tauri::command]
pub async fn workflow_draft(
    state: State<'_, AppState>,
    dialog: String,
    team_id: String,
    description: String,
) -> Res<dots_core::workflow_draft::WorkflowDraft> {
    Ok(state
        .rt()?
        .workflow_draft(&dialog, &team_id, &description)
        .await?)
}

/// Ends the dialog's workflow draft, if one is being written; its `workflow_draft` then fails.
#[tauri::command]
pub fn workflow_draft_cancel(state: State<'_, AppState>, dialog: String) -> Res<()> {
    state.rt()?.workflow_draft_cancel(&dialog);
    Ok(())
}

/// Writes the workflow to the file `path`, which the person picked.
#[tauri::command]
pub async fn workflow_export(state: State<'_, AppState>, id: String, path: String) -> Res<()> {
    Ok(state
        .rt()?
        .teams()
        .export_workflow(&id, std::path::Path::new(&path))
        .await?)
}

/// Brings the workflow in the file `path`, which the person picked, into the team as a draft.
#[tauri::command]
pub async fn workflow_import(
    state: State<'_, AppState>,
    team_id: String,
    path: String,
) -> Res<Workflow> {
    Ok(state
        .rt()?
        .teams()
        .import_workflow(&team_id, std::path::Path::new(&path))
        .await?)
}

/// Saves the builder's draft; runs in flight keep the definition they started with.
#[tauri::command]
pub async fn workflow_update(
    state: State<'_, AppState>,
    id: String,
    spec: WorkflowSpec,
) -> Res<Workflow> {
    Ok(state.rt()?.teams().update_workflow(&id, &spec).await?)
}

#[tauri::command]
pub async fn workflow_delete(state: State<'_, AppState>, id: String) -> Res<()> {
    Ok(state.rt()?.teams().delete_workflow(&id).await?)
}

/// The builder's live check of its draft: the first refusal a save would give and the step it
/// names, or none (teams spec section 5.8).
#[tauri::command]
pub async fn workflow_check_spec(
    state: State<'_, AppState>,
    team_id: String,
    spec: WorkflowSpec,
) -> Res<Option<WorkflowProblem>> {
    Ok(state.rt()?.teams().check_workflow(&team_id, &spec).await?)
}

/// The workflow's trigger URL; an error while the local server is not running.
#[tauri::command]
pub async fn workflow_webhook_url(state: State<'_, AppState>, id: String) -> Res<String> {
    Ok(state.rt()?.workflow_webhook_url(&id).await?)
}

/// What needs Sage open now: the workflows that start on a schedule or a Telegram message,
/// and the runs that wait for a time.
#[tauri::command]
pub async fn workflows_standing(state: State<'_, AppState>) -> Res<dots_core::workflows::Standing> {
    Ok(state.rt()?.workflows().standing().await?)
}

/// The chats the Telegram bot whose token the Personal variable `token` holds has heard from
/// lately, newest first: what a Telegram trigger's settings offer to listen to.
#[tauri::command]
pub async fn telegram_chats(state: State<'_, AppState>, token: String) -> Res<Vec<SeenChat>> {
    Ok(state.rt()?.workflows().telegram_chats(&token).await?)
}

/// A new webhook token for the workflow, shown this once; the old one stops working.
#[tauri::command]
pub async fn regenerate_workflow_token(state: State<'_, AppState>, id: String) -> Res<String> {
    Ok(state.rt()?.teams().regenerate_workflow_token(&id).await?)
}

/// The workflow runs `filter` picks (team, workflow, statuses, limit), newest first.
#[tauri::command]
pub async fn workflow_runs_list(
    state: State<'_, AppState>,
    filter: WorkflowRunFilter,
) -> Res<Vec<WorkflowRun>> {
    Ok(state.rt()?.workflows().list(&filter).await?)
}

/// The workflow runs the chat runs `run_ids` started, oldest first: a chat's cards.
#[tauri::command]
pub async fn workflow_runs_for_origins(
    state: State<'_, AppState>,
    run_ids: Vec<String>,
) -> Res<Vec<WorkflowRun>> {
    Ok(state.rt()?.workflows().for_origins(&run_ids).await?)
}

#[tauri::command]
pub async fn workflow_run_get(state: State<'_, AppState>, id: String) -> Res<WorkflowRun> {
    Ok(state.rt()?.workflows().get(&id).await?)
}

/// The dot runs of the workflow run's step runs, oldest first: the run page's links to them.
#[tauri::command]
pub async fn workflow_run_dot_runs(state: State<'_, AppState>, id: String) -> Res<Vec<StepDotRun>> {
    Ok(state.rt()?.workflows().dot_runs(&id).await?)
}

/// "Run now" (or "Test run" with `test`: its deploys push nothing): the person's task on one
/// of the team's projects.
#[tauri::command]
pub async fn workflow_run_start(
    state: State<'_, AppState>,
    workflow_id: String,
    project_id: Option<String>,
    task: String,
    inputs: Option<std::collections::BTreeMap<String, String>>,
    test: bool,
) -> Res<WorkflowRun> {
    Ok(state
        .rt()?
        .workflows()
        .start(StartRequest {
            workflow_id,
            project_id,
            inputs: inputs.unwrap_or_default(),
            task,
            trigger: WorkflowTrigger::Manual,
            origin_run_id: None,
            test,
        })
        .await?)
}

/// What the check the workflow run waits on shows: its summary and each branch at its tip.
#[tauri::command]
pub async fn workflow_check(state: State<'_, AppState>, id: String) -> Res<CheckView> {
    Ok(state.rt()?.workflows().check(&id).await?)
}

/// A branch's committed work from the project's default branch, for a branch the run shows.
#[tauri::command]
pub async fn workflow_branch_diff(
    state: State<'_, AppState>,
    id: String,
    branch: String,
    commit: String,
) -> Res<WorktreeDiff> {
    Ok(state
        .rt()?
        .workflows()
        .branch_diff(&id, &branch, &commit)
        .await?)
}

/// Approves the check's step run `step_run_id` with the tips the page showed; refused when the
/// run waits on another check or the tips changed since.
#[tauri::command]
pub async fn workflow_approve(
    state: State<'_, AppState>,
    id: String,
    note: Option<String>,
    step_run_id: String,
    tips: Vec<CheckTip>,
    edits: Option<std::collections::BTreeMap<String, String>>,
) -> Res<WorkflowRun> {
    // `edits`: what the person changed in the outputs the check showed.
    Ok(state
        .rt()?
        .workflows()
        .approve_check_edited(
            &id,
            note.as_deref(),
            &step_run_id,
            &tips,
            &edits.unwrap_or_default(),
        )
        .await?)
}

/// Sends the work of the check's step run `step_run_id` back, with the person's note; refused
/// when the run waits on another check.
#[tauri::command]
pub async fn workflow_send_back(
    state: State<'_, AppState>,
    id: String,
    note: String,
    step_run_id: String,
) -> Res<WorkflowRun> {
    Ok(state
        .rt()?
        .workflows()
        .send_back_check(&id, &note, &step_run_id)
        .await?)
}

/// Raises each limit the waiting run reached by its default amount, once.
#[tauri::command]
pub async fn workflow_add_budget(state: State<'_, AppState>, id: String) -> Res<WorkflowRun> {
    Ok(state.rt()?.workflows().add_budget(&id).await?)
}

/// Lets the send-back held at the cap go on: one more.
#[tauri::command]
pub async fn workflow_allow_send_back(state: State<'_, AppState>, id: String) -> Res<WorkflowRun> {
    Ok(state.rt()?.workflows().allow_send_back(&id).await?)
}

/// Runs the failed step the workflow run waits on again.
#[tauri::command]
pub async fn workflow_retry_step(state: State<'_, AppState>, id: String) -> Res<WorkflowRun> {
    Ok(state.rt()?.workflows().retry_step(&id).await?)
}

/// Stops the workflow run and its dot runs.
#[tauri::command]
pub async fn workflow_stop(state: State<'_, AppState>, id: String) -> Res<WorkflowRun> {
    Ok(state.rt()?.workflows().stop(&id).await?)
}

/// The sign-in details a command was given, read as `SourceCreds`. The words of a failure name
/// no part of them: serde's messages can quote the text they fail on.
fn creds_of(creds: Option<serde_json::Value>) -> Res<Option<SourceCreds>> {
    creds
        .map(|value| {
            serde_json::from_value(value).map_err(|_| {
                CmdError::from(dots_core::Error::Invalid(
                    "these sign-in details are not ones Sage reads: give a token, a username \
                     and password, a machine identity's client id and secret, or an age key"
                        .into(),
                ))
            })
        })
        .transpose()
}

/// The state of the dot's project graph (project graph spec section 10).
#[tauri::command]
pub async fn graph_status(
    state: State<'_, AppState>,
    dot_id: String,
) -> Res<dots_core::graph::GraphStatus> {
    Ok(state.rt()?.graph_status(&dot_id).await?)
}

/// What the Graph screen draws: the whole graph, the community `community`, or one node per
/// community when the graph is large.
#[tauri::command]
pub async fn graph_view(
    state: State<'_, AppState>,
    dot_id: String,
    community: Option<u32>,
) -> Res<dots_core::graph::GraphView> {
    Ok(state.rt()?.graph_view(&dot_id, community).await?)
}

/// One node of the graph and its neighbours, for the side panel.
#[tauri::command]
pub async fn graph_node(
    state: State<'_, AppState>,
    dot_id: String,
    id: String,
) -> Res<dots_core::graph::NodeDetail> {
    Ok(state.rt()?.graph_node(&dot_id, &id).await?)
}

/// The graph's nodes whose name or path matches `query`.
#[tauri::command]
pub async fn graph_search(
    state: State<'_, AppState>,
    dot_id: String,
    query: String,
) -> Res<Vec<dots_core::graph::ViewNode>> {
    Ok(state.rt()?.graph_search(&dot_id, &query).await?)
}

/// Builds the dot's project graph again, in the background; progress comes as events.
#[tauri::command]
pub async fn graph_rebuild(
    state: State<'_, AppState>,
    dot_id: String,
) -> Res<dots_core::graph::GraphStatus> {
    Ok(state.rt()?.graph_rebuild(&dot_id).await?)
}

/// Writes graphify's `graph.json` into the project and shows it in its folder.
#[tauri::command]
pub async fn graph_export(
    app: AppHandle,
    state: State<'_, AppState>,
    dot_id: String,
) -> Res<String> {
    let path = state.rt()?.graph_export(&dot_id).await?;
    let _ = app.opener().reveal_item_in_dir(&path);
    Ok(path.to_string_lossy().into_owned())
}

/// Shows a node's file in its folder. The core answers the path from the graph, inside the
/// project, so the webview cannot name a path of its own.
#[tauri::command]
pub async fn graph_reveal(
    app: AppHandle,
    state: State<'_, AppState>,
    dot_id: String,
    id: String,
) -> Res<()> {
    let path = state.rt()?.graph_file(&dot_id, &id).await?;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| CmdError::internal(format!("could not show {}: {e}", path.display())))
}

// ---- Open Dot's voice (Open Dot design spec, step 3) ----------------------------------------

/// Where voice stands: on, the speech files, the download, the session's state.
#[tauri::command]
pub async fn voice_status(voice: State<'_, VoiceHandle>) -> Res<VoiceStatus> {
    Ok(voice.get()?.status().await)
}

/// Turns voice on (downloading the speech files first when they are missing, then building
/// the session) or off (the microphone is let go). Stored in the settings.
#[tauri::command]
pub async fn voice_enable(voice: State<'_, VoiceHandle>, on: bool) -> Res<VoiceStatus> {
    voice.get()?.enable(on).await
}

/// Stops the speech files' download; what came so far is kept for the next try.
#[tauri::command]
pub fn voice_download_cancel(voice: State<'_, VoiceHandle>) -> Res<()> {
    voice.get()?.download_cancel();
    Ok(())
}

/// Turns voice off and deletes the speech files.
#[tauri::command]
pub async fn voice_remove(voice: State<'_, VoiceHandle>) -> Res<VoiceStatus> {
    voice.get()?.remove().await
}

/// Listen (the rail, the tray). Not ready: a `voice` trouble event says why.
#[tauri::command]
pub fn voice_open(voice: State<'_, VoiceHandle>) -> Res<()> {
    voice.get()?.open();
    Ok(())
}

/// Esc: stop everything and forget the conversation.
#[tauri::command]
pub fn voice_close(voice: State<'_, VoiceHandle>) -> Res<()> {
    voice.get()?.close();
    Ok(())
}

/// Stop speaking and listen.
#[tauri::command]
pub fn voice_stop(voice: State<'_, VoiceHandle>) -> Res<()> {
    voice.get()?.stop();
    Ok(())
}

/// A click on an option (0-based) of question `seq` (the `seq` of the `ask` event the
/// options came from): it reaches the mind as a pick, never as words, and only while that
/// question is the one showing.
#[tauri::command]
pub fn voice_pick(voice: State<'_, VoiceHandle>, index: u32, seq: u64) -> Res<()> {
    voice.get()?.pick(index as usize, seq);
    Ok(())
}

/// A message typed on the stage, with the full paths of the documents attached to it: it
/// is taken as a spoken sentence is. Refused when it is empty or too long, when a document
/// cannot be read, and while Open Sage is not ready.
#[tauri::command]
pub async fn voice_say(
    voice: State<'_, VoiceHandle>,
    text: String,
    documents: Vec<String>,
) -> Res<()> {
    voice.get()?.say(&text, documents).await
}

/// The account, workspace, screen and conversation the person is looking at. Cheap, also
/// with voice off (it is only kept); a field over 256 bytes is refused.
#[tauri::command]
pub fn voice_view(voice: State<'_, VoiceHandle>, view: View) -> Res<()> {
    voice.get()?.set_view(view)
}

/// Says "Hi, I'm Dot." in `voice` (0 to 9) at `speed` (0.8 to 1.4), then goes back to the
/// saved voice.
#[tauri::command]
pub async fn voice_preview(handle: State<'_, VoiceHandle>, voice: u8, speed: f32) -> Res<()> {
    handle.get()?.preview(voice, speed).await
}

/// The voice setup the person did, in words; nothing when they did none.
#[tauri::command]
pub fn voice_setup(voice: State<'_, VoiceHandle>) -> Res<Option<VoiceSetup>> {
    Ok(voice.get()?.setup())
}

/// Listens to the person say "Hey Sage" five times (a setting_up voice event names each
/// take as it begins) and sets the wake phrase up for their voice. Takes about 20 seconds.
/// Refused while Open Sage is not ready or not resting.
#[tauri::command]
pub async fn voice_setup_run(handle: State<'_, VoiceHandle>) -> Res<VoiceSetup> {
    handle.get()?.set_up().await
}

/// What Open Sage has learned about the person, and whether it is learning.
#[tauri::command]
pub fn voice_memory(state: State<'_, AppState>) -> Res<Learned> {
    Ok(state.rt()?.open_dot().memory().learned())
}

/// Removes one thing it learned: the note at `index`, when it is still `note`.
#[tauri::command]
pub fn voice_memory_forget(state: State<'_, AppState>, index: usize, note: String) -> Res<Learned> {
    let rt = state.rt()?;
    rt.open_dot().memory().forget_note(index, &note);
    Ok(rt.open_dot().memory().learned())
}

/// Forgets everything it learned.
#[tauri::command]
pub fn voice_memory_clear(state: State<'_, AppState>) -> Res<Learned> {
    let rt = state.rt()?;
    rt.open_dot().memory().forget_all();
    Ok(rt.open_dot().memory().learned())
}

/// Turns the learning on or off. Off, nothing more is kept and nothing learned is sent with
/// a request; what was learned stays until it is forgotten.
#[tauri::command]
pub fn voice_memory_learning(state: State<'_, AppState>, on: bool) -> Res<Learned> {
    let rt = state.rt()?;
    rt.open_dot().memory().set_learning(on);
    Ok(rt.open_dot().memory().learned())
}

/// The microphones and speakers to choose from.
#[tauri::command]
pub async fn voice_devices(voice: State<'_, VoiceHandle>) -> Res<VoiceDevices> {
    let service = voice.get()?;
    tauri::async_runtime::spawn_blocking(move || service.devices())
        .await
        .map_err(|_| CmdError::internal("the devices could not be listed"))
}
