//! A dropped `/api` GET must not reach the page as a raw browser error.
//! On iOS Safari the service worker's network-only branch surfaced one lost
//! packet as "FetchEvent.respondWith received an error: TypeError: Load
//! failed" on the ticket page (2026-12-15). The SW now retries once, and the
//! ticket page shows a plain "no connection" view with a retry button.

const SW: &str = include_str!("../sw.js");
const TICKET_PAGE: &str = include_str!("../src/pages/ticket/page.rs");
const TICKET_EN: &str = include_str!("../locales/en/ticket.json");
const TICKET_TH: &str = include_str!("../locales/th/ticket.json");

fn network_only_body() -> &'static str {
    let start = SW
        .find("function networkOnly(req) {")
        .expect("networkOnly must exist");
    let rest = &SW[start..];
    let end = rest.find("\n}\n").expect("end of networkOnly");
    &rest[..end]
}

#[test]
fn network_only_retries_exactly_once_on_a_rejected_fetch() {
    let body = network_only_body();
    assert!(
        body.contains(".catch(function (err) {"),
        "retry must hang off a rejection"
    );
    assert_eq!(
        body.matches("fetch(req, { cache: \"no-store\" })").count(),
        2,
        "one first try plus one retry, never more"
    );
}

#[test]
fn network_only_never_retries_an_aborted_request() {
    let body = network_only_body();
    assert!(body.contains("if (req.signal && req.signal.aborted) throw err;"));
}

#[test]
fn network_only_still_never_touches_the_cache() {
    let body = network_only_body();
    assert!(
        !body.contains("caches."),
        "API answers must never be cached or served from cache"
    );
}

#[test]
fn ticket_page_maps_network_errors_to_the_offline_view() {
    assert!(TICKET_PAGE.contains("match e.is_network() {"));
    assert!(TICKET_PAGE.contains("true => TicketError::Offline,"));
    assert!(TICKET_PAGE.contains("ticket_error(&e, TicketError::Load)"));
    assert!(TICKET_PAGE.contains("ticket_error(&e, TicketError::Refresh)"));
    assert!(TICKET_PAGE.contains("TicketState::Error(TicketError::Offline) => view!"));
}

#[test]
fn offline_copy_exists_in_both_languages() {
    for locale in [TICKET_EN, TICKET_TH] {
        let json: serde_json::Value = serde_json::from_str(locale).expect("valid ticket.json");
        let body = json["offline_body"].as_str().expect("offline_body");
        assert!(!body.is_empty());
        assert!(
            !body.contains("{{"),
            "the offline copy takes no raw error text"
        );
    }
}
