//! The `vv` field of a `body` / `placement` group (ADR-0001 §3.4, S4a 2026-11-05): for each device, the newest HLC of that device's
//! versions in the ancestry of this version. It is computed from the version being edited alone, so it needs no extra local state,
//! and it is additive (no `sv` bump). A reader asks one question of it: "has the author of this version seen P?" -- yes exactly
//! when `vv` holds an entry of P's device that is not below `hlc(P)`.

use super::conflict::{Lineage, device_of};
use super::record::Group;
use super::{SyncError, corrupt};
use crate::jcs;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// At most this many devices are remembered; the ones with the oldest versions drop out first, and a dropped device's versions look
/// concurrent, which is an extra revision, never a lost version.
pub const MAX_VV: usize = 16;

/// The `vv` of a new version `new_hlc` written by editing `parent` (the version this device has now).
///
/// An old-format parent has no `vv`: it is rebuilt from what its bytes say (its own HLC, `base`, `supersedes`), which says less and so
/// can only make later losers look concurrent. A parent with an unusable `vv` is treated the same way.
pub fn next_vv(parent: Option<&Group>, new_hlc: &str) -> Vec<String> {
    next_vv_from_parts(
        parent.map(|group| (group.hlc.as_str(), group.raw.as_str())),
        new_hlc,
    )
}

pub(crate) fn next_vv_from_parts(parent: Option<(&str, &str)>, new_hlc: &str) -> Vec<String> {
    let mut newest: BTreeMap<&str, &str> = BTreeMap::new();
    let lineage = parent
        .map(|(_, raw)| Lineage::parse(raw))
        .unwrap_or_default();
    let known: Vec<&str> = match (&lineage.vv, parent) {
        (Some(vv), Some((hlc, _))) => vv
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(hlc))
            .collect(),
        (Some(vv), None) => vv.iter().map(String::as_str).collect(),
        (None, Some((hlc, _))) => std::iter::once(hlc)
            .chain(lineage.base.as_deref())
            .chain(lineage.supersedes.iter().map(String::as_str))
            .collect(),
        (None, None) => Vec::new(),
    };
    for stamp in known.into_iter().chain(std::iter::once(new_hlc)) {
        let Some(device) = device_of(stamp) else {
            continue;
        };
        let slot = newest.entry(device).or_insert(stamp);
        if stamp > *slot {
            *slot = stamp;
        }
    }
    let own_device = device_of(new_hlc);
    let mut list: Vec<String> = newest.into_values().map(str::to_string).collect();
    if list.len() > MAX_VV {
        // Never drop the version itself: keep the entry of `new_hlc`'s device even if future-skewed stamps sort above it.
        let own = own_device.and_then(|dev| {
            let pos = list.iter().position(|s| device_of(s) == Some(dev))?;
            Some(list.remove(pos))
        });
        list.sort();
        let keep_others = if own.is_some() {
            MAX_VV.saturating_sub(1)
        } else {
            MAX_VV
        };
        let drop_count = list.len().saturating_sub(keep_others);
        list.drain(..drop_count);
        if let Some(own) = own {
            list.push(own);
        }
    }
    list.sort();
    list
}

/// `raw` (a group object, canonical JSON) with `vv` set, re-canonicalized. Everything else in the group, including fields this
/// client does not know, is kept.
pub fn with_vv(raw: &str, vv: &[String]) -> Result<String, SyncError> {
    let Value::Object(mut object) = serde_json::from_str::<Value>(raw).map_err(corrupt)? else {
        return Err(corrupt("group is not an object"));
    };
    object.insert("vv".to_string(), json!(vv));
    jcs::canonical_string(&Value::Object(object)).map_err(corrupt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(ms: u64, dev: u8) -> String {
        format!("{ms:013}-00000-{dev:08x}-0000-4000-8000-000000000001")
    }

    #[test]
    fn next_vv_includes_parent_hlc_and_never_drops_new_hlc_under_future_skew() {
        let mut vv = Vec::new();
        for dev in 1u8..=16 {
            vv.push(stamp(9_000_000_000_000 + u64::from(dev), dev));
        }
        let parent_hlc = stamp(2_000, 20);
        let raw = jcs::canonical_string(&json!({"body_md": "hi", "vv": vv})).unwrap();
        let parent = Group::new(&parent_hlc, 1, &raw).unwrap();
        let new_hlc = stamp(1_000, 21);
        let result = next_vv(Some(&parent), &new_hlc);
        assert_eq!(result.len(), MAX_VV);
        assert!(
            result.contains(&new_hlc),
            "new_hlc must never be evicted by future-skewed entries"
        );

        // When parent.vv omitted parent.hlc (small vv), parent.hlc is still preserved.
        let small_raw =
            jcs::canonical_string(&json!({"body_md": "hi", "vv": [stamp(1_500, 1)]})).unwrap();
        let small_parent = Group::new(&parent_hlc, 1, &small_raw).unwrap();
        let small_vv = next_vv(Some(&small_parent), &new_hlc);
        assert!(small_vv.contains(&parent_hlc));
        assert!(small_vv.contains(&new_hlc));
    }
}
