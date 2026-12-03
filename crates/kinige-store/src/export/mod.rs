//! Portable full journal export & import (PRD §16, slice 16).
//!
//! Layout:
//! ```text
//! kinige-export-YYYY-MM-DD/
//! ├── manifest.json                 # format_version, app_version, exported_at, counts, SHA-256 of every file
//! ├── data/chats.jsonl              # all non-purged chats (including trashed with deleted_at)
//! ├── data/messages.jsonl           # all non-purged messages (including trashed with deleted_at)
//! ├── data/attachments.jsonl        # all non-purged attachments (without secret remote_blob_id / blob_key)
//! ├── data/revisions.jsonl          # all message_revision rows
//! ├── chats/<chat-slug>/YYYY-MM.md  # readable Markdown by month (live entries in live chats only)
//! └── attachments/<sha256>.<ext>    # deduplicated local attachment files
//! ```

mod apply;
mod attachments;
mod reader;
mod sync_merge;
mod writer;

use crate::StoreError;
use kinige_domain::attachment::hex_lower;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub(crate) const FILE_CHATS: &str = "data/chats.jsonl";
pub(crate) const FILE_MESSAGES: &str = "data/messages.jsonl";
pub(crate) const FILE_ATTACHMENTS: &str = "data/attachments.jsonl";
pub(crate) const FILE_REVISIONS: &str = "data/revisions.jsonl";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ExportManifest {
    pub format_version: u32,
    pub app_version: String,
    pub exported_at: String,
    pub counts: ExportCounts,
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ExportCounts {
    pub chats: i64,
    pub messages: i64,
    pub trash_messages: i64,
    pub attachments: i64,
    pub revisions: i64,
    pub missing_files: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ChatDump {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    pub sort_key: String,
    pub is_inbox: bool,
    pub ai_excluded: bool,
    pub pinned_at: Option<i64>,
    pub archived_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
    pub hlc_json: String,
    pub schema_version: u32,
    pub groups_raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct MessageDump {
    pub id: String,
    pub chat_id: String,
    pub body_md: String,
    pub journal_date: String,
    pub created_at: i64,
    pub created_tz: String,
    pub edited_at: Option<i64>,
    pub is_task: bool,
    pub task_done_at: Option<i64>,
    pub favorite_at: Option<i64>,
    pub pinned_at: Option<i64>,
    pub reply_to_id: Option<String>,
    pub origin: String,
    pub ext_json: Option<String>,
    pub deleted_at: Option<i64>,
    pub body_base: Option<String>,
    pub body_supersedes: String,
    pub placement_base: Option<String>,
    pub placement_supersedes: String,
    pub hlc_json: String,
    pub schema_version: u32,
    pub groups_raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AttachmentDump {
    pub id: String,
    pub message_id: String,
    pub kind: String,
    pub sort_index: u32,
    pub sha256: String,
    pub filename: String,
    pub mime: String,
    pub byte_size: i64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<i64>,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub spoiler: bool,
    pub sticker: bool,
    pub sticker_emoji: Option<String>,
    pub deleted_at: Option<i64>,
    pub export_file: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct RevisionDump {
    pub id: String,
    pub message_id: String,
    pub snapshot_json: String,
    pub saved_at: i64,
    pub reason: String,
    pub hlc_json: String,
    pub schema_version: u32,
    pub groups_raw: String,
}

/// Validates a relative path from `manifest.json` (no traversal, no absolute path, no backslash, no NUL)
/// and ensures its canonical path stays strictly inside `root_canon`.
pub(crate) fn resolve_safe_path(root_canon: &Path, rel: &str) -> Result<PathBuf, StoreError> {
    if rel.is_empty() || rel.contains('\\') || rel.contains('\0') {
        return Err(StoreError::ExportCorrupted);
    }
    let rel_path = Path::new(rel);
    let mut depth = 0usize;
    for comp in rel_path.components() {
        match comp {
            Component::Normal(_) => depth += 1,
            _ => return Err(StoreError::ExportCorrupted),
        }
    }
    if depth == 0 {
        return Err(StoreError::ExportCorrupted);
    }
    let joined = root_canon.join(rel_path);
    let canon = fs::canonicalize(&joined).map_err(|_| StoreError::ExportCorrupted)?;
    if !canon.starts_with(root_canon) || !canon.is_file() {
        return Err(StoreError::ExportCorrupted);
    }
    Ok(canon)
}

pub(crate) fn sha256_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex_lower(&digest)
}

pub(crate) fn sha256_file(path: &Path) -> Result<String, StoreError> {
    let mut file = File::open(path).map_err(|_| StoreError::ExportCorrupted)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|_| StoreError::ExportCorrupted)?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            hasher.update(chunk);
        }
    }
    let digest = hasher.finalize();
    Ok(hex_lower(&digest))
}

pub(crate) fn safe_slug(title: &str, fallback_id: &str, is_inbox: bool) -> String {
    if is_inbox {
        return "inbox".to_string();
    }
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in title.trim().chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                slug.push(lower);
            }
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.chars().count() >= 48 {
            break;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        let prefix: String = fallback_id.chars().take(8).collect();
        format!("chat-{prefix}")
    } else {
        slug
    }
}

pub(crate) fn safe_ext(filename: &str) -> String {
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e)
        .unwrap_or("bin")
        .to_ascii_lowercase();
    if (1..=10).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
        ext
    } else {
        "bin".to_string()
    }
}

pub(crate) fn unique_export_dir(dest_dir: &Path, date_str: &str) -> Result<PathBuf, StoreError> {
    let base = format!("kinige-export-{date_str}");
    let first = dest_dir.join(&base);
    match fs::create_dir(&first) {
        Ok(()) => return Ok(first),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(StoreError::ExportWriteFailed),
    }
    for n in 2..=999u32 {
        let candidate = dest_dir.join(format!("{base}-{n}"));
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(StoreError::ExportWriteFailed),
        }
    }
    Err(StoreError::ExportWriteFailed)
}

pub(crate) fn format_utc_iso(ms: i64) -> String {
    jiff::Timestamp::from_second(ms.div_euclid(1000))
        .map_or_else(|_| "1970-01-01T00:00:00Z".into(), |ts| ts.to_string())
}
