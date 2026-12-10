//! Attendee check-in, walk-in registration, QR generation, and cache flush.

use serde::{Deserialize, Serialize};

use super::types::{ApiError, ApiResponse};
use super::{api_get, api_post, cache_invalidate, cached_get, fetch::response_json};

// ===== Walk-in Registration Types =====

/// Request body for POST /api/walkin/register
#[derive(Debug, Clone, Serialize)]
pub struct WalkinRegisterRequest {
    pub event_id: String,
    pub name: String,
    pub email: String,
    pub phone: Option<String>,
    /// Staff override: register walk-in even when in-person capacity is reached.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub override_capacity: bool,
}

/// Response from POST /api/walkin/register
#[derive(Debug, Clone, Deserialize, Default)]
pub struct WalkinRegisterResponse {
    pub claim_token: String,
    pub claim_url: String,
}

// ===== Walk-in CSV Export & Sync Types =====

/// Walk-in attendee info from GET /api/walkin/list
#[derive(Debug, Clone, Deserialize)]
pub struct WalkinAttendeeInfo {
    pub event_id: String,
    pub name: String,
    pub email: String,
    pub phone: Option<String>,
    pub claim_token: String,
    pub checked_in_at: String,
    pub checked_in_by: String,
    pub wallet_address: Option<String>,
    pub claimed_at: Option<String>,
}

/// Response from GET /api/walkin/list
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WalkinListResponse {
    pub attendees: Vec<WalkinAttendeeInfo>,
    pub count: usize,
}

/// Response from GET /api/walkin/export
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WalkinExportResponse {
    pub csv: String,
    pub filename: String,
    pub count: usize,
}

/// Response for GET /api/events/{id}/venue-names (migration 0069).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct VenueNamesResponse {
    pub csv: String,
    pub filename: String,
    pub count: usize,
    /// Registered names of confirmed in-person seats with no real name yet.
    #[serde(default)]
    pub missing: Vec<String>,
    /// In-person registrations with a name but no confirmed seat yet.
    #[serde(default)]
    pub unconfirmed: usize,
}

/// Response for POST /api/my-registration/{slug}/legal-name.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct SaveLegalNameResponse {
    #[serde(default)]
    pub saved: bool,
}

/// GET /api/events/{id}/venue-names — the organizer's list for the venue.
pub async fn export_venue_names(event_id: &str) -> Result<VenueNamesResponse, ApiError> {
    let path = format!("/events/{}/venue-names", urlencoding::encode(event_id));
    let response = api_get(&path).await?;
    let result: ApiResponse<VenueNamesResponse> =
        response_json(&response).await.map_err(|e| ApiError {
            message: format!("Failed to parse response: {e}"),
            status: 0,
        })?;
    match (result.success, result.data) {
        (true, Some(data)) => Ok(data),
        _ => Err(ApiError {
            message: result.error.unwrap_or("Unknown error".to_string()),
            status: 0,
        }),
    }
}

/// GET /api/events/{id}/attendee-export — every registration with its real
/// name and contacts (organizers only). Same shape as the walk-in export.
pub async fn export_attendees(event_id: &str) -> Result<WalkinExportResponse, ApiError> {
    let path = format!("/events/{}/attendee-export", urlencoding::encode(event_id));
    let response = api_get(&path).await?;
    let result: ApiResponse<WalkinExportResponse> =
        response_json(&response).await.map_err(|e| ApiError {
            message: format!("Failed to parse response: {e}"),
            status: 0,
        })?;
    match (result.success, result.data) {
        (true, Some(data)) => Ok(data),
        _ => Err(ApiError {
            message: result.error.unwrap_or("Unknown error".to_string()),
            status: 0,
        }),
    }
}

/// POST /api/my-registration/{slug}/legal-name — save one's own real name.
pub async fn save_my_legal_name(
    slug: &str,
    legal_name: &str,
) -> Result<SaveLegalNameResponse, ApiError> {
    let path = format!("/my-registration/{}/legal-name", urlencoding::encode(slug));
    let body = serde_json::json!({ "legal_name": legal_name });
    super::api_post_json(&path, &body).await
}

