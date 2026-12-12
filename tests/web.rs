//! Ports of tests/smoke.sh and tests/unit/login_limit.php.
mod common;
use common::*;
use suar::ratelimit;

#[tokio::test]
async fn not_installed() {
    let app = TestApp::empty(&[]).await;
    let mut c = Client::default();
    for path in [
        "/",
        "/dashboard",
        "/status",
        "/login",
        "/download/agent",
        "/install/agent.sh",
    ] {
        let r = app.get(&mut c, path).await;
        assert_eq!((r.status.as_u16(), r.header("location")), (302, "/install"), "{path}");
    }
    let r = app.get(&mut c, "/install").await;
    assert_eq!(r.status, 200);
    assert!(r.body.contains("suar install"));
    let r = app.get(&mut c, "/api/public").await;
    assert_eq!(r.status, 503);
    assert_eq!(r.json()["error"], "Not installed. Run: suar install");
    assert_eq!(
        app.form(&mut c, "/install", &[("email", "evil@example.com")])
            .await
            .status,
        403
    );
}

#[tokio::test]
async fn anonymous_access() {
    let app = TestApp::new(&[]).await;
    let mut c = Client::default();
    assert_eq!(app.get(&mut c, "/api/session").await.status, 401);
    for path in ["/dashboard", "/?dashboard", "/server?id=x", "/monitors", "/settings"] {
        let r = app.get(&mut c, path).await;
        assert_eq!((r.status.as_u16(), r.header("location")), (302, "/login"), "{path}");
    }
    assert_eq!(app.get(&mut c, "/").await.header("location"), "/status");
    assert_eq!(app.get(&mut c, "/install").await.header("location"), "/");
    assert_eq!(app.get(&mut c, "/login").await.status, 200);
    let status = app.get(&mut c, "/status").await;
    assert_eq!(status.status, 200);
    assert!(status.body.contains("data-page=\"status\""));
    assert!(!status.body.contains("csrf-token\" content"));
    let r = app.get(&mut c, "/nope").await;
    assert_eq!(r.status, 404);
    assert!(r.body.contains("Page not found"));
    assert_eq!(
        app.form(&mut c, "/install", &[("password", "whatever123")])
            .await
            .status,
        403
    );
    let r = app.form(&mut c, "/dashboard", &[]).await;
    assert_eq!(
        (r.status.as_u16(), r.json()["message"].as_str()),
        (404, Some("Invalid POST request"))
    );
    assert_eq!(app.send(&mut c, "PUT", "/dashboard", &[], "").await.status, 405);
    c.cookies.insert("suar_session".into(), "f".repeat(64));
    assert_eq!(app.get(&mut c, "/api/session").await.status, 401);
}

#[tokio::test]
async fn login_logout() {
    let app = TestApp::new(&[]).await;
    let mut c = Client::default();
    let r = app.form(&mut c, "/login", &[("email", EMAIL), ("password", "x")]).await;
    assert_eq!(r.status, 400, "no CSRF token");
    assert!(r.body.contains("Your session expired"));

    let mut bad = Client::default();
    let r = app.login(&mut bad, "nope", &[]).await;
    assert_eq!(r.status, 401);
    assert!(r.body.contains("Invalid email or password."));

    // A token the server never signed is refused even when cookie and field agree.
    let mut forged = Client::default();
    forged.cookies.insert("suar_csrf".into(), "aa.bb".into());
    let r = app
        .form(
            &mut forged,
            "/login",
            &[("csrf", "aa.bb"), ("email", EMAIL), ("password", PASSWORD)],
        )
        .await;
    assert_eq!(r.status, 400);

    let r = app.login(&mut c, PASSWORD, &[]).await;
    assert_eq!((r.status.as_u16(), r.header("location")), (302, "/dashboard"));
    let cookie = r
        .headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap())
        .find(|v| v.starts_with("suar_session="))
        .unwrap()
        .to_owned();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    assert!(!cookie.contains("Max-Age"), "a session cookie without remember me");
    assert!(!cookie.contains("Secure"), "plain http");

    assert_eq!(app.get(&mut c, "/api/session").await.status, 200);
    let dashboard = app.get(&mut c, "/dashboard").await;
    assert_eq!(dashboard.status, 200);
    assert!(dashboard.body.contains("<meta name=\"csrf-token\""));
    assert_eq!(app.get(&mut c, "/login").await.header("location"), "/dashboard");
    assert_eq!(app.get(&mut c, "/?api=1").await.header("location"), "/dashboard");

    app.form(&mut c, "/?logout", &[]).await;
    assert_eq!(
        app.get(&mut c, "/api/session").await.status,
        200,
        "logout without CSRF does nothing"
    );
    let csrf = between(&dashboard.body, "name=\"csrf\" value=\"", "\"")
        .unwrap()
        .to_owned();
    let session = c.cookies["suar_session"].clone();
    let r = app.form(&mut c, "/?logout", &[("csrf", &csrf)]).await;
    assert_eq!((r.status.as_u16(), r.header("location")), (302, "/login"));
    c.cookies.insert("suar_session".into(), session);
    assert_eq!(
        app.get(&mut c, "/api/session").await.status,
        401,
        "the old cookie is dead"
    );
}

