//! Apply a pull page and advance its cursor together (ADR-0001 §5.4, §6.1 and appendix §A.4).

mod clock_repair;
mod conflicts;
mod page;
mod projection;
mod purge;
pub(crate) use purge::apply_purged_refusal;
mod reactions;
mod replay;

pub use page::{PullPage, PullReport, PulledEnvelope};
pub(crate) use purge::quarantine_missing;
pub use replay::ReplayReport;

use crate::error::write_err;
use crate::hlc_state::{load_clock, save_clock, set_state};
use crate::sync_binding;
use crate::sync_outbox::{Entity, SyncKeys, discard_covered, keys_for_account};
use crate::{Now, Store, StoreError};
use kinige_crypto::envelope::authenticate;
use kinige_crypto::header::{Header, Kind, parse_payload};
use kinige_crypto::{CryptoError, Operation};
use kinige_domain::hlc::{self, Clock, Skew};
use kinige_domain::sync::{Group, Versioned};
use projection::ProjectionError;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use serde_json::Value;
use uuid::Uuid;

impl Store {
    /// Commit the received records, deferred envelopes, the HLC, and the cursor together.
    pub fn apply_sync_page(&self, page: PullPage, now: &Now) -> Result<PullReport, StoreError> {
        page.validate()?;
        let now_ms = now.ms;
        let report = self.write_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let keys = keys_for_account(&tx, keys)?;
            let generation = page.generation.to_string();
            let current = sync_binding::position(&tx)?;
            if current.generation != page.generation
                || current.cursor != page.after
                || current.known_epoch > page.epoch
            {
                return Err(StoreError::Write(
                    "the pull page does not follow the journal cursor".into(),
                ));
            }
            let mut clock = load_clock(&tx)?
                .ok_or_else(|| StoreError::Write("the journal has no clock state".into()))?;
            sync_binding::observe_epoch(&tx, current.known_epoch, page.epoch)?;
            let mut report = PullReport::default();
            for item in &page.items {
                apply_item(
                    &tx,
                    keys,
                    &generation,
                    item,
                    now_ms,
                    &mut clock,
                    &mut report,
                )?;
            }
            save_clock(&tx, clock).map_err(write_err)?;
            crate::sync_outbox::clock::store_floor(&tx, report.clock_floor.as_deref())?;
            set_state(&tx, "cursor", &page.next.to_string()).map_err(write_err)?;
            set_state(&tx, "known_epoch", &page.epoch.to_string()).map_err(write_err)?;
            set_state(&tx, "head", &page.head.to_string()).map_err(write_err)?;
            if page.next >= page.head {
                sync_binding::reach_head(&tx)?;
                if current.binding == sync_binding::BindingStage::Complete {
                    report.applied += reactions::finish(&tx, keys, now_ms)?;
                }
            }
            discard_covered(&tx, page.next)?;
            tx.commit().map_err(write_err)?;
            Ok(report)
        })?;
        if report.applied != 0 {
            self.wake_mirror();
        }
        if report.purged != 0 {
            self.inner.maintenance.wake_now();
        }
        Ok(report)
    }
}

