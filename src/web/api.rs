//! JSON API under /api/*. Agents authenticate with their token, /api/public is open (when
//! enabled), everything else needs a session and, for writes, the CSRF header.

use super::{Ctx, json, now, read_body};
use crate::auth::Error;
use crate::db::{new_id, random};
use crate::input::{self, Input, ServerChange};
use crate::session::{constant_eq, hex, sha256_hex};
use crate::store::{self, Monitor};
use crate::{auth, history, ingest, loose, notify, totp, views};
use axum::body::Body;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde_json::{Value, json as j};

/// Seconds between stored history samples of one server.
const HISTORY_INTERVAL: i64 = 60;

fn ok(value: Value) -> Result<Response, Error> {
    Ok(json(StatusCode::OK, value))
}

fn error(status: StatusCode, message: &str) -> Result<Response, Error> {
    Ok(json(status, j!({"error": message})))
}

fn not_found() -> Result<Response, Error> {
    error(StatusCode::NOT_FOUND, "Not found")
}

/// A new agent token and the hash stored for it.
fn new_token() -> (String, String) {
    let token = format!("spk_{}", hex(&random::<24>()));
    let hash = sha256_hex(&token);
    (token, hash)
}

fn bearer_token(ctx: &Ctx) -> &str {
    let header = ctx.header("authorization");
    match header.get(..7) {
        Some(scheme) if scheme.eq_ignore_ascii_case("bearer ") => header[7..].trim(),
        _ => ctx.header("x-agent-token").trim(),
    }
}