#[tokio::test]
async fn remember_me_secure_and_expiry() {
    let app = TestApp::new(&[]).await;
    let mut c = Client::default();
    let token = app.login_token(&mut c).await;
    let body = form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("csrf", token.as_str()),
            ("email", EMAIL),
            ("password", PASSWORD),
            ("remember", "on"),
        ])
        .finish();
    let r = app
        .send(
            &mut c,
            "POST",
            "/login",
            &[
                ("content-type", "application/x-www-form-urlencoded"),
                ("x-forwarded-proto", "https"),
            ],
            body,
        )
        .await;
    let cookie = r
        .headers
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap())
        .find(|v| v.starts_with("suar_session="))
        .unwrap();
    assert!(
        cookie.contains("Max-Age=2592000") && cookie.contains("Secure"),
        "{cookie}"
    );

    sqlx::query("UPDATE sessions SET expires = 1")
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(app.get(&mut c, "/api/session").await.status, 401);
}

#[tokio::test]
async fn security_headers_and_nonce() {
    let app = TestApp::new(&[]).await;
    let mut c = Client::default();
    let a = app.get(&mut c, "/status").await;
    let b = app.get(&mut c, "/status").await;
    let csp = a.header("content-security-policy");
    let nonce = between(csp, "script-src 'nonce-", "'").unwrap();
    assert_eq!(
        csp,
        format!(
            "default-src 'self'; script-src 'nonce-{nonce}'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"
        )
    );
    assert_ne!(csp, b.header("content-security-policy"));
    assert_eq!(a.body.matches(&format!("<script nonce=\"{nonce}\">")).count(), 2);
    assert_eq!(a.body.matches("<script").count(), 2);
    assert_eq!(a.header("x-frame-options"), "DENY");
    assert_eq!(a.header("x-content-type-options"), "nosniff");
    assert_eq!(a.header("referrer-policy"), "same-origin");
    assert!(a.body.contains("Status · Suar"));
    assert!(!a.body.contains("SIMPEDA"));
}

#[tokio::test]
async fn login_limit_per_address_and_account() {
    let app = TestApp::new(&[]).await;
    let (db, cfg) = (&app.state.db, &app.state.config);
    let now = 1_000_000;
    let ip = |s: &str| s.parse().unwrap();
    let wait = |a: &str, email: &str, at: i64| {
        let a = ip(a);
        let email = email.to_owned();
        async move { ratelimit::retry_after(db, cfg, a, &email, at).await.unwrap() }
    };
    for i in 1..=4 {
        ratelimit::record_failure(db, cfg, ip("203.0.113.7"), "admin@example.com", now + i)
            .await
            .unwrap();
    }
    assert_eq!(wait("203.0.113.7", "admin@example.com", now + 5).await, 0);
    ratelimit::record_failure(db, cfg, ip("203.0.113.7"), "admin@example.com", now + 6)
        .await
        .unwrap();
    let w = wait("203.0.113.7", "admin@example.com", now + 7).await;
    assert!(w > 0 && w <= 900);
    assert!(wait("203.0.113.7", "someone@example.com", now + 7).await > 0);
    assert_eq!(wait("198.51.100.9", "admin@example.com", now + 7).await, 0);
    assert_eq!(wait("203.0.113.7", "admin@example.com", now + 6 + 901).await, 0);

    for i in 1..=30 {
        ratelimit::record_failure(db, cfg, ip(&format!("192.0.2.{i}")), "Victim@example.com ", now + i)
            .await
            .unwrap();
    }
    assert!(wait("192.0.2.200", "victim@example.com", now + 40).await > 0);
    assert_eq!(wait("192.0.2.200", "other@example.com", now + 40).await, 0);
    ratelimit::clear_account(db, "victim@example.com").await.unwrap();
    assert_eq!(wait("192.0.2.201", "victim@example.com", now + 41).await, 0);

    let keys: Vec<(String,)> = sqlx::query_as("SELECT key FROM login_failures")
        .fetch_all(db)
        .await
        .unwrap();
    assert!(keys.iter().all(|(k,)| !k.contains('@') && !k.contains("192.0.2")));
}

