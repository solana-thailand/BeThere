//! The on-chain mark (escrow `mark_checked_in`) must be reachable from the
//! "Already Checked In" screen, not only from "Checked In!" right after a
//! scan. Otherwise a skipped signature, or someone let in offline, can never
//! be marked, and their deposit can only come back through a self-refund in
//! the short window after the event (door guide, 16 Dec 2026).

const PAGE: &str = include_str!("../src/pages/scanner/page.rs");
const VIEWS: &str = include_str!("../src/pages/scanner/views.rs");
const LOGIC: &str = include_str!("../src/pages/scanner/logic.rs");

fn arm<'a>(src: &'a str, start: &str, next: &str) -> &'a str {
    let at = src.find(start).expect("state arm moved; update this guard");
    let rest = &src[at..];
    let end = rest[start.len()..]
        .find(next)
        .map(|i| i + start.len())
        .expect("next arm moved; update this guard");
    &rest[..end]
}

#[test]
fn already_checked_in_screen_offers_the_on_chain_mark() {
    let already = arm(
        VIEWS,
        "CheckInState::AlreadyCheckedIn(data) =>",
        "CheckInState::NotApproved(",
    );
    assert!(already.contains("on:click=on_escrow_check_in"));
    assert!(already.contains("if escrow_enabled"));
}

#[test]
fn success_screen_still_offers_it() {
    let success = arm(
        VIEWS,
        "CheckInState::Success(result) =>",
        "CheckInState::Error =>",
    );
    assert!(success.contains("on:click=on_escrow_check_in"));
}

#[test]
fn handler_accepts_both_states() {
    let at = PAGE
        .find("let handle_escrow_check_in")
        .expect("handler moved; update this guard");
    let body = &PAGE[at..at + 900.min(PAGE.len() - at)];
    assert!(body.contains("CheckInState::Success(data)"));
    assert!(body.contains("CheckInState::AlreadyCheckedIn(data)"));
    assert!(body.contains("check_in_data_from_attendee("));
}

#[test]
fn the_attendee_id_comes_from_the_looked_up_record() {
    let at = LOGIC
        .find("fn check_in_data_from_attendee")
        .expect("helper moved; update this guard");
    assert!(LOGIC[at..].contains("api_id: a.api_id.clone()"));
}
