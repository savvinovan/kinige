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
use kinige_domain::attachment::{MAX_FILE_BYTES, is_hex64};
use kinige_domain::groups::INBOX_ID;
use kinige_domain::{
    EXPORT_FORMAT_VERSION, ExportImportMode, ExportImportReport, ExportInspectReport,
};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
const MAX_JSONL_BYTES: u64 = 128 * 1024 * 1024;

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
        let display_name = source_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(ExportInspectReport {
            source_dir: display_name,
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
            let mut copied_files: Vec<PathBuf> = Vec::new();
            let outcome = (|| -> Result<ExportImportReport, StoreError> {
                let tx = begin(conn)?;
                if mode == ExportImportMode::Restore && !is_db_empty(&tx)? {
                    return Err(StoreError::ExportRestoreNotEmpty);
                }
                let report =
                    apply_import(&tx, keys, &dirs, &verified, mode, &now, &mut copied_files)?;
                crate::tags::rebuild_all(&tx).map_err(write_err)?;
                crate::ext::rebuild_all(&tx).map_err(write_err)?;
                crate::search::rebuild_all(&tx).map_err(write_err)?;
                crate::reactions::rebuild_all(&tx).map_err(write_err)?;
                crate::stickers::rebuild_all(&tx).map_err(write_err)?;
                mark_all_dirty(&tx).map_err(write_err)?;
                tx.commit().map_err(write_err)?;
                Ok(report)
            })();
            if outcome.is_err() {
                for path in copied_files {
                    let _ = fs::remove_file(path);
                }
            }
            outcome
        })?;
        self.wake_mirror();
        Ok(report)
    }
}

fn is_db_empty(conn: &Connection) -> Result<bool, StoreError> {
    let counts = [
        conn.query_row("SELECT COUNT(*) FROM message", [], |r| r.get::<_, i64>(0)),
        conn.query_row(
            "SELECT COUNT(*) FROM chat WHERE id != ?1",
            [INBOX_ID],
            |r| r.get::<_, i64>(0),
        ),
        conn.query_row("SELECT COUNT(*) FROM attachment", [], |r| {
            r.get::<_, i64>(0)
        }),
        conn.query_row("SELECT COUNT(*) FROM message_revision", [], |r| {
            r.get::<_, i64>(0)
        }),
        conn.query_row("SELECT COUNT(*) FROM tombstone", [], |r| r.get::<_, i64>(0)),
    ];
    for count in counts {
        if count.map_err(read_err)? != 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn verify_export_dir(source_dir: &Path) -> Result<VerifiedExport, StoreError> {
    if !source_dir.is_dir() {
        return Err(StoreError::ExportFormatUnsupported);
    }
    let root_canon =
        fs::canonicalize(source_dir).map_err(|_| StoreError::ExportFormatUnsupported)?;
    let manifest_path = resolve_safe_path(&root_canon, "manifest.json")
        .map_err(|_| StoreError::ExportFormatUnsupported)?;
    let manifest_bytes = read_capped(&manifest_path, MAX_MANIFEST_BYTES)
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
        if !is_hex64(&att.sha256) {
            return Err(StoreError::ExportCorrupted);
        }
        let Ok(expected_size) = u64::try_from(att.byte_size) else {
            return Err(StoreError::ExportCorrupted);
        };
        if expected_size > MAX_FILE_BYTES {
            return Err(StoreError::ExportCorrupted);
        }
        if let Some(rel) = att.export_file.as_deref() {
            if !rel.starts_with("attachments/") {
                return Err(StoreError::ExportCorrupted);
            }
            let Some(manifest_hash) = manifest.files.get(rel) else {
                return Err(StoreError::ExportCorrupted);
            };
            if !manifest_hash.eq_ignore_ascii_case(&att.sha256) {
                return Err(StoreError::ExportCorrupted);
            }
            let abs = resolve_safe_path(&root_canon, rel)?;
            let meta = fs::metadata(&abs).map_err(|_| StoreError::ExportCorrupted)?;
            if !meta.is_file() || meta.len() != expected_size {
                return Err(StoreError::ExportCorrupted);
            }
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

fn read_capped(path: &Path, cap: u64) -> Result<Vec<u8>, StoreError> {
    let file = File::open(path).map_err(|_| StoreError::ExportCorrupted)?;
    let meta = file.metadata().map_err(|_| StoreError::ExportCorrupted)?;
    if !meta.is_file() || meta.len() > cap {
        return Err(StoreError::ExportCorrupted);
    }
    let mut buf = Vec::new();
    file.take(cap.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|_| StoreError::ExportCorrupted)?;
    if u64::try_from(buf.len()).unwrap_or(u64::MAX) > cap {
        return Err(StoreError::ExportCorrupted);
    }
    Ok(buf)
}

fn read_jsonl<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, StoreError> {
    let bytes = read_capped(path, MAX_JSONL_BYTES)?;
    let text = String::from_utf8(bytes).map_err(|_| StoreError::ExportCorrupted)?;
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
