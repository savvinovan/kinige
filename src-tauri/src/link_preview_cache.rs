//! Disposable bounded local JSON cache for opt-in link previews (`<data_dir>/link-previews.json`).
//! Uses `0600` file permissions on Unix and a monotonic generation counter to prevent stale writes after clear/disable.

use kinige_domain::LinkPreview;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use uuid::Uuid;

const MAX_CACHE_ENTRIES: usize = 500;
const HIT_TTL_SECS: u64 = 7 * 24 * 60 * 60;
const MISS_TTL_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone)]
struct CacheEntry {
    fetched_at: u64,
    preview: Option<LinkPreview>,
}

#[derive(Default)]
struct CacheInner {
    epoch: u64,
    loaded: Option<(PathBuf, HashMap<String, CacheEntry>)>,
}

/// Disposable bounded local link-preview cache stored at `<data_dir>/link-previews.json` (zero SQLite migration).
#[derive(Default)]
pub struct LinkPreviewCache {
    inner: Mutex<CacheInner>,
}

impl LinkPreviewCache {
    fn path_for(data_dir: &Path) -> PathBuf {
        data_dir.join("link-previews.json")
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, CacheInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn get_or_epoch(
        &self,
        data_dir: &Path,
        url: &str,
        now_secs: u64,
    ) -> (Option<Option<LinkPreview>>, u64) {
        let path = Self::path_for(data_dir);
        let mut guard = self.lock_inner();
        let epoch = guard.epoch;
        if guard.loaded.as_ref().is_none_or(|(p, _)| p != &path) {
            drop(guard);
            let loaded_map = load_cache(&path);
            guard = self.lock_inner();
            if guard.epoch != epoch {
                return (None, guard.epoch);
            }
            guard.loaded = Some((path.clone(), loaded_map));
        }
        let Some((_, map)) = guard.loaded.as_mut() else {
            return (None, guard.epoch);
        };
        let hit = map.get(url).and_then(|entry| {
            let ttl = if entry.preview.is_some() {
                HIT_TTL_SECS
            } else {
                MISS_TTL_SECS
            };
            (now_secs.saturating_sub(entry.fetched_at) <= ttl).then(|| entry.preview.clone())
        });
        if hit.is_none() {
            map.remove(url);
        }
        (hit, guard.epoch)
    }

    pub(crate) fn put_if_current(
        &self,
        data_dir: &Path,
        expected_epoch: u64,
        url: String,
        preview: Option<LinkPreview>,
        now_secs: u64,
    ) -> Option<(PathBuf, Vec<u8>)> {
        let path = Self::path_for(data_dir);
        let mut guard = self.lock_inner();
        if guard.epoch != expected_epoch {
            return None;
        }
        let (_, map) = guard
            .loaded
            .get_or_insert_with(|| (path.clone(), HashMap::new()));
        map.insert(
            url,
            CacheEntry {
                fetched_at: now_secs,
                preview,
            },
        );
        if map.len() > MAX_CACHE_ENTRIES {
            let mut by_age: Vec<(String, u64)> =
                map.iter().map(|(k, v)| (k.clone(), v.fetched_at)).collect();
            by_age.sort_by_key(|(_, ts)| *ts);
            let drop_n = map.len().saturating_sub(MAX_CACHE_ENTRIES);
            for (k, _) in by_age.into_iter().take(drop_n) {
                map.remove(&k);
            }
        }
        serialize_cache(map).map(|bytes| (path, bytes))
    }

    pub fn clear(&self, data_dir: &Path) {
        let path = Self::path_for(data_dir);
        let mut guard = self.lock_inner();
        guard.epoch = guard.epoch.wrapping_add(1);
        guard.loaded = Some((path.clone(), HashMap::new()));
        drop(guard);
        let _ = fs::remove_file(&path);
    }
}

fn load_cache(path: &Path) -> HashMap<String, CacheEntry> {
    let Ok(bytes) = fs::read(path) else {
        return HashMap::new();
    };
    let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(&bytes) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for (k, v) in obj {
        let Some(fetched_at) = v.get("fetched_at").and_then(Value::as_u64) else {
            continue;
        };
        let preview = v
            .get("preview")
            .filter(|p| !p.is_null())
            .and_then(|p| serde_json::from_value::<LinkPreview>(p.clone()).ok());
        map.insert(
            k,
            CacheEntry {
                fetched_at,
                preview,
            },
        );
    }
    map
}

fn serialize_cache(map: &HashMap<String, CacheEntry>) -> Option<Vec<u8>> {
    let mut obj = Map::with_capacity(map.len());
    for (k, entry) in map {
        let preview_val = entry
            .preview
            .as_ref()
            .and_then(|p| serde_json::to_value(p).ok())
            .unwrap_or(Value::Null);
        obj.insert(
            k.clone(),
            json!({ "fetched_at": entry.fetched_at, "preview": preview_val }),
        );
    }
    serde_json::to_vec(&Value::Object(obj)).ok()
}

pub(crate) fn write_cache_private(path: &Path, bytes: &[u8]) {
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let tmp = parent.join(format!("link-previews.{}.tmp", Uuid::new_v4()));
    let ok = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if ok.is_err() {
        let _ = fs::remove_file(&tmp);
    }
}
