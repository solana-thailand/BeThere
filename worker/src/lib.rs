#![forbid(unsafe_code)]

mod adventure;
mod audit_store;
mod auth;
pub mod badge;
/// Why a sign-in callback failed; pinned by `tests/oauth_callback_reason.rs`.
pub use auth::CallbackFailure;
mod claim;
mod cleanup;
pub mod courses;
mod crypto;
pub mod door_clicks;
pub mod email_confirm;
pub mod record;
pub mod regular;
pub mod showed;
pub mod showed_page;
// Public for the same reason as `event_store` below — the worker compiles to a
// cdylib with no downstream Rust consumer, and
// `worker/tests/event_enum_column_fallbacks.rs` drives
// `db::events::D1EventRow::to_event_config` directly. Its items were already
// `pub`; only the module declaration was private.
pub mod db;
mod durable_objects;
// Public so `worker/tests/empty_roster_policy.rs` can drive the policy.
pub mod empty_roster;
mod error;
mod escrow_indexer;
// Public so that `worker/tests/escrow_transition_contract.rs` (Plan 014
// Phase 2.4 R1) can call `apply_update` directly. Behaviorally a no-op:
// the worker compiles to a cdylib (WASM) with no downstream Rust consumer
// other than integration tests. The `event_store` module's own items were
// already `pub`; only the module declaration was private.
pub mod alert_path;
pub mod event_store;
mod handlers;
mod http;
pub mod isolate_cache;
mod middleware;
pub mod notifications;
mod org_store;
pub mod sheet_absent_ids;
// Public so `worker/tests/precompressed_asset.rs` can drive the pure helpers.
/// Crawler documents and the 404 rule; public for `tests/crawl_routes.rs`.
pub mod crawl;
pub mod credit_payout_history;
/// `/media/*` with byte ranges (the landing film); public for `tests/media_path.rs`.
pub mod home;
mod home_page;
pub mod landing_photos;
pub mod mail;
pub mod media;
/// Per-event `og:*` / `twitter:*` tags for `/e/{slug}`; public for `tests/og_splice.rs`.
pub mod og_meta;
mod og_page;
pub mod precompressed;
mod quiz;

mod sheets;
mod solana;
// Public so `worker/tests/golden_vectors_escrow.rs` can pin PDA derivation.
pub mod sandbox;
pub mod schedule;
pub mod solana_escrow;
// Public so `worker/tests/security_spike_alert.rs` can drive the detector.
pub mod spike;
mod state;
pub mod turnstile;
// Public for the same reason as `db` above: `worker/tests/r2_cache_policy.rs`
// drives `Visibility` and `if_none_match_hits` directly (`.issues/114`).
pub mod slip_vision;
pub mod storage;
pub mod subscribers;
mod virtual_checkin;

// Export DO class for workers-rs macro registration
pub use durable_objects::EventDurableObject;
// Mirrored into `frontend-leptos/_headers`; `tests/security_headers_parity.rs`.
pub use middleware::headers::SECURITY_HEADERS;
// Public so `tests/public_cache_policy.rs` can drive the public-cache rule (.plans/028 W4).
pub use middleware::cache::{CACHE_PRIVATE_NO_STORE, with_public_cache};
// Public so `tests/edge_cache_policy.rs` can drive the edge-cache rules (.plans/028 W4).
pub use middleware::edge_cache::{edge_cache_key, is_edge_storable};

use std::sync::OnceLock;

use axum::response::IntoResponse;
use tower_service::Service;
use worker::*;

/// Logger initialized once per Workers isolate.
static LOG_INITIALIZED: OnceLock<()> = OnceLock::new();

/// Embedded attendee `index.html`, served by `spa_fallback` for a non-API
/// path that reaches the Worker.
///
/// `run_worker_first` in wrangler.toml is an array, so every path it does
/// not list is tried as a file first: `/` gets `index.html` and `_redirects`
/// maps the staff paths to `staff-app.html` (.issues/169). A page with no
/// file (`/discover`, `/e/{slug}`, …) then reaches the Worker
/// (`not_found_handling = "none"`), which answers with this embed when
/// `crawl::route_kind` knows the page, and 404 otherwise.
///
/// Rebuild after frontend changes with `frontend-leptos/build.sh`, never a
/// bare `trunk build` (it skips the staff shell and the gates).
const INDEX_HTML: &str = include_str!("../../frontend-leptos/dist/index.html");

