//! D1 for the badge app: links, pairing codes, the replay guard, the Live
//! command counter and the tickets read (migration 0071). The SQL is tested
//! on the real migrations in `tests/security/test_badge_sql.py`.

use serde_json::Value;
use worker::{D1Database, D1Type};

use crate::db::d1_safe::safe_all_rows;
use crate::db::person::person_emails_of;

/// Link a badge to an account; relinking replaces the badge's row.
pub const LINK_UPSERT_SQL: &str = "INSERT INTO badge_links (badge_id, email, badge_user, linked_at) \
     VALUES (?1, ?2, ?3, ?4) \
     ON CONFLICT(badge_id) DO UPDATE SET email = excluded.email, \
       badge_user = excluded.badge_user, linked_at = excluded.linked_at";

/// The account a badge is linked to.
pub const LINK_EMAIL_SQL: &str = "SELECT email FROM badge_links WHERE badge_id = ?1";

/// The badges linked to any email of the person.
pub const MY_BADGES_SQL: &str = concat!(
    "SELECT badge_id, linked_at FROM badge_links WHERE email IN ",
    person_emails_of!("?1"),
    " ORDER BY linked_at DESC"
);

/// Unlink one of the person's badges (never someone else's).
pub const UNLINK_SQL: &str = concat!(
    "DELETE FROM badge_links WHERE badge_id = ?2 AND email IN ",
    person_emails_of!("?1")
);

/// PDPA erasure: the person's badge links.
pub const ERASE_SQL: &str = "DELETE FROM badge_links WHERE email = ?1";

/// Drop expired codes, and this badge's earlier unused ones (one live code per badge).
pub const PAIRING_PRUNE_SQL: &str =
    "DELETE FROM badge_pairings WHERE expires_ms < ?1 OR (badge_id = ?2 AND used_ms IS NULL)";

pub const PAIRING_INSERT_SQL: &str = "INSERT INTO badge_pairings (code, badge_id, badge_user, expires_ms) \
     VALUES (?1, ?2, ?3, ?4)";

/// A code that can still be confirmed.
pub const PAIRING_PEEK_SQL: &str = "SELECT badge_id, expires_ms FROM badge_pairings \
     WHERE code = ?1 AND used_ms IS NULL AND expires_ms > ?2";

/// Use a code: the check and the claim in one statement, so two confirms
/// racing get one row between them.
pub const PAIRING_CONSUME_SQL: &str = "UPDATE badge_pairings SET used_ms = ?2 \
     WHERE code = ?1 AND used_ms IS NULL AND expires_ms > ?2 \
     RETURNING badge_id, badge_user";

/// Claim a request id: a row back means first time, none means a replay.
pub const REQUEST_CLAIM_SQL: &str = "INSERT OR IGNORE INTO badge_requests (request_id, seen_ms) \
     VALUES (?1, ?2) RETURNING request_id";

pub const REQUEST_PRUNE_SQL: &str = "DELETE FROM badge_requests WHERE seen_ms < ?1";

/// The next Live command seq for an event tag, 1 the first time.
pub const SEQ_NEXT_SQL: &str = "INSERT INTO badge_command_seq (tag, seq) VALUES (?1, 1) \
     ON CONFLICT(tag) DO UPDATE SET seq = seq + 1 RETURNING seq";

/// The person's approved registrations at active events that have not ended
/// (`?2` = now, ms; no end time = start + 12 h, as `wire::event_not_ended`).
/// In-person is decided in Rust (`ParticipationType::parse`).
pub const TICKETS_SQL: &str = concat!(
    "SELECT a.id AS id, e.slug AS slug, e.name AS name, \
       e.event_start_ms AS start_ms, COALESCE(e.event_end_ms, 0) AS end_ms, \
       COALESCE(e.time_tba, 0) AS tba, COALESCE(e.location, '') AS place, \
       COALESCE(a.participation_type, '') AS pt, \
       COALESCE(e.escrow_pda, '') AS escrow, COALESCE(e.escrow_status, '') AS escrow_status \
     FROM attendees a JOIN events e ON e.id = a.event_id \
     WHERE LOWER(a.email) IN ",
    person_emails_of!("?1"),
    " AND LOWER(COALESCE(a.approval_status, '')) = 'approved' \
       AND e.status = 'active' \
       AND (CASE WHEN COALESCE(e.event_end_ms, 0) > e.event_start_ms \
                 THEN e.event_end_ms ELSE e.event_start_ms + 43200000 END) > ?2 \
     ORDER BY e.event_start_ms, e.slug LIMIT 16"
);

fn stmt<'a>(
    db: &D1Database,
    sql: &str,
    binds: &[D1Type<'a>],
) -> Result<worker::D1PreparedStatement, String> {
    db.prepare(sql)
        .bind_refs(binds)
        .map_err(|e| format!("D1 badge bind: {e:?}"))
}

