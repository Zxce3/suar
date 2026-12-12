//! Request routing, mirroring the PHP front controller.

mod api;
mod download;
mod pages;

use crate::auth::{self, Error};
use crate::config::Config;
use crate::db::{Db, random};
use crate::session::{self, Session};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Largest request body read; a longer one counts as empty.
const MAX_BODY: usize = 65536;

pub struct AppState {
    pub db: Db,
    pub config: Config,
    secret: Vec<u8>,
    /// Logins are checked one at a time: the limit cannot be raced and Argon2's memory is bounded.
    login_lock: tokio::sync::Mutex<()>,
    pub http: reqwest::Client,
    /// The last built public status. Held while building, so a clear cannot be overtaken.
    public_cache: tokio::sync::Mutex<Option<(Instant, serde_json::Value)>>,
}

impl AppState {
    pub async fn new(db: Db, config: Config) -> Result<Arc<Self>, Error> {
        let secret = session::secret(&db).await?;
        let http = crate::http::json_client()?;
        Ok(Arc::new(AppState {
            db,
            config,
            secret,
            login_lock: Default::default(),
            http,
            public_cache: Default::default(),
        }))
    }

    /// The public page is open to everyone, so it is built at most once per TTL, not per visit.
    /// Only an enabled page is cached.
    pub async fn public_status(&self) -> Result<Option<serde_json::Value>, sqlx::Error> {
        let ttl = Duration::from_secs(self.config.status_cache_ttl);
        let mut cache = self.public_cache.lock().await;
        if let Some((built, status)) = cache.as_ref()
            && built.elapsed() < ttl
        {
            return Ok(Some(status.clone()));
        }
        let status = crate::views::public_status(&self.db, now()).await?;
        *cache = status.clone().filter(|_| !ttl.is_zero()).map(|s| (Instant::now(), s));
        Ok(status)
    }

    pub async fn clear_public_status(&self) {
        *self.public_cache.lock().await = None;
    }
}

/// The application. Serve it with `into_make_service_with_connect_info::<SocketAddr>()`.
pub fn app(state: Arc<AppState>) -> Router {
    Router::new().fallback(handle).with_state(state)
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub(crate) struct Ctx {
    pub state: Arc<AppState>,
    pub method: Method,
    pub path: String,
    pub query: String,
    pub headers: HeaderMap,
    pub peer: SocketAddr,
    pub nonce: String,
    pub session: Option<Session>,
}

impl Ctx {
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
    }

    pub fn cookie(&self, name: &str) -> Option<&str> {
        cookie(&self.headers, name)
    }

    /// Whether the browser reached us over HTTPS (TLS ends at the reverse proxy).
    pub fn https(&self) -> bool {
        self.header("x-forwarded-proto").eq_ignore_ascii_case("https")
    }

    pub fn param(&self, name: &str) -> Option<String> {
        form_urlencoded::parse(self.query.as_bytes())
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    }
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

async fn read_body(body: Body) -> Bytes {
    match tokio::time::timeout(Duration::from_secs(30), axum::body::to_bytes(body, MAX_BODY)).await {
        Ok(Ok(bytes)) => bytes,
        _ => Bytes::new(),
    }
}

pub(crate) fn json(status: StatusCode, value: serde_json::Value) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], value.to_string()).into_response()
}

pub(crate) fn redirect(location: &'static str) -> Response {
    (StatusCode::FOUND, [(header::LOCATION, location)]).into_response()
}

async fn handle(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let nonce = crate::session::hex(&random::<16>());
    let mut ctx = Ctx {
        state,
        method: parts.method,
        path: parts.uri.path().to_owned(),
        query: parts.uri.query().unwrap_or("").to_owned(),
        headers: parts.headers,
        peer,
        nonce,
        session: None,
    };
    let is_api = ctx.path.starts_with("/api/");
    let mut response = match dispatch(&mut ctx, body).await {
        Ok(response) => response,
        Err(e) => {
            eprintln!("request failed: {} {}: {e}", ctx.method, ctx.path);
            json(
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({"error": "Internal Server Error"}),
            )
        }
    };
    let headers = response.headers_mut();
    let csp = format!(
        "default-src 'self'; script-src 'nonce-{}'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        ctx.nonce
    );
    if let Ok(csp) = HeaderValue::from_str(&csp) {
        headers.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    if is_api {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

async fn dispatch(ctx: &mut Ctx, body: Body) -> Result<Response, Error> {
    if let Some(id) = ctx.cookie(session::COOKIE) {
        ctx.session = session::find(&ctx.state.db, id, now()).await?;
    }
    let installed = auth::admin_exists(&ctx.state.db).await?;
    if ctx.path.starts_with("/api/") {
        if !installed {
            return Ok(json(
                StatusCode::SERVICE_UNAVAILABLE,
                serde_json::json!({"error": "Not installed. Run: suar install"}),
            ));
        }
        return api::handle(ctx, body).await;
    }
    if !installed && ctx.path != "/install" {
        return Ok(redirect("/install"));
    }
    match ctx.method {
        Method::GET if ctx.path == "/download/agent" => download::agent(ctx).await,
        Method::GET if ctx.path == "/install/agent.sh" => Ok(download::installer(ctx)),
        Method::GET => pages::get(ctx, installed).await,
        Method::POST => {
            let body = read_body(body).await;
            pages::post(ctx, &body).await
        }
        _ => Ok(json(
            StatusCode::METHOD_NOT_ALLOWED,
            serde_json::json!({"error": "Method not allowed"}),
        )),
    }
}
