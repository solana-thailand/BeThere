//! Fixes from the outside-organizer rehearsal on staging (2026-12-04).
//!
//! 1. A wallet session that only typed its email reserved a PromptPay seat,
//!    then could not upload the slip (the upload matches the session email).
//!    Signup now refuses that seat up front, with a way forward.
//! 2. The public ticket showed which staff member scanned it ("by <email>").
//! 3. The online ticket promised "Claim Your Badge" on a badge-off event.
//!
//! Source guards: these paths need D1, KV and a JWT.

use std::{fs, path::Path};

fn source(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    let body = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{rel} is unreadable: {e} — was the module moved?"));
    body.lines()
        .map(|line| match line.find("//") {
            Some(idx) => &line[..idx],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn compact(code: &str) -> String {
    code.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn signup_refuses_an_unproven_wallet_on_a_promptpay_only_seat() {
    let code = compact(&source("src/handlers/register/signup.rs"));
    let guard = code
        .find("refused wallet-session PromptPay reservation")
        .expect("the wallet PromptPay refusal is gone");
    let capacity = code
        .find("enforce_capacity(&state, &config, &participation_type, kv)")
        .expect("enforce_capacity call moved");
    assert!(
        guard < capacity,
        "the refusal must run before a seat is counted"
    );
    let window = &code[guard.saturating_sub(600)..guard];
    for needle in [
        "is_wallet_session",
        "!credit_identity_ok",
        "config.deposit_amount_thb > 0",
        "config.deposit_amount_usdc == 0",
        "!is_online_participation(&participation_type)",
        "!deposit_waived",
    ] {
        assert!(
            window.contains(needle),
            "the refusal lost its condition `{needle}`"
        );
    }
}

#[test]
fn the_public_ticket_hides_who_scanned_it() {
    let code = source("src/handlers/attendee/read.rs");
    assert!(
        code.contains(
            "response.checked_in_by = public_checked_in_by(response.checked_in_by.take());"
        ),
        "get_public_ticket must strip the staff identity"
    );
    let compacted = compact(&code);
    assert!(
        compacted.contains(r#"by.filter(|value| value == "virtual")"#),
        "only the virtual marker may survive"
    );
}

#[test]
fn the_online_ticket_drops_the_claim_steps_when_badges_are_off() {
    let code = compact(&source(
        "../frontend-leptos/src/pages/ticket/online_view.rs",
    ));
    assert!(
        code.contains(".filter(|step| nft_badge_enabled || step.number <= 2)"),
        "badge-off online tickets must not show the virtual check-in and claim steps"
    );
    assert!(
        code.contains("ticket.timeline.event_ended_no_badge"),
        "the ended line must not promise a claim when badges are off"
    );
}
