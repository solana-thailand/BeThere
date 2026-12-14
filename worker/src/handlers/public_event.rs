//! Public event endpoint — returns sanitized event details by slug.
//! No authentication required for public events. Private events require auth.

use axum::extract::Path;
use axum::response::IntoResponse;
use serde_json::{Value, json};

use crate::error::ApiOk;
use crate::state::AppState;
use event_checkin_domain::models::attendee::TrackCounts;
use event_checkin_domain::models::error::AppError;
use event_checkin_domain::models::event::{EventVisibility, safe_map_url, safe_ontime_feed};

/// `GET /api/public/events`
///
/// Returns a list of publicly visible events (Active or Completed only).
/// Sensitive fields (sheet_id, organizer_wallet, staff_emails, etc.) are excluded.
/// Used by the landing page to display upcoming events.
///
/// D1-first: reads from D1 when available, falls back to KV.
#[worker::send]
pub async fn list_public_events(
    crate::state::RequestState(state): crate::state::RequestState,
) -> Result<ApiOk<Value>, crate::error::WorkerError> {
    let public_events = upcoming_public_events(&state).await?;

    tracing::info!(
        count = public_events.len(),
        "public events listed (upcoming only)"
    );

    // A seeded demo event for "View a sample event" (.plans/038 P2-f); the
    // field is absent until SAMPLE_EVENT_SLUG is set.
    let sample = state.config.sample_event_slug.as_str();
    Ok(ApiOk::new(match sample.is_empty() {
        true => json!({ "events": public_events }),
        false => json!({ "events": public_events, "sample_event_slug": sample }),
    }))
}

/// Active, public events that have not ended, nearest first: the landing's
/// list, and the open events in `sitemap.xml` / `llms.txt`.
pub(crate) async fn upcoming_public_events(state: &AppState) -> Result<Vec<Value>, AppError> {
    let now_ms = chrono::Utc::now().timestamp_millis();

    let mut public_events: Vec<Value> = if let Some(d1) = &state.d1 {
        // D1-first: use raw JSON deserialization to avoid workers-rs serde panics
        crate::db::events::list_public_events_raw(d1, now_ms)
            .await
            .map_err(AppError::Internal)?
    } else if let Some(kv) = &state.events_kv {
        let index = crate::event_store::get_event_index(kv)
            .await
            .map_err(AppError::Internal)?;
        let now = now_ms;
        index
            .events
            .into_iter()
            .filter(|e| {
                matches!(
                    e.status,
                    event_checkin_domain::models::event::EventStatus::Active
                ) && e.event_end_ms > now
                    && e.visibility == EventVisibility::Public
            })
            .map(|e| {
                json!({
                    "id": e.id,
                    "name": e.name,
                    "slug": e.slug,
                    "status": e.status.as_str(),
                    "event_start_ms": e.event_start_ms,
                    "event_end_ms": e.event_end_ms,
                    "time_tba": e.time_tba,
                    "deposit_enabled": e.deposit_enabled,
                    "event_format": e.event_format.as_str(),
                    "tagline": e.tagline,
                    "location": e.location,
                    "nft_image_url": e.nft_image_url,
                    // The past-events payload below has always carried this and
                    // the upcoming one never did, so the landing page's only
                    // event card fell through to `nft_image_url` — a generic
                    // `badge-hd.svg` — for events that have a real poster in R2
                    // (`.issues/094`).
                    "poster_url": e.poster_url,
                    "created_at": e.created_at,
                    "in_person_capacity": e.in_person_capacity,
                    "online_capacity": e.online_capacity,
                    "visibility": e.visibility.as_str(),
                    // Same field the D1 path emits (`public_event_json`).
                    "postponed_note": e.postponed_note,
                })
            })
            .collect()
    } else {
        return Err(AppError::Internal("no data store configured".into()));
    };

    // Active, public, not ended; nearest first. One rule with the static
    // home (`home.rs`), so the two never list different events.
    crate::home::keep_open_public(&mut public_events, now_ms);

    Ok(public_events)
}

