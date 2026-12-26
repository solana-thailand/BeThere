use crate::api::EventFormat;
use crate::i18n::{Locale, td_string};
use leptos::prelude::*;
use leptos_router::params::Params;
use wasm_bindgen::prelude::*;

// ===== Navigation JS Interop =====
#[wasm_bindgen(module = "/js/navigation.js")]
extern "C" {
    pub fn saveProgress(attendee_id: &str, event_id: &str, slug: &str);
    pub fn loadProgress() -> Option<String>;
    pub fn navigateTo(path: &str);
    #[wasm_bindgen(js_name = "shareEvent")]
    pub fn share_event_js(title: &str, url: &str) -> js_sys::Promise;
    pub fn saveDevProfile(json: &str);
    pub fn loadDevProfile() -> Option<String>;
}

// ---------------------------------------------------------------------------
// Google SVG icon
// ---------------------------------------------------------------------------

/// Google SVG icon markup.
///
/// Defined as a module-level function to avoid the `#[component]` macro
/// misinterpreting hex color values like `#4285F4` as Rust tokens.
pub fn google_icon() -> &'static str {
    "<svg viewBox=\"0 0 24 24\" width=\"20\" height=\"20\">\
        <path fill=\"#4285F4\" d=\"M22.56 12.25c0-.78-.07-1.53-.2-2.25H12v4.26h5.92a5.06 5.06 0 0 1-2.2 3.32v2.77h3.57c2.08-1.92 3.28-4.74 3.28-8.1z\"/>\
        <path fill=\"#34A853\" d=\"M12 23c2.97 0 5.46-.98 7.28-2.66l-3.57-2.77c-.98.66-2.23 1.06-3.71 1.06-2.86 0-5.29-1.93-6.16-4.53H2.18v2.84C3.99 20.53 7.7 23 12 23z\"/>\
        <path fill=\"#FBBC05\" d=\"M5.84 14.09c-.22-.66-.35-1.36-.35-2.09s.13-1.43.35-2.09V7.07H2.18C1.43 8.55 1 10.22 1 12s.43 3.45 1.18 4.93l2.85-2.22.81-.62z\"/>\
        <path fill=\"#EA4335\" d=\"M12 5.38c1.62 0 3.06.56 4.21 1.64l3.15-3.15C17.45 2.09 14.97 1 12 1 7.7 1 3.99 3.47 2.18 7.07l3.66 2.84c.87-2.6 3.3-4.53 6.16-4.53z\"/>\
    </svg>"
}

// ---------------------------------------------------------------------------
// Saved dev profile (localStorage auto-fill)
// ---------------------------------------------------------------------------

/// Shape stored in localStorage under key `bt_dev_profile`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct SavedDevProfile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub contact_channel: String,
    #[serde(default)]
    pub contact_handle: String,
    /// Dynamic field values keyed by field key.
    #[serde(default)]
    pub fields: std::collections::HashMap<String, String>,
}

// ---------------------------------------------------------------------------
// Registration API types
// ---------------------------------------------------------------------------

/// Request body for POST /api/public/register.
#[derive(serde::Serialize)]
pub struct RegisterBody {
    pub slug: String,
    pub name: String,
    #[allow(dead_code)]
    pub email: String,
    pub participation_type: Option<String>,
    pub contact_channel: Option<String>,
    pub contact_handle: Option<String>,
    pub deposit_agreed: Option<bool>,
    pub consent_given: Option<bool>,
    pub photo_consent_given: Option<bool>,
    pub consent_marketing: Option<bool>,
    /// Real full name for venue entry (in-person, when the event asks).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub legal_name: Option<String>,
    /// Developer profile fields (optional — Issue #049 Phase 1, backward compat).
    pub experience_level: Option<String>,
    pub tech_stack: Option<String>,
    pub interests: Option<String>,
    /// Dynamic profile fields from configurable form (Issue #049 Phase 2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_fields: Option<std::collections::HashMap<String, String>>,
}

/// Next step returned after registration.
#[derive(serde::Deserialize, Clone, Debug)]
pub struct NextStep {
    #[serde(rename = "type")]
    pub _step_type: String,
    pub url: String,
}

/// Response from POST /api/public/register.
#[derive(serde::Deserialize)]
pub struct RegisterResponse {
    pub success: bool,
    pub data: Option<RegisterData>,
    pub error: Option<String>,
}

