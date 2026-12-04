//! Real full names for venue entry (migration 0069).
//!
//! Source guards: these paths need D1, KV and a JWT. They pin the rules that
//! keep a personal-data feature safe:
//! 1. registration checks the name before it writes anything;
//! 2. only organizers download the list, door staff get 403;
//! 3. the public ticket carries a "needed" flag, never the name;
//! 4. deleting an event deletes its names;
//! 5. the self-service write sits behind a signed-in session.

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
fn signup_checks_the_name_before_any_write() {
    let code = compact(&source("src/handlers/register/signup.rs"));
    let check = code
        .find("venue_names::legal_name_for_signup(")
        .expect("signup no longer checks the venue name");
    let write = code
        .find("crate::db::attendees::upsert_attendee(")
        .expect("upsert_attendee call moved");
    assert!(
        check < write,
        "the name check must run before the attendee row is written"
    );
    assert!(
        code.contains("venue_names::store_after_signup("),
        "signup no longer stores the venue name"
    );
}

#[test]
fn only_organizers_download_the_venue_list() {
    let code = compact(&source("src/handlers/venue_names.rs"));
    let export = &code[code
        .find("pub async fn venue_names_export(")
        .expect("venue_names_export moved")..];
    assert!(
        export.contains("resolve_event_for_organizer("),
        "the venue list must use the organizer gate (door staff get 403)"
    );
    assert!(
        !export.contains("resolve_event_with_access("),
        "resolve_event_with_access lets door staff through"
    );
    assert!(
        export.contains("AuditAction::VenueNamesExported"),
        "exporting personal data must be audited"
    );
}

#[test]
fn the_public_ticket_carries_a_flag_not_the_name() {
    let code = compact(&source("src/handlers/attendee/read.rs"));
    assert!(code.contains("\"legal_name_needed\": legal_name_needed"));
    assert!(code.contains("attendee_legal_names::has_name("));
    assert!(
        !code.contains("venue_roster(") && !code.contains("\"legal_name\""),
        "the public ticket must not read or return the name itself"
    );
}

#[test]
fn deleting_an_event_deletes_its_names() {
    let sql = source("src/db/sql/event_purge.sql");
    assert!(sql.contains("DELETE FROM attendee_legal_names WHERE event_id = ?1"));
}

#[test]
fn the_self_service_write_needs_a_session() {
    let code = compact(&source("src/handlers/mod.rs"));
    let authed = code
        .find("let attendee_authed = Router::new()")
        .expect("attendee_authed router moved");
    let next = code
        .find("let protected_no_store = Router::new()")
        .expect("protected_no_store router moved");
    let route = code
        .find("post(venue_names::set_my_legal_name)")
        .expect("legal-name route is gone");
    assert!(
        authed < route && route < next,
        "the legal-name write must sit in the attendee_authed router"
    );
}
