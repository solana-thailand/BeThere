//! Cancel on chain (.issues/199): which escrow status moves the event store
//! accepts, what a cancel confirm writes, and that only the chain-verified
//! confirm can record Cancelled.

use event_checkin_domain::escrow_schedule::cancelled_times_ms;
use event_checkin_domain::models::event::{EscrowStatus, EventConfig, UpdateEventRequest};
use event_checkin_worker::event_store::apply_update;

const NOW: i64 = 1_797_600_000_000;
const HOUR: i64 = 3_600_000;

fn config(status: EscrowStatus) -> EventConfig {
    let json = r#"{"id":"x","name":"E","slug":"x","tagline":"","link":"","status":"active","event_start_ms":0,"event_end_ms":0,"sheet_id":"","sheet_name":"","staff_sheet_name":"","created_at":"","updated_at":""}"#;
    let mut c: EventConfig = serde_json::from_str(json).expect("minimal EventConfig");
    c.escrow_status = status;
    c.event_start_ms = NOW + 20 * HOUR;
    c.event_end_ms = NOW + 22 * HOUR;
    c.refund_deadline_hours = 1;
    c
}

fn to(status: EscrowStatus) -> UpdateEventRequest {
    UpdateEventRequest {
        escrow_status: Some(status),
        ..Default::default()
    }
}

#[test]
fn an_open_escrow_can_become_cancelled_and_then_closed() {
    for from in [EscrowStatus::Initialized, EscrowStatus::Deactivated] {
        let mut c = config(from.clone());
        apply_update(&mut c, &to(EscrowStatus::Cancelled)).expect("open -> cancelled");
        apply_update(&mut c, &to(EscrowStatus::Closed)).expect("cancelled -> closed");
    }
}

#[test]
fn nothing_else_becomes_cancelled() {
    for from in [EscrowStatus::None, EscrowStatus::Closed] {
        let mut c = config(from.clone());
        assert!(
            apply_update(&mut c, &to(EscrowStatus::Cancelled)).is_err(),
            "{from}"
        );
    }
}

#[test]
fn the_cancel_confirm_write_is_accepted_and_ends_the_event_now() {
    let mut c = config(EscrowStatus::Initialized);
    let (start, end) = cancelled_times_ms(c.event_start_ms, c.event_end_ms, NOW);
    let req = UpdateEventRequest {
        escrow_status: Some(EscrowStatus::Cancelled),
        event_start_ms: Some(start),
        event_end_ms: Some(end),
        ..Default::default()
    };
    apply_update(&mut c, &req).expect("confirm-cancel write");
    assert_eq!(c.event_end_ms, NOW);
    assert!(c.event_start_ms < c.event_end_ms);
    // refunds stay open long after the old deadline: cancel has none
    assert!(c.is_refund_eligible(NOW + 365 * 24 * HOUR));
    let open = config(EscrowStatus::Initialized);
    assert!(!open.is_refund_eligible(NOW + 365 * 24 * HOUR));
}

/// PUT /api/events must not record Cancelled: only /escrow/confirm-cancel,
/// which reads the chain, may.
#[test]
fn the_event_put_refuses_cancelled() {
    let src = include_str!("../src/handlers/events/update.rs");
    let guard = src
        .find("body.escrow_status == Some(event_checkin_domain::models::event::EscrowStatus::Cancelled)")
        .expect("PUT /api/events refuses escrow_status Cancelled");
    let role_check = src.find("role < crate::auth::UserRole::Organizer").unwrap();
    let write = src
        .find("crate::event_store::apply_update_checked(")
        .expect("the PUT applies the update via apply_update_checked");
    assert!(
        role_check < guard && guard < write,
        "the refusal runs before the write"
    );
    let confirm = include_str!("../src/handlers/deposit/escrow/schedule.rs");
    let checks_chain = confirm
        .find(".is_cancelled()")
        .expect("confirm reads the chain");
    let writes = confirm
        .rfind("escrow_status: Some(EscrowStatus::Cancelled)")
        .unwrap();
    assert!(
        checks_chain < writes,
        "the confirm checks the chain before writing Cancelled"
    );
}
