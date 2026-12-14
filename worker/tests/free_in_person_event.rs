//! A free event with an in-person track keeps its deposit off.
//!
//! The admin form sends `event_format` with every save. `apply_update` used
//! to turn deposits on for any in-person format, so switching the deposit
//! off held only until the next save (found 2026-12-13 on a free lunch
//! meetup), and left the event deposit-required with an amount of 0.

use event_checkin_domain::models::event::{EventConfig, EventFormat, UpdateEventRequest};
use event_checkin_worker::event_store::apply_update;

fn config(format: EventFormat, deposit_enabled: bool) -> EventConfig {
    let json = r#"{"id":"x","name":"E","slug":"x","tagline":"","link":"","status":"draft","event_start_ms":0,"event_end_ms":0,"sheet_id":"","sheet_name":"","staff_sheet_name":"","created_at":"","updated_at":""}"#;
    let mut c: EventConfig = serde_json::from_str(json).expect("minimal EventConfig");
    c.event_format = format;
    c.deposit_enabled = deposit_enabled;
    c.deposit_amount_thb = u64::from(deposit_enabled);
    c
}

#[test]
fn a_form_save_does_not_turn_the_deposit_back_on() {
    let mut c = config(EventFormat::InPerson, false);
    // What the form sends: the format, and the switch as the organizer left it.
    let req = UpdateEventRequest {
        event_format: Some(EventFormat::InPerson),
        deposit_enabled: Some(false),
        deposit_amount_thb: Some(0),
        ..Default::default()
    };
    apply_update(&mut c, &req).expect("update");
    assert!(!c.deposit_enabled);
    assert_eq!(c.deposit_amount_thb, 0);
}

#[test]
fn the_format_alone_does_not_re_enable_a_free_event() {
    for format in [EventFormat::InPerson, EventFormat::Hybrid] {
        let mut c = config(EventFormat::InPerson, false);
        let req = UpdateEventRequest {
            event_format: Some(format),
            ..Default::default()
        };
        apply_update(&mut c, &req).expect("update");
        assert!(!c.deposit_enabled, "still an in-person event, still free");
    }
}

#[test]
fn gaining_an_in_person_track_turns_deposits_on_unless_told_otherwise() {
    let mut c = config(EventFormat::Online, false);
    let req = UpdateEventRequest {
        event_format: Some(EventFormat::InPerson),
        ..Default::default()
    };
    apply_update(&mut c, &req).expect("update");
    assert!(c.deposit_enabled, "the default for a new door is a deposit");

    let mut c = config(EventFormat::Online, false);
    let req = UpdateEventRequest {
        event_format: Some(EventFormat::Hybrid),
        deposit_enabled: Some(false),
        ..Default::default()
    };
    apply_update(&mut c, &req).expect("update");
    assert!(!c.deposit_enabled, "an explicit off wins");
}

#[test]
fn switching_a_paid_event_off_and_on_still_works() {
    let mut c = config(EventFormat::InPerson, true);
    let off = UpdateEventRequest {
        deposit_enabled: Some(false),
        deposit_amount_thb: Some(0),
        ..Default::default()
    };
    apply_update(&mut c, &off).expect("off");
    assert!(!c.deposit_enabled);
    let on = UpdateEventRequest {
        event_format: Some(EventFormat::InPerson),
        deposit_enabled: Some(true),
        deposit_amount_thb: Some(200),
        ..Default::default()
    };
    apply_update(&mut c, &on).expect("on");
    assert!(c.deposit_enabled);
    assert_eq!(c.deposit_amount_thb, 200);
}
