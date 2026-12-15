//! Server-rendered page shells, login and logout.

use super::{Ctx, json, now, redirect};
use crate::auth::{self, Error};
use crate::session::{self, constant_eq};
use crate::{client_ip, ratelimit};
use askama::Template;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "assets/"]
pub(crate) struct Assets;

pub(crate) fn asset(name: &str) -> String {
    let file = Assets::get(name).expect("embedded asset");
    String::from_utf8_lossy(&file.data).into_owned()
}

/// Concatenates the embedded files a page needs; pages without their own file get the shared ones.
fn bundle(folder: &str, shared: &[&str], page: &str, extension: &str) -> String {
    let own = format!("{folder}/{page}.{extension}");
    let mut out = String::new();
    for name in shared {
        out.push_str(&asset(&format!("{folder}/{name}.{extension}")));
    }
    if Assets::get(&own).is_some() {
        out.push_str(&asset(&own));
    }
    out
}

/// Shared files a page needs on top of its own.
fn shared<'a>(base: &[&'a str], page: &str) -> Vec<&'a str> {
    let charts = matches!(page, "server" | "monitors").then_some("chart");
    base.iter().copied().chain(charts).collect()
}

fn styles(page: &str) -> String {
    bundle("css", &shared(&["base", "parts"], page), page, "css")
}

/// One script per page, wrapped so nothing leaks into the global scope.
fn scripts(page: &str) -> String {
    let body = bundle("js", &shared(&["core", "parts"], page), page, "js");
    format!("(() => {{\n'use strict';\n{body}}})();\n")
}

type Links = &'static [(&'static str, &'static str, &'static str)];

const ADMIN_LINKS: Links = &[
    ("dashboard", "/dashboard", "Servers"),
    ("monitors", "/monitors", "Monitors"),
    ("settings", "/settings", "Settings"),
    ("status", "/status", "Status"),
];
const PUBLIC_LINKS: Links = &[("status", "/status", "Status")];

/// What `layout.html` needs on every page.
struct Frame<'a> {
    title: &'static str,
    nonce: &'a str,
    csrf: Option<&'a str>,
    active: &'a str,
    /// Picks the page's own stylesheet and script.
    page: &'a str,
}

macro_rules! page_template {
    ($name:ident, $file:literal $(, $field:ident : $ty:ty)*) => {
        #[derive(Template)]
        #[template(path = $file)]
        struct $name<'a> {
            title: &'a str,
            nonce: &'a str,
            csrf: Option<&'a str>,
            active: &'a str,
            links: Links,
            version: &'a str,
            theme_js: String,
            css: String,
            app_js: String,
            $($field: $ty,)*
        }
    };
}

