//! The Solana badge app `bethere` (`crate::badge`).
//!
//! Badge-signed, in the public router (the badge server's signature is the
//! auth; answers are bare JSON, the shape the badge parses):
//! - `POST /api/badge/pair`: a pairing code for this badge, 10 minutes, one use.
//! - `GET /api/badge/tickets`: the linked person's upcoming in-person tickets.
//! - `POST /api/badge/command`: a signed Live command, for an event's organiser.
//!
//! Public: `GET /api/badge/key`, the Live command public key.
//!
//! Attendee-authed (Google session, the email from the JWT only):
//! - `GET|POST /api/badge/pair/{code}`: see, then confirm, a pairing.
//! - `GET /api/me/badges`, `DELETE /api/me/badges/{badge_id}`: list, unlink.

use axum::body::Bytes;
use axum::extract::{OriginalUri, Path};
use axum::http::{HeaderMap, Method};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};

use event_checkin_domain::models::auth::Claims;
use event_checkin_domain::models::error::AppError;

use crate::badge::verify::{BadgeAuthError, BadgeCaller};
use crate::badge::{db, sign, tickets, verify, wire};
use crate::error::{ApiOk, WorkerError};
use crate::event_store::ResolveError;
use crate::state::AppState;

fn d1(state: &AppState) -> Result<&worker::D1Database, WorkerError> {
    state
        .d1
        .as_deref()
        .ok_or_else(|| AppError::Internal("D1 not configured".into()).into())
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn internal(e: String) -> WorkerError {
    AppError::Internal(e).into()
}

/// The badge behind this request, or the reason it is not trusted.
async fn badge_caller(
    state: &AppState,
    headers: &HeaderMap,
    method: &Method,
    uri: &axum::http::Uri,
    body: &[u8],
) -> Result<BadgeCaller, WorkerError> {
    let db = d1(state)?;
    let url = verify::request_url(uri, &state.config.server.url);
    match verify::verify(db, headers, method.as_str(), &url, body, now_ms()).await {
        Ok(caller) => Ok(caller),
        Err(BadgeAuthError::Backend(e)) => Err(internal(e)),
        Err(e) => {
            tracing::info!(reason = ?e, "badge request refused");
            Err(AppError::Unauthorized(e.message().into()).into())
        }
    }
}

// ── badge-signed ────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct PairAnswer {
    pub code: String,
    pub url: String,
    pub expires_in: i64,
}

