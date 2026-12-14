//! A USDC deposit refunded on chain reads as refunded on the ticket and the
//! deposit page (.issues/199): both kept offering "Claim Refund" after the
//! money was back, and a second press failed against the closed account.

use std::path::PathBuf;

use event_checkin_frontend::api::{DepositInfo, DepositStatusResponse};

fn source(rel: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

#[test]
fn the_ticket_reads_the_refund_signature_and_an_older_worker_still_parses() {
    let info: DepositInfo = serde_json::from_str(
        r#"{"method":"usdc","verified":true,"currency":"USDC","refunded":true,
            "refunded_at":"2026-12-14T04:45:53+00:00","refund_tx":"1EDuMkGw"}"#,
    )
    .expect("parse");
    assert!(info.refunded);
    assert_eq!(info.refund_tx.as_deref(), Some("1EDuMkGw"));

    let old: DepositInfo =
        serde_json::from_str(r#"{"method":"usdc","verified":true,"currency":"USDC"}"#)
            .expect("parse an older worker");
    assert_eq!(old.refund_tx, None);
}

#[test]
fn the_deposit_page_reads_the_refund_signature() {
    let base = r#""deposit_enabled":true,"deposit_amount_usdc":1000000,"deposit_amount_thb":0,"promptpay_id":"","status":null"#;
    let with: DepositStatusResponse =
        serde_json::from_str(&format!(r#"{{{base},"usdc_refund_tx":"1EDuMkGw"}}"#)).expect("parse");
    assert_eq!(with.usdc_refund_tx.as_deref(), Some("1EDuMkGw"));
    let without: DepositStatusResponse =
        serde_json::from_str(&format!("{{{base}}}")).expect("parse an older worker");
    assert_eq!(without.usdc_refund_tx, None);
}

#[test]
fn the_deposit_page_checks_the_refund_before_offering_one() {
    let src = source("src/pages/deposit/already_deposited.rs");
    let refunded = src
        .find("if let Some(sig) = usdc_refund_tx")
        .expect("refunded branch");
    let claim = src.find("deposit.claim_refund").expect("claim button");
    assert!(
        refunded < claim,
        "the refunded state must win over the claim button"
    );
}

#[test]
fn the_ticket_refund_card_links_the_refund() {
    let view = source("src/pages/ticket/in_person_view.rs");
    assert!(view.contains("refund_tx=dep.refund_tx.clone()"));
    let card = source("src/pages/ticket/action_cards.rs");
    assert!(card.contains("deposit.view_refund_solscan"));
}
