//! PHP's loose typing, for request bodies the PHP app accepted and its JSON number output.

use serde_json::Value;

/// `is_numeric()` followed by `(float)`, finite values only.
pub fn numeric(value: &Value) -> Option<f64> {
    let n = match value {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => {
            let s = s.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
            // Rust also parses "inf" and "nan", which PHP does not.
            if !s.bytes().all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b)) {
                return None;
            }
            s.parse().ok()?
        }
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// `(int)`: truncates, reads the leading number of a string, anything else is 0 or 1.
pub fn int(value: &Value) -> i64 {
    match value {
        Value::String(s) => {
            let s = s.trim_start();
            if let Some(n) = numeric(&Value::from(s)) {
                return n as i64;
            }
            let digits = s
                .char_indices()
                .take_while(|&(i, c)| c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+')))
                .count();
            s[..digits].parse().unwrap_or(0)
        }
        Value::Number(_) => numeric(value).unwrap_or(0.0) as i64,
        other => boolean(other) as i64,
    }
}

/// `(bool)`.
pub fn boolean(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty() && s != "0",
        Value::Array(a) => !a.is_empty(),
        // A JSON object decodes to a PHP array.
        Value::Object(o) => !o.is_empty(),
    }
}

/// `(string)` for scalars; arrays, objects and null become "".
pub fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(true) => "1".into(),
        _ => String::new(),
    }
}

/// PHP's `trim()`.
pub fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
}

/// The first `max` characters.
pub fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// A JSON number without a fraction when it is whole, as `json_encode` prints it.
pub fn num(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9e15 {
        Value::from(n as i64)
    } else {
        Value::from(n)
    }
}

pub fn round2(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}
