use super::{Repair, invalid};
use crate::StoreError;
use crate::sync_outbox::Entity;
use kinige_crypto::{Operation, ids::conflict_revision_id};
use kinige_domain::hlc;
use kinige_domain::rewrite::{opt_int, req_str};
use kinige_domain::sync::{Group, conflict_revision};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

impl Repair<'_, '_> {
    pub(super) fn rewrite_group(
        &self,
        entity: Entity,
        name: &str,
        raw: &str,
        stamp: &str,
    ) -> Result<String, StoreError> {
        if name == "core" && entity == Entity::Revision {
            return self.rewrite_revision(raw);
        }
        match name {
            "body" | "placement" => {
                let mut group = object(raw)?;
                if let Some(base) = group.get_mut("base") {
                    self.map_field(base)?;
                }
                if let Some(list) = group.get_mut("supersedes").and_then(Value::as_array_mut) {
                    self.map_list(list)?;
                    list.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
                    list.dedup();
                }
                if let Some(list) = group.get_mut("vv").and_then(Value::as_array_mut) {
                    self.map_list(list)?;
                    squash_lineage(list);
                }
                canonical(group)
            }
            "reactions" => {
                let mut group = object(raw)?;
                if let Some(items) = group.get_mut("items").and_then(Value::as_array_mut) {
                    for item in items {
                        if let Some(h) = item.as_object_mut().and_then(|item| item.get_mut("h"))
                            && h.as_str().is_some_and(|old| old > stamp)
                        {
                            *h = json!(stamp);
                        }
                    }
                }
                canonical(group)
            }
            _ => Ok(raw.to_string()),
        }
    }

    fn rewrite_revision(&self, raw: &str) -> Result<String, StoreError> {
        let mut core = object(raw)?;
        let reason = req_str(&core, "reason")?;
        let Some(snapshot) = core.get_mut("snapshot_json") else {
            return Err(invalid());
        };
        if reason == "edit" {
            if let Some(groups) = snapshot.get_mut("groups").and_then(Value::as_array_mut) {
                for group in groups {
                    self.rewrite_snapshot_group(group.as_object_mut().ok_or_else(invalid)?)?;
                }
            }
        } else if reason == "conflict" {
            let mut losing = object(snapshot.as_str().ok_or_else(invalid)?)?;
            self.rewrite_snapshot_group(&mut losing)?;
            *snapshot = json!(canonical(losing)?);
        }
        canonical(core)
    }

    fn rewrite_snapshot_group(&self, group: &mut Map<String, Value>) -> Result<(), StoreError> {
        let old = req_str(group, "h")?;
        if let Some(stamp) = self.mapped(&old)? {
            let name = req_str(group, "g")?;
            let raw = req_str(group, "raw")?;
            let rewritten = self.rewrite_group(Entity::Message, &name, &raw, &stamp)?;
            group.insert("h".into(), json!(stamp));
            group.insert("raw".into(), json!(rewritten));
        }
        Ok(())
    }

    pub(super) fn fix_conflict_id(&self, op: &mut Operation) -> Result<(), StoreError> {
        let mut core = object(op.groups.get("core").ok_or_else(invalid)?)?;
        if req_str(&core, "reason")? != "conflict" {
            return Ok(());
        }
        let parent = req_str(&core, "message_id")?;
        let snapshot = object(&req_str(&core, "snapshot_json")?)?;
        let version = opt_int(&snapshot, "sv")?
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(invalid)?;
        let h = req_str(&snapshot, "h")?;
        let raw = req_str(&snapshot, "raw")?;
        let loser = Group::new(&h, version, &raw).map_err(|_| invalid())?;
        let made =
            conflict_revision(&parent, &req_str(&snapshot, "g")?, &loser).map_err(|_| invalid())?;
        let id = conflict_revision_id(self.keys.dek.rev_key(), &made).map_err(|_| invalid())?;
        let core_stamp = op.header.groups.get_mut("core").ok_or_else(invalid)?;
        if core_stamp.h != made.core.hlc {
            return Err(invalid());
        }
        if op.header.id != id {
            core.insert("saved_at".into(), json!(super::stamp(&h)?.l));
            op.groups.insert("core".into(), canonical(core)?);
            op.header.id = id;
        }
        Ok(())
    }

    fn map_field(&self, value: &mut Value) -> Result<(), StoreError> {
        if let Some(old) = value.as_str()
            && let Some(new) = self.mapped(old)?
        {
            *value = json!(new);
        }
        Ok(())
    }

    fn map_list(&self, list: &mut [Value]) -> Result<(), StoreError> {
        for value in list {
            self.map_field(value)?;
        }
        Ok(())
    }
}

fn squash_lineage(list: &mut Vec<Value>) {
    let mut newest: BTreeMap<&str, &str> = BTreeMap::new();
    for item in list.iter() {
        let Some(value) = item.as_str() else {
            return;
        };
        let Ok((_, author)) = hlc::parse(value) else {
            return;
        };
        newest
            .entry(author)
            .and_modify(|before| *before = (*before).max(value))
            .or_insert(value);
    }
    *list = newest.into_values().map(|h| json!(h)).collect();
}

fn object(raw: &str) -> Result<Map<String, Value>, StoreError> {
    serde_json::from_str(raw).map_err(|_| invalid())
}

fn canonical(value: Map<String, Value>) -> Result<String, StoreError> {
    kinige_domain::jcs::canonical_string(&Value::Object(value)).map_err(|_| invalid())
}
