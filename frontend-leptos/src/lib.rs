#![forbid(unsafe_code)]

pub mod api;
pub mod auth;
pub mod bot_check;
pub mod components;
pub mod env_banner;
pub mod icons;
pub mod locale;
pub mod pages;
pub mod privacy_notice;
pub mod skeleton;
pub mod staff_routes;
pub mod utils;
pub mod wallet;
pub mod wallet_error;
pub mod wallet_signin;

use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

// `crate::i18n`: the EN/TH catalog, generated from `locales/` at compile time.
//
// Deprecated upstream in favour of a `build.rs` with `leptos_i18n_build`, which
// always pulls ICU datagen networking (ureq/rustls/webpki-roots) under ISC and
// CDLA-Permissive-2.0 licences that `deny.toml` rejects. Moving over needs an
// owner decision on those exceptions (.plans/037 §2).
#[allow(deprecated)]
mod i18n_catalog {
    leptos_i18n::load_locales!();
}
pub use i18n_catalog::i18n;

use crate::icons::{Icon, IconName};

/// Build marker exposed to JS and logged to the console once at app boot.
///
/// Deliberately declared as a wasm-bindgen `inline_js` import rather than a
/// plain Rust const. Two purposes:
/// 1. **Diagnostics** — confirms *which* frontend bundle is actually live in a
///    given browser, invaluable when chasing stale-cache / CDN issues.
/// 2. **Cache-bust that reaches the JS glue** — Cloudflare Workers Assets
///    dedupes by *content* hash of each file. The wasm-bindgen JS glue
///    (`event-checkin-frontend-<hash>.js`) changes ONLY when the bindgen
///    interface (an import/export) changes — bumping a plain Rust const changes
///    the WASM but leaves the glue byte-identical, so a poisoned glue object on
///    the CDN keeps being served. Declaring the tag as an `inline_js` import
///    adds a binding to the glue, so bumping `BUILD_TAG` below yields a NEW glue
///    content hash that was never uploaded (and so never poisoned). See the
///    2026-07-26 octet-stream incident.
#[wasm_bindgen::prelude::wasm_bindgen(
    inline_js = "export function __bethere_build_tag() { return '2026-07-26-1'; }"
)]
extern "C" {
    fn __bethere_build_tag() -> String;
}
use crate::pages::login::Login;
use crate::staff_routes::{
    Adventure, BadgePairRoute, Claim, ConfirmEmailRoute, CourseRoute, DataPrivacy, Deposit,
    DevDashboard, DevProfile, DiscoverRedirect, EventRecap, EventsRoute, Faq, Feedback, HomeRoute,
    NfcCheckin, OrganizersRoute, PastEvents, PostEventRegister, Privacy, ProtectedAdmin,
    ProtectedEventSummary, ProtectedLiveDashboard, ProtectedPrPack, ProtectedScanner, PublicEvent,
    RecordRoute, SandboxRoute, ShowedRoute, SponsorsRoute, Ticket, UnsubscribeRoute,
};

/// Main application component.
///
/// Sets up the Leptos router with routes:
/// - `/` — Landing page (public marketing page)
/// - `/login` — Login page (Google OAuth sign-in)
/// - `/claim/:token` — NFT claim page for attendees
/// - `/staff` — Staff scanner page (QR code scanning + manual check-in)
/// - `/admin` — Admin dashboard (stats, attendee list, QR generation)
///
/// Staff routes (`/staff`, `/admin`, …) come from `staff_routes`: the real
/// pages behind `ProtectedRoute` in the staff build, a hand-off to the staff
/// shell in the attendee build (.issues/169). Every other route except
/// `/login` is the mirror: a hand-off to the attendee shell in the staff build.
/// Drop what `index.html` shows before the app: the static summary for
/// fetches without JavaScript (`#boot-summary`) and the loading splash
/// (`#boot-splash`), so neither sits above the app.
pub fn remove_boot_summary() {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    for id in ["boot-summary", "boot-splash"] {
        if let Some(el) = doc.get_element_by_id(id) {
            el.remove();
        }
    }
}

