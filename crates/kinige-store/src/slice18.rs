//! Store operations for Slice 18: local Note Templates (`app_setting`) and Journal Statistics & Streaks.

use crate::error::{read_err, write_err};
use crate::settings::{get_setting, set_setting};
use crate::time::offset_secs;
use crate::{Now, Store, StoreError};
use kinige_domain::chat_color::resolve_color;
use kinige_domain::groups::INBOX_ID;
use kinige_domain::journal::{DAY_BOUNDARY_MINUTES, journal_date};
use kinige_domain::slice18::{
    MAX_NOTE_TEMPLATES, compute_streaks, count_words, default_note_templates, last_n_days,
    local_hour_with_offset, normalize_template, weekday_index_mon0,
};
use kinige_domain::{
    JournalStats, Language, NoteTemplate, StatsChatCount, StatsDayPoint, TagSummary,
};
use rusqlite::{Connection, TransactionBehavior};
use std::collections::{BTreeSet, HashMap};

const KEY_NOTE_TEMPLATES: &str = "note_templates_json";
const STATS_WINDOW_DAYS: usize = 30;
const TOP_CHATS_LIMIT: usize = 6;
const TOP_TAGS_LIMIT: i64 = 10;

fn load_templates(conn: &Connection, lang: Language) -> Result<Vec<NoteTemplate>, StoreError> {
    let Some(raw) = get_setting(conn, KEY_NOTE_TEMPLATES).map_err(read_err)? else {
        return Ok(default_note_templates(lang));
    };
    let Ok(parsed) = serde_json::from_str::<Vec<NoteTemplate>>(&raw) else {
        return Ok(default_note_templates(lang));
    };
    let mut seen_ids = BTreeSet::new();
    let mut seen_slugs = BTreeSet::new();
    let mut out = Vec::new();
    for item in parsed {
        if let Some(norm) = normalize_template(&item)
            && seen_ids.insert(norm.id.clone())
            && seen_slugs.insert(norm.slug.clone())
        {
            out.push(norm);
            if out.len() >= MAX_NOTE_TEMPLATES {
                break;
            }
        }
    }
    Ok(out)
}

impl Store {
    /// Lists local note templates (falls back to localized starter templates before the first edit/delete).
    pub fn list_note_templates(&self, lang: Language) -> Result<Vec<NoteTemplate>, StoreError> {
        self.read(move |conn| load_templates(conn, lang))
    }