#[derive(serde::Deserialize, Clone, Debug)]
#[allow(dead_code)]
pub struct RegisterData {
    pub attendee_id: String,
    pub name: String,
    pub email: String,
    pub claim_token: String,
    pub next_step: NextStep,
    /// Plan 017: wallet↔email convergence outcome for wallet-only sessions.
    /// `Some(true)` = wallet bound to this new email; `Some(false)` = email
    /// already had an account so the wallet was NOT bound (link via profile);
    /// `None` = not a wallet session.
    #[serde(default)]
    pub wallet_linked: Option<bool>,
    /// Plan 054: a confirmation mail went to `email`; show the confirm panel.
    #[serde(default)]
    pub confirmation_sent: bool,
}

/// Registration form state.
#[derive(Clone, Debug)]
pub enum RegState {
    Idle,
    Submitting,
    Success(RegisterData),
    /// API/network error only. Field validation uses `field_errors`.
    Error(String),
}

/// A validation message in the reader's language. A catalog lookup rather
/// than a `String`, so a message already on screen follows a language switch.
pub type FieldMsg = fn(Locale) -> &'static str;

/// Inline field validation errors.
#[derive(Clone, Debug, Default)]
pub struct FieldErrors {
    pub name: Option<FieldMsg>,
    pub email: Option<FieldMsg>,
    pub contact_channel: Option<FieldMsg>,
    pub contact_handle: Option<FieldMsg>,
    pub deposit_agreed: Option<FieldMsg>,
    pub consent_given: Option<FieldMsg>,
    pub photo_consent_given: Option<FieldMsg>,
    pub legal_name: Option<FieldMsg>,
}

// ---------------------------------------------------------------------------
// Auth state
// ---------------------------------------------------------------------------

/// The site's one auth state: the event page hands the same signal to the
/// site frame's header (.plans/046 Phase 1).
pub use crate::pages::landing::AuthState;

// ---------------------------------------------------------------------------
// My-registration lookup
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize)]
pub struct MyRegistrationResponse {
    pub success: bool,
    pub data: Option<MyRegistrationData>,
    pub error: Option<String>,
}

#[derive(serde::Deserialize, Clone, Debug)]
#[allow(dead_code)]
pub struct MyRegistrationData {
    pub attendee_id: String,
    pub name: String,
    pub email: String,
    pub claim_token: String,
    pub participation_type: Option<String>,
    pub next_step: NextStep,
}

#[derive(Clone, Debug)]
pub enum RegistrationLookup {
    Pending,
    NotRegistered,
    Registered(MyRegistrationData),
    Error(String),
}

// ---------------------------------------------------------------------------
// URL params
// ---------------------------------------------------------------------------

#[derive(Params, PartialEq, Clone, Debug)]
pub struct PublicEventParams {
    pub slug: Option<String>,
}

