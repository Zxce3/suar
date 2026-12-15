//! Ports of the API checks in tests/e2e.sh and tests/unit/status_cache.php.
mod common;
use common::*;
use serde_json::{Value, json};

async fn create(app: &TestApp, c: &mut Client, body: Value) -> (String, String) {
    let r = app.api(c, "POST", "/api/servers", body).await;
    assert_eq!(r.status, 201, "{}", r.body);
    (
        r.json()["id"].as_str().unwrap().into(),
        r.json()["token"].as_str().unwrap().into(),
    )
}

async fn report(app: &TestApp, token: &str, body: impl Into<String>) -> Reply {
    let auth = format!("Bearer {token}");
    app.send(
        &mut Client::default(),
        "POST",
        "/api/agent/report",
        &[("authorization", &auth), ("content-type", "application/json")],
        body.into(),
    )
    .await
}

fn payload() -> String {
    json!({
        "metrics": {"cpu": 12.5, "mem": 40, "disk": "55.5", "load1": 0.5, "rx_speed": 100, "tx_speed": 200, "uptime": 3600, "mem_used": 4, "procs": 9},
        "host": {"hostname": "secret-host", "platform": "Debian", "arch": "x86_64", "kernel": "6.1", "cpu_model": "Fancy", "cores": 4}
    })
    .to_string()
}

#[tokio::test]
async fn writes_need_csrf_and_input_is_validated() {
    let app = TestApp::new(&[]).await;
    let mut c = app.admin().await;
    let r = app
        .send(
            &mut c,
            "POST",
            "/api/servers",
            &[("content-type", "application/json")],
            r#"{"name":"x"}"#,
        )
        .await;
    assert_eq!(
        (r.status.as_u16(), r.json()["error"].as_str()),
        (403, Some("Invalid CSRF token"))
    );
    for (body, error) in [
        (
            json!({"name": "", "country_code": "de"}),
            "Name is required (max 64 characters)",
        ),
        (json!({"name": "x".repeat(65)}), "Name is required (max 64 characters)"),
        (
            json!({"name": "x", "country_code": "DEU"}),
            "Country code must be two letters, e.g. DE",
        ),
    ] {
        let r = app.api(&mut c, "POST", "/api/servers", body).await;
        assert_eq!((r.status.as_u16(), r.json()["error"].as_str()), (400, Some(error)));
    }
    let r = app.api(&mut c, "GET", "/api/nothing", json!(null)).await;
    assert_eq!(r.status, 404);
    assert_eq!(r.header("cache-control"), "no-store");
}