/// `GET /api/public/event/{slug}`
///
/// Returns publicly visible event details for a given slug.
/// Draft and Archived events return 404.
/// Private events require authentication + access check.
/// Sensitive fields (sheet_id, organizer_wallet, etc.) are excluded.
#[worker::send]
pub async fn get_public_event(
    crate::state::RequestState(state): crate::state::RequestState,
    Path(slug): Path<String>,
    request: axum::extract::Request,
) -> Result<axum::response::Response, crate::error::WorkerError> {
    // Resolve slug → event config via D1-first, KV fallback
    let config = crate::event_store::read::resolve_event_by_slug(
        state.events_kv.as_ref(),
        &slug,
        state.d1.as_deref(),
    )
    .await
    .map_err(AppError::from)?;

    // Read form config for dynamic rendering (Issue #049 Phase 2)
    let form_config = if config.dev_profile_enabled {
        crate::event_store::get_form_config(
            &config.id,
            state.d1.as_deref(),
            state.events_kv.as_ref(),
        )
        .await
        .ok()
        .flatten()
    } else {
        None
    };

    // Only show Active or Completed events publicly
    match config.status {
        event_checkin_domain::models::event::EventStatus::Draft
        | event_checkin_domain::models::event::EventStatus::Archived => {
            return Err(AppError::NotFound(format!("event '{slug}' not found")).into());
        }
        _ => {}
    }

    // Gate private events — require auth + access check
    if config.visibility == EventVisibility::Private {
        let token = crate::auth::extract_token_from_request(&request);
        match token {
            Some(t) => {
                let claims = crate::auth::verify_session_jwt(&t, &state.config.jwt_secret)
                    .await
                    .map_err(|_| {
                        AppError::Unauthorized("authentication required for private event".into())
                    })?;
                crate::auth::check_event_access(&claims.email, &state, &config)
                    .await
                    .map_err(AppError::Forbidden)?;
            }
            None => {
                return Err(AppError::Unauthorized(
                    "authentication required for private event".into(),
                )
                .into());
            }
        }
    }

    tracing::info!(slug = %slug, "public event fetched");

    // Count attendees for capacity display
    let TrackCounts {
        in_person: in_person_count,
        online: online_count,
    } = count_attendees_by_track(&state, &config, state.events_kv.as_ref()).await;

    let in_person_remaining = config
        .in_person_capacity
        .map(|cap| cap.saturating_sub(in_person_count));
    let online_remaining = config
        .online_capacity
        .map(|cap| cap.saturating_sub(online_count));

    // Who is actually in the room. Only once the event has started, so the
    // busy pre-event page costs no extra D1 read; `null` when unknown.
    let checked_in_count = count_checked_in_when_started(&state, &config).await;

    // Determine track availability for frontend gating
    // The in-person track closes when the event ends (online stays open, and in
    // AutoOnFull mode opens because in-person is no longer available).
    let in_person_available = config.event_format.has_in_person()
        && in_person_remaining.is_none_or(|r| r > 0)
        && !config.in_person_registration_closed(chrono::Utc::now().timestamp_millis());
    let online_available = config.event_format.has_online()
        && online_remaining.is_none_or(|r| r > 0)
        && is_online_registration_open(&config, in_person_available);
    let post_event_registration_accepting =
        config.post_event_registration_accepting(chrono::Utc::now().timestamp_millis());
    let organizer_name = resolve_organizer_name(&state, &config.organization_id).await;

    // Return sanitized response — exclude all sensitive/internal fields
    let mut response = json!({
        "id": config.id,
        "name": config.name,
        "slug": config.slug,
        "tagline": config.tagline,
        "link": config.link,
        "status": config.status.as_str(),
        "event_start_ms": config.event_start_ms,
        "event_end_ms": config.event_end_ms,
        "time_tba": config.time_tba,
        "deposit_enabled": config.deposit_enabled,
        "deposit_amount_usdc": config.deposit_amount_usdc,
        "deposit_amount_thb": config.deposit_amount_thb,
        "event_format": config.event_format.as_str(),
        "nft_image_url": config.nft_image_url,
        "poster_url": config.poster_url,
        "nft_name_template": config.nft_name_template,
        "nft_symbol": config.nft_symbol,
        "nft_description_template": config.nft_description_template,
        "quiz_enabled": config.quiz_enabled,
        "refund_deadline_hours": config.refund_deadline_hours,
        "require_contact_info": config.require_contact_info,
        "require_photo_consent": config.require_photo_consent,
        "description": config.description,
        "location": config.location,
        "location_map_url": safe_map_url(&config.location_map_url),
        "created_at": config.created_at,
        "dev_mode": state.config.dev_mode,
        // Capacity info for frontend gating
        "in_person_capacity": config.in_person_capacity,
        "online_capacity": config.online_capacity,
        "in_person_count": in_person_count,
        "online_count": online_count,
        "in_person_remaining": in_person_remaining,
        "online_remaining": online_remaining,
        "in_person_available": in_person_available,
        "online_available": online_available,
        "online_open_mode": config.online_open_mode.as_str(),
        "visibility": config.visibility.as_str(),
        "escrow_status": config.escrow_status.as_str(),
        "dev_profile_enabled": config.dev_profile_enabled,
        "community_links": config.community_links,
        // Dynamic form config for registration (Issue #049 Phase 2)
        "form_config": if config.dev_profile_enabled {
            let cfg = form_config.unwrap_or_else(|| {
                event_checkin_domain::models::event::RegistrationFormConfig::default_config()
            });
            serde_json::to_value(&cfg).unwrap_or(serde_json::Value::Null)
        } else {
            serde_json::Value::Null
        },
    });
    // Outside the json! literal: one more key there hits the macro
    // recursion limit. The event page hides the NFT Badge card when off.
    response["nft_badge_enabled"] = json!(config.nft_badge_enabled);
    // In-person registration asks for a real full name (migration 0069).
    response["require_legal_name"] = json!(config.require_legal_name);
    let response_fields = response.as_object_mut().ok_or_else(|| {
        AppError::Internal("public event response serialization produced a non-object".to_string())
    })?;
    // Inserted here, not in `json!` above: that literal is at the macro recursion limit.
    response_fields.insert("checked_in_count".to_string(), json!(checked_in_count));
    // The network the USDC escrow runs on, so the deposit card can say
    // "devnet test token" before anyone registers (.issues/199).
    response_fields.insert(
        "escrow_cluster".to_string(),
        json!(crate::solana_escrow::cluster()),
    );
    // A completed-event gateway links only to the canonical Genesis archive.
    // `link` remains the organizer-configured external URL for ordinary event
    // pages; it is never trusted as an archive by default.
    response_fields.insert(
        "archive_url".to_string(),
        serde_json::Value::String(genesis_archive_url(&config.link)),
    );
    // Non-empty = postponed; the page renders it as a plain-text banner.
    // Inserted rather than listed in `json!` above, which is at the macro's
    // recursion limit.
    response_fields.insert(
        "postponed_note".to_string(),
        serde_json::Value::String(config.postponed_note.clone()),
    );
    // Server-calculated so a client cannot keep a stale CTA visible after the
    // organizer's post-event enrollment deadline has elapsed.
    response_fields.insert(
        "post_event_registration_accepting".to_string(),
        serde_json::Value::Bool(post_event_registration_accepting),
    );
    // Whether the event has a public recording, never the link itself: after
    // the event, registering is how people watch it (.issues/165, owner
    // 2026-10-13), so the page offers "register to watch" from this flag.
    response_fields.insert(
        "has_recording".to_string(),
        serde_json::Value::Bool(config.recording_url().is_some()),
    );
    // The organization's display name only — never its id, sheets or owners.
    // Empty = no org, or it could not be read; the page then omits the line.
    response_fields.insert(
        "organizer_name".to_string(),
        serde_json::Value::String(organizer_name),
    );
    // The Ontime room's public feed (plan 050): no token, no notes. Null
    // unless it is still a valid feed link; the page then shows no live card.
    response_fields.insert(
        "ontime_feed_url".to_string(),
        json!(safe_ontime_feed(&config.ontime_feed_url).map(|feed| feed.feed_url())),
    );
    // Already https-only and bounded: `normalize_sponsors` ran at the write.
    response_fields.insert(
        "sponsors".to_string(),
        serde_json::to_value(&config.sponsors).unwrap_or_else(|_| json!([])),
    );

    // A private event's body is per-viewer: it must not land in a shared
    // cache under the public route's `public, max-age=120` (.plans/028 W4).
    let mut http_response = ApiOk::new(response).into_response();
    if config.visibility == EventVisibility::Private {
        http_response.headers_mut().insert(
            axum::http::header::CACHE_CONTROL,
            crate::middleware::cache::CACHE_PRIVATE_NO_STORE.clone(),
        );
    }
    Ok(http_response)
}

