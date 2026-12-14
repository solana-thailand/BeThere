//! Solana escrow transaction building for USDC deposit.
//!
//! Builds a serialized Solana transaction containing the `deposit` instruction
//! for the bethere-escrow program. The transaction is returned as base64
//! for Solana Pay Transaction Request flow.
//!
//! PDA derivation uses SHA-256 via Web Crypto (SubtleCrypto).
//! Transaction serialization follows the Solana wire format (bincode-like).

pub mod account_info;
pub(crate) mod blockhash;
pub(crate) mod crypto;
pub mod json_rpc;
pub mod rpc_retry;
pub(crate) mod tx_builders;
pub(crate) mod wire;

// Re-export all public types and functions from submodules
#[allow(unused_imports)]
pub use crypto::{
    base58_decode, base58_encode, get_associated_token_address, pubkey_from_base58,
    pubkey_to_base58,
};
#[allow(unused_imports)]
pub use tx_builders::{
    build_batch_claim_forfeited_transaction, build_claim_forfeited_transaction,
    build_close_deposit_transaction, build_close_event_transaction,
    build_deactivate_event_transaction, build_deposit_transaction, build_init_escrow_transaction,
    build_mark_checked_in_transaction, build_refund_and_close_transaction,
    build_refund_transaction, build_rollover_deposit_transaction,
};
#[allow(unused_imports)]
pub use tx_builders::{
    build_cancel_event_transaction, build_reschedule_event_transaction, fetch_escrow_schedule,
};
#[allow(unused_imports)]
pub use wire::{
    check_escrow_pda_available, derive_attendee_deposit_pdas, derive_escrow_address,
    filter_forfeitable_deposits, verify_attendee_deposit_onchain, verify_escrow_account_exists,
};

use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// Bethere-escrow program ID on devnet.
pub(crate) const ESCROW_PROGRAM_ID_DEVNET: &str = "C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T";

/// Bethere-escrow program ID on mainnet.
/// TODO(mainnet): set after generating the mainnet program keypair and deploying
/// `bethere_escrow.so` to mainnet-beta (handover #126 §4.③.1). Left empty intentionally —
/// selecting `mainnet-beta` without a value here fails loudly at base58 parsing rather than
/// silently routing mainnet USDC to the devnet program.
pub(crate) const ESCROW_PROGRAM_ID_MAINNET: &str = "";

/// Devnet USDC mint.
/// Mainnet: EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v
pub(crate) const USDC_MINT_DEVNET: &str = "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU";

/// Mainnet USDC mint.
pub(crate) const USDC_MINT_MAINNET: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

/// The target Solana cluster, seeded ONCE from the `SOLANA_CLUSTER` env var at worker
/// init via [`set_cluster`].
///
/// IMPORTANT: `std::env::var` is EMPTY in the wasm Cloudflare Workers runtime — env vars
/// arrive only via the `Env` binding. The old code read `std::env::var("SOLANA_CLUSTER")`
/// here, which always returned `Err` → the worker silently selected devnet forever, and the
/// documented "flip SOLANA_CLUSTER to cut over to mainnet" mechanism did not work. The cluster
/// must therefore be pushed in from the Env binding. Defaults to devnet until seeded.
static SOLANA_CLUSTER: OnceLock<String> = OnceLock::new();

/// Low-level idempotent setter. The first value wins (cluster is fixed per deploy).
pub(crate) fn set_cluster(cluster: &str) {
    let _ = SOLANA_CLUSTER.set(cluster.to_string());
}

/// Seed the target cluster from the worker `Env` binding, once per isolate.
///
/// Cheap to call repeatedly — returns immediately once seeded, so it avoids the
/// per-request `env.var()` JS-boundary crossing + allocation. Call it from EVERY entry
/// point that can reach an escrow function (`AppState::from_env` for the fetch path AND
/// the `scheduled` cron handler), so a future cron/alarm path can never read an
/// un-seeded (default-devnet) cluster on a mainnet deploy — which would re-introduce the
/// exact silent mainnet→devnet routing this indirection exists to prevent.
pub(crate) fn seed_cluster_from_env(env: &worker::Env) {
    if SOLANA_CLUSTER.get().is_some() {
        return;
    }
    let cluster = env
        .var("SOLANA_CLUSTER")
        .map(|v| v.to_string())
        .unwrap_or_else(|_| "devnet".to_string());
    set_cluster(&cluster);
}

