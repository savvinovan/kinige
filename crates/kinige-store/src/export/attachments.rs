//! Attachment import for full journal export archives (PRD §16).

use super::{AttachmentDump, resolve_safe_path, safe_ext};
use crate::StoreError;
use crate::attachment::{Dirs, create_private, make_dir, sync_dir};
use crate::error::write_err;
use crate::hlc_state::next_hlc;
use crate::sync_outbox::{Entity, SyncKeys, enqueue_upsert};
use kinige_domain::attachment::{AttachmentKind, NewAttachment, hex_lower, new_attachment};
use kinige_domain::groups::SCHEMA_VERSION;
use kinige_domain::jcs::canonical_string;
use kinige_domain::sync::{Group, Versioned};
use rusqlite::Transaction;
use serde_json::json;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[allow(clippy::too_many_arguments)]
pub(super) fn import_attachment(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    dirs: &Dirs,
    root_canon: &Path,
    att_id: &str,
    message_id: &str,
    att: &AttachmentDump,
    now_ms: i64,
    copied_files: &mut Vec<PathBuf>,
) -> Result<(), StoreError> {
    let kind = AttachmentKind::parse(&att.kind).ok_or(StoreError::ExportCorrupted)?;
    let mut key = [0u8; 32];
    getrandom::fill(&mut key)
        .map_err(|_| StoreError::Internal("the system random source failed".into()))?;
    let blob_key = hex_lower(&key);
    let remote_blob_id = Uuid::now_v7().to_string();
    let hlc = next_hlc(tx, now_ms)?;
    let mut row = new_attachment(
        &NewAttachment {
            id: att_id,
            message_id,
            kind,
            sort_index: att.sort_index,
            sha256: &att.sha256,
            filename: &att.filename,
            mime: &att.mime,
            byte_size: att.byte_size,
            width: att.width,
            height: att.height,
            duration_ms: att.duration_ms,
            remote_blob_id: &remote_blob_id,
            blob_key: &blob_key,
            display_name: att.display_name.as_deref(),
            description: att.description.as_deref(),
            spoiler: att.spoiler,
            sticker: att.sticker,
            sticker_emoji: att.sticker_emoji.as_deref(),
        },
        &hlc,
    )
    .map_err(|_| StoreError::ExportCorrupted)?;

    if let Some(deleted_at) = att.deleted_at {
        let del_hlc = next_hlc(tx, now_ms)?;
        let mut versioned = Versioned::from_columns(&row.groups_raw, &row.hlc_json)
            .map_err(|_| StoreError::ExportCorrupted)?;
        let raw = canonical_string(&json!({ "deleted_at": deleted_at }))
            .map_err(|_| StoreError::ExportCorrupted)?;
        versioned.set(
            "deleted",
            Group {
                hlc: del_hlc,
                sv: SCHEMA_VERSION,
                raw,
            },
        );
        let (groups_raw, hlc_json) = versioned
            .to_columns()
            .map_err(|_| StoreError::ExportCorrupted)?;
        row.groups_raw = groups_raw;
        row.hlc_json = hlc_json;
        row.schema_version = versioned.schema_version();
    }

    tx.execute(
        "INSERT INTO attachment (id, message_id, kind, sort_index, sha256, filename, mime, byte_size, width, height, \
         duration_ms, remote_blob_id, blob_key, deleted_at, hlc_json, server_known, schema_version, groups_raw, \
         display_name, description, spoiler, sticker, sticker_emoji) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 0, ?16, ?17, ?18, ?19, ?20, ?21, ?22)",
        rusqlite::params![
            row.id, row.message_id, row.kind.as_str(), row.sort_index, row.sha256, row.filename,
            row.mime, row.byte_size, row.width, row.height, row.duration_ms, row.remote_blob_id,
            row.blob_key, att.deleted_at, row.hlc_json, row.schema_version, row.groups_raw,
            row.display_name, row.description, row.spoiler, row.sticker, row.sticker_emoji
        ],
    )
    .map_err(write_err)?;

    let ext = safe_ext(&att.filename);
    let stored_name = format!("{att_id}.{ext}");
    let state = if let Some(rel) = att.export_file.as_deref() {
        let src = resolve_safe_path(root_canon, rel)?;
        let dst = copy_private_atomic(dirs, &src, &stored_name)?;
        copied_files.push(dst);
        "local"
    } else {
        "missing"
    };
    tx.execute(
        "INSERT INTO attachment_local (attachment_id, state, file_name) VALUES (?1, ?2, ?3)",
        (att_id, state, stored_name),
    )
    .map_err(write_err)?;

    // Only enqueue sync upsert when the blob exists locally so `prepare_sync_blob_upload` never stalls on a missing file.
    if state == "local" {
        enqueue_upsert(tx, keys, Entity::Attachment, &row.id, now_ms)?;
    }
    Ok(())
}

fn copy_private_atomic(dirs: &Dirs, src: &Path, stored_name: &str) -> Result<PathBuf, StoreError> {
    let tmp_dir = dirs.tmp();
    make_dir(&tmp_dir).map_err(|_| StoreError::ExportWriteFailed)?;
    let part = tmp_dir.join(format!("{}.part", Uuid::new_v4()));
    let dst = dirs.attachments().join(stored_name);

    let result = (|| -> io::Result<()> {
        let mut reader = File::open(src)?;
        let mut writer = create_private(&part)?;
        io::copy(&mut reader, &mut writer)?;
        writer.sync_all()?;
        drop(writer);
        fs::rename(&part, &dst)?;
        sync_dir(&dirs.attachments());
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&part);
        return Err(StoreError::ExportWriteFailed);
    }
    Ok(dst)
}