async fn report(ctx: &Ctx, body: Body) -> Result<Response, Error> {
    let db = &ctx.state.db;
    let token = bearer_token(ctx);
    if token.is_empty() {
        return error(StatusCode::UNAUTHORIZED, "Missing token");
    }
    let Some(server) = store::server_by_token(db, &sha256_hex(token)).await? else {
        return error(StatusCode::UNAUTHORIZED, "Unknown token");
    };
    let body: Value = serde_json::from_slice(&read_body(body).await).unwrap_or(Value::Null);
    let Some(metrics) = body.get("metrics").filter(|m| !m.is_null()) else {
        return error(StatusCode::BAD_REQUEST, "Invalid payload");
    };

    let now = now();
    let metrics = ingest::metrics(metrics);
    let mut live = metrics.clone();
    live.insert("ts".into(), j!(now));
    let host = body
        .get("host")
        .and_then(ingest::host)
        .map(|h| Value::Object(h).to_string());
    let mut last_history = server.last_history;
    if now - last_history >= HISTORY_INTERVAL {
        let value = |key: &str| metrics.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        sqlx::query(
            "INSERT INTO metrics (server, ts, cpu, mem, swap, disk, load1, load5, load15, rx_speed, tx_speed, rx_total, tx_total, uptime, procs) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&server.id)
        .bind(now)
        .bind(value("cpu"))
        .bind(value("mem"))
        .bind(value("swap"))
        .bind(value("disk"))
        .bind(value("load1"))
        .bind(value("load5"))
        .bind(value("load15"))
        .bind(value("rx_speed"))
        .bind(value("tx_speed"))
        .bind(value("rx_total"))
        .bind(value("tx_total"))
        .bind(value("uptime"))
        .bind(value("procs"))
        .execute(db)
        .await?;
        last_history = now;
    }
    sqlx::query("UPDATE servers SET last_seen = ?, live = ?, host = COALESCE(?, host), last_history = ? WHERE id = ?")
        .bind(now)
        .bind(Value::Object(live).to_string())
        .bind(host)
        .bind(last_history)
        .bind(&server.id)
        .execute(db)
        .await?;
    ok(j!({"ok": true}))
}

pub(super) async fn handle(ctx: &Ctx, body: Body) -> Result<Response, Error> {
    let mut segments = ctx.path["/api/".len()..].split('/').filter(|s| !s.is_empty());
    let resource = segments.next().unwrap_or("");
    let id = segments.next();
    let action = segments.next();

    if resource == "agent" && id == Some("report") && ctx.method == Method::POST {
        return report(ctx, body).await;
    }
    if resource == "public" && ctx.method == Method::GET {
        return match ctx.state.public_status().await? {
            Some(status) => ok(status),
            None => not_found(),
        };
    }

    let Some(session) = &ctx.session else {
        return error(StatusCode::UNAUTHORIZED, "Unauthorized");
    };
    let write = ctx.method != Method::GET;
    if write && !constant_eq(ctx.header("x-csrf-token"), &session.csrf) {
        return error(StatusCode::FORBIDDEN, "Invalid CSRF token");
    }
    if !write && resource == "session" {
        return ok(j!({"csrf": session.csrf, "version": crate::VERSION}));
    }
    let input: Input = if write {
        serde_json::from_slice(&read_body(body).await).unwrap_or_default()
    } else {
        Input::new()
    };
    let response = route(ctx, resource, id, action, &input).await;
    if write {
        // Servers, monitors or settings may have changed what is public.
        ctx.state.clear_public_status().await;
    }
    response
}

async fn route(
    ctx: &Ctx,
    resource: &str,
    id: Option<&str>,
    action: Option<&str>,
    input: &Input,
) -> Result<Response, Error> {
    let (db, config) = (&ctx.state.db, &ctx.state.config);
    let method = ctx.method.as_str();
    let range = ctx.param("range");
    match (method, resource, id) {
        ("GET", "servers", Some(id)) if action == Some("history") => {
            ok(history::server(db, id, range.as_deref(), now()).await?)
        }
        ("GET", "servers", Some(id)) => match store::server(db, id).await? {
            Some(row) => ok(views::server(&row, true, now())),
            None => not_found(),
        },
        ("GET", "servers", None) => ok(j!({"servers": views::servers(db, true, now()).await?, "time": now()})),
        ("POST", "servers", Some(id)) if action == Some("token") => {
            let (token, hash) = new_token();
            let done = sqlx::query("UPDATE servers SET token_hash = ? WHERE id = ?")
                .bind(hash)
                .bind(id)
                .execute(db)
                .await?;
            if done.rows_affected() == 0 {
                return not_found();
            }
            ok(j!({"id": id, "token": token}))
        }
        ("POST", "servers", None) => match input::server(input, true) {
            Err(message) => error(StatusCode::BAD_REQUEST, message),
            Ok(change) => {
                let (token, hash) = new_token();
                let id = new_id();
                sqlx::query("INSERT INTO servers (id, name, token_hash) VALUES (?, ?, ?)")
                    .bind(&id)
                    .bind(change.name.as_deref())
                    .bind(hash)
                    .execute(db)
                    .await?;
                update_server(ctx, &id, &change).await?;
                Ok(json(StatusCode::CREATED, j!({"id": id, "token": token})))
            }
        },
        ("PATCH", "servers", Some(id)) => {
            if store::server(db, id).await?.is_none() {
                return not_found();
            }
            match input::server(input, false) {
                Err(message) => error(StatusCode::BAD_REQUEST, message),
                Ok(change) => {
                    update_server(ctx, id, &change).await?;
                    ok(j!({"ok": true}))
                }
            }
        }
        ("DELETE", "servers", Some(id)) => delete(ctx, "DELETE FROM servers WHERE id = ?", id).await,

        ("GET", "monitors", Some(id)) if action == Some("results") => {
            let from = now() - history::range_seconds(range.as_deref());
            let mut rows: Vec<(i64, bool, f64, i64, String)> = sqlx::query_as(
                "SELECT ts, ok, latency, status, error FROM monitor_results WHERE monitor = ? AND ts >= ? ORDER BY ts DESC LIMIT 500",
            )
            .bind(id)
            .bind(from)
            .fetch_all(db)
            .await?;
            rows.reverse();
            let results: Vec<Value> = rows
                .into_iter()
                .map(|(ts, ok, latency, status, error)| j!({"ts": ts, "ok": ok, "latency": loose::num(latency), "status": status, "error": error}))
                .collect();
            ok(j!({"results": results}))
        }
        ("GET", "monitors", _) => {
            let mut views = Vec::new();
            for monitor in store::monitors(db).await? {
                views.push(views::monitor(db, &monitor, now()).await?);
            }
            ok(j!({"monitors": views}))
        }
        ("POST", "monitors", None) => match input::monitor(input, None) {
            Err(message) => error(StatusCode::BAD_REQUEST, message),
            Ok(monitor) => {
                let id = new_id();
                sqlx::query("INSERT INTO monitors (id, name, type, target) VALUES (?, ?, ?, ?)")
                    .bind(&id)
                    .bind(&monitor.name)
                    .bind(&monitor.kind)
                    .bind(&monitor.target)
                    .execute(db)
                    .await?;
                update_monitor(ctx, &id, &monitor).await?;
                Ok(json(StatusCode::CREATED, j!({"id": id})))
            }
        },
        ("PATCH", "monitors", Some(id)) => {
            let Some(current) = store::monitor(db, id).await? else {
                return not_found();
            };
            match input::monitor(input, Some(&current)) {
                Err(message) => error(StatusCode::BAD_REQUEST, message),
                Ok(monitor) => {
                    update_monitor(ctx, id, &monitor).await?;
                    ok(j!({"ok": true}))
                }
            }
        }
        ("DELETE", "monitors", Some(id)) => delete(ctx, "DELETE FROM monitors WHERE id = ?", id).await,

        ("GET", "settings", None) => ok(views::settings(db, config).await?),
        ("PUT" | "PATCH", "settings", _) => match save_settings(ctx, input).await? {
            Some(message) => error(StatusCode::BAD_REQUEST, message),
            None => ok(views::settings(db, config).await?),
        },
        ("POST", "settings", Some("test")) => {
            let sent = notify::send(
                db,
                &ctx.state.http,
                "Suar test",
                "If you can read this, notifications work.",
            )
            .await;
            let status = if sent { StatusCode::OK } else { StatusCode::BAD_GATEWAY };
            Ok(json(status, j!({"sent": sent})))
        }

        ("GET", "settings", Some("totp")) => ok(j!({"enabled": auth::totp_enabled(db).await?})),
        ("POST", "settings", Some("totp")) => two_factor(ctx, action, input).await,

        ("GET", "alerts", _) => {
            let rows: Vec<(String, String, String, String, String, i64, bool)> = sqlx::query_as(
                "SELECT id, kind, ref, subject, message, ts, resolved FROM alert_events ORDER BY ts DESC, rowid DESC LIMIT 50",
            )
            .fetch_all(db)
            .await?;
            let alerts: Vec<Value> = rows
                .into_iter()
                .map(|(id, kind, reference, subject, message, ts, resolved)| {
                    j!({"id": id, "kind": kind, "ref": reference, "subject": subject, "message": message, "ts": ts, "resolved": resolved})
                })
                .collect();
            let (pending,): (i64,) = sqlx::query_as("SELECT count(*) FROM outbox").fetch_one(db).await?;
            let failed: Option<(String,)> =
                sqlx::query_as("SELECT error FROM outbox WHERE error <> '' ORDER BY id LIMIT 1")
                    .fetch_optional(db)
                    .await?;
            let mut body = j!({"alerts": alerts});
            // Only present while something is waiting, so the usual payload is unchanged.
            if pending > 0 {
                let error = failed.map(|(e,)| e).unwrap_or_default();
                body["delivery"] = j!({"pending": pending, "error": error});
            }
            ok(body)
        }
        _ => not_found(),
    }
}

async fn two_factor(ctx: &Ctx, action: Option<&str>, input: &Input) -> Result<Response, Error> {
    let db = &ctx.state.db;
    let field = |key: &str| input.get(key).map(loose::text).unwrap_or_default();
    if action == Some("start") {
        // Nothing is stored until a code from the app proves the secret arrived.
        let secret = totp::new_secret();
        let uri = format!("otpauth://totp/Suar?secret={secret}&issuer=Suar");
        return ok(j!({"secret": secret, "uri": uri}));
    }
    if !matches!(action, Some("enable" | "disable")) {
        return not_found();
    }
    let _one_at_a_time = ctx.state.login_lock.lock().await;
    if !auth::check_password(db, &field("password")).await? {
        return error(StatusCode::BAD_REQUEST, "Wrong password");
    }
    let (secret, step) = if action == Some("enable") {
        let secret = field("secret");
        let Some(step) = totp::verify(&secret, &field("code"), now(), 0) else {
            return error(
                StatusCode::BAD_REQUEST,
                "That code does not match. Check the clock on your phone.",
            );
        };
        (secret, step)
    } else {
        (String::new(), 0)
    };
    sqlx::query("UPDATE admin SET totp_secret = ?, totp_step = ?")
        .bind(secret)
        .bind(step)
        .execute(db)
        .await?;
    ok(j!({"enabled": action == Some("enable")}))
}

async fn delete(ctx: &Ctx, sql: &'static str, id: &str) -> Result<Response, Error> {
    let done = sqlx::query(sql).bind(id).execute(&ctx.state.db).await?;
    if done.rows_affected() == 0 {
        return not_found();
    }
    ok(j!({"ok": true}))
}

async fn update_server(ctx: &Ctx, id: &str, change: &ServerChange) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE servers SET name = COALESCE(?, name), country_code = COALESCE(?, country_code), \
         note = COALESCE(?, note), public = COALESCE(?, public), sort = COALESCE(?, sort) WHERE id = ?",
    )
    .bind(change.name.as_deref())
    .bind(change.country_code.as_deref())
    .bind(change.note.as_deref())
    .bind(change.public)
    .bind(change.sort)
    .bind(id)
    .execute(&ctx.state.db)
    .await?;
    Ok(())
}

