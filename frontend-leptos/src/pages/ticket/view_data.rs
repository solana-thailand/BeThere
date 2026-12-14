//! Shared data struct for ticket page view components.

use crate::api;
use crate::utils;

/// Pre-computed fields extracted from `AttendeeData`, shared across online/in-person views.
/// Avoids duplicating the 30+ `let` bindings in each view branch.
#[derive(Clone)]
pub struct TicketViewData {
    /// The check-in happened while this ticket was open (the poll saw it flip):
    /// the stamp lands and the person drops onto the seat. A ticket that loads
    /// already checked in shows the stamp still (plan 046 Phase 2).
    pub stamp_live: bool,
    // QR
    pub qr_image: Option<String>,
    pub has_qr: bool,
    /// Booking code shown under the QR (.issues/178). Empty = not shown.
    pub display_code: String,

    // Attendee
    pub name: String,
    pub ticket_name: String,
    pub participation: String,
    pub masked_email: String,
    pub api_id: String,
    pub claim_token: Option<String>,

    // Status
    pub is_checked_in: bool,
    pub is_approved: bool,
    pub claimed: bool,
    pub claimed_asset_id: Option<String>,
    pub cluster: Option<String>,

    // Check-in detail
    pub checked_in_at: Option<String>,
    pub checked_in_by: Option<String>,

    // Claim
    pub claim_href: String,
    pub has_claim: bool,
    /// The event issues the NFT badge (migration 0068); off hides the claim card.
    pub nft_badge_enabled: bool,
    /// Ask for the real full name the venue needs (migration 0069).
    pub legal_name_needed: bool,
    /// Event slug, for the real-name save call.
    pub event_slug: String,

    // Deposit
    pub deposit_enabled: bool,
    pub deposit_deadline_hours: Option<u32>,
    pub deposit_amount_thb: u64,
    pub deposit_amount_usdc: u64,
    pub deadline_expired: bool,
    /// The event is over: no deposit asks, no check-in polling (.issues/193).
    pub event_over: bool,
    pub in_person_available: Option<bool>,
    pub refund_link: Option<String>,
    pub deposit_info: Option<api::DepositInfo>,
    /// On-chain signature of a verified USDC deposit, for an explorer link.
    pub deposit_tx: Option<String>,
    pub escrow_status: String,
    pub escrow_closed: bool,

    // Event
    pub is_online: bool,
    /// Organizer announcement for this attendee, already matched to
    /// `is_online` by the Worker. Empty = no announcement card.
    pub ticket_note: String,
    pub event_start_ms: i64,
    pub event_end_ms: i64,
    pub event_name: String,
    pub video_url: String,
    pub has_video: bool,
    pub event_link: String,
    pub event_location: String,
    pub event_location_map_url: String,
    pub event_ontime_feed_url: String,
    pub event_tagline: String,
    pub nft_image_url: String,
    pub is_in_person: bool,

    // Deposit href
    pub deposit_href: String,

    // Event ID (source event for rollover)
    pub event_id: String,

    // Rollover
    pub rollover_target_event: Option<crate::api::RolloverTargetEvent>,

    // Orb link
    pub orb_link: Option<String>,

    // Quest
    pub quiz_enabled: bool,

    // Community
    pub community_links: Vec<crate::api::CommunityLink>,

    // Calendar
    pub calendar_subscribe_url: String,
}

