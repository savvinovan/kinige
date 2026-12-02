//! Built-in signed auto-updater (slice 15, ADR-0003): checks GitHub Releases `latest.json`, verifies
//! the Ed25519 signature via `tauri-plugin-updater`, downloads with counts-only progress events,
//! installs, and restarts. All network/install work stays in Rust; windows receive no plugin permissions.

use kinige_domain::{ApiError, ErrorCode, UpdateInfo};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Runtime, State};
use tauri_plugin_updater::UpdaterExt;
use tokio::sync::Mutex;

/// Event emitted to the main window while downloading an update (counts only: `{ downloaded, total }`).
pub const EVENT_UPDATE_PROGRESS: &str = "update-download-progress";

/// Serializes update check / install operations so two clicks cannot race.
#[derive(Default)]
pub struct UpdaterState {
    busy: Mutex<()>,
}

/// Checks GitHub Releases for a newer signed version of Kinige. Explicit user action only (never called on startup).
#[tauri::command]
pub async fn check_for_update<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, UpdaterState>,
) -> Result<Option<UpdateInfo>, ApiError> {
    let _guard = state.busy.lock().await;
    let updater = app
        .updater()
        .map_err(|_| ApiError::from(ErrorCode::UpdateCheckFailed))?;
    let update = updater
        .check()
        .await
        .map_err(|_| ApiError::from(ErrorCode::UpdateCheckFailed))?;
    Ok(update.map(|u| UpdateInfo {
        version: u.version,
        current_version: u.current_version,
        body: u.body,
        date: u.date.map(|d| d.to_string()),
    }))
}

/// Downloads, verifies the Ed25519 signature, installs the latest update, and restarts Kinige.
#[tauri::command]
pub async fn install_update<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, UpdaterState>,
) -> Result<(), ApiError> {
    let _guard = state.busy.lock().await;
    let updater = app
        .updater()
        .map_err(|_| ApiError::from(ErrorCode::UpdateInstallFailed))?;
    let Some(update) = updater
        .check()
        .await
        .map_err(|_| ApiError::from(ErrorCode::UpdateInstallFailed))?
    else {
        return Ok(());
    };
    let downloaded = AtomicU64::new(0);
    let emit_app = app.clone();
    update
        .download_and_install(
            move |chunk_len, total| {
                let bytes = downloaded
                    .fetch_add(u64::try_from(chunk_len).unwrap_or(0), Ordering::Relaxed)
                    + u64::try_from(chunk_len).unwrap_or(0);
                let _ = emit_app.emit(
                    EVENT_UPDATE_PROGRESS,
                    json!({ "downloaded": bytes, "total": total }),
                );
            },
            || {},
        )
        .await
        .map_err(|_| ApiError::from(ErrorCode::UpdateInstallFailed))?;
    app.restart();
}
