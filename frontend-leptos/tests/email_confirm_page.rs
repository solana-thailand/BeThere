//! Plan 054 frontend guards.
//!
//! - `/confirm-email` never confirms on load: mail scanners open links, and an
//!   automatic confirm would bind a wallet to a stranger's email. Only the
//!   button's click posts the token.
//! - The code box lets phones offer the code (`one-time-code`).
//! - The panel shows after registering only when the worker says a mail went.

const PAGE: &str = include_str!("../src/pages/site/confirm_email.rs");
const PANEL: &str = include_str!("../src/pages/email_confirm_panel.rs");
const FORM: &str = include_str!("../src/pages/public_event/registration_form.rs");
const LIB: &str = include_str!("../src/lib.rs");

#[test]
fn loading_the_page_only_reads_the_link() {
    let press = PAGE
        .find("let confirm = move |info: EmailLinkInfo|")
        .expect("the press handler moved; update this guard");
    let on_load = &PAGE[..press];
    assert!(on_load.contains("email_link_info("));
    assert!(!on_load.contains("email_link_confirm("));
    assert_eq!(PAGE.matches("email_link_confirm(").count(), 1);
    assert!(PAGE.contains("on:click=move |_| confirm(press.clone())"));
}

#[test]
fn the_route_exists_in_the_attendee_shell() {
    assert!(LIB.contains("path!(\"/confirm-email\") view=ConfirmEmailRoute"));
}

#[test]
fn the_code_box_is_a_one_time_code() {
    assert!(PANEL.contains("autocomplete=\"one-time-code\""));
    assert!(PANEL.contains("inputmode=\"numeric\""));
}

#[test]
fn a_verified_session_from_the_worker_is_kept() {
    let finish = PANEL
        .find("let finish = move |status: EmailConfirmStatus|")
        .expect("finish moved");
    assert!(PANEL[finish..finish + 300].contains("crate::auth::set_token(token)"));
}

#[test]
fn the_panel_follows_the_workers_word() {
    assert!(FORM.contains("data.confirmation_sent.then(|| data.email.clone())"));
    assert!(FORM.contains("email_confirm_panel::after_wallet_registration(confirm_email)"));
}

#[test]
fn error_text_drops_the_validation_tag() {
    use event_checkin_frontend::api::ApiError;
    let tagged = ApiError {
        message: "validation error: that code is not right".to_string(),
        status: 400,
    };
    assert_eq!(tagged.user_text(), "that code is not right");
    let plain = ApiError {
        message: "Fetch failed: offline".to_string(),
        status: 0,
    };
    assert_eq!(plain.user_text(), "Fetch failed: offline");
}

#[test]
fn the_panel_shows_plain_error_text() {
    assert!(!PANEL.contains("Some(e.message)"));
    assert!(PANEL.contains("e.user_text()"));
}
