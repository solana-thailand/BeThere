//! Core response types shared across all API domain modules.

use serde::{Deserialize, Serialize};

/// Helper for serde `#[serde(default = "default_true")]` — defaults to `true`.
pub(crate) const fn default_true() -> bool {
    true
}

// ===== Community Link =====

/// A community/social link shown on event ticket and public event pages.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct CommunityLink {
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub label: String,
}

// ===== Typed Enums =====

/// Check-in / approval status for an attendee.
/// Mirrors `domain::models::attendee::CheckInStatus`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CheckInStatus {
    #[default]
    PendingApproval,
    Approved,
    Invited,
    CheckedIn,
}

impl CheckInStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PendingApproval => "pending_approval",
            Self::Approved => "approved",
            Self::Invited => "invited",
            Self::CheckedIn => "checked_in",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::PendingApproval => "Pending Approval",
            Self::Approved => "Approved",
            Self::Invited => "Invited",
            Self::CheckedIn => "Checked In",
        }
    }

    pub fn is_approved(&self) -> bool {
        matches!(self, Self::Approved | Self::CheckedIn)
    }
}

/// Deposit payment method.
/// Mirrors `domain::models::deposit::DepositMethod`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DepositMethod {
    #[default]
    Usdc,
    Thb,
    CreditThb,
    CreditUsdc,
}

impl DepositMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Usdc => "usdc",
            Self::Thb => "thb",
            Self::CreditThb => "credit_thb",
            Self::CreditUsdc => "credit_usdc",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Usdc => "USDC (Solana)",
            Self::Thb => "THB (PromptPay)",
            Self::CreditThb => "THB Credit (held deposit)",
            Self::CreditUsdc => "USDC Credit (held deposit)",
        }
    }

    pub fn icon_name(&self) -> &'static str {
        match self {
            Self::Usdc => "coin",
            Self::Thb => "baht",
            Self::CreditThb => "baht",
            Self::CreditUsdc => "coin",
        }
    }
}

/// QR code generation status.
/// Mirrors `domain::models::api::QrGenerationStatus`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum QrGenerationStatus {
    #[default]
    Generated,
    Skipped,
}

// ===== Error & Response wrapper =====

/// API error type.
#[derive(Debug)]
pub struct ApiError {
    pub message: String,
    pub status: u16,
}

/// Message prefix `fetch.rs` gives a fetch that got no response at all.
pub(crate) const NETWORK_ERROR_PREFIX: &str = "Fetch failed";

/// Tag the worker's `AppError::Validation` display puts before its message.
const VALIDATION_PREFIX: &str = "validation error: ";

impl ApiError {
    /// The request never got a response (dropped connection, offline). Not
    /// every `status: 0` is this: an unparsable body or a `success:false`
    /// envelope also carry 0, and retrying those cannot help.
    pub(crate) fn is_network(&self) -> bool {
        self.status == 0 && self.message.starts_with(NETWORK_ERROR_PREFIX)
    }

    /// The message without the worker's `validation error: ` tag, for text
    /// a person reads next to the field they got wrong.
    pub fn user_text(self) -> String {
        match self.message.strip_prefix(VALIDATION_PREFIX) {
            Some(rest) => rest.to_string(),
            None => self.message,
        }
    }

    /// Why a door lookup failed, in the terms staff can act on.
    pub fn lookup_failure(&self) -> LookupFailure {
        match self.status {
            _ if self.is_network() => LookupFailure::Offline,
            401 => LookupFailure::SignedOut,
            403 => LookupFailure::NoAccess,
            404 => LookupFailure::NotFound,
            status => LookupFailure::Server(status),
        }
    }
}

/// A failed attendee lookup at the door. Until 13 Dec 2026 every one of
/// these read "No matching attendee found", so an expired session or a
/// staff account without access looked exactly like a fake ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupFailure {
    /// No ticket with this id in the selected event.
    NotFound,
    /// The session expired (the API layer also sends the user to log in).
    SignedOut,
    /// Signed in, but not staff or organizer for this event.
    NoAccess,
    /// The request never got a response.
    Offline,
    /// Anything else; `0` when the reply could not be read.
    Server(u16),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "API error ({}): {}", self.status, self.message)
    }
}

