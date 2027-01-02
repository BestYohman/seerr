//! Small pieces of JavaScript behaviour that Seerr's answers depend on.

use serde_json::{Map, Value};

/// JavaScript's Number(text): NaN when the text is not a number
pub fn to_number(text: &str) -> f64 {
    let t = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let radix = |prefix: &str, base: u32| {
        t.strip_prefix(prefix)
            .or_else(|| t.strip_prefix(&prefix.to_uppercase()))
            .map(|digits| {
                if digits.is_empty() {
                    return f64::NAN;
                }
                digits
                    .chars()
                    .try_fold(0f64, |n, c| {
                        c.to_digit(base).map(|d| n * base as f64 + d as f64)
                    })
                    .unwrap_or(f64::NAN)
            })
    };
    if let Some(n) = radix("0x", 16)
        .or_else(|| radix("0o", 8))
        .or_else(|| radix("0b", 2))
    {
        return n;
    }
    let bytes = t.as_bytes();
    let mut i = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let digits_before = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
    i += digits_before;
    let mut digits_after = 0;
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        digits_after = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
        i += digits_after;
    }
    if digits_before + digits_after == 0 {
        return f64::NAN;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(bytes.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exp = bytes[j..].iter().take_while(|b| b.is_ascii_digit()).count();
        if exp == 0 {
            return f64::NAN;
        }
        i = j + exp;
    }
    if i != bytes.len() {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// JavaScript's String(number)
pub fn number_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if n == 0.0 {
        return "0".into();
    }
    let abs = n.abs();
    if (1e-6..1e21).contains(&abs) {
        let s = format!("{n}");
        return s;
    }
    // Exponent form: shortest digits, then e+NN or e-NN
    let s = format!("{n:e}");
    match s.split_once('e') {
        Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
        Some((m, e)) => format!("{m}e{e}"),
        None => s,
    }
}

/// The number in a JSON value as JavaScript sees it
pub fn as_f64(v: &Value) -> Option<f64> {
    v.as_f64()
}

/// JavaScript's String(value) for the kinds of values requests hold
pub fn string_of(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => i.to_string(),
            (_, Some(u)) => u.to_string(),
            _ => number_string(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => s.clone(),
        Value::Array(list) => list
            .iter()
            .map(|x| {
                if x.is_null() {
                    String::new()
                } else {
                    string_of(x)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// A JSON number from a JavaScript number, whole numbers kept whole
pub fn number_value(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9.007_199_254_740_992e15 {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    }
}

/// decodeURIComponent, which refuses broken escapes
pub fn decode_uri_component(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            let s = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(s, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// encodeURIComponent
pub fn encode_uri_component(text: &str) -> String {
    let mut out = String::new();
    for b in text.as_bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(*b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Node's querystring unescape: + is a space, good escapes are decoded and
/// broken ones are kept as they are
pub fn unescape_query(text: &str) -> String {
    let text = text.replace('+', " ");
    if let Some(s) = decode_uri_component(&text) {
        return s;
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = bytes.get(i + 1..i + 3)
            && let Ok(b) = u8::from_str_radix(std::str::from_utf8(hex).unwrap_or("zz"), 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Express 5's query parser (Node's querystring.parse): repeated names become lists
pub fn parse_query(raw: &str) -> Map<String, Value> {
    let mut map = Map::new();
    for pair in raw.split('&').filter(|p| !p.is_empty()).take(1000) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = unescape_query(k);
        let value = Value::String(unescape_query(v));
        match map.get_mut(&key) {
            Some(Value::Array(list)) => list.push(value),
            Some(existing) => {
                let first = existing.take();
                *existing = Value::Array(vec![first, value]);
            }
            None => {
                map.insert(key, value);
            }
        }
    }
    map
}

/// qs.parse, as body-parser's extended form reader and the bracket handling use it
pub fn parse_qs(raw: &str) -> Map<String, Value> {
    let mut root = Value::Object(Map::new());
    for pair in raw.split('&').filter(|p| !p.is_empty()).take(1000) {
        let (k, v) = match pair.find("]=") {
            Some(at) => (&pair[..at + 1], &pair[at + 2..]),
            None => pair.split_once('=').unwrap_or((pair, "")),
        };
        let key = unescape_query(k);
        let value = Value::String(unescape_query(v));
        let (base, rest) = match key.find('[') {
            Some(at) if at > 0 && key.ends_with(']') => {
                (key[..at].to_string(), key[at..].to_string())
            }
            _ => (key.clone(), String::new()),
        };
        let parts: Vec<String> = if rest.is_empty() {
            vec![]
        } else {
            rest.trim_start_matches('[')
                .trim_end_matches(']')
                .split("][")
                .map(str::to_string)
                .collect()
        };
        insert_qs(&mut root, &base, &parts, value);
    }
    match root {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn insert_qs(target: &mut Value, key: &str, parts: &[String], value: Value) {
    let Value::Object(map) = target else { return };
    if parts.is_empty() {
        match map.get_mut(key) {
            Some(Value::Array(list)) => list.push(value),
            Some(existing) => {
                let first = existing.take();
                *existing = Value::Array(vec![first, value]);
            }
            None => {
                map.insert(key.to_string(), value);
            }
        }
        return;
    }
    let next = &parts[0];
    if next.is_empty() {
        // a[]=1
        let entry = map
            .entry(key.to_string())
            .or_insert_with(|| Value::Array(vec![]));
        match entry {
            Value::Array(list) if parts.len() == 1 => list.push(value),
            Value::Array(list) => {
                let mut child = Value::Object(Map::new());
                insert_qs(&mut child, &parts[1], &parts[2..], value);
                list.push(child);
            }
            other => {
                let first = other.take();
                *other = Value::Array(vec![first, value]);
            }
        }
        return;
    }
    let entry = map
        .entry(key.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Array(list) = entry {
        // a[0]=x after a[]=y: qs turns the list into an object with numbered keys
        let mut obj = Map::new();
        for (i, v) in list.drain(..).enumerate() {
            obj.insert(i.to_string(), v);
        }
        *entry = Value::Object(obj);
    }
    if !entry.is_object() {
        let first = entry.take();
        let mut obj = Map::new();
        obj.insert("0".into(), first);
        *entry = Value::Object(obj);
    }
    insert_qs(entry, next, &parts[1..], value);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_and_write_like_javascript() {
        assert_eq!(to_number(" 5 "), 5.0);
        assert_eq!(to_number("0x10"), 16.0);
        assert_eq!(to_number("1e3"), 1000.0);
        assert!(to_number("abc").is_nan());
        assert!(to_number("inf").is_nan());
        assert!(to_number("1.").is_finite());
        assert!(to_number(".").is_nan());
        assert_eq!(number_string(5.5), "5.5");
        assert_eq!(number_string(1e21), "1e+21");
        assert_eq!(number_string(1e-7), "1e-7");
        assert_eq!(number_string(123.0), "123");
    }

    #[test]
    fn query_strings_read_like_node() {
        let q = parse_query("a=1&a=2&b=x+y&c=%ZZ");
        assert_eq!(q["a"], serde_json::json!(["1", "2"]));
        assert_eq!(q["b"], "x y");
        assert_eq!(q["c"], "%ZZ");
        let qs = parse_qs("a[b]=1&c[]=2&c[]=3");
        assert_eq!(
            Value::Object(qs),
            serde_json::json!({"a": {"b": "1"}, "c": ["2", "3"]})
        );
    }
}
