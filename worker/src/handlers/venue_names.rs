//! Real full names for venue entry (migration 0069).
//!
//! Some venues only let people into the building when their name is on a list
//! the organizer sends ahead. When an event turns on `require_legal_name`:
//!
//! - registration asks in-person attendees for it ([`legal_name_for_signup`]);
//! - people who registered earlier add it from their ticket
//!   (`POST /api/my-registration/{slug}/legal-name`);
//! - the organizer downloads the list for the venue
//!   (`GET /api/events/{id}/venue-names`), confirmed seats only.
//!
//! Online attendees are never asked. The name never appears on the public
//! ticket payload; the ticket only learns whether one is still needed.

use axum::{Extension, Json, extract::Path};
use serde::{Deserialize, Serialize};

use event_checkin_domain::models::attendee::{ParticipationType, normalize_legal_name};
use event_checkin_domain::models::auth::Claims;
use event_checkin_domain::models::error::AppError;
use event_checkin_domain::models::event::EventConfig;

use crate::error::ApiOk;
use crate::handlers::ext::resolve_event_for_organizer;
use crate::state::AppState;

fn is_online(participation_type: &str) -> bool {
    matches!(
        ParticipationType::parse(participation_type),
        ParticipationType::Online
    )
}

/// The cleaned name registration must store, `None` when the event does not
/// ask (switch off, or an online seat). A missing or malformed name on an
/// event that asks is a validation error before anything is written.
pub fn legal_name_for_signup(
    config: &EventConfig,
    participation_type: &str,
    raw: Option<&str>,
) -> Result<Option<String>, AppError> {
    if !config.require_legal_name || is_online(participation_type) {
        return Ok(None);
    }
    normalize_legal_name(raw.unwrap_or(""))
        .map(Some)
        .map_err(|e| AppError::Validation(e.message().to_string()))
}

/// Store a registration's name. Not fatal: the seat is already reserved, and
/// a missing name shows up as a prompt on the ticket and in the organizer's
/// "missing" list.
pub async fn store_after_signup(
    state: &AppState,
    event_id: &str,
    attendee_id: &str,
    legal_name: &str,
) {
    let Some(db) = state.d1.as_deref() else {
        return;
    };
    let now = chrono::Utc::now().to_rfc3339();
    if let Err(e) =
        crate::db::attendee_legal_names::upsert(db, event_id, attendee_id, legal_name, &now).await
    {
        tracing::warn!(%event_id, error = %e, "legal name write after signup failed");
    }
}

#[derive(Debug, Deserialize)]
pub struct SetLegalNameRequest {
    pub legal_name: String,
}

#[derive(Debug, Serialize)]
pub struct SetLegalNameResponse {
    pub saved: bool,
}

/// POST /api/my-registration/{slug}/legal-name — the signed-in attendee adds
/// or corrects their own name. Found by the session email, so a wallet-only
/// session (no proven email) gets 404 and the ticket tells them to sign in
/// with Google.
#[worker::send]
pub async fn set_my_legal_name(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(slug): Path<String>,
    Json(body): Json<SetLegalNameRequest>,
) -> Result<ApiOk<SetLegalNameResponse>, crate::error::WorkerError> {
    let legal_name = normalize_legal_name(&body.legal_name)
        .map_err(|e| AppError::Validation(e.message().to_string()))?;
    let config = crate::event_store::resolve_event_by_slug(
        state.events_kv.as_ref(),
        slug.trim(),
        state.d1.as_deref(),
    )
    .await
    .map_err(AppError::from)?;
    if !config.require_legal_name {
        return Err(AppError::Validation(
            "this event does not need a real name for entry".to_string(),
        )
        .into());
    }
    let db = state
        .d1
        .as_deref()
        .ok_or_else(|| AppError::Internal("D1 database not available".to_string()))?;
    let own = crate::db::attendee_legal_names::own_registration(db, &config.id, &claims.email)
        .await
        .map_err(AppError::Internal)?
        .ok_or_else(|| {
            AppError::NotFound(format!(
                "no registration found for your account at event '{}'. Sign in with the Google account you registered with.",
                config.name
            ))
        })?;
    if is_online(&own.participation_type) {
        return Err(AppError::Validation(
            "online seats do not need a real name for entry".to_string(),
        )
        .into());
    }
    let now = chrono::Utc::now().to_rfc3339();
    crate::db::attendee_legal_names::upsert(db, &config.id, &own.id, &legal_name, &now)
        .await
        .map_err(AppError::Internal)?;
    tracing::info!(
        event_id = %config.id,
        attendee_id = %own.id,
        "legal name saved by attendee"
    );
    sync_legal_name_to_sheet(&state, &config, &own.id, legal_name).await;
    Ok(ApiOk::new(SetLegalNameResponse { saved: true }))
}

