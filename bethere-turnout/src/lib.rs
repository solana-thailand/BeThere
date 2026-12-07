//! BeThere Turnout Markets: a parimutuel yes/no market on whether at least
//! `threshold_bps` of a BeThere escrow event's depositors check in.
//!
//! Resolution reads bethere-escrow accounts (devnet program
//! C6HDeZES9aPpNwe3UvS9ecmfcRhH1XeJb8PGJmLG3z3T) read-only. The escrow's
//! organizer sets `checked_in`, so the organizer remains the source of truth;
//! what this program adds is that the count is public and anyone can
//! recompute it. Devnet and test tokens only.
#![no_std]
#![allow(dead_code)]

use quasar_lang::prelude::*;

pub mod errors;
mod instructions;
pub mod math;
pub mod state;
use instructions::*;

declare_id!("6VXUr9y3LBxxUjRRALvqgvWM7WLLQLb8GMfNYbzNQzMX");

#[program]
mod bethere_turnout {
    use super::*;

    /// Open a market on one escrow event. Anyone may create one.
    #[instruction(discriminator = 0)]
    pub fn create_market(
        ctx: Ctx<CreateMarket>,
        threshold_bps: u16,
        close_ts: i64,
    ) -> Result<(), ProgramError> {
        ctx.accounts.create(threshold_bps, close_ts, &ctx.bumps)
    }

    /// Stake on Yes (side 1) or No (side 0) until close_ts.
    #[instruction(discriminator = 1)]
    pub fn bet(ctx: Ctx<Bet>, side: u8, amount: u64) -> Result<(), ProgramError> {
        ctx.accounts.place(side, amount, &ctx.bumps)
    }

    /// Count every deposit of the escrow in one transaction (remaining
    /// accounts, ascending attendee order) and settle.
    #[instruction(discriminator = 2)]
    pub fn resolve(ctx: CtxWithRemaining<Resolve>) -> Result<(), ProgramError> {
        let deposits = ctx.remaining_accounts();
        ctx.accounts.tally(deposits, TallyMode::OneShot)
    }

    /// Same count over several transactions; settles when the last
    /// depositor is counted.
    #[instruction(discriminator = 3)]
    pub fn resolve_partial(ctx: CtxWithRemaining<Resolve>) -> Result<(), ProgramError> {
        let deposits = ctx.remaining_accounts();
        ctx.accounts.tally(deposits, TallyMode::Chunk)
    }

    /// Pay a position out once the market is settled or void.
    #[instruction(discriminator = 4)]
    pub fn claim(ctx: Ctx<Claim>) -> Result<(), ProgramError> {
        ctx.accounts.claim()
    }

    /// Void a market nobody resolved before resolve_deadline.
    #[instruction(discriminator = 5)]
    pub fn void_market(ctx: Ctx<VoidMarket>) -> Result<(), ProgramError> {
        ctx.accounts.void()
    }
}
