//! Shared types for slice 16: full journal export/import (PRD §16), shared media panel, and tag explorer.

use crate::attachment::AttachmentView;
use crate::chat_color::ChatColor;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Largest number of items returned by `list_shared_media`.
pub const MAX_SHARED_MEDIA_LIMIT: u32 = 200;

/// Format version written into `manifest.json` of a Kinige full export (PRD §16).
pub const EXPORT_FORMAT_VERSION: u32 = 1;

/// Result of exporting the full journal to a portable folder (PRD §16).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ExportReport.ts")]
pub struct ExportReport {
    pub output_dir: String,
    #[ts(type = "number")]
    pub chats: i64,
    #[ts(type = "number")]
    pub messages: i64,
    #[ts(type = "number")]
    pub trash_messages: i64,
    #[ts(type = "number")]
    pub attachments: i64,
    #[ts(type = "number")]
    pub revisions: i64,
    #[ts(type = "number")]
    pub missing_files: i64,
}

/// Preview of a validated Kinige export folder before running import (PRD §16).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ExportInspectReport.ts")]
pub struct ExportInspectReport {
    pub source_dir: String,
    pub format_version: u32,
    pub exported_at: String,
    #[ts(type = "number")]
    pub chats: i64,
    #[ts(type = "number")]
    pub messages: i64,
    #[ts(type = "number")]
    pub trash_messages: i64,
    #[ts(type = "number")]
    pub attachments: i64,
    #[ts(type = "number")]
    pub revisions: i64,
    /// True when the current local database has no entries and no non-Inbox chats (`restore` mode is allowed).
    pub db_is_empty: bool,
}

/// Import mode for a Kinige full export (PRD §16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "ExportImportMode.ts")]
pub enum ExportImportMode {
    Restore,
    Merge,
    Copy,
}

/// Result of importing a Kinige full export (PRD §16).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ExportImportReport.ts")]
pub struct ExportImportReport {
    #[ts(type = "number")]
    pub chats_imported: i64,
    #[ts(type = "number")]
    pub messages_imported: i64,
    #[ts(type = "number")]
    pub attachments_imported: i64,
    #[ts(type = "number")]
    pub revisions_imported: i64,
    #[ts(type = "number")]
    pub conflicts: i64,
    #[ts(type = "number")]
    pub skipped: i64,
}

/// Tab filter for the Shared Media drawer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "SharedMediaKind.ts")]
pub enum SharedMediaKind {
    Media,
    Files,
    Voice,
    Links,
}

/// Counts per tab in the Shared Media drawer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "SharedMediaCounts.ts")]
pub struct SharedMediaCounts {
    #[ts(type = "number")]
    pub media: i64,
    #[ts(type = "number")]
    pub files: i64,
    #[ts(type = "number")]
    pub voice: i64,
    #[ts(type = "number")]
    pub links: i64,
}

/// One item in the Shared Media drawer (photo/sticker/GIF, file, voice note, or extracted URL).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "SharedMediaItem.ts")]
pub struct SharedMediaItem {
    pub message_id: String,
    pub chat_id: String,
    pub chat_title: String,
    pub chat_icon: Option<String>,
    pub chat_is_inbox: bool,
    pub chat_color: ChatColor,
    pub journal_date: String,
    #[ts(type = "number")]
    pub created_at: i64,
    pub created_tz: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub attachment: Option<AttachmentView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub url: Option<String>,
    pub snippet: String,
}

/// Page of shared media items plus live per-tab counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "SharedMediaPage.ts")]
pub struct SharedMediaPage {
    pub items: Vec<SharedMediaItem>,
    pub counts: SharedMediaCounts,
    pub has_more: bool,
}

/// One `#tag` entry in the Tag Explorer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "TagSummary.ts")]
pub struct TagSummary {
    pub tag: String,
    #[ts(type = "number")]
    pub count: i64,
}

/// Outcome of renaming / merging a `#tag` across all writable live entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "TagRenameReport.ts")]
pub struct TagRenameReport {
    #[ts(type = "number")]
    pub updated: i64,
    #[ts(type = "number")]
    pub skipped: i64,
}
