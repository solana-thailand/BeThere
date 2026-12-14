//! Unit tests for the on-chain USDC refund check (.issues/199). Fixtures
//! follow the staging rehearsal refund of 2026-12-14: the attendee's token
//! account went 183 → 184 USDC and the escrow vault 1 → 0.

use super::refund_seen::{refund_paid_to_wallet, successful_signatures};
use serde_json::json;

const WALLET: &str = "AqdrF1bMEayzZC72R7SxsC2KFqybT5rHPYswkFWe5Mkn";
const ESCROW: &str = "U4yxqVeNrRKaG79TRMB17CFAgiLvA4AsDU3YYBEPgo8";
const ONE_USDC: u64 = 1_000_000;

fn bal(index: u64, owner: &str, raw: u64) -> serde_json::Value {
    json!({ "accountIndex": index, "owner": owner, "uiTokenAmount": { "amount": raw.to_string() } })
}

fn tx(
    err: serde_json::Value,
    pre: Vec<serde_json::Value>,
    post: Vec<serde_json::Value>,
) -> serde_json::Value {
    json!({ "meta": { "err": err, "preTokenBalances": pre, "postTokenBalances": post } })
}

fn refund() -> serde_json::Value {
    tx(
        serde_json::Value::Null,
        vec![bal(1, WALLET, 183 * ONE_USDC), bal(2, ESCROW, ONE_USDC)],
        vec![bal(1, WALLET, 184 * ONE_USDC), bal(2, ESCROW, 0)],
    )
}

#[test]
fn the_rehearsal_refund_counts() {
    assert!(refund_paid_to_wallet(&refund(), WALLET, ONE_USDC));
}

#[test]
fn a_refund_into_a_new_token_account_counts() {
    let t = tx(
        serde_json::Value::Null,
        vec![bal(2, ESCROW, ONE_USDC)],
        vec![bal(1, WALLET, ONE_USDC), bal(2, ESCROW, 0)],
    );
    assert!(refund_paid_to_wallet(&t, WALLET, ONE_USDC));
}

#[test]
fn the_deposit_itself_is_not_a_refund() {
    let t = tx(
        serde_json::Value::Null,
        vec![bal(1, WALLET, ONE_USDC), bal(2, ESCROW, 0)],
        vec![bal(1, WALLET, 0), bal(2, ESCROW, ONE_USDC)],
    );
    assert!(!refund_paid_to_wallet(&t, WALLET, ONE_USDC));
}

#[test]
fn a_close_without_a_payout_is_not_a_refund() {
    // check-in, or close_deposit garbage collection: no token moves.
    let t = tx(serde_json::Value::Null, vec![], vec![]);
    assert!(!refund_paid_to_wallet(&t, WALLET, ONE_USDC));
}

#[test]
fn a_failed_transaction_is_not_a_refund() {
    let mut t = refund();
    t["meta"]["err"] = json!({ "InstructionError": [2, "Custom"] });
    assert!(!refund_paid_to_wallet(&t, WALLET, ONE_USDC));
}

#[test]
fn a_payout_to_someone_else_or_short_is_not_this_refund() {
    let other = "Fjg31ZcSGHpc7bQjakcet5x495gyB1GyDapyNWNznusN";
    assert!(!refund_paid_to_wallet(&refund(), other, ONE_USDC));
    assert!(!refund_paid_to_wallet(&refund(), WALLET, 2 * ONE_USDC));
    assert!(!refund_paid_to_wallet(&refund(), WALLET, 0));
    assert!(!refund_paid_to_wallet(&json!({}), WALLET, ONE_USDC));
}

#[test]
fn only_successful_signatures_are_scanned_newest_first() {
    let history = json!([
        { "signature": "refund", "err": null, "blockTime": 1797224753 },
        { "signature": "checkin", "blockTime": 1797221864 },
        { "signature": "retry", "err": { "InstructionError": [2, "AccountAlreadyInitialized"] } },
        { "signature": "deposit", "err": null },
    ]);
    let got = successful_signatures(&history);
    let names: Vec<&str> = got.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(names, ["refund", "checkin", "deposit"]);
    assert_eq!(got[0].1, Some(1797224753));
    assert_eq!(got[2].1, None);
    assert!(successful_signatures(&json!(null)).is_empty());
}
