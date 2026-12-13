//! `/sandbox` (.plans/042 0.4): the deposit loop on devnet with a burner wallet.

mod burner;
pub mod faucet_only;
mod page;
mod signer;
mod steps;

pub use page::Sandbox;
