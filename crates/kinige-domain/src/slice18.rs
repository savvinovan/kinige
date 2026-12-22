//! Pure domain DTOs and calculations for Slice 18:
//! Note Templates (`/`-commands) and Journal Statistics & Streaks (`v0.18.0`).

use crate::chat_color::ChatColor;
use crate::lang::Language;
use crate::slice16::TagSummary;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use ts_rs::TS;

pub const MAX_NOTE_TEMPLATES: usize = 50;
pub const MAX_TEMPLATE_TITLE_CHARS: usize = 80;
pub const MAX_TEMPLATE_SLUG_CHARS: usize = 32;
pub const MAX_TEMPLATE_BODY_CHARS: usize = 8_000;

/// A local reusable Markdown note template triggered via `/<slug>` in the composer (slice 18).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "NoteTemplate.ts")]
pub struct NoteTemplate {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub body: String,
}

/// One calendar journal day in the 30-day activity sparkline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "StatsDayPoint.ts")]
pub struct StatsDayPoint {
    pub date: String,
    #[ts(type = "number")]
    pub entries: i64,
    #[ts(type = "number")]
    pub words: i64,
}

/// Top chat row inside `JournalStats`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "StatsChatCount.ts")]
pub struct StatsChatCount {
    pub chat_id: String,
    pub title: String,
    pub icon: Option<String>,
    pub color: ChatColor,
    pub is_inbox: bool,
    #[ts(type = "number")]
    pub entries: i64,
}

/// Aggregated statistics and writing streaks across all live journal entries (slice 18).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "JournalStats.ts")]
pub struct JournalStats {
    pub today: String,
    #[ts(type = "number")]
    pub total_entries: i64,
    #[ts(type = "number")]
    pub total_words: i64,
    #[ts(type = "number")]
    pub active_days: i64,
    #[ts(type = "number")]
    pub current_streak: i64,
    #[ts(type = "number")]
    pub longest_streak: i64,
    #[ts(type = "number")]
    pub entries_last_7_days: i64,
    #[ts(type = "number")]
    pub entries_last_30_days: i64,
    #[ts(type = "number")]
    pub open_tasks: i64,
    #[ts(type = "number")]
    pub completed_tasks: i64,
    /// Last 30 journal days ending at `today` (oldest -> newest).
    pub last_30_days: Vec<StatsDayPoint>,
    /// Entry counts per weekday (0 = Monday .. 6 = Sunday).
    #[ts(type = "Array<number>")]
    pub by_weekday: Vec<i64>,
    /// Entry counts per local hour of day (0..23).
    #[ts(type = "Array<number>")]
    pub by_hour: Vec<i64>,
    /// Top live chats by entry count.
    pub top_chats: Vec<StatsChatCount>,
    /// Top tags across live entries.
    pub top_tags: Vec<TagSummary>,
}

/// Normalizes and validates a `NoteTemplate` before persisting to `app_setting`.
pub fn normalize_template(raw: &NoteTemplate) -> Option<NoteTemplate> {
    let id = raw.id.trim();
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let slug = raw.slug.trim().trim_start_matches('/').to_lowercase();
    let slug_len = slug.chars().count();
    if slug_len == 0
        || slug_len > MAX_TEMPLATE_SLUG_CHARS
        || !slug
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let title = raw.title.trim();
    let title_len = title.chars().count();
    if title_len == 0 || title_len > MAX_TEMPLATE_TITLE_CHARS || title.chars().any(char::is_control)
    {
        return None;
    }
    let body = raw.body.replace('\0', "");
    let body_len = body.chars().count();
    if body.trim().is_empty() || body_len > MAX_TEMPLATE_BODY_CHARS {
        return None;
    }
    Some(NoteTemplate {
        id: id.to_string(),
        slug,
        title: title.to_string(),
        body,
    })
}

/// Counts whitespace-separated word tokens that contain at least one alphanumeric character.
pub fn count_words(text: &str) -> i64 {
    text.split_whitespace()
        .filter(|tok| tok.chars().any(char::is_alphanumeric))
        .count() as i64
}

fn parse_date(raw: &str) -> Option<Date> {
    raw.parse::<Date>().ok()
}

