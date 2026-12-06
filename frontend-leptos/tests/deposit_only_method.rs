//! With one payment method the deposit page opens it straight away; with two
//! (or none) the attendee chooses.

use event_checkin_frontend::pages::deposit::types::{PaymentChoice, only_method};

#[test]
fn promptpay_only_opens_promptpay() {
    // Cinema Prompt: ฿300, no USDC escrow.
    assert_eq!(only_method(300, false), Some(PaymentChoice::Thb));
}

#[test]
fn usdc_only_opens_usdc() {
    assert_eq!(only_method(0, true), Some(PaymentChoice::Usdc));
}

#[test]
fn two_methods_or_none_ask_the_attendee() {
    assert_eq!(only_method(300, true), None);
    assert_eq!(only_method(0, false), None);
}
