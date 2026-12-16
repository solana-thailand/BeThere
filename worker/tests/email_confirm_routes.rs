//! Plan 054 source guards:
//! - the handlers that read `Claims` are in the authed router (in the public
//!   one they would 500, memory `worker-router-claims-wiring`);
//! - a GET never confirms: mail scanners open links, and an automatic confirm
//!   would bind a wallet to a stranger's email;
//! - registration sends the mail only for a wallet session with an unproven email;
//! - secrets are stored as hashes and never logged.

const ROUTES: &str = include_str!("../src/handlers/mod.rs");
const HANDLERS: &str = include_str!("../src/email_confirm/handlers.rs");
const FLOW: &str = include_str!("../src/email_confirm/flow.rs");
const STORE: &str = include_str!("../src/email_confirm/store.rs");
const SIGNUP: &str = include_str!("../src/handlers/register/signup.rs");

fn section<'a>(src: &'a str, start: &str, end: &str) -> &'a str {
    let a = src
        .find(start)
        .expect("router section moved; update this guard");
    let rest = &src[a..];
    let b = rest
        .find(end)
        .expect("router section end moved; update this guard");
    &rest[..b]
}

#[test]
fn claims_handlers_sit_in_the_authed_router() {
    let authed = section(ROUTES, "let attendee_authed = Router::new()", ";");
    for h in [
        "handlers::send)",
        "handlers::confirm_code)",
        "handlers::status)",
    ] {
        assert!(authed.contains(h), "{h} must be in attendee_authed");
    }
}

#[test]
fn the_public_link_route_has_no_claims() {
    for f in ["pub async fn link_info(", "pub async fn confirm_link("] {
        let at = HANDLERS.find(f).expect("handler moved");
        let sig_end = HANDLERS[at..].find(") ->").expect("signature");
        assert!(
            !HANDLERS[at..at + sig_end].contains("Claims"),
            "{f} is public; it must not take Claims"
        );
    }
}

#[test]
fn a_get_never_consumes_a_link() {
    let at = HANDLERS.find("pub async fn link_info(").unwrap();
    let end = HANDLERS[at..].find("pub struct ConfirmRequest").unwrap();
    let body = &HANDLERS[at..at + end];
    assert!(!body.contains("consume_link"));
    assert!(!body.contains("flow::finish"));
    let routes = section(ROUTES, "\"/public/email-confirm\"", ".route(");
    assert!(routes.contains("get(crate::email_confirm::handlers::link_info)"));
    assert!(routes.contains(".post(crate::email_confirm::handlers::confirm_link)"));
}

#[test]
fn registration_sends_only_for_an_unproven_wallet_email() {
    let at = SIGNUP
        .find("send_after_registration(")
        .expect("registration no longer sends the confirmation");
    let before: String = SIGNUP[at.saturating_sub(400)..at]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    assert!(before.contains("(is_wallet_session,credit_identity_ok,session_wallet.clone()"));
    assert!(before.contains("(true,false,Some(wallet))"));
}

#[test]
fn only_hashes_reach_d1() {
    let insert = section(STORE, "pub const INSERT_SQL", ";");
    assert!(insert.contains("link_hash") && insert.contains("code_hash"));
    assert!(!insert.contains("token,") && !insert.contains(" code,"));
    let send = section(FLOW, "pub async fn send(", "\n}\n");
    assert!(send.contains("link_hash: &link_hash") && send.contains("code_hash: &code_hash"));
}

#[test]
fn no_secret_or_raw_identity_is_logged() {
    for (name, src) in [("flow", FLOW), ("handlers", HANDLERS)] {
        for line in src.lines().filter(|l| l.contains("tracing::")) {
            for leak in [
                "%email", "%code", "%token", "%wallet", "?email", "?code", "?token",
            ] {
                assert!(!line.contains(leak), "{name}: {leak} in a log line: {line}");
            }
        }
    }
}

#[test]
fn a_verified_session_follows_only_a_fresh_proof() {
    // Minted in one helper, called from the code path (just consumed) and the
    // status path (a confirmation of this wallet in the last minutes).
    assert_eq!(HANDLERS.matches("create_verified_email_jwt(").count(), 1);
    assert_eq!(HANDLERS.matches("verified_session(&state").count(), 2);
    let code = section(HANDLERS, "pub async fn confirm_code(", "\n}\n");
    let consume = code
        .find("store::consume_code(")
        .expect("code path consumes");
    assert!(code.find("verified_session(&state").unwrap() > consume);
    let status = section(HANDLERS, "pub async fn status(", "\n}\n");
    assert!(status.contains("store::fresh_confirmation("));
    assert!(
        !status.contains("find_verified_email_by_wallet"),
        "a stored link is not a fresh proof"
    );
}