/// The target cluster, defaulting to `"devnet"` until [`set_cluster`] has run.
pub(crate) fn cluster() -> &'static str {
    SOLANA_CLUSTER.get().map(String::as_str).unwrap_or("devnet")
}

/// The escrow's RPC URL: the escrow cluster's Helius host with the configured
/// key, never `HELIUS_RPC_URL` when that names another cluster (badges read
/// mainnet on prod while the escrow is on devnet). Every escrow and USDC call
/// uses this; `tests/escrow_rpc_guard.rs` pins it.
pub fn rpc_url(config: &event_checkin_domain::config::SolanaConfig) -> String {
    config.cluster_rpc_url(cluster())
}

/// Pure cluster→mint mapping (unit-testable without the process-global cluster).
fn usdc_mint_for(cluster: &str) -> &'static str {
    match cluster {
        "mainnet-beta" => USDC_MINT_MAINNET,
        _ => USDC_MINT_DEVNET,
    }
}

/// Pure cluster→program-id mapping (unit-testable without the process-global cluster).
fn program_id_for(cluster: &str) -> &'static str {
    match cluster {
        "mainnet-beta" => ESCROW_PROGRAM_ID_MAINNET,
        _ => ESCROW_PROGRAM_ID_DEVNET,
    }
}

/// USDC mint for the target cluster.
pub(crate) fn usdc_mint() -> &'static str {
    usdc_mint_for(cluster())
}

/// Escrow program ID for the target cluster. Mirrors `usdc_mint()` so a cluster flip changes
/// BOTH the mint and the program ID atomically — a mismatch (mainnet USDC against a devnet PDA)
/// would mean unrecoverable funds. On `mainnet-beta` with `ESCROW_PROGRAM_ID_MAINNET` still
/// empty, this returns `""` and fails loudly at base58 parsing rather than routing silently.
pub(crate) fn escrow_program_id() -> &'static str {
    program_id_for(cluster())
}

#[cfg(test)]
mod cluster_selection_tests {
    use super::*;

    #[test]
    fn mint_and_program_map_per_cluster() {
        assert_eq!(usdc_mint_for("devnet"), USDC_MINT_DEVNET);
        assert_eq!(usdc_mint_for("mainnet-beta"), USDC_MINT_MAINNET);
        assert_eq!(program_id_for("devnet"), ESCROW_PROGRAM_ID_DEVNET);
        assert_eq!(program_id_for("mainnet-beta"), ESCROW_PROGRAM_ID_MAINNET);
    }

    #[test]
    fn unknown_or_empty_cluster_defaults_to_devnet() {
        // Unset / typo'd SOLANA_CLUSTER falls back to devnet (the safe default) rather
        // than routing to mainnet.
        assert_eq!(usdc_mint_for(""), USDC_MINT_DEVNET);
        assert_eq!(usdc_mint_for("testnet"), USDC_MINT_DEVNET);
        assert_eq!(program_id_for(""), ESCROW_PROGRAM_ID_DEVNET);
    }

    #[test]
    fn mint_and_program_flip_together() {
        // The two must never disagree: mainnet mint with a devnet program (or vice versa)
        // would send mainnet USDC to a devnet PDA — unrecoverable.
        assert_ne!(usdc_mint_for("mainnet-beta"), usdc_mint_for("devnet"));
        assert_ne!(program_id_for("mainnet-beta"), program_id_for("devnet"));
    }

    #[test]
    fn default_cluster_is_devnet_until_seeded() {
        // In the unit-test binary set_cluster() is never called, so the global stays unset.
        assert_eq!(cluster(), "devnet");
        assert_eq!(usdc_mint(), USDC_MINT_DEVNET);
        assert_eq!(escrow_program_id(), ESCROW_PROGRAM_ID_DEVNET);
    }
}

/// SPL Token program ID.
pub(crate) const TOKEN_PROGRAM_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";

/// Associated Token Program ID.
/// Source: https://github.com/solana-program/associated-token-account
pub(crate) const ASSOCIATED_TOKEN_PROGRAM_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

/// System program ID.
pub(crate) const SYSTEM_PROGRAM_ID: &str = "11111111111111111111111111111111";

