//! Ports of tests/unit/{alerts,monitors,prune}.php and the alert flow of tests/e2e.sh.
mod common;
use axum::Router;
use axum::routing::{get, post};
use common::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use suar::worker;

type Hooks = Arc<Mutex<Vec<Value>>>;

/// A local server: /hook records notifications, /slow takes a second, /hang never answers.
async fn sink() -> (String, Hooks) {
    let hooks = Hooks::default();
    let seen = hooks.clone();
    let router = Router::new()
        .route(
            "/hook",
            post(move |body: String| async move { seen.lock().unwrap().push(serde_json::from_str(&body).unwrap()) }),
        )
        .route(
            "/slow",
            get(|| async { tokio::time::sleep(Duration::from_secs(1)).await }),
        )
        .route("/words", get(|| async { "service is healthy" }))
        .route("/teapot", get(|| async { axum::http::StatusCode::IM_A_TEAPOT }))
        .route("/hop", get(|| async { axum::response::Redirect::temporary("/slow") }))
        .route("/loop", get(|| async { axum::response::Redirect::temporary("/loop") }))
        .route("/hang", post(|| async { std::future::pending::<()>().await }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (url, hooks)
}

async fn exec(app: &TestApp, sql: &'static str) {
    sqlx::query(sql).execute(&app.state.db).await.unwrap();
}

async fn count(app: &TestApp, sql: &'static str) -> i64 {
    sqlx::query_as::<_, (i64,)>(sql)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
        .0
}

async fn server(app: &TestApp, id: &str, name: &str, seen: i64, live: Value) {
    sqlx::query("INSERT INTO servers (id, name, token_hash, last_seen, live) VALUES (?, ?, ?, ?, ?)")
        .bind(id)
        .bind(name)
        .bind(id)
        .bind(seen)
        .bind(live.to_string())
        .execute(&app.state.db)
        .await
        .unwrap();
}

#[allow(clippy::too_many_arguments)]
async fn monitor(
    app: &TestApp,
    id: &str,
    kind: &str,
    target: &str,
    interval: i64,
    timeout: i64,
    last_run: i64,
    fails: i64,
) {
    sqlx::query("INSERT INTO monitors (id, name, type, target, interval, timeout, last_run, fail_streak) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(id).bind(id).bind(kind).bind(target).bind(interval).bind(timeout).bind(last_run).bind(fails)
        .execute(&app.state.db).await.unwrap();
}

const OPEN: &str = "SELECT count(*) FROM alert_events WHERE resolved = 0";

async fn evaluate(app: &TestApp, breach: &mut HashMap<String, i64>, now: i64) {
    worker::evaluate_alerts(&app.state.db, &app.state.http, breach, now)
        .await
        .unwrap();
}

async fn webhook(app: &TestApp, url: &str) {
    sqlx::query("INSERT INTO settings (key, value) VALUES ('notify', ?)")
        .bind(json!({"type": "webhook", "url": url}).to_string())
        .execute(&app.state.db)
        .await
        .unwrap();
}

#[tokio::test]
async fn alerts_are_keyed_by_record_id() {
    let app = TestApp::new(&[]).await;
    let now = 1_000_000;
    let mut breach = HashMap::new();
    server(&app, "srva", "web", now - 600, json!({})).await;
    server(&app, "srvb", "web", now - 600, json!({})).await;
    server(&app, "never", "new", 0, json!({})).await;
    evaluate(&app, &mut breach, now).await;
    evaluate(&app, &mut breach, now + 10).await;
    assert_eq!(count(&app, OPEN).await, 2, "same name, two alerts, not duplicated");

    exec(&app, "UPDATE servers SET name = 'renamed' WHERE id = 'srva'").await;
    evaluate(&app, &mut breach, now + 20).await;
    assert_eq!(count(&app, OPEN).await, 2, "a rename raises nothing");
    exec(&app, "UPDATE servers SET last_seen = 1000030 WHERE id = 'srva'").await;
    evaluate(&app, &mut breach, now + 30).await;
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM alert_events WHERE resolved = 1 AND ref = 'srva'"
        )
        .await,
        1
    );
    assert_eq!(count(&app, OPEN).await, 1);
}

#[tokio::test]
async fn load_alerts_need_to_be_sustained_except_disk() {
    let app = TestApp::new(&[]).await;
    let (url, hooks) = sink().await;
    webhook(&app, &format!("{url}/hook")).await;
    let now = 1_000_000;
    let mut breach = HashMap::new();
    server(&app, "s1", "box", now, json!({"cpu": 95.25, "mem": 10, "disk": 90})).await;
    evaluate(&app, &mut breach, now).await;
    assert_eq!(count(&app, OPEN).await, 1, "disk is immediate, cpu is not");
    exec(&app, "UPDATE servers SET last_seen = 1000120").await;
    evaluate(&app, &mut breach, now + 119).await;
    assert_eq!(count(&app, OPEN).await, 1);
    evaluate(&app, &mut breach, now + 120).await;
    assert_eq!(count(&app, OPEN).await, 2);
    exec(&app, r#"UPDATE servers SET live = '{"cpu": 5, "disk": 90}'"#).await;
    evaluate(&app, &mut breach, now + 121).await;
    assert_eq!(count(&app, OPEN).await, 1);
    let messages: Vec<String> = hooks
        .lock()
        .unwrap()
        .iter()
        .map(|h| h["message"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        messages,
        [
            "[ALERT] box Disk\nbox Disk is at 90.0% (limit 90%)",
            "[ALERT] box CPU\nbox CPU is at 95.2% (limit 90%)",
            "[OK] box CPU\nbox CPU is back to normal (5%)",
        ]
    );
    let first = hooks.lock().unwrap()[0].clone();
    assert_eq!(first["title"], "[ALERT] box Disk");
    assert!(first["time"].as_str().unwrap().ends_with("+00:00"));

    sqlx::query("INSERT INTO settings (key, value) VALUES ('alerts', '{\"disk\": 0}')")
        .execute(&app.state.db)
        .await
        .unwrap();
    evaluate(&app, &mut breach, now + 122).await;
    assert_eq!(count(&app, OPEN).await, 0, "disabling a limit resolves its alert");
}

#[tokio::test]
async fn offline_and_monitor_alerts() {
    let app = TestApp::new(&[]).await;
    let (url, hooks) = sink().await;
    webhook(&app, &format!("{url}/hook")).await;
    let now = 1_000_000;
    let mut breach = HashMap::new();
    server(&app, "s1", "box", now - 61, json!({"cpu": 99, "disk": 99})).await;
    monitor(&app, "m1", "tcp", "h:1", 60, 5, now, 2).await;
    evaluate(&app, &mut breach, now).await;
    assert_eq!(count(&app, OPEN).await, 1, "offline only; two failures are not enough");
    exec(&app, "UPDATE monitors SET fail_streak = 3").await;
    evaluate(&app, &mut breach, now).await;
    exec(&app, "UPDATE monitors SET fail_streak = 0").await;
    evaluate(&app, &mut breach, now).await;
    let messages: Vec<String> = hooks
        .lock()
        .unwrap()
        .iter()
        .map(|h| h["text"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        messages,
        [
            "box has not reported for 61s",
            "Monitor m1 (h:1) is down",
            "Monitor m1 is up again"
        ]
    );
}

#[tokio::test]
async fn a_dead_or_hanging_notification_endpoint_does_not_stop_alerting() {
    let app = TestApp::new(&[]).await;
    let (url, _) = sink().await;
    webhook(&app, &format!("{url}/hang")).await;
    server(&app, "s1", "box", 1, json!({})).await;
    let started = Instant::now();
    evaluate(&app, &mut HashMap::new(), 1000).await;
    assert!(started.elapsed() < Duration::from_secs(15));
    assert_eq!(count(&app, OPEN).await, 1);
}

#[tokio::test]
async fn due_checks_run_concurrently() {
    let app = TestApp::new(&[]).await;
    let (url, _) = sink().await;
    let now = 1_000_000;
    for id in ["slow1", "slow2", "slow3", "slow4", "slow5"] {
        monitor(&app, id, "http", &format!("{url}/slow"), 60, 10, 0, 1).await;
    }
    monitor(&app, "down", "tcp", "127.0.0.1:1", 60, 5, 0, 0).await;
    monitor(&app, "up", "tcp", url.trim_start_matches("http://"), 60, 5, 0, 0).await;
    monitor(&app, "teapot", "http", &format!("{url}/teapot"), 60, 5, 0, 0).await;
    monitor(&app, "hop", "http", &format!("{url}/hop"), 60, 5, 0, 0).await;
    monitor(&app, "loop", "http", &format!("{url}/loop"), 60, 5, 0, 0).await;
    monitor(&app, "timeout", "http", &format!("{url}/slow"), 60, 0, 0, 0).await;
    monitor(&app, "notdue", "http", &format!("{url}/slow"), 600, 10, now - 30, 0).await;
    exec(&app, "UPDATE monitors SET expect_status = 418 WHERE id = 'teapot'").await;

    let started = Instant::now();
    worker::run_due_monitors(&app.state.db, now).await.unwrap();
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(4),
        "seven 1-second checks sequentially would take 7s, took {took:?}"
    );

    let rows: Vec<(String, bool, i64, i64)> =
        sqlx::query_as("SELECT id, last_ok, fail_streak, last_run FROM monitors ORDER BY id")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    let of = |id: &str| rows.iter().find(|r| r.0 == id).map(|r| (r.1, r.2, r.3)).unwrap();
    assert_eq!(of("slow3"), (true, 0, now));
    assert_eq!(of("up"), (true, 0, now));
    assert_eq!(of("hop"), (true, 0, now));
    assert_eq!(of("teapot"), (true, 0, now));
    assert_eq!(of("down"), (false, 1, now));
    assert_eq!(of("loop"), (false, 1, now));
    assert_eq!(of("notdue"), (false, 0, now - 30));
    assert_eq!(count(&app, "SELECT count(*) FROM monitor_results").await, 11);
    let (status, error): (i64, String) =
        sqlx::query_as("SELECT status, error FROM monitor_results WHERE monitor = 'slow1'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!((status, error.as_str()), (200, ""));
    let (latency,): (f64,) = sqlx::query_as("SELECT last_latency FROM monitors WHERE id = 'slow1'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!((900.0..3000.0).contains(&latency), "{latency}");
}

#[tokio::test]
async fn ping_and_unexpected_status() {
    let (url, _) = sink().await;
    let r = worker::check("ping", "127.0.0.1", 2, 0).await;
    if r.error != "ping is not installed" {
        assert!(r.ok && r.latency > 0.0, "{r:?}");
    }
    let r = worker::check("http", &format!("{url}/teapot"), 5, 0).await;
    assert_eq!(
        (r.ok, r.status, r.error.as_str()),
        (false, 418, "Unexpected status 418")
    );
    let r = worker::check("tcp", "127.0.0.1:99999", 2, 0).await;
    assert!(!r.ok && !r.error.is_empty());
    assert_eq!(worker::check("dns", "x", 2, 0).await.error, "Unknown monitor type");
}

#[tokio::test]
async fn a_monitor_deleted_during_its_check_is_ignored() {
    let app = TestApp::new(&[]).await;
    let (url, _) = sink().await;
    monitor(&app, "gone", "http", &format!("{url}/slow"), 60, 10, 0, 0).await;
    let db = app.state.db.clone();
    let delete = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        sqlx::query("DELETE FROM monitors").execute(&db).await.unwrap();
    });
    worker::run_due_monitors(&app.state.db, 1_000_000).await.unwrap();
    delete.await.unwrap();
    assert_eq!(count(&app, "SELECT count(*) FROM monitor_results").await, 0);
}

#[tokio::test]
async fn prune_deletes_every_expired_row() {
    let app = TestApp::new(&[]).await;
    exec(
        &app,
        "INSERT INTO servers (id, name, token_hash) VALUES ('s', 's', 's')",
    )
    .await;
    exec(
        &app,
        "INSERT INTO monitors (id, name, type, target) VALUES ('m', 'm', 'ping', 'h')",
    )
    .await;
    let now = suar::web::now();
    let (old, fresh) = (now - 30 * 86400, now - 3600);
    for (ts, n) in [(old, 1230), (fresh, 5)] {
        sqlx::query("INSERT INTO metrics (server, ts) WITH RECURSIVE r(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM r WHERE i < ?) SELECT 's', ? - i FROM r")
            .bind(n).bind(ts).execute(&app.state.db).await.unwrap();
    }
    for (ts, ok) in [(old, true), (old, false)] {
        sqlx::query("INSERT INTO monitor_results (monitor, ts, ok) VALUES ('m', ?, ?)")
            .bind(ts)
            .bind(ok)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    for (id, ts, resolved) in [("a", old, true), ("b", old, false), ("c", fresh, true)] {
        sqlx::query("INSERT INTO alert_events (id, kind, ref, subject, message, ts, resolved) VALUES (?, 'offline', 'r', 's', 'm', ?, ?)")
            .bind(id).bind(ts).bind(resolved).execute(&app.state.db).await.unwrap();
    }
    assert!(
        !worker::prune(&app.state.db, 7, 500, Duration::ZERO).await.unwrap(),
        "out of budget"
    );
    assert_eq!(count(&app, "SELECT count(*) FROM metrics").await, 735, "one batch");
    assert!(
        worker::prune(&app.state.db, 7, 500, Duration::from_secs(30))
            .await
            .unwrap()
    );
    assert_eq!(count(&app, "SELECT count(*) FROM metrics").await, 5);
    assert_eq!(count(&app, "SELECT count(*) FROM monitor_results").await, 0);
    assert_eq!(count(&app, "SELECT count(*) FROM alert_events").await, 2);
}

#[tokio::test]
async fn a_failed_notification_is_retried_until_delivered() {
    let app = TestApp::new(&[]).await;
    let (url, hooks) = sink().await;
    webhook(&app, "http://127.0.0.1:1/dead").await;
    server(&app, "s1", "box", 1, json!({})).await;
    let mut breach = HashMap::new();
    evaluate(&app, &mut breach, 1000).await;
    assert_eq!(
        count(&app, "SELECT count(*) FROM outbox WHERE attempts = 1 AND error <> ''").await,
        1
    );

    sqlx::query("UPDATE settings SET value = ? WHERE key = 'notify'")
        .bind(json!({"type": "webhook", "url": format!("{url}/hook")}).to_string())
        .execute(&app.state.db)
        .await
        .unwrap();
    evaluate(&app, &mut breach, 1010).await;
    assert!(hooks.lock().unwrap().is_empty(), "not before the backoff has passed");
    evaluate(&app, &mut breach, 1030).await;
    assert_eq!(hooks.lock().unwrap().len(), 1);
    assert_eq!(count(&app, "SELECT count(*) FROM outbox").await, 0);
    evaluate(&app, &mut breach, 1100).await;
    assert_eq!(hooks.lock().unwrap().len(), 1, "sent once");
}

#[tokio::test]
async fn a_recovery_never_overtakes_its_alert() {
    let app = TestApp::new(&[]).await;
    let (url, hooks) = sink().await;
    webhook(&app, "http://127.0.0.1:1/dead").await;
    server(&app, "s1", "box", 1, json!({})).await;
    let mut breach = HashMap::new();
    evaluate(&app, &mut breach, 1000).await;
    sqlx::query("UPDATE settings SET value = ? WHERE key = 'notify'")
        .bind(json!({"type": "webhook", "url": format!("{url}/hook")}).to_string())
        .execute(&app.state.db)
        .await
        .unwrap();
    exec(&app, "UPDATE servers SET last_seen = 1010").await;
    evaluate(&app, &mut breach, 1010).await;
    assert!(hooks.lock().unwrap().is_empty(), "the recovery waits behind the alert");
    exec(&app, "UPDATE servers SET last_seen = 1040").await;
    evaluate(&app, &mut breach, 1040).await;
    let titles: Vec<String> = hooks
        .lock()
        .unwrap()
        .iter()
        .map(|h| h["title"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(titles, ["[ALERT] box", "[OK] box"]);
}

#[tokio::test]
async fn every_configured_channel_gets_the_alert_and_fails_alone() {
    let app = TestApp::new(&[]).await;
    let (url, hooks) = sink().await;
    webhook(&app, "http://127.0.0.1:1/dead").await;
    let extra = json!([{"type": "webhook", "url": format!("{url}/hook")}]).to_string();
    sqlx::query("INSERT INTO settings (key, value) VALUES ('notify_extra', ?)")
        .bind(extra)
        .execute(&app.state.db)
        .await
        .unwrap();
    server(&app, "s1", "box", 1, json!({})).await;
    evaluate(&app, &mut HashMap::new(), 1000).await;
    assert_eq!(
        hooks.lock().unwrap().len(),
        1,
        "the dead channel does not hold the other back"
    );
    assert_eq!(count(&app, "SELECT count(*) FROM outbox").await, 1);
}

#[tokio::test]
async fn an_http_monitor_can_require_a_keyword() {
    let (url, _) = sink().await;
    let target = format!("{url}/words");
    let found = worker::check_http(&target, Duration::from_secs(5), 0, "healthy", 0).await;
    assert!(found.ok, "{found:?}");
    let missing = worker::check_http(&target, Duration::from_secs(5), 0, "broken", 0).await;
    assert_eq!((missing.ok, missing.error.as_str()), (false, "Keyword not found"));
}

#[test]
fn certificate_days_left_are_counted_from_the_expiry_date() {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::new(vec!["example.test".to_owned()]).unwrap();
    params.not_after = rcgen::date_time_ymd(2030, 1, 11);
    let cert = params.self_signed(&key).unwrap();
    let ten_days_before = 1_893_456_000; // 2030-01-01T00:00:00Z
    assert_eq!(worker::cert_days_left(cert.der(), ten_days_before), Some(10));
    assert_eq!(worker::cert_days_left(b"not a certificate", 0), None);
}
