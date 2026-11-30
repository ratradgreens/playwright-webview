//! Wire framing between host and page. Calls are compact JSON; events arrive as JSON arrays.

/// Builds the JavaScript body for a host-to-page call. `args_json` must be valid JSON.
///
/// The body returns the string `"\u0001pwwv:missing"` when the shim is not installed in the current
/// document, so the host can install it and retry. Otherwise it returns the JSON-encoded reply.
pub fn encode_call(method: &str, args_json: &str) -> String {
    let mut s = String::with_capacity(args_json.len() + method.len() + 128);
    s.push_str("const b=globalThis.__pwwvBridge;if(!b)return \"\\u0001pwwv:missing\";const r=await b.call(");
    push_js_string(&mut s, method);
    s.push(',');
    s.push_str(if args_json.is_empty() { "null" } else { args_json });
    s.push_str(");return r===undefined?\"null\":JSON.stringify(r);");
    s
}

/// Splits a batched event message (a JSON array of values) into the raw JSON of each event.
/// Returns `None` when the message is not a JSON array.
pub fn decode_events(msg: &str) -> Option<Vec<&str>> {
    let bytes = msg.as_bytes();
    let mut i = skip_ws(bytes, 0);
    if bytes.get(i) != Some(&b'[') {
        return None;
    }
    i += 1;
    let mut out = Vec::new();
    loop {
        i = skip_ws(bytes, i);
        match bytes.get(i) {
            Some(b']') => {
                return (skip_ws(bytes, i + 1) == bytes.len()).then_some(out);
            }
            None => return None,
            _ => {}
        }
        let start = i;
        i = skip_value(bytes, i)?;
        out.push(&msg[start..i]);
        i = skip_ws(bytes, i);
        match bytes.get(i) {
            Some(b',') => i += 1,
            Some(b']') => {}
            _ => return None,
        }
    }
}

fn push_js_string(s: &mut String, v: &str) {
    s.push('"');
    for c in v.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\u{2028}' => s.push_str("\\u2028"),
            '\u{2029}' => s.push_str("\\u2029"),
            c if (c as u32) < 0x20 => s.push_str(&format!("\\u{:04x}", c as u32)),
            c => s.push(c),
        }
    }
    s.push('"');
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\n' | b'\r' | b'\t') {
        i += 1;
    }
    i
}

// Skips one JSON value. Validates nesting and strings, not number grammar.
fn skip_value(b: &[u8], mut i: usize) -> Option<usize> {
    let mut depth = 0usize;
    loop {
        match *b.get(i)? {
            b'"' => {
                i += 1;
                loop {
                    match *b.get(i)? {
                        b'\\' => i += 2,
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
            }
            b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                i += 1;
            }
            b',' | b':' if depth > 0 => i += 1,
            b' ' | b'\n' | b'\r' | b'\t' if depth > 0 => i += 1,
            b',' | b' ' | b'\n' | b'\r' | b'\t' if depth == 0 => return Some(i),
            _ => {
                i += 1;
                if depth == 0 {
                    while i < b.len() && !matches!(b[i], b',' | b']' | b' ' | b'\n' | b'\r' | b'\t') {
                        i += 1;
                    }
                    return Some(i);
                }
            }
        }
        if depth == 0 {
            return Some(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn encodes_method_safely() {
        let s = encode_call("a\"b\u{2028}", "{\"x\":1}");
        assert!(s.contains(r#"b.call("a\"b\u2028",{"x":1})"#), "{s}");
    }

    #[test]
    fn decodes_batches() {
        assert_eq!(decode_events(r#"[{"a":[1,2]},"x",3,null]"#).unwrap(), vec![r#"{"a":[1,2]}"#, r#""x""#, "3", "null"]);
        assert_eq!(decode_events("[]").unwrap(), Vec::<&str>::new());
        assert_eq!(decode_events(r#"[ {"s":"]\"}"} ]"#).unwrap(), vec![r#"{"s":"]\"}"}"#]);
        assert!(decode_events("{}").is_none());
        assert!(decode_events("[1,").is_none());
        assert!(decode_events("[{]").is_none());
    }

    proptest! {
        #[test]
        fn never_panics(s in ".{0,200}") {
            let _ = decode_events(&s);
        }

        #[test]
        fn roundtrips_strings(v in proptest::collection::vec("[a-z\"\\\\ ]{0,12}", 0..8)) {
            let json = format!("[{}]", v.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>().join(","));
            let parts = decode_events(&json).unwrap();
            prop_assert_eq!(parts.len(), v.len());
        }
    }
}
