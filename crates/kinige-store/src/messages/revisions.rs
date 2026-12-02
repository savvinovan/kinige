//! Version history listing, date jump target, and weighted random entry lookup (slice 14, PRD §2.3, §6).

use crate::error::read_err;
use crate::{Store, StoreError};
use kinige_domain::chat::is_chat_id;
use kinige_domain::forest_year::ForestTarget;
use kinige_domain::history::snapshot_body_md;
use kinige_domain::journal::is_valid_journal_date;
use kinige_domain::{MessageRevisionView, groups::SCHEMA_VERSION};
use rusqlite::{Connection, OptionalExtension};
use uuid::Uuid;

/// Maximum number of saved revisions returned for a single entry.
const REVISIONS_LIMIT: i64 = 200;

/// Weight multiplier for favorites and entries with live photo attachments (PRD §2.3).
const WEIGHT_HIGHLIGHT: u64 = 3;
const WEIGHT_BASE: u64 = 1;

fn first_message_on_day(
    conn: &Connection,
    chat_id: &str,
    journal_date: &str,
) -> Result<Option<String>, StoreError> {
    conn.query_row(
        "SELECT id FROM message WHERE chat_id = ?1 AND journal_date = ?2 AND deleted_at IS NULL \
         ORDER BY created_at ASC, id ASC LIMIT 1",
        (chat_id, journal_date),
        |row| row.get(0),
    )
    .optional()
    .map_err(read_err)
}

