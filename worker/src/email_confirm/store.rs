//! D1 for email confirmations (migration 0073). The SQL constants are run on
//! the real migrations by `tests/security/test_email_confirm_sql.py`.

use serde_json::Value;
use worker::{D1Database, D1Type};

use crate::db::d1_safe::safe_all_rows;

/// Recent sends: per email and per wallet since `?3`, all since `?4`.
pub const COUNTS_SQL: &str = "SELECT \
     (SELECT COUNT(*) FROM email_confirmations WHERE email = ?1 AND created_ms > ?3) AS email_hour, \
     (SELECT COUNT(*) FROM email_confirmations WHERE wallet = ?2 AND created_ms > ?3) AS wallet_hour, \
     (SELECT COUNT(*) FROM email_confirmations WHERE created_ms > ?4) AS project_day";

pub const INSERT_SQL: &str = "INSERT INTO email_confirmations \
     (id, email, wallet, event_id, link_hash, code_hash, link_expires_ms, code_expires_ms, created_ms) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";

/// What the confirm page shows for a link, whatever its state.
pub const LINK_PEEK_SQL: &str = "SELECT c.email AS email, c.wallet AS wallet, \
       c.link_expires_ms AS expires_ms, COALESCE(c.confirmed_ms, 0) AS confirmed_ms, \
       COALESCE(e.name, '') AS event_name \
     FROM email_confirmations c LEFT JOIN events e ON e.id = c.event_id \
     WHERE c.link_hash = ?1";

/// Use a link: the check and the claim in one statement, so two presses get
/// one row between them.
pub const LINK_CONSUME_SQL: &str = "UPDATE email_confirmations SET confirmed_ms = ?2 \
     WHERE link_hash = ?1 AND confirmed_ms IS NULL AND link_expires_ms > ?2 \
     RETURNING email, wallet";

/// The newest open confirmation of this wallet for this email.
pub const CODE_LATEST_SQL: &str = "SELECT id, code_hash, attempts, code_expires_ms \
     FROM email_confirmations \
     WHERE wallet = ?1 AND email = ?2 AND confirmed_ms IS NULL \
     ORDER BY created_ms DESC LIMIT 1";

/// Count a wrong code.
pub const CODE_MISS_SQL: &str =
    "UPDATE email_confirmations SET attempts = attempts + 1 WHERE id = ?1";

/// Use a code: still open, under the try limit and not expired.
pub const CODE_CONSUME_SQL: &str = "UPDATE email_confirmations SET confirmed_ms = ?2 \
     WHERE id = ?1 AND confirmed_ms IS NULL AND attempts < ?3 AND code_expires_ms > ?2 \
     RETURNING email, wallet";

/// After a confirmation, the other open mails for the pair are spent too.
pub const SUPERSEDE_SQL: &str = "UPDATE email_confirmations SET confirmed_ms = ?3 \
     WHERE email = ?1 AND wallet = ?2 AND confirmed_ms IS NULL";

/// The wallet the email is linked to now (verified links only).
pub const LINKED_WALLET_SQL: &str = "SELECT wallet_address FROM developer_profiles \
     WHERE email = LOWER(?1) AND wallet_email_verified = 1 AND COALESCE(wallet_address, '') <> ''";

/// A wallet is verified for one email at most (unique index
/// `idx_dev_profiles_verified_wallet`): before binding it to this email, its
/// verified link to any other email is cleared. The wallet moves to the
/// mailbox its owner has just proved.
pub const RELEASE_WALLET_SQL: &str = "UPDATE developer_profiles SET \
       wallet_email_verified = 0, wallet_email_verified_at = NULL, wallet_email_issuer = NULL, \
       updated_at = datetime('now') \
     WHERE LOWER(wallet_address) = LOWER(?2) AND email <> LOWER(?1) AND wallet_email_verified = 1";

/// Link (email, wallet) as proven by mail. Same shape as the Google path
/// (`db::contacts::link_verified_wallet_to_email`), issuer `email-confirm`.
pub const BIND_SQL: &str = "INSERT INTO developer_profiles \
     (email, wallet_address, wallet_email_verified, wallet_email_verified_at, wallet_email_issuer, updated_at) \
     VALUES (LOWER(?1), ?2, 1, datetime('now'), 'email-confirm', datetime('now')) \
     ON CONFLICT (email) DO UPDATE SET \
       wallet_address = excluded.wallet_address, \
       wallet_email_verified = 1, \
       wallet_email_verified_at = excluded.wallet_email_verified_at, \
       wallet_email_issuer = excluded.wallet_email_issuer, \
       updated_at = datetime('now')";

