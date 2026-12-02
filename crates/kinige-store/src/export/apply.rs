//! Transactional application of a verified Kinige export in `Restore`, `Merge`, or `Copy` mode (PRD §16).

use super::attachments::import_attachment;
use super::reader::VerifiedExport;
use super::{ChatDump, MessageDump};
use crate::attachment::{Dirs, make_dir};
use crate::error::{read_err, write_err};
use crate::hlc_state::next_hlc;
use crate::message_body::replace_body_without_revision;
use crate::messages::{apply, load};
use crate::sync_outbox::{Entity, SyncKeys, enqueue_upsert};
use crate::{Now, StoreError};
use kinige_domain::chat::{NewChat, new_chat};
use kinige_domain::groups::{INBOX_ID, NewMessage, new_message, new_reply_message};
use kinige_domain::history::conflict_revision;
use kinige_domain::message_ops::{self, FlagChange};
use kinige_domain::{ExportImportMode, ExportImportReport};
use rusqlite::{OptionalExtension, Transaction};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub(super) fn apply_import(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    dirs: &Dirs,
    verified: &VerifiedExport,
    mode: ExportImportMode,
    now: &Now,
) -> Result<ExportImportReport, StoreError> {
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
            now,
            &chat_map,
            &msg_map,
            &mut valid_msgs,
            &mut report,
        )?;
    }

    make_dir(&dirs.attachments()).map_err(|_| StoreError::ExportWriteFailed)?;
    for att in &verified.attachments {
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
        )?;
        report.attachments_imported += 1;
    }

    for rev in &verified.revisions {
        let Some(target_msg) = msg_map.get(&rev.message_id) else {
            continue;
        };
        if !valid_msgs.contains(target_msg) {
            continue;
        }
        let rev_id = if mode == ExportImportMode::Copy {
            Uuid::new_v4().to_string()
        } else {
            rev.id.clone()
        };
        let inserted = tx
            .execute(
                "INSERT OR IGNORE INTO message_revision \
                 (id, message_id, snapshot_json, saved_at, reason, hlc_json, server_known, schema_version, groups_raw) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8)",
                rusqlite::params![
                    rev_id,
                    target_msg,
                    rev.snapshot_json,
                    rev.saved_at,
                    rev.reason,
                    rev.hlc_json,
                    rev.schema_version,
                    rev.groups_raw,
                ],
            )
            .map_err(write_err)?;
        if inserted > 0 {
            enqueue_upsert(tx, keys, Entity::Revision, &rev_id, now.ms)?;
            report.revisions_imported += 1;
        }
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
    if chat.is_inbox || chat.id == INBOX_ID {
        chat_map.insert(chat.id.clone(), INBOX_ID.to_string());
        return Ok(());
    }
    if mode == ExportImportMode::Copy {
        let new_id = Uuid::new_v4().to_string();
        let hlc = next_hlc(tx, now_ms)?;
        let row = new_chat(
            &NewChat {
                id: &new_id,
                title: &chat.title,
                icon: chat.icon.as_deref().unwrap_or("💬"),
                sort_key: &chat.sort_key,
                created_at: chat.created_at,
            },
            &hlc,
        )?;
        tx.execute(
            "INSERT INTO chat (id, title, icon, color, sort_key, is_inbox, ai_excluded, pinned_at, \
             archived_at, created_at, updated_at, deleted_at, hlc_json, server_known, schema_version, groups_raw) \
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, ?13, ?14)",
            rusqlite::params![
                row.id, row.title, row.icon, chat.color, row.sort_key, i64::from(chat.ai_excluded),
                chat.pinned_at, chat.archived_at, row.created_at, row.updated_at, chat.deleted_at,
                row.hlc_json, row.schema_version, row.groups_raw
            ],
        )
        .map_err(write_err)?;
        enqueue_upsert(tx, keys, Entity::Chat, &new_id, now_ms)?;
        chat_map.insert(chat.id.clone(), new_id);
        report.chats_imported += 1;
        return Ok(());
    }
    chat_map.insert(chat.id.clone(), chat.id.clone());
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM chat WHERE id = ?1)",
            [&chat.id],
            |r| r.get(0),
        )
        .map_err(read_err)?;
    if exists {
        report.skipped += 1;
        return Ok(());
    }
    tx.execute(
        "INSERT INTO chat (id, title, icon, color, sort_key, is_inbox, ai_excluded, pinned_at, \
         archived_at, created_at, updated_at, deleted_at, hlc_json, server_known, schema_version, groups_raw) \
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, ?13, ?14)",
        rusqlite::params![
            chat.id, chat.title, chat.icon, chat.color, chat.sort_key, i64::from(chat.ai_excluded),
            chat.pinned_at, chat.archived_at, chat.created_at, chat.updated_at, chat.deleted_at,
            chat.hlc_json, chat.schema_version, chat.groups_raw
        ],
    )
    .map_err(write_err)?;
    enqueue_upsert(tx, keys, Entity::Chat, &chat.id, now_ms)?;
    report.chats_imported += 1;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn import_message(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    msg: &MessageDump,
    mode: ExportImportMode,
    now: &Now,
    chat_map: &HashMap<String, String>,
    msg_map: &HashMap<String, String>,
    valid_msgs: &mut HashSet<String>,
    report: &mut ExportImportReport,
) -> Result<(), StoreError> {
    let target_chat = chat_map
        .get(&msg.chat_id)
        .cloned()
        .unwrap_or_else(|| INBOX_ID.to_string());
    let target_id = msg_map
        .get(&msg.id)
        .cloned()
        .unwrap_or_else(|| msg.id.clone());
    let target_reply = msg
        .reply_to_id
        .as_ref()
        .and_then(|r| msg_map.get(r).cloned());

    if mode == ExportImportMode::Copy {
        insert_copied_message(
            tx,
            keys,
            &target_id,
            &target_chat,
            target_reply.as_deref(),
            msg,
            now.ms,
        )?;
        valid_msgs.insert(target_id);
        report.messages_imported += 1;
        return Ok(());
    }

    let existing: Option<(String, Option<i64>)> = tx
        .query_row(
            "SELECT body_md, edited_at FROM message WHERE id = ?1",
            [&target_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(read_err)?;
    match existing {
        None => {
            tx.execute(
                "INSERT INTO message (id, chat_id, body_md, journal_date, created_at, created_tz, edited_at, \
                 is_task, task_done_at, favorite_at, pinned_at, reply_to_id, origin, ext_json, deleted_at, \
                 body_base, body_supersedes, placement_base, placement_supersedes, hlc_json, server_known, \
                 schema_version, groups_raw) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, 0, ?21, ?22)",
                rusqlite::params![
                    msg.id, target_chat, msg.body_md, msg.journal_date, msg.created_at, msg.created_tz,
                    msg.edited_at, i64::from(msg.is_task), msg.task_done_at, msg.favorite_at, msg.pinned_at,
                    msg.reply_to_id, msg.origin, msg.ext_json, msg.deleted_at, msg.body_base,
                    msg.body_supersedes, msg.placement_base, msg.placement_supersedes, msg.hlc_json,
                    msg.schema_version, msg.groups_raw
                ],
            )
            .map_err(write_err)?;
            enqueue_upsert(tx, keys, Entity::Message, &target_id, now.ms)?;
            valid_msgs.insert(target_id);
            report.messages_imported += 1;
        }
        Some((existing_body, existing_edited)) => {
            valid_msgs.insert(target_id.clone());
            if existing_body == msg.body_md {
                report.skipped += 1;
            } else {
                resolve_merge_conflict(tx, keys, &target_id, existing_edited, msg, now)?;
                report.conflicts += 1;
            }
        }
    }
    Ok(())
}

fn insert_copied_message(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    new_id: &str,
    chat_id: &str,
    reply_to_id: Option<&str>,
    src: &MessageDump,
    now_ms: i64,
) -> Result<(), StoreError> {
    let hlc = next_hlc(tx, now_ms)?;
    let input = NewMessage {
        id: new_id,
        chat_id,
        body_md: &src.body_md,
        journal_date: &src.journal_date,
        created_at: src.created_at,
        created_tz: &src.created_tz,
    };
    let row = match reply_to_id {
        Some(target) => new_reply_message(&input, target, &hlc)?,
        None => new_message(&input, &hlc)?,
    };
    tx.execute(
        "INSERT INTO message (id, chat_id, body_md, journal_date, created_at, created_tz, edited_at, \
         is_task, task_done_at, favorite_at, pinned_at, reply_to_id, origin, ext_json, deleted_at, \
         body_base, body_supersedes, placement_base, placement_supersedes, hlc_json, server_known, \
         schema_version, groups_raw) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, 0, NULL, NULL, NULL, ?7, ?8, NULL, NULL, \
         NULL, '[]', NULL, '[]', ?9, 0, ?10, ?11)",
        rusqlite::params![
            row.id, row.chat_id, row.body_md, row.journal_date, row.created_at, row.created_tz,
            row.reply_to_id, row.origin, row.hlc_json, row.schema_version, row.groups_raw
        ],
    )
    .map_err(write_err)?;

    for (change, ts) in [
        src.is_task.then_some((FlagChange::Task(true), now_ms)),
        src.task_done_at.map(|ts| (FlagChange::TaskDone(true), ts)),
        src.favorite_at.map(|ts| (FlagChange::Favorite(true), ts)),
        src.pinned_at.map(|ts| (FlagChange::Pinned(true), ts)),
    ]
    .into_iter()
    .flatten()
    {
        let loaded = load(tx, new_id)?;
        let fh = next_hlc(tx, now_ms)?;
        let rewritten = message_ops::change_flag(&loaded.groups(), change, ts, &fh)?;
        apply(tx, keys, new_id, &rewritten, now_ms)?;
    }
    if let Some(del) = src.deleted_at {
        let loaded = load(tx, new_id)?;
        let dh = next_hlc(tx, now_ms)?;
        let rewritten = message_ops::set_deleted(&loaded.groups(), Some(del), &dh)?;
        apply(tx, keys, new_id, &rewritten, now_ms)?;
    } else {
        enqueue_upsert(tx, keys, Entity::Message, new_id, now_ms)?;
    }
    Ok(())
}

fn resolve_merge_conflict(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    message_id: &str,
    existing_edited: Option<i64>,
    incoming: &MessageDump,
    now: &Now,
) -> Result<(), StoreError> {
    let incoming_wins = incoming.edited_at.unwrap_or(incoming.created_at)
        > existing_edited.unwrap_or(incoming.created_at);
    let (loser_groups, loser_hlc) = if incoming_wins {
        let loaded = load(tx, message_id)?;
        let snap = (loaded.groups_raw.clone(), loaded.hlc_json.clone());
        replace_body_without_revision(tx, keys, &loaded, &incoming.body_md, now)?;
        snap
    } else {
        (incoming.groups_raw.clone(), incoming.hlc_json.clone())
    };
    let rev_id = Uuid::new_v4().to_string();
    let rev_hlc = next_hlc(tx, now.ms)?;
    let rev = conflict_revision(
        &rev_id,
        message_id,
        &loser_groups,
        &loser_hlc,
        now.ms,
        &rev_hlc,
    )?;
    tx.execute(
        "INSERT INTO message_revision \
         (id, message_id, snapshot_json, saved_at, reason, hlc_json, server_known, schema_version, groups_raw) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8)",
        rusqlite::params![
            rev.id, rev.message_id, rev.snapshot_json, rev.saved_at, rev.reason, rev.hlc_json,
            rev.schema_version, rev.groups_raw
        ],
    )
    .map_err(write_err)?;
    enqueue_upsert(tx, keys, Entity::Revision, &rev.id, now.ms)?;
    Ok(())
}
