//! Gson-compatible JSON output.
//!
//! Vanilla serializes chat components and the server status response with a
//! default `Gson` instance, whose `JsonWriter` is *HTML-safe*: besides the
//! usual escapes it writes `<`, `>`, `&`, `=` and `'` as `<`, `>`,
//! `&`, `=`, `'`, and escapes U+2028/U+2029. Output is compact
//! (no whitespace) and object keys keep insertion order (`serde_json` is built
//! with `preserve_order`).

use serde_json::Value;

/// Serializes `value` exactly as `new Gson().toJson(tree)` would.
pub fn to_gson_string(value: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, value);
    out
}

/// Serializes `value` like `new GsonBuilder().setPrettyPrinting().create().toJson(tree)`:
/// two-space indentation, `"key": value`, and `[]` / `{}` for empty containers.
pub fn to_gson_pretty_string(value: &Value) -> String {
    let mut out = String::new();
    write_pretty(&mut out, value, 0);
    out
}

fn newline_indent(out: &mut String, depth: usize) {
    out.push('\n');
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_pretty(out: &mut String, value: &Value, depth: usize) {
    match value {
        Value::Array(items) if !items.is_empty() => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline_indent(out, depth + 1);
                write_pretty(out, item, depth + 1);
            }
            newline_indent(out, depth);
            out.push(']');
        }
        Value::Object(map) if !map.is_empty() => {
            out.push('{');
            for (i, (key, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline_indent(out, depth + 1);
                write_string(out, key);
                out.push_str(": ");
                write_pretty(out, item, depth + 1);
            }
            newline_indent(out, depth);
            out.push('}');
        }
        other => write_value(out, other),
    }
}

fn write_value(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (key, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(out, key);
                out.push(':');
                write_value(out, item);
            }
            out.push('}');
        }
    }
}

/// Writes a quoted, escaped JSON string (`JsonWriter.string` with `htmlSafe`).
pub fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{c}' => out.push_str("\\f"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '=' => out.push_str("\\u003d"),
            '\'' => out.push_str("\\u0027"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_printing_layout() {
        let v: Value = serde_json::from_str(r#"[{"uuid":"a","level":4,"x":[]},{}]"#).unwrap();
        assert_eq!(
            to_gson_pretty_string(&v),
            "[\n  {\n    \"uuid\": \"a\",\n    \"level\": 4,\n    \"x\": []\n  },\n  {}\n]"
        );
        assert_eq!(to_gson_pretty_string(&Value::Array(Vec::new())), "[]");
    }
    use serde_json::json;

    #[test]
    fn html_safe_escapes_match_gson() {
        // Expected output of `new Gson().toJson("…")` (Gson 2.2.4).
        let s = "a\"b\\c\t\u{8}\n\r\u{c}<>&='\u{1}\u{1f}\u{7f}\u{2028}\u{2029}§é";
        assert_eq!(
            to_gson_string(&Value::String(s.to_owned())),
            "\"a\\\"b\\\\c\\t\\b\\n\\r\\f\\u003c\\u003e\\u0026\\u003d\\u0027\\u0001\\u001f\u{7f}\\u2028\\u2029§é\""
        );
    }

    #[test]
    fn compact_output_keeps_key_order() {
        let v = json!({"text": "hi", "bold": true, "extra": [1, null, false]});
        assert_eq!(
            to_gson_string(&v),
            r#"{"text":"hi","bold":true,"extra":[1,null,false]}"#
        );
    }
}
