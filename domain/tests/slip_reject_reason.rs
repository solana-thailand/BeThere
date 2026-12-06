//! The reject reason an organizer picks travels to the attendee as a fixed
//! code, survives values a newer worker adds, and shows only while the slip
//! stands rejected.

use event_checkin_domain::models::deposit::{
    DepositMethod, DepositStatus, SlipRejectReason, VerifySlipRequest,
};

fn status(rejected: bool, reason: Option<SlipRejectReason>) -> DepositStatus {
    DepositStatus {
        attendee_id: "a1".into(),
        event_id: "e1".into(),
        method: DepositMethod::Thb,
        amount: 300,
        currency: "THB".into(),
        tx_signature: None,
        verified: false,
        deposited_at: "2026-12-06T00:00:00Z".into(),
        wallet_address: None,
        deposit_order: 1,
        refundable: true,
        rejected,
        reject_reason: reason,
    }
}

#[test]
fn every_reason_round_trips_through_its_wire_form() {
    for reason in SlipRejectReason::ALL {
        assert_eq!(SlipRejectReason::parse(reason.as_str()), reason);
        let json = serde_json::to_string(&reason).unwrap();
        assert_eq!(json, format!("\"{}\"", reason.as_str()));
        assert_eq!(
            serde_json::from_str::<SlipRejectReason>(&json).unwrap(),
            reason
        );
    }
}

#[test]
fn an_unknown_reason_reads_as_other_instead_of_failing() {
    assert_eq!(
        SlipRejectReason::parse("bank_was_closed"),
        SlipRejectReason::Other
    );
    assert_eq!(
        serde_json::from_str::<SlipRejectReason>("\"bank_was_closed\"").unwrap(),
        SlipRejectReason::Other
    );
    let raw = r#"{"attendee_id":"a1","event_id":"e1","method":"thb","amount":300,
        "currency":"THB","verified":false,"deposited_at":"x","rejected":true,
        "reject_reason":"bank_was_closed"}"#;
    let s: DepositStatus = serde_json::from_str(raw).unwrap();
    assert_eq!(s.shown_reject_reason(), Some(SlipRejectReason::Other));
}

#[test]
fn the_reason_shows_only_while_rejected() {
    let wrong = Some(SlipRejectReason::WrongAmount);
    assert_eq!(status(true, wrong).shown_reject_reason(), wrong);
    // Re-uploaded: `rejected` cleared, the old reason still stored.
    assert_eq!(status(false, wrong).shown_reject_reason(), None);
    assert_eq!(status(true, None).shown_reject_reason(), None);
}

#[test]
fn older_rows_and_clients_without_a_reason_still_parse() {
    let raw = r#"{"attendee_id":"a1","event_id":"e1","method":"thb","amount":300,
        "currency":"THB","verified":false,"deposited_at":"x","rejected":true}"#;
    let s: DepositStatus = serde_json::from_str(raw).unwrap();
    assert_eq!(s.reject_reason, None);
    assert!(!serde_json::to_string(&s).unwrap().contains("reject_reason"));

    let req: VerifySlipRequest =
        serde_json::from_str(r#"{"event_id":"e1","attendee_id":"a1","approved":false}"#).unwrap();
    assert_eq!(req.reject_reason, None);
    let req: VerifySlipRequest = serde_json::from_str(
        r#"{"event_id":"e1","attendee_id":"a1","approved":false,"reject_reason":"unreadable"}"#,
    )
    .unwrap();
    assert_eq!(req.reject_reason, Some(SlipRejectReason::Unreadable));
}
