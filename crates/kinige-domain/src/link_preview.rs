//! URL extraction from Markdown and pure HTML metadata extraction for opt-in link previews (slice 16, PRD §2.3).
//! No IO, no panics, zero raw indexing/slicing.

use crate::mirror::{is_closing_fence, opening_fence};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const MAX_TITLE_CHARS: usize = 160;
const MAX_DESC_CHARS: usize = 280;
const MAX_SITE_CHARS: usize = 64;
const MAX_URLS_PER_MESSAGE: usize = 20;

/// Text-only preview metadata extracted from a public web page (no third-party image URLs loaded in WebView).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "LinkPreview.ts")]
pub struct LinkPreview {
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub site_name: Option<String>,
}

/// Extracts unique `http://` and `https://` URLs from Markdown `body_md` in order of appearance,
/// skipping fenced code blocks and inline code spans.
pub fn extract_urls(body_md: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for line in body_md.split('\n') {
        if let Some((marker, length)) = fence {
            if is_closing_fence(line, marker, length) {
                fence = None;
            }
            continue;
        }
        if let Some(opened) = opening_fence(line) {
            fence = Some(opened);
            continue;
        }
        scan_line_urls(line, &mut urls);
        if urls.len() >= MAX_URLS_PER_MESSAGE {
            break;
        }
    }
    urls
}

