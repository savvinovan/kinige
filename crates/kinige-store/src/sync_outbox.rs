//! Durable outgoing operations (ADR-0001 §6.1). The writer seals once, in the transaction that changed the record.

use crate::error::{read_err, write_err};
use crate::hlc_state::get_state;
#[cfg(feature = "test-hooks")]
use crate::hlc_state::set_state;
use crate::{Store, StoreError};
use kinige_crypto::envelope;
use kinige_crypto::header::{GroupStamp, Header, Kind};
use kinige_crypto::{AccountId, CryptoError, Dek, Operation, seal_operation};
use kinige_domain::sync::Versioned;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use std::collections::BTreeMap;
use uuid::Uuid;

/// The writer owns the unwrapped DEK in memory. SQLite only stores the account id and sealed envelopes.
pub(crate) struct SyncKeys {
    pub(crate) account: AccountId,
    pub(crate) dek: Dek,
    #[cfg(feature = "test-hooks")]
    after_enqueue: Option<Box<dyn Fn() + Send>>,
}

impl SyncKeys {
    pub(crate) fn new(account: AccountId, dek: Dek) -> Self {
        Self {
            account,
            dek,
            #[cfg(feature = "test-hooks")]
            after_enqueue: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Entity {
    Chat,
    Message,
    Revision,
    Attachment,
}

impl Entity {
    pub(crate) fn table(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Message => "message",
            Self::Revision => "message_revision",
            Self::Attachment => "attachment",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "chat" => Some(Self::Chat),
            "message" => Some(Self::Message),
            "message_revision" => Some(Self::Revision),
            "attachment" => Some(Self::Attachment),
            _ => None,
        }
    }
}

/// A stored envelope ready for push. A retry uses the same `op_id` and bytes.
pub struct OutboxEntry {
    pub op_id: String,
    pub envelope: Vec<u8>,
}

fn bound_keys<'a>(
    tx: &Transaction<'_>,
    keys: Option<&'a SyncKeys>,
) -> Result<Option<&'a SyncKeys>, StoreError> {
    match get_state(tx, "bound").map_err(write_err)?.as_deref() {
        None => return Ok(None),
        Some("1") => {}
        Some(_) => return Err(StoreError::Write("invalid sync binding state".into())),
    }
    keys_for_account(tx, keys).map(Some)
}

pub(crate) fn keys_for_account<'a>(
    tx: &Transaction<'_>,
    keys: Option<&'a SyncKeys>,
) -> Result<&'a SyncKeys, StoreError> {
    let account = get_state(tx, "account_id")
        .map_err(write_err)?
        .as_deref()
        .and_then(AccountId::parse);
    keys.filter(|keys| Some(keys.account) == account)
        .ok_or_else(|| {
            StoreError::Write("the bound journal's encryption key is unavailable".into())
        })
}