/// `GET /api/public/events/past`
///
/// Lists completed events with a published public recap (Plan 008 — Phase 2).
/// Mirrors `list_public_events` but filters on `status == 'completed' AND
/// recap_published == 1` and sorts by `event_end_ms DESC` (most recent first).
///
/// D1-first: the `recap_published` flag lives on the events row (denormalized
/// from `event_summaries.recap_published_at` by `PUT /events/{id}/recap`). The
/// KV fallback reads `EventConfig.recap_published`, which is mirrored onto KV
/// whenever the recap endpoint persists the flag through `update_event`.
#[worker::send]
pub async fn list_past_events(
    crate::state::RequestState(state): crate::state::RequestState,
) -> Result<ApiOk<Value>, crate::error::WorkerError> {
    let past_events: Vec<Value> = if let Some(d1) = &state.d1 {
        crate::db::events::list_past_events_raw(d1)
            .await
            .map_err(AppError::Internal)?
    } else if let Some(kv) = &state.events_kv {
        let index = crate::event_store::get_event_index(kv)
            .await
            .map_err(AppError::Internal)?;
        index
            .events
            .into_iter()
            .filter(|e| {
                use event_checkin_domain::models::event::EventStatus;
                e.status == EventStatus::Completed
                    && e.recap_published
                    && e.visibility == EventVisibility::Public
            })
            .map(|e| {
                json!({
                    "id": e.id,
                    "name": e.name,
                    "slug": e.slug,
                    "status": e.status.as_str(),
                    "event_start_ms": e.event_start_ms,
                    "event_end_ms": e.event_end_ms,
                    "time_tba": e.time_tba,
                    "deposit_enabled": e.deposit_enabled,
                    "event_format": e.event_format.as_str(),
                    "tagline": e.tagline,
                    "location": e.location,
                    "nft_image_url": e.nft_image_url,
                    "poster_url": e.poster_url,
                    "created_at": e.created_at,
                    "in_person_capacity": e.in_person_capacity,
                    "online_capacity": e.online_capacity,
                    "visibility": e.visibility.as_str(),
                })
            })
            .collect()
    } else {
        return Err(AppError::Internal("no data store configured".into()).into());
    };

    tracing::info!(count = past_events.len(), "past events listed");

    Ok(ApiOk::new(json!({
        "events": past_events,
    })))
}

