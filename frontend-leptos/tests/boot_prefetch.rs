//! The boot prefetch answers only the exact request it made, with the same
//! Authorization, while the page is still booting.

use event_checkin_frontend::api::boot_prefetch::{BootRequest, MAX_AGE_MS, auth_header, usable};

const URL: &str = "https://x.test/api/public/ticket/a1?event_id=e1";

fn boot(auth: &str) -> BootRequest<'_> {
    BootRequest {
        url: URL,
        auth,
        started_ms: 1_000.0,
    }
}

#[test]
fn same_url_and_auth_while_booting_is_used() {
    assert!(usable(&boot(""), URL, "", 2_000.0));
    assert!(usable(
        &boot("Bearer t"),
        URL,
        "Bearer t",
        1_000.0 + MAX_AGE_MS
    ));
}

#[test]
fn another_url_is_never_answered() {
    assert!(!usable(
        &boot(""),
        "https://x.test/api/public/ticket/a1?event_id=e2",
        "",
        2_000.0
    ));
    assert!(!usable(
        &boot(""),
        "https://x.test/api/auth/me",
        "",
        2_000.0
    ));
}

#[test]
fn a_different_sign_in_is_never_answered() {
    // Signed in after the boot request, or signed out: ask again.
    assert!(!usable(&boot(""), URL, "Bearer t", 2_000.0));
    assert!(!usable(&boot("Bearer t"), URL, "", 2_000.0));
    assert!(!usable(&boot("Bearer t"), URL, "Bearer u", 2_000.0));
}

#[test]
fn a_stale_prefetch_is_not_used() {
    assert!(!usable(&boot(""), URL, "", 1_000.0 + MAX_AGE_MS + 1.0));
}

#[test]
fn authorization_is_found_case_insensitively() {
    assert_eq!(auth_header(&[("authorization", "Bearer t")]), "Bearer t");
    assert_eq!(
        auth_header(&[("Accept", "x"), ("Authorization", "Bearer t")]),
        "Bearer t"
    );
    assert_eq!(auth_header(&[("Accept", "x")]), "");
}
