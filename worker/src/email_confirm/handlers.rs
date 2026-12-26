//! HTTP for plan 054.
//!
//! Authed (take `Extension<Claims>`, so they sit in the authed router):
//! - `POST /api/auth/email-confirm/send`   {email, replace}
//! - `POST /api/auth/email-confirm/code`   {email, code}
//! - `GET  /api/auth/email-confirm/status`
//!
//! Public (the link token is the proof):
//! - `GET  /api/public/email-confirm?t=`   what the confirm page shows
//! - `POST /api/public/email-confirm`      {t}: the person pressed Confirm
//!
//! The link is never confirmed by a GET: mail scanners open links on their
//! own, and an automatic confirm would bind a wallet to a stranger's email.

use axum::{
    Extension, Json,
    extract::Query,
    http::{HeaderMap, HeaderValue, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use event_checkin_domain::models::auth::Claims;
use event_checkin_domain::models::error::AppError;

use super::flow::{self, SendFailure};
use super::secret::{self, SecretKind};
use super::store;
use crate::error::{ApiOk, WorkerError};
use crate::state::{AppState, RequestState};

/// The wallet a session proved by signing in, if it is a wallet session.
fn session_wallet(claims: &Claims) -> Option<String> {
    let sub = claims.sub.trim();
    crate::solana::validate_wallet_address(sub)
        .ok()
        .map(|_| sub.to_string())
}

fn require_wallet(claims: &Claims) -> Result<String, WorkerError> {
    session_wallet(claims).ok_or_else(|| {
        AppError::Forbidden("sign in with your wallet to confirm an email".into()).into()
    })
}

fn require_db(state: &AppState) -> Result<&worker::D1Database, WorkerError> {
    state
        .d1
        .as_deref()
        .ok_or_else(|| AppError::Internal("D1 database not configured".into()).into())
}

fn clean_email(raw: &str) -> Result<String, WorkerError> {
    let email = raw.trim().to_lowercase();
    match event_checkin_domain::validation::is_plausible_email(&email) {
        true => Ok(email),
        false => Err(AppError::Validation("please enter a valid email".into()).into()),
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ── send ────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct SendRequest {
    pub email: String,
    /// The person agreed to replace the wallet linked to this email now.
    #[serde(default)]
    pub replace: bool,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SendResponse {
    Sent,
    /// The email is linked to another wallet; ask before replacing it.
    NeedsReplace {
        linked_wallet: String,
    },
    /// Already linked to this wallet: nothing to do.
    AlreadyConfirmed,
}

#[worker::send]
pub async fn send(
    RequestState(state): RequestState,
    Extension(claims): Extension<Claims>,
    Json(body): Json<SendRequest>,
) -> Result<ApiOk<SendResponse>, WorkerError> {
    let wallet = require_wallet(&claims)?;
    let email = clean_email(&body.email)?;
    let db = require_db(&state)?;
    match store::linked_wallet(db, &email)
        .await
        .map_err(AppError::Internal)?
    {
        Some(linked) if linked.eq_ignore_ascii_case(&wallet) => {
            return Ok(ApiOk::new(SendResponse::AlreadyConfirmed));
        }
        Some(linked) if !body.replace => {
            return Ok(ApiOk::new(SendResponse::NeedsReplace {
                linked_wallet: secret::short_wallet(&linked),
            }));
        }
        _ => {}
    }
    match flow::send(&state, &email, &wallet, "", "").await {
        Ok(()) => Ok(ApiOk::new(SendResponse::Sent)),
        Err(SendFailure::Limited(r)) => Err(AppError::Validation(r.message().into()).into()),
        Err(e) => {
            tracing::error!(attendee_fingerprint = %state.log_fingerprint(&email), reason = %e.log_code(), "email confirmation send failed");
            Err(
                AppError::Internal("could not send the confirmation mail, try again later".into())
                    .into(),
            )
        }
    }
}

// ── the confirm page (public) ───────────────────────────────────────

#[derive(Deserialize)]
pub struct LinkQuery {
    #[serde(default)]
    pub t: String,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    Open,
    Confirmed,
    Expired,
    Unknown,
}

#[derive(Serialize, Debug)]
pub struct LinkInfo {
    pub state: LinkState,
    pub event_name: String,
    pub wallet: String,
    pub email: String,
    /// The wallet this confirmation would replace, if any (short form).
    pub replaces: Option<String>,
}

fn unknown_link() -> LinkInfo {
    LinkInfo {
        state: LinkState::Unknown,
        event_name: String::new(),
        wallet: String::new(),
        email: String::new(),
        replaces: None,
    }
}

fn link_hash(state: &AppState, token: &str) -> Option<String> {
    secret::is_token_shaped(token).then(|| {
        secret::keyed_hash(
            &secret::hash_key(&state.config.jwt_secret),
            SecretKind::Link,
            &token.to_ascii_lowercase(),
        )
    })
}

#[worker::send]
pub async fn link_info(
    RequestState(state): RequestState,
    Query(q): Query<LinkQuery>,
) -> Result<ApiOk<LinkInfo>, WorkerError> {
    let db = require_db(&state)?;
    let Some(hash) = link_hash(&state, q.t.trim()) else {
        return Ok(ApiOk::new(unknown_link()));
    };
    let Some(view) = store::peek_link(db, &hash)
        .await
        .map_err(AppError::Internal)?
    else {
        return Ok(ApiOk::new(unknown_link()));
    };
    let link_state = match (view.confirmed, view.expires_ms > now_ms()) {
        (true, _) => LinkState::Confirmed,
        (false, false) => LinkState::Expired,
        (false, true) => LinkState::Open,
    };
    let replaces = match link_state {
        LinkState::Open => store::linked_wallet(db, &view.email)
            .await
            .unwrap_or(None)
            .filter(|w| !w.eq_ignore_ascii_case(&view.wallet))
            .map(|w| secret::short_wallet(&w)),
        _ => None,
    };
    Ok(ApiOk::new(LinkInfo {
        state: link_state,
        event_name: view.event_name,
        wallet: secret::short_wallet(&view.wallet),
        email: crate::handlers::attendee::mask_email(&view.email),
        replaces,
    }))
}

#[derive(Deserialize)]
pub struct ConfirmRequest {
    pub t: String,
}

#[derive(Serialize, Debug)]
pub struct Confirmed {
    pub confirmed: bool,
}

#[worker::send]
pub async fn confirm_link(
    RequestState(state): RequestState,
    Json(body): Json<ConfirmRequest>,
) -> Result<ApiOk<Confirmed>, WorkerError> {
    let db = require_db(&state)?;
    let refused = || -> WorkerError {
        AppError::Validation("this link was already used or has expired".into()).into()
    };
    let hash = link_hash(&state, body.t.trim()).ok_or_else(refused)?;
    let (email, wallet) = store::consume_link(db, &hash, now_ms())
        .await
        .map_err(AppError::Internal)?
        .ok_or_else(refused)?;
    flow::finish(&state, db, &email, &wallet)
        .await
        .map_err(AppError::Internal)?;
    Ok(ApiOk::new(Confirmed { confirmed: true }))
}

// ── the typed code ──────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct CodeRequest {
    pub email: String,
    pub code: String,
}

#[worker::send]
pub async fn confirm_code(
    RequestState(state): RequestState,
    Extension(claims): Extension<Claims>,
    Json(body): Json<CodeRequest>,
) -> Result<Response, WorkerError> {
    let wallet = require_wallet(&claims)?;
    let email = clean_email(&body.email)?;
    let db = require_db(&state)?;
    let wrong = || -> WorkerError {
        AppError::Validation("that code is not right or has expired, send a new one".into()).into()
    };
    let code = secret::normalize_code(&body.code).ok_or_else(wrong)?;
    let open = store::latest_open(db, &wallet, &email)
        .await
        .map_err(AppError::Internal)?
        .ok_or_else(wrong)?;
    let now = now_ms();
    if open.attempts >= secret::MAX_CODE_ATTEMPTS || open.expires_ms <= now {
        return Err(wrong());
    }
    let typed = secret::keyed_hash(
        &secret::hash_key(&state.config.jwt_secret),
        SecretKind::Code,
        &code,
    );
    if !crate::crypto::constant_time_eq(typed.as_bytes(), open.code_hash.as_bytes()) {
        let _ = store::count_miss(db, &open.id).await;
        return Err(wrong());
    }
    let (email, wallet) = store::consume_code(db, &open.id, now)
        .await
        .map_err(AppError::Internal)?
        .ok_or_else(wrong)?;
    flow::finish(&state, db, &email, &wallet)
        .await
        .map_err(AppError::Internal)?;
    verified_session(&state, &email, &wallet).await
}

// ── status: the open page asks, and gets a verified session ────────
//
// The page that registered polls this while the person confirms from the
// mail, possibly on another device.

#[derive(Serialize, Debug)]
pub struct StatusResponse {
    pub confirmed: bool,
    pub email: Option<String>,
    /// A fresh session with `email_verified`; the SPA stores it like the
    /// wallet sign-in token.
    pub token: Option<String>,
}

async fn verified_session(
    state: &AppState,
    email: &str,
    wallet: &str,
) -> Result<Response, WorkerError> {
    let token = crate::crypto::create_verified_email_jwt(email, wallet, &state.config.jwt_secret)
        .await
        .map_err(AppError::Internal)?;
    let cookie = format!(
        "event_checkin_token={token}; HttpOnly; Secure; SameSite=Lax; Path=/api; Max-Age=86400"
    );
    let mut headers = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        headers.append(header::SET_COOKIE, v);
    }
    let body = ApiOk::new(StatusResponse {
        confirmed: true,
        email: Some(email.to_string()),
        token: Some(token),
    });
    Ok((headers, body).into_response())
}

#[worker::send]
pub async fn status(
    RequestState(state): RequestState,
    Extension(claims): Extension<Claims>,
) -> Result<Response, WorkerError> {
    let wallet = require_wallet(&claims)?;
    let db = require_db(&state)?;
    // Only a confirmation this wallet made in the last minutes earns a
    // verified session; a stored link alone does not (`docs/notifications.md`).
    match store::fresh_confirmation(db, &wallet, now_ms())
        .await
        .map_err(AppError::Internal)?
    {
        Some(email) => verified_session(&state, &email, &wallet).await,
        None => Ok(ApiOk::new(StatusResponse {
            confirmed: false,
            email: None,
            token: None,
        })
        .into_response()),
    }
}