fn scan_line_urls(line: &str, out: &mut Vec<String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while let Some(&ch) = chars.get(i) {
        if out.len() >= MAX_URLS_PER_MESSAGE {
            break;
        }
        match ch {
            '`' => i = skip_backticks(&chars, i),
            '\\' => i = i.saturating_add(2),
            'h' | 'H' if starts_http(&chars, i) => {
                let start = i;
                let mut parens = 0usize;
                while let Some(&c) = chars.get(i) {
                    if c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`') {
                        break;
                    }
                    if c == '(' {
                        parens += 1;
                    } else if c == ')' {
                        if parens == 0 {
                            break;
                        }
                        parens -= 1;
                    }
                    i += 1;
                }
                let raw: String = chars.get(start..i).unwrap_or_default().iter().collect();
                if let Some(cleaned) = clean_url(&raw)
                    && !out.contains(&cleaned)
                {
                    out.push(cleaned);
                }
            }
            _ => i += 1,
        }
    }
}

fn starts_http(chars: &[char], i: usize) -> bool {
    if let Some(&prev) = i.checked_sub(1).and_then(|p| chars.get(p))
        && (prev.is_alphanumeric() || prev == '_')
    {
        return false;
    }
    let slice: String = chars
        .get(i..chars.len().min(i + 8))
        .unwrap_or_default()
        .iter()
        .collect::<String>()
        .to_ascii_lowercase();
    slice.starts_with("https://") || slice.starts_with("http://")
}

fn skip_backticks(chars: &[char], start: usize) -> usize {
    let run = chars
        .get(start..)
        .unwrap_or_default()
        .iter()
        .take_while(|c| **c == '`')
        .count();
    let mut i = start + run;
    while let Some(&c) = chars.get(i) {
        if c == '`' {
            let close = chars
                .get(i..)
                .unwrap_or_default()
                .iter()
                .take_while(|ch| **ch == '`')
                .count();
            if close == run {
                return i + close;
            }
            i += close;
        } else {
            i += 1;
        }
    }
    start + run
}

fn clean_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim_end_matches(['.', ',', ';', ':', '!', '?', ']', '}']);
    let lower = trimmed.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || (!host.contains('.') && host != "localhost") {
        return None;
    }
    Some(trimmed.to_string())
}

/// Extracts a text-only [`LinkPreview`] from HTML `<meta>` and `<title>` elements.
pub fn parse_html_preview(url: &str, html: &str) -> Option<LinkPreview> {
    let og_title = find_meta(html, "property", "og:title")
        .or_else(|| find_meta(html, "name", "twitter:title"));
    let html_title = find_title(html);
    let title = og_title
        .or(html_title)
        .map(|s| clamp_text(&decode_entities(&s), MAX_TITLE_CHARS))
        .filter(|s| !s.is_empty())?;

    let description = find_meta(html, "property", "og:description")
        .or_else(|| find_meta(html, "name", "twitter:description"))
        .or_else(|| find_meta(html, "name", "description"))
        .map(|s| clamp_text(&decode_entities(&s), MAX_DESC_CHARS))
        .filter(|s| !s.is_empty());

    let site_name = find_meta(html, "property", "og:site_name")
        .map(|s| clamp_text(&decode_entities(&s), MAX_SITE_CHARS))
        .filter(|s| !s.is_empty());

    Some(LinkPreview {
        url: url.to_string(),
        title,
        description,
        site_name,
    })
}

fn find_title(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = lower.find("<title")?;
    let after_open = html.get(open..)?;
    let gt = after_open.find('>')?;
    let body_start = open + gt + 1;
    let rest_lower = lower.get(body_start..)?;
    let close = rest_lower.find("</title>")?;
    html.get(body_start..body_start + close).map(str::to_string)
}

fn find_meta(html: &str, attr_key: &str, attr_val: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut offset = 0;
    while let Some(pos) = lower.get(offset..)?.find("<meta") {
        let start = offset + pos;
        let rest = html.get(start..)?;
        let Some(end_rel) = rest.find('>') else {
            break;
        };
        let Some(tag) = rest.get(..end_rel + 1) else {
            break;
        };
        offset = start + end_rel + 1;
        if let Some(found) = extract_attr(tag, attr_key)
            && found.eq_ignore_ascii_case(attr_val)
            && let Some(content) = extract_attr(tag, "content")
        {
            return Some(content);
        }
    }
    None
}

fn extract_attr(tag: &str, name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while bytes
            .get(i)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b'<')
        {
            i += 1;
        }
        let key_start = i;
        while bytes
            .get(i)
            .is_some_and(|b| !b.is_ascii_whitespace() && !matches!(*b, b'=' | b'>' | b'/'))
        {
            i += 1;
        }
        let key = tag.get(key_start..i)?;
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let Some(&eq) = bytes.get(i) else {
            break;
        };
        if eq != b'=' {
            if key.is_empty() {
                i += 1;
            }
            continue;
        }
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let Some(&first) = bytes.get(i) else {
            break;
        };
        let value = if first == b'"' || first == b'\'' {
            i += 1;
            let val_start = i;
            while bytes.get(i).is_some_and(|b| *b != first) {
                i += 1;
            }
            let v = tag.get(val_start..i).unwrap_or("");
            if i < bytes.len() {
                i += 1;
            }
            v
        } else {
            let val_start = i;
            while bytes
                .get(i)
                .is_some_and(|b| !b.is_ascii_whitespace() && *b != b'>')
            {
                i += 1;
            }
            tag.get(val_start..i).unwrap_or("")
        };
        if key.eq_ignore_ascii_case(name) {
            return Some(value.to_string());
        }
    }
    None
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        if let Some((entity, tail)) = after.split_once(';')
            && !entity.is_empty()
            && entity.len() <= 10
            && let Some(decoded) = decode_one_entity(entity)
        {
            out.push_str(&decoded);
            rest = tail;
            continue;
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn decode_one_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".into()),
        "lt" => Some("<".into()),
        "gt" => Some(">".into()),
        "quot" => Some("\"".into()),
        "apos" | "#39" | "#x27" | "#X27" => Some("'".into()),
        "nbsp" => Some(" ".into()),
        "mdash" => Some("\u{2014}".into()),
        "ndash" => Some("\u{2013}".into()),
        _ if entity.starts_with('#') => {
            let code = if let Some(hex) = entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
            {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                entity.strip_prefix('#')?.parse::<u32>().ok()?
            };
            let ch = char::from_u32(code)?;
            if ch.is_control() && ch != '\t' && ch != '\n' {
                return None;
            }
            Some(ch.to_string())
        }
        _ => None,
    }
}

fn clamp_text(input: &str, max_chars: usize) -> String {
    let collapsed: String = input.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        let mut s: String = collapsed
            .chars()
            .take(max_chars.saturating_sub(1))
            .collect();
        s.push('\u{2026}');
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_bare_markdown_and_angle_urls_skipping_code() {
        let md = "Check https://example.com/path_(1). Also [docs](https://rust-lang.org/learn) and <http://news.ycombinator.com/item?id=1>.\n`https://ignored.example/inline`\n```\nhttps://ignored.example/block\n```";
        assert_eq!(
            extract_urls(md),
            vec![
                "https://example.com/path_(1)",
                "https://rust-lang.org/learn",
                "http://news.ycombinator.com/item?id=1",
            ]
        );
    }

    #[test]
    fn parses_opengraph_and_falls_back_to_title_and_description() {
        let html = r#"<html><head>
            <meta property="og:title" content="Kinige &amp; Forest &#8212; Notes">
            <meta name="description" content="A personal   local-first   journal.">
            <meta property="og:site_name" content="Kinige">
            <title>Fallback</title>
        </head></html>"#;
        let preview = parse_html_preview("https://kinige.example/", html).unwrap();
        assert_eq!(preview.title, "Kinige & Forest \u{2014} Notes");
        assert_eq!(
            preview.description.as_deref(),
            Some("A personal local-first journal.")
        );
        assert_eq!(preview.site_name.as_deref(), Some("Kinige"));

        let simple = "<html><head><title>Plain &quot;Title&quot;</title></head></html>";
        let fallback = parse_html_preview("https://example.com/", simple).unwrap();
        assert_eq!(fallback.title, "Plain \"Title\"");
        assert_eq!(fallback.description, None);
    }

    #[test]
    fn rejects_empty_html_without_title() {
        assert_eq!(
            parse_html_preview("https://example.com/", "<html></html>"),
            None
        );
    }
}
