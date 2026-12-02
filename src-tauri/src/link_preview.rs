//! Opt-in client-side link preview fetcher with strict SSRF protection and bounded local JSON cache (PRD §2.3, slice 16).
//! Never logs URLs or page contents. Never fetches when `settings.link_previews` is disabled.

#![allow(clippy::unreachable)]

use kinige_domain::link_preview::parse_html_preview;
use kinige_domain::{ApiError, ErrorCode, LinkPreview};
use kinige_store::Store;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::State;
use url::Url;

const MAX_CACHE_ENTRIES: usize = 500;
const HIT_TTL_SECS: u64 = 7 * 24 * 60 * 60;
const MISS_TTL_SECS: u64 = 24 * 60 * 60;
const MAX_REDIRECTS: usize = 3;
const MAX_HTML_BYTES: usize = 256 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const USER_AGENT: &str = "Kinige-LinkPreview/1.0";

#[derive(Debug, Clone)]
struct CacheEntry {
    fetched_at: u64,
    preview: Option<LinkPreview>,
}

/// Disposable bounded local link-preview cache stored at `<data_dir>/link-previews.json` (zero SQLite migration).
#[derive(Default)]
pub struct LinkPreviewCache {
    entries: Mutex<Option<(PathBuf, HashMap<String, CacheEntry>)>>,
}

impl LinkPreviewCache {
    fn path_for(data_dir: &Path) -> PathBuf {
        data_dir.join("link-previews.json")
    }

    fn get(&self, data_dir: &Path, url: &str, now_secs: u64) -> Option<Option<LinkPreview>> {
        let path = Self::path_for(data_dir);
        let mut guard = self.entries.lock().ok()?;
        let (_, map) = guard.get_or_insert_with(|| (path.clone(), load_cache(&path)));
        let entry = map.get(url)?;
        let ttl = if entry.preview.is_some() {
            HIT_TTL_SECS
        } else {
            MISS_TTL_SECS
        };
        if now_secs.saturating_sub(entry.fetched_at) <= ttl {
            Some(entry.preview.clone())
        } else {
            map.remove(url);
            None
        }
    }

    fn put(&self, data_dir: &Path, url: String, preview: Option<LinkPreview>, now_secs: u64) {
        let path = Self::path_for(data_dir);
        let Ok(mut guard) = self.entries.lock() else {
            return;
        };
        let (stored_path, map) = guard.get_or_insert_with(|| (path.clone(), load_cache(&path)));
        *stored_path = path.clone();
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
        save_cache(&path, map);
    }

    pub fn clear(&self, data_dir: &Path) {
        let path = Self::path_for(data_dir);
        if let Ok(mut guard) = self.entries.lock() {
            *guard = Some((path.clone(), HashMap::new()));
        }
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

fn save_cache(path: &Path, map: &HashMap<String, CacheEntry>) {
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
    let Ok(bytes) = serde_json::to_vec(&Value::Object(obj)) else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let tmp = path.with_extension("json.tmp");
    let ok = (|| -> std::io::Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if ok.is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Checks that `ip` is strictly globally routable (blocks loopback, private, link-local, CGNAT,
/// unspecified, multicast, documentation, benchmarking, reserved, and IPv4-mapped IPv6 equivalents).
pub(crate) fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_public_v4(mapped);
            }
            is_public_v6(v6)
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let is_cgnat = a == 100 && (64..=127).contains(&b);
    let is_benchmark = a == 198 && (b == 18 || b == 19);
    let is_doc = (a == 192 && b == 0 && c == 2)
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113);
    let is_reserved = a >= 240;
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
        || a == 0
        || is_cgnat
        || is_benchmark
        || is_doc
        || is_reserved)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let seg = ip.segments();
    let is_ula = (seg[0] & 0xfe00) == 0xfc00;
    let is_link_local = (seg[0] & 0xffc0) == 0xfe80;
    let is_doc = seg[0] == 0x2001 && seg[1] == 0x0db8;
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || is_ula
        || is_link_local
        || is_doc)
}

