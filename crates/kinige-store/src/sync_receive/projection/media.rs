//! Attachment metadata is available before the blob arrives. An old local file is usable only for the same content.

use super::ProjectionError;
use crate::error::write_err;
use crate::send::mark_dirty;
use kinige_domain::attachment::{
    AttachmentKind, MAX_DURATION_MS, MAX_FILE_BYTES, MAX_PER_ENTRY, StickerCore, is_hex64,
    is_uuid_v7, read_details, read_sticker, sanitize_filename,
};
use kinige_domain::hlc::is_uuid_v4;
use kinige_domain::rewrite::{group_object, opt_int, opt_str, req_str};
use rusqlite::{OptionalExtension, Transaction};

pub(super) fn attachment(
    tx: &Transaction<'_>,
    id: &str,
    raw: &str,
    hlcs: &str,
    version: u32,
) -> Result<(), ProjectionError> {
    let core = group_object(raw, "core")?;
    let order = group_object(raw, "order")?;
    let deleted = group_object(raw, "deleted")?;
    let parent = req_str(&core, "message_id")?;
    let kind = AttachmentKind::parse(&req_str(&core, "kind")?).ok_or(ProjectionError::Invalid)?;
    let filename = req_str(&core, "filename")?;
    let mime = req_str(&core, "mime")?;
    let sha256 = req_str(&core, "sha256")?;
    let blob_id = req_str(&core, "remote_blob_id")?;
    let blob_key = req_str(&core, "blob_key")?;
    let byte_size = opt_int(&core, "byte_size")?.ok_or(ProjectionError::Invalid)?;
    let width = opt_int(&core, "width")?
        .map(u32::try_from)
        .transpose()
        .map_err(|_| ProjectionError::Invalid)?;
    let height = opt_int(&core, "height")?
        .map(u32::try_from)
        .transpose()
        .map_err(|_| ProjectionError::Invalid)?;
    let duration_ms = opt_int(&core, "duration_ms")?;
    let sort_index = opt_int(&order, "sort_index")?.ok_or(ProjectionError::Invalid)?;
    let deleted_at = opt_int(&deleted, "deleted_at")?;
    let url = opt_str(&core, "url")?;
    let link_title = opt_str(&core, "link_title")?;
    let link_site = opt_str(&core, "link_site")?;
    if !is_uuid_v4(&parent)
        || !is_uuid_v7(&blob_id)
        || !is_hex64(&blob_key)
        || !is_hex64(&sha256)
        || filename.is_empty()
        || sanitize_filename(&filename) != filename
        || mime.is_empty()
        || mime.len() > 255
        || mime.chars().any(char::is_control)
        || !u64::try_from(byte_size).is_ok_and(|bytes| bytes <= MAX_FILE_BYTES)
        || !usize::try_from(sort_index).is_ok_and(|index| index < MAX_PER_ENTRY)
        || (kind != AttachmentKind::Image && (width.is_some() || height.is_some()))
        || duration_ms.is_some_and(|ms| {
            !matches!(kind, AttachmentKind::Audio | AttachmentKind::Video)
                || !(0..=MAX_DURATION_MS).contains(&ms)
        })
    {
        return Err(ProjectionError::Invalid);
    }
    let details = read_details(kind, &filename, raw, hlcs);
    let sticker = read_sticker(
        &StickerCore {
            kind,
            mime: &mime,
            width,
            height,
            byte_size,
        },
        raw,
        hlcs,
    );
    let previous: Option<(String, String)> = tx
        .prepare_cached("SELECT message_id, sha256 FROM attachment WHERE id = ?1")
        .map_err(write_err)?
        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()
        .map_err(write_err)?;
    tx.prepare_cached(
        "INSERT OR REPLACE INTO attachment (id, message_id, kind, sort_index, sha256, filename, mime, byte_size, \
         width, height, duration_ms, url, link_title, link_site, remote_blob_id, blob_key, deleted_at, hlc_json, \
         server_known, schema_version, groups_raw, display_name, description, spoiler, sticker, sticker_emoji) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, 1, \
                 ?19, ?20, ?21, ?22, ?23, ?24, ?25)",
    ).map_err(write_err)?.execute(rusqlite::params![id, parent, kind.as_str(), sort_index, sha256, filename, mime,
        byte_size, width, height, duration_ms, url, link_title, link_site, blob_id, blob_key, deleted_at, hlcs,
        version, raw, details.display_name, details.description, details.spoiler, sticker.sticker, sticker.emoji,
    ]).map_err(write_err)?;
    if let Some((old_parent, old_hash)) = previous {
        if old_hash != sha256 {
            tx.execute(
                "DELETE FROM attachment_local WHERE attachment_id = ?1",
                [id],
            )
            .map_err(write_err)?;
        }
        if old_parent != parent {
            refresh_parent(tx, &old_parent)?;
        }
    }
    refresh_parent(tx, &parent)
}

pub(in crate::sync_receive) fn refresh_parent(
    tx: &Transaction<'_>,
    parent: &str,
) -> Result<(), ProjectionError> {
    let row: Option<(String, String, String)> = tx
        .prepare_cached("SELECT chat_id, journal_date, body_md FROM message WHERE id = ?1")
        .map_err(write_err)?
        .query_row([parent], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .optional()
        .map_err(write_err)?;
    if let Some((chat, date, body)) = row {
        crate::search::reindex(tx, parent, &body).map_err(write_err)?;
        mark_dirty(tx, &chat, &date).map_err(write_err)?;
    }
    Ok(())
}
