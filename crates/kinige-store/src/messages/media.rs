//! Shared Media / Files / Voice / Links panel queries (slice 16).

use crate::error::read_err;
use crate::{Store, StoreError};
use kinige_domain::attachment::sticker::clean_emoji;
use kinige_domain::attachment::{
    AttachmentKind, AttachmentState, AttachmentView, waveform_from_hex,
};
use kinige_domain::chat_color::resolve_color;
use kinige_domain::link_preview::extract_urls;
use kinige_domain::{
    MAX_SHARED_MEDIA_LIMIT, SharedMediaCounts, SharedMediaItem, SharedMediaKind, SharedMediaPage,
};
use rusqlite::{Connection, Row};

const MAX_SNIPPET_CHARS: usize = 160;
const LINK_SCAN_LIMIT: i64 = 5000;

impl Store {
    /// Lists live shared media, files, voice notes, or links for one chat (`Some(chat_id)`) or across all chats (`None`),
    /// together with live counts for all four tabs.
    pub fn list_shared_media(
        &self,
        chat_id: Option<&str>,
        kind: SharedMediaKind,
        limit: u32,
    ) -> Result<SharedMediaPage, StoreError> {
        let clamped = limit.clamp(1, MAX_SHARED_MEDIA_LIMIT);
        let chat_id = chat_id.map(str::to_string);
        self.read(move |conn| {
            let conn = &conn.unchecked_transaction().map_err(read_err)?;
            if let Some(cid) = chat_id.as_deref() {
                let exists: bool = conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM chat WHERE id = ?1 AND deleted_at IS NULL)",
                        [cid],
                        |row| row.get(0),
                    )
                    .map_err(read_err)?;
                if !exists {
                    return Err(StoreError::ChatNotFound);
                }
            }
            let (media_count, files_count, voice_count) =
                attachment_counts(conn, chat_id.as_deref())?;
            let (link_items_all, links_count) = collect_links(
                conn,
                chat_id.as_deref(),
                clamped,
                kind == SharedMediaKind::Links,
            )?;
            let counts = SharedMediaCounts {
                media: media_count,
                files: files_count,
                voice: voice_count,
                links: links_count,
            };

            let (items, has_more) = match kind {
                SharedMediaKind::Links => {
                    let has_more = link_items_all.len() > clamped as usize;
                    let mut items = link_items_all;
                    items.truncate(clamped as usize);
                    (items, has_more)
                }
                SharedMediaKind::Media | SharedMediaKind::Files | SharedMediaKind::Voice => {
                    query_attachment_items(conn, chat_id.as_deref(), kind, clamped)?
                }
            };
            Ok(SharedMediaPage {
                items,
                counts,
                has_more,
            })
        })
    }
}

