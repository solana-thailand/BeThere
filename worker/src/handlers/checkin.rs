//! Check-in handler for the Cloudflare Worker.
//!
//! Mirrors `src/handlers/checkin.rs` from the Axum build but uses
//! `crate::sheets` (worker::Fetch) and `crate::auth` (SubtleCrypto JWT)
//! instead of `reqwest` + `jsonwebtoken`.

use axum::{
    Extension,
    extract::{Path, Query},
};

use axum::http::StatusCode;
use axum::response::IntoResponse;

use std::sync::Arc;

use crate::error::ApiOk;
use uuid::Uuid;

use event_checkin_domain::models::api::CheckInResponse;
use event_checkin_domain::models::attendee::Attendee;
use event_checkin_domain::models::auth::Claims;
use event_checkin_domain::models::error::AppError;

use super::ext::{resolve_event_with_access, resolve_kv};
use crate::sheets;
use event_checkin_domain::models::attendee::SheetRow;

/// Query parameters for check-in.
#[derive(Debug, serde::Deserialize)]
pub struct CheckInQuery {
    pub event_id: Option<String>,
    /// Allow checking in online attendees (virtual check-in for hybrid events).
    /// Default: false — only In-Person attendees can be checked in.
    #[serde(default)]
    pub online: bool,
}

