//! Repeat the local projections when a record comes from another device. The exact group bytes remain the source of truth.

mod media;

pub(super) use media::refresh_parent;

use crate::StoreError;
use crate::error::write_err;
use crate::send::{mark_dirty, write_chat, write_message};
use crate::sync_outbox::Entity;
use kinige_domain::chat::{chat_columns, is_chat_id};
use kinige_domain::groups::{ChatRow, GroupError, MessageRow};
use kinige_domain::hlc;
use kinige_domain::journal::is_valid_journal_date;
use kinige_domain::message_ops::message_columns;
use kinige_domain::rewrite::{group_object, opt_int, req_str};
use kinige_domain::sync::Versioned;
use rusqlite::{OptionalExtension, Transaction};
use serde_json::Value;

pub(crate) enum ProjectionError {
    /// An authenticated peer sent a malformed record. This must be detected before updating any rows for it.
    Invalid,
    Store(StoreError),
}

impl From<StoreError> for ProjectionError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<GroupError> for ProjectionError {
    fn from(_: GroupError) -> Self {
        Self::Invalid
    }
}

pub(crate) fn load_record(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
) -> Result<Option<Versioned>, StoreError> {
    let row: Option<(String, String)> = tx
        .prepare_cached(&format!(
            "SELECT groups_raw, hlc_json FROM {} WHERE id = ?1",
            entity.table(),
        ))
        .map_err(write_err)?
        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()
        .map_err(write_err)?;
    row.map(|(raw, hlcs)| {
        Versioned::from_columns(&raw, &hlcs)
            .map_err(|_| StoreError::Write("could not read a saved sync record".into()))
    })
    .transpose()
}

pub(super) fn project(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    record: &Versioned,
    now_ms: i64,
) -> Result<(), ProjectionError> {
    project_with_known(tx, entity, id, record, now_ms, true).map(|_| ())
}

/// Projects a validated record locally (`server_known = 0`) for export Restore/Merge/Copy.
/// Returns `true` when the row was inserted/updated (`false` only for duplicate ignored revisions).
pub(crate) fn project_local(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    record: &Versioned,
    now_ms: i64,
) -> Result<bool, ProjectionError> {
    project_with_known(tx, entity, id, record, now_ms, false)
}

fn project_with_known(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    record: &Versioned,
    now_ms: i64,
    server_known: bool,
) -> Result<bool, ProjectionError> {
    let (raw, hlcs) = record.to_columns().map_err(|_| ProjectionError::Invalid)?;
    let version = record.schema_version();
    match entity {
        Entity::Chat if is_chat_id(id) => {
            let updated_at = record
                .groups()
                .filter_map(|(_, group)| hlc::parse(&group.hlc).ok())
                .map(|(stamp, _)| stamp.l)
                .max()
                .and_then(|ms| i64::try_from(ms).ok())
                .unwrap_or(now_ms);
            chat(tx, id, raw, hlcs, version, updated_at, server_known)?;
            Ok(true)
        }
        Entity::Message if hlc::is_uuid_v4(id) => {
            message(tx, id, raw, hlcs, version, server_known)?;
            Ok(true)
        }
        Entity::Revision if hlc::is_uuid_v4(id) => {
            revision(tx, id, &raw, &hlcs, version, server_known)
        }
        Entity::Attachment if hlc::is_uuid_v4(id) => {
            media::attachment(tx, id, &raw, &hlcs, version)?;
            Ok(true)
        }
        _ => Err(ProjectionError::Invalid),
    }
}

fn chat(
    tx: &Transaction<'_>,
    id: &str,
    groups_raw: String,
    hlc_json: String,
    schema_version: u32,
    updated_at: i64,
    server_known: bool,
) -> Result<(), ProjectionError> {
    let columns = chat_columns(&groups_raw)?;
    let before = crate::chats::folder_map(tx)?;
    let row = ChatRow {
        id: id.to_string(),
        title: columns.title,
        icon: columns.icon,
        color: columns.color,
        sort_key: columns.sort_key,
        is_inbox: columns.is_inbox,
        ai_excluded: columns.ai_excluded,
        pinned_at: columns.pinned_at,
        archived_at: columns.archived_at,
        created_at: columns.created_at,
        updated_at,
        deleted_at: columns.deleted_at,
        hlc_json,
        schema_version,
        groups_raw,
    };
    write_chat(tx, &row, server_known).map_err(write_err)?;
    crate::chats::mark_folder_changes(tx, &before, &crate::chats::folder_map(tx)?)?;
    Ok(())
}