/// `Cache-Control: no-store` for the SPA shell.
///
/// `index.html` references content-hashed JS/WASM whose filenames change every
/// deploy. A stale `index.html` (cached in the browser or at the edge) would
/// reference purged asset hashes → 404 → blank page, only fixed by a hard
/// refresh. `no-store` forces a fresh shell on every navigation.
///
/// NOTE: Cloudflare's `_headers` file does NOT apply to Worker-generated
/// responses (only to responses served by the Static Assets binding), so the
/// header must be set here as well as in `_headers` for the asset-first path.
static SPA_NO_STORE: std::sync::LazyLock<axum::http::HeaderValue> =
    std::sync::LazyLock::new(|| {
        axum::http::HeaderValue::from_static("no-store, no-cache, must-revalidate, max-age=0")
    });

static SPA_PRAGMA: std::sync::LazyLock<axum::http::HeaderValue> =
    std::sync::LazyLock::new(|| axum::http::HeaderValue::from_static("no-cache"));

/// SPA fallback handler — returns the embedded `index.html` for non-API routes
/// with `Cache-Control: no-store` and the standard security headers.
#[worker::send]
async fn spa_fallback() -> axum::http::Response<axum::body::Body> {
    spa_shell(INDEX_HTML)
}

/// The SPA shell with `body` (the stock page, or `/e/{slug}` with the event's
/// social tags): the same headers either way.
fn spa_shell(body: impl Into<axum::body::Body>) -> axum::http::Response<axum::body::Body> {
    let mut resp = axum::response::Html(body.into()).into_response();
    let headers = resp.headers_mut();
    headers.insert(axum::http::header::CACHE_CONTROL, SPA_NO_STORE.clone());
    headers.insert(axum::http::header::PRAGMA, SPA_PRAGMA.clone());
    middleware::headers::add_security_headers(resp)
}

/// 404 for a path that is neither a file nor a page (`crawl::route_kind`).
fn not_found() -> axum::http::Response<axum::body::Body> {
    let mut resp = (
        axum::http::StatusCode::NOT_FOUND,
        axum::response::Html(crawl::NOT_FOUND_HTML),
    )
        .into_response();
    resp.headers_mut()
        .insert(axum::http::header::CACHE_CONTROL, SPA_NO_STORE.clone());
    middleware::headers::add_security_headers(resp)
}

/// Build a minimal 503 JSON response for when the worker cannot initialize
/// state or process a request. Avoids opaque Cloudflare error 1101 by
/// returning a structured error instead of propagating via `?` or panicking.
fn service_unavailable(e: &str) -> axum::http::Response<axum::body::Body> {
    let body = serde_json::json!({
        "success": false,
        "error": format!("service unavailable: {e}")
    })
    .to_string();

    axum::http::Response::builder()
        .status(axum::http::StatusCode::SERVICE_UNAVAILABLE)
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .expect("static 503 response is always valid")
}

