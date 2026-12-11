use crate::capture::CaptureShell;
use crate::data_dirs::{db_path, default_mirror_dir};
use crate::hotkeys::{Hotkeys, PluginRegistrar};
use crate::recovery::{self, Recovery};
use crate::{attachments, commands, desktop_sync, import, mcp, settings_window, stickers, tray};
#[cfg(target_os = "macos")]
use crate::{capture, panel};
use kinige_store::{Store, StoreError, StoreOptions};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use tauri::{AppHandle, Manager, Runtime};

/// Open the store with a hook for background integrity failures and corrupt pages during a command.
pub(crate) fn open_store<R: Runtime>(
    app: &AppHandle<R>,
    db_path: PathBuf,
    corruption: Arc<AtomicBool>,
    require_migration_confirmation: bool,
) -> Result<Store, StoreError> {
    let mut options = StoreOptions::new(db_path.clone(), default_mirror_dir(app));
    options.on_corruption = Some(recovery::corruption_hook(app.clone(), db_path, corruption));
    options.defer_maintenance = true;
    options.require_migration_confirmation = require_migration_confirmation;
    Store::open(options)
}

/// Start services after open or restore. Manage the store only after the fallible native services have started.
pub(crate) fn start_services<R: Runtime>(
    app: &AppHandle<R>,
    store: Store,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "macos")]
    panel::convert(
        app,
        capture::CAPTURE_LABEL,
        capture::on_capture_key,
        capture::on_capture_blur,
        capture::request_hide,
    )?;
    tray::setup(app, commands::get_language())?;
    store.remove_settings_file_leftovers();
    let hotkeys = Hotkeys::new(Box::new(PluginRegistrar { app: app.clone() }));
    hotkeys.register_saved(&store);
    app.manage(store);
    app.manage(hotkeys);
    settings_window::set_available(app, true);
    app.manage(CaptureShell::default());
    app.manage(import::ImportState::default());
    app.manage(attachments::DropTokens::default());
    // The Telegram token and HTTP client are used on first request.
    app.manage(stickers::StickerShell::production());
    app.manage(crate::semantic::SemanticState::default());
    tray::refresh(app);
    // A socket failure does not stop the journal. The settings show the error.
    if let Ok(db_path) = db_path(app)
        && let Some(data_dir) = db_path.parent()
    {
        mcp::start(app, data_dir);
    }
    desktop_sync::start(app);
    Ok(())
}

/// Open the restored database and start native services on the app's main thread.
pub(crate) fn resume_after_restore<R: Runtime>(app: &AppHandle<R>) -> Result<(), StoreError> {
    let recovery = app.state::<Recovery>();
    let store = open_store(
        app,
        recovery.db_path().to_path_buf(),
        recovery.corruption_flag(),
        false,
    )?;
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let started = start_services(&handle, store).map_err(|e| e.to_string());
        if started.is_ok() {
            handle.state::<Store>().begin_maintenance();
        }
        let _ = tx.send(started);
    })
    .map_err(|e| StoreError::Internal(e.to_string()))?;
    rx.recv()
        .map_err(|e| StoreError::Internal(e.to_string()))?
        .map_err(StoreError::Internal)
}
