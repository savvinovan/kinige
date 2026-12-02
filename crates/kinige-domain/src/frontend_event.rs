//! Closed categories for frontend diagnostic events written to the process log (KINIG-48, rule 11).
//! Free-form strings are deliberately absent so user text, file paths or secrets can never enter the log.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A closed category of an unexpected frontend failure recorded in the process log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "FrontendEventCategory.ts")]
pub enum FrontendEventCategory {
    /// An unhandled React render error caught by an `ErrorBoundary`.
    RenderCrash,
    /// Subscribing to a Tauri window event failed.
    EventListenerFailed,
    /// Background refresh of chats, feed or forest failed silently.
    BackgroundRefreshFailed,
    /// Reading or applying startup/live settings failed.
    SettingsSyncFailed,
    /// A background draft or clipboard operation failed.
    DraftOrClipboardFailed,
}

impl FrontendEventCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RenderCrash => "render_crash",
            Self::EventListenerFailed => "event_listener_failed",
            Self::BackgroundRefreshFailed => "background_refresh_failed",
            Self::SettingsSyncFailed => "settings_sync_failed",
            Self::DraftOrClipboardFailed => "draft_or_clipboard_failed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_serialize_to_matching_snake_case_labels() {
        for cat in [
            FrontendEventCategory::RenderCrash,
            FrontendEventCategory::EventListenerFailed,
            FrontendEventCategory::BackgroundRefreshFailed,
            FrontendEventCategory::SettingsSyncFailed,
            FrontendEventCategory::DraftOrClipboardFailed,
        ] {
            let encoded = serde_json::to_string(&cat).unwrap();
            assert_eq!(encoded, format!("\"{}\"", cat.as_str()));
            let decoded: FrontendEventCategory = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, cat);
        }
    }
}
