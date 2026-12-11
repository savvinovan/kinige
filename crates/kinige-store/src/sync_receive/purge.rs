//! Apply confirmed purges, quarantine newer versions and restore children of a lifted cascade.

mod archived;

mod tombstones;

use super::projection::{self, ProjectionError};
use crate::StoreError;
use crate::error::write_err;
use crate::sync_outbox::Entity;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::hlc::is_uuid_v4;
use kinige_domain::sync::{
    PurgeVerdict, Snapshot, TombstoneVerdict, Versioned, envelope_vs_tombstone, is_chat_child,
    merge, on_purge,
};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::Value;
use tombstones::{Tombstone, read_record, record_json};
use uuid::Uuid;

/// Returns true when the incoming record was handled without projecting it into the live tables.
pub(super) fn on_upsert(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    incoming: &Versioned,
    at: i64,
) -> Result<bool, ProjectionError> {
    crate::sync_outbox::discard_superseded_purge(tx, entity, id, incoming)?;
    if let Some(mut tombstone) = tombstones::load(tx, entity, id)? {
        match envelope_vs_tombstone(&incoming.snapshot(), &tombstone.snapshot) {
            TombstoneVerdict::Drop => {
                if tombstone.parent.is_some() && !tombstone.confirmed {
                    hold(&mut tombstone, incoming, entity);
                    tombstones::save(tx, entity, id, &tombstone)?;
                }
                return Ok(true);
            }
            TombstoneVerdict::Lift => lift(tx, entity, id, at)?,
        }
    }

    if let Some((key, old)) = quarantined(tx, entity, id)? {
        let merged = merge(&old, incoming).record;
        tx.execute(
            "UPDATE quarantine SET payload = ?1 WHERE id = ?2",
            (record_json(&merged)?.into_bytes(), key),
        )
        .map_err(write_err)?;
        return Ok(true);
    }

    if matches!(entity, Entity::Attachment | Entity::Revision) {
        let parent = core_field(incoming, "message_id")
            .filter(|id| is_uuid_v4(id))
            .ok_or(ProjectionError::Invalid)?;
        if tombstones::load(tx, Entity::Message, &parent)?.is_some() {
            hold_child(tx, entity, id, &parent, incoming, at)?;
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn apply_purged_refusal(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    at: i64,
) -> Result<(), StoreError> {
    if id == INBOX_ID {
        return Err(StoreError::InboxProtected);
    }
    let snapshot = tombstones::load(tx, entity, id)?
        .filter(|tombstone| tombstone.confirmed)
        .map_or_else(Snapshot::new, |tombstone| tombstone.snapshot);
    apply(tx, entity, id, &snapshot, None, at)
        .map_err(|_| StoreError::Write("could not preserve a purged sync record".into()))
}

pub(super) fn apply(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    snapshot: &Snapshot,
    blob: Option<&str>,
    at: i64,
) -> Result<(), ProjectionError> {
    if id == INBOX_ID || !is_uuid_v4(id) {
        return Err(ProjectionError::Invalid);
    }
    let old_tombstone = tombstones::load(tx, entity, id)?;
    let record = projection::load_record(tx, entity, id)?
        .or_else(|| old_tombstone.as_ref().and_then(|t| t.held.clone()));
    let already_quarantined = quarantined(tx, entity, id)?.is_some();
    let mut preserve = already_quarantined;
    if let Some(record) = record.as_ref() {
        preserve |= on_purge(&record.snapshot(), snapshot) == PurgeVerdict::Quarantine;
        if preserve {
            quarantine(tx, entity, id, record, at, "purged")?;
        }
    }
    match entity {
        Entity::Message => remove_message(tx, id, preserve.then_some("purged"), true, at)?,
        Entity::Chat => remove_chat_family(tx, id, snapshot, preserve, at)?,
        _ => {}
    }
    if entity != Entity::Message {
        let parent = if entity == Entity::Attachment {
            record
                .as_ref()
                .and_then(|record| core_field(record, "message_id"))
        } else {
            None
        };
        erase(tx, entity, id, preserve)?;
        if let Some(parent) = parent {
            projection::refresh_parent(tx, &parent)?;
        }
    }

    let tombstone = Tombstone {
        snapshot: snapshot.clone(),
        at: old_tombstone.as_ref().map_or(at, |old| old.at.min(at)),
        parent: None,
        held: None,
        confirmed: true,
        blob: blob
            .map(str::to_string)
            .or_else(|| old_tombstone.and_then(|old| old.blob)),
    };
    tombstones::save(tx, entity, id, &tombstone)?;
    tx.execute("DELETE FROM change_outbox WHERE entity = ?1 AND entity_id = ?2 AND kind = 'upsert' AND acked_seq IS NULL",
        (entity.table(), id)).map_err(write_err)?;
    Ok(())
}

/// After a stale cursor there may be no authenticated purge snapshot left to apply. Preserve the journal's copy.
pub(crate) fn quarantine_missing(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    at: i64,
) -> Result<(), StoreError> {
    let Some(record) = projection::load_record(tx, entity, id)? else {
        return Ok(());
    };
    quarantine(tx, entity, id, &record, at, "stale")?;
    if entity == Entity::Message {
        remove_message(tx, id, Some("stale"), false, at)?;
    } else {
        erase(tx, entity, id, true)?;
    }
    tx.execute(
        "DELETE FROM change_outbox WHERE entity = ?1 AND entity_id = ?2 AND acked_seq IS NULL",
        (entity.table(), id),
    )
    .map_err(write_err)?;
    Ok(())
}

fn remove_message(
    tx: &Transaction<'_>,
    id: &str,
    reason: Option<&str>,
    held: bool,
    at: i64,
) -> Result<(), StoreError> {
    for entity in [Entity::Attachment, Entity::Revision] {
        let children = ids_of(tx, entity, "message_id", id)?;
        for child in children {
            let Some(record) = projection::load_record(tx, entity, &child)? else {
                continue;
            };
            if let Some(reason) = reason {
                quarantine(tx, entity, &child, &record, at, reason)?;
            }
            if held {
                hold_child(tx, entity, &child, id, &record, at)?;
            }
            // Keep the file as long as the child's tombstone can be lifted or the user can restore it from quarantine.
            erase(tx, entity, &child, true)?;
            tx.execute("DELETE FROM change_outbox WHERE entity = ?1 AND entity_id = ?2 AND kind = 'upsert' AND acked_seq IS NULL",
                (entity.table(), child)).map_err(write_err)?;
        }
    }
    crate::trash::erase_message(tx, id)
}

fn remove_chat_family(
    tx: &Transaction<'_>,
    id: &str,
    snapshot: &Snapshot,
    preserve: bool,
    at: i64,
) -> Result<(), StoreError> {
    let ids = ids_of(tx, Entity::Message, "chat_id", id)?;
    for child in ids {
        let Some(record) = projection::load_record(tx, Entity::Message, &child)? else {
            continue;
        };
        if record
            .get("placement")
            .is_some_and(|placement| is_chat_child(&placement.hlc, snapshot))
        {
            let keep = preserve || has_unacked_upsert(tx, Entity::Message, &child)?;
            if keep {
                quarantine(tx, Entity::Message, &child, &record, at, "purged")?;
            } else {
                hold_child(tx, Entity::Message, &child, id, &record, at)?;
            }
            remove_message(tx, &child, keep.then_some("purged"), !keep, at)?;
            tx.execute("DELETE FROM change_outbox WHERE entity = 'message' AND entity_id = ?1 AND kind = 'upsert' AND acked_seq IS NULL",
                [child]).map_err(write_err)?;
        }
    }
    Ok(())
}

fn has_unacked_upsert(tx: &Transaction<'_>, entity: Entity, id: &str) -> Result<bool, StoreError> {
    tx.prepare_cached(
        "SELECT 1 FROM change_outbox WHERE entity = ?1 AND entity_id = ?2 AND kind = 'upsert' AND acked_seq IS NULL LIMIT 1",
    )
    .map_err(write_err)?
    .query_row((entity.table(), id), |_| Ok(()))
    .optional()
    .map_err(write_err)
    .map(|found| found.is_some())
}

fn ids_of(
    tx: &Transaction<'_>,
    entity: Entity,
    parent_field: &'static str,
    id: &str,
) -> Result<Vec<String>, StoreError> {
    tx.prepare_cached(&format!(
        "SELECT id FROM {} WHERE {parent_field} = ?1 ORDER BY id",
        entity.table()
    ))
    .map_err(write_err)?
    .query_map([id], |r| r.get(0))
    .map_err(write_err)?
    .collect::<Result<_, _>>()
    .map_err(write_err)
}

fn erase(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    keep_attachment_file: bool,
) -> Result<(), StoreError> {
    tx.execute(
        &format!("DELETE FROM {} WHERE id = ?1", entity.table()),
        [id],
    )
    .map_err(write_err)?;
    if entity == Entity::Attachment && !keep_attachment_file {
        tx.execute(
            "DELETE FROM attachment_local WHERE attachment_id = ?1",
            [id],
        )
        .map_err(write_err)?;
    }
    if entity == Entity::Revision {
        tx.execute(
            "DELETE FROM sync_local_revision WHERE revision_id = ?1",
            [id],
        )
        .map_err(write_err)?;
    }
    if entity == Entity::Chat {
        crate::chat_trash::cleanup_chat_aux(tx, id)?;
    }
    Ok(())
}

fn hold_child(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    parent: &str,
    record: &Versioned,
    at: i64,
) -> Result<(), StoreError> {
    let old = tombstones::load(tx, entity, id)?;
    let mut child = match old {
        Some(child) if child.confirmed => return Ok(()),
        Some(child) => child,
        None => Tombstone {
            snapshot: record.snapshot(),
            at,
            parent: Some(parent.to_string()),
            held: None,
            confirmed: false,
            blob: None,
        },
    };
    hold(&mut child, record, entity);
    tombstones::save(tx, entity, id, &child)
}

fn hold(child: &mut Tombstone, record: &Versioned, entity: Entity) {
    let merged = child
        .held
        .as_ref()
        .map_or_else(|| record.clone(), |prior| merge(prior, record).record);
    if entity == Entity::Attachment {
        child.blob = core_field(&merged, "remote_blob_id")
            .filter(|id| kinige_domain::attachment::is_uuid_v7(id))
            .or_else(|| child.blob.take());
    }
    child.held = Some(merged);
}

fn lift(tx: &Transaction<'_>, entity: Entity, id: &str, at: i64) -> Result<(), ProjectionError> {
    tombstones::remove(tx, entity, id)?;
    let children: &[Entity] = match entity {
        Entity::Chat => &[Entity::Message],
        Entity::Message => &[Entity::Attachment, Entity::Revision],
        _ => &[],
    };
    for &child_entity in children {
        let mut statement = tx
            .prepare_cached(
                "SELECT id FROM tombstone WHERE entity = ?1 AND cascade_of = ?2 AND confirmed = 0",
            )
            .map_err(write_err)?;
        let ids: Vec<String> = statement
            .query_map((child_entity.table(), id), |r| r.get(0))
            .map_err(write_err)?
            .collect::<Result<_, _>>()
            .map_err(write_err)?;
        for child in ids {
            let Some(tombstone) = tombstones::load(tx, child_entity, &child)? else {
                continue;
            };
            lift(tx, child_entity, &child, at)?;
            if let Some(record) = tombstone.held
                && quarantined(tx, child_entity, &child)?.is_none()
            {
                projection::project(tx, child_entity, &child, &record, at)?;
            }
        }
    }
    Ok(())
}

fn quarantined(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
) -> Result<Option<(String, Versioned)>, StoreError> {
    let row: Option<(String, String)> = tx.prepare_cached(
        "SELECT id, CAST(payload AS TEXT) FROM quarantine WHERE entity = ?1 AND entity_id = ?2 AND reason != 'malformed' LIMIT 1",
    ).map_err(write_err)?.query_row((entity.table(), id), |r| Ok((r.get(0)?, r.get(1)?)))
        .optional().map_err(write_err)?;
    row.map(|(key, raw)| Ok((key, read_record(&raw)?)))
        .transpose()
}

fn quarantine(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    record: &Versioned,
    at: i64,
    reason: &str,
) -> Result<(), StoreError> {
    if let Some((key, old)) = quarantined(tx, entity, id)? {
        let payload = record_json(&merge(&old, record).record)?.into_bytes();
        tx.execute(
            "UPDATE quarantine SET payload = ?1 WHERE id = ?2",
            (payload, key),
        )
        .map_err(write_err)?;
    } else {
        tx.execute("INSERT INTO quarantine (id, entity, entity_id, payload, reason, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            (Uuid::new_v4().to_string(), entity.table(), id, record_json(record)?.into_bytes(), reason, at)).map_err(write_err)?;
    }
    Ok(())
}

fn core_field(record: &Versioned, field: &str) -> Option<String> {
    let core: Value = serde_json::from_str(&record.get("core")?.raw).ok()?;
    core.get(field)?.as_str().map(str::to_string)
}
