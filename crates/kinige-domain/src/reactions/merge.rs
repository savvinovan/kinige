//! Per-key union for a reaction contest (ADR-0001 appendix B).
use super::{jcs, parse_group};
use crate::sync::Group;
use serde_json::Value;
use std::collections::BTreeMap;

/// Keep group-level extensions from the ordinary winner. Items are selected whole,
/// including removal markers and fields introduced by other clients.
pub fn union(winner: &Group, other: &Group) -> Option<Group> {
    if winner.sv != 1 || other.sv != 1 {
        return None;
    }
    let left = parse_group(&winner.raw, &winner.hlc)?;
    let right = parse_group(&other.raw, &other.hlc)?;
    let mut items = BTreeMap::new();
    for item in left.items.into_iter().chain(right.items) {
        let stamp = item.object.get("h")?.as_str()?.to_owned();
        let value = Value::Object(item.object);
        let bytes = jcs::canonical_string(&value).ok()?;
        let entry = items
            .entry(item.key)
            .or_insert_with(|| (stamp.clone(), bytes.clone(), value.clone()));
        if (&stamp, &bytes) > (&entry.0, &entry.1) {
            *entry = (stamp, bytes, value);
        }
    }
    let mut value: Value = serde_json::from_str(&winner.raw).ok()?;
    *value.get_mut("items")? =
        Value::Array(items.into_values().map(|(_, _, value)| value).collect());
    let raw = jcs::canonical_string(&value).ok()?;
    let hlc = winner.hlc.clone().max(other.hlc.clone());
    parse_group(&raw, &hlc)?;
    Some(Group { raw, hlc, sv: 1 })
}

/// Restamping a refused group changes only item stamps above the corrected clock.
pub fn restamp(raw: &str, stamp: &str) -> Option<String> {
    let mut object: serde_json::Map<String, Value> = serde_json::from_str(raw).ok()?;
    if let Some(items) = object.get_mut("items").and_then(Value::as_array_mut) {
        for item in items {
            if let Some(h) = item.get_mut("h")
                && h.as_str().is_some_and(|old| old > stamp)
            {
                *h = Value::String(stamp.to_owned());
            }
        }
    }
    jcs::canonical_string(&Value::Object(object)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn group(at: u8, items: &[(u8, &str, bool)], extra: &str) -> Group {
        let stamp = |n: u8| format!("000000000000{n}-00000-5f0c3e2a-9b1d-4c7e-8a64-0d2f1b3c4e5f");
        let items:Vec<_>=items.iter().map(|&(h,e,live)| json!({"h":stamp(h),"e":e,"at": live.then_some(42),"tz":live.then_some("UTC"),"extra":extra})).collect();
        Group {
            hlc: stamp(at),
            sv: 1,
            raw: jcs::canonical_string(&json!({"items":items,"future":7})).unwrap(),
        }
    }
    #[test]
    fn newer_removal_survives_stale_put_and_repeated_delivery() {
        let left = group(3, &[(3, "❤", false)], "keep");
        let right = group(4, &[(2, "❤️", true), (4, "🔥", true)], "other");
        let result = union(&right, &left).unwrap();
        assert_eq!(result, union(&left, &right).unwrap());
        assert_eq!(result, union(&result, &right).unwrap());
        let value: Value = serde_json::from_str(&result.raw).unwrap();
        assert_eq!(value["future"], 7);
        assert_eq!(value["items"][0]["at"], Value::Null);
        assert_eq!(value["items"][0]["extra"], "keep");
    }
    #[test]
    fn valid_inputs_with_an_oversize_union_fall_back() {
        let extra = "x".repeat(4200);
        assert!(
            union(
                &group(2, &[(2, "❤️", true)], &extra),
                &group(3, &[(3, "🔥", true)], &extra)
            )
            .is_none()
        );
    }
}
