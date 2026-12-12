#![allow(dead_code)]
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode, header};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use suar::config::Config;
use suar::web::{self, AppState};
use tower::ServiceExt;

pub const EMAIL: &str = "admin@example.com";
pub const PASSWORD: &str = r#"p&ss<word>"1"#;

pub struct TestApp {
    pub state: Arc<AppState>,
    router: Router,
    _dir: tempfile::TempDir,
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: String,
}

impl Reply {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.body))
    }
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
    }
}

/// A browser: remembers cookies and has one network address.
#[derive(Default, Clone)]
pub struct Client {
    pub cookies: BTreeMap<String, String>,
    pub csrf: String,
    pub peer: Option<SocketAddr>,
}

pub fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let rest = &text[text.find(start)? + start.len()..];
    Some(&rest[..rest.find(end)?])
}

impl TestApp {
    pub async fn new(env: &[(&str, &str)]) -> Self {
        let app = Self::empty(env).await;
        suar::auth::create_admin(&app.state.db, EMAIL, PASSWORD).await.unwrap();
        app
    }

    pub async fn empty(env: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let env: BTreeMap<String, String> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let mut config = Config::from_lookup(|k| env.get(k).cloned());
        config.data_dir = dir.path().to_owned();
        let db = suar::db::open(dir.path()).await.unwrap();
        let state = AppState::new(db, config).await.unwrap();
        TestApp {
            router: web::app(state.clone()),
            state,
            _dir: dir,
        }
    }

    pub async fn send(
        &self,
        client: &mut Client,
        method: &str,
        uri: &str,
        headers: &[(&str, &str)],
        body: impl Into<Body>,
    ) -> Reply {
        let mut request = Request::builder().method(method).uri(uri);
        if !client.cookies.is_empty() {
            let jar: Vec<String> = client.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
            request = request.header(header::COOKIE, jar.join("; "));
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(body.into()).unwrap();
        let peer = client.peer.unwrap_or_else(|| "203.0.113.7:5000".parse().unwrap());
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        for cookie in parts.headers.get_all(header::SET_COOKIE) {
            let pair = cookie.to_str().unwrap().split(';').next().unwrap();
            let (name, value) = pair.split_once('=').unwrap();
            if value.is_empty() {
                client.cookies.remove(name);
            } else {
                client.cookies.insert(name.into(), value.into());
            }
        }
        let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        Reply {
            status: parts.status,
            headers: parts.headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        }
    }

    pub async fn get(&self, client: &mut Client, uri: &str) -> Reply {
        self.send(client, "GET", uri, &[], Body::empty()).await
    }

    pub async fn form(&self, client: &mut Client, uri: &str, fields: &[(&str, &str)]) -> Reply {
        let body = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        self.send(
            client,
            "POST",
            uri,
            &[("content-type", "application/x-www-form-urlencoded")],
            body,
        )
        .await
    }

    pub async fn login_token(&self, client: &mut Client) -> String {
        let page = self.get(client, "/login").await;
        between(&page.body, "name=\"csrf\" value=\"", "\"")
            .unwrap_or("")
            .to_owned()
    }

    pub async fn login(&self, client: &mut Client, password: &str, extra: &[(&str, &str)]) -> Reply {
        let token = self.login_token(client).await;
        let mut fields = vec![("csrf", token.as_str()), ("email", EMAIL), ("password", password)];
        fields.extend_from_slice(extra);
        self.form(client, "/login", &fields).await
    }

    /// A signed-in client with the API CSRF token.
    pub async fn admin(&self) -> Client {
        let mut client = Client::default();
        assert_eq!(self.login(&mut client, PASSWORD, &[]).await.status, 302);
        client.csrf = self.get(&mut client, "/api/session").await.json()["csrf"]
            .as_str()
            .unwrap()
            .to_owned();
        client
    }

    pub async fn api(&self, client: &mut Client, method: &str, uri: &str, body: serde_json::Value) -> Reply {
        let csrf = client.csrf.clone();
        let headers = [("x-csrf-token", csrf.as_str()), ("content-type", "application/json")];
        self.send(client, method, uri, &headers, body.to_string()).await
    }
}
