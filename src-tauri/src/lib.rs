//! The thin Tauri layer: windows and commands. Business logic lives in `kinige-domain`, storage in `kinige-store`.

mod actions;
mod agent_access;
pub mod attachments;
pub mod audio_route;
pub mod capture;
mod command_names;
mod commands;
mod data_dirs;
mod desktop_sync;
#[cfg(target_os = "macos")]
mod drag_pasteboard;
pub mod drag_source;
pub mod drag_tiff;
mod drops;
mod feed_commands;
pub mod guard;
pub mod hotkeys;
pub mod import;
pub mod link_preview;
mod link_preview_cache;
pub mod logging;
pub mod main_window;
pub mod media_protocol;
// The MCP server is a Unix socket (ADR-0009). Without Unix (Windows, slice 10a) a stub with the same surface stands in:
// there is no socket and the "AI agent access" page sees `unsupported`.
#[cfg(unix)]
pub mod mcp;
#[cfg(not(unix))]
#[path = "mcp_unsupported.rs"]
pub mod mcp;
#[cfg(target_os = "macos")]
mod panel;
pub mod panic_hook;
pub mod recovery;
// The screens driver (KINIG-92, ADR-0016): a test hook for the real-window scenarios, compiled only with the cargo feature and refused
// by `build.rs` without KINIGE_ALLOW_SCREENS_DRIVER=1.
#[cfg(feature = "screens-driver")]
pub mod screens_driver;
pub mod semantic;
pub mod settings_window;
mod slice16_commands;
mod slice17_commands;
mod slice18_commands;
pub mod startup;
pub mod stickers;
pub mod tray;
pub mod updater;
pub mod voice;
mod window_events;

pub use window_events::on_window_event;

use capture::MAIN_LABEL;
use data_dirs::{db_path, default_mirror_dir};
use kinige_store::{Store, StoreError};
use recovery::Recovery;
pub(crate) use startup::services::resume_after_restore;
use startup::services::{open_store, start_services};
use startup::{
    exit_after_failure, fail_fast, guarded, is_background_launch, launch_args,
    should_show_main_on_launch,
};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use tauri::webview::PageLoadEvent;
use tauri::{Manager, Runtime};
use tauri_plugin_global_shortcut::ShortcutState;

#[cfg(feature = "screens-driver")]
pub use command_names::DRIVER_COMMANDS;
pub use command_names::{CAPTURE_COMMANDS, COMMANDS, MAIN_COMMANDS, SETTINGS_COMMANDS};