/// POST /api/checkin/:id
/// Check in an attendee by their api_id.
///
/// This endpoint:
/// 1. Looks up the attendee by api_id
/// 2. Verifies the attendee is approved
/// 3. Checks if already checked in
/// 4. Updates columns I (timestamp), J (staff email), L (claim_token) in Google Sheets
/// 5. Generates a UUID v7 claim token for NFT/refund claim link
/// 6. Returns the check-in confirmation with claim URL
#[worker::send]
pub async fn check_in(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(id): Path<String>,
    Query(query): Query<CheckInQuery>,
) -> Result<ApiOk<CheckInResponse>, crate::error::WorkerError> {
    tracing::info!(attendee_id = %id, staff_fingerprint = %state.log_fingerprint(&claims.email), online = query.online, "check-in request");

    let event = resolve_event_with_access(&state, &claims, query.event_id.as_deref()).await?;

    // Fetch the attendee
    let kv = resolve_kv(&state);
    let attendee: Attendee = sheets::get_attendee_by_id(
        &id,
        &state,
        &event,
        kv,
    )
    .await
    .map_err(|e| {
        tracing::error!(attendee_id = %id, error = %e, "check-in failed: could not fetch attendee");
        AppError::Internal(format!("failed to look up attendee: {e}"))
    })?
    .ok_or_else(|| {
        tracing::warn!(attendee_id = %id, "check-in failed: attendee not found");
        AppError::NotFound(format!("attendee with id '{id}' not found"))
    })?;

    // Validate check-in eligibility using domain logic.
    // For standard in-person check-in, `can_check_in()` covers all three checks.
    // For online check-in (hybrid events), we allow online attendees through.
    if !query.online {
        // Standard in-person check-in — use domain validation
        if let Err(e) = attendee.can_check_in() {
            tracing::warn!(
                attendee_id = %attendee.api_id,
                error = %e,
                "check-in denied",
            );
            return Err(AppError::Validation(e.to_string()).into());
        }
    } else {
        // Online check-in — domain gate (not already checked in, approved).
        // Shared with the adventure quest-complete path so the two cannot diverge.
        if let Err(e) = attendee.can_check_in_virtually() {
            tracing::warn!(
                attendee_id = %attendee.api_id,
                error = %e,
                "online check-in denied",
            );
            return Err(AppError::Validation(e.to_string()).into());
        }
        // Verify event supports online track
        if !event.event_format.has_online() {
            tracing::warn!(
                attendee_id = %attendee.api_id,
                event_format = %event.event_format,
                "online check-in denied: event has no online track",
            );
            return Err(AppError::Validation(
                "online check-in not available for this event format".to_string(),
            )
            .into());
        }
        tracing::info!(
            attendee_id = %attendee.api_id,
            participation_type = %attendee.participation_type,
            "virtual check-in for online attendee",
        );
    }

    // Claim token (UUID v7) for the NFT/refund claim link. Reuse the existing one
    // on a re-check-in so a duplicate scan never invalidates a claim URL already
    // shown to the attendee — a fresh token is only minted on first check-in (or
    // after undo cleared it). D1 also preserves the token defensively; reusing it
    // here keeps the Sheets copy consistent in the common case.
    let claim_token = match attendee.claim_token.as_deref() {
        Some(t) if !t.is_empty() => t.to_string(),
        _ => Uuid::now_v7().to_string(),
    };

    // Generate timestamp locally — response returns immediately, Sheets write is detached
    let timestamp = chrono::Utc::now().to_rfc3339();

    // Write to D1 first (fast, source of truth)
    if let Some(ref d1) = state.d1
        && let Err(e) = crate::db::attendees::check_in_attendee(
            d1,
            &event.id,
            &attendee.api_id,
            &timestamp,
            &claims.email,
            &claim_token,
        )
        .await
    {
        tracing::warn!(
            attendee_id = %attendee.api_id,
            error = %e,
            "D1 check-in write failed (non-fatal)"
        );
    }

    // Auto-update campaign progress (non-blocking — failures don't affect check-in)
    if let Some(ref d1) = state.d1 {
        let d1_clone = Arc::clone(d1);
        let event_id_clone = event.id.clone();
        let email_clone = attendee.email.clone();
        // The campaign updater only logs the actor, so it takes the fingerprint
        // (Issue 070) rather than a redactor it cannot hold across `wait_until`.
        let fingerprint_clone = state.log_fingerprint(&attendee.email);
        if let Some(ctx) = &state.worker_ctx {
            ctx.wait_until(async move {
                crate::db::campaigns::on_event_checkin(
                    &d1_clone,
                    &event_id_clone,
                    &email_clone,
                    &fingerprint_clone,
                )
                .await;
            });
        }
    }

    // Detach Google Sheets write — response returns immediately (Phase 2c).
    // The column mapping is resolved inside the detached task: only the Sheets
    // mirror needs it, and awaiting it here cost every door scan a KV read (a
    // Sheets header fetch on a cache miss) before the response.
    if let Some(ctx) = &state.worker_ctx {
        let (state, sheet_id, sheet_name, kv) = (
            state.clone(),
            event.sheet_id.clone(),
            event.sheet_name.clone(),
            kv.cloned(),
        );
        let (row_index, staff, token, ts) = (
            SheetRow::of(attendee.api_id.clone()),
            claims.email.clone(),
            claim_token.clone(),
            timestamp.clone(),
        );
        ctx.wait_until(async move {
            let mapping =
                sheets::column_mapping_or_hardcoded(&state, &sheet_id, &sheet_name, kv.as_ref())
                    .await;
            crate::sheets::bg_sync::mark_checked_in(
                state, row_index, staff, token, mapping, sheet_id, sheet_name, kv, ts,
            )
            .await;
        });
    } else {
        // Fallback: blocking Sheets write when worker_ctx unavailable (tests)
        let mapping =
            sheets::column_mapping_or_hardcoded(&state, &event.sheet_id, &event.sheet_name, kv)
                .await;
        if let Err(e) = sheets::write::mark_checked_in(
            SheetRow::of(attendee.api_id.clone()),
            &claims.email,
            &claim_token,
            &mapping,
            &state,
            &event.sheet_id,
            &event.sheet_name,
            kv,
        )
        .await
        {
            tracing::warn!(
                attendee_id = %attendee.api_id,
                error = %e,
                "Sheets check-in write failed (non-fatal)"
            );
        }
    }

    tracing::info!(
        attendee_id = %attendee.api_id,
        name_fingerprint = %state.log_fingerprint(attendee.display_name()),
        staff_fingerprint = %state.log_fingerprint(&claims.email),
        claim_token_fingerprint = %crate::crypto::claim_token_fingerprint(&claim_token),
        checked_in_at = %timestamp,
        "check-in successful",
    );

    let response = CheckInResponse {
        api_id: attendee.api_id.clone(),
        name: attendee.display_name().to_string(),
        checked_in_at: timestamp,
        checked_in_by: claims.email.clone(),
        claim_token: Some(claim_token),
        message: format!("Successfully checked in {}", attendee.display_name()),
    };

    // Audit log
    if let Some(kv) = &state.events_kv {
        let _ = crate::audit_store::append_event_audit(
            kv,
            &event.id,
            crate::audit_store::create_entry(
                &claims.email,
                crate::audit_store::AuditAction::AttendeeCheckedIn,
                &id,
                &format!(
                    "attendee checked in ({})",
                    if query.online { "online" } else { "in-person" }
                ),
            ),
            state.d1.as_deref(),
        )
        .await;
    }

    // Return rolling credit early on attendance. If this attendee got in with a
    // CREDIT-covered deposit, the ฿ goes back to their balance now instead of
    // when the event ends (`credit_ledger::release_ended_applies`, which returns
    // it attended or not, under the same key). In-person only; cash + staff-comp
    // deposits are unaffected. Idempotent per (event, attendee).
    if !query.online
        && let (Some(db), Some(kv)) = (state.d1.as_deref(), state.events_kv.as_ref())
        && let Ok(Some(dep)) =
            crate::event_store::get_thb_deposit(kv, &event.id, &attendee.api_id, Some(db)).await
        && dep.is_credit_covered()
    {
        let email = attendee.email.trim().to_lowercase();
        let key = format!("return:{}:{}", event.id, email);
        match crate::db::credit_ledger::record(
            db,
            &email,
            &event.organization_id,
            "thb",
            dep.amount_thb as i64,
            crate::db::credit_ledger::REASON_RETURN,
            Some(&event.id),
            Some(&key),
            None,
        )
        .await
        {
            Ok(true) => {
                tracing::info!(
                    attendee_fingerprint = %state.log_fingerprint(&email),
                    event_id = %event.id,
                    amount = dep.amount_thb,
                    "rolling credit returned on check-in (Model B)"
                )
            }
            Ok(false) => {} // already returned — idempotent
            Err(e) => {
                tracing::error!(
                    attendee_fingerprint = %state.log_fingerprint(&email),
                    error = %e,
                    "credit return on check-in failed — reconcile"
                )
            }
        }
    }

    Ok(ApiOk::new(response))
}