/// Request body for POST /api/walkin/sync
#[derive(Debug, Clone, Serialize)]
pub struct WalkinSyncRequest {
    pub event_id: String,
}

/// Response from POST /api/walkin/sync
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WalkinSyncResponse {
    pub synced: u32,
    pub skipped: u32,
    pub errors: Vec<String>,
    pub total_walkins: usize,
}

// ===== Attendee API functions =====

use super::types::{AttendeeData, AttendeesData, CheckInData, GenerateQrData};

/// GET /api/attendees
/// Returns attendees with cursor-based pagination and stats.
///
/// Results are cached client-side for 30 seconds (B5).
/// Call `invalidate_attendee_cache()` after mutations (check-in, QR gen).
pub async fn get_attendees(
    event_id: Option<&str>,
    cursor: Option<usize>,
    limit: Option<usize>,
) -> Result<AttendeesData, ApiError> {
    let mut path = "/attendees".to_string();
    let mut params = Vec::new();

    if let Some(id) = event_id
        && !id.is_empty()
    {
        params.push(format!("event_id={id}"));
    }
    if let Some(c) = cursor {
        params.push(format!("cursor={c}"));
    }
    if let Some(l) = limit {
        params.push(format!("limit={l}"));
    }

    if !params.is_empty() {
        path = format!("{path}?{}", params.join("&"));
    }

    let json = cached_get(&path).await?;

    let wrapper: ApiResponse<AttendeesData> =
        serde_json::from_str(&json).map_err(|e| ApiError {
            message: format!("Failed to parse attendees: {e}"),
            status: 0,
        })?;

    wrapper.data.ok_or_else(|| ApiError {
        message: wrapper.error.unwrap_or("No data".to_string()),
        status: 0,
    })
}

/// Every roster page for an event, walked through `next_cursor`.
///
/// The roster used to stop at the first page (200), so a larger event lost
/// everyone after it (`.issues/151` C). Stats are computed server-side over
/// the whole event, so the first page's copy is the one kept.
pub async fn get_all_attendees(event_id: Option<&str>) -> Result<AttendeesData, ApiError> {
    let mut all = get_attendees(event_id, None, None).await?;
    let mut cursor = all.next_cursor;
    let mut last = None;
    while let Some(next) = cursor {
        if last.is_some_and(|prev| next <= prev) {
            return Err(ApiError {
                message: "Attendees API returned a cursor that did not advance".into(),
                status: 0,
            });
        }
        let page = get_attendees(event_id, Some(next), None).await?;
        all.attendees.extend(page.attendees);
        last = Some(next);
        cursor = page.next_cursor;
    }
    all.next_cursor = None;
    all.has_more = false;
    Ok(all)
}

/// Invalidate the client-side attendee cache.
/// Call this after any mutation that changes attendee data
/// (check-in, QR generation, bulk operations).
pub fn invalidate_attendee_cache() {
    cache_invalidate("/attendees");
    cache_invalidate("/attendee/");
}

/// GET /api/attendee/:id
/// Returns a single attendee by their api_id.
///
/// Results are cached client-side for 30 seconds (B5).
pub async fn get_attendee(id: &str, event_id: Option<&str>) -> Result<AttendeeData, ApiError> {
    let path = match event_id {
        Some(eid) if !eid.is_empty() => format!("/attendee/{id}?event_id={eid}"),
        _ => format!("/attendee/{id}"),
    };

    let json = cached_get(&path).await?;

    let wrapper: ApiResponse<AttendeeData> = serde_json::from_str(&json).map_err(|e| ApiError {
        message: format!("Failed to parse attendee: {e}"),
        status: 0,
    })?;

    wrapper.data.ok_or_else(|| ApiError {
        message: wrapper.error.unwrap_or("No data".to_string()),
        status: 0,
    })
}

