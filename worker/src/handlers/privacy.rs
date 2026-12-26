//! PDPA Data Deletion API (Issue #043 Phase D).
//!
//! Self-service endpoint for attendees to request erasure of their personal data.
//! Called from the frontend when a logged-in user clicks "Request Data Deletion".
//!
//! Data deletion scope:
//! - D1: Clear PII from attendees, contacts, developer_profiles, registration_responses
//! - KV: Delete deposit status, THB deposit, claim locks, quiz/adventure progress, QR cache
//! - R2: Delete THB payment slips and refund receipts
//! - Google Sheets: Clear PII cells (not the row — organizer needs slot visibility)
//! - On-chain: Cannot delete — disclosed in privacy policy as technical limitation

use axum::{Extension, extract::Query};
use serde::Deserialize;
use serde_json::json;

use event_checkin_domain::models::attendee::SheetRow;
use event_checkin_domain::models::auth::Claims;
use event_checkin_domain::models::error::AppError;

use crate::error::{ApiOk, WorkerError};
use crate::event_store;
use crate::state::AppState;

// ---------------------------------------------------------------------------
// Request / Response types
// ---------------------------------------------------------------------------

/// An event that blocks deletion because it hasn't ended yet.
#[derive(serde::Serialize)]
struct BlockedEvent {
    event_id: String,
    event_name: String,
    event_end_ms: i64,
}

#[derive(Debug, Deserialize)]
pub struct DeleteRequestQuery {
    /// If provided, only delete data for this specific event.
    /// If omitted, delete data across ALL events.
    pub event_id: Option<String>,
}

// ---------------------------------------------------------------------------
// Handler
// ---------------------------------------------------------------------------

