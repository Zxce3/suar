pub mod auth;
pub mod config;
pub mod db;
pub mod loose;

/// Set by `build.rs` from `SUAR_VERSION` or `git describe`.
pub const VERSION: &str = env!("SUAR_VERSION");