    /// Creates or updates a local note template in `app_setting` (validated, unique slug, capped at 50).
    pub fn save_note_template(
        &self,
        raw: NoteTemplate,
        lang: Language,
    ) -> Result<NoteTemplate, StoreError> {
        let item = normalize_template(&raw).ok_or(StoreError::TemplateInvalid)?;
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let mut list = load_templates(&tx, lang)?;
            if list
                .iter()
                .any(|existing| existing.id != item.id && existing.slug == item.slug)
            {
                return Err(StoreError::TemplateInvalid);
            }
            if let Some(slot) = list.iter_mut().find(|existing| existing.id == item.id) {
                *slot = item.clone();
            } else {
                if list.len() >= MAX_NOTE_TEMPLATES {
                    return Err(StoreError::TemplateLimit);
                }
                list.push(item.clone());
            }
            let json =
                serde_json::to_string(&list).map_err(|e| StoreError::Internal(e.to_string()))?;
            set_setting(&tx, KEY_NOTE_TEMPLATES, &json).map_err(write_err)?;
            tx.commit().map_err(write_err)?;
            Ok(item)
        })
    }

    /// Deletes a local note template by id; persists even an empty list so deleted defaults do not return.
    pub fn delete_note_template(&self, id: &str, lang: Language) -> Result<(), StoreError> {
        let id = id.trim().to_string();
        if id.is_empty() {
            return Err(StoreError::TemplateInvalid);
        }
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let mut list = load_templates(&tx, lang)?;
            list.retain(|existing| existing.id != id);
            let json =
                serde_json::to_string(&list).map_err(|e| StoreError::Internal(e.to_string()))?;
            set_setting(&tx, KEY_NOTE_TEMPLATES, &json).map_err(write_err)?;
            tx.commit().map_err(write_err)?;
            Ok(())
        })
    }

    /// Computes live journal statistics, streaks, 30-day activity, weekday/hour distribution, top chats and top tags.
    /// Strictly excludes trashed messages and trashed chats.
    pub fn get_journal_stats(&self, now: &Now) -> Result<JournalStats, StoreError> {
        let today = journal_date(now.ms, now.utc_offset_secs, DAY_BOUNDARY_MINUTES);
        self.read(move |conn| {
            let tx = conn.unchecked_transaction().map_err(read_err)?;
            let mut total_entries = 0i64;
            let mut total_words = 0i64;
            let mut open_tasks = 0i64;
            let mut completed_tasks = 0i64;
            let mut active_dates: BTreeSet<String> = BTreeSet::new();
            let mut per_day: HashMap<String, (i64, i64)> = HashMap::new();
            let mut per_chat: HashMap<String, i64> = HashMap::new();
            let mut by_weekday = vec![0i64; 7];
            let mut by_hour = vec![0i64; 24];

            {
                let mut stmt = tx
                    .prepare(
                        "SELECT m.chat_id, m.journal_date, m.created_at, m.created_tz, \
                                CASE WHEN typeof(m.body_md) = 'text' THEN m.body_md ELSE '' END, \
                                m.is_task, m.task_done_at \
                         FROM message m \
                         JOIN chat c ON c.id = m.chat_id \
                         WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL",
                    )
                    .map_err(read_err)?;
                let mut rows = stmt.query([]).map_err(read_err)?;
                while let Some(row) = rows.next().map_err(read_err)? {
                    let chat_id: String = row.get(0).map_err(read_err)?;
                    let jdate: String = row.get(1).map_err(read_err)?;
                    let created_at: i64 = row.get(2).map_err(read_err)?;
                    let created_tz: String = row.get(3).map_err(read_err)?;
                    let body_md: String = row.get(4).map_err(read_err)?;
                    let is_task: i64 = row.get(5).map_err(read_err)?;
                    let task_done_at: Option<i64> = row.get(6).map_err(read_err)?;

                    total_entries += 1;
                    let words = count_words(&body_md);
                    total_words += words;

                    if let Some(wd) = weekday_index_mon0(&jdate)
                        && let Some(slot) = by_weekday.get_mut(wd)
                    {
                        *slot += 1;
                    }
                    let offset = offset_secs(&created_tz, created_at).unwrap_or(0);
                    let hour = local_hour_with_offset(created_at, offset);
                    if let Some(slot) = by_hour.get_mut(hour) {
                        *slot += 1;
                    }
                    if is_task != 0 {
                        if task_done_at.is_some() {
                            completed_tasks += 1;
                        } else {
                            open_tasks += 1;
                        }
                    }

                    let day_bucket = per_day.entry(jdate.clone()).or_insert((0, 0));
                    day_bucket.0 += 1;
                    day_bucket.1 += words;
                    active_dates.insert(jdate);
                    *per_chat.entry(chat_id).or_insert(0) += 1;
                }
            }

            let mut top_chats: Vec<StatsChatCount> = {
                let mut stmt = tx
                    .prepare(
                        "SELECT id, title, icon, color, id = ?1 \
                         FROM chat WHERE deleted_at IS NULL",
                    )
                    .map_err(read_err)?;
                let rows = stmt
                    .query_map([INBOX_ID], |row| {
                        let chat_id: String = row.get(0)?;
                        let title: String = row.get(1)?;
                        let icon: Option<String> = row.get(2)?;
                        let raw_color: Option<String> = row.get(3)?;
                        let is_inbox: bool = row.get(4)?;
                        Ok((chat_id, title, icon, raw_color, is_inbox))
                    })
                    .map_err(read_err)?;
                let mut list = Vec::new();
                for r in rows {
                    let (chat_id, title, icon, raw_color, is_inbox) = r.map_err(read_err)?;
                    let Some(&entries) = per_chat.get(&chat_id) else {
                        continue;
                    };
                    if entries <= 0 {
                        continue;
                    }
                    let color = resolve_color(&chat_id, raw_color.as_deref());
                    list.push(StatsChatCount {
                        chat_id,
                        title,
                        icon,
                        color,
                        is_inbox,
                        entries,
                    });
                }
                list
            };
            top_chats.sort_by(|a, b| {
                b.entries
                    .cmp(&a.entries)
                    .then_with(|| b.is_inbox.cmp(&a.is_inbox))
                    .then_with(|| a.title.cmp(&b.title))
                    .then_with(|| a.chat_id.cmp(&b.chat_id))
            });
            top_chats.truncate(TOP_CHATS_LIMIT);

            let top_tags: Vec<TagSummary> = {
                let mut stmt = tx
                    .prepare(
                        "SELECT mt.tag, COUNT(*) AS cnt \
                         FROM message_tag mt \
                         JOIN message m ON m.id = mt.message_id \
                         JOIN chat c ON c.id = m.chat_id \
                         WHERE m.deleted_at IS NULL AND c.deleted_at IS NULL \
                           AND typeof(m.body_md) = 'text' \
                         GROUP BY mt.tag \
                         ORDER BY cnt DESC, mt.tag ASC \
                         LIMIT ?1",
                    )
                    .map_err(read_err)?;
                let rows = stmt
                    .query_map([TOP_TAGS_LIMIT], |row| {
                        Ok(TagSummary {
                            tag: row.get(0)?,
                            count: row.get(1)?,
                        })
                    })
                    .map_err(read_err)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(read_err)?
            };

            let window_days = last_n_days(&today, STATS_WINDOW_DAYS);
            let last_30_days: Vec<StatsDayPoint> = window_days
                .into_iter()
                .map(|date| {
                    let (entries, words) = per_day.get(&date).copied().unwrap_or((0, 0));
                    StatsDayPoint {
                        date,
                        entries,
                        words,
                    }
                })
                .collect();
            let entries_last_30_days: i64 = last_30_days.iter().map(|d| d.entries).sum();
            let last_7_start = last_30_days.len().saturating_sub(7);
            let entries_last_7_days: i64 = last_30_days
                .get(last_7_start..)
                .unwrap_or_default()
                .iter()
                .map(|d| d.entries)
                .sum();
            let active_days = active_dates.len() as i64;
            let (current_streak, longest_streak) = compute_streaks(&active_dates, &today);

            Ok(JournalStats {
                today,
                total_entries,
                total_words,
                active_days,
                current_streak,
                longest_streak,
                entries_last_7_days,
                entries_last_30_days,
                open_tasks,
                completed_tasks,
                last_30_days,
                by_weekday,
                by_hour,
                top_chats,
                top_tags,
            })
        })
    }
}
