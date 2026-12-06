use {
    crate::{
        errors::TurnoutError,
        state::{
            Market, MarketInner, MarketStatus, MarketVault, BPS_DENOMINATOR, MARKET_VERSION,
            RESOLVE_WINDOW_SECS,
        },
    },
    bethere_escrow_view::EventEscrow,
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
#[instruction(threshold_bps: u16)]
pub struct CreateMarket {
    #[account(mut)]
    pub creator: Signer,
    /// Owner = bethere-escrow program, discriminator 1 (checked by the type).
    pub event_escrow: Account<EventEscrow>,
    #[account(
        init,
        payer = creator,
        address = Market::seeds(creator.address(), event_escrow.address(), threshold_bps)
    )]
    pub market: Account<Market>,
    #[account(
        constraints(*mint.address() == *event_escrow.deposit_mint()) @ TurnoutError::MintMismatch
    )]
    pub mint: Account<Mint>,
    #[account(
        mut,
        init,
        payer = creator,
        address = MarketVault::seeds(market.address()),
        token(mint = mint, authority = market, token_program = token_program)
    )]
    pub vault: Account<Token>,
    pub rent: Sysvar<Rent>,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
}

impl CreateMarket {
    #[inline(always)]
    pub fn create(
        &mut self,
        threshold_bps: u16,
        close_ts: i64,
        bumps: &CreateMarketBumps,
    ) -> Result<(), ProgramError> {
        self.event_escrow.validate_version()?;

        if threshold_bps == 0 || threshold_bps as u64 > BPS_DENOMINATOR {
            return Err(TurnoutError::InvalidThreshold.into());
        }

        let now = <Clock as quasar_lang::sysvars::Sysvar>::get()?
            .unix_timestamp
            .get();
        let event_end = self.event_escrow.event_end();
        // The escrow stores no event start, so "close before doors open" is
        // the creator's choice; the chain can only enforce close < event_end.
        if close_ts <= now || close_ts >= event_end {
            return Err(TurnoutError::InvalidCloseTime.into());
        }
        let resolve_deadline = event_end
            .checked_add(RESOLVE_WINDOW_SECS)
            .ok_or(TurnoutError::Overflow)?;

        self.market.set_inner(MarketInner {
            version: MARKET_VERSION,
            creator: *self.creator.address(),
            escrow: *self.event_escrow.address(),
            mint: *self.mint.address(),
            vault: *self.vault.address(),
            threshold_bps,
            close_ts,
            event_end,
            resolve_deadline,
            yes_pool: 0,
            no_pool: 0,
            status: MarketStatus::Open as u8,
            tally_total_deposited: 0,
            tally_count: 0,
            tally_checked_in: 0,
            tally_cursor: Address::new_from_array([0; 32]),
            bump: bumps.market,
            vault_bump: bumps.vault,
            _padding: [0; 32],
        });
        Ok(())
    }
}