fn apply_item(
    tx: &Transaction<'_>,
    keys: &SyncKeys,
    generation: &str,
    item: &PulledEnvelope,
    now_ms: i64,
    clock: &mut Clock,
    report: &mut PullReport,
) -> Result<(), StoreError> {
    let authentic = match authenticate(&item.envelope, &keys.account, &keys.dek) {
        Ok(envelope) => envelope,
        Err(CryptoError::UnknownFormat(_) | CryptoError::UnknownKeyId(_)) => {
            return defer(tx, generation, item, report);
        }
        Err(_) => return Err(integrity_error()),
    };
    if let Ok(routing) = serde_json::from_slice::<Value>(authentic.header) {
        for (field, declared) in [("entity", &item.entity), ("id", &item.id), ("op", &item.op)] {
            if routing
                .get(field)
                .and_then(Value::as_str)
                .is_some_and(|inside| inside != declared)
            {
                return Err(integrity_error());
            }
        }
    }
    let header = match Header::parse(authentic.header) {
        Ok(header) => header,
        Err(_) => return quarantine_malformed(tx, item, now_ms, report),
    };
    receive_stamps(clock, &header, now_ms, report)?;
    let groups = match authentic
        .unpad()
        .and_then(|payload| parse_payload(payload.as_slice(), &header))
    {
        Ok(groups) => groups,
        Err(_) => return quarantine_malformed(tx, item, now_ms, report),
    };
    let Some(entity) = Entity::parse(&header.entity) else {
        return defer(tx, generation, item, report);
    };
    // An invalid record may have touched its cascade before projection detected the problem.
    tx.execute_batch("SAVEPOINT sync_item").map_err(write_err)?;
    let purged = header.kind == Kind::Purged;
    let result = match header.kind {
        Kind::Upsert => apply_upsert(tx, keys, entity, Operation { header, groups }, now_ms),
        Kind::Purged => header
            .purged_of
            .as_ref()
            .ok_or(ProjectionError::Invalid)
            .and_then(|snapshot| {
                purge::apply(
                    tx,
                    entity,
                    &header.id,
                    snapshot,
                    header.blob.as_deref(),
                    now_ms,
                )
            }),
    };
    match result {
        Ok(()) => {
            tx.execute_batch("RELEASE sync_item").map_err(write_err)?;
            acknowledge_echo(tx, item)?;
            report.applied += 1;
            report.purged += usize::from(purged);
            Ok(())
        }
        Err(ProjectionError::Invalid) => {
            tx.execute_batch("ROLLBACK TO sync_item; RELEASE sync_item")
                .map_err(write_err)?;
            quarantine_malformed(tx, item, now_ms, report)
        }
        Err(ProjectionError::Store(error)) => Err(error),
    }
}

fn receive_stamps(
    clock: &mut Clock,
    header: &Header,
    now_ms: i64,
    report: &mut PullReport,
) -> Result<(), StoreError> {
    let physical = u64::try_from(now_ms).unwrap_or(0);
    let stamps = header
        .groups
        .values()
        .map(|group| &group.h)
        .chain(header.purged_of.iter().flatten().map(|(_, stamp)| stamp));
    for stamp in stamps {
        let (received, _) = hlc::parse(stamp).map_err(|_| integrity_error())?;
        let (next, skew) = clock
            .receive_checked(received, physical)
            .map_err(|_| integrity_error())?;
        *clock = next;
        if report
            .clock_floor
            .as_ref()
            .is_none_or(|highest| stamp > highest)
        {
            report.clock_floor = Some(stamp.clone());
        }
        if skew != Skew::Fine {
            report.clock_ahead_ms = report
                .clock_ahead_ms
                .max(received.l.saturating_sub(physical));
        }
    }
    Ok(())
}