fn validate_preview_url(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "https" | "http") {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return None;
    }
    if let Ok(ip) = host.parse::<IpAddr>()
        && !is_public_ip(ip)
    {
        return None;
    }
    Some(url)
}

async fn resolve_public_addr(url: &Url) -> Option<(String, SocketAddr)> {
    let host = url.host_str()?.to_string();
    let port = url.port_or_known_default()?;
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), port))
        .await
        .ok()?
        .collect();
    let first = *addrs.first()?;
    if !addrs.iter().all(|a| is_public_ip(a.ip())) {
        return None;
    }
    Some((host, first))
}

async fn fetch_html_safe(initial: Url) -> Option<LinkPreview> {
    let mut current = initial;
    for _ in 0..=MAX_REDIRECTS {
        let (host, pinned) = resolve_public_addr(&current).await?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .user_agent(USER_AGENT)
            .resolve(&host, pinned)
            .build()
            .ok()?;
        let mut resp = client.get(current.clone()).send().await.ok()?;
        if resp.status().is_redirection() {
            let location = resp
                .headers()
                .get(reqwest::header::LOCATION)?
                .to_str()
                .ok()?;
            let next = current.join(location).ok()?;
            current = validate_preview_url(next.as_str())?;
            continue;
        }
        if !resp.status().is_success() {
            return None;
        }
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !ct.contains("text/html") && !ct.contains("application/xhtml+xml") {
            return None;
        }
        let mut buf = Vec::with_capacity(16 * 1024);
        while let Ok(Some(chunk)) = resp.chunk().await {
            let remaining = MAX_HTML_BYTES.saturating_sub(buf.len());
            if remaining == 0 {
                break;
            }
            let take = chunk.len().min(remaining);
            if let Some(slice) = chunk.get(..take) {
                buf.extend_from_slice(slice);
            }
            if buf.len() >= MAX_HTML_BYTES {
                break;
            }
        }
        let html = String::from_utf8_lossy(&buf);
        return parse_html_preview(current.as_str(), &html);
    }
    None
}

/// Fetches (or returns cached) text-only OpenGraph metadata for a public `http(s)` URL.
/// Returns `Ok(None)` immediately when link previews are disabled in Settings (zero network traffic).
#[tauri::command]
pub async fn fetch_link_preview(
    store: State<'_, Store>,
    cache: State<'_, LinkPreviewCache>,
    url: String,
) -> Result<Option<LinkPreview>, ApiError> {
    let enabled = store
        .link_previews_enabled()
        .map_err(|_| ApiError::from(ErrorCode::StoreReadFailed))?;
    if !enabled {
        return Ok(None);
    }
    let Some(parsed) = validate_preview_url(&url) else {
        return Ok(None);
    };
    let key = parsed.as_str().to_string();
    let now = now_epoch_secs();
    let data_dir = store.data_dir();
    if let Some(cached) = cache.get(data_dir, &key, now) {
        return Ok(cached);
    }
    let preview = fetch_html_safe(parsed).await;
    cache.put(data_dir, key, preview.clone(), now);
    Ok(preview)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_private_loopback_cgnat_and_mapped_ips() {
        for blocked in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
        ] {
            let ip: IpAddr = blocked.parse().unwrap();
            assert!(!is_public_ip(ip), "{blocked} should be blocked");
        }
        for allowed in ["1.1.1.1", "8.8.8.8", "93.184.216.34", "2606:2800:220:1::1"] {
            let ip: IpAddr = allowed.parse().unwrap();
            assert!(is_public_ip(ip), "{allowed} should be allowed");
        }
    }

    #[test]
    fn rejects_non_http_credentials_and_local_hosts() {
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://user:pass@example.com/",
            "http://localhost:8080/",
            "http://printer.local/",
            "http://127.0.0.1/",
            "http://169.254.169.254/latest/meta-data/",
        ] {
            assert!(validate_preview_url(bad).is_none(), "{bad} should fail");
        }
        assert!(validate_preview_url("https://example.com/article").is_some());
    }
}
