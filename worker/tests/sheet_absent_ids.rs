//! The Sheets fallback of an attendee lookup remembers which ids a tab did
//! not have (13 Dec 2026: every unknown scan re-read the whole Sheet).

use event_checkin_worker::sheet_absent_ids::{AbsentIds, TTL_MS};

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn nothing_known_means_read_the_sheet() {
    let memo = AbsentIds::new();
    assert!(!memo.known_absent("sheet", "Attendees", "a1", 1_000.0));
}

#[test]
fn an_id_missing_from_a_fresh_read_is_not_read_for_again() {
    let mut memo = AbsentIds::new();
    memo.record("sheet", "Attendees", ids(&["a1", "a2"]), 1_000.0);
    assert!(memo.known_absent("sheet", "Attendees", "zz", 2_000.0));
    // An id the tab has is always read: row data is never served from here.
    assert!(!memo.known_absent("sheet", "Attendees", "a1", 2_000.0));
}

#[test]
fn the_answer_expires_so_a_new_row_becomes_visible() {
    let mut memo = AbsentIds::new();
    memo.record("sheet", "Attendees", ids(&["a1"]), 1_000.0);
    assert!(memo.known_absent("sheet", "Attendees", "new", 1_000.0 + TTL_MS - 1.0));
    assert!(!memo.known_absent("sheet", "Attendees", "new", 1_000.0 + TTL_MS));
}

#[test]
fn a_later_read_replaces_the_set() {
    let mut memo = AbsentIds::new();
    memo.record("sheet", "Attendees", ids(&["a1"]), 1_000.0);
    memo.record("sheet", "Attendees", ids(&["a1", "new"]), 5_000.0);
    assert!(!memo.known_absent("sheet", "Attendees", "new", 6_000.0));
}

#[test]
fn tabs_and_sheets_do_not_answer_for_each_other() {
    let mut memo = AbsentIds::new();
    memo.record("sheet", "Attendees", ids(&["a1"]), 1_000.0);
    assert!(!memo.known_absent("sheet", "Other", "zz", 2_000.0));
    assert!(!memo.known_absent("sheet2", "Attendees", "zz", 2_000.0));
    // Joined keys must not collide: ("ab","c") vs ("a","bc").
    memo.record("ab", "c", ids(&[]), 1_000.0);
    assert!(!memo.known_absent("a", "bc", "zz", 2_000.0));
}

#[test]
fn only_the_one_fallback_reads_and_records() {
    let src = include_str!("../src/sheets/attendees.rs");
    let body = src
        .split("pub async fn get_attendee_by_id_from_sheets")
        .nth(1)
        .expect("the Sheets half exists");
    let body = &body[..body.find("\n}\n").expect("end of fn")];
    let check = body.find("known_absent").expect("memo consulted");
    let read = body.find("get_attendees_map").expect("sheet read");
    let record = body.find(".record(").expect("read recorded");
    assert!(
        check < read && read < record,
        "consult, then read, then record"
    );
    assert!(
        body[read..record].contains(".await?"),
        "a failed read must return before anything is recorded"
    );
}
