//! Tauri IPC commands of the quick capture window (split from `capture.rs`, KINIG-51).

use super::{
    CAPTURE_LABEL, CaptureShell, Pending, WINDOW_WIDTH, clamp_height, hide_capture,
    notify_entries_changed, top_for_bottom, trace,
};
use crate::commands::api;
use kinige_domain::{ApiError, CaptureOutcome, CaptureState};
use kinige_store::{Now, Store};
use tauri::{AppHandle, Manager, PhysicalPosition, Runtime, State};

type ApiResult<T> = Result<T, ApiError>;

/// Initial capture window state: the context of the day, the append target, the saved draft (or a pending clipboard error).
#[tauri::command(async)]
pub fn capture_state(
    store: State<'_, Store>,
    shell: State<'_, CaptureShell>,
) -> ApiResult<CaptureState> {
    let view = store.capture_view(&Now::system()).map_err(api)?;
    let settings = store.get_settings().map_err(api)?;
    let pending = shell.pending().take();
    let (draft, error) = match pending {
        Some(Pending { text, error }) => (text, Some(error)),
        None => (view.draft, None),
    };
    Ok(CaptureState {
        language: crate::commands::get_language(),
        text_size: settings.text_size,
        theme: settings.theme,
        font: settings.font,
        today: view.today,
        context: view.context,
        append_target: view.append_target,
        draft,
        error,
        recent_emoji: settings.recent_emoji,
    })
}

/// The emoji chosen in the picker is remembered in the shared "recent" list (the same as the main window's); the reply is the new list.
/// The command takes neither a chat nor an entry: it changes only this list (slice 3, acceptance decision of 27.10.2026).
#[tauri::command(async)]
pub fn capture_add_recent_emoji(store: State<'_, Store>, emoji: String) -> ApiResult<Vec<String>> {
    store.add_recent_emoji(&emoji).map_err(api)
}

/// Enter: a new entry in Inbox; the main window gets an event.
#[tauri::command(async)]
pub fn capture_send<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    body: String,
) -> ApiResult<CaptureOutcome> {
    let outcome = store.capture_send(&body, &Now::system()).map_err(api)?;
    notify_entries_changed(&app);
    crate::semantic::schedule_auto_index(&app);
    Ok(outcome)
}

/// Cmd+Enter: append to the last entry or, if there is no target, a new entry; the reply says what was done.
#[tauri::command(async)]
pub fn capture_append<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    body: String,
) -> ApiResult<CaptureOutcome> {
    let outcome = store.capture_append(&body, &Now::system()).map_err(api)?;
    notify_entries_changed(&app);
    crate::semantic::schedule_auto_index(&app);
    Ok(outcome)
}

#[tauri::command(async)]
pub fn capture_save_draft(store: State<'_, Store>, body: String) -> ApiResult<()> {
    store.set_capture_draft(&body, &Now::system()).map_err(api)
}

/// Hide the capture window (after sending, Esc, losing focus).
#[tauri::command]
pub fn capture_hide<R: Runtime>(app: AppHandle<R>) {
    hide_capture(&app);
}

/// Logs a closed-category frontend failure from the capture window (KINIG-48, rule 11).
#[tauri::command]
pub fn capture_log_frontend_event(category: kinige_domain::FrontendEventCategory) {
    log::warn!(
        "frontend event: window={} category={}",
        CAPTURE_LABEL,
        category.as_str()
    );
}

/// Fit the window height to the page content (logical px, together with the shadow margin). The width is fixed, and the **bottom
/// edge of the window stays in place** (the window grows upward, like a chat: the field at the bottom, entries above it), so the input field is always in the same
/// place. The value is clamped to `MIN_HEIGHT ... MAX_HEIGHT`; redundant requests (the same height) are not executed by Rust.
#[tauri::command]
pub fn capture_resize<R: Runtime>(app: AppHandle<R>, height: f64) {
    let Some(window) = app.get_webview_window(CAPTURE_LABEL) else {
        return;
    };
    let height = clamp_height(height);
    let scale = window.scale_factor().unwrap_or(1.0);
    let current = window
        .inner_size()
        .map(|size| f64::from(size.height) / scale);
    if current.is_ok_and(|current| (current - height).abs() < 0.5) {
        return;
    }
    let _ = window.set_size(tauri::LogicalSize::new(WINDOW_WIDTH, height));
    // `set_size` on macOS sets the content size and does not promise which corner stays in place: the position is recomputed
    // explicitly from the show anchor (the bottom edge of the window and x). If there is no anchor (the window was not shown yet), the show will set the position.
    let anchor = app.try_state::<CaptureShell>().and_then(|shell| {
        *shell
            .anchor
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    });
    if let Some((x, bottom)) = anchor {
        let new_height = (height * scale).round() as u32;
        trace(&format!("resize height={height} bottom={bottom}"));
        let _ = window.set_position(PhysicalPosition::new(x, top_for_bottom(bottom, new_height)));
    }
}
