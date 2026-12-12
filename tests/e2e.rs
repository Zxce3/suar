//! Port of tests/e2e.sh: the real binary from install to uninstall.

use axum::Router;
use axum::routing::post;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_suar");
const EMAIL: &str = "admin@example.com";
const PASSWORD: &str = r#"p&ss<word>"\1234"#;

fn step(name: &str) {
    println!("ok   {name}");
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn suar(dir: &Path, args: &[&str], stdin: &str) -> (i32, String) {
    let mut child = Command::new(BIN)
        .args(args)
        .env("SUAR_DATA_DIR", dir)
        .env_remove("SUAR_URL")
        .env_remove("SUAR_AGENT_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

fn serve(dir: &Path) -> (Server, String) {
    let mut child = Command::new(BIN)
        .args(["serve", "--listen=127.0.0.1:0"])
        .env("SUAR_DATA_DIR", dir)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let first = lines.next().unwrap().unwrap();
    let url = first[first.find("http://").expect(&first)..].to_owned();
    std::thread::spawn(move || lines.for_each(drop));
    (Server(child), url)
}

struct Browser {
    http: reqwest::Client,
    base: String,
    cookies: std::collections::BTreeMap<String, String>,
    csrf: String,
}

impl Browser {
    fn new(base: &str) -> Self {
        let http = suar::http::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        Browser {
            http,
            base: base.into(),
            cookies: Default::default(),
            csrf: String::new(),
        }
    }

    async fn send(
        &mut self,
        method: &str,
        path: &str,
        content_type: &str,
        body: String,
    ) -> (u16, String, reqwest::header::HeaderMap) {
        let cookies: Vec<String> = self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let response = self
            .http
            .request(method.parse().unwrap(), format!("{}{path}", self.base))
            .header("cookie", cookies.join("; "))
            .header("x-csrf-token", &self.csrf)
            .header("content-type", content_type)
            .body(body)
            .send()
            .await
            .unwrap();
        let (status, headers) = (response.status().as_u16(), response.headers().clone());
        for cookie in headers.get_all("set-cookie") {
            let (name, value) = cookie
                .to_str()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .split_once('=')
                .unwrap();
            self.cookies.insert(name.into(), value.into());
        }
        (status, response.text().await.unwrap(), headers)
    }

    async fn get(&mut self, path: &str) -> (u16, String) {
        let (status, body, _) = self.send("GET", path, "text/plain", String::new()).await;
        (status, body)
    }

    async fn api(&mut self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let (status, body, _) = self.send(method, path, "application/json", body.to_string()).await;
        (status, serde_json::from_str(&body).unwrap_or(Value::Null))
    }

    async fn login(&mut self, password: &str) -> u16 {
        let page = self.get("/login").await.1;
        let start = page.find("name=\"csrf\" value=\"").unwrap() + 19;
        let token = &page[start..start + page[start..].find('"').unwrap()];
        let body = form_urlencoded::Serializer::new(String::new())
            .extend_pairs([("csrf", token), ("email", EMAIL), ("password", password)])
            .finish();
        self.send("POST", "/login", "application/x-www-form-urlencoded", body)
            .await
            .0
    }
}

async fn wait_for<F: FnMut() -> bool>(what: &str, seconds: u64, mut done: F) {
    let until = Instant::now() + Duration::from_secs(seconds);
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    step(what);
}

#[tokio::test(flavor = "multi_thread")]
async fn end_to_end() {
    let work = tempfile::tempdir().unwrap();
    let data = work.path().join("data");

    // --- install ---
    let email = format!("--email={EMAIL}");
    assert_eq!(suar(&data, &["install", &email], "short\n").0, 1);
    let (code, out) = suar(&data, &["install", &email], &format!("{PASSWORD}\n"));
    assert_eq!(code, 0, "{out}");
    assert_eq!(suar(&data, &["install", &email], &format!("{PASSWORD}\n")).0, 1);
    assert_eq!(suar(&data, &["migrate"], "").0, 0);
    step("install once, reject a short password, migrate is idempotent");

    let (mut server, url) = serve(&data);
    let mut admin = Browser::new(&url);
    let mut anon = Browser::new(&url);

    // --- login ---
    assert_eq!(anon.get("/").await.0, 302);
    assert_eq!(anon.get("/api/session").await.0, 401);
    assert_eq!(Browser::new(&url).login("wrongpass1").await, 401);
    assert_eq!(admin.login(PASSWORD).await, 302);
    let (status, session) = admin.api("GET", "/api/session", json!(null)).await;
    assert_eq!(status, 200);
    let csrf = session["csrf"].as_str().unwrap().to_owned();
    assert_eq!(admin.api("POST", "/api/servers", json!({"name": "x"})).await.0, 403);
    admin.csrf = csrf;
    step("login, CSRF required for writes");

    // --- agent report and history ---
    let (status, created) = admin
        .api(
            "POST",
            "/api/servers",
            json!({"name": "test-box", "country_code": "de", "note": "<b>x</b>"}),
        )
        .await;
    assert_eq!(status, 201);
    let (id, token) = (
        created["id"].as_str().unwrap().to_owned(),
        created["token"].as_str().unwrap().to_owned(),
    );
    let report = |token: &str| {
        suar(
            &data,
            &["agent", &format!("--url={url}"), &format!("--token={token}"), "--once"],
            "",
        )
    };
    assert_eq!(report("bad-token").0, 1);
    let (code, out) = report(&token);
    assert_eq!(code, 0, "{out}");
    let (_, list) = admin.api("GET", "/api/servers", json!(null)).await;
    let s = &list["servers"][0];
    assert_eq!((&s["online"], &s["country_code"]), (&json!(true), &json!("DE")));
    assert!(s["live"]["cpu"].is_number() && !s["host"]["hostname"].as_str().unwrap().is_empty());
    let (_, history) = admin
        .api("GET", &format!("/api/servers/{id}/history?range=1h"), json!(null))
        .await;
    assert!(!history["points"].as_array().unwrap().is_empty());
    step("agent report, live metrics and history");

    for path in ["/dashboard", "/monitors", "/settings", &format!("/server?id={id}")] {
        assert_eq!(admin.get(path).await.0, 200, "{path}");
    }
    let (_, page, headers) = admin.send("GET", "/dashboard", "text/plain", String::new()).await;
    let csp = headers["content-security-policy"].to_str().unwrap();
    let start = csp.find("'nonce-").unwrap() + 7;
    let nonce = &csp[start..start + csp[start..].find('\'').unwrap()];
    assert!(page.contains(&format!("nonce=\"{nonce}\"")));
    step("pages render, CSP nonce matches");

    // --- monitors, run by the worker inside serve ---
    let port = url.rsplit(':').next().unwrap().to_owned();
    assert_eq!(
        admin
            .api(
                "POST",
                "/api/monitors",
                json!({"name": "bad", "type": "http", "target": "ftp://nope"})
            )
            .await
            .0,
        400
    );
    for (name, kind, target) in [
        ("app", "http", format!("{url}/login")),
        ("port", "tcp", format!("127.0.0.1:{port}")),
        ("closed port", "tcp", "127.0.0.1:1".into()),
    ] {
        assert_eq!(
            admin
                .api(
                    "POST",
                    "/api/monitors",
                    json!({"name": name, "type": kind, "target": target, "interval": 10, "public": true})
                )
                .await
                .0,
            201
        );
    }
    let until = Instant::now() + Duration::from_secs(40);
    let monitors = loop {
        let (_, v) = admin.api("GET", "/api/monitors", json!(null)).await;
        let all = v["monitors"].as_array().unwrap().clone();
        if all.iter().all(|m| m["last_run"].as_i64().unwrap() > 0) {
            break all;
        }
        assert!(Instant::now() < until, "worker did not run the monitors");
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    let up: Vec<(&str, bool)> = monitors
        .iter()
        .map(|m| (m["name"].as_str().unwrap(), m["last_ok"].as_bool().unwrap()))
        .collect();
    assert_eq!(up, [("app", true), ("closed port", false), ("port", true)]);
    assert_eq!(monitors[0]["uptime24"], 100);
    step("worker runs every monitor; reachable up, closed port down");

    // --- alerts and notifications ---
    let hooks: Arc<Mutex<Vec<String>>> = Default::default();
    let seen = hooks.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hook = format!("http://{}/hook", listener.local_addr().unwrap());
    let router = Router::new().route(
        "/hook",
        post(move |body: String| async move { seen.lock().unwrap().push(body) }),
    );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let got = |needle: &str| hooks.lock().unwrap().iter().any(|h| h.contains(needle));

    let (status, settings) = admin
        .api(
            "PATCH",
            "/api/settings",
            json!({"notify": {"type": "webhook", "url": hook}, "alerts": {"offline_after": 15, "monitor_fails": 1}}),
        )
        .await;
    assert_eq!((status, &settings["notify"]["url"]), (200, &json!("********")));
    assert_eq!(admin.api("POST", "/api/settings/test", json!({})).await.0, 200);
    wait_for("test notification delivered", 5, || got("Suar test")).await;
    wait_for("closed port alert sent", 45, || got("[ALERT] closed port")).await;
    wait_for("offline alert sent", 45, || got("[ALERT] test-box")).await;
    assert_eq!(report(&token).0, 0);
    wait_for("recovery sent", 30, || got("[OK] test-box")).await;
    let (_, alerts) = admin.api("GET", "/api/alerts", json!(null)).await;
    let resolved: Vec<bool> = alerts["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["resolved"].as_bool().unwrap())
        .collect();
    assert!(resolved.contains(&true) && resolved.contains(&false), "{alerts}");
    step("alert history has resolved and open alerts");

    // --- public status page ---
    assert_eq!(anon.get("/api/public").await.0, 404);
    admin
        .api(
            "PATCH",
            "/api/settings",
            json!({"public_status": true, "site_title": "E2E Status"}),
        )
        .await;
    assert_eq!(
        anon.api("GET", "/api/public", json!(null)).await.1["servers"],
        json!([])
    );
    assert_eq!(
        admin
            .api("PATCH", &format!("/api/servers/{id}"), json!({"public": true}))
            .await
            .0,
        200
    );
    let (status, body) = anon.get("/api/public").await;
    assert_eq!(status, 200);
    assert!(body.contains("E2E Status") && body.contains("test-box") && body.contains("closed port"));
    for leak in [
        "hostname",
        "token",
        "kernel",
        "cpu_model",
        "note",
        "127.0.0.1",
        "<b>x</b>",
    ] {
        assert!(!body.contains(leak), "{leak} leaked: {body}");
    }
    assert_eq!(anon.get("/status").await.0, 200);
    step("status page is opt-in and leaks nothing");

    // --- agent installer, served by the dashboard ---
    let (_, script) = anon.get("/install/agent.sh").await;
    assert!(script.contains(&format!("\nURL=\"{url}\"\n")));
    let file = work.path().join("install.sh");
    std::fs::write(&file, &script).unwrap();
    let dir = work.path().join("agent");
    let install = |args: &[&str]| {
        let out = Command::new("bash")
            .arg(&file)
            .args(args)
            .args(["--no-service", "--no-deps", "--insecure", "--dir"])
            .arg(&dir)
            .env_remove("SUAR_AGENT_TOKEN")
            .output()
            .unwrap();
        (
            out.status.code().unwrap(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        )
    };
    let (code, out) = install(&["--token", "spk_wrong"]);
    assert!(
        code == 1 && out.contains("test report failed") && !dir.join("agent.env").exists(),
        "{out}"
    );
    let (_, created) = admin
        .api("POST", "/api/servers", json!({"name": "installer-box"}))
        .await;
    let (code, out) = install(&["--token", created["token"].as_str().unwrap()]);
    assert_eq!(code, 0, "{out}");
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(files, ["agent.env", "suar"]);
    let (_, list) = admin.api("GET", "/api/servers", json!(null)).await;
    assert!(
        list["servers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "installer-box" && s["online"] == true)
    );
    assert_eq!(install(&["--update"]).0, 0);
    assert_eq!(install(&["--uninstall"]).0, 0);
    assert!(!dir.exists());
    step("installer: bad token refused, install, report, update, uninstall");

    // --- delete and shut down ---
    assert_eq!(
        admin.api("DELETE", &format!("/api/servers/{id}"), json!(null)).await.0,
        200
    );
    assert_eq!(
        admin
            .api("GET", &format!("/api/servers/{id}/history"), json!(null))
            .await
            .1["points"],
        json!([])
    );
    rustix::process::kill_process(
        rustix::process::Pid::from_child(&server.0),
        rustix::process::Signal::TERM,
    )
    .unwrap();
    assert!(server.0.wait().unwrap().success(), "clean exit on SIGTERM");
    step("server deleted with its history; SIGTERM exits cleanly");
}