/// `GET /api/public/event/{slug}/recap`
///
/// Returns the public recap for a completed event (Plan 008 — Phase 2 §3.2.2).
/// Returns 404 (looks like "no recap") when:
///   - event not found
///   - event status is not `Completed` (Active events have no recap)
///   - `recap_published != 1` (organizer hasn't published)
///   - no frozen `event_summaries` row exists
///
/// Payload is sanitized: only the headline funnel (registered / deposited /
/// checked_in) is included. Sensitive fields (refunded totals, no-show count,
/// financials) are excluded — the public recap celebrates attendance, not
/// accounting.
#[worker::send]
pub async fn get_public_recap(
    crate::state::RequestState(state): crate::state::RequestState,
    Path(slug): Path<String>,
) -> Result<ApiOk<Value>, crate::error::WorkerError> {
    use event_checkin_domain::models::event::EventStatus;

    // 1. Resolve event by slug (D1-first, KV fallback).
    let config = crate::event_store::read::resolve_event_by_slug(
        state.events_kv.as_ref(),
        &slug,
        state.d1.as_deref(),
    )
    .await
    // 404 (not "unpublished") when the slug resolves to nothing; a KV/D1 outage
    // stays a 500 rather than masquerading as a missing event.
    .map_err(AppError::from)?;

    // 2. Public recap requires the event to be Completed and published.
    //    Any other state returns 404 (indistinguishable from "no recap").
    let is_completed = config.status == EventStatus::Completed;
    let is_published = config.recap_published && config.visibility == EventVisibility::Public;
    if !is_completed || !is_published {
        return Err(AppError::NotFound(format!("no public recap for event '{slug}'")).into());
    }

    // 3. Load the recap slice from event_summaries. Requires D1; if D1 is
    //    unavailable we treat it as "no recap" rather than surfacing an error.
    let Some(db) = state.d1.as_deref() else {
        return Err(AppError::NotFound(format!("no public recap for event '{slug}'")).into());
    };

    let recap = crate::db::event_summaries::get_recap(db, &config.id)
        .await
        .map_err(AppError::Internal)?
        .ok_or_else(|| AppError::NotFound(format!("no public recap for event '{slug}'")))?;

    // 4. Also requires a published_at timestamp — denormalized flag could lag
    //    the event_summaries row by one update if a publish failed mid-way.
    let Some(published_at) = &recap.recap_published_at else {
        return Err(AppError::NotFound(format!("no public recap for event '{slug}'")).into());
    };

    // 5. Pull the headline funnel counts. Reuse `compute_snapshot`-adjacent
    //    primitives — we don't want the full EventSummary (financials/no-show
    //    are sensitive), so we read the persisted row directly and project out
    //    only the three headline numbers.
    //
    //    A read failure is fatal rather than a zero-fill: the zeros are
    //    indistinguishable from a real "nobody came" and would be published as
    //    the event's attendance. `get_recap` above already propagates its read
    //    error; this read hits the same row and must agree.
    let funnel = match crate::db::event_summaries::get_summary(db, &config.id).await {
        Ok(Some(s)) => json!({
            "registered_count": s.funnel.registered_count,
            "deposited_count": s.funnel.deposited_count,
            "checked_in_count": s.funnel.checked_in_count,
            "claimed_count": s.funnel.claimed_count,
        }),
        // Unreachable in practice — `get_recap` found this row a few lines up.
        Ok(None) => json!({
            "registered_count": 0,
            "deposited_count": 0,
            "checked_in_count": 0,
            "claimed_count": 0,
        }),
        Err(e) => {
            tracing::error!(slug = %slug, event_id = %config.id, error = %e, "recap funnel read failed");
            return Err(
                AppError::Internal("could not load the recap — please try again".into()).into(),
            );
        }
    };

    tracing::info!(slug = %slug, event_id = %config.id, "public recap served");

    // The public payload reports whether registration *accepts a submission
    // now*, not the raw organizer toggle: the flag stays `true` after the
    // deadline lapses, and the recap page's CTA is rendered straight from this
    // value. Gating on the raw flag would invite a visitor to sign in and fill
    // a form that `post_event::register` then answers 410 Gone. The server
    // clock decides — the same clock that endpoint checks against.
    let accepting = config.post_event_registration_accepting(chrono::Utc::now().timestamp_millis());
    // Public recaps only expose an encrypted Web URL. Event data can also be
    // imported from Sheets or older API clients, so the HTML input type alone
    // is not a sufficient trust boundary.
    let public_video_url = https_public_url(&config.video_url);
    let learning_resources = public_learning_resources(&config.community_links);

    Ok(ApiOk::new(json!({
        "event": {
            "id": config.id,
            "name": config.name,
            "slug": config.slug,
            "tagline": config.tagline,
            "event_start_ms": config.event_start_ms,
            "event_end_ms": config.event_end_ms,
            "location": config.location,
            "event_format": config.event_format.as_str(),
            "poster_url": config.poster_url,
            "nft_image_url": config.nft_image_url,
            "video_url": public_video_url,
            "learning_resources": learning_resources,
            "post_event_registration_open": accepting,
        },
        "recap_markdown": recap.recap_markdown,
        "recap_image_url": recap.recap_image_url,
        "recap_published_at": published_at,
        "frozen_at": recap.frozen_at,
        "funnel": funnel,
    })))
}

