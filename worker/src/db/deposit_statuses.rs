//! D1 deposit status query helpers.
//!
//! Deposit statuses stored exclusively in D1 (Phase 3e complete).

use std::str::FromStr;

use worker::D1Database;
use worker::d1::D1Type;

use super::d1_int::uint_bind;

use event_checkin_domain::models::deposit::{DepositMethod, DepositStatus, SlipRejectReason};

// ---------------------------------------------------------------------------
// Read
// ---------------------------------------------------------------------------

/// Read a single deposit status by event + attendee. Returns `None` if not found.
///
/// Uses raw JS `.first()` + `JSON.stringify` → serde_json to bypass the worker crate's
/// `.first::<T>()` which crashes on `JsValue(null)` when no row is found.
pub async fn get_deposit_status(
    db: &D1Database,
    event_id: &str,
    attendee_id: &str,
) -> Result<Option<DepositStatus>, String> {
    let stmt =
        db.prepare("SELECT * FROM deposit_statuses WHERE event_id = ?1 AND attendee_id = ?2");
    let bound = stmt
        .bind_refs(&[D1Type::Text(event_id), D1Type::Text(attendee_id)])
        .map_err(|e| format!("D1 get_deposit_status bind: {e:?}"))?;

    // Bypass worker crate's .first::<T>() — crashes on JsValue(null).
    let raw_first = wasm_bindgen_futures::JsFuture::from(
        bound
            .inner()
            .first(None)
            .map_err(|e| format!("D1 get_deposit_status first() call: {e:?}"))?,
    )
    .await
    .map_err(|e| format!("D1 get_deposit_status first() await: {e:?}"))?;

    if raw_first.is_null() || raw_first.is_undefined() {
        return Ok(None);
    }

    let json_str = js_sys::JSON::stringify(&raw_first)
        .map(|s| s.as_string().unwrap_or_default())
        .unwrap_or_default();

    if json_str.is_empty() {
        return Ok(None);
    }

    let row: serde_json::Value = serde_json::from_str(&json_str).map_err(|e| {
        tracing::warn!(
            error = %e,
            json = %json_str.chars().take(300).collect::<String>(),
            "D1 get_deposit_status: deserialize failed"
        );
        format!("D1 get_deposit_status deserialize: {e}")
    })?;

    Ok(Some(row_to_deposit_status(row)?))
}

/// List all deposit statuses for an event (ordered by deposit_order).
///
/// Uses `d1_safe::safe_all_rows` — the worker crate's `results()` panics on
/// SQL NULL column values.
pub async fn list_deposit_statuses(
    db: &D1Database,
    event_id: &str,
) -> Result<Vec<DepositStatus>, String> {
    let stmt = db
        .prepare("SELECT * FROM deposit_statuses WHERE event_id = ?1 ORDER BY deposit_order ASC")
        .bind_refs(&[D1Type::Text(event_id)])
        .map_err(|e| format!("D1 list_deposit_statuses bind: {e:?}"))?;

    let rows = super::d1_safe::safe_all_rows(&stmt)
        .await
        .map_err(|e| format!("D1 list_deposit_statuses: {e}"))?;

    rows.into_iter()
        .map(row_to_deposit_status)
        .collect::<Result<Vec<_>, _>>()
}

