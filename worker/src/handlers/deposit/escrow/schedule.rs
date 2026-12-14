//! Postpone and cancel an event with an on-chain escrow (.issues/199).
//!
//! Each is two calls, like init: the Worker builds an unsigned transaction
//! for the organizer's wallet, then, once it landed, a confirm call reads the
//! escrow back from chain and only then moves the event in KV + D1. The event
//! times are never written from the request alone.
//!
//! - `POST /api/escrow/reschedule-event` `{event_id, new_start_ms, new_end_ms}`
//! - `POST /api/escrow/confirm-reschedule` (same body)
//! - `POST /api/escrow/cancel-event` `{event_id}`
//! - `POST /api/escrow/confirm-cancel` `{event_id}`
//!
//! Organizers of the event and super admins only.

use axum::{Extension, Json};
use event_checkin_domain::escrow_schedule::{EscrowSchedule, cancelled_times_ms, plan_reschedule};
use event_checkin_domain::models::auth::Claims;
use event_checkin_domain::models::error::AppError;
use event_checkin_domain::models::event::{EscrowStatus, EventConfig, UpdateEventRequest};
use serde::{Deserialize, Serialize};

use crate::audit_store::AuditAction;
use crate::error::{ApiOk, WorkerError};
use crate::event_store;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct RescheduleRequest {
    pub event_id: String,
    pub new_start_ms: i64,
    pub new_end_ms: i64,
}

#[derive(Debug, Deserialize)]
pub struct EventOnlyRequest {
    pub event_id: String,
}