#[event(fetch)]
async fn fetch(
    req: HttpRequest,
    env: Env,
    ctx: Context,
) -> Result<axum::http::Response<axum::body::Body>> {
    // Initialize logger + panic hook once per isolate, not per request.
    // tracing-wasm sends tracing events to console.log (visible in wrangler tail).
    // console_error_panic_hook logs panics to console.error before abort.
    let _ = LOG_INITIALIZED.get_or_init(|| {
        console_error_panic_hook::set_once();
        tracing_wasm::set_as_global_default();
    });

    // SPA fallback: serve index.html for a non-API path WITHOUT requiring
    // state initialization, so the shell stays available even if a secret is
    // missing or AppState fails to build. Navigations and static assets are
    // normally served asset-first and never reach this (see `INDEX_HTML`).
    let path = req.uri().path();
    // The frontend wasm and jsQR are routed here by `run_worker_first` so they
    // can be served pre-compressed (brotli 11) instead of Cloudflare's q4.
    if let Some(asset) = precompressed::precompressed_asset(path) {
        return precompressed::serve(req, &env, asset).await;
    }
    // The landing film: static assets ignore Range, which iOS Safari needs.
    if let Some(content_type) = media::media_content_type(path)
        && req.method() == axum::http::Method::GET
    {
        return media::serve(req, &env, content_type).await;
    }
    // Not a static file (`not_found_handling = "none"`): a page, the API or a
    // crawler document, else 404 rather than the shell with a 200.
    let route = crawl::route_kind(path);
    // The home carries a server-rendered opening (.plans/045 R4.9); any miss
    // serves the stock shell below.
    if path == "/"
        && req.method() == axum::http::Method::GET
        && let Some(body) = home_page::render(&env, INDEX_HTML).await
    {
        return Ok(spa_shell(body));
    }
    // An "I showed up" link (Super GOAT SG4): its tags while live, else 404.
    if route == crawl::RouteKind::App
        && req.method() == axum::http::Method::GET
        && let Some(token) = showed_page::page_token(path)
    {
        return Ok(match showed_page::render(&env, &token, INDEX_HTML).await {
            Some(body) => spa_shell(body),
            None => not_found(),
        });
    }
    // An event page carries that event's social tags (`.issues/183`); any
    // miss serves the stock shell below.
    if route == crawl::RouteKind::App
        && req.method() == axum::http::Method::GET
        && let Some(slug) = og_meta::page_slug(path)
        && let Some(body) = og_page::render(&env, &slug, INDEX_HTML).await
    {
        return Ok(spa_shell(body));
    }
    match route {
        crawl::RouteKind::App => return Ok(spa_fallback().await),
        crawl::RouteKind::NotFound => return Ok(not_found()),
        crawl::RouteKind::Worker => {}
    }

    // The API router is built once per isolate and cloned per request
    // (`api_router`); this request's `Context` rides in the extensions and
    // `state::RequestState` hands it to handlers.
    let mut api_routes = match api_router(&env) {
        Ok(router) => router,
        Err(e) => {
            tracing::error!(error = %e, "AppState::from_env failed");
            return Ok(service_unavailable(&e));
        }
    };
    let mut req = req;
    req.extensions_mut()
        .insert(state::RequestCtx(std::sync::Arc::new(ctx)));
    req.extensions_mut()
        .insert(state::RequestEnv(std::sync::Arc::new(env.clone())));
    // The badge Live command key (BADGE_COMMAND_KEY), read once per isolate.
    badge::sign::seed_from_env(&env);

    // Dispatch to the API router. Router::call's error type is Infallible
    // (axum always produces a response), so the Err branch is unreachable —
    // `match e {}` exhausts the Infallible enum.
    match api_routes.call(req).await {
        Ok(resp) => Ok(resp),
        Err(e) => match e {},
    }
}

thread_local! {
    /// The API router for this isolate. Workers run one thread per isolate,
    /// so a thread-local is an isolate-local.
    static API_ROUTER: std::cell::OnceCell<axum::Router> = const { std::cell::OnceCell::new() };
}

/// The API router with its middleware stack, built on this isolate's first
/// API request and cloned (cheap: it is reference-counted) after that.
///
/// Building it cost about 4.7 ms of CPU per request in the deployed wasm
/// (staging A/B, 2026-12-13), half of a typical API request and of the free
/// plan's 10 ms cap. The router's `AppState` carries no request context; see
/// `state::RequestState`. Config and bindings were already cached per isolate
/// (`AppState::from_env`), so the state it holds is the same one every
/// request used to rebuild.
fn api_router(env: &Env) -> std::result::Result<axum::Router, String> {
    if let Some(router) = API_ROUTER.with(|cell| cell.get().cloned()) {
        return Ok(router);
    }
    let state = state::AppState::from_env(env)?;
    let router = handlers::routes(state.clone())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            middleware::rate_limit_layer,
        ))
        .layer(axum::middleware::from_fn(middleware::correlation_id_layer))
        // Outside correlation so it can read the x-correlation-id it stamps on the
        // response; fires a best-effort Slack alert on 5xx (no-op if unconfigured).
        .layer(axum::middleware::from_fn_with_state(
            state,
            middleware::slack_alert_layer,
        ))
        .layer(axum::middleware::from_fn(
            middleware::security_headers_layer,
        ));
    API_ROUTER.with(|cell| {
        let _ = cell.set(router.clone());
    });
    Ok(router)
}

