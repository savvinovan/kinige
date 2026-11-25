//! The sync status sent to the main window. It contains no tokens, keys or recovery words.

use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "SyncStatus.ts")]
pub enum SyncStatus {
    #[default]
    Local,
    Connecting,
    Pulling,
    Preparing,
    Syncing,
    Current,
    Offline,
    LoginRequired,
    Deleted,
    ClockSkew,
    UpdateRequired,
    Blocked,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "SyncView.ts")]
pub struct SyncView {
    pub status: SyncStatus,
    pub login: Option<String>,
    pub server: Option<String>,
    pub file_credentials: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "RecoveryKitStatus.ts")]
pub enum RecoveryKitStatus {
    None,
    Unsaved,
    Saved,
}