#[derive(Debug, Serialize)]
pub struct ScheduleTxResponse {
    /// Unsigned transaction, base64, for the organizer's wallet.
    pub transaction: String,
    /// The escrow end and refund deadline it writes (unix seconds); `None` for a cancel.
    pub new_event_end: Option<i64>,
    pub new_refund_deadline: Option<i64>,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct ScheduleConfirmed {
    pub event_start_ms: i64,
    pub event_end_ms: i64,
    pub escrow_status: EscrowStatus,
}

/// An escrow event this person may postpone or cancel, with what the chain calls need.
struct Target {
    event: EventConfig,
    organizer_wallet: String,
    on_chain_event_id: u64,
    rpc_url: String,
}

async fn target(state: &AppState, claims: &Claims, event_id: &str) -> Result<Target, AppError> {
    let kv = state
        .events_kv
        .as_ref()
        .ok_or_else(|| AppError::Internal("EVENTS KV not configured".to_string()))?;
    let event = event_store::get_event_config(kv, event_id)
        .await
        .map_err(AppError::Internal)?
        .ok_or_else(|| AppError::NotFound(format!("event '{event_id}' not found")))?;
    crate::handlers::events::common::enforce_organizer(
        claims,
        state,
        &event,
        "postpone or cancel an escrow event",
    )
    .await?;
    if !event.deposit_enabled || event.escrow_address.is_empty() {
        return Err(AppError::Validation(
            "this event has no on-chain escrow; change its time in Edit Event".to_string(),
        ));
    }
    if event.organizer_wallet.is_empty() {
        return Err(AppError::Validation(
            "event has no organizer wallet configured".to_string(),
        ));
    }
    crate::solana::validate_wallet_address(&event.organizer_wallet)
        .map_err(|e| AppError::Validation(format!("invalid organizer_wallet: {e}")))?;
    let on_chain_event_id = match event.on_chain_event_id {
        0 => super::derive_on_chain_event_id(&event.id),
        id => id,
    };
    Ok(Target {
        organizer_wallet: event.organizer_wallet.clone(),
        on_chain_event_id,
        rpc_url: crate::solana_escrow::rpc_url(&state.config.solana),
        event,
    })
}

async fn on_chain(t: &Target) -> Result<EscrowSchedule, AppError> {
    crate::solana_escrow::fetch_escrow_schedule(
        &t.rpc_url,
        &t.organizer_wallet,
        t.on_chain_event_id,
    )
    .await
    .map_err(|e| AppError::Validation(format!("could not read the escrow on chain: {e}")))
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Whole seconds (the chain's unit); the end the event will record.
fn new_times(req: &RescheduleRequest) -> Result<(i64, i64), AppError> {
    let end_s = req.new_end_ms.div_euclid(1000);
    if req.new_start_ms <= 0 || req.new_start_ms >= end_s * 1000 {
        return Err(AppError::Validation(
            "the new start must be before the new end".to_string(),
        ));
    }
    Ok((req.new_start_ms, end_s))
}

async fn save(
    state: &AppState,
    claims: &Claims,
    event_id: &str,
    update: &UpdateEventRequest,
    action: AuditAction,
    detail: &str,
) -> Result<EventConfig, AppError> {
    let saved = event_store::update_event(
        state.events_kv.as_ref(),
        state.d1.as_deref(),
        event_id,
        update,
        &claims.email,
    )
    .await
    .map_err(|e| AppError::Internal(format!("on chain, but the event was not updated: {e}")))?;
    if let Some(kv) = state.events_kv.as_ref() {
        let _ = crate::audit_store::append_event_audit(
            kv,
            event_id,
            crate::audit_store::create_entry(&claims.email, action, event_id, detail),
            state.d1.as_deref(),
        )
        .await;
    }
    tracing::info!(event_id, d1_sync = ?saved.d1_sync, "escrow schedule saved");
    Ok(saved.config)
}

#[worker::send]
pub async fn reschedule_event_tx_handler(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Json(body): Json<RescheduleRequest>,
) -> Result<ApiOk<ScheduleTxResponse>, WorkerError> {
    let t = target(&state, &claims, &body.event_id).await?;
    if t.event.escrow_status != EscrowStatus::Initialized {
        return Err(AppError::Validation(format!(
            "only an active escrow can be postponed (current: {})",
            t.event.escrow_status
        ))
        .into());
    }
    let (_, new_end_s) = new_times(&body)?;
    let current = on_chain(&t).await?;
    let plan = plan_reschedule(now_ms() / 1000, &current, new_end_s)
        .map_err(|r| AppError::Validation(r.to_string()))?;
    let transaction = crate::solana_escrow::build_reschedule_event_transaction(
        &t.rpc_url,
        &t.organizer_wallet,
        t.on_chain_event_id,
        plan.new_event_end,
        plan.new_refund_deadline,
    )
    .await
    .map_err(|e| AppError::Internal(format!("failed to build reschedule_event TX: {e}")))?;
    tracing::info!(event_id = %t.event.id, new_end = plan.new_event_end, "reschedule TX built");
    Ok(ApiOk::new(ScheduleTxResponse {
        transaction,
        new_event_end: Some(plan.new_event_end),
        new_refund_deadline: Some(plan.new_refund_deadline),
        message: "Postpone the event on chain; the refund window stays the same length".into(),
    }))
}

#[worker::send]
pub async fn confirm_reschedule_handler(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Json(body): Json<RescheduleRequest>,
) -> Result<ApiOk<ScheduleConfirmed>, WorkerError> {
    let t = target(&state, &claims, &body.event_id).await?;
    let (new_start_ms, new_end_s) = new_times(&body)?;
    let chain = on_chain(&t).await?;
    if chain.event_end != new_end_s {
        return Err(AppError::Conflict(
            "the escrow on chain does not show this new end yet; wait for the transaction to confirm and try again".to_string(),
        )
        .into());
    }
    let update = UpdateEventRequest {
        event_start_ms: Some(new_start_ms),
        event_end_ms: Some(new_end_s * 1000),
        ..Default::default()
    };
    let saved = save(
        &state,
        &claims,
        &t.event.id,
        &update,
        AuditAction::EscrowRescheduled,
        &format!(
            "postponed on chain: end {} -> {}, refund deadline {}",
            t.event.event_end_ms / 1000,
            new_end_s,
            chain.refund_deadline
        ),
    )
    .await?;
    Ok(ApiOk::new(ScheduleConfirmed {
        event_start_ms: saved.event_start_ms,
        event_end_ms: saved.event_end_ms,
        escrow_status: saved.escrow_status,
    }))
}

#[worker::send]
pub async fn cancel_event_tx_handler(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Json(body): Json<EventOnlyRequest>,
) -> Result<ApiOk<ScheduleTxResponse>, WorkerError> {
    let t = target(&state, &claims, &body.event_id).await?;
    if !matches!(
        t.event.escrow_status,
        EscrowStatus::Initialized | EscrowStatus::Deactivated
    ) {
        return Err(AppError::Validation(format!(
            "only an open escrow can be cancelled (current: {})",
            t.event.escrow_status
        ))
        .into());
    }
    if on_chain(&t).await?.is_cancelled() {
        return Err(AppError::Conflict(
            "already cancelled on chain; confirm it to update the event".to_string(),
        )
        .into());
    }
    let transaction = crate::solana_escrow::build_cancel_event_transaction(
        &t.rpc_url,
        &t.organizer_wallet,
        t.on_chain_event_id,
    )
    .await
    .map_err(|e| AppError::Internal(format!("failed to build cancel_event TX: {e}")))?;
    tracing::info!(event_id = %t.event.id, "cancel TX built");
    Ok(ApiOk::new(ScheduleTxResponse {
        transaction,
        new_event_end: None,
        new_refund_deadline: None,
        message: "Cancel the event on chain: every deposit becomes refundable now".into(),
    }))
}

#[worker::send]
pub async fn confirm_cancel_handler(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Json(body): Json<EventOnlyRequest>,
) -> Result<ApiOk<ScheduleConfirmed>, WorkerError> {
    let t = target(&state, &claims, &body.event_id).await?;
    if t.event.escrow_status == EscrowStatus::Cancelled {
        return Ok(ApiOk::new(ScheduleConfirmed {
            event_start_ms: t.event.event_start_ms,
            event_end_ms: t.event.event_end_ms,
            escrow_status: EscrowStatus::Cancelled,
        }));
    }
    if !on_chain(&t).await?.is_cancelled() {
        return Err(AppError::Conflict(
            "the escrow on chain is not cancelled yet; wait for the transaction to confirm and try again".to_string(),
        )
        .into());
    }
    let (start_ms, end_ms) =
        cancelled_times_ms(t.event.event_start_ms, t.event.event_end_ms, now_ms());
    let update = UpdateEventRequest {
        escrow_status: Some(EscrowStatus::Cancelled),
        event_start_ms: Some(start_ms),
        event_end_ms: Some(end_ms),
        ..Default::default()
    };
    let saved = save(
        &state,
        &claims,
        &t.event.id,
        &update,
        AuditAction::EscrowCancelled,
        "cancelled on chain: every deposit refundable, nothing forfeitable",
    )
    .await?;
    Ok(ApiOk::new(ScheduleConfirmed {
        event_start_ms: saved.event_start_ms,
        event_end_ms: saved.event_end_ms,
        escrow_status: saved.escrow_status,
    }))
}