/// Query parameters for undo check-in.
#[derive(Debug, serde::Deserialize)]
pub struct UndoCheckInQuery {
    pub event_id: Option<String>,
}

/// POST /api/attendees/:id/undo-checkin
/// Undo a check-in by clearing checked_in_at, checked_in_by, claim_token columns.
///
/// Constraints:
/// - Attendee must be currently checked in
/// - Only staff/organizers can undo
/// - No time-window restriction on server side (frontend enforces 30s UX)
#[worker::send]
pub async fn undo_check_in(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(id): Path<String>,
    Query(query): Query<UndoCheckInQuery>,
) -> Result<impl IntoResponse, crate::error::WorkerError> {
    tracing::info!(attendee_id = %id, staff_fingerprint = %state.log_fingerprint(&claims.email), "undo check-in request");

    let event = resolve_event_with_access(&state, &claims, query.event_id.as_deref()).await?;

    // Fetch the attendee
    let kv = resolve_kv(&state);
    let attendee: Attendee = sheets::get_attendee_by_id(
        &id,
        &state,
        &event,
        kv,
    )
    .await
    .map_err(|e| {
        tracing::error!(attendee_id = %id, error = %e, "undo check-in failed: could not fetch attendee");
        AppError::Internal(format!("failed to look up attendee: {e}"))
    })?
    .ok_or_else(|| {
        tracing::warn!(attendee_id = %id, "undo check-in failed: attendee not found");
        AppError::NotFound(format!("attendee with id '{id}' not found"))
    })?;

    // Verify attendee IS checked in (reverse of check_in guard)
    if !attendee.is_checked_in() {
        tracing::warn!(
            attendee_id = %attendee.api_id,
            "undo check-in denied: attendee not checked in",
        );
        return Err(AppError::Validation("attendee is not checked in".to_string()).into());
    }

    // Clear check-in columns in D1 first (source of truth)
    if let Some(ref d1) = state.d1
        && let Err(e) = crate::db::attendees::undo_check_in(d1, &event.id, &attendee.api_id).await
    {
        tracing::warn!(
            attendee_id = %attendee.api_id,
            error = %e,
            "D1 undo check-in failed (non-fatal)"
        );
    }

    // Detach Google Sheets write — response returns immediately (Phase 2c).
    // Mapping resolved in the detached task, as in `check_in`.
    if let Some(ctx) = &state.worker_ctx {
        let (state, sheet_id, sheet_name, kv) = (
            state.clone(),
            event.sheet_id.clone(),
            event.sheet_name.clone(),
            kv.cloned(),
        );
        let (row_index, staff) = (SheetRow::of(attendee.api_id.clone()), claims.email.clone());
        ctx.wait_until(async move {
            let mapping =
                sheets::column_mapping_or_hardcoded(&state, &sheet_id, &sheet_name, kv.as_ref())
                    .await;
            crate::sheets::bg_sync::clear_checked_in(
                state, row_index, staff, mapping, sheet_id, sheet_name, kv,
            )
            .await;
        });
    } else {
        // Fallback: blocking Sheets write when worker_ctx unavailable (tests)
        let mapping =
            sheets::column_mapping_or_hardcoded(&state, &event.sheet_id, &event.sheet_name, kv)
                .await;
        if let Err(e) = sheets::clear_checked_in(
            SheetRow::of(attendee.api_id.clone()),
            &claims.email,
            &mapping,
            &state,
            &event.sheet_id,
            &event.sheet_name,
            kv,
        )
        .await
        {
            tracing::warn!(
                attendee_id = %attendee.api_id,
                error = %e,
                "Sheets undo check-in write failed (non-fatal)"
            );
        }
    }

    tracing::info!(
        attendee_id = %attendee.api_id,
        name_fingerprint = %state.log_fingerprint(attendee.display_name()),
        staff_fingerprint = %state.log_fingerprint(&claims.email),
        "undo check-in successful",
    );

    // Audit log
    if let Some(kv) = &state.events_kv {
        let _ = crate::audit_store::append_event_audit(
            kv,
            &event.id,
            crate::audit_store::create_entry(
                &claims.email,
                crate::audit_store::AuditAction::AttendeeCheckinUndone,
                &id,
                "check-in undone",
            ),
            state.d1.as_deref(),
        )
        .await;
    }

    // Undo the early credit return so a re-check-in re-adds it. A no-op once the
    // event has ended (the credit is returned regardless of attendance then).
    // Only relevant for a credit-covered deposit; best-effort.
    if let (Some(db), Some(kv_ref)) = (state.d1.as_deref(), state.events_kv.as_ref())
        && let Ok(Some(dep)) =
            crate::event_store::get_thb_deposit(kv_ref, &event.id, &attendee.api_id, Some(db)).await
        && dep.is_credit_covered()
    {
        let email = attendee.email.trim().to_lowercase();
        if let Err(e) = crate::db::credit_ledger::remove_return(db, &event.id, &email).await {
            tracing::error!(
                attendee_fingerprint = %state.log_fingerprint(&email),
                error = %e,
                "credit return undo failed — reconcile"
            );
        } else {
            tracing::info!(
                attendee_fingerprint = %state.log_fingerprint(&email),
                event_id = %event.id,
                "rolling credit return undone on undo-check-in"
            );
        }
    }

    Ok((
        StatusCode::OK,
        axum::Json(serde_json::json!({ "success": true })),
    ))
}

