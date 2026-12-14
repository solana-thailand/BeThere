//! Real full names for venue entry (`attendee_legal_names`, migration 0069).
//!
//! Written at registration or later from the ticket page, read only by the
//! organizer's venue list (`GET /api/events/{id}/venue-names`). Kept apart
//! from `attendees` so it can be exported and deleted on its own; the event
//! purge deletes it with the event (`sql/event_purge.sql`).

use serde::Deserialize;
use worker::D1Database;
use worker::d1::D1Type;

/// Store (or replace) one attendee's name. `legal_name` must already be
/// cleaned by `normalize_legal_name`.
pub async fn upsert(
    db: &D1Database,
    event_id: &str,
    attendee_id: &str,
    legal_name: &str,
    now: &str,
) -> Result<(), String> {
    db.prepare(
        "INSERT INTO attendee_legal_names (event_id, attendee_id, legal_name, updated_at) \
         VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(event_id, attendee_id) DO UPDATE SET \
         legal_name = excluded.legal_name, updated_at = excluded.updated_at",
    )
    .bind_refs(&[
        D1Type::Text(event_id),
        D1Type::Text(attendee_id),
        D1Type::Text(legal_name),
        D1Type::Text(now),
    ])
    .map_err(|e| format!("D1 legal_name upsert bind: {e:?}"))?
    .run()
    .await
    .map_err(|e| format!("D1 legal_name upsert: {e:?}"))?;
    Ok(())
}

/// Whether the attendee has given a name for this event.
pub async fn has_name(db: &D1Database, event_id: &str, attendee_id: &str) -> Result<bool, String> {
    let stmt = db
        .prepare(
            "SELECT 1 AS present FROM attendee_legal_names \
             WHERE event_id = ?1 AND attendee_id = ?2",
        )
        .bind_refs(&[D1Type::Text(event_id), D1Type::Text(attendee_id)])
        .map_err(|e| format!("D1 legal_name read bind: {e:?}"))?;
    let rows = crate::db::d1_safe::safe_all_rows(&stmt).await?;
    Ok(!rows.is_empty())
}

/// The signed-in person's own registration for an event, found by email.
#[derive(Debug, Clone, Deserialize)]
pub struct OwnRegistration {
    pub id: String,
    #[serde(default)]
    pub participation_type: String,
}

/// Find the attendee row the email registered for this event, if any.
pub async fn own_registration(
    db: &D1Database,
    event_id: &str,
    email: &str,
) -> Result<Option<OwnRegistration>, String> {
    db.prepare(
        "SELECT id, participation_type FROM attendees \
         WHERE event_id = ?1 AND LOWER(email) = LOWER(?2) LIMIT 1",
    )
    .bind_refs(&[D1Type::Text(event_id), D1Type::Text(email)])
    .map_err(|e| format!("D1 own registration bind: {e:?}"))?
    .first::<OwnRegistration>(None)
    .await
    .map_err(|e| format!("D1 own registration: {e:?}"))
}

/// One approved registration, with its venue name and deposit state.
#[derive(Debug, Clone, Deserialize)]
pub struct VenueRosterRow {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub participation_type: String,
    pub legal_name: Option<String>,
    /// `deposit_statuses.verified`; `None` when there is no deposit row.
    pub verified: Option<i64>,
    /// `deposit_statuses.rejected`; `None` when there is no deposit row.
    pub rejected: Option<i64>,
}

impl VenueRosterRow {
    /// Holds a seat: no deposit needed, or a verified deposit that was not
    /// rejected (waived guests and staff have a verified ฿0 row).
    pub fn seat_confirmed(&self, deposit_enabled: bool) -> bool {
        match deposit_enabled {
            false => true,
            true => self.verified == Some(1) && self.rejected != Some(1),
        }
    }
}

/// Every approved registration for the event, oldest first. The caller keeps
/// the in-person ones (participation types are matched by the domain parser,
/// not in SQL).
pub async fn venue_roster(db: &D1Database, event_id: &str) -> Result<Vec<VenueRosterRow>, String> {
    let stmt = db
        .prepare(
            "SELECT a.name, a.participation_type, n.legal_name, d.verified, d.rejected \
             FROM attendees a \
             LEFT JOIN attendee_legal_names n \
               ON n.event_id = a.event_id AND n.attendee_id = a.id \
             LEFT JOIN deposit_statuses d \
               ON d.event_id = a.event_id AND d.attendee_id = a.id \
             WHERE a.event_id = ?1 AND LOWER(a.approval_status) = 'approved' \
             ORDER BY a.created_at, a.id",
        )
        .bind_refs(&[D1Type::Text(event_id)])
        .map_err(|e| format!("D1 venue roster bind: {e:?}"))?;
    crate::db::d1_safe::safe_all_rows(&stmt)
        .await?
        .into_iter()
        .map(|row| {
            serde_json::from_value::<VenueRosterRow>(row)
                .map_err(|e| format!("D1 venue roster row: {e}"))
        })
        .collect()
}

/// One registration for the organizer's full export, any status. Every text
/// column is optional: D1 sends NULL, and `serde(default)` does not cover an
/// explicit null.
#[derive(Debug, Clone, Deserialize)]
pub struct ExportRow {
    pub display_code: Option<String>,
    pub name: Option<String>,
    pub legal_name: Option<String>,
    pub email: Option<String>,
    pub contact_channel: Option<String>,
    pub contact_handle: Option<String>,
    pub participation_type: Option<String>,
    pub approval_status: Option<String>,
    pub verified: Option<i64>,
    pub rejected: Option<i64>,
    pub checked_in_at: Option<String>,
    pub created_at: Option<String>,
}

/// Every registration for the event, oldest first, with its real name and
/// deposit state.
pub async fn export_roster(db: &D1Database, event_id: &str) -> Result<Vec<ExportRow>, String> {
    let stmt = db
        .prepare(
            "SELECT a.display_code, a.name, n.legal_name, a.email, a.contact_channel, \
             a.contact_handle, a.participation_type, a.approval_status, d.verified, \
             d.rejected, a.checked_in_at, a.created_at \
             FROM attendees a \
             LEFT JOIN attendee_legal_names n \
               ON n.event_id = a.event_id AND n.attendee_id = a.id \
             LEFT JOIN deposit_statuses d \
               ON d.event_id = a.event_id AND d.attendee_id = a.id \
             WHERE a.event_id = ?1 \
             ORDER BY a.created_at, a.id",
        )
        .bind_refs(&[D1Type::Text(event_id)])
        .map_err(|e| format!("D1 export roster bind: {e:?}"))?;
    crate::db::d1_safe::safe_all_rows(&stmt)
        .await?
        .into_iter()
        .map(|row| {
            serde_json::from_value::<ExportRow>(row)
                .map_err(|e| format!("D1 export roster row: {e}"))
        })
        .collect()
}