/// Return an organizer URL only when it is safe to place in a public link or
/// embed. This intentionally rejects HTTP, relative, and active-content URLs.
fn https_public_url(url: &str) -> String {
    event_checkin_domain::models::event::https_public_url(url).unwrap_or_default()
}

/// Return the canonical Genesis archive URL only for a trusted event-page path.
/// The DevRel archive owns its event narrative and mapping; BeThere stores only
/// the per-event link selected by an organizer and never copies that map.
fn genesis_archive_url(url: &str) -> String {
    const GENESIS_EVENT_PREFIX: &str = "https://solana-thailand.github.io/genesis/events/";

    url.strip_prefix(GENESIS_EVENT_PREFIX)
        .filter(|path| !path.trim().is_empty())
        .map(|path| format!("{GENESIS_EVENT_PREFIX}{path}"))
        .unwrap_or_default()
}

fn public_learning_resources(
    links: &[event_checkin_domain::models::event::CommunityLink],
) -> Vec<event_checkin_domain::models::event::CommunityLink> {
    links
        .iter()
        .filter(|link| {
            matches!(
                link.platform.as_str(),
                "resource" | "slides" | "source" | "download"
            )
        })
        .filter_map(|link| {
            let url = https_public_url(&link.url);
            (!url.is_empty()).then(|| event_checkin_domain::models::event::CommunityLink {
                platform: link.platform.clone(),
                url,
                label: link.label.clone(),
            })
        })
        .collect()
}

