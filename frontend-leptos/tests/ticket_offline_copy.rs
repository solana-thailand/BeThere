//! The offline ticket copy: when a failed load may show it, when it expires,
//! and which copies are dropped to make room.

use event_checkin_frontend::pages::ticket::offline_copy::{
    KEEP_AFTER_END_MS, MAX_SAVED, expired, key, keys_to_drop, may_use_saved,
};

#[test]
fn only_network_and_server_failures_use_the_saved_copy() {
    assert!(may_use_saved(0), "no network / unreadable body");
    assert!(may_use_saved(502));
    assert!(may_use_saved(503));
    // A real answer about the ticket: a cancelled one must not reappear.
    assert!(!may_use_saved(404));
    assert!(!may_use_saved(400));
    assert!(!may_use_saved(403));
}

#[test]
fn copy_expires_two_days_after_the_event_ends() {
    let end = 1_000_000_000_000_i64;
    assert!(!expired(end, end as f64));
    assert!(!expired(end, end as f64 + KEEP_AFTER_END_MS));
    assert!(expired(end, end as f64 + KEEP_AFTER_END_MS + 1.0));
    // No end time: kept until pushed out.
    assert!(!expired(0, 9e15));
}

#[test]
fn keys_are_per_ticket_and_event() {
    assert_ne!(key("a1", Some("e1")), key("a1", Some("e2")));
    assert_ne!(key("a1", Some("e1")), key("a2", Some("e1")));
    assert_eq!(key("a1", None), key("a1", Some("")));
}

#[test]
fn expired_copies_go_first_and_the_oldest_make_room() {
    let now = 2_000_000_000_000.0;
    let live_end = now as i64 + 1;
    let mut entries: Vec<(String, f64, i64)> = (0..MAX_SAVED)
        .map(|i| (format!("k{i}"), i as f64, live_end))
        .collect();
    // Full: saving a new key drops exactly the oldest one.
    assert_eq!(keys_to_drop(&entries, "new", now), vec!["k0".to_string()]);
    // Re-saving a key already there needs no room.
    assert!(keys_to_drop(&entries, "k3", now).is_empty());
    // An expired copy is dropped, and that alone makes room.
    entries[5].2 = 1;
    assert_eq!(keys_to_drop(&entries, "new", now), vec!["k5".to_string()]);
    // The key being saved is never dropped, even if expired.
    assert!(!keys_to_drop(&entries, "k5", now).contains(&"k5".to_string()));
}