impl TicketViewData {
    /// Build from API response data.
    pub fn from_data(data: &api::AttendeeData) -> Self {
        let claim_href = data
            .attendee
            .claim_token
            .as_ref()
            .filter(|t| !t.is_empty())
            .map(|t| format!("/claim/{t}"))
            .unwrap_or_default();
        let has_claim = !claim_href.is_empty();

        let escrow_status = data.escrow_status.clone();
        let escrow_closed = escrow_status == "closed"
            || escrow_status == "cancelled"
            || escrow_status == "deactivated";

        let orb_link = data.claimed_asset_id.as_ref().and_then(|id| {
            let c = data.cluster.as_deref().unwrap_or("devnet");
            if id.is_empty() {
                None
            } else {
                Some(utils::orb_nft_url(id, c))
            }
        });

        let is_online = !data.is_in_person;

        Self {
            stamp_live: false,
            qr_image: data.qr_image.clone(),
            has_qr: data.qr_image.is_some(),
            display_code: data.display_code.clone(),
            name: data.attendee.name.clone(),
            ticket_name: data.attendee.ticket_name.clone(),
            participation: data.participation_type.clone(),
            masked_email: data.attendee.email.clone(),
            api_id: data.attendee.api_id.clone(),
            claim_token: data.attendee.claim_token.clone(),
            is_checked_in: data.is_checked_in,
            is_approved: data.is_approved,
            claimed: data.claimed,
            claimed_asset_id: data.claimed_asset_id.clone(),
            cluster: data.cluster.clone(),
            checked_in_at: data.attendee.checked_in_at.clone(),
            checked_in_by: data.attendee.checked_in_by.clone(),
            claim_href,
            has_claim,
            nft_badge_enabled: data.nft_badge_enabled,
            legal_name_needed: data.legal_name_needed,
            event_slug: data.event_slug.clone(),
            deposit_enabled: data.deposit_enabled,
            deposit_deadline_hours: data.deposit_deadline_hours,
            deposit_amount_thb: data.deposit_amount_thb,
            deposit_amount_usdc: data.deposit_amount_usdc,
            deadline_expired: data.deadline_expired,
            event_over: data.event_over,
            in_person_available: data.in_person_available,
            refund_link: data.refund_link.clone(),
            deposit_info: data.deposit_info.clone(),
            deposit_tx: deposit_tx_for_link(
                data.deposit_info.as_ref(),
                data.attendee.deposit_tx_signature.as_deref(),
            ),
            escrow_status,
            escrow_closed,
            is_online,
            ticket_note: data.ticket_note.clone(),
            event_start_ms: data.event_start_ms,
            event_end_ms: data.event_end_ms,
            event_name: data.event_name.clone(),
            video_url: data.video_url.clone(),
            has_video: !data.video_url.is_empty(),
            event_link: data.event_link.clone(),
            event_location: data.event_location.clone(),
            event_location_map_url: data.event_location_map_url.clone(),
            event_ontime_feed_url: data.event_ontime_feed_url.clone(),
            event_tagline: data.event_tagline.clone(),
            nft_image_url: data.nft_image_url.clone(),
            is_in_person: data.is_in_person,
            deposit_href: String::new(), // set after construction
            event_id: data.event_id.clone(),
            rollover_target_event: data.rollover_target_event.clone(),
            orb_link,
            quiz_enabled: data.quiz_enabled,
            community_links: data.community_links.clone(),
            calendar_subscribe_url: data.calendar_subscribe_url.clone(),
        }
    }
}

/// The deposit signature worth linking to an explorer: only a verified USDC
/// deposit has one of its own (THB is a bank slip, credit is a ledger move),
/// and only a base58 string of signature length is passed on.
pub fn deposit_tx_for_link(info: Option<&api::DepositInfo>, sig: Option<&str>) -> Option<String> {
    let info = info?;
    let sig = sig?.trim();
    match (info.method, info.verified) {
        (api::DepositMethod::Usdc, true) => {}
        _ => return None,
    }
    let base58 = sig
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() && !matches!(b, b'0' | b'O' | b'I' | b'l'));
    match (base58, sig.len()) {
        (true, 64..=88) => Some(sig.to_string()),
        _ => None,
    }
}

/// An ISO check-in timestamp in the attendee's language (`utils` owns the
/// format). Unparseable input is shown as it came. Call it inside a view
/// closure so it re-renders on a language switch.
pub fn format_check_in_time(iso: &str) -> String {
    let ms = js_sys::Date::parse(iso);
    match ms.is_nan() {
        true => iso.to_string(),
        false => utils::format_event_datetime(ms as i64),
    }
}
