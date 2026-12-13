//! A free event with an in-person track: the form can say "no deposit", and
//! changing the format does not quietly take that back.

use event_checkin_frontend::api::EventFormat;

const SETTINGS: &str = include_str!("../src/pages/event_form/settings.rs");
const SAVE: &str = include_str!("../src/pages/event_form/save.rs");

#[test]
fn a_free_event_stays_free_between_in_person_and_hybrid() {
    use EventFormat::{Hybrid, InPerson, Online};
    assert!(!InPerson.deposit_after_change(&Hybrid, false));
    assert!(!Hybrid.deposit_after_change(&InPerson, false));
    assert!(InPerson.deposit_after_change(&Hybrid, true));
    // Re-selecting the same format is not a reason to switch it back on.
    assert!(!InPerson.deposit_after_change(&InPerson, false));
}

#[test]
fn online_has_no_deposit_and_gaining_a_door_turns_it_on() {
    use EventFormat::{Hybrid, InPerson, Online};
    assert!(!InPerson.deposit_after_change(&Online, true));
    assert!(Online.deposit_after_change(&InPerson, false));
    assert!(Online.deposit_after_change(&Hybrid, false));
}

#[test]
fn the_form_offers_the_switch_and_tells_the_server() {
    assert!(SETTINGS.contains("No deposit (free event)"));
    assert!(SETTINGS.contains("deposit_after_change("));
    // The old rule: any in-person format forces the deposit on.
    assert!(!SETTINGS.contains("f.deposit_enabled = fmt.has_in_person()"));
    // Create must say so explicitly; the server defaults in-person to on.
    assert!(SAVE.contains("no_deposit: !current_form.deposit_enabled"));
}
