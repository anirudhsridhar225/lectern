use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::{rngs::SysRng, TryRng};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

/// 256-bit random token, base64url (no padding). Used for refresh tokens,
/// authorization codes and email links. Only its `hash()` is stored.
pub fn random_token() -> String {
    let mut b = [0u8; 32];
    SysRng.try_fill_bytes(&mut b).expect("OS random number generator failed");
    URL_SAFE_NO_PAD.encode(b)
}

pub fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// PKCE S256: base64url(sha256(verifier)) == challenge.
pub fn pkce_matches(verifier: &str, challenge: &str) -> bool {
    use subtle_eq::ct_eq;
    let computed = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    ct_eq(computed.as_bytes(), challenge.as_bytes())
}

mod subtle_eq {
    /// Constant-time byte comparison.
    pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
        a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
    }
}

/// Very small email sanity check; real validation is the verification email.
pub fn normalize_email(s: &str) -> Option<String> {
    let s = s.trim().to_lowercase();
    let (local, domain) = s.split_once('@')?;
    (!local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && s.len() <= 254
        && !s.contains(char::is_whitespace))
    .then_some(s)
}

/// Unix time in seconds, for expiry checks.
pub fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

/// Unix time in milliseconds, the timestamp format of the API.
pub fn ms(t: OffsetDateTime) -> i64 {
    (t.unix_timestamp_nanos() / 1_000_000) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_rfc7636_example() {
        assert!(pkce_matches(
            "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        ));
        assert!(!pkce_matches("wrong", "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"));
    }

    #[test]
    fn ms_is_unix_milliseconds() {
        let t = OffsetDateTime::from_unix_timestamp_nanos(1_794_000_000_123_456_789).unwrap();
        assert_eq!(ms(t), 1_794_000_000_123);
        assert_eq!(ms(OffsetDateTime::UNIX_EPOCH), 0);
    }

    #[test]
    fn emails() {
        assert_eq!(normalize_email(" A@Example.com ").as_deref(), Some("a@example.com"));
        assert!(normalize_email("nope").is_none());
        assert!(normalize_email("a@b").is_none());
        assert!(normalize_email("a b@c.d").is_none());
    }
}