pub(crate) fn enqueue_upsert(
    tx: &Transaction<'_>,
    keys: Option<&SyncKeys>,
    entity: Entity,
    id: &str,
    at: i64,
) -> Result<(), StoreError> {
    let Some(keys) = bound_keys(tx, keys)? else {
        return Ok(());
    };
    let (raw, stamps): (String, String) = tx
        .query_row(
            &format!(
                "SELECT groups_raw, hlc_json FROM {} WHERE id = ?1",
                entity.table()
            ),
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(write_err)?;
    let record = Versioned::from_columns(&raw, &stamps)
        .map_err(|_| StoreError::Write("could not read the saved sync groups".into()))?;
    if record.is_read_only() {
        return Err(StoreError::ReadOnly);
    }
    let mut header = Header {
        entity: entity.table().to_string(),
        id: id.to_string(),
        op: Uuid::new_v4().to_string(),
        kind: Kind::Upsert,
        groups: Default::default(),
        purged_of: None,
        blob: None,
    };
    let mut groups = BTreeMap::new();
    for (name, group) in record.groups() {
        header.groups.insert(
            name.to_string(),
            GroupStamp {
                h: group.hlc.clone(),
                sv: group.sv,
            },
        );
        groups.insert(name.to_string(), group.raw.clone());
    }
    let operation = Operation { header, groups };
    let envelope = match seal_operation(&keys.account, &keys.dek, &operation) {
        Ok(envelope) => envelope,
        Err(CryptoError::PayloadTooLarge) if matches!(entity, Entity::Revision) => {
            tx.execute(
                "INSERT OR IGNORE INTO sync_local_revision (revision_id) VALUES (?1)",
                [id],
            )
            .map_err(write_err)?;
            return Ok(());
        }
        Err(_) => {
            return Err(StoreError::Write(
                "could not seal the sync operation".into(),
            ));
        }
    };
    tx.execute(
        "INSERT INTO change_outbox (op_id, entity, entity_id, envelope, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        (&operation.header.op, entity.table(), id, envelope, at),
    )
    .map_err(write_err)?;
    #[cfg(feature = "test-hooks")]
    if let Some(after_enqueue) = &keys.after_enqueue {
        after_enqueue();
    }
    Ok(())
}

/// Whether the current `body` or `placement` came from another device or is no longer pending (ADR-0001 §3.4).
pub(crate) fn message_group_confirmed(
    tx: &Transaction<'_>,
    id: &str,
    hlc_json: &str,
    group: &str,
    server_known: bool,
) -> Result<bool, StoreError> {
    let groups: BTreeMap<String, GroupStamp> = serde_json::from_str(hlc_json)
        .map_err(|_| StoreError::Write("invalid saved sync stamps".into()))?;
    let stamp = groups
        .get(group)
        .ok_or_else(|| StoreError::Write("saved sync group is missing its stamp".into()))?;
    version_confirmed(tx, id, group, &stamp.h, server_known)
}

pub(crate) fn version_confirmed(
    tx: &Transaction<'_>,
    id: &str,
    group: &str,
    stamp: &str,
    server_known: bool,
) -> Result<bool, StoreError> {
    let (_, author) = kinige_domain::hlc::parse(stamp)
        .map_err(|_| StoreError::Write("invalid saved sync stamp".into()))?;
    let device = get_state(tx, "device_id")
        .map_err(write_err)?
        .ok_or_else(|| StoreError::Write("the journal has no device id".into()))?;
    if author != device {
        return Ok(true);
    }
    if !server_known {
        return Ok(false);
    }

    // These envelopes were sealed by this writer. The HLCs are visible in their header; no content is decrypted here.
    let mut statement = tx
        .prepare_cached(
            "SELECT envelope FROM change_outbox WHERE entity = 'message' AND entity_id = ?1 \
         AND acked_seq IS NULL ORDER BY rowid DESC",
        )
        .map_err(write_err)?;
    let mut rows = statement.query([id]).map_err(write_err)?;
    while let Some(row) = rows.next().map_err(write_err)? {
        let bytes = row
            .get_ref(0)
            .map_err(write_err)?
            .as_blob()
            .map_err(|_| StoreError::Write("invalid saved sync envelope".into()))?;
        let header = envelope::peek(bytes)
            .and_then(|peeked| Header::parse(peeked.header))
            .map_err(|_| StoreError::Write("invalid saved sync envelope".into()))?;
        if header
            .groups
            .get(group)
            .is_some_and(|pending| pending.h == stamp)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn discard_covered(tx: &Transaction<'_>, cursor: i64) -> Result<(), StoreError> {
    tx.execute("DELETE FROM change_outbox WHERE acked_seq <= ?1", [cursor])
        .map_err(write_err)?;
    Ok(())
}

impl Store {
    /// Reads unacknowledged rows in the order the writer created them. A push may read the same rows again after a failure.
    pub fn sync_outbox(&self, limit: u16) -> Result<Vec<OutboxEntry>, StoreError> {
        self.read(|conn| {
            if crate::sync_binding::is_binding(conn).map_err(read_err)? {
                return Ok(Vec::new());
            }
            let mut rows = conn
                .prepare_cached("SELECT op_id, envelope FROM change_outbox WHERE acked_seq IS NULL ORDER BY rowid LIMIT ?1")
                .map_err(read_err)?;
            rows.query_map([limit], |row| {
                Ok(OutboxEntry { op_id: row.get(0)?, envelope: row.get(1)? })
            })
            .map_err(read_err)?
            .collect::<Result<_, _>>()
            .map_err(read_err)
        })
    }

    /// Records an `ok` or `duplicate` result. A late ack from an earlier server generation is ignored.
    pub fn record_sync_ack(
        &self,
        generation: u64,
        op_id: &str,
        seq: i64,
    ) -> Result<(), StoreError> {
        let op_id = op_id.to_string();
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            if get_state(&tx, "generation").map_err(write_err)?.as_deref()
                != Some(&generation.to_string())
            {
                return Ok(());
            }
            let pending: Option<(String, String, Option<i64>)> = tx
                .query_row(
                    "SELECT entity, entity_id, acked_seq FROM change_outbox WHERE op_id = ?1",
                    [&op_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()
                .map_err(write_err)?;
            let Some((entity, id, previous)) = pending else {
                return Ok(());
            };
            if seq <= 0 || previous.is_some_and(|previous| previous != seq) {
                return Err(StoreError::Write(
                    "invalid sync acknowledgement sequence".into(),
                ));
            }
            let entity = Entity::parse(&entity)
                .ok_or_else(|| StoreError::Write("invalid sync outbox entity".into()))?;
            tx.execute(
                "UPDATE change_outbox SET acked_seq = ?1 WHERE op_id = ?2",
                (seq, op_id),
            )
            .map_err(write_err)?;
            tx.execute(
                &format!(
                    "UPDATE {} SET server_known = 1 WHERE id = ?1",
                    entity.table()
                ),
                [id],
            )
            .map_err(write_err)?;
            discard_covered(&tx, cursor(&tx)?)?;
            tx.commit().map_err(write_err)
        })
    }
}

pub(crate) fn cursor(tx: &Transaction<'_>) -> Result<i64, StoreError> {
    get_state(tx, "cursor")
        .map_err(write_err)?
        .map_or(Ok(0), |seq| {
            seq.parse()
                .map_err(|_| StoreError::Write("invalid stored sync cursor".into()))
        })
}

#[cfg(feature = "test-hooks")]
impl Store {
    /// Tests only. Simulates completion of the initial pull and installs a synthetic key in the normal writer.
    #[doc(hidden)]
    pub fn bind_sync_for_test(
        &self,
        account: &str,
        dek: Dek,
        generation: u64,
    ) -> Result<(), StoreError> {
        let account_id = AccountId::parse(account)
            .ok_or_else(|| StoreError::Internal("invalid test account id".into()))?;
        let account = account.to_string();
        self.inner.writer.run_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            set_state(&tx, "account_id", &account).map_err(write_err)?;
            set_state(&tx, "generation", &generation.to_string()).map_err(write_err)?;
            set_state(&tx, "bound", "1").map_err(write_err)?;
            tx.commit().map_err(write_err)?;
            *keys = Some(SyncKeys::new(account_id, dek));
            Ok(())
        })?
    }

    /// Tests only. Pauses a normal write after both its record and envelope have been inserted, before commit.
    #[doc(hidden)]
    pub fn set_after_enqueue_hook_for_test(
        &self,
        hook: impl Fn() + Send + 'static,
    ) -> Result<(), StoreError> {
        self.inner.writer.run_with_sync(move |_, keys| {
            let keys = keys
                .as_mut()
                .ok_or_else(|| StoreError::Internal("test binding missing".into()))?;
            keys.after_enqueue = Some(Box::new(hook));
            Ok(())
        })?
    }

    /// Tests only. The production pull will commit the cursor and outbox cleanup along with the applied page.
    #[doc(hidden)]
    pub fn advance_sync_cursor_for_test(&self, seq: i64) -> Result<(), StoreError> {
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            set_state(&tx, "cursor", &seq.to_string()).map_err(write_err)?;
            discard_covered(&tx, seq)?;
            tx.commit().map_err(write_err)
        })
    }
}