/// `POST /api/privacy/delete-request`
///
/// Self-service PDPA data deletion. The user's email is taken from the JWT
/// (verified identity — cannot impersonate another user).
#[worker::send]
pub async fn delete_request(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Query(query): Query<DeleteRequestQuery>,
) -> Result<ApiOk<serde_json::Value>, WorkerError> {
    let email = claims.email.to_lowercase();
    let subject_fingerprint = state.log_fingerprint(&email);
    tracing::info!(
        subject_fingerprint = %subject_fingerprint,
        event_id = ?query.event_id,
        "PDPA data deletion request"
    );

    let now_ms = js_sys::Date::now() as i64;
    let mut summary = DeletionSummary::default();
    let mut blocked_events: Vec<BlockedEvent> = Vec::new();
    let kv = state.events_kv.as_ref();

    // 1. Find all D1 attendee rows for this email
    if let Some(db) = state.d1.as_deref() {
        let rows = crate::db::attendees::get_attendees_by_email(db, &email)
            .await
            .map_err(|e| AppError::Internal(format!("D1 lookup failed: {e}")))?;

        for entry in &rows {
            let a = &entry.attendee;

            // Filter by event_id if specified
            if let Some(ref target_event) = query.event_id
                && entry.event_id != *target_event
            {
                continue;
            }

            // Time-gate: block deletion for events that haven't ended yet.
            // PDPA §38 exemption — retention is necessary for contract performance.
            let event_config: Option<event_checkin_domain::models::event::EventConfig> = match kv {
                Some(k) => crate::event_store::get_event_config(k, &entry.event_id)
                    .await
                    .unwrap_or(None),
                None => None,
            };
            if let Some(ref cfg) = event_config
                && cfg.event_end_ms > now_ms
            {
                blocked_events.push(BlockedEvent {
                    event_id: entry.event_id.clone(),
                    event_name: cfg.name.clone(),
                    event_end_ms: cfg.event_end_ms,
                });
                continue;
            }

            let attendee_id = &a.api_id;
            let event_id = &entry.event_id;
            let claim_token = a.claim_token.as_deref().unwrap_or("");

            tracing::info!(
                attendee_id = %attendee_id,
                event_id = %event_id,
                "clearing PII for attendee"
            );

            // D1: Clear PII columns
            match crate::db::attendees::clear_attendee_pii(db, attendee_id).await {
                Ok(()) => summary.d1_attendees_cleared += 1,
                Err(e) => {
                    tracing::warn!(attendee_id = %attendee_id, error = %e, "D1 clear_attendee_pii failed");
                    summary.record_failure("clear_attendee_pii");
                }
            }

            // KV: Delete all attendee-related keys
            if let Some(kv) = kv {
                // Deposit status
                let key = event_store::deposit_status_key(event_id, attendee_id);
                if kv.delete(&key).await.is_ok() {
                    summary.kv_keys_deleted += 1;
                }

                // THB deposit
                let key = event_store::thb_deposit_key(event_id, attendee_id);
                if kv.delete(&key).await.is_ok() {
                    summary.kv_keys_deleted += 1;
                }

                // Claim lock
                if !claim_token.is_empty() {
                    let key = crate::claim::claim_lock_key(event_id, claim_token);
                    if kv.delete(&key).await.is_ok() {
                        summary.kv_keys_deleted += 1;
                    }
                }

                // Quiz progress
                if !claim_token.is_empty() {
                    let key = event_store::quiz_progress_key(event_id, claim_token);
                    if kv.delete(&key).await.is_ok() {
                        summary.kv_keys_deleted += 1;
                    }
                }

                // Adventure progress
                if !claim_token.is_empty() {
                    let key = format!("event:{event_id}:adventure:progress:{claim_token}");
                    if kv.delete(&key).await.is_ok() {
                        summary.kv_keys_deleted += 1;
                    }
                }

                // QR image cache
                let key = format!("qr:{attendee_id}");
                if kv.delete(&key).await.is_ok() {
                    summary.kv_keys_deleted += 1;
                }
            }

            // R2: Delete THB slips and refund receipts. A failed check or
            // delete is a failure of the request, never a quiet success
            // (.issues/160): the image holds a bank slip.
            if let Some(bucket) = state.r2.as_ref() {
                for ext in &["", ".jpg", ".png", ".webp"] {
                    let name = format!("{attendee_id}{ext}");
                    for (key, what) in [
                        (
                            crate::storage::slip_key(event_id, &name),
                            "delete_slip_image",
                        ),
                        (
                            crate::storage::refund_key(event_id, &name),
                            "delete_refund_image",
                        ),
                    ] {
                        match erase_r2_object(bucket, &key).await {
                            R2Erase::Deleted => summary.r2_objects_deleted += 1,
                            R2Erase::Absent => {}
                            R2Erase::Failed(e) => {
                                tracing::warn!(subject_fingerprint = %subject_fingerprint, error = %e, what, "R2 erase failed");
                                summary.record_failure(what);
                            }
                        }
                    }
                }
            }

            // Google Sheets: Clear PII columns (background — don't block response)
            // The row is found by api_id at clear time: D1's row number is empty
            // for D1-created attendees, and this guard used to skip them all.
            if let Some(ctx) = &state.worker_ctx {
                let sheet_event_id = event_id.clone();
                let state_clone = state.clone();
                let row = SheetRow::of(a.api_id.clone());
                ctx.wait_until(async move {
                    clear_sheet_pii(&state_clone, &sheet_event_id, row).await;
                });
            }

            summary.events_affected += 1;
        }

        // 2. Clear contact PII
        match crate::db::contacts::clear_contact_pii(db, &email).await {
            Ok(()) => summary.d1_contacts_cleared += 1,
            Err(e) => {
                tracing::warn!(subject_fingerprint = %subject_fingerprint, error = %e, "D1 clear_contact_pii failed");
                summary.record_failure("clear_contact_pii");
            }
        }

        // 3. Clear developer profile PII
        match crate::db::developers::clear_developer_pii(db, &email).await {
            Ok(()) => summary.d1_developer_cleared += 1,
            Err(e) => {
                tracing::warn!(subject_fingerprint = %subject_fingerprint, error = %e, "D1 clear_developer_pii failed");
                summary.record_failure("clear_developer_pii");
            }
        }

        // 4. Delete registration responses
        match crate::db::developers::delete_developer_responses(db, &email).await {
            Ok(n) => summary.d1_responses_deleted += n,
            Err(e) => {
                tracing::warn!(subject_fingerprint = %subject_fingerprint, error = %e, "D1 delete_developer_responses failed");
                summary.record_failure("delete_developer_responses");
            }
        }

        // 6. Course registrations and progress (.plans/045 R4.4)
        if let Err(e) = crate::courses::erase(db, &email).await {
            tracing::warn!(subject_fingerprint = %subject_fingerprint, error = %e, "D1 course erase failed");
            summary.record_failure("erase_courses");
        }

        // 5. The event-announcement subscription and its send log (.plans/045 R4.12)
        if let Err(e) = crate::subscribers::db::erase(db, &email).await {
            tracing::warn!(subject_fingerprint = %subject_fingerprint, error = %e, "D1 subscriber erase failed");
            summary.record_failure("erase_subscriber");
        }

        // 7. "I showed up" links (Super GOAT SG4)
        if let Err(e) = crate::showed::erase(db, &email).await {
            tracing::warn!(subject_fingerprint = %subject_fingerprint, error = %e, "D1 showed erase failed");
            summary.record_failure("erase_showed");
        }

        // 8. Solana badges linked to the account (badge app `bethere`)
        if let Err(e) = crate::badge::db::erase(db, &email).await {
            tracing::warn!(subject_fingerprint = %subject_fingerprint, error = %e, "D1 badge link erase failed");
            summary.record_failure("erase_badge_links");
        }
    }

    // Audit log
    if let Some(kv) = kv {
        let _ = crate::audit_store::append_event_audit(
            kv,
            query.event_id.as_deref().unwrap_or("global"),
            crate::audit_store::create_entry(
                &email,
                crate::audit_store::AuditAction::DataDeletionRequested,
                &email,
                &format!(
                    "PDPA deletion: {} events, {} KV keys, {} R2 objects, {} failures",
                    summary.events_affected,
                    summary.kv_keys_deleted,
                    summary.r2_objects_deleted,
                    summary.failures.len()
                ),
            ),
            state.d1.as_deref(),
        )
        .await;
    }

    tracing::info!(
        subject_fingerprint = %subject_fingerprint,
        events = summary.events_affected,
        d1_attendees = summary.d1_attendees_cleared,
        kv_keys = summary.kv_keys_deleted,
        r2_objects = summary.r2_objects_deleted,
        failures = summary.failures.len(),
        "PDPA data deletion finished"
    );

    // Precedence: a D1 write failure outranks the time gate, because a caller who
    // sees "blocked" retries after the event ends, while one who sees "completed"
    // assumes their data is gone when it is not.
    let status = match (
        summary.failures.is_empty(),
        blocked_events.is_empty(),
        summary.any_d1_write_succeeded(),
    ) {
        (false, _, false) => "failed",
        (false, _, true) => "partial",
        (true, true, _) => "completed",
        (true, false, _) => match summary.events_affected > 0 {
            true => "partial",
            false => "blocked",
        },
    };

    Ok(ApiOk::new(json!({
        "status": status,
        "email": email,
        "events_affected": summary.events_affected,
        "events_blocked": blocked_events.len(),
        "blocked_events": blocked_events,
        "d1_attendees_cleared": summary.d1_attendees_cleared,
        "d1_contacts_cleared": summary.d1_contacts_cleared,
        "d1_developer_cleared": summary.d1_developer_cleared,
        "d1_responses_deleted": summary.d1_responses_deleted,
        "kv_keys_deleted": summary.kv_keys_deleted,
        "r2_objects_deleted": summary.r2_objects_deleted,
        "failures": summary.failures,
        "on_chain_note": "On-chain data (wallet addresses, transaction signatures) is immutable and cannot be deleted. This is disclosed in our privacy policy as a technical limitation of blockchain technology.",
        "time_gate_note": "Data for an upcoming or active event is kept until the event ends, because it is still needed to run the event (contract performance, PDPA Section 24(3)). Blocked events retain data until their end date.",
    })))
}