fn attachment_counts(
    conn: &Connection,
    chat_id: Option<&str>,
) -> Result<(i64, i64, i64), StoreError> {
    conn.query_row(
        "SELECT \
           COALESCE(SUM(a.kind = 'image' AND COALESCE(a.sticker, 0) = 0), 0), \
           COALESCE(SUM(a.kind IN ('file', 'video') OR (a.kind = 'audio' AND a.duration_ms IS NULL)), 0), \
           COALESCE(SUM(a.kind = 'audio' AND a.duration_ms IS NOT NULL), 0) \
         FROM attachment a \
         JOIN message m ON m.id = a.message_id \
         JOIN chat c ON c.id = m.chat_id \
         WHERE a.deleted_at IS NULL AND m.deleted_at IS NULL AND c.deleted_at IS NULL \
         AND (?1 IS NULL OR m.chat_id = ?1)",
        [chat_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .map_err(read_err)
}

fn query_attachment_items(
    conn: &Connection,
    chat_id: Option<&str>,
    kind: SharedMediaKind,
    limit: u32,
) -> Result<(Vec<SharedMediaItem>, bool), StoreError> {
    let filter = match kind {
        SharedMediaKind::Media => "a.kind = 'image' AND COALESCE(a.sticker, 0) = 0",
        SharedMediaKind::Files => {
            "a.kind IN ('file', 'video') OR (a.kind = 'audio' AND a.duration_ms IS NULL)"
        }
        SharedMediaKind::Voice => "a.kind = 'audio' AND a.duration_ms IS NOT NULL",
        SharedMediaKind::Links => return Ok((Vec::new(), false)),
    };
    let fetch = i64::from(limit) + 1;
    let sql = format!(
        "SELECT m.id, m.chat_id, c.title, c.icon, c.is_inbox, c.color, \
                m.journal_date, m.created_at, m.created_tz, m.body_md, \
                a.id, a.kind, a.filename, a.display_name, a.description, \
                a.spoiler, a.sticker, a.sticker_emoji, a.mime, a.byte_size, \
                a.width, a.height, a.duration_ms, \
                COALESCE(l.state, 'missing'), \
                CASE WHEN typeof(l.waveform) = 'blob' THEN hex(l.waveform) ELSE NULL END \
         FROM attachment a \
         JOIN message m ON m.id = a.message_id \
         JOIN chat c ON c.id = m.chat_id \
         LEFT JOIN attachment_local l ON l.attachment_id = a.id \
         WHERE a.deleted_at IS NULL AND m.deleted_at IS NULL AND c.deleted_at IS NULL \
         AND (?1 IS NULL OR m.chat_id = ?1) AND {filter} \
         ORDER BY m.created_at DESC, a.sort_index ASC, a.id ASC \
         LIMIT ?2"
    );
    let mut stmt = conn.prepare(&sql).map_err(read_err)?;
    let mut rows = stmt
        .query(rusqlite::params![chat_id, fetch])
        .map_err(read_err)?;
    let mut items = Vec::new();
    while let Some(row) = rows.next().map_err(read_err)? {
        if let Some(item) = attachment_row_to_item(row).map_err(read_err)? {
            items.push(item);
        }
    }
    let has_more = items.len() > limit as usize;
    items.truncate(limit as usize);
    Ok((items, has_more))
}

fn attachment_row_to_item(row: &Row<'_>) -> rusqlite::Result<Option<SharedMediaItem>> {
    let kind_str: String = row.get(11)?;
    let Some(kind) = AttachmentKind::parse(&kind_str) else {
        return Ok(None);
    };
    let filename: String = row.get(12)?;
    let display_name: Option<String> = row.get(13)?;
    let description: Option<String> = row.get(14)?;
    let spoiler_raw: Option<i64> = row.get(15)?;
    let sticker_raw: Option<i64> = row.get(16)?;
    let sticker_emoji_raw: Option<String> = row.get(17)?;
    let state_str: String = row.get(23)?;
    let waveform_hex: Option<String> = row.get(24)?;
    let width: Option<i64> = row.get(20)?;
    let height: Option<i64> = row.get(21)?;

    let attachment = AttachmentView {
        id: row.get(10)?,
        kind,
        name: display_name.unwrap_or_else(|| filename.clone()),
        filename,
        description,
        spoiler: spoiler_raw != Some(0) && kind == AttachmentKind::Image,
        sticker: sticker_raw == Some(1) && kind == AttachmentKind::Image,
        sticker_emoji: sticker_emoji_raw.and_then(|e| clean_emoji(&e).map(str::to_string)),
        mime: row.get(18)?,
        byte_size: row.get(19)?,
        width: width.and_then(|w| u32::try_from(w).ok()),
        height: height.and_then(|h| u32::try_from(h).ok()),
        duration_ms: row.get(22)?,
        state: if state_str == "local" {
            AttachmentState::Local
        } else {
            AttachmentState::Missing
        },
        waveform: waveform_hex.and_then(|h| waveform_from_hex(&h)),
    };
    let chat_id: String = row.get(1)?;
    let stored_color: Option<String> = row.get(5)?;
    let body_md: String = row.get::<_, Option<String>>(9)?.unwrap_or_default();
    Ok(Some(SharedMediaItem {
        message_id: row.get(0)?,
        chat_color: resolve_color(&chat_id, stored_color.as_deref()),
        chat_id,
        chat_title: row.get(2)?,
        chat_icon: row.get(3)?,
        chat_is_inbox: row.get::<_, i64>(4)? != 0,
        journal_date: row.get(6)?,
        created_at: row.get(7)?,
        created_tz: row.get(8)?,
        attachment: Some(attachment),
        url: None,
        snippet: make_snippet(&body_md),
    }))
}

fn collect_links(
    conn: &Connection,
    chat_id: Option<&str>,
    limit: u32,
    collect_items: bool,
) -> Result<(Vec<SharedMediaItem>, i64), StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT m.id, m.chat_id, c.title, c.icon, c.is_inbox, c.color, \
                    m.journal_date, m.created_at, m.created_tz, m.body_md \
             FROM message m \
             JOIN chat c ON c.id = m.chat_id \
             WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL \
             AND typeof(m.body_md) = 'text' \
             AND (instr(lower(m.body_md), 'http://') > 0 OR instr(lower(m.body_md), 'https://') > 0) \
             AND (?1 IS NULL OR m.chat_id = ?1) \
             ORDER BY m.created_at DESC, m.id DESC \
             LIMIT ?2",
        )
        .map_err(read_err)?;
    let mut rows = stmt
        .query(rusqlite::params![chat_id, LINK_SCAN_LIMIT])
        .map_err(read_err)?;
    let mut items = Vec::new();
    let mut total = 0i64;
    let cap = if collect_items { limit as usize + 1 } else { 0 };
    while let Some(row) = rows.next().map_err(read_err)? {
        let body_md: String = row.get(9).map_err(read_err)?;
        let urls = extract_urls(&body_md);
        if urls.is_empty() {
            continue;
        }
        if items.len() >= cap {
            total += urls.len() as i64;
            continue;
        }
        let message_id: String = row.get(0).map_err(read_err)?;
        let cid: String = row.get(1).map_err(read_err)?;
        let chat_title: String = row.get(2).map_err(read_err)?;
        let chat_icon: Option<String> = row.get(3).map_err(read_err)?;
        let chat_is_inbox: bool = row.get::<_, i64>(4).map_err(read_err)? != 0;
        let stored_color: Option<String> = row.get(5).map_err(read_err)?;
        let chat_color = resolve_color(&cid, stored_color.as_deref());
        let journal_date: String = row.get(6).map_err(read_err)?;
        let created_at: i64 = row.get(7).map_err(read_err)?;
        let created_tz: String = row.get(8).map_err(read_err)?;
        let snippet = make_snippet(&body_md);
        for url in urls {
            total += 1;
            if items.len() < cap {
                items.push(SharedMediaItem {
                    message_id: message_id.clone(),
                    chat_id: cid.clone(),
                    chat_title: chat_title.clone(),
                    chat_icon: chat_icon.clone(),
                    chat_is_inbox,
                    chat_color,
                    journal_date: journal_date.clone(),
                    created_at,
                    created_tz: created_tz.clone(),
                    attachment: None,
                    url: Some(url),
                    snippet: snippet.clone(),
                });
            }
        }
    }
    Ok((items, total))
}

fn make_snippet(body: &str) -> String {
    let collapsed: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_SNIPPET_CHARS {
        collapsed
    } else {
        let mut s: String = collapsed.chars().take(MAX_SNIPPET_CHARS - 1).collect();
        s.push('\u{2026}');
        s
    }
}
