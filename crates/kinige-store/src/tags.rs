//! Entry tags (`message_tag`, slice 3) plus Tag Explorer listing and atomic bulk rename/merge (slice 16).

use crate::error::{read_err, write_err};
use crate::message_body::edit_body;
use crate::messages::{begin, load};
use crate::stickers::is_sticker_entry;
use crate::{Now, Store, StoreError};
use kinige_domain::tag_rename::{normalize_tag_name, rename_tag_in_body};
use kinige_domain::tags::parse_tags;
use kinige_domain::{TagRenameReport, TagSummary};
use rusqlite::Connection;

/// Replaces an entry's tags with the tags of its current `body_md`.
pub(crate) fn replace_tags(
    conn: &Connection,
    message_id: &str,
    body_md: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM message_tag WHERE message_id = ?1",
        [message_id],
    )?;
    insert_tags(conn, message_id, body_md)
}

fn insert_tags(conn: &Connection, message_id: &str, body_md: &str) -> rusqlite::Result<()> {
    for tag in parse_tags(body_md) {
        conn.execute(
            "INSERT OR IGNORE INTO message_tag (message_id, tag) VALUES (?1, ?2)",
            (message_id, tag),
        )?;
    }
    Ok(())
}

/// Recomputes the tags of all entries (migration 3 / full import): always derived from `body_md`.
pub(crate) fn rebuild_all(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM message_tag", [])?;
    let mut statement =
        conn.prepare("SELECT id, body_md FROM message WHERE typeof(body_md) = 'text'")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let body: String = row.get(1)?;
        insert_tags(conn, &id, &body)?;
    }
    Ok(())
}

impl Store {
    /// Lists all `#tags` across live entries (optionally scoped to `chat_id`), sorted by frequency desc then name asc.
    pub fn list_tags(&self, chat_id: Option<&str>) -> Result<Vec<TagSummary>, StoreError> {
        let chat_id = chat_id.map(str::to_string);
        self.read(move |conn| {
            let conn = &conn.unchecked_transaction().map_err(read_err)?;
            let mut stmt = conn
                .prepare(
                    "SELECT mt.tag, COUNT(*) AS cnt \
                     FROM message_tag mt \
                     JOIN message m ON m.id = mt.message_id \
                     JOIN chat c ON c.id = m.chat_id \
                     WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL \
                     AND typeof(m.body_md) = 'text' \
                     AND (?1 IS NULL OR m.chat_id = ?1) \
                     GROUP BY mt.tag \
                     ORDER BY cnt DESC, mt.tag ASC",
                )
                .map_err(read_err)?;
            let rows = stmt
                .query_map([chat_id.as_deref()], |row| {
                    Ok(TagSummary {
                        tag: row.get(0)?,
                        count: row.get(1)?,
                    })
                })
                .map_err(read_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(read_err)
        })
    }

    /// Renames `#from_tag` to `#to_tag` across all live writable non-sticker entries in one transaction.
    /// Produces normal `edit` revisions, updates FTS/tags/mirror/HLC/sync outbox, and naturally merges when `#to_tag` already exists.
    pub fn rename_tag(
        &self,
        from_tag: &str,
        to_tag: &str,
        now: &Now,
    ) -> Result<TagRenameReport, StoreError> {
        let from = normalize_tag_name(from_tag).ok_or(StoreError::TagInvalid)?;
        let to = normalize_tag_name(to_tag).ok_or(StoreError::TagInvalid)?;
        if from == to {
            return Ok(TagRenameReport {
                updated: 0,
                skipped: 0,
            });
        }
        let now = now.clone();
        let report = self.write_with_sync(move |conn, keys| {
            let tx = begin(conn)?;
            let ids: Vec<String> = {
                let mut stmt = tx
                    .prepare(
                        "SELECT mt.message_id \
                         FROM message_tag mt \
                         JOIN message m ON m.id = mt.message_id \
                         JOIN chat c ON c.id = m.chat_id \
                         WHERE mt.tag = ?1 AND m.deleted_at IS NULL AND c.deleted_at IS NULL \
                         AND typeof(m.body_md) = 'text' \
                         ORDER BY m.created_at ASC, m.id ASC",
                    )
                    .map_err(read_err)?;
                let rows = stmt
                    .query_map([&from], |row| row.get(0))
                    .map_err(read_err)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(read_err)?
            };

            let mut updated = 0i64;
            let mut skipped = 0i64;
            for id in ids {
                let loaded = load(&tx, &id)?;
                if loaded.ensure_writable().is_err() || is_sticker_entry(&tx, &id)? {
                    skipped += 1;
                    continue;
                }
                let Some(new_body) = rename_tag_in_body(&loaded.columns.body_md, &from, &to) else {
                    continue;
                };
                tx.execute_batch("SAVEPOINT tag_rename_entry")
                    .map_err(write_err)?;
                match edit_body(&tx, keys, &loaded, &new_body, &now) {
                    Ok(()) => {
                        tx.execute_batch("RELEASE tag_rename_entry")
                            .map_err(write_err)?;
                        updated += 1;
                    }
                    Err(StoreError::ReadOnly | StoreError::TooLarge) => {
                        tx.execute_batch("ROLLBACK TO tag_rename_entry; RELEASE tag_rename_entry")
                            .map_err(write_err)?;
                        skipped += 1;
                    }
                    Err(err) => {
                        let _ = tx.execute_batch(
                            "ROLLBACK TO tag_rename_entry; RELEASE tag_rename_entry",
                        );
                        return Err(err);
                    }
                }
            }
            tx.commit().map_err(write_err)?;
            Ok(TagRenameReport { updated, skipped })
        })?;
        if report.updated > 0 {
            self.wake_mirror();
        }
        Ok(report)
    }
}