/// Enrol the email's registrations at active events that have not ended
/// (`?2` = now, ms; no end time = start + 12 h, as the badge tickets read).
/// The registration and reminder rows follow from the outbox triggers.
pub const ENROLL_SQL: &str = "INSERT OR IGNORE INTO notification_enrollments (attendee_id, event_id) \
     SELECT a.id, a.event_id FROM attendees a JOIN events e ON e.id = a.event_id \
     WHERE LOWER(a.email) = LOWER(?1) \
       AND e.status = 'active' \
       AND (CASE WHEN COALESCE(e.event_end_ms, 0) > e.event_start_ms \
                 THEN e.event_end_ms ELSE e.event_start_ms + 43200000 END) > ?2";

/// The email this wallet confirmed since `?2`: a fresh proof of the mailbox,
/// the only kind that earns a verified session (`docs/notifications.md`).
pub const FRESH_SQL: &str = "SELECT email FROM email_confirmations \
     WHERE wallet = ?1 AND confirmed_ms > ?2 ORDER BY confirmed_ms DESC LIMIT 1";

/// Rows older than 30 days go (hourly cleanup).
pub const PURGE_SQL: &str = "DELETE FROM email_confirmations WHERE created_ms < ?1";

fn stmt<'a>(
    db: &D1Database,
    sql: &str,
    binds: &[D1Type<'a>],
) -> Result<worker::D1PreparedStatement, String> {
    db.prepare(sql)
        .bind_refs(binds)
        .map_err(|e| format!("D1 email_confirm bind: {e:?}"))
}

