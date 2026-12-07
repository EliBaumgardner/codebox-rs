//! JavaScript's own text conversions, which TreeJev's results depend on: how a number prints, how
//! `toFixed` rounds, what `String(x)` gives, how `JSON.stringify` writes a state and how `split(/\s+/)`
//! splits, so the port scores and reports exactly as TreeJev does.

use serde_json::Value;

use super::model::State;

pub fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_string();
    }
    if x.is_infinite() {
        return if x.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if x == 0.0 {
        return "0".to_string();
    }
    let exp_str = format!("{x:e}");
    if let Some((_, exp_part)) = exp_str.split_once('e')
        && let Ok(exp) = exp_part.parse::<i32>()
    {
        if exp <= -7 {
            return exp_str;
        }
        if exp >= 21 {
            return exp_str.replacen('e', "e+", 1);
        }
    }
    format!("{x}")
}

pub fn to_fixed(x: f64, digits: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return number_to_string(x);
    }
    if x == 0.0 {
        return if digits == 0 {
            "0".to_string()
        } else {
            format!("0.{}", "0".repeat(digits))
        };
    }
    let neg = x < 0.0;
    let prec = if digits < 70 { 70 } else { digits + 20 };
    let exact = format!("{:.prec$}", x.abs(), prec = prec);
    let (int_part, frac_part) = exact.split_once('.').unwrap_or((&exact, ""));
    let frac_bytes = frac_part.as_bytes();
    let round_up = frac_bytes.get(digits).is_some_and(|&b| b >= b'5');

    let mut all = Vec::with_capacity(int_part.len() + digits + 1);
    all.extend_from_slice(int_part.as_bytes());
    all.extend_from_slice(&frac_bytes[..digits]);

    if round_up {
        let mut carry = true;
        for d in all.iter_mut().rev() {
            if *d == b'9' {
                *d = b'0';
            } else {
                *d += 1;
                carry = false;
                break;
            }
        }
        if carry {
            all.insert(0, b'1');
        }
    }

    let split = all.len() - digits;
    let int_str = std::str::from_utf8(&all[..split]).unwrap();
    let sign = if neg { "-" } else { "" };
    if digits == 0 {
        format!("{sign}{int_str}")
    } else {
        let frac_str = std::str::from_utf8(&all[split..]).unwrap();
        format!("{sign}{int_str}.{frac_str}")
    }
}

pub fn string_of(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.as_f64().map(number_to_string).unwrap_or_default(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| string_of(Some(item)))
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn push_json_value(value: &Value, out: &mut String) {
    match value {
        Value::Number(n) => {
            if !n.is_i64()
                && !n.is_u64()
                && let Some(f) = n.as_f64()
                && f.is_finite()
            {
                out.push_str(&number_to_string(f));
            } else {
                out.push_str(&serde_json::to_string(value).unwrap_or_else(|_| "null".to_string()));
            }
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_json_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap());
                out.push(':');
                push_json_value(v, out);
            }
            out.push('}');
        }
        _ => out.push_str(&serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())),
    }
}

pub fn stringify_state(state: &State) -> String {
    let mut out = String::from("{");
    for (i, (key, value)) in state.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&serde_json::to_string(key).unwrap());
        out.push(':');
        push_json_value(value, &mut out);
    }
    out.push('}');
    out
}

pub fn split_whitespace(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_ws = false;
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if !in_ws {
                parts.push(text[start..idx].to_string());
                in_ws = true;
            }
        } else if in_ws {
            start = idx;
            in_ws = false;
        }
    }
    if in_ws {
        parts.push(String::new());
    } else {
        parts.push(text[start..].to_string());
    }
    parts
}

pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_key_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-'
}

fn skip_ws(s: &str, mut pos: usize) -> usize {
    while let Some(ch) = s[pos..].chars().next() {
        if ch.is_whitespace() {
            pos += ch.len_utf8();
        } else {
            break;
        }
    }
    pos
}

fn format_template_value(val: &Value) -> String {
    match val {
        Value::Array(_) | Value::Object(_) => serde_json::to_string(val).unwrap_or_default(),
        _ => string_of(Some(val)),
    }
}

fn scan_key_end(bytes: &[u8], start: usize) -> usize {
    let mut pos = start;
    while pos < bytes.len() && is_key_byte(bytes[pos]) {
        pos += 1;
    }
    pos
}

fn match_token(template: &str, pos: usize) -> Option<(&str, usize)> {
    let bytes = template.as_bytes();
    if bytes[pos..].starts_with(b"{{") {
        let key_start = skip_ws(template, pos + 2);
        let key_end = scan_key_end(bytes, key_start);
        if key_end > key_start {
            let close = skip_ws(template, key_end);
            if bytes[close..].starts_with(b"}}") {
                return Some((&template[key_start..key_end], close + 2));
            }
        }
    } else if bytes[pos..].starts_with(b"${") {
        let key_start = pos + 2;
        let key_end = scan_key_end(bytes, key_start);
        if key_end > key_start && bytes.get(key_end) == Some(&b'}') {
            return Some((&template[key_start..key_end], key_end + 1));
        }
    }
    None
}

pub fn interpolate(template: &str, state: &State) -> String {
    let mut out = String::with_capacity(template.len());
    let mut i = 0;
    while i < template.len() {
        if let Some((key, end)) = match_token(template, i) {
            match state.get(key) {
                Some(val) if !val.is_null() => out.push_str(&format_template_value(val)),
                _ => out.push_str(&template[i..end]),
            }
            i = end;
            continue;
        }
        let ch = template[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
