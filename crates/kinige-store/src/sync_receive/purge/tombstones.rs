//! Cascade markers and retained group snapshots (ADR-0001 §3.5).

use crate::StoreError;
use crate::error::write_err;
use crate::sync_outbox::Entity;
use crate::sync_purge::parse_snapshot;
use kinige_domain::sync::{Snapshot, Versioned};
use rusqlite::{OptionalExtension, Transaction};
use serde_json::{Value, json};

pub(super) struct Tombstone {
    pub snapshot: Snapshot,
    pub at: i64,
    pub parent: Option<String>,
    pub held: Option<Versioned>,
    pub confirmed: bool,
    pub blob: Option<String>,
}

type Stored = (
    String,
    i64,
    Option<String>,
    Option<String>,
    bool,
    Option<String>,
);

pub(super) fn load(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
) -> Result<Option<Tombstone>, StoreError> {
    let row: Option<Stored> = tx.prepare_cached(
        "SELECT purged_of, purged_at, cascade_of, held, confirmed, remote_blob_id FROM tombstone WHERE entity = ?1 AND id = ?2",
    ).map_err(write_err)?.query_row((entity.table(), id), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
        .optional().map_err(write_err)?;
    row.map(|(snapshot, at, parent, held, confirmed, blob)| {
        Ok(Tombstone {
            snapshot: parse_snapshot(&snapshot)?,
            at,
            parent,
            held: held.as_deref().map(read_record).transpose()?,
            confirmed,
            blob,
        })
    })
    .transpose()
}

pub(super) fn save(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    item: &Tombstone,
) -> Result<(), StoreError> {
    let raw = serde_json::to_string(&item.snapshot).map_err(|_| invalid())?;
    let held = item.held.as_ref().map(record_json).transpose()?;
    tx.prepare_cached(
        "INSERT OR REPLACE INTO tombstone (entity, id, purged_of, purged_at, cascade_of, held, confirmed, remote_blob_id, known_parent) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, \
         COALESCE(?5, (SELECT known_parent FROM tombstone WHERE entity = ?1 AND id = ?2)))",
    ).map_err(write_err)?.execute((entity.table(), id, raw, item.at, &item.parent, held, item.confirmed, &item.blob))
        .map_err(write_err)?;
    Ok(())
}

pub(super) fn remove(tx: &Transaction<'_>, entity: Entity, id: &str) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM tombstone WHERE entity = ?1 AND id = ?2",
        (entity.table(), id),
    )
    .map_err(write_err)?;
    tx.execute("DELETE FROM change_outbox WHERE entity = ?1 AND entity_id = ?2 AND kind = 'purged' AND acked_seq IS NULL",
        (entity.table(), id)).map_err(write_err)?;
    Ok(())
}

pub(super) fn record_json(record: &Versioned) -> Result<String, StoreError> {
    let (raw, stamps) = record.to_columns().map_err(|_| invalid())?;
    Ok(json!({"groups_raw": raw, "hlc_json": stamps}).to_string())
}

pub(super) fn read_record(raw: &str) -> Result<Versioned, StoreError> {
    let decoded: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
    let groups = decoded
        .get("groups_raw")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let stamps = decoded
        .get("hlc_json")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    Versioned::from_columns(groups, stamps).map_err(|_| invalid())
}

fn invalid() -> StoreError {
    StoreError::Write("could not read a retained sync record".into())
}
