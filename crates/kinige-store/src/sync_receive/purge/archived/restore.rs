use super::{Archive, invalid};
use crate::attachment::{Dirs, Faults};
use crate::error::write_err;
use crate::hlc_state::next_hlc;
use crate::sync_outbox::{Entity, SyncKeys, enqueue_upsert, version_confirmed};
use crate::sync_receive::projection::{self, ProjectionError};
use crate::{Now, Store, StoreError};
use kinige_crypto::ids::conflict_revision_id;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::hlc::is_uuid_v4;
use kinige_domain::message_ops::move_to_chat;
use kinige_domain::rewrite::{Groups, opt_int, req_str};
use kinige_domain::sync::{Group, Versioned, conflict_revision};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior};
use serde_json::{Map, Value, json};
use uuid::Uuid;

mod media;

impl Store {
    /// A restored root has a new identity. The journal and outbox commit with removal from quarantine.
    pub fn restore_sync_quarantine(&self, id: &str, now: &Now) -> Result<String, StoreError> {
        if !is_uuid_v4(id) {
            return Err(invalid());
        }
        let id = id.to_string();
        let at = now.ms;
        let (dirs, faults) = (self.dirs(), self.inner.faults.clone());
        let restored = self.write_with_sync(move |conn, keys| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let root = Archive::load(&tx, &id)?;
            let mut files = media::StagedFiles::default();
            let mut restore = Restore {
                tx: &tx,
                keys,
                at,
                dirs: &dirs,
                faults: &faults,
                files: &mut files,
            };
            let restored = restore.root(&root)?;
            tx.commit().map_err(write_err)?;
            files.committed = true;
            Ok(restored)
        })?;
        self.wake_mirror();
        self.inner.maintenance.wake_now();
        Ok(restored)
    }
}

struct Restore<'a, 'conn> {
    tx: &'a Transaction<'conn>,
    keys: Option<&'a SyncKeys>,
    at: i64,
    dirs: &'a Dirs,
    faults: &'a Faults,
    files: &'a mut media::StagedFiles,
}

impl Restore<'_, '_> {
    fn root(&mut self, root: &Archive) -> Result<String, StoreError> {
        let mut record = editable(root)?;
        match root.entity.ok_or_else(invalid)? {
            Entity::Chat => {
                if root.record_id == INBOX_ID {
                    return Err(StoreError::InboxProtected);
                }
                let id = fresh();
                self.clear_deleted(&mut record)?;
                self.project(Entity::Chat, &id, &record, false)?;
                root.for_each_child(self.tx, |child| {
                    let copy = child.reason == "stale"
                        || self.purged(Entity::Message, &child.record_id)?;
                    self.message(&child, Some(&id), copy, false)?;
                    Ok(())
                })?;
                self.move_survivors(&root.record_id, &id)?;
                root.remove(self.tx)?;
                Ok(id)
            }
            Entity::Message => self.message(root, None, true, true),
            Entity::Revision | Entity::Attachment => {
                let parent = req_str(&object(&record, "core")?, "message_id")?;
                if !self.live(Entity::Message, &parent)? {
                    return Err(StoreError::MessageNotFound);
                }
                self.child(root, &parent, true, true)
            }
        }
    }

    fn message(
        &mut self,
        item: &Archive,
        recovered_chat: Option<&str>,
        copy: bool,
        restore_deleted: bool,
    ) -> Result<String, StoreError> {
        let mut record = editable(item)?;
        let original = req_str(&object(&record, "placement")?, "chat_id")?;
        let chat = match recovered_chat {
            Some(chat) => chat,
            None if self.live(Entity::Chat, &original)? => &original,
            None => INBOX_ID,
        };
        let id = if copy {
            fresh()
        } else {
            item.record_id.clone()
        };
        if restore_deleted {
            self.clear_deleted(&mut record)?;
        }
        if chat != original {
            record = self.move_record(record, chat, !copy)?;
        }
        self.project(Entity::Message, &id, &record, !copy)?;
        item.for_each_child(self.tx, |child| {
            let entity = child.entity.ok_or_else(invalid)?;
            let copy = copy || child.reason == "stale" || self.purged(entity, &child.record_id)?;
            self.child(&child, &id, copy, false)?;
            Ok(())
        })?;
        item.remove(self.tx)?;
        Ok(id)
    }

    fn child(
        &mut self,
        item: &Archive,
        parent: &str,
        copy: bool,
        restore_deleted: bool,
    ) -> Result<String, StoreError> {
        let entity = item.entity.ok_or_else(invalid)?;
        let mut record = editable(item)?;
        if restore_deleted && entity == Entity::Attachment {
            self.clear_deleted(&mut record)?;
        }
        let id = match (entity, copy) {
            (_, false) => item.record_id.clone(),
            (Entity::Attachment, true) => self.copy_attachment(item, &mut record, parent)?,
            (Entity::Revision, true) => self.copy_revision(&mut record, parent)?,
            _ => return Err(invalid()),
        };
        self.project(entity, &id, &record, !copy)?;
        item.remove(self.tx)?;
        Ok(id)
    }

