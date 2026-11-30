//! What the windows' own events do (close, blur, drop, destroy). Moved out of `lib.rs` (KINIG-138) so that file stays under the size cap.

use crate::capture::{self, CAPTURE_LABEL, MAIN_LABEL};
use crate::{attachments, main_window, settings_window};
use kinige_store::Store;
use tauri::{AppHandle, Emitter, EventTarget, Manager, Runtime, WindowEvent};

/// Emits `event` strictly to window-targeted listeners of `label` (never to other windows' `EventTarget::Any` listeners).
pub(crate) fn emit_window<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    event: &str,
    payload: serde_json::Value,
) {
    let _ = app.emit_filter(event, payload, |target| match target {
        EventTarget::WebviewWindow { label: target } | EventTarget::Webview { label: target } => {
            target == label
        }
        _ => false,
    });
}

/// Closing the main window hides it (and stops a recording, `main_window.rs`), the app lives in the menu bar; closing the capture window is the same as Esc.
/// When the journal is not open (recovery mode, no tray icon), closing `main` is allowed so the app does not become a headless zombie.
/// Public so that the IPC tests can send a window a drop (only `main` leaves a token).
pub fn on_window_event<R: Runtime>(window: &tauri::Window<R>, event: &WindowEvent) {
    #[cfg(feature = "screens-driver")]
    crate::screens_driver::on_window_event(window, event);
    match (window.label(), event) {
        (MAIN_LABEL, WindowEvent::CloseRequested { api, .. }) => {
            if window.app_handle().try_state::<Store>().is_some() {
                main_window::on_close_requested(window, api);
            }
        }
        // Files dragged over the main window: the overlay and, on a drop, a token (slice 7). Other windows ignore drops.
        (MAIN_LABEL, WindowEvent::DragDrop(event)) => {
            attachments::on_drag_drop(window.app_handle(), event)
        }
        (CAPTURE_LABEL, WindowEvent::CloseRequested { api, .. }) => {
            api.prevent_close();
            capture::request_hide(window.app_handle());
        }
        // A click into another window or another app: the capture window hides, the draft is saved.
        (CAPTURE_LABEL, WindowEvent::Focused(false)) => {
            capture::on_capture_blur(window.app_handle())
        }
        // The settings window closes completely; a shortcut recording, if in progress, is cancelled.
        (settings_window::SETTINGS_LABEL, WindowEvent::Destroyed) => {
            settings_window::on_destroyed(window.app_handle())
        }
        _ => {}
    }
}
