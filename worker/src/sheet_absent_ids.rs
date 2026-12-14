//! Which attendee ids a Google Sheet did NOT have, remembered for a minute.
//!
//! An attendee lookup tries D1 first and, on a miss, reads the whole event
//! Sheet (rows typed into the Sheet by hand reach D1 only after a sync).
//! Nothing cached that read, so every unknown id cost two Google API calls
//! and seconds of waiting: a wrong-event QR scanned five times at the door
//! read the whole Sheet five times (found 13 Dec 2026).
//!
//! This memo keeps, per Sheet tab, the set of ids its last read returned.
//! While it is fresh, an id outside that set is answered "not there" without
//! another read. An id inside the set is still read from the Sheet, so row
//! data is never served stale; only "absent" is remembered, and only ids are
//! kept (no names or emails).
//!
//! The cost: a row typed into the Sheet can stay invisible to lookups for up
//! to [`TTL_MS`] in an isolate that read the Sheet just before. A failed read
//! records nothing.

use std::collections::HashSet;
use std::sync::Arc;

use crate::isolate_cache::{BoundedCache, Expiring};

/// How long an "absent" answer is trusted.
pub const TTL_MS: f64 = 60_000.0;

/// Sheet tabs remembered per isolate; the oldest is dropped first.
const TABS: usize = 8;

pub struct AbsentIds {
    tabs: BoundedCache<String, Expiring<Arc<HashSet<String>>>>,
}

impl Default for AbsentIds {
    fn default() -> Self {
        Self::new()
    }
}

impl AbsentIds {
    pub const fn new() -> Self {
        Self {
            tabs: BoundedCache::new(TABS),
        }
    }

    /// True when this tab was read less than [`TTL_MS`] ago and `api_id` was
    /// not in it. False when nothing fresh is known: the caller must read.
    pub fn known_absent(
        &self,
        sheet_id: &str,
        sheet_name: &str,
        api_id: &str,
        now_ms: f64,
    ) -> bool {
        self.tabs
            .get(tab_key(sheet_id, sheet_name).as_str())
            .and_then(|entry| entry.get(now_ms))
            .is_some_and(|ids| !ids.contains(api_id))
    }

    /// Remember the ids a successful read of this tab returned at `read_at_ms`.
    pub fn record<I>(&mut self, sheet_id: &str, sheet_name: &str, ids: I, read_at_ms: f64)
    where
        I: IntoIterator<Item = String>,
    {
        let ids: HashSet<String> = ids.into_iter().collect();
        self.tabs.insert(
            tab_key(sheet_id, sheet_name),
            Expiring::new(Arc::new(ids), read_at_ms + TTL_MS),
        );
    }
}

/// `\u{1f}` (unit separator) cannot appear in a spreadsheet id or tab name.
fn tab_key(sheet_id: &str, sheet_name: &str) -> String {
    format!("{sheet_id}\u{1f}{sheet_name}")
}

thread_local! {
    /// One memo per isolate (Workers run one thread per isolate).
    pub(crate) static ABSENT_IDS: std::cell::RefCell<AbsentIds> =
        const { std::cell::RefCell::new(AbsentIds::new()) };
}