#[derive(Debug, serde::Deserialize)]
pub struct NfcCheckinReq {
    pub event_slug: String,
    #[allow(dead_code)] // accepted from the client payload; unused until NFC is implemented
    pub nonce: String,
    #[allow(dead_code)] // accepted from the client payload but not used yet
    pub timestamp: Option<f64>,
}

#[derive(Debug, serde::Serialize)]
pub struct NfcCheckinRes {
    pub success: bool,
    pub message: String,
    pub tx_signature: Option<String>,
}

/// POST /api/checkin/nfc/verify
///
/// NOT IMPLEMENTED. NFC tap check-in has no real verification or persistence
/// yet — the previous body fabricated a fake success + `5xNFC…` tx signature
/// and recorded nothing on-chain or in D1/Sheets. Returning an honest error
/// prevents attendees from being shown a false "checked in on-chain" result.
/// Re-enable with real tx-signature verification + a server-issued single-use
/// nonce + D1 persistence + staff/terminal binding before presenting NFC as a
/// working check-in path.
#[worker::send]
pub async fn nfc_verify(
    crate::state::RequestState(_state): crate::state::RequestState,
    axum::Json(payload): axum::Json<NfcCheckinReq>,
) -> Result<ApiOk<NfcCheckinRes>, crate::error::WorkerError> {
    tracing::warn!(event = %payload.event_slug, "nfc checkin attempted — feature not implemented");
    Err(crate::error::WorkerError(
        event_checkin_domain::models::error::AppError::Validation(
            "NFC tap check-in isn't available yet — please use QR check-in at the desk."
                .to_string(),
        ),
    ))
}