// ---------------------------------------------------------------------------
// Public event data
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize, Clone, Debug)]
#[allow(dead_code)]
pub struct PublicEventData {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub tagline: String,
    pub link: String,
    /// Canonical Genesis archive URL, supplied only for trusted archive links
    /// by the Worker. It is empty when the event has no verified archive.
    #[serde(default)]
    pub archive_url: String,
    /// The event has a public recording (never the link: registering is how
    /// people watch it).
    #[serde(default)]
    pub has_recording: bool,
    pub status: String,
    pub event_start_ms: i64,
    pub event_end_ms: i64,
    pub time_tba: bool,
    pub deposit_enabled: bool,
    /// USDC deposit in the 6-decimal smallest unit — mirrors
    /// `EventConfig::deposit_amount_usdc` (u64). Was `f64` here, which forced a
    /// magnitude-guessing formatter; the wire value is an integer.
    pub deposit_amount_usdc: u64,
    /// THB deposit in whole baht — mirrors `EventConfig::deposit_amount_thb` (u64).
    pub deposit_amount_thb: u64,
    pub event_format: EventFormat,
    pub nft_image_url: String,
    /// Whether the event issues the NFT badge (migration 0068). Off hides the
    /// "NFT Badge" card. Absent or `null` = on, as before the switch.
    #[serde(
        default = "badge_on_by_default",
        deserialize_with = "event_checkin_domain::models::event::null_as_true"
    )]
    pub nft_badge_enabled: bool,
    #[serde(default)]
    pub poster_url: String,
    pub nft_name_template: String,
    pub nft_symbol: String,
    pub nft_description_template: String,
    pub quiz_enabled: bool,
    pub refund_deadline_hours: u32,
    pub require_contact_info: bool,
    pub require_photo_consent: bool,
    /// In-person registration asks for a real full name (migration 0069).
    #[serde(default)]
    pub require_legal_name: bool,
    pub description: String,
    pub location: String,
    /// Venue map link — the Worker only sends a safe https URL, else null.
    #[serde(default)]
    pub location_map_url: Option<String>,
    /// The Ontime room's attendee feed (plan 050) — the Worker only sends a
    /// valid feed link, else null. Drives the live "now / next" card.
    #[serde(default)]
    pub ontime_feed_url: Option<String>,
    pub created_at: String,
    pub dev_mode: bool,

    // Capacity fields
    pub in_person_capacity: Option<u32>,
    pub online_capacity: Option<u32>,
    pub in_person_count: Option<u32>,
    pub online_count: Option<u32>,
    /// Checked-in head-count; the Worker sends `null` before the event starts or when unknown.
    #[serde(default)]
    pub checked_in_count: Option<u32>,
    pub in_person_remaining: Option<u32>,
    pub online_remaining: Option<u32>,
    pub in_person_available: bool,
    pub online_available: bool,
    pub online_open_mode: Option<String>,

    /// Server-calculated from the organizer flag and its deadline. This is the
    /// only value the completed-event gateway uses for its enrollment CTA.
    #[serde(default)]
    pub post_event_registration_accepting: bool,

    // Escrow
    pub escrow_status: Option<String>,
    /// The Solana cluster the escrow runs on (`devnet`, `mainnet-beta`).
    /// Absent from older Workers; treated as unknown, not as mainnet.
    #[serde(default)]
    pub escrow_cluster: Option<String>,

    // Developer profile (Issue #049)
    #[serde(default)]
    pub dev_profile_enabled: bool,

    // Dynamic form config (Issue #049 Phase 2)
    #[serde(default)]
    pub form_config: Option<RegistrationFormConfig>,
    /// Community/social links for the event.
    #[serde(default)]
    pub community_links: Vec<crate::api::CommunityLink>,
    /// Organizer's postponed notice (migration 0053). Empty = not postponed.
    /// Plain text; rendered by `components::postponed_banner`, never as HTML.
    #[serde(default)]
    pub postponed_note: String,
    /// Display name of the organizing organization. Empty = no line.
    #[serde(default)]
    pub organizer_name: String,
    /// Sponsors for the logo row (migration 0057). Empty = no row.
    #[serde(default)]
    pub sponsors: Vec<event_checkin_domain::models::event::Sponsor>,
}

impl PublicEventData {
    /// The badge image, or "" when the event does not issue a badge. With
    /// badges off the image must not reach the hero or the share card either,
    /// so every page reads it through here rather than `nft_image_url`.
    pub fn badge_image_url(&self) -> &str {
        match self.nft_badge_enabled {
            true => &self.nft_image_url,
            false => "",
        }
    }
}

// ---------------------------------------------------------------------------
// Registration form config (Issue #049 Phase 2 — dynamic form rendering)
// ---------------------------------------------------------------------------

/// Supported form field types.
#[derive(Debug, Clone, serde::Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum FormFieldType {
    /// Single-line text input.
    Text,
    /// Multi-line text area.
    Textarea,
    /// Single-select dropdown.
    Select,
    /// Multi-select (checkboxes).
    Multiselect,
}

/// Configuration for a single form field.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct FormFieldConfig {
    /// Unique field key (e.g. "experience_level", "tech_stack").
    pub key: String,
    /// Human-readable label shown above the field.
    pub label: String,
    /// Field input type.
    #[serde(rename = "type")]
    pub field_type: FormFieldType,
    /// Options for Select/Multiselect fields. Ignored for Text/Textarea.
    #[serde(default)]
    pub options: Option<Vec<String>>,
    /// Whether the field is required for submission.
    #[serde(default)]
    pub required: bool,
    /// Whether this field should update the developer profile.
    #[serde(default)]
    pub profile_field: bool,
}

/// Per-event registration form configuration.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct RegistrationFormConfig {
    /// Human-readable section header (e.g. "About You").
    #[serde(default = "default_section_label")]
    pub section_label: String,
    /// Ordered list of form fields to render.
    #[serde(default)]
    pub fields: Vec<FormFieldConfig>,
}

