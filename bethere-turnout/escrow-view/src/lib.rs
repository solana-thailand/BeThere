//! The bethere-escrow account types, compiled from the escrow's own source.
//!
//! `bethere-escrow/src/lib.rs` keeps `mod state` private and the escrow is a
//! deployed program we do not edit, so it cannot be a normal dependency. This
//! crate includes `state.rs` and `errors.rs` unchanged through `#[path]`.
//!
//! Quasar's `#[account]` sets `Owner::OWNER = crate::ID`. Declaring the escrow
//! program id here makes `Account<EventEscrow>` / `Account<AttendeeDeposit>`
//! check that the escrow program owns the account, plus its discriminator
//! (1 and 2) and size. A change to the escrow layout changes these types at
//! compile time; there is no second copy of the layout to drift.
#![no_std]
#![allow(dead_code)]

use quasar_lang::prelude::*;

// The deployed bethere-escrow program (devnet). Must equal
// `declare_id!` in bethere-escrow/src/lib.rs; tests/escrow_view.rs checks it.
declare_id!("C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T");

#[path = "../../../bethere-escrow/src/errors.rs"]
pub mod errors;

#[path = "../../../bethere-escrow/src/state.rs"]
pub mod state;

pub use state::{AttendeeDeposit, EventEscrow, DEPOSIT_VERSION, ESCROW_VERSION};
