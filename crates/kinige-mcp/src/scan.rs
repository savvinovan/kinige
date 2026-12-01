//! Minimal parsing of a JSON-RPC message: the bridge needs only the top-level `id` and `method` (ADR-0009). It does not
//! read or store the rest. No panic on garbage: any unparsed line gives an empty result and is forwarded as is.

/// What the bridge knows about a message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    /// `id` verbatim, as in the line (a JSON number or string); other values (`null`, an object) do not count.
    pub id: Option<String>,
    /// `method`, if it is a plain string without escape sequences.
    pub method: Option<String>,
}

impl Scan {
    /// A request: both `method` and `id` are present. Only requests wait for a reply.
    pub fn is_request(&self) -> bool {
        self.id.is_some() && self.method.is_some()
    }

    /// A reply: `id` is present and `method` is not (including a client reply to a server request).
    pub fn is_response(&self) -> bool {
        self.id.is_some() && self.method.is_none()
    }
}

pub fn scan(line: &[u8]) -> Scan {
    let mut found = Scan::default();
    match scan_object(line, &mut found) {
        Some(()) => found,
        None => Scan::default(),
    }
}

/// Parses only the beginning of a too-long line: the `id`, if it stands before the cut. It is needed to answer a
/// rejected frame with an error carrying the real `id` and not `null`.
pub fn scan_prefix(prefix: &[u8]) -> Scan {
    let mut found = Scan::default();
    let _ = scan_object(prefix, &mut found);
    found
}

/// The line is a whole top-level JSON object (by structure; values are not checked).
pub fn is_object(line: &[u8]) -> bool {
    scan_object(line, &mut Scan::default()).is_some()
}

fn scan_object(line: &[u8], found: &mut Scan) -> Option<()> {
    let mut i = skip_space(line, 0);
    if *line.get(i)? != b'{' {
        return None;
    }
    i += 1;
    let mut expect_first = true;
    loop {
        i = skip_space(line, i);
        match *line.get(i)? {
            b'}' => {
                let end = skip_space(line, i + 1);
                return (end == line.len()).then_some(());
            }
            b',' if !expect_first => {
                i = skip_space(line, i + 1);
                if *line.get(i)? != b'"' {
                    return None;
                }
            }
            b'"' if expect_first => {}
            _ => return None,
        }
        expect_first = false;
        let key_end = string_end(line, i)?;
        let key = line.get(i + 1..key_end - 1)?;
        i = skip_space(line, key_end);
        if *line.get(i)? != b':' {
            return None;
        }
        i = skip_space(line, i + 1);
        let end = value_end(line, i)?;
        let value = line.get(i..end)?;
        match key {
            b"id" => found.id = id_text(value),
            b"method" => found.method = method_text(value),
            _ => {}
        }
        i = end;
    }
}

fn id_text(value: &[u8]) -> Option<String> {
    if is_json_string(value) || is_json_number(value) {
        String::from_utf8(value.to_vec()).ok()
    } else {
        None
    }
}

fn is_json_string(value: &[u8]) -> bool {
    let Some(inner) = value
        .strip_prefix(b"\"")
        .and_then(|v| v.strip_suffix(b"\""))
    else {
        return false;
    };
    let mut i = 0;
    while let Some(&b) = inner.get(i) {
        if b < 0x20 || b == b'"' {
            return false;
        }
        if b == b'\\' {
            let Some(&esc) = inner.get(i + 1) else {
                return false;
            };
            match esc {
                b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => i += 2,
                b'u' => {
                    let Some(hex) = inner.get(i + 2..i + 6) else {
                        return false;
                    };
                    if !hex.iter().all(u8::is_ascii_hexdigit) {
                        return false;
                    }
                    i += 6;
                }
                _ => return false,
            }
        } else {
            i += 1;
        }
    }
    true
}

