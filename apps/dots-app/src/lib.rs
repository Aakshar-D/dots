// Open Dot's turns (`voice::service::RuntimeMind`) await the runtime's dot actions, whose
// futures nest deeper than the default limit lets the compiler lay out.
#![recursion_limit = "256"]

pub mod app_frame;
pub mod app_save;
pub mod autostart;
pub mod commands;
pub mod confirm;
pub mod contract;
pub mod error;
pub mod events;
pub mod notify_routes;
pub mod phone;
pub mod publishing;
pub mod startup;
pub mod state;
pub mod terminal;
pub mod tray;
pub mod update;
pub mod update_record;
pub mod update_service;
pub mod viewing;
mod voice;

/// For the end-to-end test of Open Dot only (`tests/open_dot_e2e.rs`): the real voice service
/// over a runtime, with a microphone and a speaker the test supplies.
#[doc(hidden)]
pub use voice::testing;

use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

use crate::state::AppState;

/// The commands of `commands.rs`, listed once: `invoke_handler` registers exactly these, and
/// `COMMANDS` names them in the contract fixture, where the UI's tests compare them with the
/// names `ui/src/api/commands.ts` invokes.
macro_rules! command_list {
    ($($name:ident),+ $(,)?) => {
        /// The name of every registered command, as the UI invokes it.
        pub const COMMANDS: &[&str] = &[ $( stringify!($name) ),+ ];

        fn invoke_handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
            tauri::generate_handler![ $( commands::$name ),+ ]
        }
    };
}