/// Returns the last `count` calendar journal dates (`YYYY-MM-DD`) ending at `today` (oldest -> newest).
pub fn last_n_days(today: &str, count: usize) -> Vec<String> {
    let Some(end) = parse_date(today) else {
        return Vec::new();
    };
    let mut days = Vec::with_capacity(count);
    let mut cur = end;
    for i in 0..count {
        if i > 0 {
            let Ok(prev) = cur.yesterday() else {
                break;
            };
            cur = prev;
        }
        days.push(cur.to_string());
    }
    days.reverse();
    days
}

/// Computes `(current_streak, longest_streak)` from a set of active `YYYY-MM-DD` journal dates.
/// Ignores future dates beyond `today`; current streak stays active if the latest entry is on `today` OR `yesterday`.
pub fn compute_streaks(active_dates: &BTreeSet<String>, today: &str) -> (i64, i64) {
    let Some(today_date) = parse_date(today) else {
        return (0, 0);
    };
    let mut parsed: Vec<Date> = active_dates
        .iter()
        .filter_map(|s| parse_date(s))
        .filter(|&d| d <= today_date)
        .collect();
    parsed.sort_unstable();
    parsed.dedup();
    if parsed.is_empty() {
        return (0, 0);
    }
    let mut longest = 1i64;
    let mut run = 1i64;
    for pair in parsed.windows(2) {
        if let [prev, next] = pair {
            if prev.tomorrow().ok() == Some(*next) {
                run += 1;
                if run > longest {
                    longest = run;
                }
            } else {
                run = 1;
            }
        }
    }

    let set: BTreeSet<Date> = parsed.into_iter().collect();
    let mut anchor = if set.contains(&today_date) {
        today_date
    } else if let Ok(yday) = today_date.yesterday()
        && set.contains(&yday)
    {
        yday
    } else {
        return (0, longest);
    };
    let mut current = 0i64;
    while set.contains(&anchor) {
        current += 1;
        let Ok(prev) = anchor.yesterday() else {
            break;
        };
        anchor = prev;
    }
    (current, longest.max(current))
}

/// Returns `0` for Monday through `6` for Sunday.
pub fn weekday_index_mon0(date: &str) -> Option<usize> {
    let d = parse_date(date)?;
    Some(usize::from(d.weekday().to_monday_zero_offset() as u8))
}

/// Localized starter note templates shown before the user customizes their list.
pub fn default_note_templates(lang: Language) -> Vec<NoteTemplate> {
    match lang {
        Language::Ru => vec![
            NoteTemplate {
                id: "builtin-morning".into(),
                slug: "утро".into(),
                title: "Утренние страницы".into(),
                body: "## Утро — {{date}} ({{weekday}})\n\nГлавный фокус дня:\n- [ ] \n\nНастрой и мысли:\n".into(),
            },
            NoteTemplate {
                id: "builtin-review".into(),
                slug: "итоги".into(),
                title: "Итоги дня".into(),
                body: "## Итоги {{date}}\n\n**Что получилось:**\n- \n\n**Что можно улучшить:**\n- \n\n**За что благодарен:**\n- ".into(),
            },
            NoteTemplate {
                id: "builtin-meeting".into(),
                slug: "встреча".into(),
                title: "Заметки со встречи".into(),
                body: "## Встреча ({{date}} {{time}})\n\n**Участники:** \n**Контекст:** \n\n**Решения и шаги:**\n- [ ] ".into(),
            },
            NoteTemplate {
                id: "builtin-idea".into(),
                slug: "идея".into(),
                title: "Идея".into(),
                body: "## Идея #идея\n\n**Суть:** \n**Почему важно:** \n**Первый шаг:**\n- [ ] ".into(),
            },
        ],
        Language::En => vec![
            NoteTemplate {
                id: "builtin-morning".into(),
                slug: "morning".into(),
                title: "Morning Pages".into(),
                body: "## Morning — {{date}} ({{weekday}})\n\nTop focus today:\n- [ ] \n\nThoughts:\n".into(),
            },
            NoteTemplate {
                id: "builtin-review".into(),
                slug: "review".into(),
                title: "Daily Review".into(),
                body: "## Daily Review — {{date}}\n\n**Wins:**\n- \n\n**To improve:**\n- \n\n**Grateful for:**\n- ".into(),
            },
            NoteTemplate {
                id: "builtin-meeting".into(),
                slug: "meeting".into(),
                title: "Meeting Notes".into(),
                body: "## Meeting ({{date}} {{time}})\n\n**Attendees:** \n**Context:** \n\n**Action items:**\n- [ ] ".into(),
            },
            NoteTemplate {
                id: "builtin-idea".into(),
                slug: "idea".into(),
                title: "Idea".into(),
                body: "## Idea #idea\n\n**Core thought:** \n**Why it matters:** \n**First step:**\n- [ ] ".into(),
            },
        ],
    }
}

