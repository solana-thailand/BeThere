//! The last ticket this phone loaded, kept so the QR still opens at a venue
//! door with no signal.
//!
//! Each successful load of `/ticket/{id}` saves the response in localStorage.
//! When a later load fails for lack of network (or the server is down), the
//! page shows that copy with a "saved at HH:MM" note instead of an error. A
//! 404 never falls back: a cancelled ticket must not reappear, and its copy
//! is dropped.
//!
//! API responses stay out of the service worker's caches on purpose (sw.js,
//! v4): this copy is per ticket, labelled as saved, and replaced by the live
//! one as soon as the network answers.

use serde::{Deserialize, Serialize};

use crate::api::AttendeeData;

/// Prefix of every saved ticket's localStorage key.
const KEY_PREFIX: &str = "bethere.ticket.v1.";
/// At most this many tickets are kept on one phone; the oldest go first.
pub const MAX_SAVED: usize = 8;
/// A copy is dropped this long after its event ends.
pub const KEEP_AFTER_END_MS: f64 = 2.0 * 24.0 * 60.0 * 60.0 * 1000.0;

/// What is stored for one ticket.
#[derive(Serialize, Deserialize)]
pub struct SavedTicket {
    /// When the copy was saved (ms since epoch).
    pub saved_ms: f64,
    pub data: AttendeeData,
}

/// The localStorage key for one ticket of one event.
pub fn key(attendee_id: &str, event_id: Option<&str>) -> String {
    format!("{KEY_PREFIX}{attendee_id}.{}", event_id.unwrap_or(""))
}

/// Whether a failed load may show the saved copy. `0` is a network failure
/// or an unreadable body (a captive portal's HTML page); 5xx is the server
/// being down. Any 4xx is a real answer about the ticket.
pub fn may_use_saved(status: u16) -> bool {
    status == 0 || status >= 500
}

/// Whether a saved copy is past keeping. A copy with no end time is kept
/// until it is pushed out by newer ones.
pub fn expired(event_end_ms: i64, now_ms: f64) -> bool {
    event_end_ms > 0 && now_ms > event_end_ms as f64 + KEEP_AFTER_END_MS
}

/// Which keys to drop so that at most `MAX_SAVED` remain once one more is
/// saved: expired ones first, then the oldest saves. `entries` is
/// `(key, saved_ms, event_end_ms)`; `keep` is the key about to be written.
pub fn keys_to_drop(entries: &[(String, f64, i64)], keep: &str, now_ms: f64) -> Vec<String> {
    let mut drop: Vec<String> = entries
        .iter()
        .filter(|(k, _, end)| k != keep && expired(*end, now_ms))
        .map(|(k, _, _)| k.clone())
        .collect();
    let mut live: Vec<&(String, f64, i64)> = entries
        .iter()
        .filter(|(k, _, _)| k != keep && !drop.contains(k))
        .collect();
    // Room for the one being saved.
    let room = MAX_SAVED.saturating_sub(1);
    if live.len() > room {
        live.sort_by(|a, b| a.1.total_cmp(&b.1));
        let excess = live.len() - room;
        drop.extend(live.into_iter().take(excess).map(|(k, _, _)| k.clone()));
    }
    drop
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn now_ms() -> f64 {
    js_sys::Date::now()
}

/// Every saved ticket: `(key, saved_ms, event_end_ms)`. Unreadable entries
/// come back with `saved_ms` 0 so they are dropped first.
fn saved_entries(s: &web_sys::Storage) -> Vec<(String, f64, i64)> {
    let len = s.length().unwrap_or(0);
    (0..len)
        .filter_map(|i| s.key(i).ok().flatten())
        .filter(|k| k.starts_with(KEY_PREFIX))
        .map(|k| {
            let parsed = s
                .get_item(&k)
                .ok()
                .flatten()
                .and_then(|v| serde_json::from_str::<SavedTicket>(&v).ok());
            match parsed {
                Some(t) => (k, t.saved_ms, t.data.event_end_ms),
                None => (k, 0.0, 0),
            }
        })
        .collect()
}

/// Save this ticket as the phone's copy. Best effort: a full or disabled
/// storage only loses the offline copy.
pub fn save(attendee_id: &str, event_id: Option<&str>, data: &AttendeeData) {
    let Some(s) = storage() else { return };
    let key = key(attendee_id, event_id);
    let now = now_ms();
    for old in keys_to_drop(&saved_entries(&s), &key, now) {
        let _ = s.remove_item(&old);
    }
    let saved = SavedTicket {
        saved_ms: now,
        data: data.clone(),
    };
    if let Ok(json) = serde_json::to_string(&saved)
        && s.set_item(&key, &json).is_err()
    {
        log::warn!("[ticket] could not save the offline copy");
    }
}

/// The saved copy of this ticket, if there is one that is still worth
/// showing.
pub fn load(attendee_id: &str, event_id: Option<&str>) -> Option<SavedTicket> {
    let s = storage()?;
    let raw = s.get_item(&key(attendee_id, event_id)).ok()??;
    let saved: SavedTicket = serde_json::from_str(&raw).ok()?;
    match expired(saved.data.event_end_ms, now_ms()) {
        true => None,
        false => Some(saved),
    }
}

/// When the copy was saved, in the phone's own time: `HH:MM` today,
/// `D/M HH:MM` on another day.
pub fn saved_label(saved_ms: f64) -> String {
    let saved = js_sys::Date::new(&saved_ms.into());
    let today = js_sys::Date::new_0();
    let time = format!("{:02}:{:02}", saved.get_hours(), saved.get_minutes());
    let same_day = saved.get_date() == today.get_date()
        && saved.get_month() == today.get_month()
        && saved.get_full_year() == today.get_full_year();
    match same_day {
        true => time,
        false => format!("{}/{} {time}", saved.get_date(), saved.get_month() + 1),
    }
}

/// Drop this ticket's copy (the server says it no longer exists).
pub fn forget(attendee_id: &str, event_id: Option<&str>) {
    if let Some(s) = storage() {
        let _ = s.remove_item(&key(attendee_id, event_id));
    }
}
