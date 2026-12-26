//! Solana wallet JS interop.

use wasm_bindgen::prelude::*;

use crate::i18n::{Locale, td_string};
use crate::locale::fill;

// ===== Solana Wallet JS Interop =====

#[wasm_bindgen(module = "/js/solana_wallet.js")]
extern "C" {
    #[wasm_bindgen(js_name = "getDetectedWallets")]
    fn detected_wallets() -> Vec<String>;

    #[wasm_bindgen(js_name = "connectWallet")]
    fn connect_wallet_js_raw(wallet_name: &str) -> js_sys::Promise;

    #[wasm_bindgen(js_name = "signAndSendTransaction")]
    fn sign_and_send_tx_js_raw(wallet_name: &str, transaction_b64: &str) -> js_sys::Promise;

    /// SEC-014: Detect wallet's connected cluster via genesis hash.
    /// Returns "devnet", "mainnet-beta", "testnet", "localnet", or null.
    #[wasm_bindgen(js_name = "getWalletCluster")]
    fn get_wallet_cluster_js_raw(wallet_name: &str) -> js_sys::Promise;

    /// Pre-sign simulation: simulates TX before requesting wallet signature.
    /// Returns JSON string: { ok: bool, skipped: bool, error: string?, logs: string[] }
    #[wasm_bindgen(js_name = "simulateTransactionB64")]
    fn simulate_tx_js_raw(wallet_name: &str, transaction_b64: &str) -> js_sys::Promise;

    /// What happened to a sent transaction. Never rejects.
    /// Returns JSON string: { state: "pending"|"landed"|"failed", error?, logs? }
    #[wasm_bindgen(js_name = "getSignatureOutcome")]
    fn signature_outcome_js_raw(signature: &str) -> js_sys::Promise;
}

/// Detect installed Solana wallet extensions.
pub fn get_detected_wallets_js() -> Vec<String> {
    detected_wallets()
}

pub async fn connect_wallet_js(wallet_name: &str) -> crate::wallet_error::WalletResult {
    if wallet_name.is_empty() {
        log::warn!("[escrow-init] connect_wallet_js: empty wallet name");
        return crate::wallet_error::WalletResult::UnknownFailure;
    }
    let promise = connect_wallet_js_raw(wallet_name);
    match wasm_bindgen_futures::JsFuture::from(promise).await {
        Ok(val) => crate::wallet_error::parse_wallet_js_value(&val),
        Err(e) => {
            log::error!("[escrow-init] connect_wallet_js error: {:?}", e);
            crate::wallet_error::WalletResult::UnknownFailure
        }
    }
}

pub async fn sign_and_send_tx_js(
    wallet_name: &str,
    transaction_b64: &str,
) -> crate::wallet_error::WalletResult {
    if wallet_name.is_empty() {
        log::warn!("[escrow-init] sign_and_send_tx_js: empty wallet name");
        return crate::wallet_error::WalletResult::UnknownFailure;
    }
    let promise = sign_and_send_tx_js_raw(wallet_name, transaction_b64);
    match wasm_bindgen_futures::JsFuture::from(promise).await {
        Ok(val) => crate::wallet_error::parse_wallet_js_value(&val),
        Err(e) => {
            log::error!("[escrow-init] sign_and_send_tx_js error: {:?}", e);
            crate::wallet_error::WalletResult::UnknownFailure
        }
    }
}

/// SEC-014: Detect the wallet's connected cluster.
/// Returns the cluster name ("devnet", "mainnet-beta", etc.) or None if undetectable.
pub async fn get_wallet_cluster_js(wallet_name: &str) -> Option<String> {
    if wallet_name.is_empty() {
        log::warn!("[escrow-init] get_wallet_cluster_js: empty wallet name");
        return None;
    }
    let promise = get_wallet_cluster_js_raw(wallet_name);
    match wasm_bindgen_futures::JsFuture::from(promise).await {
        Ok(val) => {
            if val.is_null() || val.is_undefined() {
                log::warn!("[escrow-init] get_wallet_cluster_js: wallet returned null");
                None
            } else {
                val.as_string()
            }
        }
        Err(e) => {
            log::error!("[escrow-init] get_wallet_cluster_js error: {:?}", e);
            None
        }
    }
}

/// SEC-014: the wallet is connected to a different cluster than the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterMismatch {
    pub wallet_cluster: String,
    pub expected: String,
}

impl ClusterMismatch {
    /// What to tell the user, in `locale`. Staff pages pass `Locale::en`.
    pub fn message(&self, locale: Locale) -> String {
        fill(
            td_string!(locale, wallet.cluster_mismatch),
            &[
                ("wallet_cluster", &self.wallet_cluster),
                ("expected", &self.expected),
            ],
        )
    }
}

