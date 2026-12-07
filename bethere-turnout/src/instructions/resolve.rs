use {
    crate::{
        errors::TurnoutError,
        math,
        state::{Market, MarketStatus},
    },
    bethere_escrow_view::{AttendeeDeposit, EventEscrow},
    quasar_lang::{pda::verify_program_address, prelude::*, remaining::RemainingAccounts},
};

/// Shared by `resolve` (one transaction, every deposit) and `resolve_partial`
/// (chunks with a running tally). Anyone may call either.
#[derive(Accounts)]
pub struct Resolve {
    #[account(mut)]
    pub market: Account<Market>,
    /// Owner = bethere-escrow program, discriminator 1 (checked by the type).
    #[account(
        constraints(*event_escrow.address() == *market.escrow()) @ TurnoutError::WrongEvent
    )]
    pub event_escrow: Account<EventEscrow>,
}

/// How a call treats the running tally.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TallyMode {
    /// Start from zero and require every depositor in this one call.
    OneShot,
    /// Continue the running tally; finish when every depositor is counted.
    Chunk,
}

impl Resolve {
    pub fn tally(
        &mut self,
        deposits: RemainingAccounts,
        mode: TallyMode,
    ) -> Result<(), ProgramError> {
        self.event_escrow.validate_version()?;
        if MarketStatus::from_u8(self.market.status()) != Some(MarketStatus::Open) {
            return Err(TurnoutError::MarketNotOpen.into());
        }

        let now = <Clock as quasar_lang::sysvars::Sysvar>::get()?
            .unix_timestamp
            .get();
        // The escrow accepts check-ins while now <= event_end, so the count is
        // final only once now > event_end.
        if now <= self.event_escrow.event_end() {
            return Err(TurnoutError::EventNotEnded.into());
        }
        if now > self.market.resolve_deadline() {
            return Err(TurnoutError::ResolveWindowClosed.into());
        }

        let expected = expected_depositors(&self.event_escrow)?;
        let total_deposited = self.event_escrow.total_deposited();

        // A late deposit changes the target, so a stale tally starts over.
        let fresh =
            mode == TallyMode::OneShot || self.market.tally_total_deposited() != total_deposited;
        let (mut count, mut checked_in, mut cursor) = match fresh {
            true => (0u32, 0u32, None),
            false => {
                let c = self.market.tally_count();
                let cursor = match c {
                    0 => None,
                    _ => Some(*self.market.tally_cursor()),
                };
                (c, self.market.tally_checked_in(), cursor)
            }
        };

        let escrow_key = *self.event_escrow.address();
        for account in deposits.iter() {
            let account = account?;
            // SAFETY: the view is only read, through the checked
            // `from_account_view` below. If it aliases a declared account
            // (the market or the escrow), that check rejects it: the market
            // is owned by this program and the escrow has discriminator 1.
            let view = unsafe { account.as_account_view_unchecked() };
            // Owner = escrow program, discriminator 2, account size.
            let deposit = Account::<AttendeeDeposit>::from_account_view(view)?;
            deposit.validate_version()?;
            if *deposit.event() != escrow_key {
                return Err(TurnoutError::WrongEvent.into());
            }
            let attendee = *deposit.attendee();
            let bump = [deposit.bump()];
            verify_program_address(
                &[b"deposit", escrow_key.as_ref(), attendee.as_ref(), &bump],
                &bethere_escrow_view::ID,
                view.address(),
            )
            .map_err(|_| ProgramError::from(TurnoutError::WrongDepositAddress))?;

            // Strictly ascending attendees: no account counted twice, within
            // this call or across chunks.
            if let Some(prev) = cursor {
                if attendee.as_ref() <= prev.as_ref() {
                    return Err(TurnoutError::DuplicateOrUnordered.into());
                }
            }
            cursor = Some(attendee);
            count = count.checked_add(1).ok_or(TurnoutError::Overflow)?;
            if deposit.checked_in() {
                checked_in = checked_in.checked_add(1).ok_or(TurnoutError::Overflow)?;
            }
        }

        if count > expected {
            return Err(TurnoutError::DepositorCountMismatch.into());
        }
        if count < expected {
            return match mode {
                TallyMode::OneShot => Err(TurnoutError::DepositorCountMismatch.into()),
                TallyMode::Chunk => {
                    self.market.tally_total_deposited = total_deposited.into();
                    self.market.tally_count = count.into();
                    self.market.tally_checked_in = checked_in.into();
                    self.market.tally_cursor =
                        cursor.unwrap_or_else(|| Address::new_from_array([0; 32]));
                    Ok(())
                }
            };
        }

        let status = math::outcome(checked_in, count, self.market.threshold_bps());
        self.market.tally_total_deposited = total_deposited.into();
        self.market.tally_count = count.into();
        self.market.tally_checked_in = checked_in.into();
        self.market.status = status as u8;
        Ok(())
    }
}

/// total_deposited / deposit_amount: every deposit ever made, including ones
/// later refunded (the escrow counts refunds separately).
fn expected_depositors(escrow: &EventEscrow) -> Result<u32, ProgramError> {
    let amount = escrow.deposit_amount();
    let total = escrow.total_deposited();
    if amount == 0 || !total.is_multiple_of(amount) {
        return Err(TurnoutError::InconsistentEscrow.into());
    }
    u32::try_from(total / amount).map_err(|_| TurnoutError::Overflow.into())
}
