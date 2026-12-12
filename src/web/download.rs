//! What a new server fetches from the dashboard: the installer and the agent binary.

use super::{Ctx, json};
use crate::auth::Error;
use crate::installer;
use axum::body::Body;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use tokio_util::io::ReaderStream;

pub(super) fn installer(ctx: &Ctx) -> Response {
    let url = installer::base_url(ctx.header("host"), ctx.https());
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        installer::script(&url, crate::VERSION),
    )
        .into_response()
}

/// The agent is this very binary, so it only fits machines of the same architecture.
pub(super) async fn agent(ctx: &Ctx) -> Result<Response, Error> {
    if ctx.param("arch").is_some_and(|arch| arch != installer::host_arch()) {
        return Ok(json(
            StatusCode::NOT_FOUND,
            serde_json::json!({"error": "No agent for this architecture"}),
        ));
    }
    // The running binary, even if the file on disk has since been replaced.
    let file = tokio::fs::File::open("/proc/self/exe").await?;
    let length = file.metadata().await?.len();
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"suar\"".to_owned()),
            (header::CONTENT_LENGTH, length.to_string()),
        ],
        Body::from_stream(ReaderStream::new(file)),
    )
        .into_response())
}
