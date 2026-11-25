//! Tests of moving an entry to another chat (`message_ops::move_to_chat`): the bytes of the `placement` group, both
//! branches of §3.4, the day does not change, the other groups are verbatim, an entry with an unsupported `sv` is not moved.

use crate::groups::{GroupError, INBOX_ID, MessageRow, NewMessage, new_message, parse_groups_raw};
use crate::message_ops::{self, message_columns};
use crate::rewrite::{Groups, is_read_only};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const DEVICE: &str = "5f0c3e2a-9b1d-4c7e-8a64-0d2f1b3c4e5f";
const NOW: i64 = 1_760_000_000_000;
const BOOKS: &str = "7d6e5f40-3b2a-4c19-8e07-6a5b4c3d2e1f";

fn hlc(l: u64) -> String {
    format!("{l:013}-00000-{DEVICE}")
}

fn message() -> MessageRow {
    new_message(
        &NewMessage {
            id: "0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d",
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

fn hlcs(hlc_json: &str) -> BTreeMap<String, Value> {
    serde_json::from_str(hlc_json).unwrap()
}

#[test]
fn placement_bytes_for_a_move_in_both_branches_of_the_chain() {
    let row = message();
    let confirmed =
        message_ops::move_to_chat(&groups(&row), BOOKS, true, &hlc(NOW as u64 + 1000)).unwrap();
    let placement = parse_groups_raw(&confirmed.groups_raw).unwrap()["placement"]
        .get()
        .to_string();
    assert_eq!(
        placement,
        format!(
            r#"{{"base":"{}","chat_id":"{BOOKS}","journal_date":"2026-10-09","supersedes":[],"vv":["{}"]}}"#,
            hlc(NOW as u64),
            hlc(NOW as u64 + 1000)
        )
    );

    let own =
        message_ops::move_to_chat(&groups(&row), BOOKS, false, &hlc(NOW as u64 + 1000)).unwrap();
    let columns = message_columns(&own.groups_raw).unwrap();
    assert_eq!(columns.chat_id, BOOKS);
    assert_eq!(
        columns.journal_date, "2026-10-09",
        "the day does not change"
    );
    assert_eq!(columns.placement_base, None);
    assert_eq!(
        columns.placement_supersedes,
        format!(r#"["{}"]"#, hlc(NOW as u64))
    );

    // Moving back accumulates supersedes (like a second day change).
    let back = message_ops::move_to_chat(
        &Groups {
            groups_raw: &own.groups_raw,
            hlc_json: &own.hlc_json,
        },
        INBOX_ID,
        false,
        &hlc(NOW as u64 + 2000),
    )
    .unwrap();
    let columns = message_columns(&back.groups_raw).unwrap();
    assert_eq!(columns.chat_id, INBOX_ID);
    assert_eq!(
        columns.placement_supersedes,
        format!(r#"["{}","{}"]"#, hlc(NOW as u64), hlc(NOW as u64 + 1000))
    );
}

#[test]
fn only_placement_changes_and_its_hlc_grows() {
    let row = message();
    let moved =
        message_ops::move_to_chat(&groups(&row), BOOKS, true, &hlc(NOW as u64 + 1)).unwrap();
    let before = parse_groups_raw(&row.groups_raw).unwrap();
    let after = parse_groups_raw(&moved.groups_raw).unwrap();
    for (name, raw) in &before {
        if name != "placement" {
            assert_eq!(after[name].get(), raw.get(), "{name} verbatim");
            assert_eq!(hlcs(&moved.hlc_json)[name], hlcs(&row.hlc_json)[name]);
        }
    }
    assert_ne!(
        hlcs(&moved.hlc_json)["placement"],
        hlcs(&row.hlc_json)["placement"]
    );
    // An HLC that does not grow is an error, nothing is rewritten.
    assert!(matches!(
        message_ops::move_to_chat(&groups(&row), BOOKS, true, &hlc(NOW as u64 - 1)),
        Err(GroupError::HlcNotNewer)
    ));
}

#[test]
fn a_bad_chat_id_is_refused_and_a_newer_group_makes_the_record_read_only() {
    let row = message();
    // Only Inbox or a lowercase UUID v4 is allowed (ADR-0001 §1).
    let bad_ids = [
        "",
        "с\nпереводом",
        &"я".repeat(65),
        "books",
        "7D6E5F40-3B2A-4C19-8E07-6A5B4C3D2E1F", // upper case
        "7d6e5f40-3b2a-1c19-8e07-6a5b4c3d2e1f", // version 1
        "7d6e5f40-3b2a-4c19-ce07-6a5b4c3d2e1f", // variant is not RFC 4122
        "7d6e5f403b2a4c198e076a5b4c3d2e1f",     // no hyphens
        " 7d6e5f40-3b2a-4c19-8e07-6a5b4c3d2e1f",
    ];
    for bad in bad_ids {
        assert!(
            matches!(
                message_ops::move_to_chat(&groups(&row), bad, true, &hlc(NOW as u64 + 1)),
                Err(GroupError::Invalid(_))
            ),
            "{bad:?}"
        );
    }
    for good in [BOOKS, INBOX_ID] {
        assert!(
            message_ops::move_to_chat(&groups(&row), good, true, &hlc(NOW as u64 + 1)).is_ok(),
            "{good}"
        );
    }
    // A group from a future version: the entry is read-only, moving is not offered (the caller checks via is_read_only).
    let mut hlc_map: BTreeMap<String, Value> = hlcs(&row.hlc_json);
    hlc_map.insert(
        "flags".into(),
        serde_json::json!({"h": hlc(NOW as u64), "sv": 2}),
    );
    let newer = serde_json::to_string(&hlc_map).unwrap();
    assert!(is_read_only(&newer).unwrap());
    assert!(!is_read_only(&row.hlc_json).unwrap());
}

/// An entry whose `placement` (sv = 1) has a field unknown to this version: rewriting the group does not lose it.
fn with_unknown_placement_field(row: &MessageRow) -> MessageRow {
    let mut raw = parse_groups_raw(&row.groups_raw).unwrap();
    let mut placement: serde_json::Map<String, Value> =
        serde_json::from_str(raw["placement"].get()).unwrap();
    placement.insert("zz_future".into(), json!({"a": "ё", "z": [1, 2]}));
    raw.insert(
        "placement".into(),
        serde_json::value::RawValue::from_string(serde_json::to_string(&placement).unwrap())
            .unwrap(),
    );
    MessageRow {
        groups_raw: serde_json::to_string(&raw).unwrap(),
        ..row.clone()
    }
}

fn placement_of(groups_raw: &str) -> serde_json::Map<String, Value> {
    serde_json::from_str(parse_groups_raw(groups_raw).unwrap()["placement"].get()).unwrap()
}

#[test]
fn unknown_fields_inside_placement_survive_a_move_and_a_date_change() {
    let row = with_unknown_placement_field(&message());
    let unknown = json!({"a": "ё", "z": [1, 2]});

    let moved =
        message_ops::move_to_chat(&groups(&row), BOOKS, false, &hlc(NOW as u64 + 1)).unwrap();
    let placement = placement_of(&moved.groups_raw);
    assert_eq!(placement["zz_future"], unknown, "move");
    assert_eq!(placement["chat_id"], BOOKS);
    assert_eq!(placement["journal_date"], "2026-10-09");

    // A day change on top of the move, into the same chain: the unknown field is still in place, the chat is not lost.
    let moved_row = MessageRow {
        groups_raw: moved.groups_raw,
        hlc_json: moved.hlc_json,
        ..row.clone()
    };
    let dated = message_ops::set_journal_date(
        &groups(&moved_row),
        "2026-10-12",
        false,
        &hlc(NOW as u64 + 2),
    )
    .unwrap();
    let placement = placement_of(&dated.groups_raw);
    assert_eq!(placement["zz_future"], unknown, "day change");
    assert_eq!(placement["chat_id"], BOOKS);
    assert_eq!(placement["journal_date"], "2026-10-12");
    // The columns are still built from a group with an extra field.
    let columns = message_columns(&dated.groups_raw).unwrap();
    assert_eq!(columns.chat_id, BOOKS);
}
