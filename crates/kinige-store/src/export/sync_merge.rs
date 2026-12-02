//! Sync-compatible HLC observation, conflict preservation, copy restamping, and local projection helpers for export import.

use super::reader::VerifiedExport;
use crate::StoreError;
use crate::error::write_err;
use crate::hlc_state::{load_clock, next_hlc, save_clock};
use crate::sync_outbox::{Entity, SyncKeys, enqueue_upsert, version_confirmed};
use crate::sync_receive::projection::{self, ProjectionError};
use kinige_crypto::ids::conflict_revision_id;
use kinige_domain::groups::SCHEMA_VERSION;
use kinige_domain::hlc::{self, Clock};
use kinige_domain::jcs::canonical_string;
use kinige_domain::sync::conflict::{conflict_revision, needs_conflict_revision};
use kinige_domain::sync::{Contest, Group, Versioned};
use rusqlite::Transaction;
use serde_json::Value;
use uuid::Uuid;

pub(super) fn advance_clock_from_export(
    tx: &Transaction<'_>,
    verified: &VerifiedExport,
    now_ms: i64,
) -> Result<(), StoreError> {
    let mut clock = load_clock(tx)?
        .ok_or_else(|| StoreError::Write("the journal has no clock state".into()))?;
    let physical = u64::try_from(now_ms).unwrap_or(0);
    for (raw, hlcs) in verified
        .chats
        .iter()
        .map(|c| (c.groups_raw.as_str(), c.hlc_json.as_str()))
        .chain(
            verified
                .messages
                .iter()
                .map(|m| (m.groups_raw.as_str(), m.hlc_json.as_str())),
        )
        .chain(
            verified
                .revisions
                .iter()
                .map(|r| (r.groups_raw.as_str(), r.hlc_json.as_str())),
        )
    {
        let record = Versioned::from_columns(raw, hlcs).map_err(|_| StoreError::ExportCorrupted)?;
        observe_record(&mut clock, &record, physical)?;
    }
    save_clock(tx, clock).map_err(write_err)?;
    Ok(())
}

fn observe_record(clock: &mut Clock, record: &Versioned, physical: u64) -> Result<(), StoreError> {
    for (_, group) in record.groups() {
        let (stamp, _) = hlc::parse(&group.hlc).map_err(|_| StoreError::ExportCorrupted)?;
        let (next, _) = clock
            .receive_checked(stamp, physical)
            .map_err(|_| StoreError::ExportCorrupted)?;
        *clock = next;
    }
    Ok(())
}

pub(super) fn preserve_merge_conflicts(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    message_id: &str,
    known: bool,
    contests: &[Contest],
    now_ms: i64,
) -> Result<i64, StoreError> {
    let mut created = 0i64;
    for contest in contests
        .iter()
        .filter(|c| matches!(c.group.as_str(), "body" | "placement"))
    {
        let own_pending = contest.loser_is_local
            && !version_confirmed(tx, message_id, &contest.group, &contest.loser.hlc, known)?;
        if !needs_conflict_revision(&contest.group, &contest.winner, &contest.loser, own_pending) {
            continue;
        }
        let made = conflict_revision(message_id, &contest.group, &contest.loser)
            .map_err(|_| StoreError::Write("could not preserve a merge conflict".into()))?;
        let rev_id = match keys {
            Some(k) => conflict_revision_id(k.dek.rev_key(), &made)
                .map_err(|_| StoreError::Write("could not identify a merge conflict".into()))?,
            None => Uuid::new_v4().to_string(),
        };
        let mut record = Versioned::new();
        record.set("core", made.core);
        if projection::store_conflict(tx, &rev_id, &record)? {
            enqueue_upsert(tx, keys, Entity::Revision, &rev_id, now_ms)?;
            created += 1;
        }
    }
    Ok(created)
}

pub(super) fn restamp_copy(
    tx: &Transaction<'_>,
    now_ms: i64,
    src: &Versioned,
    mut edit: impl FnMut(&str, &mut Value) -> Result<(), StoreError>,
) -> Result<Versioned, StoreError> {
    let mut out = Versioned::new();
    for (name, group) in src.groups() {
        let hlc = next_hlc(tx, now_ms)?;
        let raw = if group.sv <= SCHEMA_VERSION {
            let mut val: Value =
                serde_json::from_str(&group.raw).map_err(|_| StoreError::ExportCorrupted)?;
            edit(name, &mut val)?;
            canonical_string(&val).map_err(|_| StoreError::ExportCorrupted)?
        } else {
            group.raw.clone()
        };
        out.set(
            name,
            Group {
                hlc,
                sv: group.sv,
                raw,
            },
        );
    }
    Ok(out)
}

pub(super) fn project_local(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    record: &Versioned,
    now_ms: i64,
) -> Result<bool, StoreError> {
    projection::project_local(tx, entity, id, record, now_ms).map_err(|err| match err {
        ProjectionError::Invalid => StoreError::ExportCorrupted,
        ProjectionError::Store(e) => e,
    })
}
