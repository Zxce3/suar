//! Server-side sessions and CSRF tokens. The cookie holds a random id; only its hash is stored.

use crate::db::{Db, random};
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

pub const COOKIE: &str = "suar_session";
/// Signed double-submit cookie protecting the login form, which has no session yet.
pub const LOGIN_COOKIE: &str = "suar_csrf";
pub const LIFETIME: i64 = 24 * 3600;
pub const REMEMBER_LIFETIME: i64 = 30 * 24 * 3600;

pub struct Session {
    pub id_hash: String,
    pub csrf: String,
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(data: &str) -> String {
    hex(&Sha256::digest(data.as_bytes()))
}

/// Returns the cookie value of a new session.
pub async fn create(db: &Db, now: i64, lifetime: i64) -> Result<String, sqlx::Error> {
    let id = hex(&random::<32>());
    sqlx::query("DELETE FROM sessions WHERE expires <= ?")
        .bind(now)
        .execute(db)
        .await?;
    sqlx::query("INSERT INTO sessions (id_hash, csrf, expires) VALUES (?, ?, ?)")
        .bind(sha256_hex(&id))
        .bind(hex(&random::<32>()))
        .bind(now + lifetime)
        .execute(db)
        .await?;
    Ok(id)
}

pub async fn find(db: &Db, id: &str, now: i64) -> Result<Option<Session>, sqlx::Error> {
    let id_hash = sha256_hex(id);
    let row: Option<(String,)> = sqlx::query_as("SELECT csrf FROM sessions WHERE id_hash = ? AND expires > ?")
        .bind(&id_hash)
        .bind(now)
        .fetch_optional(db)
        .await?;
    Ok(row.map(|(csrf,)| Session { id_hash, csrf }))
}

pub async fn destroy(db: &Db, id_hash: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sessions WHERE id_hash = ?")
        .bind(id_hash)
        .execute(db)
        .await?;
    Ok(())
}

/// The key that signs login form tokens, created on first use.
pub async fn secret(db: &Db) -> Result<Vec<u8>, sqlx::Error> {
    sqlx::query("INSERT OR IGNORE INTO secrets (name, value) VALUES ('csrf', ?)")
        .bind(random::<32>().to_vec())
        .execute(db)
        .await?;
    let (value,): (Vec<u8>,) = sqlx::query_as("SELECT value FROM secrets WHERE name = 'csrf'")
        .fetch_one(db)
        .await?;
    Ok(value)
}

fn mac(secret: &[u8], nonce: &str) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(nonce.as_bytes());
    mac
}

pub fn login_token(secret: &[u8]) -> String {
    let nonce = hex(&random::<16>());
    let tag = hex(&mac(secret, &nonce).finalize().into_bytes());
    format!("{nonce}.{tag}")
}

pub fn login_token_valid(secret: &[u8], token: &str) -> bool {
    let Some((nonce, tag)) = token.split_once('.') else {
        return false;
    };
    constant_eq(&hex(&mac(secret, nonce).finalize().into_bytes()), tag)
}

pub fn constant_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |diff, (x, y)| diff | (x ^ y)) == 0
}