#[tokio::test]
async fn server_lifecycle_report_and_history() {
    let app = TestApp::new(&[]).await;
    let mut c = app.admin().await;
    let (id, token) = create(
        &app,
        &mut c,
        json!({"name": " test-box ", "country_code": "de", "note": "<b>x</b>"}),
    )
    .await;
    assert!(token.starts_with("spk_") && token.len() == 52);
    let (hash,): (String,) = sqlx::query_as("SELECT token_hash FROM servers")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(hash, suar::session::sha256_hex(&token));

    let view = app.get(&mut c, "/api/servers").await.json();
    assert!(view["time"].as_i64().unwrap() > 0);
    let s = &view["servers"][0];
    assert_eq!(
        s,
        &json!({"id": id, "name": "test-box", "country_code": "DE", "online": false, "last_seen": 0, "live": {}, "host": {}, "note": "<b>x</b>", "public": false, "sort": 0})
    );

    assert_eq!(
        report(&app, "bad-token", payload()).await.json()["error"],
        "Unknown token"
    );
    let r = app
        .send(&mut Client::default(), "POST", "/api/agent/report", &[], payload())
        .await;
    assert_eq!(
        (r.status.as_u16(), r.json()["error"].as_str()),
        (401, Some("Missing token"))
    );
    let r = report(&app, &token, payload()).await;
    assert_eq!((r.status.as_u16(), r.json()), (200, json!({"ok": true})));
    // The header alternative, and a second report inside the minute adds no history row.
    let r = app
        .send(
            &mut Client::default(),
            "POST",
            "/api/agent/report",
            &[("x-agent-token", &token)],
            payload(),
        )
        .await;
    assert_eq!(r.status, 200);

    let s = app.get(&mut c, &format!("/api/servers/{id}")).await.json();
    assert_eq!(s["online"], true);
    assert_eq!(
        (
            &s["live"]["cpu"],
            &s["live"]["disk"],
            &s["live"]["mem"],
            &s["live"]["swap"]
        ),
        (&json!(12.5), &json!(55.5), &json!(40), &json!(0))
    );
    assert!(s["live"]["ts"].as_i64().unwrap() > 0);
    assert_eq!(s["host"]["hostname"], "secret-host");
    assert_eq!(s["host"]["cores"], 4);
    assert_eq!(s["host"].as_object().unwrap().len(), 11);

    let h = app
        .get(&mut c, &format!("/api/servers/{id}/history?range=1h"))
        .await
        .json();
    assert_eq!(h["points"].as_array().unwrap().len(), 1);
    assert_eq!(h["to"].as_i64().unwrap() - h["from"].as_i64().unwrap(), 3600);
    assert_eq!(h["points"][0]["cpu"], 12.5);
    assert_eq!(h["points"][0].as_object().unwrap().len(), 8);

    let r = app
        .api(&mut c, "POST", &format!("/api/servers/{id}/token"), json!({}))
        .await;
    let new_token = r.json()["token"].as_str().unwrap().to_owned();
    assert_eq!(
        report(&app, &token, payload()).await.status,
        401,
        "the old token stops working"
    );
    assert_eq!(report(&app, &new_token, payload()).await.status, 200);

    let r = app
        .api(
            &mut c,
            "PATCH",
            &format!("/api/servers/{id}"),
            json!({"public": true, "sort": "3"}),
        )
        .await;
    assert_eq!(r.json(), json!({"ok": true}));
    let s = app.get(&mut c, &format!("/api/servers/{id}")).await.json();
    assert_eq!(
        (&s["name"], &s["public"], &s["sort"]),
        (&json!("test-box"), &json!(true), &json!(3))
    );

    assert_eq!(
        app.api(&mut c, "DELETE", &format!("/api/servers/{id}"), json!(null))
            .await
            .status,
        200
    );
    let (rows,): (i64,) = sqlx::query_as("SELECT count(*) FROM metrics")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    assert_eq!(app.get(&mut c, &format!("/api/servers/{id}")).await.status, 404);
    for (method, uri) in [
        ("PATCH", "/api/servers/gone"),
        ("DELETE", "/api/servers/gone"),
        ("POST", "/api/servers/gone/token"),
        ("PATCH", "/api/monitors/gone"),
        ("DELETE", "/api/monitors/gone"),
    ] {
        assert_eq!(
            app.api(&mut c, method, uri, json!({})).await.status,
            404,
            "{method} {uri}"
        );
    }
}

