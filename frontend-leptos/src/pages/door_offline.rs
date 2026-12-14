//! The door keeps working when the connection does not.
//!
//! Venue Wi-Fi drops, and on the free plan a busy Worker can stall. Either
//! way the scanner used to stop: no lookup, no check-in, back to paper. This
//! module is the pure half of the fallback:
//!
//! - a **snapshot** of the roster, taken while online, small enough to keep on
//!   the phone (ids, names and three flags; no email, no phone number);
//! - a **verdict** on a scanned id from that snapshot alone;
//! - a **queue** of check-ins made offline, and what to do with each when the
//!   server answers again.
//!
//! What it cannot know: a check-in made on another phone after the snapshot.
//! Two offline phones can both let the same ticket in. The card says the
//! snapshot's time so staff can judge.

use serde::{Deserialize, Serialize};

use crate::api::{AttendeeListItem, CheckInStatus};
use crate::pages::close_out::logic::{came, name_key};
use crate::pages::door_search::{MAX_MATCHES, MIN_QUERY_CHARS};
use crate::utils;

/// A snapshot older than this is still used (it is all there is) but flagged.
pub const STALE_AFTER_MS: f64 = 15.0 * 60.0 * 1000.0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRow {
    pub id: String,
    pub name: String,
    pub approved: bool,
    /// On the on-site roster: registered in-person, or a walk-in.
    pub on_site: bool,
    pub checked_in: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub event_id: String,
    pub taken_at_ms: f64,
    pub rows: Vec<SnapshotRow>,
}

impl Snapshot {
    pub fn from_roster(event_id: &str, now_ms: f64, roster: &[AttendeeListItem]) -> Snapshot {
        Snapshot {
            event_id: event_id.to_string(),
            taken_at_ms: now_ms,
            rows: roster
                .iter()
                .map(|a| SnapshotRow {
                    id: a.api_id.clone(),
                    name: a.name.clone(),
                    approved: matches!(
                        a.approval_status,
                        CheckInStatus::Approved | CheckInStatus::CheckedIn
                    ),
                    on_site: utils::is_on_site_roster(&a.participation_type),
                    checked_in: came(a),
                })
                .collect(),
        }
    }

    pub fn is_stale(&self, now_ms: f64) -> bool {
        now_ms - self.taken_at_ms > STALE_AFTER_MS
    }

    /// Rows whose name contains every word of the query, people still
    /// outside first. The offline twin of `door_search::search_roster`, on
    /// names only: the snapshot carries no email.
    pub fn search(&self, query: &str) -> Vec<&SnapshotRow> {
        let key = name_key(query);
        if key.chars().count() < MIN_QUERY_CHARS {
            return Vec::new();
        }
        let words: Vec<&str> = key.split(' ').collect();
        let mut found: Vec<&SnapshotRow> = self
            .rows
            .iter()
            .filter(|r| r.on_site)
            .filter(|r| {
                let hay = name_key(&r.name);
                words.iter().all(|w| hay.contains(w))
            })
            .collect();
        found.sort_by(|a, b| {
            a.checked_in
                .cmp(&b.checked_in)
                .then_with(|| name_key(&a.name).cmp(&name_key(&b.name)))
        });
        found.truncate(MAX_MATCHES);
        found
    }
}

/// One check-in made while the server could not be reached.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueuedCheckIn {
    pub event_id: String,
    pub id: String,
    pub name: String,
    /// When staff let the person in, on this phone's clock.
    pub at_ms: f64,
}

/// Check-ins waiting for the server, oldest first, one per (event, id).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Queue {
    pub items: Vec<QueuedCheckIn>,
}

impl Queue {
    pub fn contains(&self, event_id: &str, id: &str) -> bool {
        self.items
            .iter()
            .any(|q| q.event_id == event_id && q.id == id)
    }

    /// Returns false when that person is already waiting.
    pub fn push(&mut self, item: QueuedCheckIn) -> bool {
        if self.contains(&item.event_id, &item.id) {
            return false;
        }
        self.items.push(item);
        true
    }

    pub fn remove(&mut self, event_id: &str, id: &str) {
        self.items
            .retain(|q| !(q.event_id == event_id && q.id == id));
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// What the snapshot says about a scanned id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// On the list, approved, on-site, not in yet: staff may let them in.
    LetIn {
        name: String,
    },
    /// The snapshot already had them checked in.
    AlreadyIn {
        name: String,
    },
    /// Let in on this phone since the connection dropped.
    AlreadyQueued {
        name: String,
    },
    NotApproved {
        name: String,
    },
    /// An online registration at a physical door.
    NotOnSite {
        name: String,
    },
    /// Not in the snapshot: a late registration, another event's ticket, or
    /// no snapshot at all. Offline there is no telling which.
    Unknown,
}

pub fn verdict(snapshot: Option<&Snapshot>, queue: &Queue, event_id: &str, id: &str) -> Verdict {
    let row = snapshot
        .filter(|s| s.event_id == event_id)
        .and_then(|s| s.rows.iter().find(|r| r.id == id));
    let Some(row) = row else {
        return Verdict::Unknown;
    };
    let name = row.name.clone();
    match () {
        _ if queue.contains(event_id, id) => Verdict::AlreadyQueued { name },
        _ if row.checked_in => Verdict::AlreadyIn { name },
        _ if !row.approved => Verdict::NotApproved { name },
        _ if !row.on_site => Verdict::NotOnSite { name },
        _ => Verdict::LetIn { name },
    }
}

/// What to do with a queued check-in after trying to send it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcome {
    /// Recorded, or the server already had it: drop it from the queue.
    Done,
    /// The server could not be asked (offline, 5xx, rate limit, signed out):
    /// keep it and try again.
    Retry,
    /// The server refused it for good. Keep it out of the retry loop and tell
    /// staff, who let this person in on the snapshot's word.
    Refused,
}

/// `error` is `None` on success, else the HTTP status (0 when the request
/// never reached the server) and the server's message.
pub fn sync_outcome(error: Option<(u16, &str)>) -> SyncOutcome {
    match error {
        None => SyncOutcome::Done,
        // Someone else recorded it first (another phone, or a retry whose
        // answer was lost). That is the result we wanted.
        Some((_, message)) if message.to_lowercase().contains("already checked in") => {
            SyncOutcome::Done
        }
        Some((0 | 401 | 408 | 429 | 500..=599, _)) => SyncOutcome::Retry,
        Some(_) => SyncOutcome::Refused,
    }
}

/// Whether a failed request is the kind the snapshot should stand in for:
/// the server was not reached, or it failed. A 404 or 403 is an answer.
pub fn should_fall_back(status: u16) -> bool {
    matches!(status, 0 | 408 | 429 | 500..=599)
}
