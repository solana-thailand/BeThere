//! A failed door lookup names its reason (13 Dec 2026): before, an expired
//! session, a staff account without access and a server error all read
//! "No matching attendee found", like a fake ticket.

use event_checkin_frontend::api::{ApiError, LookupFailure};

fn err(status: u16, message: &str) -> ApiError {
    ApiError {
        message: message.to_string(),
        status,
    }
}

#[test]
fn each_status_names_its_reason() {
    assert_eq!(
        err(404, "Attendee not found").lookup_failure(),
        LookupFailure::NotFound
    );
    assert_eq!(
        err(401, "Session expired").lookup_failure(),
        LookupFailure::SignedOut
    );
    assert_eq!(
        err(403, "Access denied").lookup_failure(),
        LookupFailure::NoAccess
    );
    assert_eq!(
        err(500, "boom").lookup_failure(),
        LookupFailure::Server(500)
    );
    assert_eq!(err(503, "").lookup_failure(), LookupFailure::Server(503));
}

#[test]
fn no_response_is_offline_but_an_unreadable_reply_is_not() {
    assert_eq!(
        err(0, "Fetch failed: TypeError").lookup_failure(),
        LookupFailure::Offline
    );
    // A reply that could not be parsed is the server's problem, not the network.
    assert_eq!(
        err(0, "Failed to parse attendee: eof").lookup_failure(),
        LookupFailure::Server(0)
    );
}

#[test]
fn a_missing_record_keeps_its_404_through_the_cached_get() {
    // `cached_get` used to return status 0 for every non-2xx reply, so a
    // 404 and a 500 were indistinguishable to the scanner.
    let src = include_str!("../src/api/mod.rs");
    let body = src
        .split("pub(crate) async fn cached_get")
        .nth(1)
        .expect("cached_get exists");
    let body = &body[..body.find("\n}\n").expect("end of cached_get")];
    assert!(
        body.contains("status: response.status()"),
        "cached_get must pass the HTTP status through"
    );
}
