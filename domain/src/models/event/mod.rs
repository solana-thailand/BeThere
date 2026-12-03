//! Event management types for multi-event / organizer support (Issue 004).
//!
//! Events are stored in Cloudflare KV under the EVENTS namespace:
//!   "events"                    → EventIndex (list of EventMeta summaries)
//!   "event:{id}"                → EventConfig (full per-event configuration)
//!   "event:{id}:quiz:questions" → QuizConfig (per-event quiz)
//!   "event:{id}:quiz:progress:{token}" → QuizProgress (per-event quiz progress)

mod config;
mod defaults;
mod enums;
mod form;
mod map_url;
mod ontime_feed;
mod requests;
mod responses;
mod sheet_name;
mod slug;
mod sponsor;
mod ticket_note;
mod window;

#[cfg(test)]
mod tests;

pub use config::{CommunityLink, EventConfig, EventIndex, EventMeta};
pub use defaults::null_as_true;
pub use enums::{EscrowStatus, EventFormat, EventStatus, EventVisibility, OnlineOpenMode};
pub use form::{FormFieldConfig, FormFieldType, RegistrationFormConfig};
pub use map_url::{MAX_MAP_URL_CHARS, normalize_map_url, safe_map_url};
pub use ontime_feed::{
    MAX_ONTIME_FEED_URL_CHARS, OntimeFeed, normalize_ontime_feed_url, parse_ontime_feed_url,
    safe_ontime_feed,
};
pub use requests::{CreateEventRequest, DuplicateEventRequest, UpdateEventRequest};
pub use responses::{
    CreateEventResponse, EventDetailResponse, EventListResponse, UpdateEventResponse,
};
pub use sheet_name::{
    DEFAULT_ATTENDEE_SHEET_NAME, DEFAULT_STAFF_SHEET_NAME, MAX_SHEET_NAME_CHARS,
    normalize_sheet_name,
};
pub use slug::slug_taken_by_other;
pub use sponsor::{
    MAX_SPONSOR_NAME_CHARS, MAX_SPONSOR_URL_CHARS, MAX_SPONSORS, Sponsor, normalize_sponsors,
};
pub use ticket_note::{
    MAX_POSTPONED_NOTE_CHARS, MAX_TICKET_NOTE_CHARS, normalize_postponed_note,
    normalize_ticket_note,
};
pub use window::{ended, https_public_url, is_over};