/// The app constructor; shared by `run` and by the IPC tests (there with a mock runtime and their own `Store`).
/// The opener and dialog plugins are attached only for the Rust API: the window has no JS permissions for them (the capability does not grant them).
/// Global shortcuts, the tray and single-instance are attached only by `run`: they have no place in tests.
pub fn builder<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    // The `kinige-media` protocol (slice 7) answers only the `main` webview; it is outside the capability system.
    media_protocol::register(builder)
        // The web view's own permission prompts (slice 7a): the microphone for `main` only, no camera, screen capture or location.
        .on_permission_request(|webview, kind| voice::permission_decision(webview.label(), kind))
        .manage(voice::MicrophoneClaim::default()) // which recording window has the microphone (KINIG-153)
        .manage(desktop_sync::DesktopSync::default())
        .manage(updater::UpdaterState::default())
        .manage(link_preview::LinkPreviewCache::default())
        .manage(slice16_commands::ExportImportSession::default())
        .plugin(guard::plugin())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .on_window_event(on_window_event) // not in `run`: the IPC tests send a close through it
        .invoke_handler(guarded::<R>(tauri::generate_handler![
            commands::app_info,
            commands::get_language,
            commands::log_frontend_event,
            commands::list_chats,
            commands::list_messages,
            commands::send_message,
            attachments::attach_pick,
            attachments::attach_paste,
            attachments::attach_dropped,
            attachments::set_drop_target,
            attachments::remove_draft_attachment,
            attachments::set_draft_attachment_details,
            attachments::set_attachment_details,
            attachments::open_attachment,
            voice::send_voice,
            voice::open_microphone_settings,
            voice::microphone_hold,
            voice::read_voice_for_waveform,
            voice::set_attachment_waveform,
            stickers::get_sticker_library,
            stickers::pack_command::add_sticker_pack,
            stickers::cancel_sticker_pack,
            stickers::remove_sticker_pack,
            stickers::send_sticker,
            stickers::list_journal_gifs,
            stickers::send_gif_again,
            stickers::get_telegram_token_state,
            stickers::set_telegram_bot_token,
            stickers::clear_telegram_bot_token,
            commands::get_settings,
            commands::set_text_size,
            commands::set_theme,
            commands::set_font,
            commands::choose_mirror_folder,
            commands::open_external_url,
            commands::get_draft,
            commands::save_draft,
            commands::get_on_this_day,
            commands::dismiss_on_this_day,
            commands::get_forest_year,
            commands::get_forest_day_target,
            commands::set_forest_view,
            commands::set_shortcut,
            commands::reset_shortcut,
            commands::shortcut_recording,
            settings_window::open_settings,
            settings_window::settings_open_entry,
            actions::create_chat,
            actions::rename_chat,
            actions::set_chat_icon,
            actions::set_chat_color,
            actions::set_chat_pinned,
            actions::set_chat_archived,
            actions::delete_message,
            actions::restore_message,
            feed_commands::delete_messages,
            feed_commands::restore_messages,
            feed_commands::move_messages,
            feed_commands::list_message_revisions,
            feed_commands::get_date_jump_target,
            feed_commands::get_random_entry,
            feed_commands::list_smart_entries,
            feed_commands::list_pinned_messages,
            feed_commands::record_forest_reread,
            updater::check_for_update,
            updater::install_update,
            slice16_commands::export_journal,
            slice16_commands::inspect_journal_export,
            slice16_commands::import_journal_export,
            slice16_commands::list_shared_media,
            slice16_commands::list_tags,
            slice16_commands::rename_tag,
            link_preview::fetch_link_preview,
            slice16_commands::set_link_previews,
            slice16_commands::clear_link_preview_cache,
            slice17_commands::delete_chat,
            slice17_commands::restore_chat,
            slice17_commands::list_trashed_chats,
            slice17_commands::purge_chat,
            semantic::search_semantic,
            slice18_commands::get_journal_stats,
            slice18_commands::list_note_templates,
            slice18_commands::save_note_template,
            slice18_commands::delete_note_template,
            semantic::get_semantic_status,
            semantic::set_semantic_search,
            semantic::set_semantic_model,
            semantic::set_openrouter_key,
            semantic::clear_openrouter_key,
            semantic::rebuild_semantic_index,
            semantic::clear_semantic_index,
            actions::edit_message,
            actions::toggle_task_item,
            actions::set_message_flag,
            actions::set_message_reaction,
            actions::set_message_date,
            actions::move_message,
            actions::list_trash,
            actions::purge_message,
            actions::set_sidebar_collapsed,
            actions::add_recent_emoji,
            recovery::startup_state,
            recovery::upgrade::confirm_database_upgrade,
            recovery::restore_backup,
            recovery::restart_for_recovery,
            desktop_sync::sync_status,
            desktop_sync::sync_login,
            desktop_sync::sync_now,
            desktop_sync::quarantine::sync_list_quarantine,
            desktop_sync::quarantine::sync_list_conflicts,
            desktop_sync::quarantine::sync_restore_quarantine,
            desktop_sync::quarantine::sync_discard_quarantine,
            desktop_sync::session_end::sync_sign_out,
            desktop_sync::session_end::sync_delete_account,
            desktop_sync::words::sync_reissue_status,
            desktop_sync::words::sync_prepare_reissue,
            desktop_sync::words::sync_save_reissue,
            desktop_sync::words::sync_submit_reissue,
            desktop_sync::words::sync_cancel_reissue,
            desktop_sync::credentials::sync_credentials_status,
            desktop_sync::credentials::sync_credentials_action,
            import::import_telegram_open,
            import::import_telegram_run,
            import::import_telegram_stop,
            import::import_telegram_close,
            import::search_messages,
            agent_access::get_agent_access,
            agent_access::set_agent_enabled,
            agent_access::set_agent_mode,
            agent_access::set_agent_chats,
            agent_access::list_agent_log,
            agent_access::list_agent_log_entries,
            capture::capture_state,
            capture::capture_send,
            capture::capture_append,
            capture::capture_save_draft,
            capture::capture_hide,
            capture::capture_log_frontend_event,
            capture::capture_resize,
            capture::capture_add_recent_emoji,
            voice::capture_send_voice,
            voice::capture_hold_microphone,
            voice::capture_open_microphone_settings,
            #[cfg(feature = "screens-driver")]
            screens_driver::screens_driver_reply,
        ]))
}

