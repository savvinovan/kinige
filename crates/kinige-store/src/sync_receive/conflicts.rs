//! Deterministic revisions for concurrent text and placement edits (ADR-0001 §3.4).

use super::projection;
use crate::error::read_err;
use crate::sync_outbox::{Entity, SyncKeys, enqueue_upsert, version_confirmed};
use crate::{Store, StoreError};
use kinige_crypto::ids::conflict_revision_id;
use kinige_domain::sync::{Contest, Versioned, conflict_revision, needs_conflict_revision};
use kinige_domain::sync_ui::{ConflictPage, ConflictVersion};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::Value;

pub(super) fn preserve(
    tx: &Transaction<'_>,
    keys: &SyncKeys,
    message: &str,
    known: bool,
    contests: &[Contest],
    at: i64,
) -> Result<(), StoreError> {
    for contest in contests
        .iter()
        .filter(|c| matches!(c.group.as_str(), "body" | "placement"))
    {
        let own_pending = contest.loser_is_local
            && !version_confirmed(tx, message, &contest.group, &contest.loser.hlc, known)?;
        if !needs_conflict_revision(&contest.group, &contest.winner, &contest.loser, own_pending) {
            continue;
        }
        let made = conflict_revision(message, &contest.group, &contest.loser)
            .map_err(|_| StoreError::Write("could not preserve a sync conflict".into()))?;
        let id = conflict_revision_id(keys.dek.rev_key(), &made)
            .map_err(|_| StoreError::Write("could not identify a sync conflict".into()))?;
        let mut record = Versioned::new();
        record.set("core", made.core);
        if projection::store_conflict(tx, &id, &record)? {
            enqueue_upsert(tx, Some(keys), Entity::Revision, &id, at)?;
        }
    }
    Ok(())
}

impl Store {
    /// Read the recoverable text and placement alternatives of one local entry.
    pub fn list_sync_conflicts(
        &self,
        id: &str,
        after: Option<&str>,
    ) -> Result<ConflictPage, StoreError> {
        if !kinige_domain::hlc::is_uuid_v4(id)
            || after.is_some_and(|value| !kinige_domain::hlc::is_uuid_v4(value))
        {
            return Err(StoreError::MessageNotFound);
        }
        self.read(|conn| {
            let mut rows = conn
                .prepare_cached(
                    "SELECT v.id, v.snapshot_json FROM message_revision v
                 JOIN message m ON m.id = v.message_id
                 WHERE v.message_id = ?1 AND v.reason = 'conflict' AND v.schema_version <= ?2
                 AND (?3 IS NULL OR (v.saved_at, v.id) <
                    (SELECT saved_at, id FROM message_revision WHERE id = ?3 AND message_id = ?1))
                 ORDER BY v.saved_at DESC, v.id DESC LIMIT 4",
                )
                .map_err(read_err)?;
            let rows = rows
                .query_map((id, kinige_domain::groups::SCHEMA_VERSION, after), |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(read_err)?;
            let mut alternatives = Vec::new();
            let mut count = 0;
            let mut last = None;
            let mut chat = conn
                .prepare_cached("SELECT title FROM chat WHERE id = ?1 AND deleted_at IS NULL")
                .map_err(read_err)?;
            for row in rows {
                let (id, snapshot) = row.map_err(read_err)?;
                count += 1;
                last = Some(id.clone());
                let Some((group, value)) = conflict_payload(&snapshot) else {
                    continue;
                };
                match group.as_str() {
                    "body" => {
                        if let Some(markdown) = value.get("body_md").and_then(Value::as_str)
                            && markdown.len() <= kinige_domain::groups::MAX_BODY_GROUP_BYTES
                        {
                            alternatives.push(ConflictVersion::Text {
                                id,
                                markdown: markdown.to_string(),
                            });
                        }
                    }
                    "placement" => {
                        let (Some(chat_id), Some(date)) = (
                            value.get("chat_id").and_then(Value::as_str),
                            value.get("journal_date").and_then(Value::as_str),
                        ) else {
                            continue;
                        };
                        if kinige_domain::chat::is_chat_id(chat_id)
                            && kinige_domain::journal::is_valid_journal_date(date)
                        {
                            let title: Option<String> = chat
                                .query_row([chat_id], |r| r.get(0))
                                .optional()
                                .map_err(read_err)?;
                            alternatives.push(ConflictVersion::Placement {
                                id,
                                journal_date: date.to_string(),
                                chat_title: title,
                            });
                        }
                    }
                    _ => {}
                }
            }
            Ok(ConflictPage {
                versions: alternatives,
                next: last.filter(|_| count == 4),
            })
        })
    }
}

fn conflict_payload(snapshot: &str) -> Option<(String, Value)> {
    let snapshot: Value = serde_json::from_str(snapshot).ok()?;
    if snapshot.get("sv")?.as_u64()? > u64::from(kinige_domain::groups::SCHEMA_VERSION) {
        return None;
    }
    let group = snapshot.get("g")?.as_str()?.to_string();
    let raw = snapshot.get("raw")?.as_str()?;
    Some((group, serde_json::from_str(raw).ok()?))
}
