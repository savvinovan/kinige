//! Rewriting of message groups (slice 3): `deleted` (delete and restore), `flags` (task, done, favorite),
//! `placement` (the entry's day) and parsing columns out of groups. The group bytes are canonical, the HLC grows strictly,
//! unknown data is kept verbatim -- the shared engine is in [`crate::rewrite`]. Editing the text is
//! [`crate::append::rewrite_body`].

use crate::chat::is_chat_id;
use crate::groups::GroupError;
use crate::journal::is_valid_journal_date;
use crate::rewrite::{
    Groups, Rewritten, chain_fields, corrupt, flag, group_object, opt_int, opt_str, req_str,
    rewrite_group, set_chain,
};
use serde_json::{Value, json};

/// The columns of the `message` table that are built from groups: the parsed representation of the canonical bytes
/// (ADR-0001 appendix §B item 38: `canonical(columns) == groups_raw[g]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageColumns {
    pub created_at: i64,
    pub created_tz: String,
    pub reply_to_id: Option<String>,
    pub origin: String,
    pub ext_json: Option<String>,
    pub body_md: String,
    pub edited_at: Option<i64>,
    pub body_base: Option<String>,
    /// A JSON array of HLCs.
    pub body_supersedes: String,
    pub is_task: bool,
    pub task_done_at: Option<i64>,
    pub favorite_at: Option<i64>,
    pub pinned_at: Option<i64>,
    pub chat_id: String,
    pub journal_date: String,
    pub placement_base: Option<String>,
    pub placement_supersedes: String,
    pub deleted_at: Option<i64>,
}

fn supersedes_text(object: &serde_json::Map<String, Value>) -> Result<String, GroupError> {
    match object.get("supersedes") {
        Some(list @ Value::Array(_)) => serde_json::to_string(list).map_err(corrupt),
        None | Some(Value::Null) => Ok("[]".to_string()),
        Some(_) => Err(corrupt("supersedes of the group")),
    }
}

/// The message columns from its `groups_raw` (a damaged or incomplete entry gives [`GroupError::Corrupt`]).
pub fn message_columns(groups_raw: &str) -> Result<MessageColumns, GroupError> {
    let core = group_object(groups_raw, "core")?;
    let body = group_object(groups_raw, "body")?;
    let flags = group_object(groups_raw, "flags")?;
    let placement = group_object(groups_raw, "placement")?;
    let deleted = group_object(groups_raw, "deleted")?;
    Ok(MessageColumns {
        created_at: opt_int(&core, "created_at")?.ok_or_else(|| corrupt("no created_at"))?,
        created_tz: req_str(&core, "created_tz")?,
        reply_to_id: opt_str(&core, "reply_to_id")?,
        origin: req_str(&core, "origin")?,
        ext_json: match core.get("ext") {
            Some(ext @ Value::Object(_)) => Some(crate::jcs::canonical_string(ext)?),
            _ => None,
        },
        body_md: req_str(&body, "body_md")?,
        edited_at: opt_int(&body, "edited_at")?,
        body_base: opt_str(&body, "base")?,
        body_supersedes: supersedes_text(&body)?,
        is_task: flag(&flags, "is_task")?,
        task_done_at: opt_int(&flags, "task_done_at")?,
        favorite_at: opt_int(&flags, "favorite_at")?,
        pinned_at: opt_int(&flags, "pinned_at")?,
        chat_id: req_str(&placement, "chat_id")?,
        journal_date: req_str(&placement, "journal_date")?,
        placement_base: opt_str(&placement, "base")?,
        placement_supersedes: supersedes_text(&placement)?,
        deleted_at: opt_int(&deleted, "deleted_at")?,
    })
}

/// Delete (`Some(time)`) or restore (`None`): the `deleted` group with a new HLC; the greater one wins (ADR-0001 §3.5).
pub fn set_deleted(
    current: &Groups<'_>,
    deleted_at: Option<i64>,
    new_hlc: &str,
) -> Result<Rewritten, GroupError> {
    rewrite_group(current, "deleted", new_hlc, None, |group, _| {
        group.insert("deleted_at".into(), json!(deleted_at));
        Ok(())
    })
}

/// A change of the entry's flags (PRD §2.1, §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagChange {
    /// Make it a task or remove the task flag; removing it clears "done".
    Task(bool),
    /// Mark it done or remove the mark; only for a task.
    TaskDone(bool),
    Favorite(bool),
    /// Pin or unpin the entry inside its chat (`flags.pinned_at`, slice 15).
    Pinned(bool),
}

/// Rewrites the `flags` group. "Done" on an entry that is not a task is an error, [`GroupError::Invalid`].
pub fn change_flag(
    current: &Groups<'_>,
    change: FlagChange,
    now_ms: i64,
    new_hlc: &str,
) -> Result<Rewritten, GroupError> {
    rewrite_group(current, "flags", new_hlc, None, |group, _| {
        match change {
            FlagChange::Task(on) => {
                group.insert("is_task".into(), json!(on));
                if !on {
                    group.insert("task_done_at".into(), Value::Null);
                }
            }
            FlagChange::TaskDone(done) => {
                if !flag(group, "is_task")? {
                    return Err(GroupError::Invalid(
                        "\"done\" mark on an entry that is not a task",
                    ));
                }
                group.insert("task_done_at".into(), json!(done.then_some(now_ms)));
            }
            FlagChange::Favorite(on) => {
                group.insert("favorite_at".into(), json!(on.then_some(now_ms)));
            }
            FlagChange::Pinned(on) => {
                group.insert("pinned_at".into(), json!(on.then_some(now_ms)));
            }
        }
        Ok(())
    })
}

/// Rewrites the `placement` group: a new day for the entry (the chat does not change). `base`/`supersedes` follow
/// ADR-0001 §3.4, the same logic as for `body` (`confirmed` means the version is confirmed by the server). The date is
/// a real one, `YYYY-MM-DD`; future dates are allowed (ADR-0001 §2).
pub fn set_journal_date(
    current: &Groups<'_>,
    journal_date: &str,
    confirmed: bool,
    new_hlc: &str,
) -> Result<Rewritten, GroupError> {
    if !is_valid_journal_date(journal_date) {
        return Err(GroupError::Invalid("entry date"));
    }
    rewrite_group(current, "placement", new_hlc, None, |group, old_hlc| {
        let (base, supersedes) = chain_fields(group, old_hlc, confirmed)?;
        group.insert("journal_date".into(), json!(journal_date));
        set_chain(group, &base, &supersedes);
        Ok(())
    })
}

/// Rewrites the `placement` group: the entry moves to chat `chat_id`; `journal_date` does not change (the entry stays on
/// the same day of the new chat). `base`/`supersedes` follow ADR-0001 §3.4, the same logic as for a day change. The
/// caller (the store) checks that the chat exists: the domain knows only the id format -- Inbox or a lowercase UUID v4
/// (ADR-0001 §1).
pub fn move_to_chat(
    current: &Groups<'_>,
    chat_id: &str,
    confirmed: bool,
    new_hlc: &str,
) -> Result<Rewritten, GroupError> {
    if !is_chat_id(chat_id) {
        return Err(GroupError::Invalid("entry chat"));
    }
    rewrite_group(current, "placement", new_hlc, None, |group, old_hlc| {
        let (base, supersedes) = chain_fields(group, old_hlc, confirmed)?;
        group.insert("chat_id".into(), json!(chat_id));
        set_chain(group, &base, &supersedes);
        Ok(())
    })
}
