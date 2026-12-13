//! "This is not the real system" banner on staging and local servers.
//!
//! On 12 Dec 2026 staff scanned production tickets with the staging scanner
//! and nothing on screen said which system it was. Every non-production page
//! now carries a striped strip at the top and a `[STAGING]` tab title. The
//! decision is made from the page's own host (`DeployEnv::from_host`), so a
//! production page can never show it: an unknown host counts as production.

use event_checkin_domain::deploy_env::DeployEnv;
use leptos::prelude::*;
use leptos_meta::Title;

/// The deployment this page is being served from.
pub fn current_env() -> DeployEnv {
    web_sys::window()
        .and_then(|w| w.location().host().ok())
        .map_or(DeployEnv::Production, |host| DeployEnv::from_host(&host))
}

/// The host this page is being served from (`""` when there is no window).
pub fn current_host() -> String {
    web_sys::window()
        .and_then(|w| w.location().host().ok())
        .unwrap_or_default()
}

#[component]
pub fn EnvBanner() -> impl IntoView {
    let env = current_env();
    if !env.shows_banner() {
        return ().into_any();
    }
    let label = env.label();
    let formatter = move |title: String| format!("[{label}] {title}");
    view! {
        <Title formatter=formatter />
        <div class="env-banner" role="status" data-env=label>
            <strong>{label}</strong>
            " · test system, not the real event · ระบบทดสอบ ไม่ใช่งานจริง"
        </div>
    }
    .into_any()
}
