//! Rebuild precisely the envelopes refused for clock skew after the system clock is corrected.

mod raw;

use super::projection::{self, ProjectionError};
use crate::error::write_err;
use crate::hlc_state::{get_state, load_clock, next_hlc, save_clock, set_state};
use crate::sync_binding;
use crate::sync_outbox::clock::{FLOOR, latest_stamp, stamps};
use crate::sync_outbox::{Entity, SyncKeys, enqueue_upsert, insert_operation, keys_for_account};
use crate::{Now, Store, StoreError};
use kinige_crypto::header::Kind;
use kinige_crypto::{Operation, open_operation};
use kinige_domain::hlc::{self, Clock};
use kinige_domain::sync::{Group, Snapshot, Versioned};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

impl Store {
    /// Proven rejections have fresh operation IDs. Original content and all verified stamps are preserved.
    pub fn repair_refused_clock(&self, generation: u64, now: &Now) -> Result<usize, StoreError> {
        let at = now.ms;
        let count = self.write_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let position = sync_binding::position(&tx)?;
            let head = get_state(&tx, "head")
                .map_err(write_err)?
                .and_then(|head| head.parse::<i64>().ok());
            if position.generation != generation
                || sync_binding::is_binding(&tx).map_err(write_err)?
                || head.is_none_or(|head| position.cursor < head)
            {
                return Ok(0);
            }
            let keys = keys_for_account(&tx, keys)?;
            let floor = get_state(&tx, FLOOR)
                .map_err(write_err)?
                .unwrap_or_default();
            let verified = if floor.is_empty() {
                Clock::default()
            } else {
                stamp(&floor)?
            };
            let physical = u64::try_from(at).unwrap_or(0);
            if verified.l.saturating_sub(physical) > hlc::SKEW_MAX_MS {
                return Ok(0);
            }
            let operations = rejected(&tx, keys, at, &floor)?;
            if operations.is_empty() {
                return Ok(0);
            }
            restart_clock(&tx, verified, physical)?;
            let changes = replacements(&tx, &operations, &floor, at)?;
            let repair = Repair {
                tx: &tx,
                keys,
                at,
                changes: &changes,
            };
            for operation in operations.iter() {
                repair.rebuild(operation)?;
            }
            tx.commit().map_err(write_err)?;
            Ok(operations.len())
        })?;
        if count > 0 {
            self.wake_mirror();
        }
        Ok(count)
    }
}

fn rejected(
    tx: &Transaction<'_>,
    keys: &SyncKeys,
    at: i64,
    floor: &str,
) -> Result<Vec<Operation>, StoreError> {
    let mut statement = tx
        .prepare_cached(
            "SELECT op_id, envelope, skew_observed_at FROM change_outbox
         WHERE acked_seq IS NULL AND skew_observed_at IS NOT NULL ORDER BY rowid LIMIT 128",
        )
        .map_err(write_err)?;
    let mut rows = statement.query([]).map_err(write_err)?;
    let mut operations = Vec::new();
    let mut bytes = 0usize;
    while let Some(row) = rows.next().map_err(write_err)? {
        let stored: Vec<u8> = row.get(1).map_err(write_err)?;
        bytes = bytes.saturating_add(stored.len());
        if bytes > 16 * 1024 * 1024 {
            break;
        }
        let op = open_operation(&stored, &keys.account, &keys.dek).map_err(|_| invalid())?;
        if row.get::<_, String>(0).map_err(write_err)? != op.header.op {
            return Err(invalid());
        }
        let Some(newest) = latest_stamp(&op.header) else {
            continue;
        };
        let newest_wall = stamp(newest)?.l;
        let observed: i64 = row.get(2).map_err(write_err)?;
        let physical = u64::try_from(at).unwrap_or(0);
        let moved_back =
            u64::try_from(observed.saturating_sub(at)).unwrap_or(0) > hlc::SKEW_WARN_MS;
        if newest > floor && (moved_back || newest_wall.saturating_sub(physical) > hlc::SKEW_MAX_MS)
        {
            operations.push(op);
        }
    }
    Ok(operations)
}

