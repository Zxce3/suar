//! Discord, Telegram and generic webhook notifications.

use crate::db::Db;
use crate::store;
use serde_json::{Value, json};
use std::collections::HashSet;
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

/// Messages older than this are dropped: by then the news is stale.
const GIVE_UP_AFTER: i64 = 86400;

/// The configured channels. An outbox row refers to one by its position here.
async fn channels(db: &Db) -> Result<Vec<Value>, sqlx::Error> {
    let mut channels = vec![store::setting(db, "notify").await?];
    if let Value::Array(extra) = store::setting(db, "notify_extra").await? {
        channels.extend(extra);
    }
    Ok(channels)
}

/// Posts one message to one channel. The error never holds the URL, which is a secret.
async fn post(client: &reqwest::Client, url: String, body: Value) -> Result<(), String> {
    match client
        .post(url)
        .header("content-type", "application/json")
        .body(body.to_string())
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => Ok(()),
        Ok(response) => Err(format!("HTTP {}", response.status())),
        Err(e) => Err(e.without_url().to_string()),
    }
}

/// Sends at once, without retries. Returns whether every channel accepted the message.
pub async fn send(db: &Db, client: &reqwest::Client, title: &str, text: &str) -> bool {
    let channels = match channels(db).await {
        Ok(channels) => channels,
        Err(e) => {
            eprintln!("cannot read notification settings: {e}");
            return false;
        }
    };
    let (mut configured, mut all) = (false, true);
    for (url, body) in channels.iter().filter_map(|c| request(c, title, text)) {
        configured = true;
        if let Err(e) = post(client, url, body).await {
            eprintln!("notification failed: {e}");
            all = false;
        }
    }
    configured && all
}

/// Queues a message for every configured channel.
pub async fn enqueue(db: &Db, title: &str, text: &str, now: i64) -> Result<(), sqlx::Error> {
    for (position, channel) in channels(db).await?.iter().enumerate() {
        if request(channel, title, text).is_none() {
            continue;
        }
        sqlx::query("INSERT INTO outbox (channel, title, body, created) VALUES (?, ?, ?, ?)")
            .bind(position as i64)
            .bind(title)
            .bind(text)
            .bind(now)
            .execute(db)
            .await?;
    }
    Ok(())
}

/// Delivers what is due, oldest first. A channel that is failing or backing off keeps its later
/// messages waiting, so a recovery never arrives before its alert.
pub async fn deliver(db: &Db, client: &reqwest::Client, now: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM outbox WHERE created < ?")
        .bind(now - GIVE_UP_AFTER)
        .execute(db)
        .await?;
    let rows: Vec<(i64, i64, String, String, i64, i64)> =
        sqlx::query_as("SELECT id, channel, title, body, attempts, next_try FROM outbox ORDER BY id")
            .fetch_all(db)
            .await?;
    let channels = channels(db).await?;
    let mut blocked = HashSet::new();
    for (id, position, title, text, attempts, next_try) in rows {
        if blocked.contains(&position) {
            continue;
        }
        if next_try > now {
            blocked.insert(position);
            continue;
        }
        let target = usize::try_from(position)
            .ok()
            .and_then(|i| channels.get(i))
            .and_then(|c| request(c, &title, &text));
        // The channel was removed since the message was queued.
        let outcome = match target {
            Some((url, body)) => post(client, url, body).await,
            None => Ok(()),
        };
        match outcome {
            Ok(()) => {
                sqlx::query("DELETE FROM outbox WHERE id = ?")
                    .bind(id)
                    .execute(db)
                    .await?;
            }
            Err(error) => {
                eprintln!("notification failed, will retry: {error}");
                blocked.insert(position);
                let wait = (30 << attempts.min(7)).min(3600);
                sqlx::query("UPDATE outbox SET attempts = attempts + 1, next_try = ?, error = ? WHERE id = ?")
                    .bind(now + wait)
                    .bind(error)
                    .bind(id)
                    .execute(db)
                    .await?;
            }
        }
    }
    Ok(())
}
