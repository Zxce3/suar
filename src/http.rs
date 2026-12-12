//! Outgoing HTTP.

/// A client builder: rustls (aws-lc-rs) verifying against the system's certificates.
pub fn builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
}

/// Client for posting JSON: agent reports and notifications. Like curl, it follows no redirects.
pub fn json_client() -> Result<reqwest::Client, reqwest::Error> {
    builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(10))
        .build()
}
