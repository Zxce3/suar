//! Discord, Telegram and generic webhook notifications.

use crate::db::Db;
use crate::store;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// The current time as PHP's `date('c')` prints it in UTC.
pub fn timestamp() -> String {
    let now = OffsetDateTime::now_utc();
    let now = now.replace_nanosecond(0).unwrap_or(now);
    now.format(&Rfc3339).unwrap_or_default().replace('Z', "+00:00")
}

/// Where to post and what, `None` when no channel is configured.
fn request(channel: &Value, title: &str, text: &str) -> Option<(String, Value)> {
    let get = |key: &str| channel.get(key).and_then(Value::as_str).filter(|v| !v.is_empty());
    let message = format!("{title}\n{text}");
    match get("type")? {
        "discord" => Some((get("url")?.to_owned(), json!({"content": message}))),
        "telegram" => {
            let token: String = form_urlencoded::byte_serialize(get("token")?.as_bytes()).collect();
            Some((
                format!("https://api.telegram.org/bot{token}/sendMessage"),
                json!({"chat_id": get("chat_id")?, "text": message}),
            ))
        }
        "webhook" => Some((
            get("url")?.to_owned(),
            json!({"title": title, "text": text, "message": message, "time": timestamp()}),
        )),
        _ => None,
    }
}

/// Returns whether the channel accepted the message.
pub async fn send(db: &Db, client: &reqwest::Client, title: &str, text: &str) -> bool {
    let channel = match store::setting(db, "notify").await {
        Ok(channel) => channel,
        Err(e) => {
            eprintln!("cannot read notification settings: {e}");
            return false;
        }
    };
    let Some((url, body)) = request(&channel, title, text) else {
        return false;
    };
    match client
        .post(url)
        .header("content-type", "application/json")
        .body(body.to_string())
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => true,
        Ok(response) => {
            eprintln!("notification refused: HTTP {}", response.status());
            false
        }
        Err(e) => {
            // The URL holds a secret.
            eprintln!("notification failed: {}", e.without_url());
            false
        }
    }
}
