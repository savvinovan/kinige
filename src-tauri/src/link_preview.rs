//! Opt-in client-side link preview fetcher with strict SSRF protection (PRD §2.3, slice 16).
//! Never logs URLs or page contents. Never fetches when `settings.link_previews` is disabled.

#![allow(clippy::unreachable)]

pub use crate::link_preview_cache::LinkPreviewCache;
use crate::link_preview_cache::write_cache_private;
use kinige_domain::link_preview::parse_html_preview;
use kinige_domain::{ApiError, ErrorCode, LinkPreview};
use kinige_store::Store;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::State;
use url::{Host, Url};

const MAX_URL_BYTES: usize = 2048;
const MAX_REDIRECTS: usize = 3;
const MAX_HTML_BYTES: usize = 256 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const USER_AGENT: &str = "Kinige-LinkPreview/1.0";

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Checks that `ip` is strictly globally routable (blocks loopback, private, link-local, CGNAT,
/// unspecified, multicast, documentation, benchmarking, reserved, NAT64, Teredo, 6to4, and IPv4-mapped IPv6).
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
    let is_ietf_proto = a == 192 && b == 0 && c == 0;
    let is_6to4_relay = a == 192 && b == 88 && c == 99;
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
        || is_ietf_proto
        || is_6to4_relay
        || is_benchmark
        || is_doc
        || is_reserved)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let seg = ip.segments();
    // Allow only Global Unicast (2000::/3), rejecting ::/96, ::ffff:0:0/96, NAT64, discard, ULA, link/site-local, multicast.
    if (seg[0] & 0xe000) != 0x2000 {
        return false;
    }
    let is_doc = seg[0] == 0x2001 && seg[1] == 0x0db8;
    let is_teredo = seg[0] == 0x2001 && seg[1] == 0x0000;
    let is_benchmark = seg[0] == 0x2001 && seg[1] == 0x0002;
    let is_orchid =
        seg[0] == 0x2001 && ((seg[1] & 0xfff0) == 0x0010 || (seg[1] & 0xfff0) == 0x0020);
    let is_6to4 = seg[0] == 0x2002;
    !(is_doc || is_teredo || is_benchmark || is_orchid || is_6to4)
}

fn is_html_content_type(ct: &str) -> bool {
    ct.split(';').next().map(str::trim).is_some_and(|m| {
        m.eq_ignore_ascii_case("text/html") || m.eq_ignore_ascii_case("application/xhtml+xml")
    })
}

fn validate_preview_url(raw: &str) -> Option<Url> {
    if raw.len() > MAX_URL_BYTES {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "https" | "http") {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    match url.host()? {
        Host::Ipv4(v4) => is_public_v4(v4).then_some(url),
        Host::Ipv6(v6) => is_public_ip(IpAddr::V6(v6)).then_some(url),
        Host::Domain(raw_domain) => {
            let host = raw_domain.trim_end_matches('.').to_ascii_lowercase();
            if host.is_empty()
                || host == "localhost"
                || host.ends_with(".localhost")
                || host.ends_with(".local")
                || host.ends_with(".internal")
                || host.ends_with(".home.arpa")
            {
                return None;
            }
            Some(url)
        }
    }
}

async fn resolve_public_addr(url: &Url) -> Option<(String, SocketAddr)> {
    let port = url.port_or_known_default()?;
    match url.host()? {
        Host::Ipv4(v4) => {
            is_public_v4(v4).then(|| (v4.to_string(), SocketAddr::new(IpAddr::V4(v4), port)))
        }
        Host::Ipv6(v6) => is_public_ip(IpAddr::V6(v6))
            .then(|| (v6.to_string(), SocketAddr::new(IpAddr::V6(v6), port))),
        Host::Domain(domain) => {
            let host = domain.to_string();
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
    }
}

async fn fetch_html_safe(initial: Url) -> Option<LinkPreview> {
    tokio::time::timeout(REQUEST_TIMEOUT, fetch_html_hops(initial))
        .await
        .ok()
        .flatten()
}

async fn fetch_html_hops(initial: Url) -> Option<LinkPreview> {
    let mut current = initial;
    for _ in 0..=MAX_REDIRECTS {
        let (host, pinned) = resolve_public_addr(&current).await?;
        let client = reqwest::Client::builder()
            .no_proxy()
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
            .unwrap_or("");
        if !is_html_content_type(ct) {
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
    if !store
        .link_previews_enabled()
        .map_err(|_| ApiError::from(ErrorCode::StoreReadFailed))?
    {
        return Ok(None);
    }
    let Some(parsed) = validate_preview_url(&url) else {
        return Ok(None);
    };
    let key = parsed.as_str().to_string();
    let now = now_epoch_secs();
    let data_dir = store.data_dir().to_path_buf();
    let (cached, epoch) = cache.get_or_epoch(&data_dir, &key, now);
    if let Some(hit) = cached {
        return Ok(hit);
    }
    let preview = fetch_html_safe(parsed).await;
    if !store.link_previews_enabled().unwrap_or(false) {
        return Ok(None);
    }
    if let Some((path, bytes)) = cache.put_if_current(&data_dir, epoch, key, preview.clone(), now) {
        let _ = tokio::task::spawn_blocking(move || write_cache_private(&path, &bytes)).await;
    }
    Ok(preview)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_private_loopback_cgnat_nat64_and_mapped_ips() {
        for blocked in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "192.0.0.1",
            "192.88.99.1",
            "::1",
            "fc00::1",
            "fe80::1",
            "fec0::1",
            "100::1",
            "64:ff9b::1.1.1.1",
            "2001::1",
            "2001:db8::1",
            "2001:2::1",
            "2001:10::1",
            "2002:c000:0201::1",
            "::127.0.0.1",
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
    fn rejects_non_http_ipv6_literals_trailing_dots_and_oversized_urls() {
        let huge = format!("https://example.com/{}", "a".repeat(MAX_URL_BYTES));
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://user:pass@example.com/",
            "http://localhost:8080/",
            "http://localhost./",
            "http://printer.local/",
            "http://printer.local./",
            "http://router.home.arpa/",
            "http://127.0.0.1/",
            "http://[::1]/",
            "http://[fe80::1]/",
            "http://[64:ff9b::127.0.0.1]/",
            "http://169.254.169.254/latest/meta-data/",
            huge.as_str(),
        ] {
            assert!(validate_preview_url(bad).is_none(), "{bad} should fail");
        }
        assert!(validate_preview_url("https://example.com/article").is_some());
        assert!(validate_preview_url("https://[2606:2800:220:1::1]/").is_some());
        assert!(is_html_content_type("text/html; charset=utf-8"));
        assert!(!is_html_content_type("text/plain; note=text/html"));
        assert!(!is_html_content_type("application/json"));
    }
}