// ---------------------------------------------------------------------------
// Handlers — Marketing Unsubscribe
// ---------------------------------------------------------------------------

/// `GET /api/privacy/marketing-consent`
///
/// Whether the signed-in person currently has marketing consent on, so the
/// profile can show the state beside the withdraw button (.plans/038 P2-e).
/// Email from the JWT; no-store (per-person).
#[worker::send]
pub async fn marketing_consent(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
) -> Result<ApiOk<serde_json::Value>, WorkerError> {
    let email = claims.email.to_lowercase();
    let consented = match state.d1.as_deref() {
        Some(db) => crate::db::attendees::marketing_consent_on(db, &email)
            .await
            .map_err(|e| AppError::Internal(format!("marketing_consent_on failed: {e}")))?,
        None => false,
    };
    Ok(ApiOk::new(json!({ "consented": consented })))
}

/// `POST /api/privacy/unsubscribe-marketing`
///
/// Self-service marketing opt-out (PDPA right to withdraw consent).
/// The user's email is taken from the JWT. Sets `consent_marketing = false`
/// across all attendee rows for that email and `consent_outreach = 0` on the
/// developer profile, matching the address case-insensitively (#116, #117).
#[worker::send]
pub async fn unsubscribe_marketing(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
) -> Result<ApiOk<serde_json::Value>, WorkerError> {
    let email = claims.email.to_lowercase();
    let subject_fingerprint = state.log_fingerprint(&email);
    tracing::info!(
        subject_fingerprint = %subject_fingerprint,
        "PDPA marketing unsubscribe request"
    );

    let mut rows_updated: usize = 0;
    let mut profiles_updated: usize = 0;

    // Both stores hold the same checkbox; a withdrawal that lands in one and
    // not the other must not report success (#117).
    if let Some(db) = state.d1.as_deref() {
        rows_updated = crate::db::attendees::set_marketing_consent(db, &email, false)
            .await
            .map_err(|e| AppError::Internal(format!("set_marketing_consent failed: {e}")))?;
        profiles_updated = crate::db::developers::withdraw_outreach_consent(db, &email)
            .await
            .map_err(|e| AppError::Internal(format!("withdraw_outreach_consent failed: {e}")))?;
    }

    // Audit log
    if let Some(kv) = state.events_kv.as_ref() {
        let _ = crate::audit_store::append_event_audit(
            kv,
            "global",
            crate::audit_store::create_entry(
                &email,
                crate::audit_store::AuditAction::MarketingUnsubscribed,
                &email,
                &format!(
                    "Marketing consent withdrawn: {rows_updated} attendee rows, \
                     {profiles_updated} developer profiles updated"
                ),
            ),
            state.d1.as_deref(),
        )
        .await;
    }

    tracing::info!(
        subject_fingerprint = %subject_fingerprint,
        rows_updated,
        profiles_updated,
        "PDPA marketing unsubscribe completed"
    );

    Ok(ApiOk::new(json!({
        "status": "completed",
        "email": email,
        "rows_updated": rows_updated,
        "profiles_updated": profiles_updated,
    })))
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

#[derive(Default)]
struct DeletionSummary {
    events_affected: usize,
    d1_attendees_cleared: usize,
    d1_contacts_cleared: usize,
    d1_developer_cleared: usize,
    d1_responses_deleted: usize,
    kv_keys_deleted: usize,
    r2_objects_deleted: usize,
    /// D1 writes that returned an error. A PDPA erasure that silently no-ops is
    /// worse than one that reports failure, so these are surfaced to the caller
    /// instead of only being logged.
    failures: Vec<String>,
}

impl DeletionSummary {
    /// Records only the operation name. The underlying D1 error is logged at the
    /// call site — it carries SQL text and a JS stack trace, neither of which
    /// should reach the caller.
    fn record_failure(&mut self, operation: &str) {
        self.failures.push(operation.to_string());
    }

    /// True when at least one D1 erasure write actually landed.
    fn any_d1_write_succeeded(&self) -> bool {
        self.d1_attendees_cleared > 0
            || self.d1_contacts_cleared > 0
            || self.d1_developer_cleared > 0
    }
}

/// Clear PII columns in the Google Sheet for a specific row.
async fn clear_sheet_pii(state: &AppState, event_id: &str, row: SheetRow) {
    // Resolve the event to get sheet_id/sheet_name
    let kv = match state.events_kv.as_ref() {
        Some(kv) => kv,
        None => return,
    };
    let event = match crate::event_store::get_event_config(kv, event_id).await {
        Ok(Some(e)) => e,
        _ => {
            tracing::warn!(event_id = %event_id, "cannot resolve event for sheet PII clear");
            return;
        }
    };

    if event.sheet_id.is_empty() {
        return;
    }

    let row_index = match crate::sheets::get_cached_access_token(state, Some(kv)).await {
        Ok(token) => {
            let sheet_ref = crate::sheets::a1::sheet_ref(&event.sheet_name);
            match crate::sheets::locate::resolve_row(&row, &event.sheet_id, &sheet_ref, &token)
                .await
            {
                Ok(n) => n,
                Err(e) => {
                    tracing::warn!(event_id = %event_id, error = %e, "sheet PII clear skipped: row lookup failed");
                    return;
                }
            }
        }
        Err(e) => {
            tracing::warn!(event_id = %event_id, error = %e, "sheet PII clear skipped: no access token");
            return;
        }
    };

    // Columns come from the sheet's header row, so a sheet whose columns
    // were moved still loses the right cells (`.issues/151` D).
    let mapping = crate::sheets::column_mapping_or_hardcoded(
        state,
        &event.sheet_id,
        &event.sheet_name,
        Some(kv),
    )
    .await;
    let ranges: Vec<String> = mapping
        .pii_column_letters()
        .iter()
        .map(|col| format!("{col}{row_index}"))
        .collect();

    // Use batch clear — clears multiple ranges in one API call
    if let Err(e) = crate::sheets::write::clear_sheet_cells_batch(
        state,
        &event.sheet_id,
        &event.sheet_name,
        &ranges,
        Some(kv),
    )
    .await
    {
        tracing::warn!(
            event_id = %event_id,
            row_index,
            error = %e,
            "failed to clear sheet PII cells"
        );
    }
}

/// What erasing one R2 object did.
#[derive(Debug)]
enum R2Erase {
    Deleted,
    Absent,
    Failed(String),
}

/// Delete `key` if it exists. A failed existence check or delete is
/// `Failed`, never `Absent`: the caller must not report the image erased
/// (.issues/160).
async fn erase_r2_object(bucket: &worker::Bucket, key: &str) -> R2Erase {
    match crate::storage::exists(bucket, key).await {
        Ok(false) => R2Erase::Absent,
        Ok(true) => match crate::storage::delete(bucket, key).await {
            Ok(()) => R2Erase::Deleted,
            Err(e) => R2Erase::Failed(format!("{e:?}")),
        },
        Err(e) => R2Erase::Failed(format!("{e:?}")),
    }
}