/// Extracts local hour (`0..=23`) for a UTC millisecond timestamp with a resolved UTC offset in seconds.
pub fn local_hour_with_offset(created_at_ms: i64, utc_offset_secs: i32) -> usize {
    let local_secs = created_at_ms
        .div_euclid(1000)
        .saturating_add(i64::from(utc_offset_secs));
    (local_secs.rem_euclid(86_400) / 3600) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaks_handle_leap_year_and_yesterday_grace() {
        let dates: BTreeSet<String> = [
            "2024-02-28",
            "2024-02-29",
            "2024-03-01",
            "2024-03-05",
            "2024-03-06",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        // Today is 2024-03-07: yesterday (03-06) was active -> current streak = 2, longest = 3
        assert_eq!(compute_streaks(&dates, "2024-03-07"), (2, 3));
        // Today is 2024-03-08: gap -> current streak = 0, longest = 3
        assert_eq!(compute_streaks(&dates, "2024-03-08"), (0, 3));
        // Future dates beyond today must not inflate longest_streak
        let mut with_future = dates.clone();
        for future in [
            "2024-04-01",
            "2024-04-02",
            "2024-04-03",
            "2024-04-04",
            "2024-04-05",
        ] {
            with_future.insert(future.into());
        }
        assert_eq!(compute_streaks(&with_future, "2024-03-07"), (2, 3));
        // Empty set -> (0, 0)
        assert_eq!(compute_streaks(&BTreeSet::new(), "2024-03-08"), (0, 0));
    }

    #[test]
    fn word_count_and_template_normalization() {
        assert_eq!(count_words("Привет, мир! — #тест 42 ..."), 4);
        assert_eq!(count_words("   ---   "), 0);

        let good = normalize_template(&NoteTemplate {
            id: "tpl-1".into(),
            slug: "/Утро".into(),
            title: "  Утренние страницы  ".into(),
            body: "## {{date}}\0\n- ".into(),
        })
        .unwrap();
        assert_eq!(good.slug, "утро");
        assert_eq!(good.title, "Утренние страницы");
        assert_eq!(good.body, "## {{date}}\n- ");

        assert!(
            normalize_template(&NoteTemplate {
                id: "bad id".into(),
                slug: "ok".into(),
                title: "Ok".into(),
                body: "Body".into(),
            })
            .is_none()
        );
        assert!(
            normalize_template(&NoteTemplate {
                id: "tpl-2".into(),
                slug: "has space".into(),
                title: "Ok".into(),
                body: "Body".into(),
            })
            .is_none()
        );
    }

    #[test]
    fn last_n_days_and_weekday_and_hour() {
        let days = last_n_days("2026-03-02", 3);
        assert_eq!(days, vec!["2026-02-28", "2026-03-01", "2026-03-02"]);
        // 2026-10-21 is Wednesday -> index 2 (Mon=0, Tue=1, Wed=2)
        assert_eq!(weekday_index_mon0("2026-10-21"), Some(2));
        // 2026-10-21T09:15:00Z -> hour 9 in UTC, hour 12 in UTC+3
        assert_eq!(local_hour_with_offset(1_792_574_100_000, 0), 9);
        assert_eq!(local_hour_with_offset(1_792_574_100_000, 10_800), 12);
        assert_eq!(default_note_templates(Language::En).len(), 4);
        assert_eq!(default_note_templates(Language::Ru).len(), 4);
    }
}
