//! Local store helpers for opt-in semantic search (PRD §12+, Spike S6, slice 17).
//! Strictly excludes AI-excluded chats (`chat.ai_excluded != 0`), trashed chats/messages, and stickers.

use crate::error::{read_err, write_err};
use crate::settings::{get_setting, set_setting};
use crate::view::{VIEW_COLUMNS, VIEW_LEN, view_from_row_at};
use crate::{Store, StoreError};
use kinige_domain::chat_color::resolve_color;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::journal::is_valid_journal_date;
use kinige_domain::search::{highlight_terms, snippet};
use kinige_domain::{SearchFilters, SearchHit, SemanticModel};
use rusqlite::{OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub(crate) const KEY_SEMANTIC_SEARCH: &str = "semantic_search";
const KEY_SEMANTIC_MODEL: &str = "semantic_model";
const KEY_OPENROUTER_KEY_SAVED: &str = "openrouter_key_saved";
const SNIPPET_CHARS: usize = 200;

/// One live, non-AI-excluded entry eligible for local semantic indexing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticCandidate {
    pub id: String,
    pub body_md: String,
    pub body_sha256: [u8; 32],
}

impl Store {
    /// Whether opt-in semantic search is enabled (`false` by default).
    pub fn semantic_search_enabled(&self) -> Result<bool, StoreError> {
        self.read(|conn| {
            Ok(get_setting(conn, KEY_SEMANTIC_SEARCH)
                .map_err(read_err)?
                .as_deref()
                == Some("1"))
        })
    }

