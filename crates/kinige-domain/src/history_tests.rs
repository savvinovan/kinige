//! History tests for slice 3 (a continuation of `ops_tests.rs`): the `edit` revision snapshot, `purged_of` with an
//! unknown group, trash periods.

use crate::groups::{GroupError, INBOX_ID, MessageRow, NewMessage, new_message, parse_groups_raw};
use crate::history::{
    days_left, edit_revision, edit_snapshot, is_expired, purged_of, purged_of_best_effort,
};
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

fn group_text(groups_raw: &str, name: &str) -> String {
    parse_groups_raw(groups_raw).unwrap()[name]
        .get()
        .to_string()
}

fn hlcs(hlc_json: &str) -> BTreeMap<String, Value> {
    serde_json::from_str(hlc_json).unwrap()
}

#[test]
fn edit_revision_is_a_verbatim_snapshot_of_every_group_before_the_edit() {
    let row = message();
    let mut raw: BTreeMap<String, Box<RawValue>> = parse_groups_raw(&row.groups_raw).unwrap();
    raw.insert(
        "future".into(),
        RawValue::from_string(r#"{ "z": 1 }"#.into()).unwrap(),
    );
    let mut hl: BTreeMap<String, Value> = hlcs(&row.hlc_json);
    hl.insert(
        "future".into(),
        json!({"h": hlc(NOW as u64), "sv": 3, "x": true}),
    );
    let (raw, hl) = (
        serde_json::to_string(&raw).unwrap(),
        serde_json::to_string(&hl).unwrap(),
    );

    let snapshot = edit_snapshot(&raw, &hl).unwrap();
    let value: Value = serde_json::from_str(&snapshot).unwrap();
    let entries = value["groups"].as_array().unwrap();
    let names: Vec<&str> = entries.iter().map(|e| e["g"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["body", "core", "deleted", "flags", "future", "placement"]
    );
    let future = &entries[4];
    assert_eq!(
        future["raw"], r#"{ "z": 1 }"#,
        "bytes verbatim, as a string"
    );
    assert_eq!(future["sv"], 3);
    assert_eq!(future["h"], hlc(NOW as u64));
    // The snapshot is canonical.
    assert_eq!(
        crate::jcs::canonical_bytes(&value).unwrap(),
        snapshot.as_bytes()
    );

    let revision = edit_revision("rev-1", MSG, &raw, &hl, NOW + 5, &hlc(NOW as u64 + 9)).unwrap();
    assert_eq!(revision.reason, "edit");
    assert_eq!(revision.snapshot_json, snapshot);
    assert_eq!(revision.schema_version, 1);
    assert_eq!(
        revision.hlc_json,
        format!(r#"{{"core":{{"h":"{}","sv":1}}}}"#, hlc(NOW as u64 + 9))
    );
    let core: Value = serde_json::from_str(&group_text(&revision.groups_raw, "core")).unwrap();
    assert_eq!(core["message_id"], MSG);
    assert_eq!(core["saved_at"], NOW + 5);
    assert_eq!(core["reason"], "edit");
    assert_eq!(core["snapshot_json"], value);

    // A group without an HLC is corruption, not a skip.
    assert!(matches!(
        edit_snapshot(&raw, &row.hlc_json),
        Err(GroupError::Corrupt(_))
    ));
}

#[test]
fn edit_snapshot_bytes_are_fixed_literally() {
    // The reference bytes: keys in alphabetical order (JCS), groups by name, `raw` is a string with the verbatim bytes of
    // the group (together with the spaces and key order), no spaces outside strings. If these bytes change, what the client signs changes.
    let h = "0000000000001-00001-123e4567-e89b-42d3-a456-426614174000";
    // The backslash goes through substitution: escaping inside the group must reach the snapshot untouched.
    let bs = '\\';
    let raw = format!(r#"{{"body":{{"text":"a{bs}u0020б"}},"future":{{ "z": 1, "a": [ ] }}}}"#);
    let hl = format!(r#"{{"body":{{"h":"{h}","sv":1}},"future":{{"h":"{h}","sv":3}}}}"#);
    let expected = concat!(
        r#"{"groups":["#,
        r#"{"g":"body","h":"0000000000001-00001-123e4567-e89b-42d3-a456-426614174000","raw":"{\"text\":\"a\\u0020б\"}","sv":1},"#,
        r#"{"g":"future","h":"0000000000001-00001-123e4567-e89b-42d3-a456-426614174000","raw":"{ \"z\": 1, \"a\": [ ] }","sv":3}"#,
        r#"]}"#
    );
    assert_eq!(edit_snapshot(&raw, &hl).unwrap(), expected);
}

#[test]
fn purged_of_covers_every_group_including_unknown_ones() {
    let row = message();
    let mut hl = hlcs(&row.hlc_json);
    hl.insert(
        "future".into(),
        json!({"h": hlc(NOW as u64 + 77), "sv": 9, "x": 1}),
    );
    let text = purged_of(&serde_json::to_string(&hl).unwrap()).unwrap();
    assert_eq!(
        text,
        format!(
            r#"{{"body":"{0}","core":"{0}","deleted":"{0}","flags":"{0}","future":"{1}","placement":"{0}"}}"#,
            hlc(NOW as u64),
            hlc(NOW as u64 + 77)
        )
    );
    assert!(matches!(purged_of("{}"), Err(GroupError::Corrupt(_))));
    assert!(matches!(purged_of("["), Err(GroupError::Corrupt(_))));
    assert!(matches!(
        purged_of(r#"{"core":{"sv":1}}"#),
        Err(GroupError::Corrupt(_))
    ));
}

#[test]
fn trash_timing() {
    const DAY: i64 = 86_400_000;
    assert_eq!(days_left(0, 0), 30);
    assert_eq!(days_left(0, 1), 30, "a partial day is a day");
    assert_eq!(days_left(0, DAY), 29);
    assert_eq!(days_left(0, 29 * DAY), 1);
    assert_eq!(days_left(0, 30 * DAY - 1), 1);
    assert_eq!(days_left(0, 30 * DAY), 0);
    assert_eq!(days_left(0, 99 * DAY), 0);
    assert!(!is_expired(0, 30 * DAY - 1));
    assert!(is_expired(0, 30 * DAY));
    assert!(!is_expired(10 * DAY, 39 * DAY));
    assert!(days_left(i64::MAX, 0) > 0);
}

#[test]
fn purged_of_best_effort_ignores_unparsable_hlc_stamps() {
    let valid = hlc(NOW as u64);
    let raw = format!(r#"{{"body":{{"h":"{valid}","sv":1}},"bad":{{"h":"not-an-hlc","sv":1}}}}"#);
    assert_eq!(
        purged_of_best_effort(&raw).unwrap(),
        format!(r#"{{"body":"{valid}"}}"#)
    );
    assert!(matches!(
        purged_of_best_effort(r#"{"bad":{"h":"not-an-hlc","sv":1}}"#),
        Err(GroupError::Corrupt(_))
    ));
}
