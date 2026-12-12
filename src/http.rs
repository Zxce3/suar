//! Outgoing HTTP.

/// A client builder with the rustls crypto provider in place.
pub fn builder() -> reqwest::ClientBuilder {
    // Fails only when a provider is already installed.
    let _ = rustls::crypto::ring::default_provider().install_default();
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
