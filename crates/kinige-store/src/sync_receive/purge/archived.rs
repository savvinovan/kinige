//! User-facing access to records preserved by a stale pull or a purge.

mod restore;

use super::tombstones::read_record;
use crate::error::{read_err, write_err};
use crate::sync_outbox::Entity;
use crate::{Store, StoreError};
use kinige_domain::hlc::is_uuid_v4;
use kinige_domain::sync::Versioned;
use kinige_domain::sync_ui::{QuarantineCursor, QuarantineEntity, QuarantineEntry};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior};
use serde_json::Value;

impl Store {
    /// Returns a bounded page of found entries. A child's record appears with its quarantined parent.
    pub fn list_sync_quarantine(
        &self,
        after: Option<&QuarantineCursor>,
    ) -> Result<Vec<QuarantineEntry>, StoreError> {
        if after.is_some_and(|cursor| !is_uuid_v4(&cursor.id)) {
            return Err(invalid());
        }
        let (created_at, id) = after.map_or((i64::MAX, ""), |cursor| {
            (cursor.created_at, cursor.id.as_str())
        });
        self.read(|conn| {
            let mut statement = conn.prepare_cached(
                "WITH entries AS (
                   SELECT q.*, CASE WHEN reason != 'malformed' THEN
                       CASE entity
                         WHEN 'message' THEN json_extract(json_extract(payload, '$.groups_raw'), '$.placement.chat_id')
                         WHEN 'attachment' THEN json_extract(json_extract(payload, '$.groups_raw'), '$.core.message_id')
                         WHEN 'message_revision' THEN json_extract(json_extract(payload, '$.groups_raw'), '$.core.message_id')
                       END END AS parent_id,
                       CASE entity WHEN 'message' THEN 'chat' ELSE 'message' END AS parent_entity
                   FROM quarantine q WHERE (created_at, id) < (?1, ?2)
                 )
                 SELECT q.id, q.entity, q.entity_id, CAST(q.payload AS TEXT), q.reason, q.created_at FROM entries q
                 WHERE NOT EXISTS (SELECT 1 FROM quarantine p
                    WHERE p.entity = q.parent_entity AND p.entity_id = q.parent_id AND p.reason != 'malformed')
                 ORDER BY q.created_at DESC, q.id DESC LIMIT 50",
            ).map_err(read_err)?;
            let rows = statement.query_map((created_at, id), Archive::read).map_err(read_err)?;
            rows.map(|row| row.map_err(read_err)?.summary()).collect()
        })
    }

    /// Discards the selected local record and its quarantined descendants. Live records are untouched.
    pub fn discard_sync_quarantine(&self, id: &str) -> Result<(), StoreError> {
        if !is_uuid_v4(id) {
            return Err(invalid());
        }
        let id = id.to_string();
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let item = Archive::load(&tx, &id)?;
            if item.reason != "malformed" {
                remove_descendants(&tx, &item)?;
            }
            item.remove(&tx)?;
            tx.commit().map_err(write_err)
        })?;
        self.inner.maintenance.wake_now();
        Ok(())
    }
}

pub(super) struct Archive {
    pub(super) id: String,
    pub(super) entity: Option<Entity>,
    pub(super) record_id: String,
    payload: Option<String>,
    pub(super) reason: String,
    created_at: i64,
}

