pub mod auth;
pub mod client_ip;
pub mod config;
pub mod db;
pub mod history;
pub mod ingest;
pub mod input;
pub mod loose;
pub mod ratelimit;
pub mod session;
pub mod store;
pub mod views;
pub mod web;

/// Set by `build.rs` from `SUAR_VERSION` or `git describe`.
pub const VERSION: &str = env!("SUAR_VERSION");
