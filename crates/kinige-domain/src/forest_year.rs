//! The year table of the forest (slice 6, PRD §7, ADR-0013): every day of one year with its cell, season, number of
//! notes, growth stage and the start of its first entry. The store collects the per-day facts, this module applies the
//! rules (`forest.rs`), so the frontend only draws and looks days up. No IO.

use crate::attachment::AttachmentSummary;
use crate::forest::{
    DEFAULT_W_MAX, FirstWeekday, NoteStat, Season, day_position, day_weight, grid_dims,
    season_of_month, stage_of,
};
use crate::reply::excerpt;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

/// The years the forest answers for (the same range as a journal date, `journal::is_valid_journal_date`); anything else
/// is an invalid date (the store maps it to `InvalidDate`).
pub const FOREST_YEARS: std::ops::RangeInclusive<i32> = 1000..=9999;

/// One year of the forest, as the main window receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ForestYear.ts")]
pub struct ForestYear {
    pub year: i32,
    pub first_weekday: FirstWeekday,
    /// Columns of the board: 53, or 54 in the leap years that need it (ADR-0013).
    pub cols: u8,
    /// The year of the oldest live entry, or the current year when there is none: the lower end of "‹ year ›".
    pub min_year: i32,
    /// The current journal day (`YYYY-MM-DD`): later days of the board are ground without interaction.
    pub today: String,
    /// Every day of the year in calendar order, 365 or 366 rows.
    pub days: Vec<ForestDay>,
}

/// One day of the board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ForestDay.ts")]
pub struct ForestDay {
    /// `YYYY-MM-DD`.
    pub date: String,
    pub row: u8,
    pub col: u8,
    pub season: Season,
    /// Live entries of the day, all chats not in the trash, short ones included.
    pub notes: u32,
    /// Growth stage 0..=6 (PRD §7.2).
    pub stage: u8,
    /// The start of the day's first entry as plain text (the same text as a reply quote); `null` for an empty day.
    pub excerpt: Option<String>,
    /// Live photos of the day (slice 7): "5 notes · 3 photos" on the day card.
    pub photos: u32,
    /// Live voice notes of the day (slice 7a): "5 notes · 1 voice note" on the day card. Every `audio` attachment counts.
    pub voices: u32,
    /// What the day's first entry holds when it has no text (a photo sent alone); `null` otherwise.
    pub first_summary: Option<AttachmentSummary>,
    /// Rereading "undergrowth" level `1..=3` (PRD §2.3, slice 15): omitted when `0`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub undergrowth: Option<u8>,
}

/// Undergrowth richness (`0..=3`) for a day with live entries from three non-punishing rereading signals:
/// favorited entries on that day, replies written on another day targeting that day, and explicit rereads
/// (opening the day from search, "On this day", random entry, or smart views).
pub fn undergrowth_level(favorites: u32, cross_day_replies: u32, reread_recorded: bool) -> u8 {
    let score =
        u8::from(favorites > 0) + u8::from(cross_day_replies > 0) + u8::from(reread_recorded);
    score.min(3)
}

/// The entry a click on a day (or jump-to-date / random entry) opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "ForestTarget.ts")]
pub struct ForestTarget {
    pub chat_id: String,
    pub message_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub journal_date: Option<String>,
}

/// How much of the forest is shown above the feed (`app_setting.forest_view`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "ForestView.ts")]
pub enum ForestView {
    Hidden,
    Strip,
    Expanded,
}

/// What an expanded forest shows (`app_setting.forest_mode`): the isometric board or the plain calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "ForestMode.ts")]
pub enum ForestMode {
    Forest,
    Calendar,
}

impl ForestView {
    pub fn as_setting(self) -> &'static str {
        match self {
            ForestView::Hidden => "hidden",
            ForestView::Strip => "strip",
            ForestView::Expanded => "expanded",
        }
    }

    /// An unknown or missing stored value is the default, the strip (user decision 1 of slice 6).
    pub fn from_setting(value: Option<&str>) -> ForestView {
        match value {
            Some("hidden") => ForestView::Hidden,
            Some("expanded") => ForestView::Expanded,
            _ => ForestView::Strip,
        }
    }

    /// The remembered shown view (`app_setting.forest_shown_view`, KINIG-150): the one "Show forest" brings back. Only
    /// `expanded` is expanded; `hidden`, a missing key and anything unknown are the strip, so it is never `Hidden`.
    pub fn shown_from_setting(value: Option<&str>) -> ForestView {
        match value {
            Some("expanded") => ForestView::Expanded,
            _ => ForestView::Strip,
        }
    }

    /// Whether this view is a shown one (the strip or the board), the ones that are remembered.
    pub fn is_shown(self) -> bool {
        self != ForestView::Hidden
    }
}

impl ForestMode {
    pub fn as_setting(self) -> &'static str {
        match self {
            ForestMode::Forest => "forest",
            ForestMode::Calendar => "calendar",
        }
    }

    pub fn from_setting(value: Option<&str>) -> ForestMode {
        match value {
            Some("calendar") => ForestMode::Calendar,
            _ => ForestMode::Forest,
        }
    }
}