    pub fn set_semantic_search(&self, enabled: bool) -> Result<(), StoreError> {
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            set_setting(&tx, KEY_SEMANTIC_SEARCH, if enabled { "1" } else { "0" })
                .map_err(write_err)?;
            tx.commit().map_err(write_err)
        })
    }

    /// Configured OpenRouter embedding model (defaults to `TextEmbedding3Small`).
    pub fn semantic_model(&self) -> Result<SemanticModel, StoreError> {
        self.read(|conn| {
            Ok(get_setting(conn, KEY_SEMANTIC_MODEL)
                .map_err(read_err)?
                .as_deref()
                .map_or(SemanticModel::default(), SemanticModel::from_setting))
        })
    }

    pub fn set_semantic_model(&self, model: SemanticModel) -> Result<(), StoreError> {
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            set_setting(&tx, KEY_SEMANTIC_MODEL, model.as_setting()).map_err(write_err)?;
            tx.commit().map_err(write_err)
        })
    }

    /// Local indicator flag (the actual key lives only in `NativeVault`, never in SQLite).
    pub fn openrouter_key_saved(&self) -> Result<bool, StoreError> {
        self.read(|conn| {
            Ok(get_setting(conn, KEY_OPENROUTER_KEY_SAVED)
                .map_err(read_err)?
                .as_deref()
                == Some("1"))
        })
    }

    pub fn set_openrouter_key_saved(&self, saved: bool) -> Result<(), StoreError> {
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            set_setting(&tx, KEY_OPENROUTER_KEY_SAVED, if saved { "1" } else { "0" })
                .map_err(write_err)?;
            tx.commit().map_err(write_err)
        })
    }

    /// Returns all live, non-empty, non-sticker entries from live chats where `ai_excluded = 0`.
    pub fn list_semantic_candidates(&self) -> Result<Vec<SemanticCandidate>, StoreError> {
        self.read(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT m.id, m.body_md \
                     FROM message m \
                     JOIN chat c ON c.id = m.chat_id \
                     WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL AND c.ai_excluded = 0 \
                       AND typeof(m.body_md) = 'text' AND trim(m.body_md) != '' \
                       AND NOT EXISTS (SELECT 1 FROM attachment a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.sticker != 0) \
                     ORDER BY m.created_at DESC, m.id DESC",
                )
                .map_err(read_err)?;
            let rows = stmt
                .query_map([], |row| {
                    let body_md: String = row.get(1)?;
                    let body_sha256: [u8; 32] = Sha256::digest(body_md.as_bytes()).into();
                    Ok(SemanticCandidate {
                        id: row.get(0)?,
                        body_md,
                        body_sha256,
                    })
                })
                .map_err(read_err)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(read_err)
        })
    }

    /// Count of live entries eligible for semantic indexing (respecting `ai_excluded = 0`).
    pub fn count_semantic_candidates(&self) -> Result<i64, StoreError> {
        self.read(|conn| {
            conn.query_row(
                "SELECT COUNT(*) \
                 FROM message m \
                 JOIN chat c ON c.id = m.chat_id \
                 WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL AND c.ai_excluded = 0 \
                   AND typeof(m.body_md) = 'text' AND trim(m.body_md) != '' \
                   AND NOT EXISTS (SELECT 1 FROM attachment a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.sticker != 0)",
                [],
                |row| row.get(0),
            )
            .map_err(read_err)
        })
    }

    /// IDs of live entries eligible for semantic indexing (respecting `ai_excluded = 0`).
    pub fn list_semantic_eligible_ids(
        &self,
    ) -> Result<std::collections::HashSet<String>, StoreError> {
        self.read(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT m.id \
                     FROM message m \
                     JOIN chat c ON c.id = m.chat_id \
                     WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL AND c.ai_excluded = 0 \
                       AND typeof(m.body_md) = 'text' AND trim(m.body_md) != '' \
                       AND NOT EXISTS (SELECT 1 FROM attachment a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.sticker != 0)",
                )
                .map_err(read_err)?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(read_err)?;
            rows.collect::<Result<std::collections::HashSet<_>, _>>()
                .map_err(read_err)
        })
    }

    /// Loads `SearchHit`s for an ordered list of semantic-only candidate message IDs, strictly enforcing live status,
    /// `ai_excluded = 0`, non-empty/non-sticker content, and all active `SearchFilters`.
    pub fn load_semantic_hits(
        &self,
        ordered_ids: &[String],
        query: &str,
        filters: &SearchFilters,
    ) -> Result<Vec<SearchHit>, StoreError> {
        if ordered_ids.is_empty() {
            return Ok(Vec::new());
        }
        for date in [&filters.from, &filters.to].into_iter().flatten() {
            if !is_valid_journal_date(date) {
                return Err(StoreError::InvalidDate);
            }
        }
        let ids: Vec<String> = ordered_ids.to_vec();
        let query_owned = query.to_string();
        let filters = filters.clone();
        self.read(move |conn| {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT {VIEW_COLUMNS}, c.title, c.icon, c.id = ?1, c.color \
                     FROM message m \
                     JOIN chat c ON c.id = m.chat_id \
                     WHERE m.id = ?2 AND m.deleted_at IS NULL AND c.deleted_at IS NULL AND c.ai_excluded = 0 \
                       AND typeof(m.body_md) = 'text' AND trim(m.body_md) != '' \
                       AND NOT EXISTS (SELECT 1 FROM attachment a WHERE a.message_id = m.id AND a.deleted_at IS NULL AND a.sticker != 0) \
                       AND (?3 = 0 OR m.favorite_at IS NOT NULL) \
                       AND (?4 = 0 OR m.is_task = 1) \
                       AND (?5 IS NULL OR m.chat_id = ?5) \
                       AND (?6 IS NULL OR m.journal_date >= ?6) \
                       AND (?7 IS NULL OR m.journal_date <= ?7)"
                ))
                .map_err(read_err)?;
            let mut by_id: HashMap<String, SearchHit> = HashMap::with_capacity(ids.len());
            for id in &ids {
                if by_id.contains_key(id) {
                    continue;
                }
                let found = stmt
                    .query_row(
                        rusqlite::params![
                            INBOX_ID,
                            id,
                            i64::from(filters.favorite),
                            i64::from(filters.tasks),
                            filters.chat_id.as_deref(),
                            filters.from.as_deref(),
                            filters.to.as_deref(),
                        ],
                        |row| {
                            let message = view_from_row_at(row, 0)?;
                            let chat_title: String = row.get(VIEW_LEN)?;
                            let chat_icon: Option<String> = row.get(VIEW_LEN + 1)?;
                            let chat_is_inbox: bool = row.get(VIEW_LEN + 2)?;
                            let stored_color: Option<String> = row.get(VIEW_LEN + 3)?;
                            let terms = highlight_terms(&message.body_md, &query_owned);
                            Ok(SearchHit {
                                snippet: snippet(&message.body_md, &terms, SNIPPET_CHARS),
                                terms,
                                chat_color: resolve_color(
                                    &message.chat_id,
                                    stored_color.as_deref(),
                                ),
                                message,
                                chat_title,
                                chat_icon,
                                chat_is_inbox,
                            })
                        },
                    )
                    .optional()
                    .map_err(read_err)?;
                if let Some(hit) = found {
                    by_id.insert(id.clone(), hit);
                }
            }
            let mut ordered = Vec::with_capacity(by_id.len());
            for id in &ids {
                if let Some(hit) = by_id.remove(id) {
                    ordered.push(hit);
                }
            }
            Ok(ordered)
        })
    }
}