async fn update_monitor(ctx: &Ctx, id: &str, m: &Monitor) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE monitors SET name = ?, type = ?, target = ?, interval = ?, timeout = ?, expect_status = ?, enabled = ?, public = ?, keyword = ?, cert_days = ? WHERE id = ?",
    )
    .bind(&m.name)
    .bind(&m.kind)
    .bind(&m.target)
    .bind(m.interval)
    .bind(m.timeout)
    .bind(m.expect_status)
    .bind(m.enabled)
    .bind(m.public)
    .bind(&m.keyword)
    .bind(m.cert_days)
    .bind(id)
    .execute(&ctx.state.db)
    .await?;
    Ok(())
}

/// Returns the validation message, if any. Valid parts before an invalid one are still saved.
async fn save_settings(ctx: &Ctx, input: &Input) -> Result<Option<&'static str>, Error> {
    let db = &ctx.state.db;
    let set = |key: &str| input.get(key).filter(|v| !v.is_null());
    if let Some(value) = set("site_title") {
        let title = loose::clip(loose::trim(&loose::text(value)), 80);
        let title = if title.is_empty() {
            "Server Status".to_owned()
        } else {
            title
        };
        store::set_setting(db, "site_title", &j!(title)).await?;
    }
    if let Some(value) = set("public_status") {
        store::set_setting(db, "public_status", &j!(loose::boolean(value))).await?;
    }
    if let Some(Value::Object(alerts)) = set("alerts") {
        let merged = input::alerts(alerts, store::alert_settings(db).await?);
        store::set_setting(db, "alerts", &Value::Object(merged)).await?;
    }
    if let Some(Value::Object(channel)) = set("notify") {
        match input::notify(channel, &store::setting(db, "notify").await?) {
            Ok(value) => store::set_setting(db, "notify", &value).await?,
            Err(message) => return Ok(Some(message)),
        }
    }
    if let Some(Value::Array(list)) = set("notify_extra") {
        match input::notify_extra(list, &store::setting(db, "notify_extra").await?) {
            Ok(value) => store::set_setting(db, "notify_extra", &value).await?,
            Err(message) => return Ok(Some(message)),
        }
    }
    Ok(None)
}