page_template!(AppPage, "app.html", page: &'a str);
page_template!(LoginPage, "login.html", login_csrf: &'a str, error: &'a str, two_factor: bool);
page_template!(InstallPage, "install.html");
page_template!(NotFoundPage, "404.html");

macro_rules! render {
    ($name:ident, $frame:expr, $status:expr $(, $field:ident : $value:expr)*) => {{
        let frame = $frame;
        let template = $name {
            title: frame.title,
            nonce: frame.nonce,
            csrf: frame.csrf,
            active: frame.active,
            links: if frame.csrf.is_some() { ADMIN_LINKS } else { PUBLIC_LINKS },
            version: crate::VERSION,
            theme_js: asset("theme.js"),
            css: styles(frame.page),
            app_js: scripts(frame.page),
            $($field: $value,)*
        };
        let html = template.render()?;
        ($status, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response()
    }};
}

fn frame<'a>(ctx: &'a Ctx, title: &'static str) -> Frame<'a> {
    let path = ctx.path.trim_matches('/');
    Frame {
        title,
        nonce: &ctx.nonce,
        csrf: ctx.session.as_ref().map(|s| s.csrf.as_str()),
        active: if path == "server" { "dashboard" } else { path },
        page: path,
    }
}

fn set_cookie(response: &mut Response, ctx: &Ctx, name: &str, value: &str, max_age: Option<i64>) {
    let mut cookie = format!("{name}={value}; Path=/; HttpOnly; SameSite=Strict");
    if let Some(seconds) = max_age {
        cookie.push_str(&format!("; Max-Age={seconds}"));
    }
    if ctx.https() {
        cookie.push_str("; Secure");
    }
    if let Ok(cookie) = HeaderValue::from_str(&cookie) {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
}

/// The login form, reusing the visitor's form token so several tabs keep working.
async fn login_page(ctx: &Ctx, status: StatusCode, error: &str) -> Result<Response, Error> {
    let two_factor = auth::totp_enabled(&ctx.state.db).await?;
    let existing = ctx
        .cookie(session::LOGIN_COOKIE)
        .filter(|token| session::login_token_valid(&ctx.state.secret, token));
    let token = existing.map_or_else(|| session::login_token(&ctx.state.secret), str::to_owned);
    let mut response =
        render!(LoginPage, frame(ctx, "Login"), status, login_csrf: &token, error: error, two_factor: two_factor);
    if existing.is_none() {
        set_cookie(&mut response, ctx, session::LOGIN_COOKIE, &token, None);
    }
    Ok(response)
}

pub(super) async fn get(ctx: &Ctx, installed: bool) -> Result<Response, Error> {
    let signed_in = ctx.session.is_some();
    // Legacy ?dashboard / ?login on the root path.
    if ctx.path == "/" && ctx.query == "dashboard" {
        return Ok(redirect(if signed_in { "/dashboard" } else { "/login" }));
    }
    if ctx.path == "/" && ctx.query == "login" {
        return Ok(redirect(if signed_in { "/dashboard" } else { "/login" }));
    }
    if ctx.path == "/install" && installed {
        return Ok(redirect("/"));
    }
    let page = ctx.path.trim_matches('/');
    let (name, title) = match page {
        "dashboard" => ("dashboard", "Servers"),
        "server" => ("server", "Server"),
        "monitors" => ("monitors", "Monitors"),
        "settings" => ("settings", "Settings"),
        "status" => ("status", "Status"),
        "login" if signed_in => return Ok(redirect("/dashboard")),
        "login" => return login_page(ctx, StatusCode::OK, "").await,
        "install" => return Ok(render!(InstallPage, frame(ctx, "Set up"), StatusCode::OK)),
        "" => return Ok(redirect(if signed_in { "/dashboard" } else { "/status" })),
        _ => {
            return Ok(render!(
                NotFoundPage,
                frame(ctx, "Page not found"),
                StatusCode::NOT_FOUND
            ));
        }
    };
    if name != "status" && !signed_in {
        return Ok(redirect("/login"));
    }
    Ok(render!(AppPage, frame(ctx, title), StatusCode::OK, page: name))
}

pub(super) async fn post(ctx: &Ctx, body: &[u8]) -> Result<Response, Error> {
    let form: Vec<(String, String)> = form_urlencoded::parse(body).into_owned().collect();
    let field = |name: &str| form.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.as_str());

    if ctx.param("logout").is_some() {
        let mut response = redirect("/login");
        if let Some(session) = &ctx.session
            && constant_eq(field("csrf").unwrap_or(""), &session.csrf)
        {
            session::destroy(&ctx.state.db, &session.id_hash).await?;
            set_cookie(&mut response, ctx, session::COOKIE, "", Some(0));
        }
        return Ok(response);
    }
    match ctx.path.as_str() {
        "/install" => Ok(json(
            StatusCode::FORBIDDEN,
            serde_json::json!({"error": "Web installation is disabled. Run: suar install"}),
        )),
        "/login" => {
            let token = field("csrf").unwrap_or("");
            let genuine = ctx.cookie(session::LOGIN_COOKIE).is_some_and(|c| constant_eq(c, token))
                && session::login_token_valid(&ctx.state.secret, token);
            if !genuine {
                return login_page(ctx, StatusCode::BAD_REQUEST, "Your session expired. Please try again.").await;
            }
            let email = field("email").filter(|e| auth::valid_email(e)).unwrap_or("");
            let code = field("code").unwrap_or("");
            login(
                ctx,
                email,
                field("password").unwrap_or(""),
                code,
                field("remember").is_some(),
            )
            .await
        }
        _ => Ok(json(
            StatusCode::NOT_FOUND,
            serde_json::json!({"message": "Invalid POST request"}),
        )),
    }
}

async fn login(ctx: &Ctx, email: &str, password: &str, code: &str, remember: bool) -> Result<Response, Error> {
    let (db, config) = (&ctx.state.db, &ctx.state.config);
    let forwarded = ctx
        .headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok());
    let ip = client_ip::client_ip(
        ctx.peer.ip(),
        forwarded.collect::<Vec<_>>().into_iter(),
        &config.trusted_proxies,
    );
    let _one_at_a_time = ctx.state.login_lock.lock().await;
    let now = now();

    let wait = ratelimit::retry_after(db, config, ip, email, now).await?;
    if wait > 0 {
        let minutes = (wait + 59) / 60;
        let message = format!("Too many failed attempts. Try again in {minutes} minute(s).");
        let mut response = login_page(ctx, StatusCode::TOO_MANY_REQUESTS, &message).await?;
        response.headers_mut().insert(header::RETRY_AFTER, wait.into());
        return Ok(response);
    }
    let password_ok = auth::check_credentials(db, email, password).await?;
    if !password_ok || !auth::check_totp(db, code, now).await? {
        ratelimit::record_failure(db, config, ip, email, now).await?;
        let message = if auth::totp_enabled(db).await? {
            "Invalid email, password or code."
        } else {
            "Invalid email or password."
        };
        return login_page(ctx, StatusCode::UNAUTHORIZED, message).await;
    }
    ratelimit::clear_account(db, email).await?;
    if let Some(old) = &ctx.session {
        session::destroy(db, &old.id_hash).await?;
    }
    let lifetime = if remember {
        session::REMEMBER_LIFETIME
    } else {
        session::LIFETIME
    };
    let id = session::create(db, now, lifetime).await?;
    let mut response = redirect("/dashboard");
    set_cookie(&mut response, ctx, session::COOKIE, &id, remember.then_some(lifetime));
    set_cookie(&mut response, ctx, session::LOGIN_COOKIE, "", Some(0));
    Ok(response)
}