/// GET /api/public/ticket/:id?event_id=xxx
/// Public — no auth required. Returns attendee ticket data with QR image.
///
/// Intentionally bypasses the in-memory API cache to prevent stale
/// ticket data from one event leaking into another event's ticket page.
/// Ticket data is user-specific and event-specific — it must always
/// be fetched fresh from the server.
pub async fn get_public_ticket(
    attendee_id: &str,
    event_id: Option<&str>,
) -> Result<AttendeeData, ApiError> {
    let path = match event_id {
        Some(eid) if !eid.is_empty() => {
            format!("/public/ticket/{attendee_id}?event_id={eid}")
        }
        _ => format!("/public/ticket/{attendee_id}"),
    };

    // Use direct api_get_no_cache instead of cached_get to avoid serving stale
    // ticket data from a different event or attendee. Also bypasses browser HTTP
    // cache via RequestCache::NoStore to prevent stale CDN/cached responses.
    let response = super::api_get_no_cache(&path).await?;

    if !response.ok() {
        let body: ApiResponse<()> =
            super::fetch::response_json(&response)
                .await
                .unwrap_or(ApiResponse {
                    success: false,
                    data: None,
                    error: Some("Request failed".to_string()),
                    correlation_id: None,
                });
        return Err(ApiError {
            message: body.error.unwrap_or_default(),
            status: response.status(),
        });
    }

    let json = super::fetch::response_text(&response).await?;

    let wrapper: ApiResponse<AttendeeData> = serde_json::from_str(&json).map_err(|e| ApiError {
        message: format!("Failed to parse ticket data: {e}"),
        status: 0,
    })?;

    wrapper.data.ok_or_else(|| ApiError {
        message: wrapper.error.unwrap_or("No data".to_string()),
        status: 0,
    })
}

/// `{ "attendee_id": … }` from the by-code lookup.
#[derive(Debug, Clone, Default, Deserialize)]
struct AttendeeIdByCode {
    attendee_id: String,
}

/// GET /api/attendees/by-code/:code?event_id=xxx (staff, .issues/178)
///
/// Resolves a ticket's booking code to the attendee id within one event. The
/// scanner then runs its normal `get_attendee` + `check_in` flow with that id,
/// so the code itself unlocks nothing. Not cached: a code typed at the door
/// must hit the server's event-access check every time.
pub async fn lookup_attendee_id_by_code(
    code: &event_checkin_domain::models::attendee::DisplayCode,
    event_id: Option<&str>,
) -> Result<String, ApiError> {
    let path = match event_id {
        Some(eid) if !eid.is_empty() => format!("/attendees/by-code/{code}?event_id={eid}"),
        _ => format!("/attendees/by-code/{code}"),
    };
    let response = super::api_get_no_cache(&path).await?;
    if !response.ok() {
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Request failed".to_string()),
            correlation_id: None,
        });
        return Err(ApiError {
            message: body.error.unwrap_or_default(),
            status: response.status(),
        });
    }
    let json = super::fetch::response_text(&response).await?;
    let wrapper: ApiResponse<AttendeeIdByCode> =
        serde_json::from_str(&json).map_err(|e| ApiError {
            message: format!("Failed to parse code lookup: {e}"),
            status: 0,
        })?;
    wrapper.data.map(|d| d.attendee_id).ok_or_else(|| ApiError {
        message: wrapper.error.unwrap_or("No data".to_string()),
        status: 0,
    })
}

/// POST /api/checkin/:id
/// Check in an attendee by their api_id.
pub async fn check_in(
    id: &str,
    event_id: Option<&str>,
    online: bool,
) -> Result<CheckInData, ApiError> {
    let mut path = match event_id {
        Some(eid) if !eid.is_empty() => format!("/checkin/{id}?event_id={eid}"),
        _ => format!("/checkin/{id}"),
    };
    if online {
        path = format!("{path}&online=true");
    }
    let response = api_post(&path).await?;

    if !response.ok() {
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Check-in failed".to_string()),
            correlation_id: None,
        });
        return Err(ApiError {
            message: body.error.unwrap_or_default(),
            status: 0,
        });
    }

    let wrapper: ApiResponse<CheckInData> =
        response_json(&response).await.map_err(|e| ApiError {
            message: format!("Failed to parse check-in response: {e}"),
            status: 0,
        })?;

    wrapper.data.ok_or_else(|| ApiError {
        message: wrapper.error.unwrap_or("No data".to_string()),
        status: 0,
    })
}