#[component]
pub fn App() -> impl IntoView {
    staff_routes::record_boot_path();

    // Register Mobile Wallet Adapter once at app boot.
    // No-op on non-Android platforms. After registration, MWA wallets
    // (Phantom, Solflare, Seed Vault) appear in the Wallet Standard registry
    // and are picked up by existing deposit/claim/escrow wallet detection.
    // See `.plans/011_solana_mobile_demo_day.md`.
    wallet::init_mobile_wallet_adapter();

    // Log the live build tag to the console (side effect — never optimized out;
    // the __bethere_build_tag import also forces a fresh JS-glue content hash).
    leptos::logging::log!("[bethere] frontend build {}", __bethere_build_tag());

    // Seed the Solana network cache once. Without this, get_cluster() stayed on
    // its "devnet" fallback on every page except the dev dashboard, so the
    // SEC-014 wallet guard and explorer links would ignore a mainnet cutover.
    leptos::task::spawn_local(async {
        utils::fetch_cluster().await;
    });

    view! {
        <i18n::I18nContextProvider>
        <locale::RestoreSavedLocale />
        <Router>
            <Title text="BeThere — Event Check-In" />
            <env_banner::EnvBanner />
            <locale::AttendeeLanguageSwitch />
            <main>
                <Routes fallback=|| {
                    view! {
                        <div class="center-page">
                            <div class="container layout-col-center">
                                <div class="logo"><Icon icon=IconName::Search class="icon-xl" /></div>
                                <h1>"Page Not Found"</h1>
                                <p class="subtitle">"The page you're looking for doesn't exist."</p>
                                <a href="/" class="btn btn-primary">"Go Home"</a>
                            </div>
                        </div>
                    }
                }>
                    <Route path=path!("/") view=HomeRoute />
                    <Route path=path!("/login") view=Login />
                    <Route path=path!("/claim/:token") view=Claim />
                    <Route path=path!("/deposit/:attendee_id") view=Deposit />
                    <Route path=path!("/ticket/:attendee_id") view=Ticket />
                    <Route path=path!("/e/:slug") view=PublicEvent />
                    // Public past-events feed + recap pages (Plan 008 — Phase 2).
                    // `/past-events` lists completed events with a published recap;
                    // `/events/:slug/recap` renders one published recap.
                    <Route path=path!("/past-events") view=PastEvents />
                    <Route path=path!("/events/:slug/recap") view=EventRecap />
                    // Post-event lead-capture form (Plan 008 — Phase 3).
                    // JWT-gated inside the component (redirects to /login if no
                    // session) — same self-gate pattern as the dev-profile page.
                    <Route path=path!("/events/:slug/post-event-register") view=PostEventRegister />
                    // One page, every event the person attended (.issues/091).
                    <Route path=path!("/feedback") view=Feedback />
                    // What is on, and what I am part of (.issues/096). Release 4
                    // moves it to /events; /discover redirects (.plans/045 R4.0).
                    <Route path=path!("/events") view=EventsRoute />
                    // A past series as a course (.plans/045 R4.4).
                    <Route path=path!("/events/:series") view=CourseRoute />
                    <Route path=path!("/discover") view=DiscoverRedirect />
                    // Your record (Super GOAT SG1): own door history, signed in.
                    <Route path=path!("/me/record") view=RecordRoute />
                    <Route path=path!("/badge/pair/:code") view=BadgePairRoute />
                    // A shared "I showed up" link (Super GOAT SG4), public.
                    <Route path=path!("/showed/:showed") view=ShowedRoute />
                    <Route path=path!("/organizers") view=OrganizersRoute />
                    <Route path=path!("/sponsors") view=SponsorsRoute />
                    <Route path=path!("/privacy") view=Privacy />
                    <Route path=path!("/faq") view=Faq />
                    <Route path=path!("/data-privacy") view=DataPrivacy />
                    // Devnet sandbox, no login (.plans/042 0.4).
                    <Route path=path!("/sandbox") view=SandboxRoute />
                    // One-click unsubscribe from the event announcements (.plans/045 R4.12).
                    <Route path=path!("/unsubscribe/:token") view=UnsubscribeRoute />
                    // The Confirm button in the plan 054 mail; a press confirms, never the load.
                    <Route path=path!("/confirm-email") view=ConfirmEmailRoute />
                    <Route path=path!("/adventure") view=Adventure />
                    <Route path=path!("/dashboard") view=DevDashboard />
                    <Route path=path!("/profile") view=DevProfile />
                    <Route path=path!("/checkin/nfc") view=NfcCheckin />
                    <Route path=path!("/staff") view=ProtectedScanner />
                    <Route path=path!("/admin") view=ProtectedAdmin />
                    <Route path=path!("/dashboard/live") view=ProtectedLiveDashboard />
                    <Route path=path!("/events/:id/summary") view=ProtectedEventSummary />
                    <Route path=path!("/events/:id/pr-pack") view=ProtectedPrPack />
                </Routes>
            </main>
            // After <main>, so it is painted last and never sits between the
            // language bar and the page (.plans/038 P2-d).
            <privacy_notice::AttendeePrivacyNotice />
        </Router>
        </i18n::I18nContextProvider>
    }
}
