//! Public ticket page — attendees view their check-in QR slip.
//!
//! Accessible at `/ticket/:attendee_id?event_id=xxx`.
//! No auth required — uses the public `/api/public/ticket/{id}` endpoint.
//!
//! Two-tier auto-refresh polling:
//!   Tier 1 (10s): waiting for deposit verification or QR generation
//!   Tier 2 (30s): has QR, waiting for staff check-in at venue
//! Both tiers stop when attendee is checked in.
//! Tier 1 has a 5-minute cap; Tier 2 polls indefinitely until check-in.

use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::hooks::{use_params, use_query_map};
use leptos_router::params::Params;
use wasm_bindgen::prelude::*;

use crate::api::{self, cache_invalidate};
use crate::i18n::{t, use_i18n};
use crate::icons::{Icon, IconName};
use crate::pages::landing::frame::{SiteFrame, use_site_auth};
use crate::pages::site::doors::SitePage;
use crate::utils;

use super::in_person_view::InPersonView;
use super::offline_copy;
use super::online_view::OnlineView;
use super::qr_section::FullscreenQrOverlay;
use super::view_data::TicketViewData;

/// Tier 1 interval: waiting for deposit verification / QR generation (10s).
const POLL_TIER1_INTERVAL_MS: u32 = 10_000;
/// Tier 2 interval: waiting for staff check-in at venue (30s).
const POLL_TIER2_INTERVAL_MS: u32 = 30_000;
/// Maximum duration for Tier 1 polling before stopping.
const POLL_TIER1_MAX_MS: u32 = 300_000; // 5 minutes

// ---------------------------------------------------------------------------
// Polling tier
// ---------------------------------------------------------------------------

/// Two-tier polling strategy for the ticket page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PollingTier {
    /// Tier 1: no QR yet, waiting for deposit verification or QR generation.
    /// Fast interval (10s), capped at 5 minutes.
    AwaitingDeposit,
    /// Tier 2: has QR, deposit verified, waiting for staff check-in.
    /// Slower interval (30s), no cap (attendee may wait hours at venue).
    AwaitingCheckIn,
}

// ---------------------------------------------------------------------------
// URL params
// ---------------------------------------------------------------------------

#[derive(Params, PartialEq, Clone)]
struct TicketParams {
    attendee_id: Option<String>,
}

// ---------------------------------------------------------------------------
// Page state
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum TicketState {
    Loading,
    Found(Box<api::AttendeeData>),
    NotFound,
    Error(TicketError),
}

/// Why the ticket could not be shown. Rendered in the reader's language; the
/// server's own error text is passed through untranslated.
#[derive(Clone)]
enum TicketError {
    /// The URL carries no attendee id.
    InvalidLink,
    /// The first load failed.
    Load(String),
    /// A manual refresh failed.
    Refresh(String),
    /// No answer at all (signal dropped; on iOS Safari the service worker
    /// reports it as "FetchEvent.respondWith ... Load failed"), and no copy
    /// saved on this phone. Shown as a plain "no connection" with a retry,
    /// never the raw browser error.
    Offline,
}

