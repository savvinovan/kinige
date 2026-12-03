//! Transactional application of a verified Kinige export in `Restore`, `Merge`, or `Copy` mode (PRD §16).

use super::attachments::import_attachment;
use super::reader::VerifiedExport;
use super::sync_merge::{
    advance_clock_from_export, preserve_merge_conflicts, project_local, restamp_copy,
};
use super::{ChatDump, MessageDump, RevisionDump};
use crate::attachment::{Dirs, make_dir};
use crate::error::read_err;
use crate::sync_outbox::{Entity, SyncKeys, enqueue_upsert};
use crate::sync_receive::projection;
use crate::{Now, StoreError};
use kinige_domain::chat::is_chat_id;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::hlc;
use kinige_domain::message_ops::message_columns;
use kinige_domain::sync::{Versioned, merge};
use kinige_domain::{ExportImportMode, ExportImportReport};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use uuid::Uuid;

pub(super) fn apply_import(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    dirs: &Dirs,
    verified: &VerifiedExport,
    mode: ExportImportMode,
    now: &Now,
    copied_files: &mut Vec<PathBuf>,
) -> Result<ExportImportReport, StoreError> {
    if mode != ExportImportMode::Copy {
        advance_clock_from_export(tx, verified, now.ms)?;
    }
    let mut report = ExportImportReport {
        chats_imported: 0,
        messages_imported: 0,
        attachments_imported: 0,
        revisions_imported: 0,
        conflicts: 0,
        skipped: 0,
    };
    let mut chat_map: HashMap<String, String> = HashMap::new();
    let mut msg_map: HashMap<String, String> = HashMap::new();
    let mut valid_msgs: HashSet<String> = HashSet::new();

    for chat in &verified.chats {
        import_chat(tx, keys, chat, mode, now.ms, &mut chat_map, &mut report)?;
    }
    for msg in &verified.messages {
        if !hlc::is_uuid_v4(&msg.id) {
            return Err(StoreError::ExportCorrupted);
        }
        let target_id = if mode == ExportImportMode::Copy {
            Uuid::new_v4().to_string()
        } else {
            msg.id.clone()
        };
        msg_map.insert(msg.id.clone(), target_id);
    }
    for msg in &verified.messages {
        import_message(
            tx,
            keys,
            msg,
            mode,
            now.ms,
            &chat_map,
            &msg_map,
            &mut valid_msgs,
            &mut report,
        )?;
    }

    make_dir(&dirs.attachments()).map_err(|_| StoreError::ExportWriteFailed)?;
    for att in &verified.attachments {
        if !hlc::is_uuid_v4(&att.id) {
            return Err(StoreError::ExportCorrupted);
        }
        let Some(target_msg) = msg_map.get(&att.message_id) else {
            report.skipped += 1;
            continue;
        };
        if !valid_msgs.contains(target_msg) {
            report.skipped += 1;
            continue;
        }
        let target_att_id = if mode == ExportImportMode::Copy {
            Uuid::new_v4().to_string()
        } else {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM attachment WHERE id = ?1)",
                    [&att.id],
                    |r| r.get(0),
                )
                .map_err(read_err)?;
            if exists {
                report.skipped += 1;
                continue;
            }
            att.id.clone()
        };
        import_attachment(
            tx,
            keys,
            dirs,
            &verified.root_canon,
            &target_att_id,
            target_msg,
            att,
            now.ms,
            copied_files,
        )?;
        report.attachments_imported += 1;
    }

    for rev in &verified.revisions {
        import_revision(
            tx,
            keys,
            rev,
            mode,
            now.ms,
            &msg_map,
            &valid_msgs,
            &mut report,
        )?;
    }
    Ok(report)
}