impl Store {
    /// Returns saved past versions (`edit` and `conflict` text snapshots) for an entry, newest first.
    /// Unknown message id returns [`StoreError::MessageNotFound`].
    pub fn list_message_revisions(&self, id: &str) -> Result<Vec<MessageRevisionView>, StoreError> {
        let id = id.to_string();
        self.read(move |conn| {
            let exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM message WHERE id = ?1)",
                    [&id],
                    |r| r.get(0),
                )
                .map_err(read_err)?;
            if !exists {
                return Err(StoreError::MessageNotFound);
            }
            let mut stmt = conn
                .prepare_cached(
                    "SELECT id, saved_at, reason, snapshot_json FROM message_revision \
                     WHERE message_id = ?1 AND schema_version <= ?2 \
                     ORDER BY saved_at DESC, id DESC LIMIT ?3",
                )
                .map_err(read_err)?;
            let rows = stmt
                .query_map(
                    rusqlite::params![&id, i64::from(SCHEMA_VERSION), REVISIONS_LIMIT],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    },
                )
                .map_err(read_err)?;
            let mut out = Vec::new();
            for row in rows {
                let (rev_id, saved_at, reason, snapshot_json) = row.map_err(read_err)?;
                if let Some(body_md) = snapshot_body_md(&snapshot_json) {
                    out.push(MessageRevisionView {
                        id: rev_id,
                        saved_at,
                        reason,
                        body_md,
                    });
                }
            }
            Ok(out)
        })
    }

    /// Finds the target entry in `chat_id` for a "Jump to date" pick: first entry on `journal_date`,
    /// otherwise the first entry of the nearest earlier day, otherwise the nearest later day.
    pub fn date_jump_target(
        &self,
        chat_id: &str,
        journal_date: &str,
    ) -> Result<Option<ForestTarget>, StoreError> {
        if !is_valid_journal_date(journal_date) {
            return Err(StoreError::InvalidDate);
        }
        if !is_chat_id(chat_id) {
            return Err(StoreError::ChatNotFound);
        }
        let (chat_id, journal_date) = (chat_id.to_string(), journal_date.to_string());
        self.read(move |conn| {
            let chat_exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM chat WHERE id = ?1 AND deleted_at IS NULL)",
                    [&chat_id],
                    |r| r.get(0),
                )
                .map_err(read_err)?;
            if !chat_exists {
                return Err(StoreError::ChatNotFound);
            }
            if let Some(message_id) = first_message_on_day(conn, &chat_id, &journal_date)? {
                return Ok(Some(ForestTarget {
                    chat_id,
                    message_id,
                    journal_date: Some(journal_date),
                }));
            }
            let nearest_day: Option<String> = conn
                .query_row(
                    "SELECT MAX(journal_date) FROM message \
                     WHERE chat_id = ?1 AND deleted_at IS NULL AND journal_date < ?2",
                    (&chat_id, &journal_date),
                    |r| r.get(0),
                )
                .map_err(read_err)?;
            let fallback_day = match nearest_day {
                Some(day) => Some(day),
                None => conn
                    .query_row(
                        "SELECT MIN(journal_date) FROM message \
                         WHERE chat_id = ?1 AND deleted_at IS NULL AND journal_date > ?2",
                        (&chat_id, &journal_date),
                        |r| r.get(0),
                    )
                    .map_err(read_err)?,
            };
            let Some(day) = fallback_day else {
                return Ok(None);
            };
            Ok(
                first_message_on_day(conn, &chat_id, &day)?.map(|message_id| ForestTarget {
                    chat_id,
                    message_id,
                    journal_date: Some(day),
                }),
            )
        })
    }

    /// Selects a weighted random live entry (PRD §2.3): favorites and entries with non-sticker photo attachments
    /// carry 3x weight. When `chat_id` is `Some`, restricts selection to that chat; otherwise searches all live chats.
    pub fn random_entry(&self, chat_id: Option<&str>) -> Result<Option<ForestTarget>, StoreError> {
        let filter_chat = match chat_id {
            Some(id) if is_chat_id(id) => Some(id.to_string()),
            Some(_) => return Err(StoreError::ChatNotFound),
            None => None,
        };
        let entropy = Uuid::new_v4().as_u128();
        self.read(move |conn| {
            let tx = conn.unchecked_transaction().map_err(read_err)?;
            if let Some(ref cid) = filter_chat {
                let exists: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM chat WHERE id = ?1 AND deleted_at IS NULL)",
                        [cid],
                        |r| r.get(0),
                    )
                    .map_err(read_err)?;
                if !exists {
                    return Err(StoreError::ChatNotFound);
                }
            }
            let weight_expr = format!(
                "CASE WHEN m.favorite_at IS NOT NULL OR EXISTS(\
                 SELECT 1 FROM attachment a \
                 WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.kind = 'image' AND a.sticker = 0\
                 ) THEN {WEIGHT_HIGHLIGHT} ELSE {WEIGHT_BASE} END"
            );
            let total: i64 = tx
                .query_row(
                    &format!(
                        "SELECT COALESCE(SUM({weight_expr}), 0) FROM message m \
                         JOIN chat c ON c.id = m.chat_id \
                         WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL \
                         AND (?1 IS NULL OR m.chat_id = ?1)"
                    ),
                    [&filter_chat],
                    |r| r.get(0),
                )
                .map_err(read_err)?;
            let Ok(total_u64) = u64::try_from(total) else {
                return Ok(None);
            };
            if total_u64 == 0 {
                return Ok(None);
            }
            let target = u64::try_from(entropy % u128::from(total_u64)).unwrap_or(0);
            let mut stmt = tx
                .prepare(&format!(
                    "SELECT m.chat_id, m.id, {weight_expr}, m.journal_date FROM message m \
                     JOIN chat c ON c.id = m.chat_id \
                     WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL \
                     AND (?1 IS NULL OR m.chat_id = ?1) \
                     ORDER BY m.id ASC"
                ))
                .map_err(read_err)?;
            let mut rows = stmt.query([&filter_chat]).map_err(read_err)?;
            let mut acc: u64 = 0;
            while let Some(row) = rows.next().map_err(read_err)? {
                let weight_i64: i64 = row.get(2).map_err(read_err)?;
                let weight = u64::try_from(weight_i64).unwrap_or(WEIGHT_BASE);
                acc = acc.saturating_add(weight);
                if acc > target {
                    let chat_id: String = row.get(0).map_err(read_err)?;
                    let message_id: String = row.get(1).map_err(read_err)?;
                    let journal_date: Option<String> = row.get(3).ok();
                    return Ok(Some(ForestTarget {
                        chat_id,
                        message_id,
                        journal_date,
                    }));
                }
            }
            Ok(None)
        })
    }
}
