//! Tests of group rewriting for slice 3: the bytes of each group, `placement` in both branches of §3.4, the `edit`
//! revision snapshot, `purged_of` with an unknown group, a new chat with all groups, ordering keys.

use crate::groups::{GroupError, INBOX_ID, MessageRow, NewMessage, new_message, parse_groups_raw};
use crate::message_ops::{self, FlagChange, message_columns};
use crate::rewrite::{Groups, is_read_only};
use serde_json::{Value, json, value::RawValue};
use std::collections::BTreeMap;

const DEVICE: &str = "5f0c3e2a-9b1d-4c7e-8a64-0d2f1b3c4e5f";
const NOW: i64 = 1_760_000_000_000;
const MSG: &str = "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d";

fn hlc(l: u64) -> String {
    format!("{l:013}-00000-{DEVICE}")
}

fn message() -> MessageRow {
    new_message(
        &NewMessage {
            id: MSG,
            chat_id: INBOX_ID,
            body_md: "Идея #заметка",
            created_at: NOW,
            created_tz: "Europe/Moscow",
            journal_date: "2026-10-09",
        },
        &hlc(NOW as u64),
    )
    .unwrap()
}

fn groups(row: &MessageRow) -> Groups<'_> {
    Groups {
        groups_raw: &row.groups_raw,
        hlc_json: &row.hlc_json,
    }
}

fn group_text(groups_raw: &str, name: &str) -> String {
    parse_groups_raw(groups_raw).unwrap()[name]
        .get()
        .to_string()
}

fn hlcs(hlc_json: &str) -> BTreeMap<String, Value> {
    serde_json::from_str(hlc_json).unwrap()
}

/// All groups except `except` are verbatim as before; the HLC of all the other groups is as before.
fn assert_only_changed(before: &MessageRow, after_raw: &str, after_hlc: &str, except: &str) {
    let b = parse_groups_raw(&before.groups_raw).unwrap();
    let a = parse_groups_raw(after_raw).unwrap();
    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
    for (name, raw) in &b {
        if name != except {
            assert_eq!(a[name].get(), raw.get(), "{name} verbatim");
            assert_eq!(
                hlcs(after_hlc)[name],
                hlcs(&before.hlc_json)[name],
                "{name}: HLC"
            );
        }
    }
    assert_ne!(a[except].get(), b[except].get(), "{except} changed");
}

