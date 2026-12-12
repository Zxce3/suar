//! Failed logins are counted per client address (`login_max`) and per account (four times that, so
//! one account cannot be brute-forced from many addresses but a handful of tries cannot lock the
//! admin out). Only hashes are stored.

use crate::config::Config;
use crate::db::Db;
use crate::session::sha256_hex;
use std::net::IpAddr;

const MAX_ROWS: i64 = 10_000;

fn account_key(email: &str) -> String {
    format!("acct:{}", sha256_hex(&email.trim().to_lowercase()))
}

fn keys(cfg: &Config, ip: IpAddr, email: &str) -> [(String, i64); 2] {
    [
        (format!("ip:{}", sha256_hex(&ip.to_string())), cfg.login_max),
        (account_key(email), cfg.login_max * 4),
    ]
}

/// Seconds until this client may try again, 0 when it may try now.
pub async fn retry_after(db: &Db, cfg: &Config, ip: IpAddr, email: &str, now: i64) -> Result<i64, sqlx::Error> {
    let mut wait = 0;
    for (key, limit) in keys(cfg, ip, email) {
        // The failure that put the key over its limit; it is free again once that leaves the window.
        let blocking: Option<(i64,)> =
            sqlx::query_as("SELECT ts FROM login_failures WHERE key = ? AND ts > ? ORDER BY ts DESC LIMIT 1 OFFSET ?")
                .bind(key)
                .bind(now - cfg.login_window)
                .bind(limit - 1)
                .fetch_optional(db)
                .await?;
        if let Some((ts,)) = blocking {
            wait = wait.max(ts + cfg.login_window - now);
        }
    }
    Ok(wait)
}

pub async fn record_failure(db: &Db, cfg: &Config, ip: IpAddr, email: &str, now: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM login_failures WHERE ts <= ?")
        .bind(now - cfg.login_window)
        .execute(db)
        .await?;
    for (key, _) in keys(cfg, ip, email) {
        sqlx::query("INSERT INTO login_failures (key, ts) VALUES (?, ?)")
            .bind(key)
            .bind(now)
            .execute(db)
            .await?;
    }
    sqlx::query("DELETE FROM login_failures WHERE rowid <= (SELECT max(rowid) FROM login_failures) - ?")
        .bind(MAX_ROWS)
        .execute(db)
        .await?;
    Ok(())
}

/// After a successful login the account starts over; the address counter keeps decaying.
pub async fn clear_account(db: &Db, email: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM login_failures WHERE key = ?")
        .bind(account_key(email))
        .execute(db)
        .await?;
    Ok(())
}
