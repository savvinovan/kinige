//! Attachment import for full journal export archives (PRD §16).

use super::{AttachmentDump, resolve_safe_path, safe_ext};
use crate::StoreError;
use crate::attachment::Dirs;
use crate::error::write_err;
use crate::hlc_state::next_hlc;
use crate::sync_outbox::{Entity, SyncKeys, enqueue_upsert};
use kinige_domain::attachment::{AttachmentKind, NewAttachment, hex_lower, new_attachment};
use rusqlite::Transaction;
use std::fs;
use std::path::Path;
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
) -> Result<(), StoreError> {
    let kind = AttachmentKind::parse(&att.kind).unwrap_or(AttachmentKind::File);
    let mut key = [0u8; 32];
    getrandom::fill(&mut key)
        .map_err(|_| StoreError::Internal("the system random source failed".into()))?;
    let blob_key = hex_lower(&key);
    let remote_blob_id = Uuid::now_v7().to_string();
    let hlc = next_hlc(tx, now_ms)?;
    let row = new_attachment(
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
    )?;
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
        let dst = dirs.attachments().join(&stored_name);
        fs::copy(&src, &dst).map_err(|_| StoreError::ExportWriteFailed)?;
        "local"
    } else {
        "missing"
    };
    tx.execute(
        "INSERT INTO attachment_local (attachment_id, state, file_name) VALUES (?1, ?2, ?3)",
        (att_id, state, stored_name),
    )
    .map_err(write_err)?;
    enqueue_upsert(tx, keys, Entity::Attachment, &row.id, now_ms)?;
    Ok(())
}
