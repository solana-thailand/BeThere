//! Find someone on the roster by name at the door.
//!
//! A ticket QR or booking code needs the attendee's phone to be on the right
//! page. When it is not (no deposit yet, flat battery, wrong event open),
//! staff only have a name. This is the pure half: decide whether the manual
//! box holds a name, and rank the roster rows that match it.

use crate::api::AttendeeListItem;
use crate::pages::close_out::logic::{Money, came, money_of, name_key};
use crate::utils;

/// Most rows a phone screen can show without the list becoming a roster.
pub const MAX_MATCHES: usize = 8;

/// Fewer characters than this matches half the room.
pub const MIN_QUERY_CHARS: usize = 2;

/// Whether manual-box text is a name to search, not an id to look up.
///
/// Attendee ids are UUIDs or `gst-…`: ASCII, no spaces, with a digit or a
/// dash. Anything with a space or a non-ASCII letter, or a bare word of
/// letters, is a name. Booking codes are parsed before this is asked.
pub fn is_name_query(text: &str) -> bool {
    let t = text.trim();
    if t.chars().count() < MIN_QUERY_CHARS || t.starts_with("http") {
        return false;
    }
    let id_shaped = t.is_ascii()
        && !t.contains(char::is_whitespace)
        && t.chars()
            .any(|c| c.is_ascii_digit() || c == '-' || c == '_');
    !id_shaped
}

/// What the door needs to know about a match before opening it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoorMatch {
    pub api_id: String,
    pub name: String,
    pub email: String,
    pub checked_in: bool,
    pub deposit: DepositNote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepositNote {
    /// Verified, credit-covered, waived or already refunded.
    Settled,
    /// A slip is in and unchecked.
    SlipUnchecked,
    /// Nothing on file. Staff may still let them in.
    Nothing,
    /// A walk-in never had one.
    WalkIn,
    /// The row came from the list saved on the phone, which keeps no
    /// deposit state.
    SavedList,
}

impl DepositNote {
    pub fn label(self) -> &'static str {
        match self {
            DepositNote::Settled => "deposit ok",
            DepositNote::SlipUnchecked => "slip not checked",
            DepositNote::Nothing => "no deposit",
            DepositNote::WalkIn => "walk-in",
            DepositNote::SavedList => "from the saved list (no connection)",
        }
    }
}

fn deposit_note(a: &AttendeeListItem) -> DepositNote {
    match (utils::is_walkin(&a.participation_type), money_of(a)) {
        (true, Money::Nothing) => DepositNote::WalkIn,
        (_, Money::Nothing) => DepositNote::Nothing,
        (_, Money::Unchecked) => DepositNote::SlipUnchecked,
        (_, Money::Held | Money::Credit | Money::Comp | Money::Refunded) => DepositNote::Settled,
    }
}

/// On-site rows whose name or email contains every word of the query, people
/// not yet checked in first, then by name. At most [`MAX_MATCHES`].
pub fn search_roster(query: &str, roster: &[AttendeeListItem]) -> Vec<DoorMatch> {
    let key = name_key(query);
    if key.chars().count() < MIN_QUERY_CHARS {
        return Vec::new();
    }
    let words: Vec<&str> = key.split(' ').collect();
    let mut found: Vec<DoorMatch> = roster
        .iter()
        .filter(|a| utils::is_on_site_roster(&a.participation_type))
        .filter(|a| {
            let hay = format!("{} {}", name_key(&a.name), a.email.to_lowercase());
            words.iter().all(|w| hay.contains(w))
        })
        .map(|a| DoorMatch {
            api_id: a.api_id.clone(),
            name: a.name.clone(),
            email: a.email.clone(),
            checked_in: came(a),
            deposit: deposit_note(a),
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