#[test]
fn deleted_group_bytes_for_delete_and_restore() {
    let row = message();
    let deleted =
        message_ops::set_deleted(&groups(&row), Some(NOW + 5), &hlc(NOW as u64 + 1000)).unwrap();
    assert_eq!(
        group_text(&deleted.groups_raw, "deleted"),
        format!(r#"{{"deleted_at":{}}}"#, NOW + 5)
    );
    assert_only_changed(&row, &deleted.groups_raw, &deleted.hlc_json, "deleted");
    assert_eq!(
        hlcs(&deleted.hlc_json)["deleted"],
        json!({"h": hlc(NOW as u64 + 1000), "sv": 1})
    );
    assert_eq!(
        message_columns(&deleted.groups_raw).unwrap().deleted_at,
        Some(NOW + 5)
    );

    let restored = message_ops::set_deleted(
        &Groups {
            groups_raw: &deleted.groups_raw,
            hlc_json: &deleted.hlc_json,
        },
        None,
        &hlc(NOW as u64 + 2000),
    )
    .unwrap();
    assert_eq!(
        group_text(&restored.groups_raw, "deleted"),
        r#"{"deleted_at":null}"#
    );
    assert_eq!(
        message_columns(&restored.groups_raw).unwrap().deleted_at,
        None
    );
}

#[test]
fn flags_group_bytes_and_rules() {
    let row = message();
    let task = message_ops::change_flag(
        &groups(&row),
        FlagChange::Task(true),
        NOW,
        &hlc(NOW as u64 + 1),
    )
    .unwrap();
    assert_eq!(
        group_text(&task.groups_raw, "flags"),
        r#"{"favorite_at":null,"is_task":true,"pinned_at":null,"task_done_at":null}"#
    );
    assert_only_changed(&row, &task.groups_raw, &task.hlc_json, "flags");

    let g = |r: &crate::rewrite::Rewritten| (r.groups_raw.clone(), r.hlc_json.clone());
    let (raw, hl) = g(&task);
    let done = message_ops::change_flag(
        &Groups {
            groups_raw: &raw,
            hlc_json: &hl,
        },
        FlagChange::TaskDone(true),
        NOW + 9,
        &hlc(NOW as u64 + 2),
    )
    .unwrap();
    assert_eq!(
        group_text(&done.groups_raw, "flags"),
        format!(
            r#"{{"favorite_at":null,"is_task":true,"pinned_at":null,"task_done_at":{}}}"#,
            NOW + 9
        )
    );

    // Removing the task flag clears "done"; the favorite is not touched.
    let (raw, hl) = g(&done);
    let fav = message_ops::change_flag(
        &Groups {
            groups_raw: &raw,
            hlc_json: &hl,
        },
        FlagChange::Favorite(true),
        NOW + 20,
        &hlc(NOW as u64 + 3),
    )
    .unwrap();
    let (raw, hl) = g(&fav);
    let untask = message_ops::change_flag(
        &Groups {
            groups_raw: &raw,
            hlc_json: &hl,
        },
        FlagChange::Task(false),
        NOW,
        &hlc(NOW as u64 + 4),
    )
    .unwrap();
    let columns = message_columns(&untask.groups_raw).unwrap();
    assert!(!columns.is_task);
    assert_eq!(columns.task_done_at, None);
    assert_eq!(columns.favorite_at, Some(NOW + 20));

    // "Done" on an entry that is not a task.
    assert_eq!(
        message_ops::change_flag(
            &groups(&row),
            FlagChange::TaskDone(true),
            NOW,
            &hlc(NOW as u64 + 1)
        ),
        Err(GroupError::Invalid(
            "\"done\" mark on an entry that is not a task"
        ))
    );
}

#[test]
fn placement_first_rewrite_covers_both_branches_of_the_chain() {
    let row = message();
    // The version is confirmed by the server: base = its HLC, supersedes is empty.
    let confirmed =
        message_ops::set_journal_date(&groups(&row), "2026-10-08", true, &hlc(NOW as u64 + 1000))
            .unwrap();
    assert_eq!(
        group_text(&confirmed.groups_raw, "placement"),
        format!(
            r#"{{"base":"{}","chat_id":"{INBOX_ID}","journal_date":"2026-10-08","supersedes":[],"vv":["{}"]}}"#,
            hlc(NOW as u64),
            hlc(NOW as u64 + 1000)
        )
    );
    assert_only_changed(
        &row,
        &confirmed.groups_raw,
        &confirmed.hlc_json,
        "placement",
    );

    // Its own unconfirmed version: base stays (for the first one it is null), the previous HLC goes into supersedes.
    let own =
        message_ops::set_journal_date(&groups(&row), "2026-10-08", false, &hlc(NOW as u64 + 1000))
            .unwrap();
    assert_eq!(
        group_text(&own.groups_raw, "placement"),
        format!(
            r#"{{"base":null,"chat_id":"{INBOX_ID}","journal_date":"2026-10-08","supersedes":["{}"],"vv":["{}"]}}"#,
            hlc(NOW as u64),
            hlc(NOW as u64 + 1000)
        )
    );
    let columns = message_columns(&own.groups_raw).unwrap();
    assert_eq!(columns.journal_date, "2026-10-08");
    assert_eq!(columns.placement_base, None);
    assert_eq!(
        columns.placement_supersedes,
        format!(r#"["{}"]"#, hlc(NOW as u64))
    );

    // A second rewrite of its own version accumulates supersedes.
    let again = message_ops::set_journal_date(
        &Groups {
            groups_raw: &own.groups_raw,
            hlc_json: &own.hlc_json,
        },
        "2026-10-07",
        false,
        &hlc(NOW as u64 + 2000),
    )
    .unwrap();
    let columns = message_columns(&again.groups_raw).unwrap();
    assert_eq!(
        columns.placement_supersedes,
        format!(r#"["{}","{}"]"#, hlc(NOW as u64), hlc(NOW as u64 + 1000))
    );
}

#[test]
fn dates_must_exist_but_the_future_is_allowed() {
    let row = message();
    for bad in [
        "2026-02-30",
        "2026-13-01",
        "2027-02-29",
        "abc",
        "",
        "0999-01-01",
    ] {
        assert!(
            matches!(
                message_ops::set_journal_date(&groups(&row), bad, true, &hlc(NOW as u64 + 1)),
                Err(GroupError::Invalid(_))
            ),
            "{bad}"
        );
    }
    for good in ["2028-02-29", "2099-12-31", "2026-10-09"] {
        assert!(
            message_ops::set_journal_date(&groups(&row), good, true, &hlc(NOW as u64 + 1)).is_ok(),
            "{good}"
        );
    }
}

#[test]
fn hlc_must_grow_strictly_and_groups_must_exist() {
    let row = message();
    assert_eq!(
        message_ops::set_deleted(&groups(&row), Some(1), &hlc(NOW as u64)),
        Err(GroupError::HlcNotNewer),
        "equal"
    );
    assert_eq!(
        message_ops::set_deleted(&groups(&row), Some(1), &hlc(NOW as u64 - 1)),
        Err(GroupError::HlcNotNewer),
        "lower"
    );
    let without = {
        let mut map: BTreeMap<String, Box<RawValue>> = parse_groups_raw(&row.groups_raw).unwrap();
        map.remove("deleted");
        serde_json::to_string(&map).unwrap()
    };
    assert!(matches!(
        message_ops::set_deleted(
            &Groups {
                groups_raw: &without,
                hlc_json: &row.hlc_json
            },
            Some(1),
            &hlc(NOW as u64 + 1)
        ),
        Err(GroupError::Corrupt(_))
    ));
    assert!(matches!(
        message_ops::set_deleted(
            &Groups {
                groups_raw: "{",
                hlc_json: &row.hlc_json
            },
            Some(1),
            &hlc(NOW as u64 + 1)
        ),
        Err(GroupError::Corrupt(_))
    ));
    assert!(matches!(
        message_ops::set_deleted(
            &Groups {
                groups_raw: &row.groups_raw,
                hlc_json: "{}"
            },
            Some(1),
            &hlc(NOW as u64 + 1)
        ),
        Err(GroupError::Corrupt(_))
    ));
}

#[test]
fn read_only_when_any_group_is_newer() {
    let row = message();
    assert_eq!(is_read_only(&row.hlc_json), Ok(false));
    let newer = {
        let mut entries = hlcs(&row.hlc_json);
        entries.insert("flags".into(), json!({"h": hlc(NOW as u64), "sv": 2}));
        serde_json::to_string(&entries).unwrap()
    };
    assert_eq!(is_read_only(&newer), Ok(true));
    assert!(matches!(is_read_only("{"), Err(GroupError::Corrupt(_))));
    assert!(matches!(
        is_read_only(r#"{"core":{"h":"x"}}"#),
        Err(GroupError::Corrupt(_))
    ));
    // A group being rewritten that is in sv 2 is refused; a foreign group in sv 2 does not block rewriting your own.
    let mut other = row.clone();
    other.hlc_json = row.hlc_json.replace(
        &format!(r#""flags":{{"h":"{}","sv":1}}"#, hlc(NOW as u64)),
        &format!(r#""flags":{{"h":"{}","sv":2}}"#, hlc(NOW as u64)),
    );
    assert_ne!(other.hlc_json, row.hlc_json);
    assert_eq!(
        message_ops::change_flag(
            &groups(&other),
            FlagChange::Favorite(true),
            NOW,
            &hlc(NOW as u64 + 1)
        ),
        Err(GroupError::UnsupportedVersion)
    );
    let ok = message_ops::set_deleted(&groups(&other), Some(1), &hlc(NOW as u64 + 1)).unwrap();
    assert_eq!(ok.schema_version, 2, "the maximum sv over the groups");
    assert_eq!(hlcs(&ok.hlc_json)["flags"], hlcs(&other.hlc_json)["flags"]);
}

#[test]
fn unknown_group_and_unknown_fields_survive_a_rewrite_of_another_group() {
    let row = message();
    let mut raw: BTreeMap<String, Box<RawValue>> = parse_groups_raw(&row.groups_raw).unwrap();
    raw.insert(
        "future".into(),
        RawValue::from_string(r#"{ "z": [1, 2],  "a": "ё" }"#.into()).unwrap(),
    );
    let mut hl: BTreeMap<String, Box<RawValue>> = serde_json::from_str(&row.hlc_json).unwrap();
    hl.insert(
        "future".into(),
        RawValue::from_string(format!(
            r#"{{ "h": "{}", "sv": 2, "x": true }}"#,
            hlc(NOW as u64)
        ))
        .unwrap(),
    );
    let (raw, hl) = (
        serde_json::to_string(&raw).unwrap(),
        serde_json::to_string(&hl).unwrap(),
    );
    let out = message_ops::set_deleted(
        &Groups {
            groups_raw: &raw,
            hlc_json: &hl,
        },
        Some(7),
        &hlc(NOW as u64 + 1),
    )
    .unwrap();
    assert_eq!(
        group_text(&out.groups_raw, "future"),
        r#"{ "z": [1, 2],  "a": "ё" }"#
    );
    let after: BTreeMap<String, Box<RawValue>> = serde_json::from_str(&out.hlc_json).unwrap();
    assert_eq!(
        after["future"].get(),
        format!(r#"{{ "h": "{}", "sv": 2, "x": true }}"#, hlc(NOW as u64))
    );
}
