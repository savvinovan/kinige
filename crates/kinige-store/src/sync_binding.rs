//! First binding (ADR-0001 §6.2). Pull reaches the head before local history is queued and made available for push.

mod resync;

pub(crate) use resync::observe_epoch;

use crate::error::{read_err, write_err};
use crate::hlc_state::{get_state, set_state};
use crate::sync_outbox::{Entity, SyncKeys, enqueue_upsert, keys_for_account};
use crate::{Now, Store, StoreError};
use kinige_crypto::{AccountId, Dek};
use kinige_domain::sync::{Facts, ResyncAction, ResyncCause, Versioned, resync_action};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};

const PHASE: &str = "binding_phase";
const ENTITY: &str = "binding_entity";
const AFTER: &str = "binding_after";
const PULLING: &str = "pulling";
const QUEUEING: &str = "queueing";
const BIND_BATCH: u16 = 200;
const ORDER: [Entity; 4] = [
    Entity::Chat,
    Entity::Message,
    Entity::Revision,
    Entity::Attachment,
];

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum BindingStage {
    Pulling,
    Queueing,
    Complete,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct SyncPosition {
    pub generation: u64,
    pub cursor: i64,
    pub known_epoch: i64,
    pub binding: BindingStage,
}

impl Store {
    /// If the native installation does not vouch for the database's device id, issue a new id for future writes.
    /// Previously sealed envelopes are kept so accepted operations can still be retried or echoed.
    pub fn reconcile_sync_device_identity(
        &self,
        native: Option<&str>,
    ) -> Result<String, StoreError> {
        let native = native.map(str::to_string);
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let current = get_state(&tx, "device_id")
                .map_err(write_err)?
                .filter(|id| kinige_domain::hlc::is_uuid_v4(id))
                .ok_or_else(|| invalid("invalid journal device id"))?;
            if native.as_deref() == Some(&current) {
                return Ok(current);
            }
            let fresh = uuid::Uuid::new_v4().to_string();
            set_state(&tx, "device_id", &fresh).map_err(write_err)?;
            tx.commit().map_err(write_err)?;
            Ok(fresh)
        })
    }

    /// Whether the desktop has started setting up sync for this journal and which account it already uses.
    pub fn sync_account(&self) -> Result<(bool, Option<String>), StoreError> {
        self.read(|conn| {
            let account = get_state(conn, "account_id").map_err(read_err)?;
            let configured = get_state(conn, "account_setup")
                .map_err(read_err)?
                .is_some();
            Ok((configured || account.is_some(), account))
        })
    }

    /// Check the credential vault at startup even if the app closed before first binding.
    pub fn mark_sync_setup_started(&self) -> Result<(), StoreError> {
        self.write(|conn| {
            let tx = conn.transaction().map_err(write_err)?;
            set_state(&tx, "account_setup", "1").map_err(write_err)?;
            tx.commit().map_err(write_err)
        })
    }

    /// Installs an already unwrapped and securely saved DEK. On restart the same account resumes at the stored cursor.
    pub fn install_sync_key(&self, account: &str, dek: Dek) -> Result<SyncPosition, StoreError> {
        let id = AccountId::parse(account).ok_or_else(|| invalid("invalid sync account id"))?;
        let account = account.to_string();
        self.inner.writer.run_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            match get_state(&tx, "account_id").map_err(write_err)? {
                Some(bound) if bound != account => {
                    return Err(invalid("the journal is linked to another account"));
                }
                Some(_) => {
                    if !matches_existing_key(&tx, keys.as_ref(), &id, &dek)? {
                        return Err(invalid(
                            "the journal already uses a different encryption key",
                        ));
                    }
                }
                None => {
                    set_state(&tx, "account_id", &account).map_err(write_err)?;
                    set_state(&tx, "generation", "0").map_err(write_err)?;
                    set_state(&tx, PHASE, PULLING).map_err(write_err)?;
                }
            }
            let position = position(&tx)?;
            tx.commit().map_err(write_err)?;
            *keys = Some(SyncKeys::new(id, dek));
            Ok(position)
        })?
    }

    /// The initial `GenerationChanged` response establishes the server generation for the first pull from zero.
    pub fn start_binding_generation(&self, generation: u64, epoch: i64) -> Result<(), StoreError> {
        if generation == 0 || epoch < 0 {
            return Err(invalid("invalid initial sync generation"));
        }
        self.write_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            keys_for_account(&tx, keys)?;
            let current = position(&tx)?;
            if current.binding != BindingStage::Pulling
                || current.cursor != 0
                || !(current.generation == 0 || current.generation == generation)
                || epoch < current.known_epoch
            {
                return Err(invalid(
                    "the journal has already started pulling from another cursor",
                ));
            }
            set_state(&tx, "generation", &generation.to_string()).map_err(write_err)?;
            set_state(&tx, "known_epoch", &epoch.to_string()).map_err(write_err)?;
            tx.commit().map_err(write_err)
        })
    }

    /// Indicates the initial pull cursor and the stage of the first binding.
    pub fn sync_position(&self) -> Result<Option<SyncPosition>, StoreError> {
        self.read(|conn| {
            let tx = conn.unchecked_transaction().map_err(read_err)?;
            get_state(&tx, "account_id")
                .map_err(read_err)?
                .map(|_| position(&tx))
                .transpose()
        })
    }

    /// Visits a bounded ordered batch of local records, saving progress with any sealed operations it generates.
    pub fn queue_binding_batch(&self, limit: u16, now: &Now) -> Result<BindingStage, StoreError> {
        let limit = limit.clamp(1, BIND_BATCH);
        let at = now.ms;
        self.write_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let seal_keys = keys_for_account(&tx, keys)?;
            let phase = stage(&tx)?;
            if phase != BindingStage::Queueing {
                return Ok(phase);
            }
            let current: usize = state_number(&tx, ENTITY)?;
            let entity = *ORDER
                .get(current)
                .ok_or_else(|| invalid("invalid binding position"))?;
            let after = get_state(&tx, AFTER)
                .map_err(write_err)?
                .unwrap_or_default();
            let rows = local_rows(&tx, entity, &after, limit)?;
            let generation = position(&tx)?.generation.to_string();
            let cause = resync::cause(&tx)?;
            for row in &rows {
                match local_action(&tx, entity, row, &generation, cause)? {
                    ResyncAction::Push => enqueue_upsert(&tx, keys, entity, &row.id, at)?,
                    ResyncAction::Quarantine => {
                        crate::sync_receive::quarantine_missing(&tx, entity, &row.id, at)?
                    }
                    ResyncAction::Nothing => {}
                }
            }
            if rows.len() == usize::from(limit) {
                if let Some(last) = rows.last() {
                    set_state(&tx, AFTER, &last.id).map_err(write_err)?;
                }
                tx.commit().map_err(write_err)?;
                return Ok(BindingStage::Queueing);
            }
            if current + 1 < ORDER.len() {
                set_state(&tx, ENTITY, &(current + 1).to_string()).map_err(write_err)?;
                set_state(&tx, AFTER, "").map_err(write_err)?;
                tx.commit().map_err(write_err)?;
                return Ok(BindingStage::Queueing);
            }
            if crate::sync_purge::queue_tombstones(&tx, seal_keys, limit, at)? == usize::from(limit)
            {
                tx.commit().map_err(write_err)?;
                return Ok(BindingStage::Queueing);
            }
            complete(&tx)?;
            tx.commit().map_err(write_err)?;
            Ok(BindingStage::Complete)
        })
    }
}

