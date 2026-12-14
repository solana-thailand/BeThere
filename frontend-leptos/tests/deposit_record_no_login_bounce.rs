//! Recording the deposit signature never bounces the page to /login
//! (.issues/199): it runs after the USDC has moved, and a 401 there used to
//! drop the attendee back to step 1 with the deposit on chain but unrecorded.

use std::path::PathBuf;

fn source(rel: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

fn record_fn(src: &str) -> &str {
    let start = src
        .find("pub async fn record_deposit_tx(")
        .expect("record_deposit_tx exists");
    let rest = &src[start..];
    let end = rest[1..].find("\npub ").map_or(rest.len(), |i| i + 1);
    &rest[..end]
}

#[test]
fn recording_the_signature_skips_the_redirecting_helpers() {
    let src = source("src/api/deposit.rs");
    let body = record_fn(&src);
    for helper in [
        "api_post_json",
        "api_json_with_body",
        "redirect_to_login_expired",
    ] {
        assert!(
            !body.contains(helper),
            "record_deposit_tx must not use {helper}"
        );
    }
    assert!(body.contains("fetch::post("));
}

#[test]
fn a_failed_record_is_logged_and_the_flow_continues() {
    let src = source("src/pages/deposit/handlers/send.rs");
    assert!(src.contains("[deposit] record signature failed"));
    assert!(!src.contains("let _ = api::record_deposit_tx"));
}