fn restart_clock(tx: &Transaction<'_>, verified: Clock, physical: u64) -> Result<(), StoreError> {
    let old = load_clock(tx)?.ok_or_else(invalid)?;
    let mut base = Clock::resume(verified.l, verified.c, physical);
    if old.l.saturating_sub(physical) <= hlc::SKEW_MAX_MS && (old.l, old.c) > (base.l, base.c) {
        base = old;
    }
    save_clock(tx, base).map_err(write_err)
}

fn replacements(
    tx: &Transaction<'_>,
    operations: &[Operation],
    floor: &str,
    at: i64,
) -> Result<BTreeMap<String, String>, StoreError> {
    let limit = u64::try_from(at)
        .unwrap_or(0)
        .saturating_add(hlc::SKEW_MAX_MS);
    let mut unique = BTreeSet::new();
    for op in operations {
        let max = stamp(latest_stamp(&op.header).ok_or_else(invalid)?)?.l;
        // A refusal after a backward clock step proves the latest stamp is too far
        // ahead even when the device and server clocks differ slightly.
        let cutoff = limit.min(max.saturating_sub(1));
        for old in stamps(&op.header) {
            if old > floor && stamp(old)?.l > cutoff {
                unique.insert(old);
            }
        }
    }
    let mut changed = BTreeMap::new();
    for old in unique {
        let key = map_key(old);
        let next = if let Some(saved) = get_state(tx, &key).map_err(write_err)? {
            saved
        } else {
            let next = next_hlc(tx, at)?;
            set_state(tx, &key, &next).map_err(write_err)?;
            next
        };
        changed.insert(old.to_string(), next);
    }
    Ok(changed)
}

struct Repair<'a, 'conn> {
    tx: &'a Transaction<'conn>,
    keys: &'a SyncKeys,
    at: i64,
    changes: &'a BTreeMap<String, String>,
}

impl Repair<'_, '_> {
    fn rebuild(&self, original: &Operation) -> Result<(), StoreError> {
        let entity = Entity::parse(&original.header.entity).ok_or_else(invalid)?;
        let mut rewritten = original.clone();
        match original.header.kind {
            Kind::Upsert => self.upsert(entity, original, &mut rewritten)?,
            Kind::Purged => self.purge(entity, &mut rewritten)?,
        }
        rewritten.header.op = Uuid::new_v4().to_string();
        // Delete before inserting so a rewritten `Kind::Purged` does not collide with `change_outbox_pending_purge`.
        self.tx.execute(
            "DELETE FROM change_outbox WHERE op_id = ?1 AND acked_seq IS NULL AND skew_observed_at IS NOT NULL",
            [&original.header.op],
        ).map_err(write_err)?;
        insert_operation(self.tx, self.keys, entity, rewritten, self.at)?;
        Ok(())
    }

    fn upsert(
        &self,
        entity: Entity,
        original: &Operation,
        rewritten: &mut Operation,
    ) -> Result<(), StoreError> {
        for (name, heading) in &mut rewritten.header.groups {
            let Some(new_stamp) = self.changes.get(&heading.h) else {
                continue;
            };
            let json = rewritten.groups.get_mut(name).ok_or_else(invalid)?;
            *json = self.rewrite_group(entity, name, json, new_stamp)?;
            heading.h.clone_from(new_stamp);
        }
        if entity == Entity::Revision {
            self.fix_conflict_id(rewritten)?;
        }
        if entity == Entity::Attachment
            && let (Some(old), Some(new)) = (
                original.header.groups.get("core"),
                rewritten.header.groups.get("core"),
            )
            && old.h != new.h
        {
            self.tx.execute(
                "UPDATE sync_blob_replacement SET core_hlc = ?3 WHERE attachment_id = ?1 AND core_hlc = ?2",
                (&original.header.id, &old.h, &new.h),
            ).map_err(write_err)?;
        }
        let Some(mut live) = projection::load_record(self.tx, entity, &original.header.id)? else {
            return Ok(());
        };
        let mut changed = false;
        for (name, old) in &original.header.groups {
            let Some(new) = rewritten.header.groups.get(name) else {
                return Err(invalid());
            };
            if live.get(name).is_some_and(|group| group.hlc == old.h) && new.h != old.h {
                let raw = rewritten.groups.get(name).ok_or_else(invalid)?;
                live.set(
                    name,
                    Group::new(&new.h, new.sv, raw).map_err(|_| invalid())?,
                );
                changed = true;
            }
        }
        if changed {
            self.save(entity, &original.header.id, &rewritten.header.id, &live)?;
        }
        Ok(())
    }