/// Find attendee API ID by wallet address within a specific event's deposit records.
///
/// Uses raw JS `.first()` + `JSON.stringify` → serde_json to bypass the worker crate's
/// `.first::<T>()` which crashes on `JsValue(null)` when no row is found.
pub async fn find_attendee_by_wallet(
    db: &D1Database,
    event_id: &str,
    wallet_address: &str,
) -> Result<Option<String>, String> {
    let stmt = db.prepare(
        "SELECT attendee_id FROM deposit_statuses WHERE event_id = ?1 AND wallet_address = ?2 LIMIT 1",
    );
    let bound = stmt
        .bind_refs(&[D1Type::Text(event_id), D1Type::Text(wallet_address)])
        .map_err(|e| format!("D1 find_attendee_by_wallet bind: {e:?}"))?;

    let raw_first = wasm_bindgen_futures::JsFuture::from(
        bound
            .inner()
            .first(None)
            .map_err(|e| format!("D1 find_attendee_by_wallet first() call: {e:?}"))?,
    )
    .await
    .map_err(|e| format!("D1 find_attendee_by_wallet first() await: {e:?}"))?;

    if raw_first.is_null() || raw_first.is_undefined() {
        return Ok(None);
    }

    let json_str = js_sys::JSON::stringify(&raw_first)
        .map(|s| s.as_string().unwrap_or_default())
        .unwrap_or_default();

    if json_str.is_empty() {
        return Ok(None);
    }

    let row: serde_json::Value = serde_json::from_str(&json_str).map_err(|e| {
        tracing::warn!(
            error = %e,
            json = %json_str.chars().take(300).collect::<String>(),
            "D1 find_attendee_by_wallet: deserialize failed"
        );
        format!("D1 find_attendee_by_wallet deserialize: {e}")
    })?;

    Ok(row
        .get("attendee_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string()))
}

/// Find attendee API ID by on-chain tx_signature within a specific event's deposit records.
///
/// Used by the read-path recovery guard to detect when a discovered signature
/// is already bound to a *different* attendee (double-registration defence).
/// Uses the same JsValue/JSON.stringify deserialisation pattern as
/// `find_attendee_by_wallet`.
pub async fn find_attendee_by_tx_signature(
    db: &D1Database,
    event_id: &str,
    tx_signature: &str,
) -> Result<Option<String>, String> {
    if tx_signature.is_empty() {
        return Ok(None);
    }
    let stmt = db.prepare(
        "SELECT attendee_id FROM deposit_statuses WHERE event_id = ?1 AND tx_signature = ?2 LIMIT 1",
    );
    let bound = stmt
        .bind_refs(&[D1Type::Text(event_id), D1Type::Text(tx_signature)])
        .map_err(|e| format!("D1 find_attendee_by_tx_signature bind: {e:?}"))?;

    let raw_first = wasm_bindgen_futures::JsFuture::from(
        bound
            .inner()
            .first(None)
            .map_err(|e| format!("D1 find_attendee_by_tx_signature first() call: {e:?}"))?,
    )
    .await
    .map_err(|e| format!("D1 find_attendee_by_tx_signature first() await: {e:?}"))?;

    if raw_first.is_null() || raw_first.is_undefined() {
        return Ok(None);
    }

    let json_str = js_sys::JSON::stringify(&raw_first)
        .map(|s| s.as_string().unwrap_or_default())
        .unwrap_or_default();

    if json_str.is_empty() {
        return Ok(None);
    }

    let row: serde_json::Value = serde_json::from_str(&json_str).map_err(|e| {
        tracing::warn!(
            error = %e,
            json = %json_str.chars().take(300).collect::<String>(),
            "D1 find_attendee_by_tx_signature: deserialize failed"
        );
        format!("D1 find_attendee_by_tx_signature deserialize: {e}")
    })?;

    Ok(row
        .get("attendee_id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string()))
}

/// Count deposits for an event (for deposit counter).
pub async fn count_deposits_by_event(db: &D1Database, event_id: &str) -> Result<u32, String> {
    let stmt = db.prepare("SELECT COUNT(*) as cnt FROM deposit_statuses WHERE event_id = ?1");
    let bound = stmt
        .bind_refs(&[D1Type::Text(event_id)])
        .map_err(|e| format!("D1 count_deposits bind: {e:?}"))?;

    let raw_first = wasm_bindgen_futures::JsFuture::from(
        bound
            .inner()
            .first(None)
            .map_err(|e| format!("D1 count_deposits first() call: {e:?}"))?,
    )
    .await
    .map_err(|e| format!("D1 count_deposits first() await: {e:?}"))?;

    if raw_first.is_null() || raw_first.is_undefined() {
        return Ok(0);
    }

    let json_str = js_sys::JSON::stringify(&raw_first)
        .map(|s| s.as_string().unwrap_or_default())
        .unwrap_or_default();

    let row: serde_json::Value = serde_json::from_str(&json_str).unwrap_or_default();
    Ok(row.get("cnt").and_then(|v| v.as_i64()).unwrap_or(0) as u32)
}

// ---------------------------------------------------------------------------
// Write
// ---------------------------------------------------------------------------

/// Insert a new deposit status into D1.
///
/// Uses parameterized `bind_refs` — D1 is Cloudflare SQLite, not PostgreSQL/PgCat,
/// so the `raw_sql` convention does not apply. Bound parameters handle large data
/// correctly and avoid SQL injection.
pub async fn insert_deposit_status(db: &D1Database, status: &DepositStatus) -> Result<(), String> {
    let method_str = status.method.to_string();
    let stmt = db.prepare(
        "INSERT INTO deposit_statuses (attendee_id, event_id, method, amount, currency, tx_signature, verified, deposited_at, wallet_address, deposit_order, refundable, rejected) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    );
    stmt.bind_refs(&[
        D1Type::Text(&status.attendee_id),
        D1Type::Text(&status.event_id),
        D1Type::Text(&method_str),
        uint_bind("deposit_statuses.amount", status.amount)?,
        D1Type::Text(&status.currency),
        D1Type::Text(status.tx_signature.as_deref().unwrap_or("")),
        D1Type::Integer(status.verified as i32),
        D1Type::Text(&status.deposited_at),
        D1Type::Text(status.wallet_address.as_deref().unwrap_or("")),
        D1Type::Integer(status.deposit_order as i32),
        D1Type::Integer(status.refundable as i32),
        D1Type::Integer(status.rejected as i32),
    ])
    .map_err(|e| format!("D1 insert_deposit_status bind: {e:?}"))?
    .run()
    .await
    .map_err(|e| format!("D1 insert_deposit_status run: {e:?}"))?;

    Ok(())
}

/// Update an existing deposit status (for verify/reject operations).
///
/// Uses parameterized `bind_refs` — see `insert_deposit_status` for rationale.
pub async fn update_deposit_status(db: &D1Database, status: &DepositStatus) -> Result<(), String> {
    let method_str = status.method.to_string();
    let stmt = db.prepare(
        "UPDATE deposit_statuses SET method = ?1, amount = ?2, currency = ?3, tx_signature = ?4, verified = ?5, deposited_at = ?6, wallet_address = ?7, deposit_order = ?8, refundable = ?9, rejected = ?10 \
         WHERE event_id = ?11 AND attendee_id = ?12",
    );
    stmt.bind_refs(&[
        D1Type::Text(&method_str),
        uint_bind("deposit_statuses.amount", status.amount)?,
        D1Type::Text(&status.currency),
        D1Type::Text(status.tx_signature.as_deref().unwrap_or("")),
        D1Type::Integer(status.verified as i32),
        D1Type::Text(&status.deposited_at),
        D1Type::Text(status.wallet_address.as_deref().unwrap_or("")),
        D1Type::Integer(status.deposit_order as i32),
        D1Type::Integer(status.refundable as i32),
        D1Type::Integer(status.rejected as i32),
        D1Type::Text(&status.event_id),
        D1Type::Text(&status.attendee_id),
    ])
    .map_err(|e| format!("D1 update_deposit_status bind: {e:?}"))?
    .run()
    .await
    .map_err(|e| format!("D1 update_deposit_status run: {e:?}"))?;

    Ok(())
}

/// Save (upsert) a deposit status — inserts or updates.
pub async fn save_deposit_status(db: &D1Database, status: &DepositStatus) -> Result<(), String> {
    let existing = get_deposit_status(db, &status.event_id, &status.attendee_id).await?;
    if existing.is_some() {
        update_deposit_status(db, status).await
    } else {
        insert_deposit_status(db, status).await
    }
}

/// Record why a slip was rejected, or clear it (`None`) on approval.
///
/// Its own statement on purpose: the shared insert/update above stay as they
/// were, so every other writer of `deposit_statuses` is untouched by
/// migration 0070. Only the verify handler calls this.
pub async fn set_reject_reason(
    db: &D1Database,
    event_id: &str,
    attendee_id: &str,
    reason: Option<SlipRejectReason>,
) -> Result<(), String> {
    let stmt = db.prepare(
        "UPDATE deposit_statuses SET reject_reason = ?1 WHERE event_id = ?2 AND attendee_id = ?3",
    );
    let reason_bind = match reason {
        Some(r) => D1Type::Text(r.as_str()),
        None => D1Type::Null,
    };
    stmt.bind_refs(&[
        reason_bind,
        D1Type::Text(event_id),
        D1Type::Text(attendee_id),
    ])
    .map_err(|e| format!("D1 set_reject_reason bind: {e:?}"))?
    .run()
    .await
    .map_err(|e| format!("D1 set_reject_reason run: {e:?}"))?;

    Ok(())
}

/// Delete a single deposit status by event + attendee (attendee deletion).
pub async fn delete_deposit_status(
    db: &D1Database,
    event_id: &str,
    attendee_id: &str,
) -> Result<(), String> {
    let stmt = db.prepare("DELETE FROM deposit_statuses WHERE event_id = ?1 AND attendee_id = ?2");
    stmt.bind_refs(&[D1Type::Text(event_id), D1Type::Text(attendee_id)])
        .map_err(|e| format!("D1 delete_deposit_status bind: {e:?}"))?
        .run()
        .await
        .map_err(|e| format!("D1 delete_deposit_status run: {e:?}"))?;

    Ok(())
}

// ---------------------------------------------------------------------------
// Row → Domain conversion
// ---------------------------------------------------------------------------

fn row_to_deposit_status(row: serde_json::Value) -> Result<DepositStatus, String> {
    let get_str = |field: &str| -> String {
        row.get(field)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let get_opt_str = |field: &str| -> Option<String> {
        row.get(field)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
    };
    let get_bool =
        |field: &str| -> bool { row.get(field).and_then(|v| v.as_i64()).unwrap_or(0) != 0 };

    let method_str = get_str("method");
    // SSOT: domain FromStr parses the snake_case wire form. Hand-mapping
    // removed (Plan 014 Phase 2.2 R2). Error format is identical to the
    // prior worker-side message ("unknown DepositMethod: '{other}'") so
    // logs and e2e scripts see no behavior change.
    let method = DepositMethod::from_str(&method_str)?;

    Ok(DepositStatus {
        attendee_id: get_str("attendee_id"),
        event_id: get_str("event_id"),
        method,
        amount: row.get("amount").and_then(|v| v.as_i64()).unwrap_or(0) as u64,
        currency: get_str("currency"),
        tx_signature: get_opt_str("tx_signature"),
        verified: get_bool("verified"),
        deposited_at: get_str("deposited_at"),
        wallet_address: get_opt_str("wallet_address"),
        deposit_order: row
            .get("deposit_order")
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as u32,
        refundable: row.get("refundable").and_then(|v| v.as_i64()).unwrap_or(1) != 0,
        rejected: get_bool("rejected"),
        reject_reason: get_opt_str("reject_reason")
            .as_deref()
            .map(SlipRejectReason::parse),
    })
}

/// SQL for [`other_registration_paid_by_same_wallet`]. `?1` event, `?2` the
/// registering email, `?3` the session wallet (or ''), `?4` the email whose
/// profile wallet counts (or '' when that email is not proven).
pub const SAME_WALLET_OTHER_EMAIL_SQL: &str = "\
SELECT a.email AS email FROM deposit_statuses d \
JOIN attendees a ON a.id = d.attendee_id AND a.event_id = d.event_id \
WHERE d.event_id = ?1 AND COALESCE(d.rejected, 0) = 0 \
AND d.wallet_address IS NOT NULL AND d.wallet_address <> '' \
AND LOWER(a.email) <> LOWER(?2) \
AND (d.wallet_address = ?3 OR d.wallet_address IN (\
SELECT p.wallet_address FROM developer_profiles p \
WHERE ?4 <> '' AND LOWER(p.email) = LOWER(?4) \
AND p.wallet_address IS NOT NULL AND p.wallet_address <> '')) \
LIMIT 1";

/// The email of another registration for this event whose deposit was paid
/// from the registering person's wallet: the session wallet, or the wallet
/// bound to `proven_email`'s profile.
///
/// 2026-12-14 lunch: one person signed in with a forgotten Google account,
/// registered and paid from their own wallet, then registered again with
/// their usual account. Email dedup saw two people and handed out two seats.
pub async fn other_registration_paid_by_same_wallet(
    db: &D1Database,
    event_id: &str,
    email: &str,
    session_wallet: Option<&str>,
    proven_email: Option<&str>,
) -> Result<Option<String>, String> {
    let bound = db
        .prepare(SAME_WALLET_OTHER_EMAIL_SQL)
        .bind_refs(&[
            D1Type::Text(event_id),
            D1Type::Text(email),
            D1Type::Text(session_wallet.unwrap_or("")),
            D1Type::Text(proven_email.unwrap_or("")),
        ])
        .map_err(|e| format!("D1 same-wallet dedup bind: {e:?}"))?;
    let rows = super::d1_safe::safe_all_rows(&bound).await?;
    Ok(rows
        .first()
        .and_then(|row| row.get("email"))
        .and_then(|v| v.as_str())
        .map(str::to_string))
}
