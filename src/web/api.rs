//! JSON API under /api/*. Agents authenticate with their token, /api/public is open (when
//! enabled), everything else needs a session and, for writes, the CSRF header.

use super::{Ctx, json};
use crate::auth::Error;
use crate::session::constant_eq;
use axum::body::Body;
use axum::http::{Method, StatusCode};
use axum::response::Response;
use serde_json::json as j;

pub(super) async fn handle(ctx: &Ctx, _body: Body) -> Result<Response, Error> {
    let mut segments = ctx.path["/api/".len()..].split('/').filter(|s| !s.is_empty());
    let resource = segments.next().unwrap_or("");

    let Some(session) = &ctx.session else {
        return Ok(json(StatusCode::UNAUTHORIZED, j!({"error": "Unauthorized"})));
    };
    if ctx.method != Method::GET && !constant_eq(ctx.header("x-csrf-token"), &session.csrf) {
        return Ok(json(StatusCode::FORBIDDEN, j!({"error": "Invalid CSRF token"})));
    }
    if ctx.method == Method::GET && resource == "session" {
        return Ok(json(StatusCode::OK, j!({"csrf": session.csrf, "version": crate::VERSION})));
    }
    Ok(json(StatusCode::NOT_FOUND, j!({"error": "Not found"})))
}