fn import_chat(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    chat: &ChatDump,
    mode: ExportImportMode,
    now_ms: i64,
    chat_map: &mut HashMap<String, String>,
    report: &mut ExportImportReport,
) -> Result<(), StoreError> {
    if !is_chat_id(&chat.id) {
        return Err(StoreError::ExportCorrupted);
    }
    let incoming = Versioned::from_columns(&chat.groups_raw, &chat.hlc_json)
        .map_err(|_| StoreError::ExportCorrupted)?;

    if chat.is_inbox || chat.id == INBOX_ID {
        chat_map.insert(chat.id.clone(), INBOX_ID.to_string());
        if mode == ExportImportMode::Copy {
            return Ok(());
        }
        if let Some(local) = projection::load_record(tx, Entity::Chat, INBOX_ID)? {
            let mut merged = merge(&local, &incoming);
            if let Some(deleted) = local.get("deleted") {
                merged.record.set("deleted", deleted.clone());
                merged.changed = merged.record != local;
            }
            if merged.changed {
                project_local(tx, Entity::Chat, INBOX_ID, &merged.record, now_ms)?;
                enqueue_upsert(tx, keys, Entity::Chat, INBOX_ID, now_ms)?;
            }
        }
        return Ok(());
    }

    if mode == ExportImportMode::Copy {
        let new_id = Uuid::new_v4().to_string();
        let copied = restamp_copy(tx, now_ms, &incoming, |name, val| {
            if name == "core"
                && let Some(obj) = val.as_object_mut()
            {
                obj.insert("is_inbox".into(), Value::Bool(false));
            }
            Ok(())
        })?;
        project_local(tx, Entity::Chat, &new_id, &copied, now_ms)?;
        enqueue_upsert(tx, keys, Entity::Chat, &new_id, now_ms)?;
        chat_map.insert(chat.id.clone(), new_id);
        report.chats_imported += 1;
        return Ok(());
    }

    chat_map.insert(chat.id.clone(), chat.id.clone());
    if let Some(local) = projection::load_record(tx, Entity::Chat, &chat.id)? {
        let merged = merge(&local, &incoming);
        if merged.changed {
            project_local(tx, Entity::Chat, &chat.id, &merged.record, now_ms)?;
            enqueue_upsert(tx, keys, Entity::Chat, &chat.id, now_ms)?;
            report.chats_imported += 1;
        } else {
            report.skipped += 1;
        }
    } else {
        project_local(tx, Entity::Chat, &chat.id, &incoming, now_ms)?;
        enqueue_upsert(tx, keys, Entity::Chat, &chat.id, now_ms)?;
        report.chats_imported += 1;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn import_message(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    msg: &MessageDump,
    mode: ExportImportMode,
    now_ms: i64,
    chat_map: &HashMap<String, String>,
    msg_map: &HashMap<String, String>,
    valid_msgs: &mut HashSet<String>,
    report: &mut ExportImportReport,
) -> Result<(), StoreError> {
    let incoming = Versioned::from_columns(&msg.groups_raw, &msg.hlc_json)
        .map_err(|_| StoreError::ExportCorrupted)?;
    let target_id = msg_map
        .get(&msg.id)
        .cloned()
        .ok_or(StoreError::ExportCorrupted)?;

    if mode == ExportImportMode::Copy {
        let target_chat = chat_map
            .get(&msg.chat_id)
            .cloned()
            .unwrap_or_else(|| INBOX_ID.to_string());
        let target_reply = msg
            .reply_to_id
            .as_ref()
            .and_then(|r| msg_map.get(r).cloned());
        let copied = restamp_copy(tx, now_ms, &incoming, |name, val| {
            if let Some(obj) = val.as_object_mut() {
                match name {
                    "core" => {
                        obj.insert("reply_to_id".into(), json!(target_reply));
                    }
                    "placement" => {
                        obj.insert("chat_id".into(), json!(target_chat));
                        obj.insert("base".into(), Value::Null);
                        obj.insert("supersedes".into(), json!([]));
                        obj.remove("vv");
                    }
                    "body" => {
                        obj.insert("base".into(), Value::Null);
                        obj.insert("supersedes".into(), json!([]));
                        obj.remove("vv");
                    }
                    _ => {}
                }
            }
            Ok(())
        })?;
        project_local(tx, Entity::Message, &target_id, &copied, now_ms)?;
        enqueue_upsert(tx, keys, Entity::Message, &target_id, now_ms)?;
        valid_msgs.insert(target_id);
        report.messages_imported += 1;
        return Ok(());
    }

    let (raw, _) = incoming
        .to_columns()
        .map_err(|_| StoreError::ExportCorrupted)?;
    let cols = message_columns(&raw).map_err(|_| StoreError::ExportCorrupted)?;
    let chat_exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM chat WHERE id = ?1)",
            [&cols.chat_id],
            |r| r.get(0),
        )
        .map_err(read_err)?;
    if !chat_exists {
        return Err(StoreError::ExportCorrupted);
    }

    if let Some(local) = projection::load_record(tx, Entity::Message, &target_id)? {
        let merged = merge(&local, &incoming);
        let known: bool = tx
            .query_row(
                "SELECT server_known FROM message WHERE id = ?1",
                [&target_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(read_err)?
            .unwrap_or(false);
        if merged.changed {
            project_local(tx, Entity::Message, &target_id, &merged.record, now_ms)?;
            enqueue_upsert(tx, keys, Entity::Message, &target_id, now_ms)?;
        }
        let preserved =
            preserve_merge_conflicts(tx, keys, &target_id, known, &merged.contests, now_ms)?;
        report.conflicts += preserved;
        if merged.changed {
            if preserved == 0 {
                report.messages_imported += 1;
            }
        } else if preserved == 0 {
            report.skipped += 1;
        }
        valid_msgs.insert(target_id);
    } else {
        project_local(tx, Entity::Message, &target_id, &incoming, now_ms)?;
        enqueue_upsert(tx, keys, Entity::Message, &target_id, now_ms)?;
        valid_msgs.insert(target_id);
        report.messages_imported += 1;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn import_revision(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    rev: &RevisionDump,
    mode: ExportImportMode,
    now_ms: i64,
    msg_map: &HashMap<String, String>,
    valid_msgs: &HashSet<String>,
    report: &mut ExportImportReport,
) -> Result<(), StoreError> {
    if !hlc::is_uuid_v4(&rev.id) {
        return Err(StoreError::ExportCorrupted);
    }
    let Some(target_msg) = msg_map.get(&rev.message_id) else {
        return Ok(());
    };
    if !valid_msgs.contains(target_msg) {
        return Ok(());
    }
    let incoming = Versioned::from_columns(&rev.groups_raw, &rev.hlc_json)
        .map_err(|_| StoreError::ExportCorrupted)?;
    let (rev_id, record) = if mode == ExportImportMode::Copy {
        let copied = restamp_copy(tx, now_ms, &incoming, |name, val| {
            if name == "core"
                && let Some(obj) = val.as_object_mut()
            {
                obj.insert("message_id".into(), json!(target_msg));
            }
            Ok(())
        })?;
        (Uuid::new_v4().to_string(), copied)
    } else {
        (rev.id.clone(), incoming)
    };
    if project_local(tx, Entity::Revision, &rev_id, &record, now_ms)? {
        enqueue_upsert(tx, keys, Entity::Revision, &rev_id, now_ms)?;
        report.revisions_imported += 1;
    }
    Ok(())
}