    fn purge(&self, entity: Entity, op: &mut Operation) -> Result<(), StoreError> {
        let snapshot = op.header.purged_of.as_mut().ok_or_else(invalid)?;
        let old = snapshot.clone();
        for (name, prior) in &old {
            if let Some(new) = self.changes.get(prior) {
                snapshot.insert(name.clone(), new.clone());
            }
        }
        self.apply_purge_mapping(entity, &op.header.id, &old, snapshot)
    }

    fn apply_purge_mapping(
        &self,
        entity: Entity,
        id: &str,
        old: &Snapshot,
        replacement: &Snapshot,
    ) -> Result<(), StoreError> {
        let raw = serde_json::to_string(replacement).map_err(|_| invalid())?;
        self.tx.execute(
            "UPDATE tombstone SET purged_of = ?3 WHERE entity = ?1 AND id = ?2 AND confirmed = 0",
            (entity.table(), id, raw),
        ).map_err(write_err)?;
        if let Some(mut live) = projection::load_record(self.tx, entity, id)? {
            let mut changed = false;
            for (name, prior) in old {
                let (Some(group), Some(next)) = (live.get(name), replacement.get(name)) else {
                    continue;
                };
                if group.hlc == *prior && next != prior {
                    let raw = self.rewrite_group(entity, name, &group.raw, next)?;
                    live.set(
                        name,
                        Group::new(next, group.sv, &raw).map_err(|_| invalid())?,
                    );
                    changed = true;
                }
            }
            if changed {
                self.save(entity, id, id, &live)?;
                enqueue_upsert(self.tx, Some(self.keys), entity, id, self.at)?;
            }
        }
        Ok(())
    }

    fn save(
        &self,
        entity: Entity,
        old: &str,
        new: &str,
        record: &Versioned,
    ) -> Result<(), StoreError> {
        let table = entity.table();
        let known: bool = self
            .tx
            .query_row(
                &format!("SELECT server_known FROM {table} WHERE id = ?1"),
                [old],
                |r| r.get(0),
            )
            .optional()
            .map_err(write_err)?
            .unwrap_or_default();
        projection::project(self.tx, entity, new, record, self.at).map_err(
            |error| match error {
                ProjectionError::Store(error) => error,
                ProjectionError::Invalid => invalid(),
            },
        )?;
        if old != new {
            self.tx
                .execute(&format!("DELETE FROM {table} WHERE id = ?1"), [old])
                .map_err(write_err)?;
        }
        if !known || old != new {
            self.tx
                .execute(
                    &format!("UPDATE {table} SET server_known = 0 WHERE id = ?1"),
                    [new],
                )
                .map_err(write_err)?;
        }
        Ok(())
    }

    fn mapped(&self, old: &str) -> Result<Option<String>, StoreError> {
        if let Some(next) = self.changes.get(old) {
            return Ok(Some(next.clone()));
        }
        if hlc::parse(old).is_err() {
            return Ok(None);
        }
        get_state(self.tx, &map_key(old)).map_err(write_err)
    }
}

fn stamp(value: &str) -> Result<Clock, StoreError> {
    hlc::parse(value)
        .map(|(clock, _)| clock)
        .map_err(|_| invalid())
}

fn map_key(old: &str) -> String {
    format!("restamped/{old}")
}

fn invalid() -> StoreError {
    StoreError::Write("could not repair the refused sync clock".into())
}