fn message(
    tx: &Transaction<'_>,
    id: &str,
    groups_raw: String,
    hlc_json: String,
    schema_version: u32,
    server_known: bool,
) -> Result<(), ProjectionError> {
    let c = message_columns(&groups_raw)?;
    if !is_chat_id(&c.chat_id) || !is_valid_journal_date(&c.journal_date) {
        return Err(ProjectionError::Invalid);
    }
    let previous: Option<(String, String, Option<String>)> = tx
        .prepare_cached("SELECT chat_id, journal_date, ext_json FROM message WHERE id = ?1")
        .map_err(write_err)?
        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .optional()
        .map_err(write_err)?;
    let row = MessageRow {
        id: id.to_string(),
        chat_id: c.chat_id,
        body_md: c.body_md,
        journal_date: c.journal_date,
        created_at: c.created_at,
        created_tz: c.created_tz,
        edited_at: c.edited_at,
        is_task: c.is_task,
        task_done_at: c.task_done_at,
        favorite_at: c.favorite_at,
        pinned_at: c.pinned_at,
        reply_to_id: c.reply_to_id,
        origin: c.origin,
        ext_json: c.ext_json,
        deleted_at: c.deleted_at,
        body_base: c.body_base,
        body_supersedes: c.body_supersedes,
        placement_base: c.placement_base,
        placement_supersedes: c.placement_supersedes,
        hlc_json,
        schema_version,
        groups_raw,
    };
    write_message(tx, &row, server_known).map_err(write_err)?;
    if previous.as_ref().and_then(|(_, _, ext)| ext.as_ref()) != row.ext_json.as_ref() {
        crate::ext::remove(tx, id).map_err(write_err)?;
        if let Some(ext) = row
            .ext_json
            .as_deref()
            .and_then(|ext| serde_json::from_str::<Value>(ext).ok())
            && let (Some(src), Some(chat), Some(msg)) = (
                ext.get("src").and_then(Value::as_str),
                ext.get("chat").and_then(Value::as_str),
                ext.get("msg").and_then(Value::as_str),
            )
        {
            crate::ext::insert(tx, src, chat, msg, id).map_err(write_err)?;
        }
    }
    crate::tags::replace_tags(tx, id, &row.body_md).map_err(write_err)?;
    crate::search::reindex(tx, id, &row.body_md).map_err(write_err)?;
    crate::reactions::write_rows(tx, id, &row.groups_raw, &row.hlc_json).map_err(write_err)?;
    if let Some((old_chat, old_day, _)) = previous {
        mark_dirty(tx, &old_chat, &old_day).map_err(write_err)?;
    }
    mark_dirty(tx, &row.chat_id, &row.journal_date).map_err(write_err)?;
    Ok(())
}

pub(crate) fn store_conflict(
    tx: &Transaction<'_>,
    id: &str,
    record: &Versioned,
) -> Result<bool, StoreError> {
    let invalid = || StoreError::Write("could not save a sync conflict".into());
    let (raw, hlcs) = record.to_columns().map_err(|_| invalid())?;
    revision(tx, id, &raw, &hlcs, record.schema_version(), false).map_err(|error| match error {
        ProjectionError::Store(error) => error,
        ProjectionError::Invalid => invalid(),
    })
}

fn revision(
    tx: &Transaction<'_>,
    id: &str,
    raw: &str,
    hlcs: &str,
    version: u32,
    received: bool,
) -> Result<bool, ProjectionError> {
    let core = group_object(raw, "core")?;
    let parent = req_str(&core, "message_id")?;
    let reason = req_str(&core, "reason")?;
    let saved_at = opt_int(&core, "saved_at")?.ok_or(ProjectionError::Invalid)?;
    let snapshot = match core.get("snapshot_json") {
        Some(Value::String(text)) if reason == "conflict" => text.clone(),
        Some(snapshot @ Value::Object(_)) if reason == "edit" => {
            kinige_domain::jcs::canonical_string(snapshot).map_err(|_| ProjectionError::Invalid)?
        }
        _ => return Err(ProjectionError::Invalid),
    };
    if !hlc::is_uuid_v4(&parent) {
        return Err(ProjectionError::Invalid);
    }
    let mode = if received {
        "INSERT OR REPLACE"
    } else {
        "INSERT OR IGNORE"
    };
    let wrote = tx.prepare_cached(&format!(
        "{mode} INTO message_revision (id, message_id, snapshot_json, saved_at, reason, hlc_json, server_known, \
         schema_version, groups_raw) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )).map_err(write_err)?.execute((id, parent, snapshot, saved_at, reason, hlcs, received, version, raw)).map_err(write_err)?;
    Ok(wrote == 1)
}
