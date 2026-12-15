pub mod agent;
pub mod auth;
pub mod client_ip;
pub mod config;
pub mod db;
pub mod history;
pub mod http;
pub mod ingest;
pub mod input;
pub mod installer;
pub mod loose;
pub mod notify;
pub mod ratelimit;
pub mod session;
pub mod store;
pub mod totp;
pub mod views;
pub mod web;
pub mod worker;

/// Set by `build.rs` from `SUAR_VERSION` or `git describe`.
pub const VERSION: &str = env!("SUAR_VERSION");