command_list![
    startup_error,
    status,
    problem_report,
    save_problem_report,
    usage_counts_state,
    set_usage_counts,
    reset_usage_counts_id,
    usage_counts_preview,
    mark_claude_tested,
    get_settings,
    chatgpt_account,
    chatgpt_sign_in,
    chatgpt_sign_out,
    update_settings,
    set_schedules_paused,
    restart_app,
    update_note,
    update_status,
    update_check_now,
    update_release_notes,
    update_repair,
    update_go_back,
    update_dismiss_updated,
    publisher_status,
    publisher_check,
    releases_page,
    release_make_key,
    release_save_key,
    release_put_secrets,
    release_open_key_pull,
    release_publish_trial,
    release_save_notes,
    release_promote,
    release_retry,
    release_drop_trial,
    release_withdraw,
    report_activity,
    app_rendered,
    update_open_notes,
    update_later,
    update_restart,
    update_stop_and_restart,
    update_cancel_wait,
    dot_overview,
    list_dots,
    get_dot,
    dot_variables,
    create_dot,
    scan_claude_agents,
    import_claude_agents,
    export_dot,
    kit_draft,
    kit_save,
    kit_open,
    kit_install,
    setup_ask,
    setup_cancel,
    setup_apply,
    dot_move,
    dot_access,
    dot_ceiling,
    policy_ceiling,
    workspace_list,
    personal_workspace_add,
    personal_workspace_rename,
    personal_workspace_delete,
    api_key_list,
    api_key_create,
    api_key_revoke,
    api_base_url,
    phone_status,
    phone_pair_start,
    phone_pair_cancel,
    phone_devices,
    phone_device_remove,
    phone_actions,
    update_dot,
    delete_dot,
    set_dot_enabled,
    regenerate_webhook_token,
    webhook_url,
    preview_schedule,
    policy_preset,
    managed_policy,
    managed_policy_check,
    rules_touch_private,
    new_dot_spec,
    list_models,
    test_endpoint,
    run_now,
    chat,
    resend_run,
    result_check_fix,
    attachment_add_path,
    attachment_add_bytes,
    attachment_remove,
    conversation_files,
    conversation_file_open,
    conversation_file_reveal,
    cancel_run,
    keep_waiting,
    retry_delivery,
    discard_delivery,
    delivery_today,
    schedule_message,
    scheduled_messages,
    send_scheduled_now,
    edit_scheduled_message,
    cancel_scheduled_message,
    list_runs,
    schedule_skips,
    get_run,
    run_thread,
    list_topics,
    rename_topic,
    set_topic_archived,
    move_run,
    merge_topics,
    list_run_events,
    approvals_for_run,
    decide_approval,
    approval_rule_candidates,
    approval_touches_private,
    approval_guard,
    approval_guardrail,
    decide_run_approvals,
    inbox,
    inbox_count,
    inbox_snooze,
    inbox_unsnooze,
    inbox_done,
    inbox_undo_done,
    dismiss_schedule_attention,
    worktree_diff,
    discard_worktree,
    run_changes,
    run_changes_preview,
    code_list,
    code_read,
    code_write,
    run_file_sides,
    code_search,
    code_status,
    code_create,
    code_rename,
    code_delete,
    terminal_open,
    terminal_write,
    terminal_resize,
    terminal_close,
    lsp_servers,
    lsp_start,
    lsp_send,
    lsp_stop,
    undo_run,
    redo_run,
    mark_reviewed,
    open_run_folder,
    connector_list,
    connector_runtime,
    connector_open_page,
    connector_connect,
    connector_sign_in,
    connector_sign_in_cancel,
    connector_set_dots,
    connector_disconnect,
    library_list,
    library_add,
    library_update,
    library_remove,
    library_probe,
    library_check,
    confirm_origin,
    library_accept,
    library_scan_skills,
    skill_draft,
    skill_draft_cancel,
    skill_check,
    skill_create,
    context_documents,
    installed_claude_plugins,
    environment_variables,
    env_list,
    env_add,
    env_set,
    env_remove,
    env_import_candidates,
    env_import,
    env_import_dismiss,
    env_old_backups,
    env_old_backups_answer,
    identity_get,
    profile_set,
    scope_get,
    scope_set,
    org_list,
    org_preview,
    org_sops_key,
    org_join,
    org_update,
    org_refresh,
    member_list,
    invite_create,
    invite_revoke,
    request_inspect,
    member_edit,
    workspace_guardrails,
    workspace_guardrails_set,
    role_matrix,
    roster_draft_retry,
    roster_draft_discard,
    org_request_access,
    org_remove,
    org_entries,
    org_audit,
    org_leftover_keys,
    messages_list,
    message_reply,
    message_dismiss,
    message_mark_read,
    follow_ups_list,
    follow_up_cancel,
    browser_open,
    browser_status,
    browser_screenshot,
    mark_dot_seen,
    set_viewing,
    unread_total,
    memories_list,
    memory_add,
    memory_update,
    memory_delete,
    project_memories,
    project_memory_add,
    project_memory_update,
    project_memory_delete,
    open_memory_folder,
    search,
    intents_list,
    intent_create,
    intent_update,
    intent_set_done,
    intent_delete,
    apps_list,
    app_call,
    app_files,
    app_calls,
    app_set_every_dot,
    app_set_can_start_dots,
    app_roll_back,
    app_remove,
    app_proposals_list,
    app_proposal_files,
    app_proposal_diff,
    app_proposal_decide,
    instruction_proposals_list,
    instruction_proposal_decide,
    make_request_card,
    make_requests_waiting,
    make_request_decide,
    making_cards,
    app_preview_open,
    app_preview_call,
    app_preview_close,
    apps_kept_list,
    app_kept_delete,
    apps_bundled_offers,
    app_install_bundled,
    app_answer_start_prompt,
    app_run_link,
    app_save_file,
    watchers_list,
    watcher_add,
    watcher_update,
    watcher_delete,
    watcher_set_enabled,
    watcher_resume,
    limits_get,
    usage_summary,
    claude_usage,
    claude_usage_scan,
    run_release_hold,
    run_release_cap,
    spend_today,
    thread_context,
    thread_context_choose,
    run_context_report,
    teams_list,
    team_get,
    team_create,
    team_update,
    team_delete,
    project_add,
    project_update,
    project_delete,
    open_project_folder,
    workflows_list,
    workflow_get,
    workflow_create,
    workflow_create_draft,
    workflow_draft,
    workflow_draft_cancel,
    workflow_export,
    workflow_import,
    workflow_update,
    workflow_delete,
    workflow_check_spec,
    workflow_webhook_url,
    telegram_chats,
    workflows_standing,
    regenerate_workflow_token,
    workflow_runs_list,
    workflow_runs_for_origins,
    workflow_run_get,
    workflow_run_dot_runs,
    workflow_run_start,
    workflow_check,
    workflow_branch_diff,
    workflow_approve,
    workflow_send_back,
    workflow_add_budget,
    workflow_allow_send_back,
    workflow_retry_step,
    workflow_stop,
    graph_status,
    graph_view,
    graph_node,
    graph_search,
    graph_rebuild,
    graph_export,
    graph_reveal,
    voice_status,
    voice_enable,
    voice_download_cancel,
    voice_remove,
    voice_open,
    voice_close,
    voice_stop,
    voice_pick,
    voice_say,
    voice_view,
    voice_preview,
    voice_devices,
    voice_setup,
    voice_setup_run,
    voice_memory,
    voice_memory_forget,
    voice_memory_clear,
    voice_memory_learning,
];