/// Scheduled jobs, one hourly trigger (`schedule.rs`): the 03:xx UTC tick
/// runs the daily cleanup, which deletes expired KV entries (session
/// progress, deposits, claim locks, event configs) per `cleanup.rs` and runs
/// the nightly reconciles; every other tick runs the subscriber announcer and
/// the attendee notification queue.
#[event(scheduled)]
async fn scheduled(event: worker::ScheduledEvent, env: Env, _ctx: worker::ScheduleContext) {
    // Same `OnceLock` guard as `fetch`: `tracing_wasm::set_as_global_default()`
    // panics with `SetGlobalDefaultError` if a dispatcher is already installed.
    // The cron and the fetch handler share an isolate, so an unguarded call here
    // aborted the whole cleanup run on any isolate that had served a request.
    let _ = LOG_INITIALIZED.get_or_init(|| {
        console_error_panic_hook::set_once();
        tracing_wasm::set_as_global_default();
    });

    // Seed the escrow cluster in this isolate too — the cron path does not build AppState,
    // so any escrow read from a future scheduled job would otherwise default to devnet.
    solana_escrow::seed_cluster_from_env(&env);

    if schedule::job_for(event.schedule()) == schedule::ScheduledJob::Announce {
        match env.d1("DB") {
            Ok(d1) => {
                let summary = subscribers::announce::run(&env, &d1).await;
                tracing::info!(
                    newly_open = summary.newly_open,
                    due = summary.due,
                    sent = summary.sent,
                    refused = summary.refused,
                    ambiguous = summary.ambiguous,
                    skipped = summary.skipped,
                    "announce run"
                );
            }
            Err(_) => tracing::warn!("announce: DB not bound, skipping"),
        }
        // Attendee notifications (registration, reminder, deposit receipts).
        // Off unless NOTIFICATIONS_ENABLED is "1"; until this call existed the
        // queue filled and nothing ever drained it.
        if let Err(e) = notifications::dispatch(&env).await {
            tracing::warn!(error = %e, "notification dispatch failed");
        }
        // Give finished sandbox events' rent back to the organizer key (SG3).
        sandbox::config::seed_from_env(&env);
        if let (Ok(keys), Ok(d1)) = (sandbox::config::sandbox(), env.d1("DB")) {
            let rpc = sandbox::reclaim::devnet_rpc_from_env(&env);
            let s = sandbox::reclaim::sweep(&d1, &rpc, keys, sandbox::reclaim::SWEEP_MAX).await;
            tracing::info!(
                due = s.due,
                closed = s.closed,
                holding = s.holding,
                failed = s.failed,
                "sandbox reclaim"
            );
        }
        return;
    }

    let events_kv = match env.kv("EVENTS").ok() {
        Some(kv) => kv,
        None => {
            tracing::warn!("cleanup: EVENTS KV namespace not bound, skipping");
            return;
        }
    };
    let d1 = env.d1("DB").ok();

    // Daily KV/D1 retention pass. Its failures used to be log-only, so a
    // malformed event index aborted every nightly run on staging from
    // 2026-09-19 and stayed invisible for four days. Alert like the other two
    // nightly reconciles below.
    let cleanup_summary = cleanup::run_cleanup(&events_kv, d1.as_ref()).await;
    if !cleanup_summary.is_clean() {
        tracing::error!(
            failures = cleanup_summary.failures.len(),
            "daily cleanup did not complete"
        );
        if let Ok(webhook) = env.secret("SLACK_WEBHOOK_URL").map(|s| s.to_string())
            && !webhook.is_empty()
        {
            let detail = cleanup_summary
                .failures
                .iter()
                .map(|f| f.to_string())
                .collect::<Vec<_>>()
                .join("\n• ");
            let msg = format!(
                ":rotating_light: BeThere daily cleanup did not complete — {} failure(s):\n• {detail}",
                cleanup_summary.failures.len()
            );
            let _ = middleware::alert::post_slack(&webhook, &msg).await;
        }
    }

    // Daily credit-ledger reconciliation — the safety net that would have caught
    // the 2026-08-14 silent credit loss on day one. Alerts (Slack) if any held
    // deposit lacks a ledger `hold` entry (credit not recorded) or any balance
    // went negative (over-spend). Non-fatal: a query failure just logs.
    if let Some(ref db) = d1 {
        match db::credit_ledger::reconcile(db).await {
            Ok(report) if !report.is_clean() => {
                tracing::error!(
                    applies_repaired = report.applies_repaired,
                    orphan_holds = report.orphan_holds,
                    negative_balances = report.negative_balances,
                    double_settled = report.double_settled,
                    phantom_holds = report.phantom_holds,
                    incomplete_applies = report.incomplete_applies,
                    deleted_returns = report.deleted_returns,
                    stranded_applies = report.stranded_applies,
                    "credit ledger reconcile FAILED"
                );
                if let Ok(webhook) = env.secret("SLACK_WEBHOOK_URL").map(|s| s.to_string())
                    && !webhook.is_empty()
                {
                    let msg = format!(
                        ":rotating_light: BeThere credit-ledger reconcile FAILED — {} orphan hold(s) (held deposit with no ledger credit), {} negative balance(s), {} double-settled deposit(s) (cash refunded AND held as credit), {} phantom hold(s) (ledger credit with no held deposit), {} incomplete credit application(s), {} applied credit(s) stranded on an event row that is gone. Check credit_ledger vs deposit projections.",
                        report.orphan_holds,
                        report.negative_balances,
                        report.double_settled,
                        report.phantom_holds,
                        report.incomplete_applies,
                        report.stranded_applies
                    );
                    let _ = middleware::alert::post_slack(&webhook, &msg).await;
                }
            }
            Ok(report) => tracing::info!(
                applies_repaired = report.applies_repaired,
                deleted_returns = report.deleted_returns,
                "credit ledger reconcile clean"
            ),
            Err(e) => tracing::warn!(error = %e, "credit ledger reconcile query failed"),
        }

        match db::nft_mint_jobs::reconcile(db).await {
            Ok(report) if !report.is_clean() => {
                tracing::error!(
                    attendee_projections_repaired = report.attendee_projections_repaired,
                    jobs_marked_persisted = report.jobs_marked_persisted,
                    confirmed_remaining = report.confirmed_remaining,
                    stale_pending = report.stale_pending,
                    "NFT mint journal reconcile requires attention"
                );
                if let Ok(webhook) = env.secret("SLACK_WEBHOOK_URL").map(|s| s.to_string())
                    && !webhook.is_empty()
                {
                    let message = format!(
                        ":warning: BeThere NFT journal reconcile — repaired {} attendee projection(s), finalized {} job(s), {} confirmed job(s) still inconsistent, {} pending job(s) older than one hour.",
                        report.attendee_projections_repaired,
                        report.jobs_marked_persisted,
                        report.confirmed_remaining,
                        report.stale_pending
                    );
                    let _ = middleware::alert::post_slack(&webhook, &message).await;
                }
            }
            Ok(report) => tracing::info!(
                attendee_projections_repaired = report.attendee_projections_repaired,
                jobs_marked_persisted = report.jobs_marked_persisted,
                "NFT mint journal reconcile clean"
            ),
            Err(error) => {
                tracing::warn!(error = %error, "NFT mint journal reconcile query failed")
            }
        }
    }
}
