//! Offline door: what the roster snapshot keeps, what it says about a scan,
//! and what happens to a queued check-in when the server answers again.

use event_checkin_frontend::api::{AttendeeListItem, CheckInStatus};
use event_checkin_frontend::pages::door_offline::{
    Queue, QueuedCheckIn, STALE_AFTER_MS, Snapshot, SyncOutcome, Verdict, should_fall_back,
    sync_outcome, verdict,
};

fn row(id: &str, name: &str) -> AttendeeListItem {
    AttendeeListItem {
        api_id: id.into(),
        name: name.into(),
        email: format!("{id}@example.com"),
        participation_type: "In-Person".into(),
        approval_status: CheckInStatus::Approved,
        ..Default::default()
    }
}

fn roster() -> Vec<AttendeeListItem> {
    let mut inside = row("in", "Ann Inside");
    inside.checked_in_at = Some("2026-12-13T07:00:00Z".into());
    let mut pending = row("pend", "Ann Pending");
    pending.approval_status = CheckInStatus::PendingApproval;
    let mut online = row("onl", "Ann Online");
    online.participation_type = "Online".into();
    let mut walk_in = row("walk", "Ann Walkin");
    walk_in.participation_type = "walkin".into();
    vec![row("ok", "Ann Outside"), inside, pending, online, walk_in]
}

fn queued(id: &str) -> QueuedCheckIn {
    QueuedCheckIn {
        event_id: "ev".into(),
        id: id.into(),
        name: "x".into(),
        at_ms: 1.0,
    }
}

#[test]
fn the_snapshot_keeps_no_contact_details() {
    let snap = Snapshot::from_roster("ev", 1000.0, &roster());
    let stored = serde_json::to_string(&snap).expect("json");
    assert!(
        !stored.contains('@'),
        "an email reached the phone's storage"
    );
    assert!(!stored.contains("example.com"));
    let back: Snapshot = serde_json::from_str(&stored).expect("round trip");
    assert_eq!(back, snap);
}

#[test]
fn each_row_gets_the_verdict_the_server_would_give() {
    let snap = Snapshot::from_roster("ev", 0.0, &roster());
    let q = Queue::default();
    let v = |id: &str| verdict(Some(&snap), &q, "ev", id);
    assert_eq!(
        v("ok"),
        Verdict::LetIn {
            name: "Ann Outside".into()
        }
    );
    assert_eq!(
        v("walk"),
        Verdict::LetIn {
            name: "Ann Walkin".into()
        }
    );
    assert_eq!(
        v("in"),
        Verdict::AlreadyIn {
            name: "Ann Inside".into()
        }
    );
    assert_eq!(
        v("pend"),
        Verdict::NotApproved {
            name: "Ann Pending".into()
        }
    );
    assert_eq!(
        v("onl"),
        Verdict::NotOnSite {
            name: "Ann Online".into()
        }
    );
    assert_eq!(v("stranger"), Verdict::Unknown);
}

#[test]
fn another_events_snapshot_or_none_knows_nobody() {
    let snap = Snapshot::from_roster("other", 0.0, &roster());
    let q = Queue::default();
    assert_eq!(verdict(Some(&snap), &q, "ev", "ok"), Verdict::Unknown);
    assert_eq!(verdict(None, &q, "ev", "ok"), Verdict::Unknown);
}

#[test]
fn the_same_ticket_is_not_let_in_twice_on_one_phone() {
    let snap = Snapshot::from_roster("ev", 0.0, &roster());
    let mut q = Queue::default();
    assert!(q.push(queued("ok")));
    assert!(!q.push(queued("ok")), "a second scan must not queue again");
    assert_eq!(q.len(), 1);
    assert_eq!(
        verdict(Some(&snap), &q, "ev", "ok"),
        Verdict::AlreadyQueued {
            name: "Ann Outside".into()
        }
    );
    // The same id in another event is another person's row.
    assert!(!q.contains("other", "ok"));
    q.remove("ev", "ok");
    assert!(q.is_empty());
}

#[test]
fn a_queued_check_in_is_dropped_kept_or_reported() {
    assert_eq!(sync_outcome(None), SyncOutcome::Done);
    // The server's own wording for a repeat (domain `CheckInError`).
    assert_eq!(
        sync_outcome(Some((400, "already checked in at 2026-12-13T07:00:00Z"))),
        SyncOutcome::Done
    );
    for status in [0, 401, 408, 429, 500, 503] {
        assert_eq!(
            sync_outcome(Some((status, "x"))),
            SyncOutcome::Retry,
            "{status}"
        );
    }
    for status in [400, 403, 404] {
        assert_eq!(
            sync_outcome(Some((status, "x"))),
            SyncOutcome::Refused,
            "{status}"
        );
    }
}

#[test]
fn only_an_unreachable_or_failing_server_triggers_the_fallback() {
    for status in [0, 408, 429, 500, 502] {
        assert!(should_fall_back(status), "{status}");
    }
    // These are answers. Offline data must not overrule them.
    for status in [400, 401, 403, 404] {
        assert!(!should_fall_back(status), "{status}");
    }
}

#[test]
fn search_and_staleness_work_from_the_snapshot_alone() {
    let snap = Snapshot::from_roster("ev", 1000.0, &roster());
    let names: Vec<&str> = snap.search("ann").iter().map(|r| r.name.as_str()).collect();
    // On-site rows only, people still outside first.
    assert_eq!(
        names,
        ["Ann Outside", "Ann Pending", "Ann Walkin", "Ann Inside"]
    );
    assert!(snap.search("a").is_empty());
    assert!(!snap.is_stale(1000.0 + STALE_AFTER_MS));
    assert!(snap.is_stale(1001.0 + STALE_AFTER_MS));
}