    fn copy_revision(&self, record: &mut Versioned, parent: &str) -> Result<String, StoreError> {
        let mut core = object(record, "core")?;
        let reason = req_str(&core, "reason")?;
        let id = if reason == "conflict" {
            let snapshot = req_str(&core, "snapshot_json")?;
            let data: Map<String, Value> =
                serde_json::from_str(&snapshot).map_err(|_| invalid())?;
            let version = opt_int(&data, "sv")?
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(invalid)?;
            let losing = Group::new(&req_str(&data, "h")?, version, &req_str(&data, "raw")?)
                .map_err(|_| invalid())?;
            let revision =
                conflict_revision(parent, &req_str(&data, "g")?, &losing).map_err(|_| invalid())?;
            let keys = self.keys.ok_or(StoreError::ReadOnly)?;
            conflict_revision_id(keys.dek.rev_key(), &revision).map_err(|_| invalid())?
        } else {
            fresh()
        };
        let stamp = record.get("core").ok_or_else(invalid)?.hlc.clone();
        core.insert("message_id".into(), json!(parent));
        replace(record, "core", &stamp, core)?;
        Ok(id)
    }

    fn move_survivors(&self, old: &str, new: &str) -> Result<(), StoreError> {
        let mut rows = self
            .tx
            .prepare_cached(
                "SELECT id, server_known, groups_raw, hlc_json FROM message
             WHERE chat_id = ?1 AND deleted_at IS NULL AND id > ?2 ORDER BY id LIMIT 50",
            )
            .map_err(write_err)?;
        let mut after = String::new();
        loop {
            let records = rows
                .query_map((old, &after), |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, bool>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                })
                .map_err(write_err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(write_err)?;
            if records.is_empty() {
                return Ok(());
            }
            for (id, known, raw, stamps) in records {
                let record = Versioned::from_columns(&raw, &stamps).map_err(|_| invalid())?;
                let stamp = &record.get("placement").ok_or_else(invalid)?.hlc;
                let confirmed = version_confirmed(self.tx, &id, "placement", stamp, known)?;
                let record = self.move_record(record, new, confirmed)?;
                self.project(Entity::Message, &id, &record, known)?;
                after = id;
            }
        }
    }

    fn move_record(
        &self,
        record: Versioned,
        chat: &str,
        confirmed: bool,
    ) -> Result<Versioned, StoreError> {
        let (raw, hlc) = record.to_columns().map_err(|_| invalid())?;
        let groups = Groups {
            groups_raw: &raw,
            hlc_json: &hlc,
        };
        let change = move_to_chat(&groups, chat, confirmed, &next_hlc(self.tx, self.at)?)?;
        Versioned::from_columns(&change.groups_raw, &change.hlc_json).map_err(|_| invalid())
    }

    fn clear_deleted(&self, record: &mut Versioned) -> Result<(), StoreError> {
        let mut deleted = object(record, "deleted")?;
        deleted.insert("deleted_at".into(), Value::Null);
        replace(record, "deleted", &next_hlc(self.tx, self.at)?, deleted)
    }

    fn project(
        &self,
        entity: Entity,
        id: &str,
        record: &Versioned,
        known: bool,
    ) -> Result<(), StoreError> {
        if record.is_read_only() {
            return Err(StoreError::ReadOnly);
        }
        projection::project(self.tx, entity, id, record, self.at).map_err(|error| match error {
            ProjectionError::Store(error) => error,
            ProjectionError::Invalid => invalid(),
        })?;
        if !known {
            self.tx
                .execute(
                    &format!(
                        "UPDATE {} SET server_known = 0 WHERE id = ?1",
                        entity.table()
                    ),
                    [id],
                )
                .map_err(write_err)?;
        }
        enqueue_upsert(self.tx, self.keys, entity, id, self.at)
    }

    fn live(&self, entity: Entity, id: &str) -> Result<bool, StoreError> {
        let sql = format!(
            "SELECT 1 FROM {} WHERE id = ?1 AND deleted_at IS NULL",
            entity.table()
        );
        self.tx
            .query_row(&sql, [id], |_| Ok(()))
            .optional()
            .map(|row| row.is_some())
            .map_err(write_err)
    }

    fn purged(&self, entity: Entity, id: &str) -> Result<bool, StoreError> {
        self.tx
            .query_row(
                "SELECT 1 FROM tombstone WHERE entity = ?1 AND id = ?2",
                (entity.table(), id),
                |_| Ok(()),
            )
            .optional()
            .map(|row| row.is_some())
            .map_err(write_err)
    }
}

fn editable(item: &Archive) -> Result<Versioned, StoreError> {
    let record = item.record()?;
    if record.is_read_only() {
        return Err(StoreError::ReadOnly);
    }
    Ok(record)
}

fn fresh() -> String {
    Uuid::new_v4().to_string()
}

fn object(record: &Versioned, group: &str) -> Result<Map<String, Value>, StoreError> {
    let value = record.get(group).ok_or_else(invalid)?;
    serde_json::from_str(&value.raw).map_err(|_| invalid())
}

fn replace(
    record: &mut Versioned,
    group: &str,
    stamp: &str,
    value: Map<String, Value>,
) -> Result<(), StoreError> {
    let old = record.get(group).ok_or_else(invalid)?;
    let raw = kinige_domain::jcs::canonical_string(&Value::Object(value)).map_err(|_| invalid())?;
    let next = Group::new(stamp, old.sv, &raw).map_err(|_| invalid())?;
    record.set(group, next);
    Ok(())
}
