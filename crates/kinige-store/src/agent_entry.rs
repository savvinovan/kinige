//! Entries in replies to an agent (ADR-0009): an entry, a page with a cursor and a size limit, local time.

use crate::StoreError;
use crate::agent_read::{ReadCtx, ReadFail, ReadOutput};
use jiff::Timestamp;
use jiff::tz::Offset;
use kinige_domain::MessageView;
use kinige_domain::agent::{AgentCursor, LIST_TEXT_CHARS};
use kinige_domain::agent_reply::{
    AgentAttachment, AgentChat, AgentEntry, AgentPage, AgentReaction, fit_entries,
};
use kinige_domain::groups::INBOX_ID;
use kinige_domain::tasks::task_items;

/// A page of entries: the text in the list is truncated, the reply is limited in size by whole entries, the cursor
/// points to the next entry. Only entries that made it into the reply go to the log.
pub(crate) fn page(
    rows: Vec<(MessageView, String)>,
    has_more: bool,
    chats: Vec<AgentChat>,
    ctx: &ReadCtx<'_>,
) -> Result<ReadOutput, ReadFail> {
    let positions: Vec<AgentCursor> = rows
        .iter()
        .map(|(view, _)| AgentCursor {
            journal_date: view.journal_date.clone(),
            created_at: view.created_at,
            id: view.id.clone(),
        })
        .collect();
    let entries = rows
        .iter()
        .map(|(view, title)| {
            to_entry(view, &chat_title(view, title, ctx.inbox_title)).shorten(LIST_TEXT_CHARS)
        })
        .collect();
    let (entries, cut) = fit_entries(entries);
    let next_cursor = (has_more || cut)
        .then(|| {
            entries
                .len()
                .checked_sub(1)
                .and_then(|last| positions.get(last))
                .map(AgentCursor::encode)
        })
        .flatten();
    let ids = entries.iter().map(|entry| entry.id.clone()).collect();
    let text = serde_json::to_string(&AgentPage {
        entries,
        chats,
        next_cursor,
    })
    .map_err(|e| StoreError::Internal(e.to_string()))?;
    Ok(ReadOutput { text, ids })
}

/// Chat name for the reply: Inbox is stored with an empty name, the interface shows the translated one.
pub(crate) fn chat_title(view: &MessageView, title: &str, inbox_title: &str) -> String {
    if view.chat_id == INBOX_ID {
        inbox_title.to_string()
    } else {
        title.to_string()
    }
}

/// An entry for a reply to an agent. `reply_to_id` is not handed out.
pub(crate) fn to_entry(view: &MessageView, chat_title: &str) -> AgentEntry {
    AgentEntry {
        id: view.id.clone(),
        chat_id: view.chat_id.clone(),
        chat: chat_title.to_string(),
        journal_date: view.journal_date.clone(),
        created: local_time(view.created_at, &view.created_tz),
        origin: view.origin.clone(),
        task: view.is_task,
        done: view.task_done_at.is_some(),
        favorite: view.favorite_at.is_some(),
        text: view.body_md.clone(),
        tasks: task_items(&view.body_md),
        attachments: view
            .attachments
            .iter()
            .map(|a| AgentAttachment {
                kind: a.kind.as_str(),
                name: a.name.clone(),
                description: a.description.clone(),
                spoiler: a.spoiler,
                sticker: a.sticker,
                emoji: a.sticker_emoji.clone().filter(|_| a.sticker),
                bytes: a.byte_size,
                width: a.width,
                height: a.height,
                duration_ms: a.duration_ms,
            })
            .collect(),
        reactions: view
            .reactions
            .iter()
            .map(|reaction| AgentReaction {
                emoji: reaction.emoji.clone(),
                put: local_time(reaction.put_at, &reaction.put_tz),
            })
            .collect(),
        truncated: false,
    }
}

/// Local creation time with the zone offset at that moment: `2026-03-14T21:05:09+03:00` (and `+00:00` for UTC, byte-identical
/// to `chrono`'s `%:z` format per ADR-0023).
fn local_time(created_at: i64, tz: &str) -> String {
    let offset = crate::offset_secs(tz, created_at)
        .and_then(|secs| Offset::from_seconds(secs).ok())
        .unwrap_or(Offset::UTC);
    let Ok(utc) = Timestamp::from_millisecond(created_at) else {
        return String::new();
    };
    let local = offset.to_datetime(utc);
    let total = offset.seconds();
    let sign = if total < 0 { '-' } else { '+' };
    let abs = total.unsigned_abs();
    format!(
        "{}{sign}{:02}:{:02}",
        local.strftime("%Y-%m-%dT%H:%M:%S"),
        abs / 3600,
        (abs % 3600) / 60,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_local_time_format_is_byte_identical_across_offsets() {
        // 2026-03-14T18:05:09Z
        let ms = 1_773_511_509_000;
        assert_eq!(local_time(ms, "UTC"), "2026-03-14T18:05:09+00:00");
        assert_eq!(local_time(ms, "Europe/Moscow"), "2026-03-14T21:05:09+03:00");
        assert_eq!(
            local_time(ms, "America/New_York"),
            "2026-03-14T14:05:09-04:00"
        );
        assert_eq!(local_time(ms, "Asia/Kolkata"), "2026-03-14T23:35:09+05:30");
        assert_eq!(local_time(ms, "Not/AZone"), "2026-03-14T18:05:09+00:00");
        assert_eq!(local_time(i64::MAX, "UTC"), "");
    }
}
