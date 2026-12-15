//! JSON shapes shown to the browser.

use crate::config::Config;
use crate::db::Db;
use crate::loose::{num, round2};
use crate::store::{self, Monitor, Server};
use serde_json::{Map, Value, json};

/// Seconds without a report before a server is shown as offline.
pub const ONLINE_WINDOW: i64 = 45;

const PUBLIC_LIVE: [&str; 7] = ["cpu", "mem", "disk", "load1", "rx_speed", "tx_speed", "uptime"];

/// `private = false` is the public status page: no note, hostname or other host details.
pub fn server(row: &Server, private: bool, now: i64) -> Value {
    let mut live = store::object(row.live.as_deref());
    let mut host = store::object(row.host.as_deref());
    if !private {
        live.retain(|key, _| PUBLIC_LIVE.contains(&key.as_str()));
        host = ["platform", "arch"]
            .iter()
            .map(|&key| (key.to_owned(), host.get(key).cloned().unwrap_or_else(|| json!(""))))
            .collect::<Map<_, _>>();
    }
    let mut view = json!({
        "id": row.id,
        "name": row.name,
        "country_code": row.country_code,
        "online": row.last_seen > 0 && now - row.last_seen <= ONLINE_WINDOW,
        "last_seen": row.last_seen,
        "live": live,
        "host": host,
    });
    if private {
        view["note"] = json!(row.note);
        view["public"] = json!(row.public);
        view["sort"] = json!(row.sort);
    }
    view
}

pub async fn monitor(db: &Db, m: &Monitor, now: i64) -> Result<Value, sqlx::Error> {
    let rows: Vec<(i64, bool, f64)> =
        sqlx::query_as("SELECT ts, ok, latency FROM monitor_results WHERE monitor = ? AND ts >= ? ORDER BY ts")
            .bind(&m.id)
            .bind(now - 86400)
            .fetch_all(db)
            .await?;
    let ok = rows.iter().filter(|r| r.1).count();
    let uptime = (!rows.is_empty()).then(|| num(round2(100.0 * ok as f64 / rows.len() as f64)));
    let recent: Vec<Value> = rows[rows.len().saturating_sub(60)..]
        .iter()
        .map(|&(ts, ok, latency)| json!({"ts": ts, "ok": ok, "latency": num(latency)}))
        .collect();
    let mut view = json!({
        "id": m.id, "name": m.name, "type": m.kind, "target": m.target,
        "interval": m.interval, "timeout": m.timeout, "expect_status": m.expect_status,
        "enabled": m.enabled, "public": m.public,
        "last_run": m.last_run, "last_ok": m.last_ok, "last_latency": num(m.last_latency),
        "fail_streak": m.fail_streak,
        "uptime24": uptime,
        "recent": recent,
    });
    // Optional checks appear only when set, so the usual payload is unchanged.
    if !m.keyword.is_empty() {
        view["keyword"] = json!(m.keyword);
    }
    if m.cert_days > 0 {
        view["cert_days"] = json!(m.cert_days);
    }
    Ok(view)
}

pub async fn servers(db: &Db, private: bool, now: i64) -> Result<Vec<Value>, sqlx::Error> {
    Ok(store::servers(db)
        .await?
        .iter()
        .filter(|row| private || row.public)
        .map(|row| server(row, private, now))
        .collect())
}

/// Public servers, flagged when over an alert limit. The limits themselves stay private.
async fn public_servers(db: &Db, now: i64) -> Result<Vec<Value>, sqlx::Error> {
    let limits = store::alert_settings(db).await?;
    let mut views = servers(db, false, now).await?;
    for view in &mut views {
        let over = view["online"] == true
            && ["cpu", "mem", "disk"].iter().any(|&key| {
                let limit = limits.get(key).and_then(crate::loose::numeric).unwrap_or(0.0);
                let value = view["live"].get(key).and_then(crate::loose::numeric).unwrap_or(0.0);
                limit > 0.0 && value >= limit
            });
        if over {
            view["over_limit"] = json!(true);
        }
    }
    Ok(views)
}

pub async fn settings(db: &Db, config: &Config) -> Result<Value, sqlx::Error> {
    // Secrets are never sent back to the browser.
    let channel = |notify: &Value| {
        let text = |key: &str| notify.get(key).and_then(Value::as_str).unwrap_or("");
        let mask = |key: &str| if text(key).is_empty() { "" } else { "********" };
        json!({"type": text("type"), "url": mask("url"), "token": mask("token"), "chat_id": text("chat_id")})
    };
    let mut body = json!({
        "site_title": store::site_title(db).await?,
        "public_status": crate::loose::boolean(&store::setting(db, "public_status").await?),
        "alerts": store::alert_settings(db).await?,
        "notify": channel(&store::setting(db, "notify").await?),
        "retention_days": config.retention_days,
    });
    if let Value::Array(extra) = store::setting(db, "notify_extra").await?
        && !extra.is_empty()
    {
        body["notify_extra"] = extra.iter().map(channel).collect();
    }
    Ok(body)
}

/// The public status page, `None` while it is turned off.
pub async fn public_status(db: &Db, now: i64) -> Result<Option<Value>, sqlx::Error> {
    if !crate::loose::boolean(&store::setting(db, "public_status").await?) {
        return Ok(None);
    }
    let mut monitors = Vec::new();
    for m in store::monitors(db).await?.iter().filter(|m| m.public && m.enabled) {
        let v = monitor(db, m, now).await?;
        monitors.push(json!({
            "name": v["name"], "ok": v["last_ok"], "latency": v["last_latency"],
            "uptime24": v["uptime24"], "recent": v["recent"], "checked": m.last_run > 0,
        }));
    }
    Ok(Some(json!({
        "title": store::site_title(db).await?,
        "servers": public_servers(db, now).await?,
        "monitors": monitors,
        "time": now,
    })))
}