fn default_section_label() -> String {
    "About You (optional \u{2014} helps us plan better events)".to_string()
}

impl Default for RegistrationFormConfig {
    fn default() -> Self {
        Self {
            section_label: default_section_label(),
            fields: vec![
                FormFieldConfig {
                    key: "experience_level".to_string(),
                    label: "Experience level".to_string(),
                    field_type: FormFieldType::Select,
                    options: Some(vec![
                        "Beginner".to_string(),
                        "Intermediate".to_string(),
                        "Senior".to_string(),
                        "Tech Lead".to_string(),
                    ]),
                    required: false,
                    profile_field: true,
                },
                FormFieldConfig {
                    key: "tech_stack".to_string(),
                    label: "Technologies you use".to_string(),
                    field_type: FormFieldType::Multiselect,
                    options: Some(vec![
                        "Rust".to_string(),
                        "TypeScript".to_string(),
                        "Python".to_string(),
                        "Solidity".to_string(),
                        "Move".to_string(),
                        "Go".to_string(),
                        "C++".to_string(),
                    ]),
                    required: false,
                    profile_field: true,
                },
                FormFieldConfig {
                    key: "interests".to_string(),
                    label: "Topics that interest you".to_string(),
                    field_type: FormFieldType::Multiselect,
                    options: Some(vec![
                        "DeFi".to_string(),
                        "NFT".to_string(),
                        "ZK Proofs".to_string(),
                        "Infrastructure".to_string(),
                        "Gaming".to_string(),
                        "AI/ML".to_string(),
                        "Mobile".to_string(),
                    ]),
                    required: false,
                    profile_field: true,
                },
            ],
        }
    }
}

#[derive(serde::Deserialize)]
pub struct PublicEventResponse {
    pub success: bool,
    pub data: Option<PublicEventData>,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// Page state
// ---------------------------------------------------------------------------

// `Loaded` wraps the large `PublicEventData` struct; boxing would require
// touching construction/match sites in page.rs (out of scope for this fix).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum PublicEventState {
    Loading,
    Loaded(PublicEventData),
    NotFound,
    Error(String),
}

// ---------------------------------------------------------------------------
// Scroll helper
// ---------------------------------------------------------------------------

/// Smooth-scroll to a DOM element by its `id` attribute.
pub fn scroll_to_element(id: &str) {
    let window = match web_sys::window() {
        Some(w) => w,
        None => return,
    };
    let document = match window.document() {
        Some(d) => d,
        None => return,
    };
    let Some(el) = document.get_element_by_id(id) else {
        return;
    };
    // Put the cursor in the field with the error: the browser brings it into
    // view, and on a phone the keyboard opens there. Fields without an input
    // (a checkbox row, a radio group) are scrolled to the middle of the screen
    // so the sticky header cannot cover them.
    use wasm_bindgen::JsCast;
    let input = el
        .query_selector("input:not([type=checkbox]):not([type=radio]), select, textarea")
        .ok()
        .flatten()
        .and_then(|i| i.dyn_into::<web_sys::HtmlElement>().ok());
    match input {
        Some(input) => {
            let _ = input.focus();
        }
        None => {
            let opts = web_sys::ScrollIntoViewOptions::new();
            opts.set_block(web_sys::ScrollLogicalPosition::Center);
            el.scroll_into_view_with_scroll_into_view_options(&opts);
        }
    }
}

// ---------------------------------------------------------------------------
// Formatting helpers
// ---------------------------------------------------------------------------

/// USDC deposit amount with its unit suffix, e.g. `"15.00 USDC"`.
///
/// Delegates to the canonical [`crate::utils::money::format_usdc`]. The previous
/// local version took an `f64` and guessed the scale from magnitude
/// (`if val > 1000.0 { val / 1_000_000.0 }`) — a guess that was only ever needed
/// because this mirror typed an integer wire field as `f64`.
pub fn format_usdc(atomic_usdc: u64) -> String {
    let usdc = crate::utils::money::format_usdc(atomic_usdc);
    format!("{usdc} USDC")
}

pub fn format_event_date(ms: i64) -> String {
    let date = js_sys::Date::new(&(ms as f64).into());
    let days = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let day_idx = date.get_day() as usize;
    let month_idx = date.get_month() as usize;
    let day = date.get_date();
    let year = date.get_full_year();
    format!(
        "{}, {} {} {}",
        days[day_idx % 7],
        day,
        months[month_idx % 12],
        year
    )
}

