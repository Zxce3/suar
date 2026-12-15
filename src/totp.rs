//! Time-based one-time passwords (RFC 6238): SHA-1, six digits, 30 seconds.

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
pub const STEP: i64 = 30;

fn decode(secret: &str) -> Option<Vec<u8>> {
    let (mut bytes, mut buffer, mut bits) = (Vec::new(), 0u32, 0);
    for c in secret.bytes() {
        let value = ALPHABET.iter().position(|&a| a == c.to_ascii_uppercase())?;
        buffer = (buffer << 5) | value as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    (!bytes.is_empty()).then_some(bytes)
}

/// A new 160-bit secret in base32.
pub fn new_secret() -> String {
    crate::db::random::<32>()
        .iter()
        .map(|b| ALPHABET[usize::from(b % 32)] as char)
        .collect()
}

fn hotp(key: &[u8], counter: i64) -> Option<String> {
    let mut mac = Hmac::<Sha1>::new_from_slice(key).ok()?;
    mac.update(&counter.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let at = usize::from(hash[19] & 0x0f);
    let word = u32::from_be_bytes(hash[at..at + 4].try_into().ok()?) & 0x7fff_ffff;
    Some(format!("{:06}", word % 1_000_000))
}

/// The code for the time step holding `now`.
pub fn code(secret: &str, now: i64) -> Option<String> {
    hotp(&decode(secret)?, now / STEP)
}

/// The time step `given` belongs to, allowing one step of clock drift either way.
/// Steps up to `last_used` are refused, so a code works once.
pub fn verify(secret: &str, given: &str, now: i64, last_used: i64) -> Option<i64> {
    let key = decode(secret)?;
    let current = now / STEP;
    (current - 1..=current + 1)
        .filter(|&step| step > last_used)
        .find(|&step| hotp(&key, step).is_some_and(|c| crate::session::constant_eq(&c, given.trim())))
}

#[cfg(test)]
mod tests {
    #[test]
    fn matches_the_rfc_6238_vector() {
        // The ASCII key "12345678901234567890" in base32.
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(super::code(secret, 59).as_deref(), Some("287082"));
        assert_eq!(super::verify(secret, "287082", 59, 0), Some(1));
        assert_eq!(super::verify(secret, "287082", 59, 1), None);
    }
}
