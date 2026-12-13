//! POST/GET /api/events/{id}/summary — post-event summary (Plan 008 — Phase 1).
//!
//! A "summary" is a frozen point-in-time snapshot of the funnel + financials.
//! `GET` is lazy: returns a persisted freeze if one exists, else either freezes
//! on read (event is over) or returns a live preview (event still running).
//! `POST /summary/freeze` is a manual trigger that forces the freeze.

use axum::Extension;
use axum::extract::Path;
use chrono::Utc;
use serde_json::json;

use crate::audit_store::{AuditAction, create_entry_with_meta};
use crate::error::ApiOk;
use crate::state::AppState;

use super::common::{enforce_organizer, load_event};

use event_checkin_domain::models::auth::Claims;
use event_checkin_domain::models::error::AppError;
use event_checkin_domain::models::event::{EventConfig, EventStatus};

/// GET /api/events/{id}/summary — lazy freeze / preview.
///
/// Flow:
///   1. Load source event (KV first, D1 fallback) — mirrors `restore_event`.
///   2. Role check: Organizer+ for this event.
///   3. Draft events → 400 "event not yet active".
///   4. If a frozen row exists → return it (`frozen: true`).
///   5. If `now_ms >= event_end_ms` → compute + persist + audit; `frozen: true`.
///   6. Else (event still running) → return live preview; `frozen: false`.
#[worker::send]
pub async fn get_event_summary(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(id): Path<String>,
) -> Result<ApiOk<serde_json::Value>, crate::error::WorkerError> {
    let kv = state.events_kv.as_ref();
    let now_ms = Utc::now().timestamp_millis();

    let event = load_event(&state, kv, &id).await?;
    enforce_organizer(&claims, &state, &event, "view event summaries").await?;

    if event.status == EventStatus::Draft {
        return Err(AppError::Validation(
            "event is still a draft — activate it before viewing a summary".into(),
        )
        .into());
    }

    // 4. Existing frozen row wins.
    //
    // A read failure here MUST NOT fall through to step 5: the freeze is the
    // event's durable record, and recomputing would silently overwrite it with
    // numbers that have drifted since (late refunds, late claims). Refusing is
    // recoverable; a destroyed snapshot is not.
    if let Some(db) = state.d1.as_deref() {
        match crate::db::event_summaries::get_summary(db, &event.id).await {
            Ok(Some(frozen)) => return Ok(summary_response(frozen, true)),
            Ok(None) => {}
            Err(e) => {
                tracing::error!(
                    event_id = %event.id,
                    error = %e,
                    "D1 get_summary failed — refusing to re-freeze over a possibly-existing snapshot"
                );
                return Err(AppError::Internal(
                    "could not read the event summary — please try again".into(),
                )
                .into());
            }
        }
    }

    // 5. Event is over → freeze on read.
    if now_ms >= event.event_end_ms {
        let frozen = freeze_now(&state, &event, &claims.email, /*manual=*/ false).await?;
        return Ok(summary_response(frozen, true));
    }

    // 6. Still running → live preview (not persisted).
    let preview = compute_live(&state, &event).await?;
    Ok(summary_response(preview, false))
}

/// POST /api/events/{id}/summary/freeze — manual freeze trigger.
///
/// Allowed only once the event has ended (`now_ms >= event_end_ms`) or its
/// status is `Completed`. Freezing an in-progress event would mislead, so we
/// reject with 400 in that case.
#[worker::send]
pub async fn freeze_event_summary(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(id): Path<String>,
) -> Result<ApiOk<serde_json::Value>, crate::error::WorkerError> {
    let kv = state.events_kv.as_ref();
    let now_ms = Utc::now().timestamp_millis();

    let event = load_event(&state, kv, &id).await?;
    enforce_organizer(&claims, &state, &event, "view event summaries").await?;

    if event.status == EventStatus::Draft {
        return Err(AppError::Validation("event is still a draft — cannot freeze".into()).into());
    }
    // Guard against freezing an in-progress event.
    let ended = now_ms >= event.event_end_ms || event.status == EventStatus::Completed;
    if !ended {
        return Err(AppError::Validation(format!(
            "event '{}' has not ended yet (ends {}) — cannot freeze early",
            event.id, event.event_end_ms
        ))
        .into());
    }

    let frozen = freeze_now(&state, &event, &claims.email, /*manual=*/ true).await?;
    Ok(summary_response(frozen, true))
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Compute + persist a freeze, and write an audit entry.
///
/// `manual` flips the audit description wording; both paths use the actor's
/// email as `frozen_by`.
async fn freeze_now(
    state: &AppState,
    event: &EventConfig,
    actor_email: &str,
    manual: bool,
) -> Result<event_checkin_domain::models::event_summary::EventSummary, AppError> {
    let db = state
        .d1
        .as_deref()
        .ok_or_else(|| AppError::Internal("D1 is required to freeze an event summary".into()))?;

    let mut snapshot = crate::db::event_summaries::compute_snapshot(db, event)
        .await
        .map_err(AppError::Internal)?;
    snapshot.frozen_at = Some(Utc::now().to_rfc3339());
    snapshot.frozen_by = actor_email.to_string();

    crate::db::event_summaries::upsert_summary(db, &snapshot, actor_email)
        .await
        .map_err(AppError::Internal)?;

    let description = if manual {
        format!("event '{}' summary frozen by {actor_email}", event.id)
    } else {
        format!("event '{}' summary auto-frozen on read", event.id)
    };
    let meta = json!({ "event_id": event.id, "manual": manual });

    if let Some(kv_ref) = state.events_kv.as_ref() {
        let _ = crate::audit_store::append_event_audit(
            kv_ref,
            &event.id,
            create_entry_with_meta(
                actor_email,
                AuditAction::EventSummaryFrozen,
                &event.id,
                &description,
                meta,
            ),
            Some(db),
        )
        .await;
    } else {
        super::audit::audit_d1_only(
            db,
            &event.id,
            actor_email,
            AuditAction::EventSummaryFrozen,
            &event.id,
            &description,
            Some(meta),
        )
        .await;
    }

    Ok(snapshot)
}

/// Compute a live (non-frozen) snapshot for the preview path.
async fn compute_live(
    state: &AppState,
    event: &EventConfig,
) -> Result<event_checkin_domain::models::event_summary::EventSummary, AppError> {
    let db = state
        .d1
        .as_deref()
        .ok_or_else(|| AppError::Internal("D1 is required to compute an event summary".into()))?;
    crate::db::event_summaries::compute_snapshot(db, event)
        .await
        .map_err(AppError::Internal)
}

/// Wrap an `EventSummary` into the API response payload with the `frozen` flag.
fn summary_response(
    summary: event_checkin_domain::models::event_summary::EventSummary,
    frozen: bool,
) -> ApiOk<serde_json::Value> {
    ApiOk::new(json!({
        "event_id": summary.event_id,
        "summary": summary,
        "frozen": frozen,
    }))
}
