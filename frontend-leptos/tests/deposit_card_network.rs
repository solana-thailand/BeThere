//! The public deposit card names a test network and links the faucet
//! (.issues/199): a devnet escrow used to show "Solana USDC" with nothing
//! saying it was a test token, and the refund line read "1 hours".

use std::path::PathBuf;

use event_checkin_frontend::i18n::Locale;
use event_checkin_frontend::pages::public_event::types::{
    format_refund_deadline, test_network_label,
};

#[test]
fn test_networks_are_named_and_mainnet_is_not() {
    assert_eq!(test_network_label(Some("devnet")), Some("Devnet"));
    assert_eq!(test_network_label(Some("testnet")), Some("Testnet"));
    assert_eq!(test_network_label(Some("localnet")), Some("Localnet"));
    assert_eq!(test_network_label(Some("mainnet-beta")), None);
}

#[test]
fn a_worker_that_does_not_say_is_not_called_a_test_network() {
    assert_eq!(test_network_label(None), None);
    assert_eq!(test_network_label(Some("")), None);
}

#[test]
fn one_hour_is_singular_in_both_languages() {
    assert_eq!(format_refund_deadline(1, Locale::en), "1 hour");
    assert_eq!(format_refund_deadline(1, Locale::th), "1 ชั่วโมง");
    assert_eq!(format_refund_deadline(2, Locale::en), "2 hours");
    assert_eq!(format_refund_deadline(168, Locale::en), "1 week");
}

#[test]
fn the_card_links_the_faucet_only_through_the_test_network_branch() {
    let src = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/pages/public_event/deposit_section.rs"),
    )
    .expect("deposit_section.rs");
    assert!(src.contains("test_network_label(data.escrow_cluster.as_deref())"));
    // The link carries the page back (`/sandbox?back=…#faucet`, the lunch,
    // 2026-12-15): tests/deposit_shortfall.rs pins its shape.
    assert!(src.contains("href=crate::pages::sandbox::faucet_only::faucet_href_here()"));
    assert_eq!(
        src.matches("\"Solana USDC\"").count(),
        1,
        "the plain label is only the mainnet fallback"
    );
}

#[test]
fn the_faucet_panel_takes_only_solana_shaped_addresses() {
    use event_checkin_frontend::pages::sandbox::faucet_only::{FAUCET_ANCHOR, looks_like_address};
    assert!(looks_like_address(
        "AqdrF1bMEayzZC72R7SxsC2KFqybT5rHPYswkFWe5Mkn"
    ));
    assert!(looks_like_address(
        "  4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU \n"
    ));
    assert!(!looks_like_address(""));
    assert!(!looks_like_address("0xAbC123")); // an EVM address
    assert!(!looks_like_address(
        "AqdrF1bMEayzZC72R7SxsC2KFqybT5rHPYswkFWe5Mk0"
    )); // 0 is not base58
    assert_eq!(
        FAUCET_ANCHOR, "faucet",
        "the event card links /sandbox#faucet"
    );
}
