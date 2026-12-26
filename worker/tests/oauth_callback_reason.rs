//! The sign-in callback tells the login page *why* it failed, as one word in
//! `/login?error=auth_failed&reason=…`, and the page words it per reason in
//! English and Thai. Before this the page showed "Authentication failed.
//! Please try again. ()" with nothing in the brackets, and prod kept no log,
//! so a real failure (2026-12-15, Google `invalid_grant`) could not be read.

use event_checkin_worker::CallbackFailure;

const ALL: [CallbackFailure; 3] = [
    CallbackFailure::CodeUsed,
    CallbackFailure::UnverifiedEmail,
    CallbackFailure::GoogleError,
];

fn read(rel: &str) -> String {
    std::fs::read_to_string(format!("{}/{rel}", env!("CARGO_MANIFEST_DIR"))).expect(rel)
}

#[test]
fn googles_invalid_grant_is_a_used_or_expired_code() {
    // The error text `http::post_form` produced on prod, minus nothing: the
    // classifier must recognise it as it is logged.
    let logged = "HTTP 400 from https://oauth2.googleapis.com/token: {\n  \"error\": \"invalid_grant\",\n  \"error_description\": \"Bad Request\"\n}";
    assert_eq!(
        CallbackFailure::from_exchange_error(logged),
        CallbackFailure::CodeUsed
    );
    assert_eq!(
        CallbackFailure::from_exchange_error(
            "HTTP 503 from https://oauth2.googleapis.com/token: unavailable"
        ),
        CallbackFailure::GoogleError
    );
    assert_eq!(
        CallbackFailure::from_exchange_error("fetch failed: network"),
        CallbackFailure::GoogleError
    );
}

/// The word goes into a URL and onto the page: short, URL-safe, nothing the
/// error redactor would rewrite (`://`), and every one has a message.
#[test]
fn every_reason_is_url_safe_and_worded_on_the_login_page() {
    let page = read("../frontend-leptos/src/auth.rs");
    let en = read("../frontend-leptos/locales/en/login.json");
    let th = read("../frontend-leptos/locales/th/login.json");
    for reason in ALL {
        let word = reason.as_str();
        assert!(
            word.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "{word}"
        );
        assert!(
            page.contains(&format!("\"{word}\" =>")),
            "login page has no wording for {word}"
        );
    }
    for key in [
        "err_code_used",
        "err_unverified_email",
        "err_google",
        "err_auth_failed",
    ] {
        assert!(
            en.contains(&format!("\"{key}\"")),
            "en/login.json lacks {key}"
        );
        assert!(
            th.contains(&format!("\"{key}\"")),
            "th/login.json lacks {key}"
        );
    }
}

/// The detail (Google's answer) goes to the log only, never into the URL, and
/// the empty-brackets message is gone.
#[test]
fn the_callback_redirect_carries_a_reason_not_the_detail() {
    let handler = read("src/handlers/auth.rs");
    assert!(handler.contains("/login?error=auth_failed&reason={}"));
    assert!(!handler.contains("error=auth_failed&message"));
    assert!(
        handler.contains("%code_fingerprint"),
        "duplicate loads must be visible in the log"
    );
    assert!(
        !handler.contains("code = %code"),
        "the code itself must never be logged"
    );
    let page = read("../frontend-leptos/src/auth.rs");
    assert!(!page.contains("Please try again. ({msg})"));
}