/// SEC-014: Check if the wallet's cluster matches the expected cluster.
/// A wallet that does not expose its cluster passes (logged).
pub async fn check_wallet_cluster(
    wallet_name: &str,
    expected_cluster: &str,
) -> Result<(), ClusterMismatch> {
    match get_wallet_cluster_js(wallet_name).await {
        Some(wallet_cluster) if wallet_cluster == expected_cluster => {
            log::info!(
                "[escrow-init] cluster check passed: wallet={wallet_cluster}, expected={expected_cluster}"
            );
            Ok(())
        }
        Some(wallet_cluster) => {
            log::error!(
                "[escrow-init] cluster mismatch: wallet={wallet_cluster}, expected={expected_cluster}"
            );
            Err(ClusterMismatch {
                wallet_cluster,
                expected: expected_cluster.to_string(),
            })
        }
        None => {
            // Cannot detect cluster — allow through with a warning log.
            // Some wallets don't expose their RPC endpoint, so we can't check.
            log::warn!(
                "[escrow-init] cannot detect wallet cluster, skipping check (expected={expected_cluster})"
            );
            Ok(())
        }
    }
}

/// Result of a pre-sign simulation.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct SimulateResult {
    pub ok: bool,
    #[serde(default)]
    pub skipped: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub logs: Vec<String>,
}

/// Simulate a transaction before requesting wallet signature.
/// Follows Solana Foundation Security Checklist: "Simulate first."
/// Returns Ok(SimulateResult) on success, or Err(msg) if simulation failed.
pub async fn simulate_transaction_js(
    wallet_name: &str,
    transaction_b64: &str,
) -> Result<SimulateResult, String> {
    if wallet_name.is_empty() {
        log::warn!("[simulate] empty wallet name, skipping");
        return Ok(SimulateResult {
            ok: true,
            skipped: true,
            error: None,
            logs: vec![],
        });
    }
    let promise = simulate_tx_js_raw(wallet_name, transaction_b64);
    match wasm_bindgen_futures::JsFuture::from(promise).await {
        Ok(val) => {
            let json_str = val.as_string().unwrap_or_default();
            match serde_json::from_str::<SimulateResult>(&json_str) {
                Ok(result) => {
                    if result.ok {
                        log::info!(
                            "[simulate] TX simulation passed (skipped={})",
                            result.skipped
                        );
                    } else {
                        log::warn!("[simulate] TX simulation failed: {:?}", result.error);
                    }
                    Ok(result)
                }
                Err(e) => {
                    log::warn!("[simulate] failed to parse result: {e}, skipping");
                    Ok(SimulateResult {
                        ok: true,
                        skipped: true,
                        error: None,
                        logs: vec![],
                    })
                }
            }
        }
        Err(e) => {
            log::warn!("[simulate] JS error: {e:?}, skipping");
            Ok(SimulateResult {
                ok: true,
                skipped: true,
                error: None,
                logs: vec![],
            })
        }
    }
}

/// What happened to a sent transaction on chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChainOutcome {
    /// Not seen yet, or the RPC could not say.
    Pending,
    /// Landed without an error.
    Landed,
    /// Landed and failed: nothing moved except the fee.
    Failed {
        error: Option<String>,
        logs: Vec<String>,
    },
}

/// The bridge's JSON. A plain struct, not `#[serde(tag = "state")]`: an
/// internally tagged enum pulls in serde's buffering code, about 10 KB of
/// first-load wasm.
#[derive(serde::Deserialize)]
struct RawOutcome {
    #[serde(default)]
    state: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    logs: Vec<String>,
}

/// Ask this page's RPC what happened to `signature`. Anything unreadable is
/// `Pending`, so a flaky RPC never ends a wait early.
pub async fn signature_outcome(signature: &str) -> ChainOutcome {
    let promise = signature_outcome_js_raw(signature);
    let json = match wasm_bindgen_futures::JsFuture::from(promise).await {
        Ok(val) => val.as_string().unwrap_or_default(),
        Err(e) => {
            log::warn!("[deposit] signature outcome JS error: {e:?}");
            return ChainOutcome::Pending;
        }
    };
    match serde_json::from_str::<RawOutcome>(&json) {
        Ok(raw) if raw.state == "failed" => ChainOutcome::Failed {
            error: raw.error,
            logs: raw.logs,
        },
        Ok(raw) if raw.state == "landed" => ChainOutcome::Landed,
        _ => ChainOutcome::Pending,
    }
}
