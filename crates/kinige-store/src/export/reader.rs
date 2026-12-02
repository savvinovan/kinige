//! Full journal export verification and `Store::inspect_journal_export` / `import_journal_export` entry points (PRD §16).

use super::apply::apply_import;
use super::{
    AttachmentDump, ChatDump, ExportManifest, FILE_ATTACHMENTS, FILE_CHATS, FILE_MESSAGES,
    FILE_REVISIONS, MessageDump, RevisionDump, resolve_safe_path, sha256_file,
};
use crate::error::{read_err, write_err};
use crate::messages::begin;
use crate::send::mark_all_dirty;
use crate::{Now, Store, StoreError};
use kinige_domain::groups::INBOX_ID;
use kinige_domain::{
    EXPORT_FORMAT_VERSION, ExportImportMode, ExportImportReport, ExportInspectReport,
};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) struct VerifiedExport {
    pub root_canon: PathBuf,
    pub manifest: ExportManifest,
    pub chats: Vec<ChatDump>,
    pub messages: Vec<MessageDump>,
    pub attachments: Vec<AttachmentDump>,
    pub revisions: Vec<RevisionDump>,
}

impl Store {
    /// Inspects and cryptographically verifies (SHA-256) a Kinige export folder without modifying the database.
    pub fn inspect_journal_export(
        &self,
        source_dir: &Path,
    ) -> Result<ExportInspectReport, StoreError> {
        let verified = verify_export_dir(source_dir)?;
        let db_is_empty = self.read(is_db_empty)?;
        Ok(ExportInspectReport {
            source_dir: source_dir.to_string_lossy().into_owned(),
            format_version: verified.manifest.format_version,
            exported_at: verified.manifest.exported_at,
            chats: verified.manifest.counts.chats,
            messages: verified.manifest.counts.messages,
            trash_messages: verified.manifest.counts.trash_messages,
            attachments: verified.manifest.counts.attachments,
            revisions: verified.manifest.counts.revisions,
            db_is_empty,
        })
    }

    /// Imports a verified Kinige export folder in `Restore`, `Merge`, or `Copy` mode (PRD §16).
    pub fn import_journal_export(
        &self,
        source_dir: &Path,
        mode: ExportImportMode,
        now: &Now,
    ) -> Result<ExportImportReport, StoreError> {
        let verified = verify_export_dir(source_dir)?;
        let dirs = self.dirs();
        let now = now.clone();
        let report = self.write_with_sync(move |conn, keys| {
            let tx = begin(conn)?;
            if mode == ExportImportMode::Restore && !is_db_empty(&tx)? {
                return Err(StoreError::ExportRestoreNotEmpty);
            }
            let report = apply_import(&tx, keys, &dirs, &verified, mode, &now)?;
            crate::tags::rebuild_all(&tx).map_err(write_err)?;
            crate::ext::rebuild_all(&tx).map_err(write_err)?;
            crate::search::rebuild_all(&tx).map_err(write_err)?;
            crate::reactions::rebuild_all(&tx).map_err(write_err)?;
            mark_all_dirty(&tx).map_err(write_err)?;
            tx.commit().map_err(write_err)?;
            Ok(report)
        })?;
        self.wake_mirror();
        Ok(report)
    }
}

fn is_db_empty(conn: &Connection) -> Result<bool, StoreError> {
    let msg_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM message", [], |r| r.get(0))
        .map_err(read_err)?;
    let custom_chats: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM chat WHERE id != ?1 AND deleted_at IS NULL",
            [INBOX_ID],
            |r| r.get(0),
        )
        .map_err(read_err)?;
    Ok(msg_count == 0 && custom_chats == 0)
}

fn verify_export_dir(source_dir: &Path) -> Result<VerifiedExport, StoreError> {
    if !source_dir.is_dir() {
        return Err(StoreError::ExportFormatUnsupported);
    }
    let root_canon =
        fs::canonicalize(source_dir).map_err(|_| StoreError::ExportFormatUnsupported)?;
    let manifest_bytes = fs::read(root_canon.join("manifest.json"))
        .map_err(|_| StoreError::ExportFormatUnsupported)?;
    let manifest: ExportManifest =
        serde_json::from_slice(&manifest_bytes).map_err(|_| StoreError::ExportFormatUnsupported)?;
    if manifest.format_version != EXPORT_FORMAT_VERSION {
        return Err(StoreError::ExportFormatUnsupported);
    }
    for required in [FILE_CHATS, FILE_MESSAGES, FILE_ATTACHMENTS, FILE_REVISIONS] {
        if !manifest.files.contains_key(required) {
            return Err(StoreError::ExportCorrupted);
        }
    }
    for (rel, expected_hash) in &manifest.files {
        let abs = resolve_safe_path(&root_canon, rel)?;
        let actual = sha256_file(&abs)?;
        if !actual.eq_ignore_ascii_case(expected_hash) {
            return Err(StoreError::ExportCorrupted);
        }
    }
    let chats: Vec<ChatDump> = read_jsonl(&resolve_safe_path(&root_canon, FILE_CHATS)?)?;
    let messages: Vec<MessageDump> = read_jsonl(&resolve_safe_path(&root_canon, FILE_MESSAGES)?)?;
    let attachments: Vec<AttachmentDump> =
        read_jsonl(&resolve_safe_path(&root_canon, FILE_ATTACHMENTS)?)?;
    let revisions: Vec<RevisionDump> =
        read_jsonl(&resolve_safe_path(&root_canon, FILE_REVISIONS)?)?;
    for att in &attachments {
        if let Some(rel) = att.export_file.as_deref()
            && !manifest.files.contains_key(rel)
        {
            return Err(StoreError::ExportCorrupted);
        }
    }
    Ok(VerifiedExport {
        root_canon,
        manifest,
        chats,
        messages,
        attachments,
        revisions,
    })
}

fn read_jsonl<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, StoreError> {
    let text = fs::read_to_string(path).map_err(|_| StoreError::ExportCorrupted)?;
    let mut rows = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let item = serde_json::from_str(trimmed).map_err(|_| StoreError::ExportCorrupted)?;
        rows.push(item);
    }
    Ok(rows)
}
