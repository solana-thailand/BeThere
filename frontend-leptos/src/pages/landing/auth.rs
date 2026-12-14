//! Landing-page auth state (same pattern as public_event.rs).

/// Tracks whether the user is signed in on the landing page.
#[derive(Clone, Debug)]
pub enum AuthState {
    Checking,
    SignedIn(String),
    NotSignedIn,
}

/// Navigates to the unified login page (/login) for Google or Solana Wallet
/// authentication, with `next` = the page the visitor is on.
///
/// Without `next` the header's "Sign in" always ended on the home page, so an
/// attendee who signed in from an event page had to find the event again
/// (Klylo registration test, 2026-12-07). On an event page the form is the
/// point, so `next` also carries `#reserve`.
pub fn trigger_landing_oauth() {
    let window = web_sys::window().expect("no window");
    let location = window.location();
    let path = location.pathname().unwrap_or_default();
    let search = location.search().unwrap_or_default();
    let hash = match (location.hash().unwrap_or_default(), path.starts_with("/e/")) {
        (h, _) if !h.is_empty() => h,
        (_, true) => "#reserve".to_string(),
        (_, false) => String::new(),
    };
    let target = match path.as_str() {
        "" | "/" => "/login".to_string(),
        p if p.starts_with("/login") => "/login".to_string(),
        _ => format!(
            "/login?next={}",
            urlencoding::encode(&format!("{path}{search}{hash}"))
        ),
    };
    let _ = location.set_href(&target);
}

/// Sign out: clear cookie + reload.
pub fn trigger_landing_signout() {
    leptos::task::spawn_local(async move {
        let _ = crate::api::fetch::post("/api/auth/logout", &[], None).await;
        let window = web_sys::window().expect("no window");
        let _ = window.location().reload();
    });
}
