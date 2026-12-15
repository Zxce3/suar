//! Validation of what the admin submits. Errors are shown to the user as is.

use crate::loose::{boolean, clip, int, numeric, text, trim};
use crate::store::{ALERT_LIMITS, Monitor};
use serde_json::{Map, Value, json};

pub type Input = Map<String, Value>;

/// The fields of a server that a request wants to set.
#[derive(Debug, Default)]
pub struct ServerChange {
    pub name: Option<String>,
    pub country_code: Option<String>,
    pub note: Option<String>,
    pub public: Option<bool>,
    pub sort: Option<i64>,
}

fn name(value: Option<&Value>) -> Result<String, &'static str> {
    let name = value.map(text).unwrap_or_default();
    let name = trim(&name);
    if name.is_empty() || name.chars().count() > 64 {
        return Err("Name is required (max 64 characters)");
    }
    Ok(name.to_owned())
}

pub fn server(input: &Input, creating: bool) -> Result<ServerChange, &'static str> {
    let mut change = ServerChange::default();
    if creating || input.contains_key("name") {
        change.name = Some(name(input.get("name"))?);
    }
    if let Some(value) = input.get("country_code") {
        let code = trim(&text(value)).to_ascii_uppercase();
        if !code.is_empty() && !(code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase())) {
            return Err("Country code must be two letters, e.g. DE");
        }
        change.country_code = Some(code);
    }
    change.note = input.get("note").map(|v| clip(trim(&text(v)), 200));
    change.public = input.get("public").map(boolean);
    change.sort = input.get("sort").map(int);
    Ok(change)
}

/// Whether `target` is something the monitor type can check.
pub fn valid_target(kind: &str, target: &str) -> bool {
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    match kind {
        "http" => {
            let lower = target.to_ascii_lowercase();
            let rest = lower.strip_prefix("http://").or_else(|| lower.strip_prefix("https://"));
            rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/'))
                && target.bytes().all(|b| b.is_ascii_graphic())
                && reqwest::Url::parse(target).is_ok()
        }
        "tcp" => target.rsplit_once(':').is_some_and(|(host, port)| {
            plain(host) && (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit())
        }),
        // A leading dash would be read as a ping option.
        "ping" => plain(target) && !target.starts_with('-'),
        _ => false,
    }
}

/// The complete monitor that results from applying `input` to `current`.
pub fn monitor(input: &Input, current: Option<&Monitor>) -> Result<Monitor, &'static str> {
    let mut merged = match current {
        Some(m) => match json!({
            "name": m.name, "type": m.kind, "target": m.target, "interval": m.interval, "timeout": m.timeout,
            "expect_status": m.expect_status, "enabled": m.enabled, "public": m.public,
            "keyword": m.keyword, "cert_days": m.cert_days,
        }) {
            Value::Object(map) => map,
            _ => Map::new(),
        },
        None => Map::new(),
    };
    merged.extend(input.clone());
    let get = |key: &str| merged.get(key).filter(|v| !v.is_null());

    let name = name(get("name"))?;
    let kind = get("type").map(text).unwrap_or_default();
    let target = trim(&get("target").map(text).unwrap_or_default()).to_owned();
    if !["http", "tcp", "ping"].contains(&kind.as_str()) {
        return Err("Type must be http, tcp or ping");
    }
    if !valid_target(&kind, &target) {
        return Err(match kind.as_str() {
            "http" => "Target must be an http(s) URL",
            "tcp" => "Target must be host:port",
            _ => "Target must be a hostname or IP",
        });
    }
    let bounded = |key: &str, default: i64, min: i64, max: i64| get(key).map_or(default, int).clamp(min, max);
    Ok(Monitor {
        id: current.map_or_else(String::new, |m| m.id.clone()),
        name,
        kind,
        target,
        interval: bounded("interval", 60, 10, 86400),
        timeout: bounded("timeout", 10, 1, 60),
        expect_status: bounded("expect_status", 0, 0, 599),
        keyword: crate::loose::clip(&get("keyword").map(text).unwrap_or_default(), 200),
        cert_days: bounded("cert_days", 0, 0, 365),
        enabled: get("enabled").is_none_or(boolean),
        public: get("public").is_some_and(boolean),
        last_run: 0,
        last_ok: false,
        last_latency: 0.0,
        fail_streak: 0,
    })
}

/// Applies submitted thresholds to the current ones, each clamped to its range.
pub fn alerts(input: &Input, mut current: Map<String, Value>) -> Map<String, Value> {
    for (key, _, min, max) in ALERT_LIMITS {
        if let Some(value) = input.get(key).and_then(numeric) {
            current.insert(key.to_owned(), crate::loose::num(value.clamp(min, max)));
        }
    }
    current
}

/// Channels besides the first one, at most four. Masked secrets keep the value at that position.
pub fn notify_extra(list: &[Value], old: &Value) -> Result<Value, &'static str> {
    if list.len() > 4 {
        return Err("At most five notification channels");
    }
    let mut channels = Vec::new();
    for (position, item) in list.iter().enumerate() {
        let input = item.as_object().ok_or("Unknown notification type")?;
        channels.push(notify(input, &old[position])?);
    }
    Ok(Value::Array(channels))
}

/// The notification channel to store. A masked secret keeps the old one.
pub fn notify(input: &Input, old: &Value) -> Result<Value, &'static str> {
    let kind = input.get("type").map(text).unwrap_or_default();
    if !["", "webhook", "discord", "telegram"].contains(&kind.as_str()) {
        return Err("Unknown notification type");
    }
    let keep = |key: &str| {
        let value = input.get(key).map(text).unwrap_or_default();
        if value == "********" {
            old.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
        } else {
            trim(&value).to_owned()
        }
    };
    let url = keep("url");
    let lower = url.to_ascii_lowercase();
    if !url.is_empty() && !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err("The notification URL must start with http:// or https://");
    }
    let chat_id = input.get("chat_id").map(text).unwrap_or_default();
    Ok(json!({"type": kind, "url": url, "token": keep("token"), "chat_id": trim(&chat_id)}))
}
