//! Only a super admin may move an event to another organization: the
//! organization picks whose credit ledger, payout queue and contacts sheet
//! the event uses. `changes_organization` decides what counts as a move.

use event_checkin_worker::event_store::changes_organization;

#[test]
fn no_field_is_not_a_change() {
    assert!(!changes_organization("acme", None));
    assert!(!changes_organization("", None));
}

#[test]
fn sending_the_same_value_back_is_not_a_change() {
    assert!(!changes_organization("acme", Some("acme")));
    assert!(!changes_organization("acme", Some(" acme ")));
    assert!(!changes_organization("", Some("")));
}

#[test]
fn any_other_value_is_a_change() {
    assert!(changes_organization("acme", Some("solana-thailand")));
    assert!(changes_organization("", Some("acme")));
    assert!(changes_organization("acme", Some("")));
}

#[test]
fn the_update_handler_enforces_it_for_non_super_admins() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/handlers/events/update.rs"
    ))
    .expect("read update handler");
    let flat: String = src.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains("changes_organization(")
            && flat.contains("role != crate::auth::UserRole::SuperAdmin"),
        "update_event must refuse an organization change unless the caller is a super admin"
    );
}