/// Undo (revert) a recent check-in for an attendee.
///
/// Calls `POST /api/attendees/{id}/undo-checkin?event_id=...`.
/// Returns `Ok(())` on success. On 404 the backend may not support undo yet —
/// the caller should handle that gracefully.
pub async fn undo_check_in(attendee_id: &str, event_id: Option<&str>) -> Result<(), ApiError> {
    let mut path = format!("/attendees/{attendee_id}/undo-checkin");
    if let Some(eid) = event_id
        && !eid.is_empty()
    {
        path = format!("{path}?event_id={eid}");
    }

    let response = api_post(&path).await?;

    if !response.ok() {
        let status = response.status();
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Undo check-in failed".to_string()),
            correlation_id: None,
        });
        return Err(ApiError {
            message: body.error.unwrap_or_default(),
            status,
        });
    }

    Ok(())
}

/// DELETE /api/attendee/:id?event_id=xxx
/// Delete an attendee from the system (sheet row + KV data).
pub async fn delete_attendee(attendee_id: &str, event_id: Option<&str>) -> Result<(), ApiError> {
    let path = match event_id {
        Some(eid) if !eid.is_empty() => format!("/attendee/{attendee_id}?event_id={eid}"),
        _ => format!("/attendee/{attendee_id}"),
    };
    let response = super::api_delete(&path).await?;
    if response.status() >= 400 {
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Delete failed".to_string()),
            correlation_id: None,
        });
        return Err(ApiError {
            message: body.error.unwrap_or_default(),
            status: response.status(),
        });
    }
    Ok(())
}

/// Response shape for participation_type override.
/// Mirrors PATCH /api/attendee/{id}/participation-type.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct ParticipationTypeUpdate {
    pub attendee_id: String,
    pub event_id: String,
    pub participation_type: String,
    #[serde(default)]
    pub sheet_row_updated: bool,
    #[serde(default)]
    pub d1_updated: bool,
}

/// Request body for PATCH /api/attendee/:id/participation-type.
#[derive(Debug, Clone, Serialize)]
struct ParticipationTypeBody<'a> {
    participation_type: &'a str,
}

/// PATCH /api/attendee/:id/participation-type?event_id=xxx
///
/// Manually override an attendee's participation_type (In-Person ⇄ Online).
/// Use case: attendee chose the deposit flow, never returned to the system,
/// and later confirmed out-of-band that they'll attend online (or vice versa).
///
/// `new_value` must be exactly "In-Person" or "Online" — the backend rejects
/// anything else. Deposit records are left intact; this is purely a
/// participation-mode change.
pub async fn update_participation_type(
    attendee_id: &str,
    event_id: Option<&str>,
    new_value: &str,
) -> Result<ParticipationTypeUpdate, ApiError> {
    let path = match event_id {
        Some(eid) if !eid.is_empty() => {
            format!("/attendee/{attendee_id}/participation-type?event_id={eid}")
        }
        _ => format!("/attendee/{attendee_id}/participation-type"),
    };
    let body = ParticipationTypeBody {
        participation_type: new_value,
    };
    super::api_patch_json(&path, &body).await
}

/// Body for `PUT /api/attendee/{id}/attendance-answer`; `None` clears.
#[derive(serde::Serialize)]
struct AttendanceAnswerBody {
    answer: Option<event_checkin_domain::models::attendee::AttendanceAnswer>,
}

/// PUT /api/attendee/{id}/attendance-answer — record (or clear) what a
/// registrant said when asked whether they can still come.
pub async fn set_attendance_answer(
    attendee_id: &str,
    event_id: Option<&str>,
    answer: Option<event_checkin_domain::models::attendee::AttendanceAnswer>,
) -> Result<serde_json::Value, ApiError> {
    let path = match event_id {
        Some(eid) if !eid.is_empty() => {
            format!("/attendee/{attendee_id}/attendance-answer?event_id={eid}")
        }
        _ => format!("/attendee/{attendee_id}/attendance-answer"),
    };
    super::api_put_json(&path, &AttendanceAnswerBody { answer }).await
}

// ===== Walk-in API functions =====