impl Archive {
    fn read(row: &Row<'_>) -> rusqlite::Result<Archive> {
        let entity = row.get::<_, String>(1)?;
        let reason: String = row.get(4)?;
        let entity = Entity::parse(&entity);
        if entity.is_none() && reason != "malformed" {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(Archive {
            id: row.get(0)?,
            entity,
            record_id: row.get(2)?,
            payload: if reason == "malformed" {
                None
            } else {
                row.get(3)?
            },
            reason,
            created_at: row.get(5)?,
        })
    }

    pub(super) fn load(conn: &Connection, id: &str) -> Result<Self, StoreError> {
        conn.query_row(
            "SELECT id, entity, entity_id, CAST(payload AS TEXT), reason, created_at FROM quarantine WHERE id = ?1",
            [id],
            Self::read,
        )
        .optional()
        .map_err(read_err)?
        .ok_or_else(invalid)
    }

    pub(super) fn record(&self) -> Result<Versioned, StoreError> {
        read_record(self.payload.as_deref().ok_or_else(invalid)?)
    }

    fn summary(self) -> Result<QuarantineEntry, StoreError> {
        let (label, can_restore) = if self.payload.is_some() {
            let versioned = self.record()?;
            let label = match self.entity {
                Some(Entity::Chat) => label(&versioned, "meta", "title"),
                Some(Entity::Message) => label(&versioned, "body", "body_md"),
                Some(Entity::Attachment) => label(&versioned, "core", "filename"),
                _ => None,
            };
            (label, !versioned.is_read_only())
        } else {
            (None, false)
        };
        Ok(QuarantineEntry {
            cursor: QuarantineCursor {
                id: self.id,
                created_at: self.created_at,
            },
            entity: match self.entity {
                Some(Entity::Chat) => QuarantineEntity::Chat,
                Some(Entity::Message) => QuarantineEntity::Message,
                Some(Entity::Attachment) => QuarantineEntity::Attachment,
                Some(Entity::Revision) => QuarantineEntity::MessageRevision,
                None => QuarantineEntity::Unknown,
            },
            reason: self.reason,
            label,
            can_restore,
        })
    }

    pub(super) fn for_each_child(
        &self,
        tx: &Transaction<'_>,
        mut visit: impl FnMut(Self) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        let (entities, pointer) = match self.entity {
            Some(Entity::Chat) => (["message", "message"], "$.placement.chat_id"),
            Some(Entity::Message) => (["attachment", "message_revision"], "$.core.message_id"),
            _ => return Ok(()),
        };
        let mut statement = tx.prepare_cached(
            "SELECT id, entity, entity_id, CAST(payload AS TEXT), reason, created_at FROM quarantine
             WHERE entity IN (?1, ?2) AND reason != 'malformed'
             AND CASE WHEN reason != 'malformed' THEN json_extract(json_extract(payload, '$.groups_raw'), ?3) END = ?4
             AND id > ?5 ORDER BY id LIMIT 50",
        ).map_err(read_err)?;
        let mut after = String::new();
        loop {
            let children = statement
                .query_map(
                    (entities[0], entities[1], pointer, &self.record_id, &after),
                    Self::read,
                )
                .map_err(read_err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(read_err)?;
            if children.is_empty() {
                return Ok(());
            }
            for child in children {
                after.clone_from(&child.id);
                visit(child)?;
            }
        }
    }

    pub(super) fn remove(&self, tx: &Transaction<'_>) -> Result<(), StoreError> {
        tx.execute("DELETE FROM quarantine WHERE id = ?1", [&self.id])
            .map_err(write_err)?;
        if self.entity == Some(Entity::Attachment) && self.reason != "malformed" {
            tx.execute(
                "DELETE FROM attachment_local WHERE attachment_id = ?1
                 AND NOT EXISTS (SELECT 1 FROM attachment WHERE id = ?1)
                 AND NOT EXISTS (SELECT 1 FROM quarantine WHERE entity = 'attachment' AND entity_id = ?1 AND reason != 'malformed')
                 AND NOT EXISTS (SELECT 1 FROM tombstone WHERE entity = 'attachment' AND id = ?1 AND held IS NOT NULL)",
                [&self.record_id],
            ).map_err(write_err)?;
        }
        Ok(())
    }
}

fn remove_descendants(tx: &Transaction<'_>, root: &Archive) -> Result<(), StoreError> {
    root.for_each_child(tx, |child| {
        remove_descendants(tx, &child)?;
        child.remove(tx)
    })
}

fn label(record: &Versioned, group: &str, field: &str) -> Option<String> {
    let value: Value = serde_json::from_str(&record.get(group)?.raw).ok()?;
    let value = value.get(field)?.as_str()?.trim();
    (!value.is_empty()).then(|| value.chars().take(160).collect())
}

pub(super) fn invalid() -> StoreError {
    StoreError::Write("could not use the quarantined record".into())
}
