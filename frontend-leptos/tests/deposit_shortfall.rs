//! A USDC deposit from a wallet with nothing to send says so, and links the
//! faucet with a way back (lunch, 2026-12-15).
//!
//! What happened: a wallet with 0 devnet USDC signed the deposit, and the
//! transaction failed on chain with the token program's "insufficient funds".
//! The pre-sign simulation never caught it. It looked for an RPC address on
//! the wallet, which Phantom does not expose, and it read the reply one level
//! too high. The deposit is sent with skipPreflight, so it went on chain anyway.
//! The confirm poll then waited for a transfer that could never succeed, and
//! the faucet page led on into an unrelated walkthrough.

use std::path::PathBuf;

use event_checkin_frontend::pages::sandbox::faucet_only::{faucet_href, safe_back};
use event_checkin_frontend::wallet_error::{Shortfall, shortfall};

fn logs(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|l| l.to_string()).collect()
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|e| panic!("{rel}: {e}"))
}

#[test]
fn the_lunch_transaction_reads_as_no_usdc() {
    // The logs of the failed deposit, as devnet returned them.
    let failed = logs(&[
        "Program C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T invoke [1]",
        "Program 11111111111111111111111111111111 success",
        "Program TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA invoke [2]",
        "Program log: Error: insufficient funds",
        "Program TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA failed: custom program error: 0x1",
    ]);
    let err = r#"{"InstructionError":[2,{"Custom":1}]}"#;
    assert_eq!(shortfall(Some(err), &failed), Some(Shortfall::Usdc));
}

#[test]
fn no_sol_is_told_apart_from_no_usdc() {
    assert_eq!(
        shortfall(Some("AccountNotFound"), &[]),
        Some(Shortfall::Sol)
    );
    assert_eq!(
        shortfall(Some("InsufficientFundsForFee"), &[]),
        Some(Shortfall::Sol)
    );
    assert_eq!(
        shortfall(
            None,
            &logs(&["Transfer: insufficient lamports 0, need 2039280"])
        ),
        Some(Shortfall::Sol)
    );
}

#[test]
fn other_failures_are_not_called_a_shortfall() {
    assert_eq!(shortfall(None, &[]), None);
    assert_eq!(
        shortfall(
            Some(r#"{"InstructionError":[2,{"Custom":6003}]}"#),
            &logs(&["Program log: Escrow is closed"])
        ),
        None
    );
}

#[test]
fn the_faucet_link_carries_the_page_back() {
    assert_eq!(
        faucet_href("/deposit?event_id=e1&attendee_id=a1"),
        "/sandbox?back=/deposit%3Fevent_id%3De1%26attendee_id%3Da1#faucet"
    );
    assert_eq!(
        faucet_href("/e/solana-developer-thailand-shabu-lunch-dec-2026"),
        "/sandbox?back=/e/solana-developer-thailand-shabu-lunch-dec-2026#faucet"
    );
}

#[test]
fn back_only_leads_to_this_site() {
    assert_eq!(safe_back("/e/lunch"), Some("/e/lunch"));
    assert_eq!(
        safe_back("/deposit?event_id=e1"),
        Some("/deposit?event_id=e1")
    );
    for bad in [
        "",
        "e/lunch",
        "//evil.example/x",
        "https://evil.example",
        "/\\evil.example",
        "/e/ lunch",
        "/e/\u{0e01}",
    ] {
        assert_eq!(safe_back(bad), None, "{bad:?}");
    }
    assert_eq!(safe_back(&format!("/{}", "a".repeat(600))), None);
}

#[test]
fn the_simulation_runs_without_a_wallet_rpc_and_reads_the_value() {
    let js = read("js/solana_wallet.js");
    assert!(
        js.contains("var simResult = data.result && data.result.value;"),
        "simulateTransaction's err sits under result.value"
    );
    assert!(!js.contains("data.value || data.result"));
    assert!(
        js.contains("rpcUrl = await getRpcUrl();"),
        "a wallet without a connection falls back to the page's RPC"
    );
    assert!(js.contains("export async function getSignatureOutcome(signature)"));
}

#[test]
fn the_wallet_poll_asks_the_chain_and_the_qr_poll_does_not() {
    let src = read("src/pages/deposit/handlers/polling.rs");
    assert!(src.contains("signature_outcome(signature).await"));
    assert!(
        src.contains("Some(&tx_sig),"),
        "the wallet poll passes its signature"
    );
    assert!(
        src.contains("DepositPageState::UsdcQrReady(_, _))),\n                None,"),
        "the QR flow has no signature to check"
    );
}