/// Copy a saved name into the attendee's sheet row, after the response.
/// D1 stays the record; a sheet without a `legal_name` column, or no sheet,
/// is skipped. Without a worker context (tests) nothing is written.
async fn sync_legal_name_to_sheet(
    state: &AppState,
    config: &EventConfig,
    attendee_id: &str,
    legal_name: String,
) {
    let (Some(ctx), false) = (&state.worker_ctx, config.sheet_id.is_empty()) else {
        return;
    };
    let kv = state.events_kv.as_ref();
    let Ok(mapping) =
        crate::sheets::get_column_mapping(state, &config.sheet_id, &config.sheet_name, kv).await
    else {
        return;
    };
    ctx.wait_until(crate::sheets::bg_sync::update_legal_name(
        state.clone(),
        event_checkin_domain::models::attendee::SheetRow::of(attendee_id.to_string()),
        legal_name,
        mapping,
        config.sheet_id.clone(),
        config.sheet_name.clone(),
        kv.cloned(),
    ));
}

#[derive(Debug, Serialize)]
pub struct VenueNamesResponse {
    /// `No,Full name` rows for confirmed in-person seats that gave a name.
    pub csv: String,
    pub filename: String,
    /// Rows in `csv`.
    pub count: usize,
    /// Registered (display) names of confirmed in-person seats with no real
    /// name yet, so the organizer can chase them before sending the list.
    pub missing: Vec<String>,
    /// In-person registrations that gave a name but whose seat is not
    /// confirmed yet (deposit pending or rejected); left out of `csv`.
    pub unconfirmed: usize,
}

/// One CSV cell. Quotes when needed, and defuses a leading `=`, `+`, `-` or
/// `@` so a spreadsheet does not run a typed name as a formula.
fn csv_cell(s: &str) -> String {
    let s = match s.starts_with(['=', '+', '-', '@']) {
        true => format!("'{s}"),
        false => s.to_string(),
    };
    match s.contains([',', '"', '\n']) {
        true => format!("\"{}\"", s.replace('"', "\"\"")),
        false => s,
    }
}

/// GET /api/events/{id}/venue-names — the list to send the venue. Organizers
/// only: door staff get 403 (the list is personal data and only the
/// organizer deals with the venue).
#[worker::send]
pub async fn venue_names_export(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(event_id): Path<String>,
) -> Result<ApiOk<VenueNamesResponse>, crate::error::WorkerError> {
    let event =
        resolve_event_for_organizer(&state, &claims, Some(&event_id), "export venue names").await?;
    if !event.require_legal_name {
        return Err(AppError::Validation(
            "this event does not collect real names yet. Turn on \"Require Real Full Name (venue entry)\" in the event settings first.".to_string(),
        )
        .into());
    }
    let db = state
        .d1
        .as_deref()
        .ok_or_else(|| AppError::Internal("D1 database not available".to_string()))?;
    let rows = crate::db::attendee_legal_names::venue_roster(db, &event.id)
        .await
        .map_err(AppError::Internal)?;

    let mut csv = String::from("No,Full name\n");
    let mut count = 0usize;
    let mut missing = Vec::new();
    let mut unconfirmed = 0usize;
    for row in rows.iter().filter(|r| !is_online(&r.participation_type)) {
        let confirmed = row.seat_confirmed(event.deposit_enabled);
        match (row.legal_name.as_deref(), confirmed) {
            (Some(name), true) => {
                count += 1;
                csv.push_str(&format!("{count},{}\n", csv_cell(name)));
            }
            (None, true) => missing.push(row.name.clone()),
            (Some(_), false) => unconfirmed += 1,
            (None, false) => {}
        }
    }

    tracing::info!(
        event_id = %event.id,
        count,
        missing = missing.len(),
        unconfirmed,
        staff_fingerprint = %state.log_fingerprint(&claims.email),
        "venue names exported"
    );
    if let Some(kv) = &state.events_kv {
        let _ = crate::audit_store::append_event_audit(
            kv,
            &event.id,
            crate::audit_store::create_entry(
                &claims.email,
                crate::audit_store::AuditAction::VenueNamesExported,
                &format!("{count} names"),
                "venue name list exported",
            ),
            state.d1.as_deref(),
        )
        .await;
    }

    Ok(ApiOk::new(VenueNamesResponse {
        csv,
        filename: format!("venue-names-{}.csv", event.slug),
        count,
        missing,
        unconfirmed,
    }))
}

