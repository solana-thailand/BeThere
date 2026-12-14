//! Guard: the deposit-signature webhook accepts a browser session cookie.
//!
//! The frontend posts the wallet's deposit signature to
//! `/api/deposit/usdc/webhook` after the USDC has moved. The handler read only
//! the `Authorization` header, so a browser signed in by cookie got a 401:
//! the deposit stayed on chain but unrecorded, and the page bounced to /login
//! (.issues/199, staging rehearsal 2026-12-14). It must take the JWT the same
//! way the auth middleware does, through `extract_token_from_headers`.

const WEBHOOK: &str = include_str!("../src/handlers/deposit/usdc/handlers/webhook.rs");

#[test]
fn the_webhook_reads_the_jwt_through_the_shared_helper() {
    assert!(
        WEBHOOK.contains("crate::auth::extract_token_from_headers(&headers)"),
        "the webhook must read the JWT from the header OR the session cookie"
    );
}

#[test]
fn the_webhook_does_not_parse_the_bearer_header_by_hand() {
    assert!(
        !WEBHOOK.contains("strip_prefix(\"Bearer \")"),
        "a hand-rolled Bearer parse ignores the session cookie"
    );
}