/// Keeps the log writer flushing until the app exits.
struct LogGuard(#[allow(dead_code)] tracing_appender::non_blocking::WorkerGuard);

/// Keeps the lock on the data folder until the process ends.
struct DataDirLock(#[allow(dead_code)] std::fs::File);

/// Shows and focuses the main window.
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    viewing::apply(app);
}

/// `panics_logged`: `run` has installed the panic hook already, so `setup` must not chain a
/// second one (one line per panic).
fn setup(app: &AppHandle, panics_logged: bool) -> Result<(), Box<dyn std::error::Error>> {
    // The main window is made here, not by Tauri, so it starts with `app_frame::browser_args`
    // (`additionalBrowserArgs` in the config cannot differ between dev and release).
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .ok_or("tauri.conf.json has no main window")?;
    tauri::WebviewWindowBuilder::from_config(app, config)?
        .additional_browser_args(&app_frame::browser_args(tauri::is_dev()))
        .build()?;
    // Without a data folder there is nowhere to log and nothing to start: the error goes to
    // the fatal-error page like any other failed start.
    let data_dir = startup::data_dir(
        app.path().local_data_dir(),
        std::env::var_os(startup::DATA_DIR_ENV),
    );
    let log_dir = data_dir.as_deref().ok().map(startup::log_dir);
    if let Some(log_dir) = &log_dir {
        if let Some(guard) = startup::init_logging(log_dir) {
            app.manage(LogGuard(guard));
        }
        if !panics_logged {
            startup::log_panics(log_dir.clone());
        }
    }
    tracing::info!("starting Sage {}", env!("CARGO_PKG_VERSION"));
    // The lock comes before the runtime touches the database; failing to get it is a failed
    // start like any other.
    let mut restarted = false;
    let runtime = match &data_dir {
        Ok(dir) => match startup::lock_data_dir(dir, startup::LOCK_WAIT) {
            Ok(lock) => {
                app.manage(DataDirLock(lock));
                // Only the Dots that holds the data folder takes the mark "Restart Dots" left.
                restarted = startup::take_restart_mark(dir);
                startup::recover_set_aside(dir);
                tauri::async_runtime::block_on(startup::start_runtime(dir))
            }
            Err(e) => Err(e),
        },
        Err(e) => Err(e.clone()),
    };
    let failed = runtime.is_err();
    if let Err(e) = &runtime {
        tracing::error!("{e}");
    }
    if let Ok((rt, settings)) = &runtime {
        app.manage(tray::Tray::build(app, settings.schedules_paused)?);
        autostart::apply(
            app,
            settings.autostart,
            !startup::single_instance(std::env::var_os(startup::DATA_DIR_ENV)),
        );
        // A click on a notification opens what it is about (needs-you spec section 4.2).
        notify_routes::listen(app);
        events::spawn_forwarder(app.clone(), rt.clone());
        // After the forwarder subscribes, so the first pass's notice is heard (snooze and done
        // spec section 4.5). Spawned from the async runtime, which the waker's task needs.
        let waker = rt.clone();
        tauri::async_runtime::spawn(async move {
            waker.spawn_snooze_waker();
            // The sender of scheduled messages (send later spec section 4.5): its first pass
            // sends what came due while Dots was closed, and a failure's notice is heard.
            waker.spawn_send_later();
        });
    }
    // Before the check below is spawned: the check writes its answer into this, and a task
    // that ran first found nothing there and logged that the app "did not start".
    app.manage(publishing::Publisher::default());
    // Managed whenever the data folder is known, so the fatal page can go back too (updates UI
    // spec section 4.4); only the checks need the runtime. What a failed install left is read
    // while Dots holds the data folder.
    let mut stay_hidden = false;
    if let Ok(dir) = &data_dir {
        // The health check after an update (updates UI spec section 4.4).
        let (record, health) =
            update_record::settle_start(dir, env!("CARGO_PKG_VERSION"), runtime.is_ok());
        app.manage(update_service::Updates::new(
            dir.clone(),
            update::take_error(dir),
            record.bad.clone(),
        ));
        update_service::start_health(app, health);
        if let Ok((rt, _)) = &runtime {
            update_service::spawn(app.clone(), rt.clone());
            // Whether this Dots publishes, checked once at start (updates UI spec section 5.1).
            let (app, rt) = (app.clone(), rt.clone());
            tauri::async_runtime::spawn(async move {
                if let Err(e) = publishing::check(&app, &rt).await {
                    tracing::warn!("checking the publishing token failed: {}", e.message);
                }
            });
        }
        stay_hidden = startup::take_stay_hidden_mark(dir);
    }
    app.manage(dots_core::chatgpt::ChatGptAuth::from_env());
    phone::manage(app, runtime.as_ref().ok().map(|(rt, _)| rt.clone()));
    // Open Dot's voice, and the listener for its spoken notices (it subscribes to the runtime
    // here, after the tray): with voice off nothing is built and nothing is said.
    voice::manage(
        app,
        runtime.as_ref().ok().map(|(rt, _)| rt.clone()),
        data_dir.as_ref().ok().cloned(),
    );
    app.manage(AppState::new(runtime.map(|(rt, _)| rt), log_dir).with_data_dir(data_dir.ok()));
    // A failed start always shows its error page, even when launched hidden; so does a start
    // that "Restart Dots" asked for.
    let hidden = startup::start_hidden(std::env::args());
    if startup::show_window(failed, hidden, restarted, stay_hidden) {
        show_main(app);
    }
    Ok(())
}

pub fn run() {
    // First thing: a panic while Tauri builds the app or runs `setup` is logged too, and a
    // release build has no console to read it from.
    // Before any thread starts: on macOS, the login shell's PATH (`adopt_login_shell_path`).
    #[cfg(target_os = "macos")]
    startup::adopt_login_shell_path();
    let early = startup::early_log_dir(
        startup::local_data_from_env(std::env::var_os("LOCALAPPDATA"), std::env::var_os("HOME")),
        std::env::var_os(startup::DATA_DIR_ENV),
    );
    let panics_logged = early.is_some();
    if let Some(log_dir) = early {
        startup::log_panics(log_dir);
    }
    // The dot the webview reports as open (needs-you spec section 5), for `viewing::apply`.
    let mut builder = tauri::Builder::default()
        .manage(viewing::Reported::default())
        .manage(terminal::Terminals::default())
        .manage(dots_core::code_lsp::LspServers::default());
    // Must be registered first: a second launch only focuses the running app. An instance
    // with its own data folder does not take part (`startup::single_instance`).
    if startup::single_instance(std::env::var_os(startup::DATA_DIR_ENV)) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app)
        }));
    }
    let app = builder
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![startup::HIDDEN_ARG]),
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Open Dot's hotkey: registered from Rust by the voice service, only while voice is on.
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        // The pages of the apps' screens (app library spec section 5).
        .register_asynchronous_uri_scheme_protocol(app_frame::SCHEME, |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let rt = state::runtime_of(app.try_state::<AppState>().as_deref());
                responder.respond(app_frame::respond(rt.as_deref(), &request).await);
            });
        })
        .setup(move |app| {
            setup(app.handle(), panics_logged)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // The window behind, minimized or hidden: no conversation is in front, so nothing is
            // viewed, whatever the webview has said (needs-you spec section 2).
            if viewing::rechecks(event) {
                viewing::apply(window.app_handle());
            }
            // After a normal start, closing the window keeps Dots running in the tray. After a
            // failed start there is no tray, so closing the window is the only way out: exit.
            // `try_state`, because the state may not be managed yet.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                if app
                    .try_state::<AppState>()
                    .is_some_and(|s| s.close_hides_window())
                {
                    api.prevent_close();
                    let _ = window.hide();
                    viewing::apply(app);
                } else {
                    app.exit(1);
                }
            }
        })
        .invoke_handler(invoke_handler())
        .build(tauri::generate_context!())
        .expect("failed to build the Sage app");
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // The microphone and speaker are let go before the process ends.
            if let Some(voice) = app.try_state::<voice::VoiceHandle>() {
                voice.shutdown();
            }
            if let Some(rt) = state::runtime_of(app.try_state::<AppState>().as_deref()) {
                rt.shutdown();
            }
        }
        // On macOS a click on the Dock icon brings back a window that closing hid.
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = event {
            show_main(app);
        }
    });
}

#[cfg(test)]
mod tests {
    /// The name of every function in `commands.rs` that is marked as a command. Only the plain
    /// attribute counts: with `rename`, the name the UI invokes would not be the function's
    /// name, which is what `COMMANDS` lists.
    fn defined() -> Vec<&'static str> {
        include_str!("commands.rs")
            .split("#[tauri::command]")
            .skip(1)
            .map(|after| {
                let name = after.split_once("fn ").expect("a command is a function").1;
                &name[..name.find('(').expect("a function has parameters")]
            })
            .collect()
    }

    #[test]
    fn every_command_in_commands_rs_is_registered_once() {
        let mut defined = defined();
        let mut registered = super::COMMANDS.to_vec();
        defined.sort_unstable();
        registered.sort_unstable();
        assert_eq!(registered, defined);
    }
}