/// POST /api/walkin/register
/// Register a walk-in attendee for an event.
pub async fn register_walkin(
    req: &WalkinRegisterRequest,
) -> Result<WalkinRegisterResponse, ApiError> {
    let response = super::api_post_json("/walkin/register", req).await?;
    Ok(response)
}

/// GET /api/walkin/list?event_id=xxx
/// List all walk-in attendees for an event.
pub async fn list_walkins(event_id: &str) -> Result<WalkinListResponse, ApiError> {
    let path = format!("/walkin/list?event_id={event_id}");
    let cached = cached_get(&path).await?;
    let response: ApiResponse<WalkinListResponse> =
        serde_json::from_str(&cached).unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Failed to parse response".to_string()),
            correlation_id: None,
        });
    if !response.success {
        return Err(ApiError {
            message: response.error.unwrap_or("Unknown error".to_string()),
            status: 0,
        });
    }
    response.data.ok_or_else(|| ApiError {
        message: "No data in response".to_string(),
        status: 0,
    })
}

/// GET /api/walkin/export?event_id=xxx
/// Export walk-in attendees as CSV.
pub async fn export_walkin_csv(event_id: &str) -> Result<WalkinExportResponse, ApiError> {
    let path = format!("/walkin/export?event_id={event_id}");
    let response = api_get(&path).await?;
    let result: ApiResponse<WalkinExportResponse> =
        response_json(&response).await.map_err(|e| ApiError {
            message: format!("Failed to parse response: {e}"),
            status: 0,
        })?;

    if !result.success {
        return Err(ApiError {
            message: result.error.unwrap_or("Unknown error".to_string()),
            status: 0,
        });
    }

    result.data.ok_or_else(|| ApiError {
        message: "No data in response".to_string(),
        status: 0,
    })
}

/// POST /api/walkin/sync
/// Sync walk-in attendees to Google Sheet.
pub async fn sync_walkins(event_id: &str) -> Result<WalkinSyncResponse, ApiError> {
    let req = WalkinSyncRequest {
        event_id: event_id.to_string(),
    };
    let response = super::api_post_json("/walkin/sync", &req).await?;
    Ok(response)
}

// ===== QR Generation & Cache Flush =====

/// POST /api/generate-qrs?force={force}
/// Bulk generate QR codes for all approved attendees.
///
/// When `force` is true, regenerates QR URLs even for attendees
/// that already have one (overwrites existing).
pub async fn generate_qrs(force: bool, event_id: Option<&str>) -> Result<GenerateQrData, ApiError> {
    let path = match (force, event_id) {
        (true, Some(eid)) if !eid.is_empty() => format!("/generate-qrs?force=true&event_id={eid}"),
        (false, Some(eid)) if !eid.is_empty() => format!("/generate-qrs?event_id={eid}"),
        (true, None) | (true, Some(_)) => "/generate-qrs?force=true".to_string(),
        _ => "/generate-qrs".to_string(),
    };
    let response = api_post(&path).await?;

    if !response.ok() {
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("QR generation failed".to_string()),
            correlation_id: None,
        });
        return Err(ApiError {
            message: body.error.unwrap_or_default(),
            status: 0,
        });
    }

    let wrapper: ApiResponse<GenerateQrData> =
        response_json(&response).await.map_err(|e| ApiError {
            message: format!("Failed to parse QR generation response: {e}"),
            status: 0,
        })?;

    wrapper.data.ok_or_else(|| ApiError {
        message: wrapper.error.unwrap_or("No data".to_string()),
        status: 0,
    })
}

/// Flush server-side caches (attendee list + column mapping) for an event.
pub async fn flush_cache(event_id: Option<&str>) -> Result<bool, ApiError> {
    let path = match event_id {
        Some(eid) if !eid.is_empty() => format!("/admin/flush-cache?event_id={eid}"),
        _ => "/admin/flush-cache".to_string(),
    };
    let response = api_post(&path).await?;

    if !response.ok() {
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Flush cache failed".to_string()),
            correlation_id: None,
        });
        return Err(ApiError {
            message: body.error.unwrap_or("Flush cache failed".to_string()),
            status: response.status(),
        });
    }

    Ok(true)
}
