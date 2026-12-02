//! Cross-chat smart views (favorites, open/done/all tasks) and per-chat pinned entries (slice 15).

use crate::error::read_err;
use crate::view::{VIEW_COLUMNS, VIEW_LEN, view_from_row, view_from_row_at};
use crate::{Store, StoreError};
use kinige_domain::chat_color::resolve_color;
use kinige_domain::{
    MAX_PINNED_MESSAGES, MAX_SMART_LIMIT, MessageView, SmartEntry, SmartViewKind, SmartViewPage,
};

impl Store {
    /// Lists live entries across all non-trashed chats for a smart view (`Favorites`, `TasksOpen`,
    /// `TasksDone`, `TasksAll`), together with total `favorites_count` and `open_tasks_count`.
    pub fn list_smart_entries(
        &self,
        kind: SmartViewKind,
        limit: u32,
    ) -> Result<SmartViewPage, StoreError> {
        let clamped = limit.clamp(1, MAX_SMART_LIMIT);
        let fetch = i64::from(clamped) + 1;
        self.read(move |conn| {
            let conn = &conn.unchecked_transaction().map_err(read_err)?;
            let (where_clause, order_clause) = match kind {
                SmartViewKind::Favorites => (
                    "m.favorite_at IS NOT NULL",
                    "m.favorite_at DESC, m.id DESC",
                ),
                SmartViewKind::TasksOpen => (
                    "m.is_task = 1 AND m.task_done_at IS NULL",
                    "m.journal_date DESC, m.created_at DESC, m.id DESC",
                ),
                SmartViewKind::TasksDone => (
                    "m.is_task = 1 AND m.task_done_at IS NOT NULL",
                    "m.task_done_at DESC, m.id DESC",
                ),
                SmartViewKind::TasksAll => (
                    "m.is_task = 1",
                    "(m.task_done_at IS NOT NULL) ASC, m.journal_date DESC, m.created_at DESC, m.id DESC",
                ),
            };
            let sql = format!(
                "SELECT {VIEW_COLUMNS}, c.title, c.icon, c.is_inbox, c.color \
                 FROM message m JOIN chat c ON c.id = m.chat_id \
                 WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL \
                 AND typeof(m.body_md) = 'text' AND {where_clause} \
                 ORDER BY {order_clause} LIMIT ?1"
            );
            let mut stmt = conn.prepare(&sql).map_err(read_err)?;
            let mut rows = stmt.query([fetch]).map_err(read_err)?;
            let mut items = Vec::new();
            while let Some(row) = rows.next().map_err(read_err)? {
                let message = view_from_row_at(row, 0).map_err(read_err)?;
                let chat_title: String = row.get(VIEW_LEN).map_err(read_err)?;
                let chat_icon: Option<String> = row.get(VIEW_LEN + 1).map_err(read_err)?;
                let chat_is_inbox: bool = row.get::<_, i64>(VIEW_LEN + 2).map_err(read_err)? != 0;
                let stored_color: Option<String> = row.get(VIEW_LEN + 3).map_err(read_err)?;
                let chat_color = resolve_color(&message.chat_id, stored_color.as_deref());
                items.push(SmartEntry {
                    message,
                    chat_title,
                    chat_icon,
                    chat_is_inbox,
                    chat_color,
                });
            }
            let has_more = items.len() > clamped as usize;
            if has_more {
                items.truncate(clamped as usize);
            }
            let (favorites_count, open_tasks_count): (i64, i64) = conn
                .query_row(
                    "SELECT \
                       COALESCE(SUM(m.favorite_at IS NOT NULL), 0), \
                       COALESCE(SUM(m.is_task = 1 AND m.task_done_at IS NULL), 0) \
                     FROM message m JOIN chat c ON c.id = m.chat_id \
                     WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL AND typeof(m.body_md) = 'text'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .map_err(read_err)?;
            Ok(SmartViewPage {
                items,
                favorites_count,
                open_tasks_count,
                has_more,
            })
        })
    }

    /// Lists live pinned entries in `chat_id`, newest-pinned first (capped at `MAX_PINNED_MESSAGES`).
    /// Returns `ChatNotFound` when `chat_id` does not exist or is in the trash.
    pub fn list_pinned_messages(&self, chat_id: &str) -> Result<Vec<MessageView>, StoreError> {
        let chat_id = chat_id.to_string();
        self.read(move |conn| {
            let conn = &conn.unchecked_transaction().map_err(read_err)?;
            let exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM chat WHERE id = ?1 AND deleted_at IS NULL)",
                    [&chat_id],
                    |row| row.get(0),
                )
                .map_err(read_err)?;
            if !exists {
                return Err(StoreError::ChatNotFound);
            }
            let sql = format!(
                "SELECT {VIEW_COLUMNS} FROM message m \
                 WHERE m.chat_id = ?1 AND m.deleted_at IS NULL AND m.pinned_at IS NOT NULL \
                 AND typeof(m.body_md) = 'text' \
                 ORDER BY m.pinned_at DESC, m.id DESC LIMIT ?2"
            );
            let mut stmt = conn.prepare(&sql).map_err(read_err)?;
            let rows = stmt
                .query_map(
                    rusqlite::params![&chat_id, i64::from(MAX_PINNED_MESSAGES)],
                    view_from_row,
                )
                .map_err(read_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(read_err)
        })
    }
}