/// Generic API response wrapper matching server format.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiResponse<T> {
    pub success: bool,
    #[serde(default)]
    pub data: Option<T>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub correlation_id: Option<String>,
}

// ===== Auth response types =====

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuthUrlResponse {
    pub auth_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MeResponse {
    pub email: String,
    pub sub: String,
    /// Role: "super_admin" (full access), "organizer" (event management), or "staff" (scanner only).
    #[serde(default)]
    pub role: String,
    /// True when this is a wallet-only session (synthetic `wallet:<address>`
    /// identity, no linked email yet — Plan 017).
    #[serde(default)]
    pub wallet_only: bool,
    /// The connected wallet address, present for wallet-only sessions.
    #[serde(default)]
    pub wallet_address: Option<String>,
}

/// Shorten a Solana (base58) address for display, e.g. `7Xk9…Qm3p`.
/// Returns the input unchanged if it's too short to shorten.
pub fn short_wallet(addr: &str) -> String {
    let a = addr.trim();
    if a.len() <= 10 {
        a.to_string()
    } else {
        format!("{}…{}", &a[..4], &a[a.len() - 4..])
    }
}

// ===== Attendee response types =====

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct AttendeeResponse {
    #[serde(default)]
    pub api_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub ticket_name: String,
    #[serde(default)]
    pub approval_status: CheckInStatus,
    #[serde(default)]
    pub checked_in_at: Option<String>,
    #[serde(default)]
    pub checked_in_by: Option<String>,
    #[serde(default)]
    pub qr_code_url: Option<String>,
    /// Claim token for NFT/refund claim link (set after check-in).
    #[serde(default)]
    pub claim_token: Option<String>,
    #[serde(default)]
    pub row_index: usize,
    /// Participation type from Google Sheet column Y (e.g. "In-Person", "Online").
    #[serde(default)]
    pub participation_type: String,
    // Deposit fields
    #[serde(default)]
    pub deposit_status: Option<String>,
    #[serde(default)]
    pub deposit_amount: Option<String>,
    #[serde(default)]
    pub deposit_tx_signature: Option<String>,
    #[serde(default)]
    pub deposit_verified: Option<String>,
    // NFT field
    #[serde(default)]
    pub nft_proof_url: Option<String>,
    // Refund fields
    #[serde(default)]
    pub refund_status: Option<String>,
    #[serde(default)]
    pub refund_link: Option<String>,
}

/// Lightweight attendee summary for list views.
/// Omits `claim_token` (only needed for single-attendee detail).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct AttendeeListItem {
    #[serde(default)]
    pub api_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub ticket_name: String,
    #[serde(default)]
    pub approval_status: CheckInStatus,
    #[serde(default)]
    pub checked_in_at: Option<String>,
    #[serde(default)]
    pub checked_in_by: Option<String>,
    #[serde(default)]
    pub qr_code_url: Option<String>,
    #[serde(default)]
    pub row_index: usize,
    /// Participation type from Google Sheet column Y (e.g. "In-Person", "Online").
    #[serde(default)]
    pub participation_type: String,
    // Deposit fields
    #[serde(default)]
    pub deposit_status: Option<String>,
    #[serde(default)]
    pub deposit_amount: Option<String>,
    #[serde(default)]
    pub deposit_tx_signature: Option<String>,
    #[serde(default)]
    pub deposit_verified: Option<String>,
    // NFT field
    #[serde(default)]
    pub nft_proof_url: Option<String>,
    // Refund fields
    #[serde(default)]
    pub refund_status: Option<String>,
    #[serde(default)]
    pub refund_link: Option<String>,
    /// Rolling THB deposit credit the attendee holds (org-scoped), annotated by
    /// the backend list handler. 0 when none. Gates the "Apply Credit" button.
    #[serde(default)]
    pub credit_thb: i64,
    /// Whether the attendee got in by spending rolling credit at this event.
    /// Drives the "Credit ✓" badge (distinct from cash "Deposit ✓").
    #[serde(default)]
    pub used_credit: bool,
    /// `"cash"` | `"credit"` | `"comp"` — how the THB deposit was settled.
    /// `None` when there is no THB deposit row. See `.issues/137`.
    #[serde(default)]
    pub thb_source: Option<String>,
    #[serde(default)]
    pub thb_verified: bool,
    /// What the registrant answered when asked whether they can still come
    /// (migration 0052). `None` = not asked or no answer yet.
    #[serde(default)]
    pub attendance_answer: Option<event_checkin_domain::models::attendee::AttendanceAnswer>,
    /// Rows in this event that share a name, wallet or handle under another
    /// email (plan 025 §7.9). Empty when none.
    #[serde(default)]
    pub possible_duplicates: Vec<event_checkin_domain::models::attendee::DuplicateMatch>,
    #[serde(default)]
    pub thb_refunded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentCheckIn {
    pub api_id: String,
    pub name: String,
    pub checked_in_at: String,
    #[serde(default)]
    pub checked_in_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StatsResponse {
    #[serde(default)]
    pub total_approved: usize,
    #[serde(default)]
    pub total_checked_in: usize,
    #[serde(default)]
    pub total_remaining: usize,
    #[serde(default)]
    pub check_in_percentage: f64,
    #[serde(default)]
    pub recent_check_ins: Vec<RecentCheckIn>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AttendeesData {
    #[serde(default)]
    pub attendees: Vec<AttendeeListItem>,
    #[serde(default)]
    pub stats: StatsResponse,
    /// Offset of the next page, to pass back as `cursor`.
    #[serde(default)]
    pub next_cursor: Option<usize>,
    /// Whether more pages exist beyond this response.
    #[serde(default)]
    pub has_more: bool,
}

/// Eligible rollover target event info (returned when attendee has a verified USDC deposit on a past event).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RolloverTargetEvent {
    pub event_id: String,
    pub event_name: String,
    pub event_slug: String,
    pub deposit_amount_usdc: u64,
}

/// Deposit status info (optional — only for events with deposit enabled).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DepositInfo {
    pub method: DepositMethod,
    pub verified: bool,
    pub currency: String,
    /// Whether THB refund has been processed.
    #[serde(default)]
    pub refunded: bool,
    /// URL of the refund transfer receipt (organizer-uploaded proof).
    #[serde(default)]
    pub refund_proof_url: Option<String>,
    /// When the refund was recorded (RFC 3339); absent on older workers.
    #[serde(default)]
    pub refunded_at: Option<String>,
    /// Whether the attendee converted this deposit to rolling credit for future
    /// events (distinct from `refunded`). Drives the HoldDepositCard's
    /// already-held state and hides the CTA on reload (Issue #061 idempotency).
    #[serde(default)]
    pub held_as_credit: bool,
    /// Signature of the on-chain refund of a USDC deposit (.issues/199).
    #[serde(default)]
    pub refund_tx: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AttendeeData {
    #[serde(default)]
    pub attendee: AttendeeResponse,
    #[serde(default)]
    pub qr_image: Option<String>,
    #[serde(default)]
    pub is_checked_in: bool,
    #[serde(default)]
    pub is_approved: bool,
    /// Whether the attendee is in-person (from backend `is_in_person()`).
    #[serde(default)]
    pub is_in_person: bool,
    /// Raw participation type string from backend.
    #[serde(default)]
    pub participation_type: String,
    /// Deposit status info (present when event has deposit enabled).
    #[serde(default)]
    pub deposit_info: Option<DepositInfo>,
    /// Event end timestamp in ms — used for online claim countdown.
    #[serde(default)]
    pub event_end_ms: i64,
    /// Event name.
    #[serde(default)]
    pub event_name: String,
    /// Event start timestamp in ms.
    #[serde(default)]
    pub event_start_ms: i64,
    /// Whether the attendee has already claimed their NFT.
    #[serde(default)]
    pub claimed: bool,
    /// Claimed NFT asset ID (for explorer links).
    #[serde(default)]
    pub claimed_asset_id: Option<String>,
    /// Solana cluster for explorer links (e.g. "devnet", "mainnet-beta").
    #[serde(default)]
    pub cluster: Option<String>,
    /// Event format (in_person, online, hybrid).
    #[serde(default)]
    pub event_format: String,
    /// YouTube/livestream URL for the event.
    #[serde(default)]
    pub video_url: String,
    /// External event page URL (sessions, slides, etc.).
    #[serde(default)]
    pub event_link: String,
    /// Event location (venue name, address, or "Online").
    #[serde(default)]
    pub event_location: String,
    /// Venue map link (https only, sanitized by the Worker). Empty = no link.
    #[serde(default)]
    pub event_location_map_url: String,
    /// The Ontime room's attendee feed (plan 050). Empty = no live card.
    #[serde(default)]
    pub event_ontime_feed_url: String,
    /// Whether the event issues the NFT badge (migration 0068). Off hides the
    /// claim card. Absent or `null` = on, as every event was before the switch.
    #[serde(
        default = "default_true",
        deserialize_with = "event_checkin_domain::models::event::null_as_true"
    )]
    pub nft_badge_enabled: bool,
    /// The venue needs this person's real full name and none is on file yet
    /// (migration 0069). The name itself is never sent.
    #[serde(default)]
    pub legal_name_needed: bool,
    /// Event tagline / subtitle.
    #[serde(default)]
    pub event_tagline: String,
    /// Organizer's announcement for this attendee's ticket page (migration
    /// 0049). The Worker already picked the in-person or online variant to
    /// match `is_in_person`, so there is only ever one here. Empty = no card.
    ///
    /// Plain text. Rendered with line breaks preserved and bare URLs turned
    /// into links — never through `inner_html`.
    #[serde(default)]
    pub ticket_note: String,
    /// Organizer's postponed notice (migration 0053), sent to every audience.
    /// Empty = not postponed. Plain text, rendered by
    /// `components::postponed_banner` and never through `inner_html`.
    #[serde(default)]
    pub postponed_note: String,
    /// NFT badge image URL.
    #[serde(default)]
    pub nft_image_url: String,
    /// Whether deposit is enabled for this event.
    #[serde(default)]
    pub deposit_enabled: bool,
    /// Deposit deadline in hours after registration.
    #[serde(default)]
    pub deposit_deadline_hours: Option<u32>,
    /// Deposit amount in USDC (smallest unit, e.g. 15000000 = 15 USDC).
    #[serde(default)]
    pub deposit_amount_usdc: u64,
    /// Deposit amount in THB.
    #[serde(default)]
    pub deposit_amount_thb: u64,
    /// Whether the deposit deadline has expired for this attendee.
    #[serde(default)]
    pub deadline_expired: bool,
    /// The event is over (status or end time): no deposit can be paid now.
    #[serde(default)]
    pub event_over: bool,
    /// Whether in-person spots are still available (for reclaim flow).
    #[serde(default)]
    pub in_person_available: Option<bool>,
    /// Event slug for navigation.
    #[serde(default)]
    pub event_slug: String,
    /// Event ID (for rollover and other API calls).
    #[serde(default)]
    pub event_id: String,
    /// Eligible rollover target event (present when attendee has verified USDC deposit on a past event).
    #[serde(default)]
    pub rollover_target_event: Option<RolloverTargetEvent>,
    /// Refund link filled in by organizer (e.g., bank transfer receipt link).
    #[serde(default)]
    pub refund_link: Option<String>,
    /// Escrow status (none, initialized, deactivated, closed, cancelled).
    #[serde(default)]
    pub escrow_status: String,
    /// Whether quiz-gated claiming is enabled for this event.
    #[serde(default)]
    pub quiz_enabled: bool,
    /// Community/social links for the event.
    #[serde(default)]
    pub community_links: Vec<CommunityLink>,
    /// Organization calendar subscribe URL (Google Calendar embed URL).
    /// Empty = no calendar link shown.
    #[serde(default)]
    pub calendar_subscribe_url: String,
    /// Short booking code printed under the QR as `Nº XXXXXX` (.issues/178).
    /// Empty = none yet. Not a credential: only the staff scanner's
    /// event-scoped lookup accepts it.
    #[serde(default)]
    pub display_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CheckInData {
    #[serde(default)]
    pub api_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub checked_in_at: String,
    #[serde(default)]
    pub checked_in_by: String,
    #[serde(default)]
    pub claim_token: Option<String>,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct QrGenerationDetail {
    #[serde(default)]
    pub api_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub qr_code_url: String,
    #[serde(default)]
    pub status: QrGenerationStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GenerateQrData {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub generated: usize,
    #[serde(default)]
    pub skipped: usize,
    #[serde(default)]
    pub details: Vec<QrGenerationDetail>,
}