/// Clock time of `ms`: `1:00 PM` in EN, `13:00` in TH (24-hour is the Thai
/// norm; the caller appends the catalog's `time_unit`, "น.").
pub fn format_event_time(ms: i64, locale: Locale) -> String {
    let date = js_sys::Date::new(&(ms as f64).into());
    let h = date.get_hours();
    let m = date.get_minutes();
    if locale == Locale::th {
        return format!("{h:02}:{m:02}");
    }
    let suffix = if h >= 12 { "PM" } else { "AM" };
    let h12 = if h == 0 {
        12
    } else if h > 12 {
        h - 12
    } else {
        h
    };
    format!("{h12}:{m:02} {suffix}")
}

/// Time left until the start: `3d 4h 5m` (EN), `3 วัน 4 ชม. 5 นาที` (TH).
pub fn format_countdown(ms: i64, locale: Locale) -> String {
    if ms <= 0 {
        return String::new();
    }
    let d = td_string!(locale, event.countdown_day);
    let h = td_string!(locale, event.countdown_hour);
    let m = td_string!(locale, event.countdown_min);
    let sec = td_string!(locale, event.countdown_sec);
    let secs = ms / 1000;
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    let s = secs % 60;
    if days > 0 {
        format!("{days}{d} {hours}{h} {mins}{m}")
    } else if hours > 0 {
        format!("{hours}{h} {mins}{m} {s}{sec}")
    } else if mins > 0 {
        format!("{mins}{m} {s}{sec}")
    } else {
        format!("{s}{sec}")
    }
}

/// The display name of a Solana test network, or `None` for mainnet and for
/// a Worker too old to say. The deposit card names the network and links the
/// faucet only when this is `Some` (.issues/199: the card said "Solana USDC"
/// for a devnet escrow, so a reader could think it meant real money).
pub fn test_network_label(cluster: Option<&str>) -> Option<&'static str> {
    match cluster? {
        "devnet" => Some("Devnet"),
        "testnet" => Some("Testnet"),
        "localnet" => Some("Localnet"),
        _ => None,
    }
}

pub fn format_refund_deadline(hours: u32, locale: Locale) -> String {
    let unit_hours = td_string!(locale, event.refund_hours);
    let unit_days = td_string!(locale, event.refund_days);
    let one_day = td_string!(locale, event.refund_one_day);
    match hours {
        1 => td_string!(locale, event.refund_one_hour).to_string(),
        0..=23 => format!("{hours} {unit_hours}"),
        24 => one_day.to_string(),
        25..=47 => format!("{one_day} {} {unit_hours}", hours % 24),
        168 => td_string!(locale, event.refund_one_week).to_string(),
        _ => format!("{} {unit_days}", hours / 24),
    }
}

// ---------------------------------------------------------------------------
// One-click registration on the live form (.plans/047 Phase 2)
// ---------------------------------------------------------------------------

/// What the live form knows when it decides whether to offer one click.
pub struct OneClickInputs<'a> {
    pub has_deposit: bool,
    pub is_hybrid: bool,
    pub wallet_only: bool,
    pub require_photo_consent: bool,
    pub require_contact: bool,
    /// A custom form field marked required is shown (the developer-profile
    /// section is on and at least one of its fields is `required`).
    pub has_required_custom_field: bool,
    pub name: &'a str,
    pub contact_channel: &'a str,
    pub contact_handle: &'a str,
}

/// Owner rule (2026-10-25): one click only when the event asks nothing the
/// profile cannot answer — no deposit, no required custom field, one way to
/// attend. Also never for wallet-only sessions (their email is typed), never
/// when photo consent is required (one click must not grant it), and only
/// with a name on file, plus the contact when the event requires one.
pub fn one_click_eligible(i: &OneClickInputs) -> bool {
    if i.has_deposit
        || i.is_hybrid
        || i.wallet_only
        || i.require_photo_consent
        || i.has_required_custom_field
    {
        return false;
    }
    if i.name.trim().is_empty() {
        return false;
    }
    match i.require_contact {
        true => !i.contact_channel.trim().is_empty() && !i.contact_handle.trim().is_empty(),
        false => true,
    }
}

/// `nft_badge_enabled` when the payload omits it: on, as every event was
/// before the switch (migration 0068).
const fn badge_on_by_default() -> bool {
    true
}