pub(crate) fn is_binding(conn: &Connection) -> rusqlite::Result<bool> {
    Ok(get_state(conn, PHASE)?.is_some())
}

fn stage(conn: &Connection) -> Result<BindingStage, StoreError> {
    match get_state(conn, PHASE).map_err(read_err)?.as_deref() {
        Some(PULLING) => Ok(BindingStage::Pulling),
        Some(QUEUEING) => Ok(BindingStage::Queueing),
        None => Ok(BindingStage::Complete),
        Some(_) => Err(invalid("invalid binding stage")),
    }
}

pub(crate) fn position(conn: &Connection) -> Result<SyncPosition, StoreError> {
    Ok(SyncPosition {
        generation: state_number(conn, "generation")?,
        cursor: state_number(conn, "cursor")?,
        known_epoch: state_number(conn, "known_epoch")?,
        binding: stage(conn)?,
    })
}

fn matches_existing_key(
    tx: &Transaction<'_>,
    installed: Option<&SyncKeys>,
    account: &AccountId,
    dek: &Dek,
) -> Result<bool, StoreError> {
    if let Some(installed) = installed {
        return Ok(installed.dek.key_id() == dek.key_id() && installed.dek.key().ct_eq(dek.key()));
    }
    let saved: Option<Vec<u8>> = tx
        .query_row(
            "SELECT envelope FROM change_outbox ORDER BY rowid LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(write_err)?;
    Ok(saved
        .as_deref()
        .is_none_or(|bytes| kinige_crypto::envelope::authenticate(bytes, account, dek).is_ok()))
}

fn state_number<T: std::str::FromStr + Default>(
    conn: &Connection,
    name: &str,
) -> Result<T, StoreError> {
    get_state(conn, name).map_err(read_err)?.map_or_else(
        || Ok(T::default()),
        |value| value.parse().map_err(|_| invalid("invalid sync position")),
    )
}

pub(crate) fn observe(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    incoming: &Versioned,
) -> Result<(), StoreError> {
    if stage(tx)? != BindingStage::Pulling {
        return Ok(());
    }
    let observed = remote_record(tx, entity, id)?;
    let merged = observed.map(|past| kinige_domain::sync::merge(&past, incoming).record);
    let (raw, stamps) = merged
        .as_ref()
        .unwrap_or(incoming)
        .to_columns()
        .map_err(|_| invalid("could not store the remote sync groups"))?;
    tx.prepare_cached(
        "INSERT INTO sync_remote_seen (entity, entity_id, groups_raw, hlc_json) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(entity, entity_id) DO UPDATE SET groups_raw = excluded.groups_raw, hlc_json = excluded.hlc_json",
    ).map_err(write_err)?.execute((entity.table(), id, raw, stamps)).map_err(write_err)?;
    Ok(())
}

pub(crate) fn reach_head(tx: &Transaction<'_>) -> Result<(), StoreError> {
    if stage(tx)? == BindingStage::Pulling {
        set_state(tx, "bound", "1").map_err(write_err)?;
        set_state(tx, PHASE, QUEUEING).map_err(write_err)?;
    }
    Ok(())
}

struct LocalRow {
    id: String,
    known: bool,
    sv: u32,
}

fn local_rows(
    tx: &Transaction<'_>,
    entity: Entity,
    after: &str,
    limit: u16,
) -> Result<Vec<LocalRow>, StoreError> {
    tx.prepare_cached(&format!(
        "SELECT id, server_known, schema_version FROM {} WHERE id > ?1 ORDER BY id LIMIT ?2",
        entity.table(),
    ))
    .map_err(write_err)?
    .query_map((after, limit), |r| {
        Ok(LocalRow {
            id: r.get(0)?,
            known: r.get(1)?,
            sv: r.get(2)?,
        })
    })
    .map_err(write_err)?
    .collect::<Result<Vec<_>, _>>()
    .map_err(write_err)
}

fn remote_record(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
) -> Result<Option<Versioned>, StoreError> {
    let saved: Option<(String, String)> = tx.prepare_cached(
        "SELECT groups_raw, hlc_json FROM sync_remote_seen WHERE entity = ?1 AND entity_id = ?2",
    ).map_err(write_err)?.query_row((entity.table(), id), |r| Ok((r.get(0)?, r.get(1)?)))
        .optional().map_err(write_err)?;
    saved
        .map(|(raw, stamps)| {
            Versioned::from_columns(&raw, &stamps)
                .map_err(|_| invalid("could not read the remote sync groups"))
        })
        .transpose()
}

fn local_action(
    tx: &Transaction<'_>,
    entity: Entity,
    row: &LocalRow,
    generation: &str,
    cause: ResyncCause,
) -> Result<ResyncAction, StoreError> {
    let (queued, unknown, local_revision): (bool, bool, bool) = tx.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM change_outbox WHERE entity = ?1 AND entity_id = ?2 AND acked_seq IS NULL), \
                EXISTS(SELECT 1 FROM pending_unknown WHERE entity = ?1 AND entity_id = ?2 AND generation = ?3), \
                (?1 = 'message_revision' AND EXISTS(SELECT 1 FROM sync_local_revision WHERE revision_id = ?2))",
    ).map_err(write_err)?.query_row((entity.table(), &row.id, generation), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
    .map_err(write_err)?;
    let server = remote_record(tx, entity, &row.id)?;
    let on_server = unknown || server.is_some();
    let newer = if let Some(server) = server.as_ref().filter(|_| !unknown) {
        newer_than_remote(tx, entity, &row.id, server)?
    } else {
        false
    };
    let is_inbox = entity == Entity::Chat && row.id == kinige_domain::groups::INBOX_ID;
    let action = resync_action(
        cause,
        Facts {
            server_known: row.known && !is_inbox,
            on_server,
            newer_than_server: newer,
        },
    );
    Ok(match action {
        ResyncAction::Push
            if queued || local_revision || row.sv > kinige_domain::groups::SCHEMA_VERSION =>
        {
            ResyncAction::Nothing
        }
        other => other,
    })
}

fn newer_than_remote(
    tx: &Transaction<'_>,
    entity: Entity,
    id: &str,
    server: &Versioned,
) -> Result<bool, StoreError> {
    let (raw, stamps): (String, String) = tx
        .prepare_cached(&format!(
            "SELECT groups_raw, hlc_json FROM {} WHERE id = ?1",
            entity.table(),
        ))
        .map_err(write_err)?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(write_err)?;
    let local = Versioned::from_columns(&raw, &stamps)
        .map_err(|_| invalid("could not read a local sync record"))?;
    Ok(kinige_domain::sync::merge(server, &local).changed)
}

fn complete(tx: &Transaction<'_>) -> Result<(), StoreError> {
    resync::clear_cause(tx)?;
    tx.execute("DELETE FROM sync_remote_seen", [])
        .map_err(write_err)?;
    tx.execute(
        "DELETE FROM sync_state WHERE key IN (?1, ?2, ?3)",
        (PHASE, ENTITY, AFTER),
    )
    .map_err(write_err)?;
    Ok(())
}

fn invalid(reason: &str) -> StoreError {
    StoreError::Write(reason.into())
}