async fn rows(db: &D1Database, sql: &str, binds: &[D1Type<'_>]) -> Result<Vec<Value>, String> {
    safe_all_rows(&stmt(db, sql, binds)?).await
}

async fn run(db: &D1Database, sql: &str, binds: &[D1Type<'_>]) -> Result<usize, String> {
    let result = stmt(db, sql, binds)?
        .run()
        .await
        .map_err(|e| format!("D1 badge run: {e:?}"))?;
    Ok(result
        .meta()
        .ok()
        .flatten()
        .and_then(|m| m.changes)
        .unwrap_or(0))
}

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn int(row: &Value, key: &str) -> i64 {
    row.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// Claim `request_id` (first time: true). Ids older than two minutes go first.
pub async fn claim_request(db: &D1Database, request_id: &str, now_ms: i64) -> Result<bool, String> {
    let cutoff = (now_ms - 120_000) as f64;
    run(db, REQUEST_PRUNE_SQL, &[D1Type::Real(cutoff)]).await?;
    let fresh = rows(
        db,
        REQUEST_CLAIM_SQL,
        &[D1Type::Text(request_id), D1Type::Real(now_ms as f64)],
    )
    .await?;
    Ok(!fresh.is_empty())
}

/// Store a new pairing code for `badge_id`, replacing its earlier unused one.
pub async fn create_pairing(
    db: &D1Database,
    code: &str,
    badge_id: &str,
    badge_user: &str,
    now_ms: i64,
    expires_ms: i64,
) -> Result<(), String> {
    run(
        db,
        PAIRING_PRUNE_SQL,
        &[D1Type::Real(now_ms as f64), D1Type::Text(badge_id)],
    )
    .await?;
    run(
        db,
        PAIRING_INSERT_SQL,
        &[
            D1Type::Text(code),
            D1Type::Text(badge_id),
            D1Type::Text(badge_user),
            D1Type::Real(expires_ms as f64),
        ],
    )
    .await?;
    Ok(())
}

/// The badge id and expiry of a code that can still be confirmed.
pub async fn peek_pairing(
    db: &D1Database,
    code: &str,
    now_ms: i64,
) -> Result<Option<(String, i64)>, String> {
    let found = rows(
        db,
        PAIRING_PEEK_SQL,
        &[D1Type::Text(code), D1Type::Real(now_ms as f64)],
    )
    .await?;
    Ok(found
        .first()
        .map(|r| (text(r, "badge_id"), int(r, "expires_ms"))))
}

/// Use a code and link its badge to `email`. `None`: expired, used or unknown.
pub async fn confirm_pairing(
    db: &D1Database,
    code: &str,
    email: &str,
    now_ms: i64,
) -> Result<Option<String>, String> {
    let used = rows(
        db,
        PAIRING_CONSUME_SQL,
        &[D1Type::Text(code), D1Type::Real(now_ms as f64)],
    )
    .await?;
    let Some(row) = used.first() else {
        return Ok(None);
    };
    let badge_id = text(row, "badge_id");
    let badge_user = text(row, "badge_user");
    run(
        db,
        LINK_UPSERT_SQL,
        &[
            D1Type::Text(&badge_id),
            D1Type::Text(email),
            D1Type::Text(&badge_user),
            D1Type::Real(now_ms as f64),
        ],
    )
    .await?;
    Ok(Some(badge_id))
}

/// The email a badge is linked to.
pub async fn linked_email(db: &D1Database, badge_id: &str) -> Result<Option<String>, String> {
    let found = rows(db, LINK_EMAIL_SQL, &[D1Type::Text(badge_id)]).await?;
    Ok(found
        .first()
        .map(|r| text(r, "email"))
        .filter(|e| !e.is_empty()))
}

/// One linked badge, for the account page.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LinkedBadge {
    pub badge_id: String,
    pub linked_at_ms: i64,
}

pub async fn my_badges(db: &D1Database, email: &str) -> Result<Vec<LinkedBadge>, String> {
    Ok(rows(db, MY_BADGES_SQL, &[D1Type::Text(email)])
        .await?
        .iter()
        .map(|r| LinkedBadge {
            badge_id: text(r, "badge_id"),
            linked_at_ms: int(r, "linked_at"),
        })
        .collect())
}

/// Unlink one of the person's badges; true when a row went.
pub async fn unlink(db: &D1Database, email: &str, badge_id: &str) -> Result<bool, String> {
    Ok(run(
        db,
        UNLINK_SQL,
        &[D1Type::Text(email), D1Type::Text(badge_id)],
    )
    .await?
        > 0)
}

/// PDPA erasure of `email`'s badge links.
pub async fn erase(db: &D1Database, email: &str) -> Result<(), String> {
    run(db, ERASE_SQL, &[D1Type::Text(email)]).await.map(|_| ())
}

/// The next Live command seq for `tag`.
pub async fn next_seq(db: &D1Database, tag: &str) -> Result<i64, String> {
    let found = rows(db, SEQ_NEXT_SQL, &[D1Type::Text(tag)]).await?;
    found
        .first()
        .map(|r| int(r, "seq"))
        .filter(|s| *s > 0)
        .ok_or_else(|| "D1 badge seq: no row back".to_string())
}

/// One registration row of `TICKETS_SQL`.
#[derive(Debug, Clone)]
pub struct TicketRow {
    pub attendee_id: String,
    pub slug: String,
    pub name: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub time_tba: bool,
    pub place: String,
    pub participation_type: String,
    /// The escrow PDA and its status (`initialized` when it is on chain).
    pub escrow_pda: String,
    pub escrow_status: String,
}

pub async fn ticket_rows(
    db: &D1Database,
    email: &str,
    now_ms: i64,
) -> Result<Vec<TicketRow>, String> {
    Ok(rows(
        db,
        TICKETS_SQL,
        &[D1Type::Text(email), D1Type::Real(now_ms as f64)],
    )
    .await?
    .iter()
    .map(|r| TicketRow {
        attendee_id: text(r, "id"),
        slug: text(r, "slug"),
        name: text(r, "name"),
        start_ms: int(r, "start_ms"),
        end_ms: int(r, "end_ms"),
        time_tba: int(r, "tba") != 0,
        place: text(r, "place"),
        participation_type: text(r, "pt"),
        escrow_pda: text(r, "escrow"),
        escrow_status: text(r, "escrow_status"),
    })
    .collect())
}
