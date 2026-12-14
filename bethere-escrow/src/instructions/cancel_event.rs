use {
    crate::{errors::EscrowError, events::EventCancelled, state::EventEscrow},
    quasar_lang::prelude::*,
};

/// `refund_deadline` of a cancelled event: never reached, so `refund` lets
/// everyone out and `claim_forfeited` (which needs `now >= refund_deadline`)
/// can never run.
pub const CANCELLED_REFUND_DEADLINE: i64 = i64::MAX;

/// Cancel an event: every deposit becomes refundable now, with no deadline,
/// and nothing can be forfeited (.issues/199).
///
/// Sets `event_end = min(event_end, now)` (refunds open at once),
/// `refund_deadline = i64::MAX` and `is_active = false` (no new deposits). No
/// account layout change: "cancelled" is `refund_deadline == i64::MAX`.
///
/// **Access control**: only the organizer. Allowed at any time, also after
/// `deactivate_event`, because it only ever widens what attendees can do.
#[derive(Accounts)]
#[instruction(event_id: u64)]
pub struct CancelEvent {
    #[account(mut)]
    pub organizer: Signer,
    #[account(
        mut,
        has_one(organizer) @ EscrowError::Unauthorized,
        address = EventEscrow::seeds(organizer.address(), event_id)
    )]
    pub event_escrow: Account<EventEscrow>,
}

impl CancelEvent {
    #[inline(always)]
    pub fn cancel(&mut self) -> Result<(), ProgramError> {
        // SEC-DUP: Defense-in-depth — no duplicate mutable accounts.
        super::require_distinct(&[*self.organizer.address(), *self.event_escrow.address()])?;
        self.event_escrow.validate_version()?;
        if self.event_escrow.refund_deadline() == CANCELLED_REFUND_DEADLINE {
            return Err(EscrowError::EventCancelled.into());
        }

        let now = <Clock as quasar_lang::sysvars::Sysvar>::get()?
            .unix_timestamp
            .get();
        let end = self.event_escrow.event_end().min(now);
        self.event_escrow.event_end = end.into();
        self.event_escrow.refund_deadline = CANCELLED_REFUND_DEADLINE.into();
        self.event_escrow.is_active = false.into();

        emit!(EventCancelled {
            escrow: *self.event_escrow.address(),
            event_end: end,
        });
        Ok(())
    }
}
