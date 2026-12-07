use {
    crate::{
        errors::TurnoutError,
        state::{Market, MarketStatus},
    },
    quasar_lang::prelude::*,
};

/// Anyone may void a market nobody resolved in time; every stake is refunded.
#[derive(Accounts)]
pub struct VoidMarket {
    #[account(mut)]
    pub market: Account<Market>,
}

impl VoidMarket {
    #[inline(always)]
    pub fn void(&mut self) -> Result<(), ProgramError> {
        if MarketStatus::from_u8(self.market.status()) != Some(MarketStatus::Open) {
            return Err(TurnoutError::MarketNotOpen.into());
        }
        let now = <Clock as quasar_lang::sysvars::Sysvar>::get()?
            .unix_timestamp
            .get();
        if now <= self.market.resolve_deadline() {
            return Err(TurnoutError::VoidNotAllowed.into());
        }
        self.market.status = MarketStatus::Void as u8;
        Ok(())
    }
}
