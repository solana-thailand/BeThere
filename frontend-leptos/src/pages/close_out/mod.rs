//! Event close-out: what is left to do once the doors have closed.
//!
//! `logic` holds the pure decisions (who came, whose money is still held,
//! which pasted lines become walk-ins); `view` is the admin section.

pub mod logic;
mod view;

pub use view::CloseOut;