/// The error to show for a failed load or refresh: a network failure gets
/// the friendly offline view, anything else keeps the server's text.
fn ticket_error(e: &api::ApiError, other: fn(String) -> TicketError) -> TicketError {
    match e.is_network() {
        true => TicketError::Offline,
        false => other(e.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Build a deposit/reclaim href with optional event_id query param.
fn build_deposit_href(api_id: &str, event_id: Option<&str>) -> String {
    match event_id {
        Some(e) if !e.is_empty() => format!("/deposit/{api_id}?event_id={e}"),
        _ => format!("/deposit/{api_id}"),
    }
}

// ---------------------------------------------------------------------------
// Component
// ---------------------------------------------------------------------------

/// Public ticket page where attendees view their check-in QR code.
#[component]
pub fn Ticket() -> impl IntoView {
    let params = use_params::<TicketParams>();
    let query = use_query_map();

    let (state, set_state) = signal(TicketState::Loading);
    let (fullscreen_qr, set_fullscreen_qr) = signal(false);
    // Collapsible QR toggle — collapsed by default after check-in
    let (show_qr, set_show_qr) = signal(false);
    // Auto-refresh polling state
    let (polling_active, set_polling_active) = signal(false);
    // Set when a poll sees the check-in happen (plan 046 Phase 2).
    let stamp_live = StoredValue::new(false);
    let (polling_expired, set_polling_expired) = signal(false);
    // Set while the page shows the copy saved on this phone (no signal):
    // when it was saved. Cleared by the first live answer.
    let (offline_saved_ms, set_offline_saved_ms) = signal(None::<f64>);

    // Helper: determine which polling tier applies (or None to stop polling)
    let polling_tier = |data: &api::AttendeeData| -> Option<PollingTier> {
        // Online attendees never get QR/deposit — polling is pointless
        if !data.is_in_person {
            return None;
        }
        // Checked in, or the event is over — no further polling needed
        if data.is_checked_in || data.event_over {
            return None;
        }
        // No QR yet — waiting for deposit verification or QR generation
        if data.qr_image.is_none() {
            return Some(PollingTier::AwaitingDeposit);
        }
        // Has deposit but not verified — still fast polling
        if data.deposit_info.as_ref().is_some_and(|d| !d.verified) {
            return Some(PollingTier::AwaitingDeposit);
        }
        // Has QR and verified deposit — waiting for staff to scan at venue
        Some(PollingTier::AwaitingCheckIn)
    };

    // Extract attendee_id from URL and event_id from query, then fetch ticket data.
    //
    // IMPORTANT: Reset state to Loading before each fetch to prevent stale ticket data
    // from a previous event from being visible while the new data loads. This handles
    // both initial page loads and SPA navigations between different ticket URLs.
    Effect::new(move |_| {
        let attendee_id = match params.get() {
            Ok(p) => p.attendee_id.unwrap_or_default(),
            Err(_) => {
                set_state.set(TicketState::Error(TicketError::InvalidLink));
                return;
            }
        };

        if attendee_id.is_empty() {
            set_state.set(TicketState::Error(TicketError::InvalidLink));
            return;
        }

        // Reset to Loading to clear any stale data from a previous ticket page visit.
        // Without this, navigating between /ticket/A?event_id=X and /ticket/B?event_id=Y
        // briefly shows the old event's data until the new API response arrives.
        set_state.set(TicketState::Loading);
        set_polling_active.set(false);
        set_polling_expired.set(false);

        // Parse event_id from query params via Leptos router (reactive, always in sync with URL)
        let event_id = query.get().get("event_id").map(|s| s.to_string());

        leptos::task::spawn_local(async move {
            match api::get_public_ticket(&attendee_id, event_id.as_deref()).await {
                Ok(data) => {
                    log::info!(
                        "[ticket] loaded ticket for {} (event: {})",
                        data.attendee.name,
                        data.event_name
                    );
                    offline_copy::save(&attendee_id, event_id.as_deref(), &data);
                    set_offline_saved_ms.set(None);
                    let should_poll = polling_tier(&data).is_some();
                    set_state.set(TicketState::Found(Box::new(data)));
                    set_polling_active.set(should_poll);
                }
                Err(e) => {
                    log::error!("[ticket] failed to load: {e}");
                    let msg = e.message.to_lowercase();
                    let saved = match offline_copy::may_use_saved(e.status) {
                        true => offline_copy::load(&attendee_id, event_id.as_deref()),
                        false => None,
                    };
                    match (msg.contains("not found"), saved) {
                        (true, _) => {
                            offline_copy::forget(&attendee_id, event_id.as_deref());
                            set_state.set(TicketState::NotFound);
                        }
                        (false, Some(saved)) => {
                            log::warn!("[ticket] no signal: showing the saved copy");
                            // Keep polling so the live ticket replaces the
                            // copy once the signal is back.
                            let should_poll = polling_tier(&saved.data).is_some();
                            set_offline_saved_ms.set(Some(saved.saved_ms));
                            set_state.set(TicketState::Found(Box::new(saved.data)));
                            set_polling_active.set(should_poll);
                        }
                        (false, None) => {
                            set_state.set(TicketState::Error(ticket_error(&e, TicketError::Load)));
                        }
                    }
                }
            }
        });
    });

    // The tier as a Memo, so the polling effect below re-runs only when the
    // tier CHANGES. It used to read `state` directly, and every poll sets
    // `state` — so each poll tore down and restarted both timers, the tier-1
    // 5-minute cap restarted with them and never fired, and a page waiting on
    // a deposit polled every 10 s for as long as it stayed open.
    let current_tier = Memo::new(move |_| match &*state.read() {
        TicketState::Found(data) => polling_tier(data),
        _ => None,
    });

    // Two-tier auto-refresh polling:
    //   Tier 1 (AwaitingDeposit): 10s interval, 5-min cap → then manual refresh
    //   Tier 2 (AwaitingCheckIn): 30s interval, no cap → polls until check-in
    // Uses raw web_sys::Window timers (gloo Interval is !Send, incompatible with on_cleanup)
    Effect::new(move |_| {
        // Only run when polling is active
        if !polling_active.get() {
            return;
        }

        let tier = match current_tier.get() {
            Some(t) => t,
            None => {
                // State resolved (e.g. checked in) — stop polling
                set_polling_active.set(false);
                return;
            }
        };

        let attendee_id = match params.get() {
            Ok(p) => p.attendee_id.unwrap_or_default(),
            Err(_) => return,
        };
        if attendee_id.is_empty() {
            return;
        }

        let event_id = query.get().get("event_id").map(|s| s.to_string());

        // Build the cache key for this ticket
        let cache_key = match &event_id {
            Some(e) if !e.is_empty() => format!("/public/ticket/{attendee_id}?event_id={e}"),
            _ => format!("/public/ticket/{attendee_id}"),
        };

        let interval_ms = match tier {
            PollingTier::AwaitingDeposit => POLL_TIER1_INTERVAL_MS,
            PollingTier::AwaitingCheckIn => POLL_TIER2_INTERVAL_MS,
        };

        // Poll callback — invalidate cache and refetch
        let interval_cb = {
            let cache_key = cache_key.clone();
            let attendee_id = attendee_id.clone();
            let event_id = event_id.clone();
            Closure::<dyn Fn()>::new(move || {
                // A backgrounded tab (phone in a pocket at the venue) skips
                // the tick; the next visible tick catches up.
                let hidden = web_sys::window()
                    .and_then(|w| w.document())
                    .is_some_and(|d| d.hidden());
                if hidden {
                    return;
                }
                let aid = attendee_id.clone();
                let eid = event_id.clone();
                cache_invalidate(&cache_key);

                leptos::task::spawn_local(async move {
                    match api::get_public_ticket(&aid, eid.as_deref()).await {
                        Ok(data) => {
                            // A tier change (1 → 2, or resolved → None) reaches
                            // the effect through `current_tier`, which restarts
                            // or stops the timers; nothing to do here.
                            //
                            // Skip identical payloads: `set` always notifies,
                            // and the view below rebuilds the whole ticket on
                            // every notification — re-decoding the QR image and
                            // re-fetching child data (event series) each poll.
                            let unchanged = state
                                .try_with_untracked(|s| match s {
                                    TicketState::Found(old) => {
                                        serde_json::to_string(old.as_ref()).ok()
                                            == serde_json::to_string(&data).ok()
                                    }
                                    _ => false,
                                })
                                .unwrap_or(true);
                            // The signal is back: the live ticket replaces
                            // the saved copy, and becomes the new copy.
                            let was_offline = offline_saved_ms.get_untracked().is_some();
                            if was_offline {
                                set_offline_saved_ms.set(None);
                            }
                            if !unchanged || was_offline {
                                offline_copy::save(&aid, eid.as_deref(), &data);
                            }
                            if !unchanged {
                                // Checked in while the ticket was open: the stamp lands live.
                                let flipped = state
                                    .try_with_untracked(|s| match s {
                                        TicketState::Found(old) => {
                                            !old.is_checked_in && data.is_checked_in
                                        }
                                        _ => false,
                                    })
                                    .unwrap_or(false);
                                if flipped {
                                    stamp_live.set_value(true);
                                }
                                set_state.set(TicketState::Found(Box::new(data)));
                            }
                        }
                        Err(e) => {
                            log::warn!("[ticket] poll refresh failed: {e}");
                        }
                    }
                });
            })
        };

        // Start interval
        let interval_id = web_sys::window()
            .unwrap()
            .set_interval_with_callback_and_timeout_and_arguments_0(
                interval_cb.as_ref().unchecked_ref(),
                interval_ms as i32,
            )
            .unwrap();

        // Max timeout — only for Tier 1 (deposit verification)
        // Tier 2 (check-in) has no cap — attendee may wait hours at venue
        let timeout_id = match tier {
            PollingTier::AwaitingDeposit => {
                let timeout_cb = Closure::<dyn Fn()>::new(move || {
                    log::info!(
                        "[ticket] tier 1 polling expired after {}s",
                        POLL_TIER1_MAX_MS / 1000
                    );
                    set_polling_active.set(false);
                    set_polling_expired.set(true);
                });
                let id = web_sys::window()
                    .unwrap()
                    .set_timeout_with_callback_and_timeout_and_arguments_0(
                        timeout_cb.as_ref().unchecked_ref(),
                        POLL_TIER1_MAX_MS as i32,
                    )
                    .unwrap();
                timeout_cb.forget();
                Some(id)
            }
            PollingTier::AwaitingCheckIn => None,
        };

        // Must keep interval closure alive for the lifetime of the timer
        interval_cb.forget();

        // Cleanup when this effect re-runs or component unmounts
        on_cleanup(move || {
            let _ = web_sys::window().map(|w| {
                w.clear_interval_with_handle(interval_id);
                if let Some(tid) = timeout_id {
                    w.clear_timeout_with_handle(tid);
                }
            });
        });
    });

    // Manual refresh handler (for when polling expired or user wants to refresh)
    let on_manual_refresh = move || {
        let attendee_id = match params.get() {
            Ok(p) => p.attendee_id.unwrap_or_default(),
            Err(_) => return,
        };
        if attendee_id.is_empty() {
            return;
        }
        let event_id = query.get().get("event_id").map(|s| s.to_string());

        set_state.set(TicketState::Loading);

        leptos::task::spawn_local(async move {
            // Bust cache
            let cache_key = match &event_id {
                Some(e) if !e.is_empty() => format!("/public/ticket/{attendee_id}?event_id={e}"),
                _ => format!("/public/ticket/{attendee_id}"),
            };
            cache_invalidate(&cache_key);

            match api::get_public_ticket(&attendee_id, event_id.as_deref()).await {
                Ok(data) => {
                    offline_copy::save(&attendee_id, event_id.as_deref(), &data);
                    set_offline_saved_ms.set(None);
                    let still_needs = polling_tier(&data).is_some();
                    set_state.set(TicketState::Found(Box::new(data)));
                    if still_needs {
                        // Restart polling on manual refresh
                        set_polling_expired.set(false);
                        set_polling_active.set(true);
                    }
                }
                Err(e) => {
                    let saved = match offline_copy::may_use_saved(e.status) {
                        true => offline_copy::load(&attendee_id, event_id.as_deref()),
                        false => None,
                    };
                    match saved {
                        Some(saved) => {
                            set_offline_saved_ms.set(Some(saved.saved_ms));
                            set_state.set(TicketState::Found(Box::new(saved.data)));
                        }
                        None => {
                            set_state
                                .set(TicketState::Error(ticket_error(&e, TicketError::Refresh)));
                        }
                    }
                }
            }
        });
    };

    // Reactive memos for fullscreen QR overlay
    let fullscreen_name: Memo<String> = Memo::new(move |_| match state.get() {
        TicketState::Found(d) => utils::escape_html(&d.attendee.name),
        _ => String::new(),
    });
    let fullscreen_qr_image: Memo<String> = Memo::new(move |_| match state.get() {
        TicketState::Found(d) => d.qr_image.unwrap_or_default(),
        _ => String::new(),
    });

    let i18n = use_i18n();
    // The site's header, theme and footer (.plans/046 Phase 1).
    let (auth_state, _) = use_site_auth();
    view! {
        <Title text=crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.page_title)) />

        <SiteFrame here=SitePage::Events auth_state=auth_state own_doors=true>
        <main class="lp-att">
        <div class="ticket-page">
            <div class="ticket-page-inner">

                {move || match state.get() {
                    TicketState::Loading => crate::skeleton::skeleton(
                        crate::skeleton::TICKET,
                        |l| crate::i18n::td_string!(l, ticket.loading),
                        true,
                    ),

                    TicketState::Found(data) => {
                        let eid = query.get().get("event_id").map(|s| s.to_string());
                        let mut vd = TicketViewData::from_data(&data);
                        vd.stamp_live = stamp_live.get_value();
                        vd.deposit_href = build_deposit_href(&vd.api_id, eid.as_deref());
                        // Above both views: a new date concerns in-person and
                        // online attendees alike, so it is not a per-view card.
                        let postponed = crate::components::postponed_banner(&data.postponed_note);
                        let offline = offline_saved_ms.get().map(|ms| {
                            let time = offline_copy::saved_label(ms);
                            view! {
                                <div class="ticket-offline-note" role="status">
                                    <Icon icon=IconName::AlertTriangle class="icon-sm" />
                                    <span>{t!(i18n, ticket.offline_saved, time)}</span>
                                </div>
                            }
                        });

                        if vd.is_online {
                            view! {
                                {offline}
                                {postponed}
                                <OnlineView view_data=vd />
                            }.into_any()
                        } else {
                            view! {
                                {offline}
                                {postponed}
                                <InPersonView
                                    view_data=vd
                                    show_qr=show_qr
                                    set_show_qr=set_show_qr
                                    set_fullscreen_qr=set_fullscreen_qr
                                />
                            }.into_any()
                        }
                    },

                    TicketState::NotFound => view! {
                        <div class="lp-wrap lp-dep-wrap">
                            <div class="layout-col-center">
                                <Icon icon=IconName::Search class="icon-xl" />
                                <h1>{crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.not_found_title))}</h1>
                                <p class="subtitle">{crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.not_found_body))}</p>
                                <a href="/" class="btn btn-primary">{crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.go_home))}</a>
                            </div>
                        </div>
                    }.into_any(),

                    TicketState::Error(TicketError::Offline) => view! {
                        <div class="lp-wrap lp-dep-wrap">
                            <div class="layout-col-center">
                                <Icon icon=IconName::AlertTriangle class="icon-xl" />
                                <h1>{crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.error_title))}</h1>
                                <p class="subtitle">{crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.offline_body))}</p>
                                <button class="btn btn-primary" on:click=move |_| {
                                    let _ = window().location().reload();
                                }>{crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.action.try_again))}</button>
                            </div>
                        </div>
                    }.into_any(),

                    TicketState::Error(err) => view! {
                        <div class="lp-wrap lp-dep-wrap">
                            <div class="layout-col-center">
                                <Icon icon=IconName::AlertTriangle class="icon-xl" />
                                <h1>{crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.error_title))}</h1>
                                <p class="subtitle">{match err {
                                    TicketError::InvalidLink => crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.invalid_link)).into_any(),
                                    TicketError::Load(e) => {
                                        let error = utils::escape_html(&e);
                                        t!(i18n, ticket.load_failed, error).into_any()
                                    }
                                    TicketError::Refresh(e) => {
                                        let error = utils::escape_html(&e);
                                        t!(i18n, ticket.refresh_failed, error).into_any()
                                    }
                                    TicketError::Offline => ().into_any(),
                                }}</p>
                                <a href="/" class="btn btn-primary">{crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.go_home))}</a>
                            </div>
                        </div>
                    }.into_any(),
                }}

                // Auto-refresh polling indicator (tier-aware message)
                <Show
                    when=move || polling_active.get()
                    fallback=|| view! { <div></div> }
                >
                    <div class="ticket-poll">
                        {move || match &state.get() {
                            TicketState::Found(data) => match polling_tier(data) {
                                Some(PollingTier::AwaitingDeposit) => {
                                    crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.poll_deposit)).into_any()
                                }
                                Some(PollingTier::AwaitingCheckIn) => {
                                    crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.poll_checkin)).into_any()
                                }
                                None => view! { <div></div> }.into_any(),
                            },
                            _ => crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.poll_updates)).into_any(),
                        }}
                    </div>
                </Show>

                // Manual refresh button (shown when polling expired)
                <Show
                    when=move || {
                        let expired = polling_expired.get();
                        let found = matches!(state.get(), TicketState::Found(_));
                        expired && found
                    }
                    fallback=|| view! { <div></div> }
                >
                    <button
                        class="btn btn-outline btn-sm"
                        on:click=move |_| on_manual_refresh()
                    >
                        <Icon icon=IconName::Refresh class="icon-sm" />
                        " "{crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.refresh_status))}
                    </button>
                </Show>
            </div>
        </div>
        </main>
        </SiteFrame>

        // Fullscreen QR overlay — rendered outside main layout
        <FullscreenQrOverlay
            fullscreen_qr=fullscreen_qr
            set_fullscreen_qr=set_fullscreen_qr
            get_name=fullscreen_name
            get_qr_image=fullscreen_qr_image
        />
    }
}