#[tokio::test]
async fn limited_login_is_refused_even_with_the_right_password() {
    let app = TestApp::new(&[]).await;
    for i in 0..5 {
        assert_eq!(
            app.login(&mut Client::default(), &format!("wrong-{i}"), &[])
                .await
                .status,
            401
        );
    }
    let r = app.login(&mut Client::default(), PASSWORD, &[]).await;
    assert_eq!(r.status, 429);
    assert!(r.body.contains("Too many failed attempts. Try again in 15 minute(s)."));
    assert!(r.header("retry-after").parse::<u32>().unwrap() > 0);
}

async fn attempt(app: &TestApp, peer: &str, xff: &str) -> u16 {
    let mut c = Client {
        peer: Some(peer.parse().unwrap()),
        ..Client::default()
    };
    let token = app.login_token(&mut c).await;
    let body = format!("csrf={token}&email=x%40example.com&password=wrong-password");
    let headers = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("x-forwarded-for", xff),
    ];
    app.send(&mut c, "POST", "/login", &headers, body).await.status.as_u16()
}

/// Without a trusted proxy a client cannot pick the address it is limited by.
#[tokio::test]
async fn forwarded_for_is_only_believed_from_a_trusted_proxy() {
    let app = TestApp::new(&[("SUAR_LOGIN_MAX", "1")]).await;
    assert_eq!(attempt(&app, "198.51.100.1:1", "1.1.1.1").await, 401);
    assert_eq!(
        attempt(&app, "198.51.100.1:1", "2.2.2.2").await,
        429,
        "spoofed header ignored"
    );

    let proxied = TestApp::new(&[("SUAR_LOGIN_MAX", "1"), ("SUAR_TRUSTED_PROXIES", "127.0.0.1")]).await;
    assert_eq!(attempt(&proxied, "127.0.0.1:1", "1.1.1.1").await, 401);
    assert_eq!(
        attempt(&proxied, "127.0.0.1:1", "2.2.2.2").await,
        401,
        "another real client"
    );
    assert_eq!(
        attempt(&proxied, "127.0.0.1:1", "9.9.9.9, 1.1.1.1").await,
        429,
        "only the right-most entry counts"
    );
}

#[tokio::test]
async fn pages_carry_the_identity_and_only_their_own_code() {
    let app = TestApp::new(&[]).await;
    let mut admin = app.admin().await;
    let public = app.get(&mut Client::default(), "/login").await.body;
    assert!(public.contains(r#"<link rel="icon" type="image/svg+xml" href="data:image/svg+xml,"#));
    assert!(public.contains("One binary, every server in sight."));

    // A marker from each page's own script.
    let own = [
        ("/dashboard", "Add your first server"),
        ("/monitors", "function monitorForm"),
        ("/settings", "function alertList"),
        ("/server?id=x", "This server is offline."),
        ("/status", "The status page is turned off"),
    ];
    for (path, marker) in own {
        let page = app.get(&mut admin, path).await.body;
        for (other, text) in own {
            assert_eq!(page.contains(text), other == path, "{path} carries {other}");
        }
        assert!(page.contains(marker));
        for old in [
            "SIMPEDA",
            "simpeda",
            "PocketBase",
            "PHP",
            "https://cdn",
            "fonts.googleapis",
        ] {
            assert!(!page.contains(old), "{path} mentions {old}");
        }
    }
}
