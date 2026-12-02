//! Types for slice 14 & 15 feed power features: version history, batch actions, smart views, and app updates.

use crate::api::MessageView;
use crate::chat_color::ChatColor;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Largest number of entry ids accepted in a single batch command (`delete_messages`, `restore_messages`, `move_messages`).
pub const MAX_BATCH_IDS: usize = 500;

/// Largest number of entries returned by a smart view query (`list_smart_entries`).
pub const MAX_SMART_LIMIT: u32 = 200;

/// Largest number of pinned messages returned for a single chat (`list_pinned_messages`).
pub const MAX_PINNED_MESSAGES: u32 = 50;

/// Largest number of local forest reread dates retained in `app_setting.forest_reread_days`.
pub const MAX_FOREST_REREAD_DAYS: usize = 2000;

/// Which cross-chat smart view to query (slice 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "SmartViewKind.ts")]
pub enum SmartViewKind {
    Favorites,
    TasksOpen,
    TasksDone,
    TasksAll,
}

/// One entry in a cross-chat smart view (favorites or tasks).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "SmartEntry.ts")]
pub struct SmartEntry {
    pub message: MessageView,
    pub chat_title: String,
    pub chat_icon: Option<String>,
    pub chat_is_inbox: bool,
    pub chat_color: ChatColor,
}

/// Cross-chat smart view response plus live sidebar badge counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "SmartViewPage.ts")]
pub struct SmartViewPage {
    pub items: Vec<SmartEntry>,
    #[ts(type = "number")]
    pub favorites_count: i64,
    #[ts(type = "number")]
    pub open_tasks_count: i64,
    pub has_more: bool,
}

/// Available app update returned by `check_for_update` (slice 15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "UpdateInfo.ts")]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    pub body: Option<String>,
    pub date: Option<String>,
}

/// One saved past version of an entry (from `message_revision`), newest first in `list_message_revisions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "MessageRevisionView.ts")]
pub struct MessageRevisionView {
    pub id: String,
    /// UTC timestamp when the revision was saved (ms).
    #[ts(type = "number")]
    pub saved_at: i64,
    /// `"edit"` or `"conflict"`.
    pub reason: String,
    /// Entry Markdown body captured in the snapshot.
    pub body_md: String,
}

#[cfg(test)]
mod tests {
    use crate::groups::{INBOX_ID, NewMessage, new_message};
    use crate::history::{edit_revision, snapshot_body_md};
    use serde_json::json;

    #[test]
    fn snapshot_body_md_reads_edit_and_conflict_revisions_and_rejects_garbage() {
        let created = new_message(
            &NewMessage {
                id: "00000000-0000-4000-8000-000000000010",
                chat_id: INBOX_ID,
                body_md: "Original note **bold**",
                journal_date: "2026-10-21",
                created_at: 1_700_000_000_000,
                created_tz: "UTC",
            },
            "0000000000001-00000-5f0c3e2a-9b1d-4c7e-8a64-0d2f1b3c4e5f",
        )
        .unwrap();
        let rev = edit_revision(
            "00000000-0000-4000-8000-000000000011",
            &created.id,
            &created.groups_raw,
            &created.hlc_json,
            1_700_000_001_000,
            "0000000000002-00000-5f0c3e2a-9b1d-4c7e-8a64-0d2f1b3c4e5f",
        )
        .unwrap();
        assert_eq!(
            snapshot_body_md(&rev.snapshot_json).as_deref(),
            Some("Original note **bold**")
        );

        let conflict = json!({
            "g": "body",
            "sv": 1,
            "raw": r#"{"body_md":"Conflicting text"}"#,
        })
        .to_string();
        assert_eq!(
            snapshot_body_md(&conflict).as_deref(),
            Some("Conflicting text")
        );

        let future = json!({
            "g": "body",
            "sv": 999,
            "raw": r#"{"body_md":"Future"}"#,
        })
        .to_string();
        assert_eq!(snapshot_body_md(&future), None);
        assert_eq!(snapshot_body_md("not json"), None);
    }
}