async fn rows(db: &D1Database, sql: &str, binds: &[D1Type<'_>]) -> Result<Vec<Value>, String> {
    safe_all_rows(&stmt(db, sql, binds)?).await
}

async fn run(db: &D1Database, sql: &str, binds: &[D1Type<'_>]) -> Result<(), String> {
    stmt(db, sql, binds)?
        .run()
        .await
        .map(|_| ())
        .map_err(|e| format!("D1 email_confirm run: {e:?}"))
}

fn text(row: &Value, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn int(row: &Value, key: &str) -> i64 {
    row.get(key)
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(0)
}

pub async fn counts(
    db: &D1Database,
    email: &str,
    wallet: &str,
    now_ms: i64,
) -> Result<super::secret::SendCounts, String> {
    let hour = (now_ms - super::secret::HOUR_MS) as f64;
    let day = (now_ms - super::secret::DAY_MS) as f64;
    let found = rows(
        db,
        COUNTS_SQL,
        &[
            D1Type::Text(email),
            D1Type::Text(wallet),
            D1Type::Real(hour),
            D1Type::Real(day),
        ],
    )
    .await?;
    let row = found.first().cloned().unwrap_or(Value::Null);
    Ok(super::secret::SendCounts {
        email_hour: int(&row, "email_hour"),
        wallet_hour: int(&row, "wallet_hour"),
        project_day: int(&row, "project_day"),
    })
}

/// One confirmation to store; hashes only.
pub struct NewConfirmation<'a> {
    pub id: &'a str,
    pub email: &'a str,
    pub wallet: &'a str,
    pub event_id: &'a str,
    pub link_hash: &'a str,
    pub code_hash: &'a str,
    pub now_ms: i64,
}

pub async fn insert(db: &D1Database, c: &NewConfirmation<'_>) -> Result<(), String> {
    run(
        db,
        INSERT_SQL,
        &[
            D1Type::Text(c.id),
            D1Type::Text(c.email),
            D1Type::Text(c.wallet),
            D1Type::Text(c.event_id),
            D1Type::Text(c.link_hash),
            D1Type::Text(c.code_hash),
            D1Type::Real((c.now_ms + super::secret::LINK_TTL_MS) as f64),
            D1Type::Real((c.now_ms + super::secret::CODE_TTL_MS) as f64),
            D1Type::Real(c.now_ms as f64),
        ],
    )
    .await
}

/// A link as the confirm page sees it.
pub struct LinkView {
    pub email: String,
    pub wallet: String,
    pub event_name: String,
    pub expires_ms: i64,
    pub confirmed: bool,
}

pub async fn peek_link(db: &D1Database, link_hash: &str) -> Result<Option<LinkView>, String> {
    let found = rows(db, LINK_PEEK_SQL, &[D1Type::Text(link_hash)]).await?;
    Ok(found.first().map(|row| LinkView {
        email: text(row, "email"),
        wallet: text(row, "wallet"),
        event_name: text(row, "event_name"),
        expires_ms: int(row, "expires_ms"),
        confirmed: int(row, "confirmed_ms") > 0,
    }))
}

/// (email, wallet) of a link just used; `None` if spent, expired or unknown.
pub async fn consume_link(
    db: &D1Database,
    link_hash: &str,
    now_ms: i64,
) -> Result<Option<(String, String)>, String> {
    let found = rows(
        db,
        LINK_CONSUME_SQL,
        &[D1Type::Text(link_hash), D1Type::Real(now_ms as f64)],
    )
    .await?;
    Ok(found.first().map(|r| (text(r, "email"), text(r, "wallet"))))
}

/// The open confirmation a typed code is checked against.
pub struct OpenCode {
    pub id: String,
    pub code_hash: String,
    pub attempts: i64,
    pub expires_ms: i64,
}

pub async fn latest_open(
    db: &D1Database,
    wallet: &str,
    email: &str,
) -> Result<Option<OpenCode>, String> {
    let found = rows(
        db,
        CODE_LATEST_SQL,
        &[D1Type::Text(wallet), D1Type::Text(email)],
    )
    .await?;
    Ok(found.first().map(|r| OpenCode {
        id: text(r, "id"),
        code_hash: text(r, "code_hash"),
        attempts: int(r, "attempts"),
        expires_ms: int(r, "code_expires_ms"),
    }))
}

pub async fn count_miss(db: &D1Database, id: &str) -> Result<(), String> {
    run(db, CODE_MISS_SQL, &[D1Type::Text(id)]).await
}

pub async fn consume_code(
    db: &D1Database,
    id: &str,
    now_ms: i64,
) -> Result<Option<(String, String)>, String> {
    let found = rows(
        db,
        CODE_CONSUME_SQL,
        &[
            D1Type::Text(id),
            D1Type::Real(now_ms as f64),
            D1Type::Real(super::secret::MAX_CODE_ATTEMPTS as f64),
        ],
    )
    .await?;
    Ok(found.first().map(|r| (text(r, "email"), text(r, "wallet"))))
}

pub async fn linked_wallet(db: &D1Database, email: &str) -> Result<Option<String>, String> {
    let found = rows(db, LINKED_WALLET_SQL, &[D1Type::Text(email)]).await?;
    Ok(found.first().map(|r| text(r, "wallet_address")))
}

/// Bind the pair, spend its other open mails and enrol its registrations, in
/// one batch: all or nothing.
pub async fn finish(db: &D1Database, email: &str, wallet: &str, now_ms: i64) -> Result<(), String> {
    let now = now_ms as f64;
    let statements = vec![
        stmt(
            db,
            RELEASE_WALLET_SQL,
            &[D1Type::Text(email), D1Type::Text(wallet)],
        )?,
        stmt(db, BIND_SQL, &[D1Type::Text(email), D1Type::Text(wallet)])?,
        stmt(
            db,
            SUPERSEDE_SQL,
            &[D1Type::Text(email), D1Type::Text(wallet), D1Type::Real(now)],
        )?,
        stmt(db, ENROLL_SQL, &[D1Type::Text(email), D1Type::Real(now)])?,
    ];
    db.batch(statements)
        .await
        .map(|_| ())
        .map_err(|e| format!("D1 email_confirm finish: {e:?}"))
}

/// How long after confirming the open page may still collect its session.
pub const FRESH_WINDOW_MS: i64 = 15 * 60_000;

pub async fn fresh_confirmation(
    db: &D1Database,
    wallet: &str,
    now_ms: i64,
) -> Result<Option<String>, String> {
    let since = (now_ms - FRESH_WINDOW_MS) as f64;
    let found = rows(db, FRESH_SQL, &[D1Type::Text(wallet), D1Type::Real(since)]).await?;
    Ok(found.first().map(|r| text(r, "email")))
}

pub async fn purge(db: &D1Database, now_ms: i64) -> Result<(), String> {
    let cutoff = (now_ms - 30 * super::secret::DAY_MS) as f64;
    run(db, PURGE_SQL, &[D1Type::Real(cutoff)]).await
}
