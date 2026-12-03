//! Screens for events run by outside organizations: the per-event NFT badge
//! switch on the ticket, the super-admin organization controls, and the
//! marketing checkbox that names who will send the emails.

use event_checkin_frontend::api::{AttendeeData, EventDetail, OrgOption};
use event_checkin_frontend::i18n::Locale;
use event_checkin_frontend::pages::admin_orgs::{org_update_request, owner_emails_from_text};
use event_checkin_frontend::pages::event_form::organization_change;
use event_checkin_frontend::pages::public_event::attribution::marketing_consent_text;
use serde_json::{Value, json};

fn src(rel: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{rel} is unreadable: {e}"))
}

// ── NFT badge switch ────────────────────────────────────────────────────────

fn attendee_data(badge: Option<Value>) -> AttendeeData {
    let mut json = json!({ "attendee": { "api_id": "a1", "name": "N" } });
    if let Some(v) = badge {
        json["nft_badge_enabled"] = v;
    }
    serde_json::from_value(json).expect("ticket payload parses")
}

/// A Worker that predates the switch sends no key; a stray `null` must not
/// fail the whole ticket page (.issues/133). Both mean "badge on".
#[test]
fn the_ticket_reads_a_missing_or_null_switch_as_on() {
    assert!(attendee_data(None).nft_badge_enabled);
    assert!(attendee_data(Some(Value::Null)).nft_badge_enabled);
    assert!(!attendee_data(Some(json!(false))).nft_badge_enabled);
}

#[test]
fn the_event_form_reads_a_missing_or_null_switch_as_on() {
    let detail: EventDetail = serde_json::from_value(json!({ "id": "e" })).unwrap();
    assert!(detail.nft_badge_enabled);
    let detail: EventDetail =
        serde_json::from_value(json!({ "id": "e", "nft_badge_enabled": null })).unwrap();
    assert!(detail.nft_badge_enabled);
}

/// The claim card on the in-person ticket needs the switch; so does the
/// online one. A claimed badge still shows either way.
#[test]
fn both_ticket_views_hide_the_claim_card_when_the_badge_is_off() {
    let in_person = src("src/pages/ticket/in_person_view.rs");
    assert!(
        in_person.contains("is_checked_in && !claimed && has_claim && nft_badge_enabled"),
        "in_person_view.rs: the claim CTA no longer checks nft_badge_enabled"
    );
    let online = src("src/pages/ticket/online_view.rs");
    let off = online
        .find("} else if !nft_badge_enabled {")
        .expect("online_view.rs: no branch for an event without a badge");
    let cta = online
        .find("<ClaimActionCard")
        .expect("online_view.rs: ClaimActionCard is gone");
    assert!(
        off < cta,
        "online_view.rs: the no-badge branch must come before the claim card"
    );
}

// ── Organization select in the event form ───────────────────────────────────

#[test]
fn the_event_form_sends_the_organization_only_when_it_changed() {
    assert_eq!(organization_change("", ""), None);
    assert_eq!(organization_change("cinema-prompt", "cinema-prompt"), None);
    assert_eq!(
        organization_change("cinema-prompt", " cinema-prompt "),
        None
    );
    assert_eq!(
        organization_change("", "cinema-prompt"),
        Some("cinema-prompt".to_string())
    );
    // Clearing it is a change too.
    assert_eq!(
        organization_change("cinema-prompt", ""),
        Some(String::new())
    );
}

#[test]
fn the_update_body_uses_the_change_check() {
    let save = src("src/pages/event_form/save.rs");
    assert!(
        save.contains("organization_id: organization_change("),
        "save.rs: the update must send organization_id only through organization_change"
    );
}

// ── Organizations section ────────────────────────────────────────────────────

#[test]
fn owner_emails_split_on_commas_and_lines() {
    assert_eq!(
        owner_emails_from_text(" A@x.com, b@y.com\n\n c@z.com ,"),
        vec!["a@x.com", "b@y.com", "c@z.com"]
    );
    assert!(owner_emails_from_text(" , \n").is_empty());
}

#[test]
fn an_org_edit_sends_only_what_changed() {
    let original = OrgOption {
        id: "cinema-prompt".into(),
        name: "Cinema Prompt".into(),
        owner_emails: vec!["owner@x.com".into()],
        contacts_sheet_id: String::new(),
    };
    assert!(org_update_request(&original, "Cinema Prompt", "Owner@x.com", "").is_none());

    let req = org_update_request(&original, "Cinema Prompt TH", "owner@x.com", "sheet-1").unwrap();
    assert_eq!(req.name.as_deref(), Some("Cinema Prompt TH"));
    assert_eq!(req.contacts_sheet_id.as_deref(), Some("sheet-1"));
    assert_eq!(req.owner_emails, None);

    let req = org_update_request(&original, "Cinema Prompt", "owner@x.com, two@x.com", "").unwrap();
    assert_eq!(req.name, None);
    assert_eq!(
        req.owner_emails,
        Some(vec!["owner@x.com".to_string(), "two@x.com".to_string()])
    );
}

/// The list reads the Worker's `OrganizationConfig`, which omits empty owners
/// and sheet ids.
#[test]
fn an_org_without_owners_or_sheet_still_parses() {
    let org: OrgOption = serde_json::from_value(json!({
        "id": "cinema-prompt", "name": "Cinema Prompt", "created_at": "t"
    }))
    .unwrap();
    assert!(org.owner_emails.is_empty() && org.contacts_sheet_id.is_empty());
}

// ── Marketing consent names the organizer ────────────────────────────────────

#[test]
fn the_marketing_consent_names_the_organizer() {
    let en = marketing_consent_text(Locale::en, " Cinema Prompt ");
    assert_eq!(
        en,
        "Email me about future events from Cinema Prompt (optional)."
    );
    let th = marketing_consent_text(Locale::th, "Cinema Prompt");
    assert!(th.contains("Cinema Prompt"), "{th}");
    assert!(!th.contains("{organizer}"), "{th}");
}

#[test]
fn without_an_organizer_the_wording_is_unchanged() {
    assert_eq!(
        marketing_consent_text(Locale::en, "  "),
        "Email me about future events (optional)."
    );
    assert_eq!(
        marketing_consent_text(Locale::th, ""),
        "ส่งอีเมลแจ้งข่าวงานครั้งต่อไปให้ฉัน (ไม่บังคับ)"
    );
}

#[test]
fn the_registration_form_uses_the_organizer_wording() {
    let form = src("src/pages/public_event/registration_form.rs");
    assert!(
        form.contains("marketing_consent_text("),
        "registration_form.rs: the marketing checkbox no longer names the organizer"
    );
}

#[test]
fn the_event_page_hides_the_badge_card_when_badges_are_off() {
    // The public payload carries the switch, and the "NFT Badge" reward card
    // on /e/{slug} is gated on it, not only on there being a badge image.
    let page: String = src("src/pages/public_event/page.rs")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        page.contains("let has_nft_image = !data.badge_image_url().is_empty();"),
        "the NFT Badge card must read the image through badge_image_url()"
    );
    // Absent or null reads as on, so an event cached before the switch, or
    // an older Worker, keeps today's page.
    let types: String = src("src/pages/public_event/types.rs")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        types.contains(r#"deserialize_with = "event_checkin_domain::models::event::null_as_true" )] pub nft_badge_enabled: bool"#),
        "PublicEventData.nft_badge_enabled must default to on for absent and null"
    );
    assert!(
        types.contains(
            r#"match self.nft_badge_enabled { true => &self.nft_image_url, false => "", }"#
        ),
        "badge_image_url() must return nothing when badges are off"
    );
}
