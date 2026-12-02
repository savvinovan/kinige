//! Bulk tag renaming in Markdown entries using the exact token rules of `crate::tags` (slice 16). No IO.

use crate::mirror::{is_closing_fence, opening_fence};
use crate::tags::MAX_TAG_CHARS;

const MAX_NESTING: usize = 64;

fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Validates and normalizes a user-supplied tag name (optional leading `#`, trimmed, lowercased).
/// Returns `None` if empty, longer than [`MAX_TAG_CHARS`], contains invalid characters, or is digits-only.
pub fn normalize_tag_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let stripped = trimmed.strip_prefix('#').unwrap_or(trimmed);
    let len = stripped.chars().count();
    if len == 0 || len > MAX_TAG_CHARS {
        return None;
    }
    if !stripped.chars().all(is_tag_char) {
        return None;
    }
    if !stripped.chars().any(|c| !c.is_ascii_digit()) {
        return None;
    }
    Some(stripped.to_lowercase())
}

/// Rewrites every occurrence of `#from_tag` (case-insensitive) to `#to_tag` inside `body_md`,
/// respecting code fences, inline backticks, Markdown links, HTML/angle brackets, bare URLs, and escapes.
/// Returns `None` when nothing changed or when `from_tag` / `to_tag` are invalid or equal.
pub fn rename_tag_in_body(body_md: &str, from_tag: &str, to_tag: &str) -> Option<String> {
    let from = normalize_tag_name(from_tag)?;
    let to = normalize_tag_name(to_tag)?;
    if from == to {
        return None;
    }
    let mut changed = false;
    let mut fence: Option<(char, usize)> = None;
    let mut out = String::with_capacity(body_md.len());
    for (idx, line) in body_md.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        if let Some((marker, length)) = fence {
            if is_closing_fence(line, marker, length) {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if let Some(opened) = opening_fence(line) {
            fence = Some(opened);
            out.push_str(line);
            continue;
        }
        if rewrite_line(line, &from, &to, &mut out) {
            changed = true;
        }
    }
    changed.then_some(out)
}

fn rewrite_line(line: &str, from: &str, to: &str, out: &mut String) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let last_gt = chars.iter().rposition(|c| *c == '>');
    let mut i = 0;
    let mut changed = false;
    while let Some(&c) = chars.get(i) {
        match c {
            '`' => {
                let next = skip_code_span(&chars, i);
                push_slice(&chars, i, next, out);
                i = next;
            }
            '[' => {
                let next = skip_link(&chars, i);
                push_slice(&chars, i, next, out);
                i = next;
            }
            '<' => {
                let next = skip_angle(&chars, i, last_gt);
                push_slice(&chars, i, next, out);
                i = next;
            }
            '\\' => {
                let next = (i + 2).min(chars.len());
                push_slice(&chars, i, next, out);
                i = next;
            }
            '#' => {
                let before = i.checked_sub(1).and_then(|p| chars.get(p).copied());
                let allowed = before.is_none_or(|b| !(is_tag_char(b) || matches!(b, '#' | '&')));
                let after = chars.get(i + 1..).unwrap_or_default();
                let len = after.iter().take_while(|ch| is_tag_char(**ch)).count();
                let word = after.get(..len).unwrap_or_default();
                if allowed
                    && len > 0
                    && len <= MAX_TAG_CHARS
                    && word.iter().any(|ch| !ch.is_ascii_digit())
                {
                    let lower: String = word.iter().collect::<String>().to_lowercase();
                    if lower == from {
                        out.push('#');
                        out.push_str(to);
                        changed = true;
                        i += 1 + len;
                        continue;
                    }
                }
                push_slice(&chars, i, i + 1 + len, out);
                i += 1 + len;
            }
            _ if starts_url(&chars, i) => {
                let start = i;
                while chars.get(i).is_some_and(|ch| !ch.is_whitespace()) {
                    i += 1;
                }
                push_slice(&chars, start, i, out);
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    changed
}

fn push_slice(chars: &[char], start: usize, end: usize, out: &mut String) {
    if let Some(slice) = chars.get(start..end.min(chars.len())) {
        for &c in slice {
            out.push(c);
        }
    }
}

fn starts_url(chars: &[char], i: usize) -> bool {
    if i.checked_sub(1)
        .and_then(|p| chars.get(p))
        .is_some_and(|c| is_tag_char(*c))
    {
        return false;
    }
    let rest: String = chars
        .get(i..chars.len().min(i + 8))
        .unwrap_or_default()
        .iter()
        .collect::<String>()
        .to_lowercase();
    ["http://", "https://", "mailto:", "www."]
        .iter()
        .any(|prefix| rest.starts_with(prefix))
}

fn skip_code_span(chars: &[char], start: usize) -> usize {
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
                .take_while(|c| **c == '`')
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

fn skip_link(chars: &[char], start: usize) -> usize {
    let Some(close) = matching(chars, start, '[', ']') else {
        return start + 1;
    };
    if chars.get(close + 1) != Some(&'(') {
        return start + 1;
    }
    matching(chars, close + 1, '(', ')').map_or(start + 1, |end| end + 1)
}

fn skip_angle(chars: &[char], start: usize, last_gt: Option<usize>) -> usize {
    let looks_like_tag = chars
        .get(start + 1)
        .is_some_and(|c| c.is_alphabetic() || matches!(c, '/' | '!'));
    if !looks_like_tag || last_gt.is_none_or(|last| last < start) {
        return start + 1;
    }
    chars
        .get(start..)
        .unwrap_or_default()
        .iter()
        .position(|c| *c == '>')
        .map_or(start + 1, |offset| start + offset + 1)
}

fn matching(chars: &[char], start: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = start;
    while let Some(&c) = chars.get(i) {
        if c == '\\' {
            i += 2;
            continue;
        }
        if c == open {
            depth += 1;
            if depth > MAX_NESTING {
                return None;
            }
        } else if c == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_tag_names() {
        assert_eq!(normalize_tag_name("#Работа"), Some("работа".into()));
        assert_eq!(normalize_tag_name("  work_2026 "), Some("work_2026".into()));
        assert_eq!(normalize_tag_name(""), None);
        assert_eq!(normalize_tag_name("#"), None);
        assert_eq!(normalize_tag_name("12345"), None);
        assert_eq!(normalize_tag_name("bad-tag"), None);
        assert_eq!(normalize_tag_name("a b"), None);
        assert_eq!(normalize_tag_name(&"a".repeat(MAX_TAG_CHARS + 1)), None);
    }

    #[test]
    fn renames_tags_respecting_code_links_and_case() {
        let body = "Идея #Работа и #РАБОТА!\n`#работа` не трогать.\n```\n#работа\n```\n[ссылка #работа](https://x.y/#работа) и https://x.y/#работа и \\#работа и #работа2";
        let renamed = rename_tag_in_body(body, "работа", "#дела").unwrap();
        assert_eq!(
            renamed,
            "Идея #дела и #дела!\n`#работа` не трогать.\n```\n#работа\n```\n[ссылка #работа](https://x.y/#работа) и https://x.y/#работа и \\#работа и #работа2"
        );
    }

    #[test]
    fn returns_none_when_unchanged_or_same() {
        assert_eq!(rename_tag_in_body("plain text", "a", "b"), None);
        assert_eq!(rename_tag_in_body("#a", "a", "A"), None);
    }
}