fn is_json_number(value: &[u8]) -> bool {
    let mut i = usize::from(value.first() == Some(&b'-'));
    match value.get(i) {
        Some(b'0') => i += 1,
        Some(b'1'..=b'9') => {
            i += 1;
            while value.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
        _ => return false,
    }
    if value.get(i) == Some(&b'.') {
        i += 1;
        if !value.get(i).is_some_and(u8::is_ascii_digit) {
            return false;
        }
        while value.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    if matches!(value.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(value.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if !value.get(i).is_some_and(u8::is_ascii_digit) {
            return false;
        }
        while value.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    i == value.len()
}

fn method_text(value: &[u8]) -> Option<String> {
    let inner = value.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
    if inner.contains(&b'\\') {
        return None;
    }
    String::from_utf8(inner.to_vec()).ok()
}

fn skip_space(line: &[u8], mut i: usize) -> usize {
    while matches!(line.get(i), Some(b' ' | b'\t' | b'\r' | b'\n')) {
        i += 1;
    }
    i
}

/// The index right after the closing quote of the string that starts at `start`.
fn string_end(line: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    loop {
        match *line.get(i)? {
            b'"' => return Some(i + 1),
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
}

/// The index right after the value that starts at `start`.
fn value_end(line: &[u8], start: usize) -> Option<usize> {
    match *line.get(start)? {
        b'"' => string_end(line, start),
        b'{' | b'[' => {
            let mut stack: Vec<u8> = Vec::new();
            let mut i = start;
            loop {
                match *line.get(i)? {
                    b'"' => i = string_end(line, i)?,
                    b'{' => {
                        stack.push(b'}');
                        i += 1;
                    }
                    b'[' => {
                        stack.push(b']');
                        i += 1;
                    }
                    b @ (b'}' | b']') => {
                        if stack.pop() != Some(b) {
                            return None;
                        }
                        i += 1;
                        if stack.is_empty() {
                            return Some(i);
                        }
                    }
                    _ => i += 1,
                }
            }
        }
        _ => {
            let mut i = start;
            while !matches!(
                line.get(i),
                None | Some(b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n')
            ) {
                i += 1;
            }
            (i > start).then_some(i)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(text: &str) -> Scan {
        scan(text.as_bytes())
    }

    #[test]
    fn reads_id_and_method_whatever_the_order_and_nesting() {
        let request = s(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"id":99,"method":"x","a":["}",{"id":1}]}}"#,
        );
        assert_eq!(request.id.as_deref(), Some("7"));
        assert_eq!(request.method.as_deref(), Some("tools/call"));
        assert!(request.is_request());
        let late = s(r#"{"params":{"x":"\"id\":5"},"method":"initialize","id":"abc"}"#);
        assert_eq!(
            (late.id.as_deref(), late.method.as_deref()),
            (Some("\"abc\""), Some("initialize"))
        );
    }

    #[test]
    fn response_and_notification_are_told_apart() {
        let response = s(r#"{"jsonrpc":"2.0","id":3,"result":{}}"#);
        assert!(response.is_response() && !response.is_request());
        let notification = s(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        assert!(!notification.is_request() && !notification.is_response());
        // A client reply to a server request is also a reply: it does not go into the table of unanswered requests.
        assert!(s(r#"{"id":"srv-1","result":{"roots":[]}}"#).is_response());
    }

    #[test]
    fn null_object_and_bool_ids_do_not_count() {
        for text in [
            r#"{"id":null,"method":"x"}"#,
            r#"{"id":{"a":1},"method":"x"}"#,
            r#"{"id":true,"method":"x"}"#,
        ] {
            assert_eq!(s(text).id, None, "{text}");
        }
    }

    #[test]
    fn a_cut_prefix_still_gives_an_id_that_precedes_the_cut() {
        let cut = br#"{"jsonrpc":"2.0","id":42,"method":"tools/call","params":{"text":"aaaa"#;
        assert_eq!(scan_prefix(cut).id.as_deref(), Some("42"));
        // The regular parse of a whole line gives nothing for such a stump.
        assert_eq!(scan(cut), Scan::default());
        // An id after the cut cannot be extracted.
        assert_eq!(scan_prefix(br#"{"params":{"text":"aaaa"#).id, None);
    }

    #[test]
    fn is_object_tells_json_objects_from_the_rest() {
        assert!(is_object(br#" {"a":1} "#));
        for text in [
            &b"{not json"[..],
            b"[1]",
            b"",
            b"plain",
            b"{\"a\":",
            b"{\"a\":1} trailing",
            b"{\"a\":[}",
            b"{\"a\":1 \"b\":2}",
        ] {
            assert!(!is_object(text), "{text:?}");
        }
    }

    #[test]
    fn malformed_ids_are_rejected_and_never_echoed_raw() {
        for bad in [
            r#"{"id":1:"evil","method":"x"}"#,
            r#"{"id":-abc,"method":"x"}"#,
            r#"{"id":01,"method":"x"}"#,
            "{\"id\":\"a\nb\",\"method\":\"x\"}",
            "{\"id\":\"a\x00b\",\"method\":\"x\"}",
        ] {
            assert_eq!(scan(bad.as_bytes()).id, None, "{bad}");
            assert_eq!(scan_prefix(bad.as_bytes()).id, None, "prefix {bad}");
        }
    }

    #[test]
    fn garbage_never_panics_and_gives_nothing() {
        let samples: [&[u8]; 14] = [
            b"",
            b"{",
            b"}",
            b"{\"",
            b"{\"id\"",
            b"{\"id\":",
            b"{\"id\":1",
            b"[1,2]",
            b"\xff\xfe{\"id\":1}",
            b"{\"id\":\"\\",
            b"{\"a\":[[[[[[",
            b"{\"a\":}",
            b"null",
            b"{\"method\":\"a\\nb\",\"id\":1}",
        ];
        for sample in samples {
            let _ = scan(sample);
        }
        assert_eq!(scan(b"{\"id\":\"\\").id, None);
        assert_eq!(scan(b"\xff\xfe{\"id\":1}"), Scan::default());
        // A method with an escape sequence does not count as a method name: such a message is a reply by `id`.
        assert_eq!(scan(br#"{"method":"a\nb","id":1}"#).method, None);
        // All prefixes of a real message do not panic either.
        let full = br#"{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"search","arguments":{"query":"\"x\""}}}"#;
        for end in 0..full.len() {
            let _ = scan(&full[..end]);
        }
    }
}