/// Rent sysvar ID.
pub(crate) const RENT_SYSVAR_ID: &str = "SysvarRent111111111111111111111111111111111";

/// Instructions sysvar ID.
/// Required by the on-chain `refund` instruction for SEC-010 introspection
/// (validates that `close_deposit` follows `refund` in the same transaction).
/// See `.issues/047` for the hardening rationale.
pub(crate) const INSTRUCTIONS_SYSVAR_ID: &str = "Sysvar1nstructions1111111111111111111111111";

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// A 32-byte Solana pubkey.
pub(crate) type PubkeyBytes = [u8; 32];

/// Result of building a deposit transaction.
pub struct DepositTransaction {
    /// Base64-encoded serialized transaction (unsigned).
    pub transaction_b64: String,
    /// Human-readable message for Solana Pay.
    pub message: String,
}

/// Result of building a refund transaction.
#[allow(dead_code)]
pub struct RefundTransaction {
    /// Base64-encoded serialized transaction (unsigned).
    pub transaction_b64: String,
    /// Human-readable message for Solana Pay.
    pub message: String,
}

/// Result of building a mark_checked_in transaction.
pub struct MarkCheckedInTransaction {
    /// Base64-encoded serialized transaction (unsigned).
    pub transaction_b64: String,
    /// Human-readable message for Solana Pay.
    pub message: String,
}

/// Result of building a deactivate_event transaction.
pub struct DeactivateEventTransaction {
    /// Base64-encoded serialized transaction (unsigned).
    pub transaction_b64: String,
    /// Human-readable message for wallet confirmation.
    pub message: String,
}

/// Result of building a close_event transaction.
pub struct CloseEventTransaction {
    /// Base64-encoded serialized transaction (unsigned).
    pub transaction_b64: String,
    /// Human-readable message for wallet confirmation.
    pub message: String,
}

/// Result of building a claim_forfeited transaction.
pub struct ClaimForfeitedTransaction {
    /// Base64-encoded serialized transaction (unsigned).
    pub transaction_b64: String,
    /// Human-readable message for wallet confirmation.
    pub message: String,
}

/// Result of building a close_deposit transaction.
pub struct CloseDepositTransaction {
    /// Base64-encoded serialized transaction (unsigned).
    pub transaction_b64: String,
    /// Human-readable message for wallet confirmation.
    pub message: String,
}

/// Response for a combined refund + close_deposit transaction.
pub struct RefundAndCloseTransaction {
    /// Base64-encoded serialized transaction (unsigned).
    pub transaction_b64: String,
    /// Human-readable message for wallet confirmation.
    pub message: String,
}

/// Result of building a rollover_deposit transaction.
pub struct RolloverDepositTransaction {
    /// Base64-encoded serialized transaction (unsigned).
    pub transaction_b64: String,
    /// Human-readable message for wallet confirmation.
    pub message: String,
}

/// Result of building a combined init escrow transaction.
pub struct InitEscrowTransaction {
    /// Base64-encoded serialized transaction (unsigned).
    pub transaction_b64: String,
    /// Human-readable message for wallet confirmation.
    pub message: String,
    /// Derived EventEscrow PDA address (base58).
    pub escrow_address: String,
    /// Derived vault ATA address (base58).
    pub vault_address: String,
}

/// Error type for escrow operations.
#[derive(Debug)]
#[allow(dead_code)]
pub enum EscrowError {
    /// Invalid base58 pubkey string.
    InvalidPubkey(String),
    /// PDA derivation failed (no valid bump found — should not happen).
    PdaDerivationFailed,
    /// SHA-256 computation failed.
    HashFailed(String),
    /// RPC call failed.
    RpcFailed(String),
    /// On-chain escrow account not found or has wrong state.
    AccountNotFound(String),
}

impl std::fmt::Display for EscrowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPubkey(s) => write!(f, "invalid pubkey: {s}"),
            Self::PdaDerivationFailed => write!(f, "PDA derivation failed — no valid bump found"),
            Self::HashFailed(s) => write!(f, "SHA-256 hash failed: {s}"),
            Self::RpcFailed(s) => write!(f, "RPC call failed: {s}"),
            Self::AccountNotFound(s) => write!(f, "escrow account check failed: {s}"),
        }
    }
}

impl std::error::Error for EscrowError {}
