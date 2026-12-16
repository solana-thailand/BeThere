//! Trusting a request from the badge app: the badge server's signature, our
//! app id, a fresh time and an unseen request id (solana-os `docs/LUA_API.md`,
//! "What your server receives"). The replay claim is one D1 statement, so two
//! copies arriving together cannot both pass.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use axum::http::{HeaderMap, Uri};
use worker::D1Database;

use super::wire;

/// Where the badge server publishes its request-signing key.
pub const BADGE_KEY_URL: &str = "https://badge-api.solana.com/api/http/key";
const KEY_REFETCH_MS: i64 = 60_000;

/// The badge behind a trusted request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadgeCaller {
    pub badge_id: String,
    pub badge_user: String,
}

/// Why a request was not trusted. Never echoes header values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadgeAuthError {
    MissingHeaders,
    WrongApp,
    Stale,
    UnknownKey,
    BadSignature,
    Replay,
    Backend(String),
}

impl BadgeAuthError {
    /// Text for the badge. Plain words: no URLs (the error redactor).
    pub fn message(&self) -> &'static str {
        match self {
            Self::MissingHeaders => "Not a signed badge request",
            Self::WrongApp => "This endpoint is for the bethere badge app",
            Self::Stale => "Badge clock is more than a minute off",
            Self::UnknownKey => "Unknown badge signing key",
            Self::BadSignature => "Badge signature check failed",
            Self::Replay => "This badge request was already used",
            Self::Backend(_) => "Could not check the badge request",
        }
    }
}

/// The URL as the badge sent it. The Workers runtime hands axum an absolute
/// URI; a relative one (tests) is put on `server_url`.
pub fn request_url(uri: &Uri, server_url: &str) -> String {
    match uri.scheme() {
        Some(_) => uri.to_string(),
        None => format!(
            "{}{}",
            server_url.trim_end_matches('/'),
            uri.path_and_query().map_or("/", |p| p.as_str())
        ),
    }
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}

/// The checks that need no key or I/O. `Ok`: the signed text and the key id.
pub fn precheck(
    headers: &HeaderMap,
    method: &str,
    url: &str,
    body: &[u8],
    now_ms: i64,
) -> Result<(String, String, BadgeCaller), BadgeAuthError> {
    let app = header(headers, "x-badge-app");
    let badge_id = header(headers, "x-badge-id");
    let badge_user = header(headers, "x-badge-user");
    let time = header(headers, "x-badge-time");
    let request_id = header(headers, "x-badge-request");
    let key_id = header(headers, "x-badge-key");
    if [badge_id, time, request_id, key_id]
        .iter()
        .any(|v| v.is_empty())
        || header(headers, "x-badge-signature").is_empty()
    {
        return Err(BadgeAuthError::MissingHeaders);
    }
    if app != wire::APP_ID {
        return Err(BadgeAuthError::WrongApp);
    }
    if !wire::token_ok(badge_id) || !wire::token_ok(request_id) || badge_user.len() > 128 {
        return Err(BadgeAuthError::MissingHeaders);
    }
    match time.parse::<i64>() {
        Ok(t) if wire::time_fresh(t, now_ms) => {}
        _ => return Err(BadgeAuthError::Stale),
    }
    let body_hash = wire::sha256_hex(body);
    let text = wire::http_signed_text(&wire::SignedRequest {
        method,
        url,
        body_sha256_hex: &body_hash,
        app,
        badge_id,
        badge_user,
        time_ms: time,
        request_id,
    });
    Ok((
        text,
        key_id.to_string(),
        BadgeCaller {
            badge_id: badge_id.to_string(),
            badge_user: badge_user.to_string(),
        },
    ))
}

thread_local! {
    static KEYS: RefCell<HashMap<String, [u8; 32]>> = RefCell::new(HashMap::new());
    static LAST_FETCH_MS: Cell<i64> = const { Cell::new(0) };
}

#[derive(serde::Deserialize)]
struct KeyDoc {
    id: String,
    key: String,
}

async fn fetch_key() -> Result<(), String> {
    let mut resp = worker::Fetch::Url(
        BADGE_KEY_URL
            .parse()
            .map_err(|e| format!("badge key url: {e}"))?,
    )
    .send()
    .await
    .map_err(|e| format!("badge key fetch: {e:?}"))?;
    let doc: KeyDoc = resp
        .json()
        .await
        .map_err(|e| format!("badge key json: {e:?}"))?;
    let key = wire::key_from_b64(&doc.key).ok_or("badge key is not 32 bytes")?;
    KEYS.with(|k| k.borrow_mut().insert(doc.id, key));
    Ok(())
}

/// The badge server key `key_id`, fetched when unknown (at most once a minute
/// per isolate, so a stream of made-up ids cannot hammer the badge server).
async fn badge_key(key_id: &str, now_ms: i64) -> Option<[u8; 32]> {
    if let Some(k) = KEYS.with(|k| k.borrow().get(key_id).copied()) {
        return Some(k);
    }
    if now_ms - LAST_FETCH_MS.with(Cell::get) < KEY_REFETCH_MS {
        return None;
    }
    LAST_FETCH_MS.with(|c| c.set(now_ms));
    if let Err(e) = fetch_key().await {
        tracing::warn!(error = %e, "badge key fetch failed");
        LAST_FETCH_MS.with(|c| c.set(0));
    }
    KEYS.with(|k| k.borrow().get(key_id).copied())
}

/// Trust a badge request, or say why not.
pub async fn verify(
    db: &D1Database,
    headers: &HeaderMap,
    method: &str,
    url: &str,
    body: &[u8],
    now_ms: i64,
) -> Result<BadgeCaller, BadgeAuthError> {
    let (text, key_id, caller) = precheck(headers, method, url, body, now_ms)?;
    let key = badge_key(&key_id, now_ms)
        .await
        .ok_or(BadgeAuthError::UnknownKey)?;
    if !wire::verify_ed25519(&key, text.as_bytes(), header(headers, "x-badge-signature")) {
        return Err(BadgeAuthError::BadSignature);
    }
    let request_id = header(headers, "x-badge-request");
    match super::db::claim_request(db, request_id, now_ms).await {
        Ok(true) => Ok(caller),
        Ok(false) => Err(BadgeAuthError::Replay),
        Err(e) => Err(BadgeAuthError::Backend(e)),
    }
}