#[worker::send]
pub async fn pair_start(
    crate::state::RequestState(state): crate::state::RequestState,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<PairAnswer>, WorkerError> {
    let caller = badge_caller(&state, &headers, &method, &uri, &body).await?;
    let db = d1(&state)?;
    let bytes = crate::crypto::random_bytes::<32>().map_err(internal)?;
    let code = wire::pair_code_from_bytes(&bytes)
        .ok_or_else(|| internal("pair code: random bytes ran out".into()))?;
    let now = now_ms();
    db::create_pairing(
        db,
        &code,
        &caller.badge_id,
        &caller.badge_user,
        now,
        now + wire::PAIR_TTL_SECS * 1000,
    )
    .await
    .map_err(internal)?;
    let url = format!(
        "{}/badge/pair/{code}",
        state.config.server.url.trim_end_matches('/')
    );
    Ok(Json(PairAnswer {
        code,
        url,
        expires_in: wire::PAIR_TTL_SECS,
    }))
}

#[worker::send]
pub async fn badge_tickets(
    crate::state::RequestState(state): crate::state::RequestState,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<wire::TicketsAnswer>, WorkerError> {
    let caller = badge_caller(&state, &headers, &method, &uri, &body).await?;
    let db = d1(&state)?;
    let admin_key = sign::signer().map(|s| s.public_b64().to_string());
    let Some(email) = db::linked_email(db, &caller.badge_id)
        .await
        .map_err(internal)?
    else {
        return Ok(Json(wire::TicketsAnswer {
            linked: false,
            tickets: Vec::new(),
            admin_key,
        }));
    };
    let now = now_ms();
    let rows = db::ticket_rows(db, &email.to_lowercase(), now)
        .await
        .map_err(internal)?;
    Ok(Json(tickets::tickets_answer(
        &rows,
        &state.config.server.url,
        crate::solana_escrow::cluster(),
        now,
        admin_key,
    )))
}

#[derive(Debug, Deserialize)]
pub struct CommandBody {
    pub event: String,
    pub cmd: String,
    #[serde(default)]
    pub arg: String,
}

#[worker::send]
pub async fn badge_command(
    crate::state::RequestState(state): crate::state::RequestState,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<wire::MeshMessage>, WorkerError> {
    let caller = badge_caller(&state, &headers, &method, &uri, &body).await?;
    let request: CommandBody = serde_json::from_slice(&body)
        .map_err(|_| AppError::Validation("Body must be JSON: event, cmd, arg".into()))?;
    let command = wire::Command::parse(&request.cmd, &request.arg)
        .map_err(|e| AppError::Validation(e.to_string()))?;
    let Some(signer) = sign::signer() else {
        return Err(
            AppError::Internal("Badge commands are not set up on this server".into()).into(),
        );
    };
    let db = d1(&state)?;
    let Some(email) = db::linked_email(db, &caller.badge_id)
        .await
        .map_err(internal)?
    else {
        return Err(
            AppError::Forbidden("Link this badge to your BeThere account first".into()).into(),
        );
    };
    let event = match crate::event_store::resolve_event_by_slug(
        state.events_kv.as_ref(),
        request.event.trim(),
        Some(db),
    )
    .await
    {
        Ok(event) => event,
        Err(ResolveError::NotFound(_)) => {
            return Err(AppError::NotFound("No event with that slug".into()).into());
        }
        Err(ResolveError::Backend(e)) => return Err(internal(e)),
    };
    let super_admin = state
        .config
        .super_admin_emails
        .iter()
        .any(|e| e.eq_ignore_ascii_case(&email));
    if !super_admin && !crate::event_store::is_event_organizer(&event, &email) {
        return Err(AppError::Forbidden(
            "Only this event's organisers can send Live commands".into(),
        )
        .into());
    }
    let tag = wire::event_tag(&event.slug);
    let seq = db::next_seq(db, &tag).await.map_err(internal)?;
    if seq >= wire::SEQ_LIMIT {
        return Err(
            AppError::Conflict("This event has used up its Live command numbers".into()).into(),
        );
    }
    let expires = now_ms() / 1000 + wire::COMMAND_TTL_SECS;
    let message = signer.mesh_message(&tag, seq, expires, &command);
    tracing::info!(event = %event.slug, %tag, cmd = command.name(), seq, "badge live command signed");
    Ok(Json(message))
}

#[derive(Debug, Serialize)]
pub struct KeyAnswer {
    pub alg: &'static str,
    pub key: Option<String>,
}

/// The Live command public key (null when this server does not sign).
pub async fn command_key() -> Json<KeyAnswer> {
    Json(KeyAnswer {
        alg: "Ed25519",
        key: sign::signer().map(|s| s.public_b64().to_string()),
    })
}

// ── attendee-authed ─────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct PairingView {
    pub code: String,
    pub badge_id: String,
    pub expires_in: i64,
    pub email: String,
}

fn pair_code(raw: &str) -> Result<String, WorkerError> {
    wire::normalize_pair_code(raw)
        .ok_or_else(|| AppError::NotFound("That pairing code is not valid".into()).into())
}

fn expired() -> WorkerError {
    AppError::Gone("This pairing code expired or was used. Start again on the badge.".into()).into()
}

#[worker::send]
pub async fn pair_view(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(code): Path<String>,
) -> Result<ApiOk<PairingView>, WorkerError> {
    let code = pair_code(&code)?;
    let now = now_ms();
    let Some((badge_id, expires_ms)) = db::peek_pairing(d1(&state)?, &code, now)
        .await
        .map_err(internal)?
    else {
        return Err(expired());
    };
    Ok(ApiOk::new(PairingView {
        code,
        badge_id,
        expires_in: (expires_ms - now) / 1000,
        email: claims.email.to_lowercase(),
    }))
}

#[derive(Debug, Serialize)]
pub struct Linked {
    pub badge_id: String,
}

#[worker::send]
pub async fn pair_confirm(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(code): Path<String>,
) -> Result<ApiOk<Linked>, WorkerError> {
    let code = pair_code(&code)?;
    let email = claims.email.to_lowercase();
    match db::confirm_pairing(d1(&state)?, &code, &email, now_ms())
        .await
        .map_err(internal)?
    {
        Some(badge_id) => {
            tracing::info!("badge linked");
            Ok(ApiOk::new(Linked { badge_id }))
        }
        None => Err(expired()),
    }
}

#[worker::send]
pub async fn my_badges(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
) -> Result<ApiOk<Vec<db::LinkedBadge>>, WorkerError> {
    let badges = db::my_badges(d1(&state)?, &claims.email.to_lowercase())
        .await
        .map_err(internal)?;
    Ok(ApiOk::new(badges))
}

#[worker::send]
pub async fn unlink_badge(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(badge_id): Path<String>,
) -> Result<ApiOk<Linked>, WorkerError> {
    if !wire::token_ok(&badge_id) {
        return Err(AppError::NotFound("No such badge on your account".into()).into());
    }
    match db::unlink(d1(&state)?, &claims.email.to_lowercase(), &badge_id)
        .await
        .map_err(internal)?
    {
        true => Ok(ApiOk::new(Linked { badge_id })),
        false => Err(AppError::NotFound("No such badge on your account".into()).into()),
    }
}
