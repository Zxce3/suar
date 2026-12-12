//! The single administrator account.

use crate::db::Db;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

pub const MIN_PASSWORD: usize = 8;

/// Roughly PHP's `FILTER_VALIDATE_EMAIL`: a dotted domain and no spaces or brackets.
pub fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local.len() <= 64
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~.".contains(&b));
    let domain_ok = domain.contains('.')
        && domain.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    local_ok && domain_ok && email.len() <= 254
}

pub fn hash_password(password: &str) -> Result<String, Error> {
    Ok(Argon2::default().hash_password(password.as_bytes())?.to_string())
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|hash| Argon2::default().verify_password(password.as_bytes(), &hash).is_ok())
}

pub async fn admin_exists(db: &Db) -> Result<bool, sqlx::Error> {
    let row: Option<(i64,)> = sqlx::query_as("SELECT id FROM admin").fetch_optional(db).await?;
    Ok(row.is_some())
}

/// Fails if there already is an administrator.
pub async fn create_admin(db: &Db, email: &str, password: &str) -> Result<(), Error> {
    let hash = hash_password(password)?;
    sqlx::query("INSERT INTO admin (id, email, password_hash) VALUES (1, ?, ?)")
        .bind(email)
        .bind(hash)
        .execute(db)
        .await?;
    Ok(())
}

/// Replaces the password, signs out every session and forgets failed logins, so an
/// administrator who is locked out can get back in at once.
pub async fn set_password(db: &Db, password: &str) -> Result<(), Error> {
    let hash = hash_password(password)?;
    let mut tx = db.begin().await?;
    sqlx::query("UPDATE admin SET password_hash = ?")
        .bind(hash)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions").execute(&mut *tx).await?;
    sqlx::query("DELETE FROM login_failures").execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn check_credentials(db: &Db, email: &str, password: &str) -> Result<bool, Error> {
    let row: Option<(String, String)> = sqlx::query_as("SELECT email, password_hash FROM admin")
        .fetch_optional(db)
        .await?;
    let Some((stored_email, hash)) = row else {
        return Ok(false);
    };
    let password = password.to_owned();
    // Verified even for a wrong email, so the timing does not tell whether it matched.
    let verified = tokio::task::spawn_blocking(move || verify_password(&password, &hash)).await?;
    Ok(verified && stored_email.eq_ignore_ascii_case(email))
}