#[derive(Debug, Serialize)]
pub struct AttendeeExportResponse {
    pub csv: String,
    pub filename: String,
    /// Rows in `csv`.
    pub count: usize,
}

/// Deposit state in words for the export; empty when there is no deposit row.
fn deposit_word(verified: Option<i64>, rejected: Option<i64>) -> &'static str {
    match (verified, rejected) {
        (_, Some(1)) => "rejected",
        (Some(1), _) => "verified",
        (Some(_), _) => "pending",
        (None, _) => "",
    }
}

/// GET /api/events/{id}/attendee-export — every registration with its real
/// name and contact details, for the organizer's own records. Organizers
/// only, like the venue list: door staff get 403. Audited.
#[worker::send]
pub async fn attendee_export(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(event_id): Path<String>,
) -> Result<ApiOk<AttendeeExportResponse>, crate::error::WorkerError> {
    let event =
        resolve_event_for_organizer(&state, &claims, Some(&event_id), "export attendees").await?;
    let db = state
        .d1
        .as_deref()
        .ok_or_else(|| AppError::Internal("D1 database not available".to_string()))?;
    let rows = crate::db::attendee_legal_names::export_roster(db, &event.id)
        .await
        .map_err(AppError::Internal)?;

    let mut csv = String::from(
        "No,Ticket code,Name,Real full name,Email,Contact channel,Contact handle,Seat type,Approval,Deposit,Checked in at,Registered at\n",
    );
    for (i, r) in rows.iter().enumerate() {
        let seat =
            ParticipationType::parse(r.participation_type.as_deref().unwrap_or("")).display();
        let cells = [
            r.display_code.as_deref().unwrap_or(""),
            r.name.as_deref().unwrap_or(""),
            r.legal_name.as_deref().unwrap_or(""),
            r.email.as_deref().unwrap_or(""),
            r.contact_channel.as_deref().unwrap_or(""),
            r.contact_handle.as_deref().unwrap_or(""),
            seat,
            r.approval_status.as_deref().unwrap_or(""),
            deposit_word(r.verified, r.rejected),
            r.checked_in_at.as_deref().unwrap_or(""),
            r.created_at.as_deref().unwrap_or(""),
        ];
        let line = cells
            .iter()
            .map(|c| csv_cell(c))
            .collect::<Vec<_>>()
            .join(",");
        csv.push_str(&format!("{},{line}\n", i + 1));
    }
    let count = rows.len();

    tracing::info!(
        event_id = %event.id,
        count,
        staff_fingerprint = %state.log_fingerprint(&claims.email),
        "attendees exported"
    );
    if let Some(kv) = &state.events_kv {
        let _ = crate::audit_store::append_event_audit(
            kv,
            &event.id,
            crate::audit_store::create_entry(
                &claims.email,
                crate::audit_store::AuditAction::AttendeesExported,
                &format!("{count} rows"),
                "attendee list exported",
            ),
            state.d1.as_deref(),
        )
        .await;
    }

    Ok(ApiOk::new(AttendeeExportResponse {
        csv,
        filename: format!("attendees-{}.csv", event.slug),
        count,
    }))
}
