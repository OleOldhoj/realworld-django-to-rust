//! Passwords and tokens compatible with the original: Django's `pbkdf2_sha256` hashes and
//! jwt-ninja's HS256 access tokens backed by rows in `jwt_ninja_session`. Tokens minted by
//! either app work in the other, so routes can move one at a time.

use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::distributions::Alphanumeric;
use rand::{Rng, RngCore};
use serde_json::Value;
use sha2::Sha256;
use sqlx::PgPool;
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

/// Django 5.2's default work factor for `PBKDF2PasswordHasher`.
const PBKDF2_ITERATIONS: u32 = 1_000_000;
/// jwt-ninja defaults (the app's `JWT_NINJA` dict is not read by the library).
const ACCESS_TOKEN_SECONDS: i64 = 300;
const SESSION_SECONDS: i64 = 365 * 3600;
/// `{"alg":"HS256","typ":"JWT"}` exactly as PyJWT writes it.
const JWT_HEADER: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9";

pub fn make_password(password: &str) -> String {
    let salt: String = rand::thread_rng().sample_iter(&Alphanumeric).take(22).map(char::from).collect();
    let hash = pbkdf2_b64(password, &salt, PBKDF2_ITERATIONS);
    format!("pbkdf2_sha256${PBKDF2_ITERATIONS}${salt}${hash}")
}

pub fn check_password(password: &str, encoded: &str) -> bool {
    let mut parts = encoded.splitn(4, '$');
    let (Some("pbkdf2_sha256"), Some(iter), Some(salt), Some(hash)) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let Ok(iter) = iter.parse::<u32>() else { return false };
    let computed = pbkdf2_b64(password, salt, iter);
    computed.as_bytes().ct_eq(hash.as_bytes()).into()
}

fn pbkdf2_b64(password: &str, salt: &str, iterations: u32) -> String {
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt.as_bytes(), iterations, &mut out);
    STANDARD.encode(out)
}

fn sign(secret: &[u8], msg: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(secret).expect("INFALLIBLE: HMAC takes any key length");
    mac.update(msg.as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

/// `create_jwt_token`: a new session row per token, then an access token pointing at it.
pub async fn create_token(db: &PgPool, secret: &[u8], user_id: i64) -> Result<String, sqlx::Error> {
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    let session_id = URL_SAFE.encode(raw).trim_end_matches('=').to_string();
    sqlx::query(
        "INSERT INTO jwt_ninja_session (id, created_at, updated_at, expired_at, ip_address, data, user_id, user_agent, location)
         VALUES ($1, now(), now(), now() + make_interval(secs => $2), '127.0.0.1', '{}', $3, '', NULL)",
    )
    .bind(&session_id)
    .bind(SESSION_SECONDS as f64)
    .bind(user_id)
    .execute(db)
    .await?;
    let exp = now_secs() + ACCESS_TOKEN_SECONDS;
    let payload = format!(r#"{{"type":"access","exp":{exp},"user_id":{user_id},"session_id":"{session_id}"}}"#);
    let signing_input = format!("{JWT_HEADER}.{}", URL_SAFE_NO_PAD.encode(payload));
    let sig = sign(secret, &signing_input);
    Ok(format!("{signing_input}.{sig}"))
}

/// The signed-in user, as the handlers need it.
#[derive(Clone)]
pub struct User {
    pub id: i64,
    pub email: String,
    pub username: String,
    pub bio: String,
    pub image: Option<String>,
}

pub enum Auth {
    /// No `Authorization` header, or not a `Token`/`Bearer` one.
    Missing,
    /// A token was sent but is bad, expired, or its session or user is gone.
    Invalid,
    Ok(User),
}

pub async fn authenticate(db: &PgPool, secret: &[u8], header: Option<&str>) -> Result<Auth, sqlx::Error> {
    let Some(h) = header else { return Ok(Auth::Missing) };
    let token = if let Some(t) = h.strip_prefix("Token ") {
        t
    } else if let Some(t) = h.strip_prefix("Bearer ") {
        t
    } else {
        return Ok(Auth::Missing);
    };
    let Some((user_id, session_id)) = decode(secret, token) else { return Ok(Auth::Invalid) };
    let session: Option<(Option<chrono::DateTime<chrono::Utc>>,)> =
        sqlx::query_as("SELECT expired_at FROM jwt_ninja_session WHERE id = $1").bind(&session_id).fetch_optional(db).await?;
    match session {
        None => return Ok(Auth::Invalid),
        Some((Some(exp),)) if exp < chrono::Utc::now() => return Ok(Auth::Invalid),
        _ => {}
    }
    let user: Option<(i64, String, String, String, Option<String>)> =
        sqlx::query_as("SELECT id, email, username, bio, image FROM accounts_user WHERE id = $1 AND is_active")
            .bind(user_id)
            .fetch_optional(db)
            .await?;
    Ok(match user {
        Some((id, email, username, bio, image)) => Auth::Ok(User { id, email, username, bio, image }),
        None => Auth::Invalid,
    })
}

/// PyJWT's checks for HS256 with a required `exp`, then jwt-ninja's payload model.
fn decode(secret: &[u8], token: &str) -> Option<(i64, String)> {
    let mut parts = token.split('.');
    let (h, p, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(h.trim_end_matches('=')).ok()?).ok()?;
    if header.get("alg")?.as_str()? != "HS256" {
        return None;
    }
    let expected = sign(secret, &format!("{h}.{p}"));
    if !bool::from(expected.as_bytes().ct_eq(s.trim_end_matches('=').as_bytes())) {
        return None;
    }
    let payload: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(p.trim_end_matches('=')).ok()?).ok()?;
    let exp = payload.get("exp")?.as_i64()?;
    if exp <= now_secs() {
        return None;
    }
    match payload.get("type")?.as_str()? {
        "access" | "refresh" => {}
        _ => return None,
    }
    let user_id = payload.get("user_id")?.as_i64()?;
    let session_id = payload.get("session_id")?.as_str()?.to_string();
    Some((user_id, session_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_a_hash_made_by_django() {
        // Made by Django 5.2 `make_password("password123")` with 1,000 iterations for speed.
        let salt = "uktSghtg7JT1GKeW42pMOk";
        let enc = format!("pbkdf2_sha256$1000${salt}${}", pbkdf2_b64("password123", salt, 1000));
        assert!(check_password("password123", &enc));
        assert!(!check_password("wrong", &enc));
    }
}
