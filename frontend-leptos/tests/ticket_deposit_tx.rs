//! The ticket links a verified USDC deposit to its on-chain transaction
//! (.issues/199): attendees could pay but not see the payment on an explorer.

use std::path::PathBuf;

use event_checkin_frontend::api::{DepositInfo, DepositMethod};
use event_checkin_frontend::pages::ticket::view_data::deposit_tx_for_link;

const SIG: &str =
    "66pceQAMsrZ3TbrXKQnxfrJKLhvbnKFxtT2zKD1HFWZBAYfJJi5Y9xQxwmMEk5qe1ADiWWoXVWFaWFYFynWvNbAx";

fn info(method: DepositMethod, verified: bool) -> DepositInfo {
    DepositInfo {
        method,
        verified,
        currency: "USDC".to_string(),
        refunded: false,
        refund_proof_url: None,
        refunded_at: None,
        held_as_credit: false,
        refund_tx: None,
    }
}

#[test]
fn a_verified_usdc_deposit_gets_its_signature() {
    let got = deposit_tx_for_link(Some(&info(DepositMethod::Usdc, true)), Some(SIG));
    assert_eq!(got.as_deref(), Some(SIG));
}

#[test]
fn unverified_thb_and_credit_deposits_get_no_link() {
    for (method, verified) in [
        (DepositMethod::Usdc, false),
        (DepositMethod::Thb, true),
        (DepositMethod::CreditUsdc, true),
        (DepositMethod::CreditThb, true),
    ] {
        assert_eq!(
            deposit_tx_for_link(Some(&info(method, verified)), Some(SIG)),
            None,
            "{method:?} verified={verified}"
        );
    }
    assert_eq!(deposit_tx_for_link(None, Some(SIG)), None);
}

#[test]
fn only_a_signature_shaped_string_is_linked() {
    let usdc = info(DepositMethod::Usdc, true);
    for bad in [
        "",
        "   ",
        "abc",
        "slip-2026-12-14.jpg",
        &format!("{SIG}0"),
        &SIG.replace('6', "0"),
    ] {
        assert_eq!(deposit_tx_for_link(Some(&usdc), Some(bad)), None, "{bad}");
    }
    assert_eq!(deposit_tx_for_link(Some(&usdc), None), None);
}

#[test]
fn the_in_person_ticket_passes_the_signature_to_the_verified_card() {
    let src = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/pages/ticket/in_person_view.rs"),
    )
    .expect("read in_person_view.rs");
    assert!(src.contains("<DepositVerifiedCard tx=deposit_tx.clone() />"));
}