fn acknowledge_echo(tx: &Transaction<'_>, item: &PulledEnvelope) -> Result<(), StoreError> {
    let found: Option<(Vec<u8>, Option<i64>)> = tx
        .query_row(
            "SELECT envelope, acked_seq FROM change_outbox WHERE op_id = ?1",
            [&item.op],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(write_err)?;
    if let Some((sent, acknowledged)) = found {
        if sent != item.envelope || acknowledged.is_some_and(|seq| seq != item.seq) {
            return Err(integrity_error());
        }
        tx.execute(
            "UPDATE change_outbox SET acked_seq = ?1 WHERE op_id = ?2",
            (item.seq, &item.op),
        )
        .map_err(write_err)?;
    }
    Ok(())
}

fn apply_upsert(
    tx: &Transaction<'_>,
    keys: &SyncKeys,
    entity: Entity,
    operation: Operation,
    now_ms: i64,
) -> Result<(), ProjectionError> {
    let mut incoming = Versioned::new();
    for (name, raw) in operation.groups {
        let stamp = operation
            .header
            .groups
            .get(&name)
            .ok_or(ProjectionError::Invalid)?;
        incoming.set(
            &name,
            Group {
                hlc: stamp.h.clone(),
                sv: stamp.sv,
                raw,
            },
        );
    }
    let id = &operation.header.id;
    if !hlc::is_uuid_v4(id) {
        return Err(ProjectionError::Invalid);
    }
    if purge::on_upsert(tx, entity, id, &incoming, now_ms)? {
        sync_binding::observe(tx, entity, id, &incoming)?;
        return Ok(());
    }
    let local = projection::load_record(tx, entity, id)?;
    let (record, changed, contests) = if let Some(local) = local {
        let mut merged = kinige_domain::sync::merge(&local, &incoming);
        if entity == Entity::Chat
            && id == kinige_domain::groups::INBOX_ID
            && let Some(deleted) = local.get("deleted")
        {
            merged.record.set("deleted", deleted.clone());
            merged.changed = merged.record != local;
        }
        if !merged.equal_hlc_different_bytes.is_empty() {
            log::warn!("sync found equal stamps with different group bytes");
        }
        (merged.record, merged.changed, merged.contests)
    } else {
        (incoming.clone(), true, Vec::new())
    };
    if entity == Entity::Message
        && let Some(c) = contests
            .iter()
            .find(|c| c.group == kinige_domain::reactions::GROUP)
    {
        reactions::stage(tx, id, &c.winner, &c.loser)?;
    }
    let message_contest = matches!(entity, Entity::Message) && !contests.is_empty();
    let known = if message_contest {
        tx.query_row(
            "SELECT server_known FROM message WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .map_err(write_err)?
    } else {
        false
    };
    if changed {
        projection::project(tx, entity, id, &record, now_ms)?;
    } else {
        tx.execute(
            &format!(
                "UPDATE {} SET server_known = 1 WHERE id = ?1",
                entity.table()
            ),
            [id],
        )
        .map_err(write_err)?;
    }
    if entity == Entity::Message {
        use crate::sync_purge::cancel_request;
        if let Some(raw) = record.get("deleted")
            && serde_json::from_str::<serde_json::Value>(&raw.raw).is_ok_and(|value| {
                value
                    .get("deleted_at")
                    .is_some_and(serde_json::Value::is_null)
            })
        {
            cancel_request(tx, id)?;
        }
    }
    if message_contest {
        conflicts::preserve(tx, keys, id, known, &contests, now_ms)?;
    }
    if entity == Entity::Attachment
        && !record.is_read_only()
        && let Some(core) = incoming.get("core")
        && core.sv <= kinige_domain::groups::SCHEMA_VERSION
        && record.get("core") == Some(core)
        && crate::attachment::retired_blobs::confirm_pull(tx, id, core)?
    {
        crate::sync_outbox::enqueue_upsert(tx, Some(keys), entity, id, now_ms)?;
    }
    sync_binding::observe(tx, entity, id, &incoming)?;
    Ok(())
}

/// A successful push can confirm the exact local purge envelope before a later pull echoes it.
pub(crate) fn apply_purge_ack(
    tx: &Transaction<'_>,
    entity: Entity,
    header: &Header,
    at: i64,
) -> Result<(), StoreError> {
    let snapshot = header.purged_of.as_ref().ok_or_else(integrity_error)?;
    purge::apply(tx, entity, &header.id, snapshot, header.blob.as_deref(), at).map_err(|error| {
        match error {
            ProjectionError::Store(error) => error,
            ProjectionError::Invalid => integrity_error(),
        }
    })
}

fn defer(
    tx: &Transaction<'_>,
    generation: &str,
    item: &PulledEnvelope,
    report: &mut PullReport,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO pending_unknown (generation, seq, entity, entity_id, op_id, envelope) VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT (generation, seq) DO UPDATE SET envelope = excluded.envelope \
         WHERE entity = excluded.entity AND entity_id = excluded.entity_id AND op_id = excluded.op_id AND envelope = excluded.envelope",
        (generation, item.seq, &item.entity, &item.id, &item.op, &item.envelope),
    ).map_err(write_err).and_then(|changed| if changed == 1 { Ok(()) } else { Err(integrity_error()) })?;
    report.pending_unknown += 1;
    Ok(())
}

fn quarantine_malformed(
    tx: &Transaction<'_>,
    item: &PulledEnvelope,
    at: i64,
    report: &mut PullReport,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO quarantine (id, entity, entity_id, payload, reason, created_at) VALUES (?1, ?2, ?3, ?4, 'malformed', ?5)",
        (Uuid::new_v4().to_string(), &item.entity, &item.id, &item.envelope, at),
    ).map_err(write_err)?;
    report.malformed += 1;
    Ok(())
}

fn integrity_error() -> StoreError {
    StoreError::Write("sync page failed its integrity check".into())
}
