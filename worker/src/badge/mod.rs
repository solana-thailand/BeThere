//! The Solana badge app `bethere` (devrel `badge-apps/bethere-server-api.md`):
//! link a badge to an account and hand it the person's tickets, and sign
//! organiser Live commands. Handlers: `handlers::badge`.

pub mod db;
pub mod sign;
pub mod tickets;
pub mod verify;
pub mod wire;