#[tokio::test]
async fn history_is_averaged_into_buckets() {
    let app = TestApp::new(&[]).await;
    let mut c = app.admin().await;
    let (id, _) = create(&app, &mut c, json!({"name": "a"})).await;
    let now = suar::web::now();
    // Two samples inside one 7d bucket (2520 s) and one far away.
    let base = now - 604_800 + 2520 * 10 + 100;
    for (ts, cpu) in [
        (base, 10.0),
        (base + 10, 21.0),
        (base + 100_000, 1.0),
        (now - 700_000, 99.0),
    ] {
        sqlx::query("INSERT INTO metrics (server, ts, cpu) VALUES (?, ?, ?)")
            .bind(&id)
            .bind(ts)
            .bind(cpu)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let h = app
        .get(&mut c, &format!("/api/servers/{id}/history?range=7d"))
        .await
        .json();
    let points = h["points"].as_array().unwrap();
    assert_eq!(points.len(), 2);
    assert_eq!((&points[0]["cpu"], &points[0]["ts"]), (&json!(15.5), &json!(base + 5)));
    let h = app
        .get(&mut c, &format!("/api/servers/{id}/history?range=bogus"))
        .await
        .json();
    assert_eq!(h["to"].as_i64().unwrap() - h["from"].as_i64().unwrap(), 3600);
}

#[tokio::test]
async fn hostile_reports_are_clamped_not_crashed() {
    let app = TestApp::new(&[]).await;
    let mut c = app.admin().await;
    let (id, token) = create(&app, &mut c, json!({"name": "a"})).await;
    for bad in ["", "junk", "[]", "{}", r#"{"metrics":null}"#] {
        let r = report(&app, &token, bad).await;
        assert_eq!(
            (r.status.as_u16(), r.json()["error"].as_str()),
            (400, Some("Invalid payload")),
            "{bad:?}"
        );
    }
    let oversized = format!(r#"{{"metrics":{{}},"pad":"{}"}}"#, "x".repeat(70_000));
    assert_eq!(report(&app, &token, oversized).await.status, 400);
    let body = json!({
        "metrics": {"cpu": 1e300, "mem": -5, "swap": "nan", "disk": [1], "rx_speed": "1e999", "tx_total": "12"},
        "host": {"hostname": "h".repeat(500), "arch": "a".repeat(50), "cores": "many", "platform": {"a": 1}, "kernel": 6}
    });
    assert_eq!(report(&app, &token, body.to_string()).await.status, 200);
    let s = app.get(&mut c, &format!("/api/servers/{id}")).await.json();
    let live = &s["live"];
    assert_eq!(
        (
            &live["cpu"],
            &live["mem"],
            &live["swap"],
            &live["disk"],
            &live["rx_speed"],
            &live["tx_total"]
        ),
        (&json!(100), &json!(0), &json!(0), &json!(0), &json!(0), &json!(12))
    );
    assert_eq!(s["host"]["hostname"].as_str().unwrap().len(), 120);
    assert_eq!(s["host"]["arch"].as_str().unwrap().len(), 20);
    assert_eq!(
        (&s["host"]["cores"], &s["host"]["platform"], &s["host"]["kernel"]),
        (&json!(0), &json!(""), &json!("6"))
    );
    assert_eq!(
        report(&app, &token, r#"{"metrics":"nope","host":"nope"}"#).await.status,
        200
    );
}

#[tokio::test]
async fn monitors_crud() {
    let app = TestApp::new(&[]).await;
    let mut c = app.admin().await;
    for (kind, target, error) in [
        ("http", "ftp://nope", "Target must be an http(s) URL"),
        ("http", "http://a b", "Target must be an http(s) URL"),
        ("tcp", "host", "Target must be host:port"),
        ("ping", "a;rm -rf /", "Target must be a hostname or IP"),
        ("ping", "-f", "Target must be a hostname or IP"),
        ("dns", "x", "Type must be http, tcp or ping"),
    ] {
        let r = app
            .api(
                &mut c,
                "POST",
                "/api/monitors",
                json!({"name": "m", "type": kind, "target": target}),
            )
            .await;
        assert_eq!(
            (r.status.as_u16(), r.json()["error"].as_str()),
            (400, Some(error)),
            "{kind} {target}"
        );
    }
    let r = app
        .api(
            &mut c,
            "POST",
            "/api/monitors",
            json!({"name": "m", "type": "tcp", "target": "127.0.0.1:9", "interval": 1, "timeout": 999}),
        )
        .await;
    assert_eq!(r.status, 201);
    let id = r.json()["id"].as_str().unwrap().to_owned();
    let m = app.get(&mut c, "/api/monitors").await.json()["monitors"][0].clone();
    assert_eq!(
        m,
        json!({"id": id, "name": "m", "type": "tcp", "target": "127.0.0.1:9", "interval": 10, "timeout": 60, "expect_status": 0, "enabled": true, "public": false,
        "last_run": 0, "last_ok": false, "last_latency": 0, "fail_streak": 0, "uptime24": null, "recent": []})
    );

    let now = suar::web::now();
    for (ts, ok) in [
        (now - 90_000, true),
        (now - 30, true),
        (now - 20, true),
        (now - 10, false),
    ] {
        sqlx::query(
            "INSERT INTO monitor_results (monitor, ts, ok, latency, status, error) VALUES (?, ?, ?, 1.5, 0, 'x')",
        )
        .bind(&id)
        .bind(ts)
        .bind(ok)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    let m = app.get(&mut c, "/api/monitors").await.json()["monitors"][0].clone();
    assert_eq!(m["uptime24"], 66.67);
    assert_eq!(m["recent"].as_array().unwrap().len(), 3);
    assert_eq!(m["recent"][2], json!({"ts": now - 10, "ok": false, "latency": 1.5}));
    let r = app
        .get(&mut c, &format!("/api/monitors/{id}/results?range=24h"))
        .await
        .json();
    assert_eq!(
        r["results"][0],
        json!({"ts": now - 30, "ok": true, "latency": 1.5, "status": 0, "error": "x"})
    );

    assert_eq!(
        app.api(
            &mut c,
            "PATCH",
            &format!("/api/monitors/{id}"),
            json!({"enabled": false})
        )
        .await
        .status,
        200
    );
    let m = app.get(&mut c, "/api/monitors").await.json()["monitors"][0].clone();
    assert_eq!(
        (&m["enabled"], &m["name"], &m["interval"]),
        (&json!(false), &json!("m"), &json!(10))
    );
    assert_eq!(
        app.api(&mut c, "DELETE", &format!("/api/monitors/{id}"), json!(null))
            .await
            .status,
        200
    );
    assert_eq!(app.get(&mut c, "/api/monitors").await.json()["monitors"], json!([]));
}

#[tokio::test]
async fn settings_mask_secrets_and_clamp_limits() {
    let app = TestApp::new(&[("SUAR_RETENTION_DAYS", "30")]).await;
    let mut c = app.admin().await;
    let s = app.get(&mut c, "/api/settings").await.json();
    assert_eq!(
        s,
        json!({"site_title": "Server Status", "public_status": false, "retention_days": 30,
        "alerts": {"offline_after": 60, "cpu": 90, "mem": 90, "disk": 90, "sustain": 120, "monitor_fails": 3},
        "notify": {"type": "", "url": "", "token": "", "chat_id": ""}})
    );
    let r = app
        .api(
            &mut c,
            "PATCH",
            "/api/settings",
            json!({
                "alerts": {"offline_after": 1, "cpu": "250", "mem": "x", "monitor_fails": 0},
                "notify": {"type": "webhook", "url": "http://127.0.0.1:1/h", "token": "sekrit"}
            }),
        )
        .await;
    let s = r.json();
    assert_eq!(
        s["alerts"],
        json!({"offline_after": 15, "cpu": 100, "mem": 90, "disk": 90, "sustain": 120, "monitor_fails": 1})
    );
    assert_eq!(
        s["notify"],
        json!({"type": "webhook", "url": "********", "token": "********", "chat_id": ""})
    );
    // Saving the masked values keeps the stored secrets.
    app.api(
        &mut c,
        "PUT",
        "/api/settings",
        json!({"notify": {"type": "webhook", "url": "********", "token": "********"}, "site_title": "   "}),
    )
    .await;
    let (stored,): (String,) = sqlx::query_as("SELECT value FROM settings WHERE key = 'notify'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(stored.contains("http://127.0.0.1:1/h") && stored.contains("sekrit"));
    for (notify, error) in [
        (json!({"type": "sms"}), "Unknown notification type"),
        (
            json!({"type": "webhook", "url": "file:///etc/passwd"}),
            "The notification URL must start with http:// or https://",
        ),
    ] {
        let r = app
            .api(&mut c, "PATCH", "/api/settings", json!({"notify": notify}))
            .await;
        assert_eq!((r.status.as_u16(), r.json()["error"].as_str()), (400, Some(error)));
    }
    let r = app.api(&mut c, "POST", "/api/settings/test", json!({})).await;
    assert_eq!(
        (r.status.as_u16(), r.json()),
        (502, json!({"sent": false})),
        "nothing is listening"
    );
    assert_eq!(app.get(&mut c, "/api/alerts").await.json(), json!({"alerts": []}));
}

#[tokio::test]
async fn public_status_hides_private_data() {
    let app = TestApp::new(&[]).await;
    let mut c = app.admin().await;
    let mut anon = Client::default();
    let (id, token) = create(&app, &mut c, json!({"name": "test-box", "note": "secret-note"})).await;
    report(&app, &token, payload()).await;
    let r = app.get(&mut anon, "/api/public").await;
    assert_eq!(
        (r.status.as_u16(), r.json()["error"].as_str()),
        (404, Some("Not found")),
        "off by default"
    );

    app.api(
        &mut c,
        "PATCH",
        "/api/settings",
        json!({"public_status": true, "site_title": "E2E Status"}),
    )
    .await;
    assert_eq!(app.get(&mut anon, "/api/public").await.json()["servers"], json!([]));
    app.api(&mut c, "PATCH", &format!("/api/servers/{id}"), json!({"public": true}))
        .await;
    for (name, public, enabled) in [("shown", true, true), ("private", false, true), ("paused", true, false)] {
        app.api(
            &mut c,
            "POST",
            "/api/monitors",
            json!({"name": name, "type": "ping", "target": "10.9.8.7", "public": public, "enabled": enabled}),
        )
        .await;
    }
    let r = app.get(&mut anon, "/api/public").await;
    let s = r.json();
    assert_eq!(s["title"], "E2E Status");
    assert_eq!(s["servers"][0]["name"], "test-box");
    assert_eq!(s["servers"][0]["host"], json!({"platform": "Debian", "arch": "x86_64"}));
    assert_eq!(
        s["servers"][0]["live"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["cpu", "disk", "load1", "mem", "rx_speed", "tx_speed", "uptime"]
    );
    assert_eq!(
        s["monitors"],
        json!([{"name": "shown", "ok": false, "latency": 0, "uptime24": null, "recent": [], "checked": false}])
    );
    for leak in [
        "secret-host",
        "secret-note",
        "10.9.8.7",
        "hostname",
        "kernel",
        "cpu_model",
        "note",
        "token",
    ] {
        assert!(!r.body.contains(leak), "{leak} leaked: {}", r.body);
    }
}

async fn enable_public(app: &TestApp) {
    sqlx::query("INSERT INTO settings (key, value) VALUES ('public_status', 'true')")
        .execute(&app.state.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO servers (id, name, token_hash, public) VALUES ('s1', 'web-1', 'h', 1)")
        .execute(&app.state.db)
        .await
        .unwrap();
}

async fn public_names(app: &TestApp) -> Value {
    app.get(&mut Client::default(), "/api/public").await.json()["servers"][0]["name"].clone()
}

async fn rename(app: &TestApp, name: &str) {
    sqlx::query("UPDATE servers SET name = ?")
        .bind(name)
        .execute(&app.state.db)
        .await
        .unwrap();
}

#[tokio::test]
async fn public_status_is_cached_until_it_expires_or_an_admin_writes() {
    let app = TestApp::new(&[("SUAR_STATUS_CACHE_TTL", "1")]).await;
    enable_public(&app).await;
    assert_eq!(public_names(&app).await, "web-1");
    rename(&app, "web-2").await;
    assert_eq!(public_names(&app).await, "web-1", "cached");
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_eq!(public_names(&app).await, "web-2", "expired");

    let mut c = app.admin().await;
    rename(&app, "web-3").await;
    app.api(&mut c, "PATCH", "/api/settings", json!({"site_title": "t"}))
        .await;
    assert_eq!(public_names(&app).await, "web-3", "an admin write drops the cache");
    app.api(&mut c, "PATCH", "/api/settings", json!({"public_status": false}))
        .await;
    assert_eq!(
        app.get(&mut Client::default(), "/api/public").await.status,
        404,
        "disabled at once"
    );
}

#[tokio::test]
async fn public_status_cache_can_be_turned_off() {
    let app = TestApp::new(&[("SUAR_STATUS_CACHE_TTL", "0")]).await;
    enable_public(&app).await;
    assert_eq!(public_names(&app).await, "web-1");
    rename(&app, "web-2").await;
    assert_eq!(public_names(&app).await, "web-2");
}

#[tokio::test]
async fn extra_channels_are_saved_masked_and_validated() {
    let app = TestApp::new(&[]).await;
    let mut c = app.admin().await;
    let patch = |extra: serde_json::Value| json!({"notify_extra": extra});
    let body = patch(json!([{"type": "discord", "url": "https://example.com/secret"}]));
    let r = app.api(&mut c, "PATCH", "/api/settings", body).await;
    assert_eq!(
        r.json()["notify_extra"],
        json!([{"type": "discord", "url": "********", "token": "", "chat_id": ""}])
    );
    let body = patch(json!([{"type": "discord", "url": "********"}]));
    app.api(&mut c, "PATCH", "/api/settings", body).await;
    let (stored,): (String,) = sqlx::query_as("SELECT value FROM settings WHERE key = 'notify_extra'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(stored.contains("https://example.com/secret"));
    let r = app
        .api(&mut c, "PATCH", "/api/settings", patch(json!([{"type": "sms"}])))
        .await;
    assert_eq!(r.status.as_u16(), 400);
}

#[tokio::test]
async fn public_status_flags_a_server_over_its_limit_without_the_limit() {
    let app = TestApp::new(&[]).await;
    let mut c = app.admin().await;
    let (id, token) = create(&app, &mut c, json!({"name": "box"})).await;
    app.api(&mut c, "PATCH", &format!("/api/servers/{id}"), json!({"public": true}))
        .await;
    app.api(
        &mut c,
        "PATCH",
        "/api/settings",
        json!({"public_status": true, "alerts": {"cpu": 100, "mem": 100, "disk": 1}}),
    )
    .await;
    report(&app, &token, payload()).await;
    let body = app.get(&mut Client::default(), "/api/public").await;
    assert_eq!(body.json()["servers"][0]["over_limit"], json!(true));
    assert!(!body.body.contains("alerts"));
}

#[tokio::test]
async fn two_factor_sign_in_needs_the_current_code() {
    let app = TestApp::new(&[]).await;
    let mut c = app.admin().await;
    let start = app
        .api(&mut c, "POST", "/api/settings/totp/start", json!({}))
        .await
        .json();
    let secret = start["secret"].as_str().unwrap().to_owned();
    assert!(start["uri"].as_str().unwrap().starts_with("otpauth://totp/"));
    let code = |offset: i64| suar::totp::code(&secret, suar::web::now() + offset).unwrap();
    let wrong = json!({"secret": secret, "code": "000000x", "password": PASSWORD});
    assert_eq!(
        app.api(&mut c, "POST", "/api/settings/totp/enable", wrong)
            .await
            .status
            .as_u16(),
        400
    );
    let right = json!({"secret": secret, "code": code(0), "password": PASSWORD});
    assert_eq!(
        app.api(&mut c, "POST", "/api/settings/totp/enable", right)
            .await
            .status
            .as_u16(),
        200
    );

    let mut other = Client::default();
    assert_eq!(
        app.login(&mut other, PASSWORD, &[]).await.status.as_u16(),
        401,
        "password alone"
    );
    let mut other = Client::default();
    let used = code(0);
    let next = code(30);
    assert_eq!(
        app.login(&mut other, PASSWORD, &[("code", &used)])
            .await
            .status
            .as_u16(),
        401,
        "a used code"
    );
    let mut other = Client::default();
    assert_eq!(
        app.login(&mut other, PASSWORD, &[("code", &next)])
            .await
            .status
            .as_u16(),
        302
    );

    suar::auth::set_password(&app.state.db, "another-password")
        .await
        .unwrap();
    assert!(
        !suar::auth::totp_enabled(&app.state.db).await.unwrap(),
        "passwd is the way back in"
    );
}