/// What the store found out about one day; build it with [`DayStats::from_notes`], so the weight is `day_weight`.
#[derive(Debug, Clone, PartialEq)]
pub struct DayStats {
    pub date: Date,
    /// How many live entries the day has.
    pub notes: u32,
    /// `forest::day_weight` of those entries.
    pub weight: f64,
    /// Markdown of the day's first entry (by journal date, creation time, id).
    pub first_body: Option<String>,
    /// Live photos of the day's entries.
    pub photos: u32,
    /// Live voice notes (`audio` attachments) of the day's entries.
    pub voices: u32,
    /// What the first entry holds, when its text is empty.
    pub first_summary: Option<AttachmentSummary>,
    /// Rereading undergrowth richness `0..=3` (PRD §2.3, slice 15).
    pub undergrowth: u8,
}

impl DayStats {
    /// The facts of a day from its entries one by one (the weight by `day_weight`); no photos counted yet.
    pub fn from_notes(date: Date, notes: &[NoteStat], first_body: Option<String>) -> DayStats {
        DayStats {
            date,
            notes: u32::try_from(notes.len()).unwrap_or(u32::MAX),
            weight: day_weight(notes),
            first_body,
            photos: 0,
            voices: 0,
            first_summary: None,
            undergrowth: 0,
        }
    }
}

/// The board of one year.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearTable {
    pub cols: u8,
    pub days: Vec<ForestDay>,
}

/// Builds the table of `year`: every day once, in calendar order. Facts for dates outside the year are ignored; two
/// facts for one date are merged (notes added, the earlier first body wins by order of arrival). `None` for a year
/// outside [`FOREST_YEARS`].
pub fn year_table(year: i32, first: FirstWeekday, stats: &[DayStats]) -> Option<YearTable> {
    if !FOREST_YEARS.contains(&year) {
        return None;
    }
    let year_i16 = i16::try_from(year).ok()?;
    let jan1 = Date::new(year_i16, 1, 1).ok()?;
    let dims = grid_dims(year, first)?;
    /// Notes, weight, first body, photos, voice notes, first entry's summary, and undergrowth level of one date.
    type Merged<'a> = (
        u32,
        f64,
        Option<&'a str>,
        u32,
        u32,
        Option<&'a AttachmentSummary>,
        u8,
    );
    let mut by_date: BTreeMap<Date, Merged<'_>> = BTreeMap::new();
    for stat in stats
        .iter()
        .filter(|stat| i32::from(stat.date.year()) == year)
    {
        let entry = by_date.entry(stat.date).or_default();
        entry.0 = entry.0.saturating_add(stat.notes);
        entry.1 += stat.weight;
        if entry.2.is_none() {
            entry.2 = stat.first_body.as_deref();
            entry.5 = stat.first_summary.as_ref();
        }
        entry.3 = entry.3.saturating_add(stat.photos);
        entry.4 = entry.4.saturating_add(stat.voices);
        entry.6 = entry.6.max(stat.undergrowth.min(3));
    }
    let mut days = Vec::with_capacity(366);
    for ordinal in 1..=jan1.days_in_year() {
        let Ok(date) = jan1.with().day_of_year(ordinal).build() else {
            break;
        };
        let (notes, weight, body, photos, voices, summary, undergrowth) =
            by_date.get(&date).copied().unwrap_or_default();
        let pos = day_position(date, first);
        let month = u32::try_from(date.month()).unwrap_or(0);
        days.push(ForestDay {
            date: date.to_string(),
            row: pos.row,
            col: pos.col,
            season: season_of_month(month, false),
            notes,
            stage: stage_of(weight, DEFAULT_W_MAX),
            excerpt: body.map(excerpt).filter(|text| !text.is_empty()),
            photos,
            voices,
            first_summary: summary.cloned(),
            undergrowth: (notes > 0 && undergrowth > 0).then_some(undergrowth),
        });
    }
    Some(YearTable {
        cols: dims.cols,
        days,
    })
}

/// The chat a click on a day opens (user decision 2 of slice 6): the open chat if it has entries that day, otherwise
/// the chat with the most entries, the Inbox on a tie, and among tied chats without the Inbox the smaller id (so the
/// answer never depends on row order). `counts` is `(chat id, live entries that day)`; chats with no entries do not
/// count. `None` for an empty day.
pub fn day_chat<'a>(
    counts: &'a [(String, usize)],
    current: Option<&str>,
    inbox: &str,
) -> Option<&'a str> {
    let live = || counts.iter().filter(|(_, count)| *count > 0);
    if let Some(open) = current
        && let Some((id, _)) = live().find(|(id, _)| id == open)
    {
        return Some(id);
    }
    live()
        .max_by(|(a_id, a), (b_id, b)| {
            a.cmp(b)
                .then_with(|| (a_id == inbox).cmp(&(b_id == inbox)))
                .then_with(|| b_id.cmp(a_id))
        })
        .map(|(id, _)| id.as_str())
}

#[cfg(test)]
mod tests;
