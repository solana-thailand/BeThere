//! The real full name a venue needs for entry (migration 0069). The Worker and
//! the registration form both call `normalize_legal_name`, so these cases are
//! what both sides accept.

use event_checkin_domain::models::attendee::{
    LEGAL_NAME_MAX_CHARS, LegalNameError, normalize_legal_name,
};

#[test]
fn accepts_thai_and_english_names_and_squeezes_spaces() {
    assert_eq!(
        normalize_legal_name("  สมชาย   ใจดี  ").as_deref(),
        Ok("สมชาย ใจดี")
    );
    assert_eq!(
        normalize_legal_name("Mary-Jane O'Neil").as_deref(),
        Ok("Mary-Jane O'Neil")
    );
    assert_eq!(
        normalize_legal_name("Nguyen\tVan  An").as_deref(),
        Ok("Nguyen Van An")
    );
    assert!(normalize_legal_name("John F Kennedy").is_ok());
}

#[test]
fn needs_a_first_name_and_a_surname() {
    assert_eq!(normalize_legal_name(""), Err(LegalNameError::Empty));
    assert_eq!(normalize_legal_name("   "), Err(LegalNameError::Empty));
    assert_eq!(
        normalize_legal_name("สมชาย"),
        Err(LegalNameError::NeedsFirstAndLast)
    );
    assert_eq!(
        normalize_legal_name("A B").map(|_| ()),
        Err(LegalNameError::NeedsFirstAndLast)
    );
}

#[test]
fn refuses_digits_emails_links_and_control_characters() {
    for raw in [
        "Somchai 2",
        "สมชาย ๒",
        "me@example.com Somchai",
        "Somchai https://x.y",
        "Somchai\u{0007} Jaidee",
        "<b>Somchai</b> Jaidee",
    ] {
        assert_eq!(
            normalize_legal_name(raw),
            Err(LegalNameError::InvalidCharacters),
            "{raw:?}"
        );
    }
}

#[test]
fn caps_the_length_at_the_migration_check() {
    let long = format!("{} {}", "ก".repeat(LEGAL_NAME_MAX_CHARS), "ข");
    assert_eq!(normalize_legal_name(&long), Err(LegalNameError::TooLong));
    let at_cap = format!("{} {}", "a".repeat(LEGAL_NAME_MAX_CHARS - 3), "bc");
    assert!(normalize_legal_name(&at_cap).is_ok());
}

#[test]
fn error_text_never_carries_a_url_scheme() {
    for e in [
        LegalNameError::Empty,
        LegalNameError::TooLong,
        LegalNameError::NeedsFirstAndLast,
        LegalNameError::InvalidCharacters,
    ] {
        assert!(!e.message().contains("://"), "{e:?}");
    }
}
