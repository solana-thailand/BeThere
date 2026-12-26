pub mod admin_person_emails;
pub mod adventure;
pub mod attendee;
pub mod auth;
pub mod badge;
pub mod bot_check;
pub mod campaigns;
pub mod capacity;
pub mod checkin;
pub mod claim;
pub mod community;
pub mod contacts;
pub mod courses;
pub mod crawl;
pub mod dashboard;
pub mod deposit;
pub mod door_clicks;
pub mod email_link;
pub mod escrow_index;
pub mod event_series;
pub mod events;
pub mod ext;
pub mod feedback;
pub mod health;
pub mod me_record;
pub mod me_regular;
pub mod metadata;
pub mod notifications;
pub mod orgs;
pub mod privacy;
pub mod profile;
pub mod public_event;
pub mod public_stats;
pub mod qr;
pub mod quiz;
pub mod register;
pub mod sandbox;
pub mod showed;
pub mod social_link;
pub mod subscribe;
pub mod user_log;
pub mod venue_names;
pub mod waitlist;
pub mod walkin;
pub mod wallet;
pub mod wire;

use crate::state::AppState;
use axum::{
    Router, middleware,
    routing::{delete, get, patch, post, put},
};

pub fn routes(state: AppState) -> Router<()> {
    // Cache-Control layers — applied per route group via sub-routers.
    // Public event list: 60s cache (changes infrequently)
    let public_events_list = Router::new()
        // Anonymous GETs also go through the 30s edge cache (.plans/028 W4).
        .route(
            "/public/events",
            get(public_event::list_public_events).layer(middleware::from_fn_with_state(
                state.clone(),
                crate::middleware::edge_cache_layer,
            )),
        )
        // Landing numbers (Phase 0.3): aggregates only, 30s edge cache.
        .route(
            "/public/stats",
            get(public_stats::get_public_stats).layer(middleware::from_fn_with_state(
                state.clone(),
                crate::middleware::edge_cache_layer,
            )),
        )
        // The landing's photo list (.plans/043 L9): a committed file.
        .route(
            "/public/landing-photos",
            get(public_stats::get_landing_photos),
        )
        // Past events feed (Plan 008 — Phase 2): completed events with a
        // published recap. Same 60s cache — recaps are author-published and
        // rarely change once live.
        .route("/public/events/past", get(public_event::list_past_events))
        .layer(middleware::from_fn(
            crate::middleware::cache_public_60_layer,
        ));

    // Public event detail: 120s cache (individual events rarely change)
    let public_events_detail = Router::new()
        .route(
            "/public/event/{slug}",
            get(public_event::get_public_event).layer(middleware::from_fn_with_state(
                state.clone(),
                crate::middleware::edge_cache_layer,
            )),
        )
        // Public recap for a completed event (Plan 008 — Phase 2). Shares the
        // 120s cache — recaps are immutable once published; unpublishing is
        // rare and a short stale window is acceptable.
        .route(
            "/public/event/{slug}/recap",
            get(public_event::get_public_recap),
        )
        // Event series (related events / prev-next). Shares the 120s cache —
        // series structure changes rarely and the payload is derived from
        // campaign_events + events, both already cached at this granularity.
        .route(
            "/public/event-series/{event_id}",
            get(event_series::get_event_series),
        )
        // Courses: active campaigns and their public episodes (.plans/045 R4.4).
        .route("/public/courses", get(courses::list))
        .route("/public/courses/{course}", get(courses::detail))
        .layer(middleware::from_fn(
            crate::middleware::cache_public_120_layer,
        ));

    // Health check: no-cache (should always be fresh)
    let health_routes = Router::new()
        .route("/health", get(health::health_check))
        .layer(middleware::from_fn(crate::middleware::cache_no_cache_layer));

    // Auth routes: no-store (sensitive data)
    let auth_routes = Router::new()
        .route("/auth/url", get(auth::auth_url))
        .route("/auth/callback", get(auth::auth_callback))
        .route("/auth/logout", post(auth::auth_logout))
        .route("/auth/wallet/nonce", post(auth::wallet_nonce))
        .route("/auth/wallet/verify", post(auth::wallet_verify))
        // Social account linking (public callback for GitHub, auth-guarded for others)
        .route(
            "/auth/github/callback",
            get(social_link::github_link_callback),
        )
        // Public Telegram widget config (is it enabled + which bot username)
        .route("/auth/telegram/config", get(social_link::telegram_config))
        // Public Telegram redirect-flow callback — identity via signed state,
        // not a cookie (survives the cross-site redirect back from Telegram).
        .route(
            "/auth/telegram/callback",
            get(social_link::telegram_callback),
        )
        .layer(middleware::from_fn(crate::middleware::cache_no_store_layer));

    // Public routes — no auth middleware required.
    // Rate limiting is handled by Cloudflare Rate Limiting Rules (dashboard config).

    // User-specific public routes — must never be cached (ticket, deposit data)
    let public_no_store = Router::new()
        .route("/public/ticket/{id}", get(attendee::get_public_ticket))
        // Plan 054 confirm page: GET shows the link, POST is the press.
        .route(
            "/public/email-confirm",
            get(crate::email_confirm::handlers::link_info)
                .post(crate::email_confirm::handlers::confirm_link),
        )
        .route(
            "/deposit/status/{attendee_id}",
            get(deposit::get_deposit_status_handler),
        )
        // Sandbox on/off flips with a secret, so it must not be cached.
        .route("/sandbox/config", get(sandbox::config))
        // "I showed up" page data (Super GOAT SG4): no-store, so a revoke is final at once.
        .route("/public/showed/{token}", get(showed::public_page))
        // Solana badge app "bethere": badge-signed (crate::badge::verify), no session.
        .route("/badge/pair", post(badge::pair_start))
        .route("/badge/tickets", get(badge::badge_tickets))
        .route("/badge/command", post(badge::badge_command))
        .route("/badge/key", get(badge::command_key))
        .layer(middleware::from_fn(crate::middleware::cache_no_store_layer));

    let public = Router::new()
        .merge(health_routes)
        // NFT metadata (public — wallets/explorers fetch these)
        .route("/metadata/{event_id}", get(metadata::get_metadata))
        .route("/badge.svg", get(metadata::get_badge_svg))
        .route("/badge-hd.svg", get(metadata::get_badge_hd_svg))
        // Raster twins (Crossmint and other minters reject SVG image URLs).
        .route("/badge-hd.png", get(metadata::get_badge_hd_png))
        .route("/badge.png", get(metadata::get_badge_hd_png))
        // Wire-protocol smoke endpoint (Plan 014 Phase 1.3) — public, no auth.
        // Returns a fixed LevelScore sample as JSON (default) or binary
        // (?fmt=bin). Safe to remove after the GOAT-gate (Task 1.7) clears.
        .route("/wire-sample/level-score", get(wire::level_score_sample))
        .merge(public_events_list)
        .merge(public_events_detail)
        .merge(auth_routes)
        // Claim routes (public — attendees claim NFTs without staff login)
        .route("/claim/{token}", get(claim::get_claim))
        .route("/claim/{token}", post(claim::post_claim))
        // Quiz routes (public — attendees take quiz after check-in)
        .route("/quiz", get(quiz::get_quiz))
        .route("/quiz/{token}/submit", post(quiz::submit_quiz))
        .route("/quiz/{token}/status", get(quiz::get_quiz_status))
        // Adventure routes (public — attendees play adventure game)
        .route(
            "/adventure/config",
            get(adventure::get_public_adventure_config),
        )
        .route(
            "/adventure/{token}/status",
            get(adventure::get_adventure_status),
        )
        .route(
            "/adventure/{token}/save",
            post(adventure::save_adventure_progress),
        )
        // Waitlist signup (public)
        .route("/waitlist", post(waitlist::join_waitlist))
        // Door clicks: page × door × day counts, no cookies (.plans/045 R4.10).
        .route("/public/click", post(door_clicks::click))
        // "Email me when the next event opens" and its one-click unsubscribe
        // (.plans/045 R4.12; public, no sign-in).
        .route("/subscribe", post(subscribe::subscribe))
        .route("/unsubscribe/{token}", post(subscribe::unsubscribe))
        // Turnstile widget config for the waitlist and register forms (.issues/170).
        .route("/public/turnstile/config", get(bot_check::turnstile_config))
        // Deposit TX details (public — returns Solana Pay URL for wallet)
        .route("/deposit/usdc/tx", get(deposit::deposit_usdc_tx_handler))
        // Deposit webhook with Bearer auth (VULN-001 fix — separate from attendee auth)
        .route(
            "/deposit/usdc/webhook",
            post(deposit::deposit_webhook_handler),
        )
        // Escrow refund + close deposit (combined atomic TX — attendee claims refund and reclaims rent)
        .route("/escrow/refund", post(deposit::refund_and_close_tx_handler))
        // Escrow close deposit (public — attendee closes deposit PDA to reclaim rent)
        .route(
            "/escrow/close-deposit",
            post(deposit::close_deposit_tx_handler),
        )
        // On-chain event indexing webhook (public — called by Helius)
        .route(
            "/escrow/onchain-webhook",
            post(escrow_index::onchain_webhook_handler),
        )
        // R2 badge serving (public — NFT badge SVGs fetched by wallets/explorers)
        .route(
            "/storage/badges/{event_id}",
            get(crate::storage::serve_badge),
        )
        // R2 poster serving (public — event marketing hero image on /e/{slug})
        .route(
            "/storage/posters/{event_id}",
            get(crate::storage::serve_poster),
        )
        // R2 share-card serving (public — og:image of /e/{slug}, .issues/183)
        .route("/storage/og/{event_id}", get(crate::storage::serve_og_card))
        .route(
            "/storage/og-showed/{event_id}",
            get(crate::storage::serve_og_showed),
        )
        // Landing photos (public — only names on landing-photos.jsonl)
        .route(
            "/storage/landing-photos/{name}",
            get(crate::storage::serve_landing_photo),
        )
        // Devnet sandbox (public; 404 unless staging + devnet + both keys, plan 042 0.4)
        .route("/sandbox/events", post(sandbox::create_event))
        .route("/sandbox/faucet", post(sandbox::faucet))
        .route("/sandbox/deposit-tx", post(sandbox::deposit_tx))
        .route("/sandbox/check-in", post(sandbox::check_in))
        .route("/sandbox/refund-tx", post(sandbox::refund_tx))
        .route("/sandbox/return-tx", post(sandbox::return_tx))
        // Wallet NFT verification (public — no auth needed to read on-chain data)
        .route("/wallet/leaderboard", get(wallet::get_leaderboard))
        .route("/wallet/{address}/nfts", get(wallet::get_wallet_nfts))
        .merge(public_no_store);

    let attendee_no_store = Router::new()
        .route("/my-notifications", get(notifications::my_list))
        // The sessions this person can still rate. Separate from the
        // notification because the message is per person and the form is
        // per (person, event) — see `.issues/102`.
        .route("/my-feedback-events", get(feedback::my_feedback_events))
        // Current marketing-consent state for the profile (.plans/038 P2-e).
        .route(
            "/privacy/marketing-consent",
            get(privacy::marketing_consent),
        )
        .route(
            "/my-notifications/read-all",
            post(notifications::my_read_all),
        )
        .route("/my-notifications/{id}/read", post(notifications::my_read))
        .layer(middleware::from_fn(crate::middleware::cache_no_store_layer));

    // Attendee-authenticated routes — require JWT identity but NOT staff status.
    // Used for endpoints where a verified email is enough (registration, my-registration).
    let attendee_authed = Router::new()
        // Auth route that requires session (reads Claims from middleware)
        // Works for both staff and non-staff — only requires valid JWT.
        .route("/auth/me", get(auth::auth_me))
        // Bind a wallet to the signed-in account (reads Claims from middleware).
        .route("/auth/wallet/bind", post(auth::wallet_bind))
        // Plan 054: confirm the email a wallet user typed.
        .route(
            "/auth/email-confirm/send",
            post(crate::email_confirm::handlers::send),
        )
        .route(
            "/auth/email-confirm/code",
            post(crate::email_confirm::handlers::confirm_code),
        )
        .route(
            "/auth/email-confirm/status",
            get(crate::email_confirm::handlers::status),
        )
        // Self-registration (requires verified email from JWT)
        .route("/public/register", post(register::register_attendee))
        // Post-event lead capture (Plan 008 — Phase 3): same JWT gate as normal
        // registration. Visitor signs in with Google, submits a stripped form.
        .route(
            "/public/event/{slug}/register-post-event",
            post(register::register_post_event),
        )
        // Attendee's own registration lookup (requires verified email from JWT)
        .route("/my-registration/{slug}", get(register::my_registration))
        // All registrations for the signed-in user across all events
        .route("/my-registrations", get(register::my_registrations))
        // Add or correct one's own real name for venue entry (migration 0069)
        .route(
            "/my-registration/{slug}/legal-name",
            post(venue_names::set_my_legal_name),
        )
        // USDC deposit initiation (VULN-002 fix — requires identity to prevent spam)
        .route("/deposit/usdc", post(deposit::deposit_usdc_handler))
        // USDC deposit confirmation (VULN-004 fix — requires identity)
        .route(
            "/deposit/usdc/confirm",
            get(deposit::confirm_deposit_handler),
        )
        // THB slip upload (requires verified email — attendee uploads their own slip)
        .route(
            "/deposit/thb/upload",
            post(deposit::upload_thb_slip_handler),
        )
        // Hold deposit as rolling credit (attendee chooses credit over refund)
        .route("/deposit/hold", post(deposit::hold_deposit_handler))
        // Check deposit credit balance
        .route(
            "/deposit/credit-balance",
            get(deposit::credit_balance_handler),
        )
        // Phase 3 exit path — attendee requests return of held rolling credit
        // (Issue #061 §D3). Sets a visibility-only flag on the attendee's own
        // contact row; organizer processes payout via existing refund tooling.
        .route(
            "/deposit/request-credit-refund",
            post(deposit::request_credit_refund_handler),
        )
        // Read the attendee's own flag state — backs the ticket page's
        // already-requested card state on reload (mirrors held_as_credit UX).
        .route(
            "/deposit/credit-refund-request",
            get(deposit::credit_refund_request_status_handler),
        )
        // Roll deposit to next event (attendee-authed — attendee signs the TX)
        .route(
            "/escrow/rollover-deposit",
            post(deposit::rollover_deposit_tx_handler),
        )
        // NOTE: R2 slip/refund financial docs (bank account #/name) moved to the
        // `protected` (staff) router — they were only identity-gated here, so any
        // logged-in attendee could view any other attendee's slip by guessing the
        // (event_id, attendee_id) pair (both non-secret). See admin security review.
        // Adventure virtual check-in (attendee-authed — casual mode quest completion)
        .route(
            "/adventure/quest-complete",
            post(adventure::quest_complete_checkin),
        )
        // PDPA data deletion — self-service (attendee-authed — email from JWT)
        .route("/privacy/delete-request", post(privacy::delete_request))
        // PDPA marketing unsubscribe — self-service (attendee-authed — email from JWT)
        .route(
            "/privacy/unsubscribe-marketing",
            post(privacy::unsubscribe_marketing),
        )
        // Courses: register once, mark episodes watched (.plans/045 R4.4).
        .route("/courses/{course}/progress", get(courses::progress))
        .route("/courses/{course}/enrol", post(courses::enrol))
        .route("/courses/{course}/watched", post(courses::watched))
        // Your record (Super GOAT SG1): own door history and badges only.
        .route("/me/record", get(me_record::my_record))
        .route("/me/regular/{slug}", get(me_regular::my_regular))
        // Link a badge (shown by the badge app), list and unlink your badges.
        .route(
            "/badge/pair/{code}",
            get(badge::pair_view).post(badge::pair_confirm),
        )
        .route("/me/badges", get(badge::my_badges))
        .route("/me/badges/{badge_id}", delete(badge::unlink_badge))
        // Sandbox rent reclaim on demand (super admin, SG3).
        .route("/sandbox/reclaim", post(sandbox::reclaim_now))
        .route(
            "/me/showed/{key}",
            post(showed::share).delete(showed::revoke),
        )
        // Developer profile (attendee-authed — read/update own profile)
        .route(
            "/my-profile",
            get(profile::get_my_profile).put(profile::update_my_profile),
        )
        // Social account linking (auth-guarded — user must be logged in)
        .route("/auth/github", get(social_link::github_link_start))
        // Linked emails (plan 025): add a Google-proven email to this person.
        .route("/auth/email-link", get(email_link::start))
        .route("/auth/linked-emails", get(email_link::linked_emails))
        .route("/auth/telegram/verify", post(social_link::telegram_verify))
        // Signed state for the Telegram widget's data-auth-url (auth-guarded).
        .route("/auth/telegram/state", get(social_link::telegram_state))
        .route("/auth/social/unlink", post(social_link::social_unlink))
        .route("/checkin/nfc/verify", post(checkin::nfc_verify))
        // Campaign progress for current user (attendee-authed — my-progress must come before {id} routes)
        .route(
            "/campaigns/my-progress",
            get(campaigns::my_campaign_progress),
        )
        // Campaign reward claim (attendee-authed — developer claims NFT certificate)
        .route(
            "/campaigns/{id}/claim-reward",
            post(campaigns::claim_campaign_reward),
        )
        .merge(attendee_no_store)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::auth::require_identity,
        ));

    // Live dashboard sub-router — cache_no_store because it is polled every
    // 2.5s during the demo and must never surface a stale snapshot.
    let protected_no_store = Router::new()
        .route("/dashboard/live", get(dashboard::live_dashboard))
        .route("/events/{id}/notifications", get(notifications::list))
        // A person's linked emails (plan 025 §7.4) — super-admin only, and
        // personal data, so never cached.
        .route(
            "/admin/person-emails",
            get(admin_person_emails::list_person_emails),
        )
        .layer(middleware::from_fn(crate::middleware::cache_no_store_layer));

    // Protected routes — require staff auth
    let protected = Router::new()
        .route("/attendees", get(attendee::list_attendees))
        // Scanner "Enter code" (.issues/178): staff-only, event-scoped, returns
        // just the attendee id for the existing lookup + check-in flow.
        .route(
            "/attendees/by-code/{code}",
            get(attendee::get_attendee_by_display_code),
        )
        .route(
            "/attendee/{id}",
            get(attendee::get_attendee).delete(attendee::delete_attendee),
        )
        .route(
            "/attendee/{id}/participation-type",
            patch(attendee::update_participation_type),
        )
        .route(
            "/attendee/{id}/attendance-answer",
            put(attendee::set_attendance_answer),
        )
        .route("/checkin/{id}", post(checkin::check_in))
        .route("/attendee/{id}/undo-checkin", post(checkin::undo_check_in))
        .route("/generate-qrs", post(qr::generate_qrs))
        // Flush server-side caches (attendee list + column mapping)
        .route("/admin/flush-cache", post(attendee::flush_cache))
        // Send a test Slack alert (super-admin) — verify observability wiring
        .route("/admin/test-alert", post(attendee::test_alert))
        // Repair empty claim_tokens in D1
        .route(
            "/admin/repair-claim-tokens",
            post(attendee::repair_claim_tokens),
        )
        // Walk-in attendee registration (protected — staff registers on-the-spot)
        .route("/walkin/register", post(walkin::register_walkin))
        // Walk-in attendee management
        .route("/walkin/list", get(walkin::list_walkin_handler))
        .route("/walkin/export", get(walkin::walkin_export_csv_handler))
        .route("/walkin/sync", post(walkin::walkin_sync_handler))
        // Admin quiz management (protected — organizer sets questions)
        .route(
            "/admin/quiz",
            get(quiz::get_admin_quiz)
                .post(quiz::put_quiz)
                .delete(quiz::delete_admin_quiz),
        )
        // Individual quiz question CRUD (Issue 034 Phase 2)
        .route("/admin/quiz/questions", post(quiz::add_quiz_question))
        .route(
            "/admin/quiz/questions/{id}",
            put(quiz::update_quiz_question).delete(quiz::delete_quiz_question),
        )
        .route(
            "/admin/quiz/questions/{id}/toggle",
            patch(quiz::toggle_quiz_question),
        )
        // Admin adventure management (protected — organizer configures adventure)
        .route(
            "/admin/adventure",
            get(adventure::get_admin_adventure).put(adventure::put_admin_adventure),
        )
        // Admin feedback dashboard (protected — organizer inspects survey results & sentiment)
        .route("/admin/feedback", get(feedback::admin_feedback_handler))
        // Event management (protected — admin/organizer CRUD)
        .route(
            "/events",
            get(events::list_events).post(events::create_event),
        )
        // Migrate and seed routes MUST come before /events/{id} to avoid path conflicts
        .route("/events/migrate", post(events::migrate_quiz))
        .route("/events/seed", post(events::seed_event))
        .route("/events/reseed-kv", post(events::reseed_kv_from_d1))
        .route("/events/readiness", get(events::get_readiness))
        .route("/events/{id}/sync-sheet", post(events::sync_sheet_to_d1))
        .route("/events/{id}/sheet-backfill", post(events::sheet_backfill))
        .route(
            "/events/{id}",
            get(events::get_event)
                .put(events::update_event)
                .delete(events::archive_event),
        )
        .route("/events/{id}/restore", post(events::restore_event))
        .route("/events/{id}/duplicate", post(events::duplicate_event))
        // Post-event summary (Plan 008 — Phase 1): lazy freeze + manual trigger.
        .route("/events/{id}/summary", get(events::get_event_summary))
        .route(
            "/events/{id}/summary/freeze",
            post(events::freeze_event_summary),
        )
        .route(
            "/events/{id}/poster",
            post(events::upload_poster).delete(events::delete_poster),
        )
        // Public recap authoring (Plan 008 — Phase 2): organizer fetches +
        // authors + publishes the public recap (gated on a frozen summary).
        .route(
            "/events/{id}/recap",
            get(events::get_recap_handler).put(events::put_recap),
        )
        // PR pack generator (Plan 008 — Phase 4): deterministic marketing copy.
        .route("/events/{id}/pr-pack", get(events::get_pr_pack))
        .route(
            "/events/{id}/notifications/retry",
            post(notifications::retry),
        )
        // Post-event registration toggle (Plan 008 — Phase 3): organizer opens/closes
        // lead capture + optional deadline for a completed event.
        .route(
            "/events/{id}/post-event-registration",
            put(events::put_post_event_registration),
        )
        // Meals ordered (.plans/045 R4.11): feeds the public stats' aggregate.
        .route(
            "/events/{id}/meals",
            get(events::get_meals).put(events::put_meals),
        )
        // Real full names for the venue (migration 0069): organizers only.
        .route(
            "/events/{id}/venue-names",
            get(venue_names::venue_names_export),
        )
        // Full attendee list with real names and contacts: organizers only.
        .route(
            "/events/{id}/attendee-export",
            get(venue_names::attendee_export),
        )
        // Regular rule (Super GOAT SG1b): opt-in, organizer-gated.
        .route(
            "/events/{id}/regular-rule",
            get(events::get_regular_rule).put(events::put_regular_rule),
        )
        .route("/events/{id}/delete", delete(events::hard_delete_event))
        .route("/events/{id}/audit", get(events::get_event_audit))
        // Registration form config (protected — organizer configures per-event form fields)
        .route(
            "/events/{id}/form-config",
            get(events::get_form_config).put(events::put_form_config),
        )
        .route("/audit/global", get(events::get_global_audit))
        // Admin deposit management (protected — organizer verifies slips, manages refunds)
        .route(
            "/deposit/thb/verify",
            post(deposit::verify_thb_slip_handler),
        )
        // Admit an attendee WITHOUT accepting their payment as cash: same ticket
        // QR as an approval, deposit reclassified `comp`, no refund owed
        // (`.issues/129` Gap 1). Before this, approving a slip was the only route
        // to a ticket AND the promise to refund ฿500, so an organizer who knew
        // somebody had not paid could only admit them and owe the money, or turn
        // them away. In the authed router because it is an organizer decision
        // about their own event's money.
        .route("/deposit/thb/comp", post(deposit::comp_thb_deposit_handler))
        // Super-admin email linking for one person (plan 025 §6.1 / §7.4,
        // `.issues/122`). Shares rolling credit across the emails, so each
        // change needs a reason and lands in the global audit log.
        .route(
            "/admin/person-emails/link",
            post(admin_person_emails::link_person_emails),
        )
        .route(
            "/admin/person-emails/unlink",
            post(admin_person_emails::unlink_person_email),
        )
        // Admin records a THB slip on behalf of an attendee who cannot upload
        // themselves (JWT expired, browser bug, slip sent via LINE/email).
        // Skips the VULN-012 email-match gate (admin-authed + audited instead).
        // Sibling of `/deposit/thb/upload` + `/deposit/thb/verify`.
        .route(
            "/deposit/thb/admin-upload",
            post(deposit::admin_upload_thb_slip_handler),
        )
        .route(
            "/deposit/thb/pending",
            get(deposit::pending_thb_slips_handler),
        )
        .route("/refund/queue", get(deposit::refund_queue_handler))
        .route("/refund/refunded", get(deposit::refunded_list_handler))
        // R2 financial docs (bank slip + refund receipt) — STAFF-only (moved here
        // from the identity-only router to close the slip IDOR).
        .route(
            "/storage/slips/{event_id}/{attendee_id}",
            get(crate::storage::serve_slip),
        )
        .route(
            "/storage/refunds/{event_id}/{attendee_id}",
            get(crate::storage::serve_refund),
        )
        .route(
            "/storage/credit-payouts/{org}/{owner}/{request}",
            get(crate::storage::serve_credit_payout),
        )
        // Held-as-credit list (admin) — sibling of refunded list, filters on
        // held_as_credit = true (Issue #061 Phase 2).
        .route("/refund/held", get(deposit::held_list_handler))
        // Who got in via rolling credit + Cash/Credit/Comp summary (GOAT view).
        .route("/deposit/credit-used", get(deposit::credit_used_handler))
        .route(
            "/refund/mark/{attendee_id}",
            post(deposit::mark_refund_handler),
        )
        // Admin marks a deposit as held-as-rolling-credit on behalf of an
        // attendee (attendee confirmed verbally but didn't tap the button).
        // Mirrors mark_refund_handler's shape + the attendee hold invariants.
        .route(
            "/refund/hold/{attendee_id}",
            post(deposit::admin_hold_deposit_handler),
        )
        // Admin applies an attendee's rolling credit to complete a registration
        // stuck at the deposit step (credit-holder who never uploaded a slip).
        .route(
            "/deposit/apply-credit/{attendee_id}",
            post(deposit::admin_apply_credit_handler),
        )
        // Total deposit-credit liability across all contacts — the organizer's
        // "Total credit held" header chip (Issue #061 Phase 2 option a2).
        // One D1 SUM/COUNT; degrades to zeros if D1 is unavailable.
        .route(
            "/deposit/credit-liability",
            get(deposit::credit_liability_handler),
        )
        // Phase 3 exit path — admin lists contacts with an open "credit refund
        // requested" flag (Issue #061 §D3). Backs the badge on the Held-as-Credit
        // tab. One D1 round-trip via the partial index from migration 0023.
        .route(
            "/deposit/credit-refund-requests",
            get(deposit::credit_refund_requests_handler),
        )
        // Phase 3 exit path — admin clears the flag after processing the payout
        // (Issue #061 §D3). Sets the flag to 0 + nulls the timestamp; a subsequent
        // attendee request starts a fresh timestamp.
        .route(
            "/deposit/clear-credit-refund-request",
            post(deposit::clear_credit_refund_request_handler),
        )
        // .issues/192 — the organizer pays held credit to the account from the
        // attendee's THB deposit without a request. Same guarded core as the
        // clear above; org-scoped; slip required.
        .route(
            "/deposit/credit-payout-candidates",
            get(deposit::credit_payout_candidates_handler),
        )
        .route(
            "/deposit/organizer-credit-payout",
            post(deposit::organizer_credit_payout_handler),
        )
        // Payouts already recorded (who, how much, by whom, slip); org-scoped.
        .route(
            "/deposit/credit-payouts",
            get(deposit::credit_payout_history_handler),
        )
        .route(
            "/refund/manual/{attendee_id}",
            post(deposit::mark_manual_refund_handler),
        )
        // Escrow management (protected — organizer initializes on-chain escrow)
        .route("/escrow/init", post(deposit::init_escrow_tx_handler))
        .route(
            "/escrow/confirm-init",
            post(deposit::confirm_escrow_init_handler),
        )
        .route(
            "/escrow/mark-checked-in",
            post(deposit::mark_checked_in_tx_handler),
        )
        .route(
            "/escrow/backfill-wallets",
            post(deposit::backfill_wallets_handler),
        )
        .route(
            "/escrow/deactivate-event",
            post(deposit::deactivate_event_tx_handler),
        )
        // Postpone / cancel an escrow event (.issues/199): build, then confirm from chain.
        .route(
            "/escrow/reschedule-event",
            post(deposit::reschedule_event_tx_handler),
        )
        .route(
            "/escrow/confirm-reschedule",
            post(deposit::confirm_reschedule_handler),
        )
        .route(
            "/escrow/cancel-event",
            post(deposit::cancel_event_tx_handler),
        )
        .route(
            "/escrow/confirm-cancel",
            post(deposit::confirm_cancel_handler),
        )
        .route("/escrow/close-event", post(deposit::close_event_tx_handler))
        .route(
            "/escrow/claim-forfeited",
            post(deposit::claim_forfeited_tx_handler),
        )
        // Cancellation workflow (admin — batch refunds + status)
        .route("/refund/batch-thb", post(deposit::batch_thb_refund_handler))
        .route(
            "/escrow/refund-queue",
            get(deposit::usdc_refund_queue_handler),
        )
        .route("/escrow/cancel-status", get(deposit::cancel_status_handler))
        .route("/escrow/health", get(deposit::escrow_health_handler))
        // Contacts management (protected — organizer manages master contacts)
        .route("/contacts", get(contacts::list_contacts_handler))
        .route("/contacts/events", get(contacts::list_events_tab_handler))
        .route("/contacts/stats", get(contacts::contacts_stats_handler))
        .route("/contacts/audience", get(contacts::audience_handler))
        .route(
            "/contacts/{email}/history",
            get(contacts::contact_history_handler),
        )
        .route("/contacts/sync", post(contacts::sync_contacts_handler))
        // Organization management (protected — super admin CRUD)
        .route("/orgs", get(orgs::list_orgs).post(orgs::create_org))
        .route(
            "/orgs/{id}",
            get(orgs::get_org)
                .put(orgs::update_org)
                .delete(orgs::delete_org),
        )
        // Community insights (protected — organizer dashboard)
        .route(
            "/community/insights",
            get(community::get_community_insights),
        )
        .route("/community/developers", get(community::list_developers))
        // On-chain event indexing (protected — manual sync + query)
        .route("/escrow/sync", post(escrow_index::escrow_sync_handler))
        .route(
            "/escrow/events/{event_id}",
            get(escrow_index::get_onchain_events_handler),
        )
        // Campaign management (protected — organizer CRUD)
        .route(
            "/campaigns",
            get(campaigns::list_campaigns).post(campaigns::create_campaign),
        )
        // Slug availability probe — must precede nothing in particular (axum
        // matches the literal `exists` segment ahead of a bare `{id}` route),
        // but is kept adjacent to the campaign CRUD block for legibility.
        .route("/campaigns/{id}/exists", get(campaigns::campaign_id_exists))
        .route(
            "/campaigns/{id}",
            get(campaigns::get_campaign)
                .put(campaigns::update_campaign)
                .delete(campaigns::delete_campaign),
        )
        .route(
            "/campaigns/{id}/status",
            patch(campaigns::update_campaign_status),
        )
        .route(
            "/campaigns/{id}/events",
            get(campaigns::list_campaign_events).put(campaigns::set_campaign_events),
        )
        .route(
            "/campaigns/{id}/progress",
            get(campaigns::list_campaign_progress),
        )
        .route("/campaigns/{id}/stats", get(campaigns::campaign_stats))
        // Merge the cache-no-store sub-router (live dashboard) so it inherits
        // require_auth from the outer layer while keeping its own no-store policy.
        .merge(protected_no_store)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::auth::require_auth,
        ));

    // Crawler and agent documents at the root (`crate::crawl`). The two that
    // list events share the 30 s edge cache with the API.
    let crawl_routes = Router::new()
        .route(crate::crawl::ROBOTS_PATH, get(crawl::robots))
        .route(
            crate::crawl::SITEMAP_PATH,
            get(crawl::sitemap).layer(middleware::from_fn_with_state(
                state.clone(),
                crate::middleware::edge_cache_layer,
            )),
        )
        .route(
            crate::crawl::LLMS_PATH,
            get(crawl::llms).layer(middleware::from_fn_with_state(
                state.clone(),
                crate::middleware::edge_cache_layer,
            )),
        );

    Router::new()
        .nest("/api", public.merge(attendee_authed).merge(protected))
        .merge(crawl_routes)
        .with_state(state)
}