pub fn run() {
    panic_hook::install();
    let configured = builder(
        tauri::Builder::default()
            // Must go first: a second launch shows the main window of the existing instance and exits.
            .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
                // The MCP bridge starts the app with `--background`: an already running app does not need to show a window.
                if !is_background_launch(args) {
                    capture::show_main(app);
                }
            }))
            // After single-instance: the second instance exits without opening the log file.
            .plugin(logging::plugin())
            .plugin(
                tauri_plugin_global_shortcut::Builder::new()
                    .with_handler(|app, shortcut, event| {
                        if event.state == ShortcutState::Pressed {
                            hotkeys::on_shortcut(app, shortcut);
                        }
                    })
                    .build(),
            ),
    );
    // The capture window is an NSPanel without activating the app (ADR-0006).
    #[cfg(target_os = "macos")]
    let configured = configured.plugin(tauri_nspanel::init());
    // The app menu with "Settings..." (Cmd+,), slice 4b.
    #[cfg(target_os = "macos")]
    let configured = configured
        .menu(settings_window::app_menu)
        .on_menu_event(|app, event| {
            if event.id().as_ref() == settings_window::ID_APP_SETTINGS {
                settings_window::open(app);
            }
        });
    let setup = |app: &mut tauri::App| -> Result<(), Box<dyn std::error::Error>> {
        log::info!("starting Kinige {}", env!("CARGO_PKG_VERSION"));
        let handle = app.handle().clone();
        #[cfg(feature = "screens-driver")]
        screens_driver::start(&handle);
        let db_path = db_path(&handle)?;
        // The journal does not open, and the window shows the copies (`recovery`), if: the restore of the previous launch is not
        // finished; the mark of the background check was confirmed by a repeated synchronous check (if not confirmed,
        // the mark is cleared and the database opens as usual); the database file is missing but copies exist; the database does not open as
        // corrupt. A database newer than the app (§10.4) gets a separate message. Any other open error is not
        // a reason to offer copies: the app does not start and says so.
        let mirror = default_mirror_dir(&handle);
        let mut too_new = false;
        let mut needs_upgrade = false;
        // The "corruption found" flag is needed by the check hook, which starts together with the store, before `Recovery`.
        let corruption = Arc::new(AtomicBool::new(false));
        let store = if kinige_store::startup_check(&db_path) == kinige_store::StartupCheck::Recovery
        {
            None
        } else {
            match open_store(&handle, db_path.clone(), corruption.clone(), true) {
                Ok(store) => Some(store),
                Err(StoreError::Corrupt(_)) => {
                    log::error!("database is corrupt, offering copies");
                    None
                }
                Err(StoreError::TooNew(found)) => {
                    log::warn!("database was created by a newer version (schema {found})");
                    too_new = true;
                    None
                }
                Err(StoreError::UpgradeRequired) => {
                    needs_upgrade = true;
                    None
                }
                Err(error) => return Err(Box::new(error)),
            }
        };
        let recovery = if too_new {
            Recovery::database_too_new(db_path)
        } else if needs_upgrade {
            Recovery::database_upgrade_required(db_path)
        } else {
            Recovery::new(db_path, store.is_none())
        };
        app.manage(
            recovery
                .with_mirror(mirror)
                .with_corruption_flag(corruption),
        );
        let store_open = store.is_some();
        if let Some(store) = store {
            start_services(&handle, store)?;
        }
        // The main window is created hidden (`visible: false`) so that a background launch does not flash a window: we show it here
        // if the app was not started by the MCP bridge (`--background`, a menu bar icon without a window) or if the journal is not open
        // (the recovery screen must not be hidden). `show_main` also restores the regular activation policy (the Dock icon).
        if should_show_main_on_launch(is_background_launch(launch_args()), store_open) {
            capture::show_main(&handle);
        }
        Ok(())
    };
    #[cfg(target_os = "macos")]
    let configured = configured.on_web_content_process_terminate(voice::on_page_terminated);
    let built = configured
        .setup(move |app| fail_fast(setup(app)))
        .on_page_load(|webview, payload| {
            voice::on_page_load_event(webview, payload.event());
            if webview.label() == settings_window::SETTINGS_LABEL
                && payload.event() == PageLoadEvent::Started
            {
                settings_window::on_destroyed(webview.app_handle());
            }
            // Cold start measurement (`scripts/measure-cold-start.sh`): a mark for when the main window page has loaded.
            // Without `KINIGE_TIMING=1` the level of the `kinige-timing` target is off, and nothing is written.
            if webview.label() == MAIN_LABEL && payload.event() == PageLoadEvent::Finished {
                log::info!(target: logging::TIMING_TARGET, "page-loaded");
                // The first maintenance pass (integrity check, the day's backup, the attachment sweep) starts only now.
                if let Some(store) = webview.app_handle().try_state::<Store>() {
                    store.begin_maintenance();
                }
            }
        })
        .build(tauri::generate_context!());
    let mut app = match built {
        Ok(app) => app,
        Err(_) => {
            log::error!("building the app failed");
            exit_after_failure()
        }
    };

    // Launch by the bridge: no Dock icon while there is no window (only when the store opened; recovery shows `main` and keeps Regular).
    #[cfg(target_os = "macos")]
    if is_background_launch(launch_args()) && app.try_state::<Store>().is_some() {
        app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = &mut app;
    app.run(|app, event| {
        // Orderly shutdown on app exit (KINIG-48): stop sync worker, remove MCP socket, join store background threads.
        if let tauri::RunEvent::Exit = event {
            desktop_sync::shutdown(app);
            mcp::shutdown(app);
            if let Some(store) = app.try_state::<Store>() {
                store.shutdown();
            }
        }
        // A click on the Dock icon when there are no windows on the screen shows the main window (the event exists only on macOS).
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = event {
            capture::show_main(app);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
}
