//! The one `/api/auth/me` check the public pages share.
//!
//! Only an answer from the server decides who is signed in: a 200 with an
//! email is signed in, a 4xx is signed out. A network error, a 5xx or a body
//! that did not arrive whole is *not* an answer. On weak venue Wi-Fi (Klylo's
//! registration test, 2026-12-07) each page turned a failed fetch into
//! "signed out": the header said "sign in", the registration form asked a
//! signed-in user to sign in again, and Google answered "you're signing back
//! in" in a loop. Now the page stays on "checking sign-in" and retries.

use gloo_timers::future::TimeoutFuture;

use super::{ApiResponse, MeResponse, fetch};

/// Backoff between attempts, ms. Sums to about two minutes; after that the
/// caller keeps its "checking" state (a page with no network can do nothing
/// else anyway) and the task ends instead of outliving the page.
const RETRY_DELAYS_MS: [u32; 9] = [
    1_000, 2_000, 4_000, 8_000, 15_000, 15_000, 20_000, 25_000, 30_000,
];

pub(crate) enum SessionCheck {
    SignedIn(MeResponse),
    SignedOut,
    /// No answer from the server after every retry.
    Unreachable,
}

fn me_url() -> String {
    let origin = web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_else(|| "http://localhost:8787".to_string());
    format!("{origin}/api/auth/me")
}

/// One attempt. `None` means "no answer", so try again.
async fn ask_once(url: &str) -> Option<SessionCheck> {
    let resp = match fetch::get(url, &[]).await {
        Ok(resp) => resp,
        Err(e) => {
            log::warn!("[session] auth/me unreachable: {e}");
            return None;
        }
    };
    let status = resp.status();
    match status {
        200 => {
            let body = fetch::response_text(&resp).await.ok()?;
            let parsed: ApiResponse<MeResponse> = serde_json::from_str(&body).ok()?;
            match parsed.data {
                Some(me) if !me.email.is_empty() => Some(SessionCheck::SignedIn(me)),
                _ => Some(SessionCheck::SignedOut),
            }
        }
        400..=499 => Some(SessionCheck::SignedOut),
        _ => {
            log::warn!("[session] auth/me returned {status}; retrying");
            None
        }
    }
}

/// Who is signed in, retrying through network trouble (see the module doc).
pub(crate) async fn check_session() -> SessionCheck {
    let url = me_url();
    if let Some(answer) = ask_once(&url).await {
        return answer;
    }
    for delay in RETRY_DELAYS_MS {
        TimeoutFuture::new(delay).await;
        if let Some(answer) = ask_once(&url).await {
            return answer;
        }
    }
    SessionCheck::Unreachable
}
