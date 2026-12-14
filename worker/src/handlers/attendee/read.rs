//! Attendee read endpoints — `GET /api/attendee/:id` and the public ticket
//! endpoint `GET /api/public/ticket/:id`, plus their shared QR/masking helpers.

use axum::{
    Extension,
    extract::{Path, Query},
    http::HeaderMap,
};
use serde_json::json;

use worker::KvStore;

use crate::error::ApiOk;
use event_checkin_domain::models::api::AttendeeResponse;
use event_checkin_domain::models::auth::Claims;
use event_checkin_domain::models::error::AppError;
use event_checkin_domain::models::event::{safe_map_url, safe_ontime_feed};

use crate::handlers::ext::{
    EventIdQuery, get_attendee_for_public, resolve_event, resolve_event_with_access, resolve_kv,
};
use crate::sheets;
use crate::state::AppState;

/// GET /api/attendee/:id
/// Get a single attendee by their api_id.
/// Returns full attendee details including check-in status and QR code URL.
#[worker::send]
pub async fn get_attendee(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    Path(id): Path<String>,
    Query(query): Query<EventIdQuery>,
) -> Result<ApiOk<serde_json::Value>, crate::error::WorkerError> {
    tracing::info!(
        attendee_id = %id,
        staff_fingerprint = %state.log_fingerprint(&claims.email),
        "fetching attendee",
    );

    let event = resolve_event_with_access(&state, &claims, query.event_id.as_deref()).await?;

    let kv = resolve_kv(&state);
    let attendee = sheets::get_attendee_by_id(&id, &state, &event, kv)
        .await
        .map_err(|e| {
            tracing::error!("failed to fetch attendee {id}: {e}");
            AppError::Internal(format!("failed to fetch attendee: {e}"))
        })?
        .ok_or_else(|| AppError::NotFound(format!("attendee with id '{id}' not found")))?;

    let response = AttendeeResponse::from_attendee(&attendee);

    // Generate a QR code image (cached in KV) if the attendee has a QR URL
    let qr_image = match attendee.qr_code_url.as_ref() {
        Some(url) => get_cached_qr_image(kv, &attendee.api_id, url).await,
        None => None,
    };

    // Read finalized claim lock KV for claimed attendees to retrieve asset_id / cluster.
    let (claimed_asset_id, cluster) = if attendee.claimed_at.is_some() {
        if let Some(token) = attendee.claim_token.as_ref() {
            let lock_key = crate::claim::claim_lock_key(&event.id, token);
            let lock_data: Option<String> = if let Some(kv_ref) = kv {
                kv_ref.get(&lock_key).text().await.ok().flatten()
            } else {
                None
            };
            if let Some(json_str) = lock_data {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_str) {
                    let cluster_val = if state.config.solana.rpc_url.contains("mainnet") {
                        "mainnet-beta".to_string()
                    } else {
                        "devnet".to_string()
                    };
                    (
                        val.get("asset_id")
                            .and_then(|v| v.as_str())
                            .map(String::from),
                        Some(cluster_val),
                    )
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            }
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let data = json!({
        "attendee": response,
        "qr_image": qr_image,
        "is_checked_in": attendee.is_checked_in(),
        "is_approved": attendee.is_approved(),
        "is_in_person": attendee.is_in_person(),
        "participation_type": attendee.participation_type,
        "claimed": attendee.claimed_at.is_some(),
        "claimed_asset_id": claimed_asset_id,
        "cluster": cluster,
    });
    Ok(ApiOk::new(data))
}

/// GET /api/public/ticket/:id
/// Public — no auth required. Returns attendee ticket data with QR image.
/// Masks email for privacy (e.g. "j***@example.com").
#[worker::send]
pub async fn get_public_ticket(
    crate::state::RequestState(state): crate::state::RequestState,
    Path(id): Path<String>,
    Query(query): Query<EventIdQuery>,
    headers: HeaderMap,
) -> Result<ApiOk<serde_json::Value>, crate::error::WorkerError> {
    tracing::info!(attendee_id = %id, "public ticket requested");

    let event = resolve_event(&state, query.event_id.as_deref()).await?;

    let kv = resolve_kv(&state);
    let attendee = match get_attendee_for_public(&state, &headers, &id, &event, kv).await {
        Ok(Some(a)) => a,
        Err(e @ AppError::RateLimited(_)) => return Err(e.into()),
        Ok(None) => {
            return Err(AppError::NotFound(format!("attendee with id '{id}' not found")).into());
        }
        Err(e) => {
            // Sheets errors (404, 429, etc.) — attendee can't be found
            tracing::warn!(attendee_id = %id, error = %e, "failed to fetch attendee for public ticket");
            return Err(AppError::NotFound(format!("attendee with id '{id}' not found")).into());
        }
    };

    let mut attendee = attendee;

    let mut response = AttendeeResponse::from_attendee(&attendee);

    // Mask email for privacy: "john@example.com" → "j***@example.com"
    response.email = mask_email(&response.email);
    // Who scanned the ticket is the organizer's business, not the attendee's:
    // it is a staff email (or wallet), and outside organizers' staff did not
    // agree to show it. Keep only the "virtual" marker the page branches on.
    response.checked_in_by = public_checked_in_by(response.checked_in_by.take());

    // Fetch USDC deposit status and THB deposit concurrently (Plan 014 Phase
    // 4.3.2). Both reads depend only on (event.id, attendee.api_id) and are
    // independent of each other — collapsing two sequential D1/KV round-trips
    // into one concurrent step. The plan's original "3 sequential reads" claim
    // was overstated: event→attendee is a dependency chain (attendee needs
    // event.sheet_id), so only these two post-attendee reads are parallelizable.
    //
    // The booking code (.issues/178) joins the same step: one indexed D1 read,
    // plus a one-time assignment for a row that has no code yet.
    let (usdc_status_res, thb_deposit_res, display_code) = futures_util::join!(
        crate::event_store::get_deposit_status_with_fallback(
            kv,
            state.d1.as_deref(),
            &event.id,
            &attendee.api_id,
        ),
        crate::event_store::get_thb_deposit_with_fallback(
            kv,
            state.d1.as_deref(),
            &event.id,
            &attendee.api_id,
        ),
        ticket_display_code(state.d1.as_deref(), &event.id, &attendee.api_id),
    );
    let deposit_status = usdc_status_res.ok().flatten();
    let thb_deposit = thb_deposit_res.ok().flatten();

    // --- Read-path self-heal (USDC only) ---
    // Recover a missing tx_signature from on-chain PDA history and verify the
    // deposit via signer cross-check. This makes the ticket page self-healing:
    // every 10s poll while `!verified` either discovers the signature or
    // verifies it, until `verified == true` and the ticket tier-upgrades to
    // AwaitingCheckIn. Idempotent: returns immediately when already verified.
    // THB deposits are excluded (admin verifies slips manually).
    let deposit_status = match deposit_status {
        Some(s) if s.method == event_checkin_domain::models::deposit::DepositMethod::Usdc => Some(
            crate::handlers::deposit::usdc::recover_and_verify_deposit(&state, &event, s).await,
        ),
        other => other,
    };

    // Lazy QR backfill: ensure the attendee has a valid QR URL pointing at the
    // current deployment. Triggers when:
    //   - qr_url is missing/empty (verified before the D1 QR-write fix), OR
    //   - qr_url points at a different host (e.g. the fallback default
    //     `event-checkin.workers.dev` from a previous deploy where SERVER_URL
    //     wasn't bound).
    // Self-heals affected attendees on first ticket view without requiring a
    // manual re-verify or sheet→D1 sync.
    let expected_qr_url = format!(
        "{}/staff/?scan={}",
        state.config.server.url.trim_end_matches('/'),
        attendee.api_id
    );
    let needs_qr_backfill = attendee.is_approved()
        && attendee.is_in_person()
        && deposit_status.as_ref().is_some_and(|d| d.verified)
        && attendee.qr_code_url.as_deref() != Some(expected_qr_url.as_str());

    if needs_qr_backfill {
        tracing::info!(
            attendee_id = %attendee.api_id,
            old_qr_url = ?attendee.qr_code_url,
            "lazy QR backfill: (re)generating qr_url for verified attendee"
        );
        if let Some(ref d1) = state.d1
            && let Err(e) =
                crate::db::attendees::set_qr_url(d1, &event.id, &attendee.api_id, &expected_qr_url)
                    .await
        {
            tracing::warn!(
                attendee_id = %attendee.api_id,
                error = %e,
                "lazy QR backfill: D1 write failed (non-fatal)"
            );
        }
        attendee.qr_code_url = Some(expected_qr_url.clone());
        response.qr_code_url = Some(expected_qr_url);
    }

    // Generate QR code image (cached in KV) if the attendee has a QR URL
    let qr_image = match attendee.qr_code_url.as_ref() {
        Some(url) => get_cached_qr_image(kv, &attendee.api_id, url).await,
        None => None,
    };

    // A USDC refund is signed straight from the wallet; the chain is the only
    // record of it (.issues/199).
    let usdc_refund = match deposit_status.as_ref() {
        Some(d) => {
            crate::handlers::deposit::usdc::find_usdc_refund(
                &state,
                &event,
                d,
                chrono::Utc::now().timestamp_millis(),
            )
            .await
        }
        None => None,
    };

    // thb_deposit was fetched concurrently with deposit_status above (join!).
    let deposit_info = deposit_status.as_ref().map(|d| {
        serde_json::json!({
            // SSOT: domain Display produces the snake_case wire form.
            // Hand-mapping removed (Plan 014 Phase 2.2 R2).
            "method": d.method.to_string(),
            "verified": d.verified,
            "currency": d.currency,
            "refunded": thb_deposit.as_ref().is_some_and(|t| t.refunded) || usdc_refund.is_some(),
            "refund_proof_url": thb_deposit.as_ref().and_then(|t| t.refund_proof_url.clone()),
            // When the refund was recorded (RFC 3339), so the ticket can say
            // "returned on <date>" (.plans/048).
            "refunded_at": thb_deposit
                .as_ref()
                .and_then(|t| t.refunded_at.clone())
                .or_else(|| usdc_refund.as_ref().and_then(|r| r.at.clone())),
            // The on-chain refund of a USDC deposit, for an explorer link.
            "refund_tx": usdc_refund.as_ref().map(|r| r.signature.clone()),
            // Whether the attendee converted this deposit to rolling credit
            // (distinct from `refunded`). Drives the frontend HoldDepositCard's
            // already-held state and prevents re-showing the CTA on reload.
            "held_as_credit": thb_deposit.as_ref().is_some_and(|t| t.held_as_credit),
        })
    });

    // Deposit deadline check for ticket page notice
    let mut deadline_expired = false;
    let mut in_person_available: Option<bool> = None;

    if deposit_status.is_none()
        && event.deposit_deadline_hours.is_some()
        && attendee.is_in_person()
        && let Some(reg_str) = &attendee.registration_date
        && let Ok(reg_time) = chrono::DateTime::parse_from_rfc3339(reg_str)
    {
        let deadline = reg_time.with_timezone(&chrono::Utc)
            + chrono::Duration::hours(i64::from(event.deposit_deadline_hours.unwrap_or(0)));
        if chrono::Utc::now() > deadline {
            deadline_expired = true;
            // Check capacity
            in_person_available =
                Some(crate::handlers::capacity::has_in_person_room(&state, &event, kv).await);
        }
    }

    // Read finalized claim lock KV for claimed attendees to retrieve asset_id / cluster.
    let (claimed_asset_id, cluster) = if attendee.claimed_at.is_some() {
        if let Some(token) = attendee.claim_token.as_ref() {
            let lock_key = crate::claim::claim_lock_key(&event.id, token);
            let lock_data: Option<String> = if let Some(kv_ref) = kv {
                kv_ref.get(&lock_key).text().await.ok().flatten()
            } else {
                None
            };
            if let Some(json_str) = lock_data {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_str) {
                    let cluster_val = if state.config.solana.rpc_url.contains("mainnet") {
                        "mainnet-beta".to_string()
                    } else {
                        "devnet".to_string()
                    };
                    (
                        val.get("asset_id")
                            .and_then(|v| v.as_str())
                            .map(String::from),
                        Some(cluster_val),
                    )
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            }
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    // Rollover target event: find an upcoming event by the same organizer where the
    // attendee can roll over their verified USDC deposit from this past event.
    let now_ms = chrono::Utc::now().timestamp_millis();
    let rollover_target_event = if let Some(kv_ref) = kv {
        let ds = deposit_status.as_ref();
        let is_usdc_verified = ds.is_some_and(|d| {
            d.verified && d.method == event_checkin_domain::models::deposit::DepositMethod::Usdc
        });
        let is_not_refunded = ds.is_some_and(|_| {
            // For USDC, refund is tracked on-chain (escrow indexer). The deposit_status
            // itself doesn't carry a `refunded` flag, so we check thb_deposit as a
            // fallback — USDC deposits won't have a thb_deposit record, so this is None.
            (thb_deposit.is_none() || !thb_deposit.as_ref().is_some_and(|t| t.refunded))
                && usdc_refund.is_none()
        });

        if is_usdc_verified
            && attendee.is_checked_in()
            && is_not_refunded
            && event.event_end_ms < now_ms
        {
            find_rollover_target(kv_ref, &event, &attendee.api_id, now_ms).await
        } else {
            None
        }
    } else {
        None
    };

    // Flattened to "" like the map link: the ticket client declares a plain
    // String, and an explicit null would fail the whole ticket (.issues/133).
    let ontime_feed_url = safe_ontime_feed(&event.ontime_feed_url)
        .map(|feed| feed.feed_url())
        .unwrap_or_default();
    let legal_name_needed = legal_name_needed(&state, &event, &attendee).await;
    let data = json!({
        "attendee": response,
        "qr_image": qr_image,
        "is_checked_in": attendee.is_checked_in(),
        "is_approved": attendee.is_approved(),
        "is_in_person": attendee.is_in_person(),
        "participation_type": attendee.participation_type,
        "deposit_info": deposit_info,
        "event_end_ms": event.event_end_ms,
        // Over by status or end time (`EventConfig::is_over`, the rule the
        // event page uses): the ticket stops asking for a deposit (.issues/193).
        "event_over": event.is_over(chrono::Utc::now().timestamp_millis()),
        "event_name": event.name,
        "event_start_ms": event.event_start_ms,
        "event_format": event.event_format.as_str(),
        "video_url": event.video_url,
        "event_link": event.link,
        "event_location": event.location,
        // `safe_map_url` returns `Option`, but the ticket client declares this
        // field as a plain `String` ("empty = no link"), and `#[serde(default)]`
        // does not cover an explicit `null` — only an absent key. Emitting the
        // bare `Option` made the whole ticket page fail to deserialize for any
        // event without a venue map link. Flatten to "" to honour the declared
        // contract. See `.issues/133`.
        "event_location_map_url": safe_map_url(&event.location_map_url).unwrap_or_default(),
        // The Ontime room's public feed for the live card (plan 050), "" if none.
        "event_ontime_feed_url": ontime_feed_url,
        "event_tagline": event.tagline,
        "nft_image_url": event.nft_image_url,
        // Per-event badge switch (migration 0068): off hides the claim CTA.
        "nft_badge_enabled": event.nft_badge_enabled,
        // The venue needs this person's real full name and we have none yet
        // (migration 0069). Only a flag: the name itself never goes on the
        // public ticket payload.
        "legal_name_needed": legal_name_needed,
        "claimed": attendee.claimed_at.is_some(),
        "claimed_asset_id": claimed_asset_id,
        "cluster": cluster,
        "deposit_enabled": event.deposit_enabled,
        "deposit_deadline_hours": event.deposit_deadline_hours,
        "deposit_amount_usdc": event.deposit_amount_usdc,
        "deposit_amount_thb": event.deposit_amount_thb,
        "deadline_expired": deadline_expired,
        "in_person_available": in_person_available,
        "event_slug": event.slug,
        "event_id": event.id,
        "refund_link": attendee.refund_link,
        "escrow_status": format!("{}", event.escrow_status),
        "rollover_target_event": rollover_target_event,
        "quiz_enabled": event.quiz_enabled,
        "community_links": event.community_links,
        // Only the note this person will actually see. Sending both would put
        // the other audience's logistics on the wire for no reason, and the
        // ticket payload is the hottest read in the product.
        "ticket_note": match attendee.is_in_person() {
            true => &event.ticket_note_in_person,
            false => &event.ticket_note_online,
        },
        // Unlike the ticket note this goes to every audience: a new date
        // concerns in-person and online attendees alike. Empty = not postponed.
        "postponed_note": event.postponed_note,
        "calendar_subscribe_url": event.calendar_subscribe_url,
        // Short booking code for the door (.issues/178). "" = none yet (no D1,
        // or the assignment failed and will be retried on the next read); a
        // string, not `null`, because `#[serde(default)]` does not cover null.
        "display_code": display_code,
    });
    Ok(ApiOk::new(data))
}

/// The attendee's booking code for the ticket, assigning one if missing.
/// Never fails the ticket: any D1 error degrades to "" and is logged.
async fn ticket_display_code(
    d1: Option<&worker::D1Database>,
    event_id: &str,
    attendee_id: &str,
) -> String {
    let Some(db) = d1 else {
        return String::new();
    };
    match crate::db::attendees::ensure_display_code(db, event_id, attendee_id).await {
        Ok(code) => code.unwrap_or_default(),
        Err(e) => {
            tracing::warn!(error = %e, "ticket display code unavailable");
            String::new()
        }
    }
}

/// The public ticket's `checked_in_by`: the "virtual" marker survives (the
/// online view branches on it), any staff identity is dropped.
fn public_checked_in_by(by: Option<String>) -> Option<String> {
    by.filter(|value| value == "virtual")
}

/// Mask an email address for privacy: "john@example.com" → "j***@example.com".
pub(crate) fn mask_email(email: &str) -> String {
    let Some((local, domain)) = email.split_once('@') else {
        return "***".to_string();
    };
    if local.is_empty() {
        return format!("***@{domain}");
    }
    let first = local.chars().next().unwrap_or('*');
    format!("{first}***@{domain}")
}

/// QR image cache TTL: 7 days.
///
/// The image is a pure function of the URL, and the cached value carries the
/// URL it was rendered from, so a long TTL can never serve a stale code. The
/// old 1-hour TTL made every polling attendee cost one KV write per hour
/// (free plan: 1,000/day); regenerating instead is ~0.5 ms native, 1-2 ms in
/// wasm, which spends the scarcer budget (10 ms CPU/request).
const QR_IMAGE_CACHE_TTL_SECS: u64 = 7 * 24 * 3600;

/// Split a cached `"{url}\n{image}"` value; `None` for legacy image-only
/// values, which are then regenerated and overwritten.
fn cached_qr_for_url<'a>(cached: &'a str, qr_code_url: &str) -> Option<&'a str> {
    let (url, image) = cached.split_once('\n')?;
    (url == qr_code_url).then_some(image)
}

/// Generate a QR base64 image, cached in KV.
///
/// Key: `qr:{api_id}` (the delete/privacy paths purge it by that name), value
/// `"{url}\n{image}"`. The URL check is what makes the lazy `qr_url` backfill
/// above take effect immediately instead of after the TTL.
async fn get_cached_qr_image(
    kv: Option<&KvStore>,
    api_id: &str,
    qr_code_url: &str,
) -> Option<String> {
    let cache_key = format!("qr:{api_id}");

    if let Some(kv) = kv
        && let Ok(Some(cached)) = kv.get(&cache_key).text().await
        && let Some(image) = cached_qr_for_url(&cached, qr_code_url)
    {
        return Some(image.to_string());
    }

    let image = event_checkin_domain::qr::generate_qr_base64(qr_code_url).ok()?;

    // Best-effort: a failed write only means the next poll regenerates.
    if let Some(kv) = kv
        && let Ok(builder) = kv.put(&cache_key, format!("{qr_code_url}\n{image}"))
        && let Err(e) = builder
            .expiration_ttl(QR_IMAGE_CACHE_TTL_SECS)
            .execute()
            .await
    {
        tracing::debug!(key = %cache_key, error = %e, "failed to cache QR image in KV");
    }

    Some(image)
}

/// Find an upcoming event by the same organizer that qualifies as a rollover target.
///
/// Criteria:
/// - Same organizer (matched via `organization_id` or `organizer_emails` overlap)
/// - Deposits enabled with escrow initialized/active
/// - Event is upcoming (`event_end_ms > now_ms`)
/// - Same `deposit_amount_usdc`
/// - Attendee does NOT already have a deposit on that event
async fn find_rollover_target(
    kv: &KvStore,
    source_event: &event_checkin_domain::models::event::EventConfig,
    attendee_id: &str,
    now_ms: i64,
) -> Option<serde_json::Value> {
    let all_events = crate::event_store::list_events(kv).await.ok()?;

    for meta in &all_events {
        // Skip same event
        if meta.id == source_event.id {
            continue;
        }

        // Must be upcoming
        if meta.event_end_ms <= now_ms {
            continue;
        }

        // Deposits enabled
        if !meta.deposit_enabled {
            continue;
        }

        // Escrow initialized or active
        if !matches!(
            meta.escrow_status,
            event_checkin_domain::models::event::EscrowStatus::Initialized
        ) {
            continue;
        }

        // Same organizer: match via organization_id or overlapping organizer_emails
        let same_org = !source_event.organization_id.is_empty()
            && source_event.organization_id == meta.organization_id;
        let same_emails = !source_event.organizer_emails.is_empty()
            && source_event
                .organizer_emails
                .iter()
                .any(|e| meta.organizer_emails.contains(e));
        if !same_org && !same_emails {
            continue;
        }

        // Load full config to check deposit_amount_usdc
        let target_config = crate::event_store::get_event_config(kv, &meta.id)
            .await
            .ok()??;

        // Same deposit amount
        if target_config.deposit_amount_usdc != source_event.deposit_amount_usdc {
            continue;
        }

        // Attendee does NOT already have a deposit on this event
        let existing = crate::event_store::get_deposit_status(kv, &meta.id, attendee_id, None)
            .await
            .ok()
            .flatten();
        if existing.is_some() {
            continue;
        }

        // Found a match
        return Some(serde_json::json!({
            "event_id": meta.id,
            "event_name": meta.name,
            "event_slug": meta.slug,
            "deposit_amount_usdc": target_config.deposit_amount_usdc,
        }));
    }

    None
}

/// Whether the ticket should ask for a real full name: the event requires
/// one, this is an in-person seat, the event is not over and no name is on
/// file. Costs a D1 read only on events that turned the switch on. A failed
/// read counts as "not needed" so the ticket never breaks over it.
async fn legal_name_needed(
    state: &AppState,
    event: &event_checkin_domain::models::event::EventConfig,
    attendee: &event_checkin_domain::models::attendee::Attendee,
) -> bool {
    if !event.require_legal_name
        || !attendee.is_in_person()
        || event.is_over(chrono::Utc::now().timestamp_millis())
    {
        return false;
    }
    let Some(db) = state.d1.as_deref() else {
        return false;
    };
    match crate::db::attendee_legal_names::has_name(db, &event.id, &attendee.api_id).await {
        Ok(present) => !present,
        Err(e) => {
            tracing::warn!(event_id = %event.id, error = %e, "legal name lookup failed");
            false
        }
    }
}
