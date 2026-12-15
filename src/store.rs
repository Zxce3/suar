//! Queries for servers, monitors, settings and alert events.

use crate::db::Db;
use crate::loose;
use serde_json::{Map, Value};

type Result<T> = std::result::Result<T, sqlx::Error>;

#[derive(sqlx::FromRow)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub country_code: String,
    pub note: String,
    pub public: bool,
    pub sort: i64,
    pub last_seen: i64,
    pub last_history: i64,
    pub host: Option<String>,
    pub live: Option<String>,
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct Monitor {
    pub id: String,
    pub name: String,
    #[sqlx(rename = "type")]
    pub kind: String,
    pub target: String,
    pub interval: i64,
    pub timeout: i64,
    pub expect_status: i64,
    pub keyword: String,
    pub cert_days: i64,
    pub enabled: bool,
    pub public: bool,
    pub last_run: i64,
    pub last_ok: bool,
    pub last_latency: f64,
    pub fail_streak: i64,
}

/// Decodes a stored JSON object, empty when absent.
pub fn object(text: Option<&str>) -> Map<String, Value> {
    text.and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default()
}

pub async fn servers(db: &Db) -> Result<Vec<Server>> {
    sqlx::query_as("SELECT * FROM servers ORDER BY sort, name")
        .fetch_all(db)
        .await
}

pub async fn server(db: &Db, id: &str) -> Result<Option<Server>> {
    sqlx::query_as("SELECT * FROM servers WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn server_by_token(db: &Db, token_hash: &str) -> Result<Option<Server>> {
    sqlx::query_as("SELECT * FROM servers WHERE token_hash = ?")
        .bind(token_hash)
        .fetch_optional(db)
        .await
}

pub async fn monitors(db: &Db) -> Result<Vec<Monitor>> {
    sqlx::query_as("SELECT * FROM monitors ORDER BY name")
        .fetch_all(db)
        .await
}

pub async fn monitor(db: &Db, id: &str) -> Result<Option<Monitor>> {
    sqlx::query_as("SELECT * FROM monitors WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn setting(db: &Db, key: &str) -> Result<Value> {
    let row: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(db)
        .await?;
    Ok(row
        .and_then(|(v,)| serde_json::from_str(&v).ok())
        .unwrap_or(Value::Null))
}

pub async fn set_setting(db: &Db, key: &str, value: &Value) -> Result<()> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value.to_string())
    .execute(db)
    .await?;
    Ok(())
}

pub async fn site_title(db: &Db) -> Result<String> {
    Ok(setting(db, "site_title")
        .await?
        .as_str()
        .unwrap_or("Server Status")
        .to_owned())
}

/// Alert thresholds with their allowed ranges.
pub const ALERT_LIMITS: [(&str, f64, f64, f64); 6] = [
    // key, default, min, max
    ("offline_after", 60.0, 15.0, 86400.0),
    ("cpu", 90.0, 0.0, 100.0),
    ("mem", 90.0, 0.0, 100.0),
    ("disk", 90.0, 0.0, 100.0),
    ("sustain", 120.0, 0.0, 3600.0),
    ("monitor_fails", 3.0, 1.0, 100.0),
];

/// The stored thresholds over the defaults.
pub async fn alert_settings(db: &Db) -> Result<Map<String, Value>> {
    let stored = setting(db, "alerts").await?;
    Ok(ALERT_LIMITS
        .iter()
        .map(|&(key, default, _, _)| {
            let value = stored.get(key).and_then(loose::numeric).unwrap_or(default);
            (key.to_owned(), loose::num(value))
        })
        .collect())
}