/// Display name of the event's organization, for the "organized by" line.
/// Empty when the event has no organization, D1 is absent, or the read fails:
/// attribution is decoration, so a failed read must not fail the page.
async fn resolve_organizer_name(state: &AppState, organization_id: &str) -> String {
    let (Some(db), false) = (state.d1.as_deref(), organization_id.is_empty()) else {
        return String::new();
    };
    match crate::org_store::get_org_config(db, organization_id).await {
        Ok(Some(org)) => org.name.trim().to_string(),
        Ok(None) => String::new(),
        Err(e) => {
            tracing::warn!(error = %e, "organizer name lookup failed");
            String::new()
        }
    }
}

/// Count attendees by track for the capacity display.
/// An unknown count shows as zero in both tracks.
async fn count_attendees_by_track(
    state: &AppState,
    config: &event_checkin_domain::models::event::EventConfig,
    kv: Option<&worker::kv::KvStore>,
) -> TrackCounts {
    crate::handlers::capacity::count_tracks(state, config, kv)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "failed to count attendees for capacity");
            TrackCounts::default()
        })
}

/// Checked-in head-count for the public page: `None` before the event starts,
/// without a D1 binding, or when the read fails (shown as unknown, not zero).
async fn count_checked_in_when_started(
    state: &AppState,
    config: &event_checkin_domain::models::event::EventConfig,
) -> Option<u32> {
    if chrono::Utc::now().timestamp_millis() < config.event_start_ms {
        return None;
    }
    let db = state.d1.as_deref()?;
    crate::db::attendees::count_checked_in_by_event(db, &config.id)
        .await
        .map_err(|e| tracing::warn!(error = %e, "failed to count checked-in attendees"))
        .ok()
}

/// Check whether online registration is currently open based on `OnlineOpenMode`.
fn is_online_registration_open(
    config: &event_checkin_domain::models::event::EventConfig,
    in_person_available: bool,
) -> bool {
    use event_checkin_domain::models::event::OnlineOpenMode;

    match config.online_open_mode {
        OnlineOpenMode::Always => true,
        OnlineOpenMode::AutoOnFull => !in_person_available,
        OnlineOpenMode::Manual => config.online_registration_open,
    }
}

#[cfg(test)]
mod public_url_tests {
    use event_checkin_domain::models::event::CommunityLink;

    use super::{genesis_archive_url, https_public_url, public_learning_resources};

    #[test]
    fn only_nonempty_https_urls_are_public() {
        assert_eq!(
            https_public_url("https://youtube.com/watch?v=abc"),
            "https://youtube.com/watch?v=abc"
        );
        assert!(https_public_url("http://example.com/video").is_empty());
        assert!(https_public_url("javascript:alert(1)").is_empty());
        assert!(https_public_url("https://   ").is_empty());
    }

    #[test]
    fn only_trusted_genesis_event_paths_are_archive_urls() {
        assert_eq!(
            genesis_archive_url("https://solana-thailand.github.io/genesis/events/example/"),
            "https://solana-thailand.github.io/genesis/events/example/"
        );
        assert!(genesis_archive_url("https://example.com/events/example/").is_empty());
        assert!(genesis_archive_url("https://solana-thailand.github.io/genesis/").is_empty());
    }

    #[test]
    fn public_learning_resources_filter_type_and_url() {
        let links = vec![
            CommunityLink {
                platform: "slides".into(),
                url: "https://example.com/slides".into(),
                label: "Workshop slides".into(),
            },
            CommunityLink {
                platform: "source".into(),
                url: "javascript:alert(1)".into(),
                label: "Unsafe".into(),
            },
            CommunityLink {
                platform: "discord".into(),
                url: "https://discord.gg/example".into(),
                label: String::new(),
            },
        ];

        let public = public_learning_resources(&links);
        assert_eq!(public.len(), 1);
        assert_eq!(public[0].platform, "slides");
        assert_eq!(public[0].label, "Workshop slides");
    }
}
