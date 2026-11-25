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
    ClockWarning,
    ClockBehind,
    MediaQuota,
    MediaUnavailable,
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

#[derive(Debug, Clone, Serialize, serde::Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "QuarantineCursor.ts")]
pub struct QuarantineCursor {
    #[ts(type = "number")]
    pub created_at: i64,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "QuarantineEntry.ts")]
pub struct QuarantineEntry {
    pub cursor: QuarantineCursor,
    pub entity: QuarantineEntity,
    pub reason: String,
    pub label: Option<String>,
    pub can_restore: bool,
}

#[derive(Debug, Clone, Copy, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "QuarantineEntity.ts")]
pub enum QuarantineEntity {
    Chat,
    Message,
    Attachment,
    MessageRevision,
    Unknown,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export, export_to = "ConflictVersion.ts")]
pub enum ConflictVersion {
    Text {
        id: String,
        markdown: String,
    },
    Placement {
        id: String,
        journal_date: String,
        chat_title: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ConflictPage.ts")]
pub struct ConflictPage {
    pub versions: Vec<ConflictVersion>,
    pub next: Option<String>,
}
