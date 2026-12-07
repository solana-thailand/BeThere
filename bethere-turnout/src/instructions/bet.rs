use {
    crate::{
        errors::TurnoutError,
        state::{Market, MarketStatus, Position, PositionInner, Side, POSITION_VERSION},
    },
    bethere_escrow_view::EventEscrow,
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct Bet {
    #[account(mut)]
    pub bettor: Signer,
    #[account(mut)]
    pub market: Account<Market>,
    /// Read only to refuse the organizer wallet (it sets check-ins).
    #[account(
        constraints(*event_escrow.address() == *market.escrow()) @ TurnoutError::WrongEvent
    )]
    pub event_escrow: Account<EventEscrow>,
    #[account(
        mut,
        init(idempotent),
        payer = bettor,
        address = Position::seeds(market.address(), bettor.address())
    )]
    pub position: Account<Position>,
    #[account(
        constraints(*mint.address() == *market.mint()) @ TurnoutError::MintMismatch
    )]
    pub mint: Account<Mint>,
    #[account(mut)]
    pub bettor_ta: Account<Token>,
    #[account(
        mut,
        constraints(*vault.address() == *market.vault()) @ TurnoutError::VaultMismatch
    )]
    pub vault: Account<Token>,
    pub rent: Sysvar<Rent>,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
}

impl Bet {
    #[inline(always)]
    pub fn place(&mut self, side: u8, amount: u64, bumps: &BetBumps) -> Result<(), ProgramError> {
        let side = Side::from_u8(side).ok_or(TurnoutError::InvalidSide)?;
        if amount == 0 {
            return Err(TurnoutError::InvalidAmount.into());
        }
        if MarketStatus::from_u8(self.market.status()) != Some(MarketStatus::Open) {
            return Err(TurnoutError::MarketNotOpen.into());
        }
        let now = <Clock as quasar_lang::sysvars::Sysvar>::get()?
            .unix_timestamp
            .get();
        if now >= self.market.close_ts() {
            return Err(TurnoutError::BettingClosed.into());
        }
        if *self.bettor.address() == *self.event_escrow.organizer() {
            return Err(TurnoutError::OrganizerCannotBet.into());
        }

        // First bet: the account was just created (version 0). Later bets:
        // it must already be this bettor's position in this market.
        if self.position.version() == 0 {
            self.position.set_inner(PositionInner {
                version: POSITION_VERSION,
                market: *self.market.address(),
                bettor: *self.bettor.address(),
                yes_amount: 0,
                no_amount: 0,
                claimed: false,
                bump: bumps.position,
                _padding: [0; 16],
            });
        }

        match side {
            Side::Yes => {
                self.position.yes_amount = add(self.position.yes_amount(), amount)?.into();
                self.market.yes_pool = add(self.market.yes_pool(), amount)?.into();
            }
            Side::No => {
                self.position.no_amount = add(self.position.no_amount(), amount)?.into();
                self.market.no_pool = add(self.market.no_pool(), amount)?.into();
            }
        }

        self.token_program
            .transfer_checked(
                &self.bettor_ta,
                &self.mint,
                &self.vault,
                &self.bettor,
                amount,
                self.mint.decimals(),
            )
            .invoke()
    }
}

#[inline(always)]
fn add(a: u64, b: u64) -> Result<u64, ProgramError> {
    a.checked_add(b)
        .ok_or_else(|| TurnoutError::Overflow.into())
}
