use {
    crate::{errors::EscrowError, events::EventRescheduled, state::EventEscrow},
    quasar_lang::prelude::*,
};

/// Move an event's end time and refund deadline on chain (.issues/199).
///
/// Times are fixed at `create_event`; without this, a postponed event could
/// not check anyone in on the new day (`mark_checked_in` fails after
/// `event_end`) and every deposit fell into the no-show refund window of the
/// old date.
///
/// **Access control**: only the organizer, only while the escrow is active.
/// **Rules** (see [`check_reschedule`]): only before the current `event_end`,
/// so no refund has happened yet; the new end is in the future; the refund
/// window is never shorter than before.
#[derive(Accounts)]
#[instruction(event_id: u64)]
pub struct RescheduleEvent {
    #[account(mut)]
    pub organizer: Signer,
    #[account(
        mut,
        has_one(organizer) @ EscrowError::Unauthorized,
        constraints(event_escrow.is_active()) @ EscrowError::EventNotActive,
        address = EventEscrow::seeds(organizer.address(), event_id)
    )]
    pub event_escrow: Account<EventEscrow>,
}

/// Pure decision for [`RescheduleEvent`]: `Ok` when moving
/// `(event_end, refund_deadline)` to `(new_end, new_deadline)` at `now` keeps
/// every attendee's refund rights.
#[inline(always)]
pub fn check_reschedule(
    now: i64,
    event_end: i64,
    refund_deadline: i64,
    new_end: i64,
    new_deadline: i64,
) -> Result<(), EscrowError> {
    // Refunds open at event_end; moving the clock after that could take a
    // refund window away from someone mid-claim.
    if now >= event_end {
        return Err(EscrowError::EventEnded);
    }
    if new_end <= now {
        return Err(EscrowError::EventEndInPast);
    }
    if new_deadline <= new_end {
        return Err(EscrowError::RefundDeadlineNotPassed);
    }
    let window = refund_deadline
        .checked_sub(event_end)
        .ok_or(EscrowError::Overflow)?;
    let new_window = new_deadline
        .checked_sub(new_end)
        .ok_or(EscrowError::Overflow)?;
    if new_window < window {
        return Err(EscrowError::RefundWindowShortened);
    }
    Ok(())
}

impl RescheduleEvent {
    #[inline(always)]
    pub fn reschedule(&mut self, new_end: i64, new_deadline: i64) -> Result<(), ProgramError> {
        // SEC-DUP: Defense-in-depth — no duplicate mutable accounts.
        super::require_distinct(&[*self.organizer.address(), *self.event_escrow.address()])?;
        self.event_escrow.validate_version()?;

        let clock = <Clock as quasar_lang::sysvars::Sysvar>::get()?;
        check_reschedule(
            clock.unix_timestamp.get(),
            self.event_escrow.event_end(),
            self.event_escrow.refund_deadline(),
            new_end,
            new_deadline,
        )?;

        self.event_escrow.event_end = new_end.into();
        self.event_escrow.refund_deadline = new_deadline.into();

        emit!(EventRescheduled {
            escrow: *self.event_escrow.address(),
            event_end: new_end,
            refund_deadline: new_deadline,
        });
        Ok(())
    }
}
