//! bethere-escrow SVM tests (the program is loaded from its built .so).
#![cfg(test)]
// As in the escrow crate these tests came from (its lib.rs allows dead_code):
// some fixture constants document provenance and are not read by every test.
#![allow(dead_code)]
extern crate alloc;

/// The escrow program id; must equal `declare_id!` in ../src/lib.rs
/// (checked by `tests::golden_vectors`).
pub const ID: quasar_svm::Pubkey =
    quasar_svm::Pubkey::from_str_const("C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T");

/// Mirrors of the escrow's schema constants (src/state.rs).
pub mod state {
    pub const ESCROW_VERSION: u8 = 1;
    pub const DEPOSIT_VERSION: u8 = 1;
}

mod tests;
