use {
    crate::{
        errors::TurnoutError,
        math,
        state::{Market, MarketStatus, Position},
    },
    quasar_lang::{cpi::Seed, prelude::*},
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct Claim {
    #[account(mut)]
    pub bettor: Signer,
    pub market: Account<Market>,
    #[account(
        mut,
        constraints(*position.market() == *market.address()) @ TurnoutError::MarketMismatch,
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
    pub token_program: Program<TokenProgram>,
}

impl Claim {
    #[inline(always)]
    pub fn claim(&mut self) -> Result<(), ProgramError> {
        if self.position.claimed() {
            return Err(TurnoutError::AlreadyClaimed.into());
        }
        let status = MarketStatus::from_u8(self.market.status()).ok_or(TurnoutError::NotSettled)?;
        let amount = math::payout(
            status,
            self.market.yes_pool(),
            self.market.no_pool(),
            self.position.yes_amount(),
            self.position.no_amount(),
        )
        .ok_or(TurnoutError::NotSettled)?;
        if amount == 0 {
            return Err(TurnoutError::NothingToClaim.into());
        }
        self.position.claimed = true.into();

        let threshold = self.market.threshold_bps().to_le_bytes();
        let bump = [self.market.bump()];
        let seeds = [
            Seed::from(b"market" as &[u8]),
            Seed::from(self.market.creator().as_ref()),
            Seed::from(self.market.escrow().as_ref()),
            Seed::from(threshold.as_ref()),
            Seed::from(bump.as_ref()),
        ];
        self.token_program
            .transfer_checked(
                &self.vault,
                &self.mint,
                &self.bettor_ta,
                &self.market,
                amount,
                self.mint.decimals(),
            )
            .invoke_signed(&seeds)
    }
}
