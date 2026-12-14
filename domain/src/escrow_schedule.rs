//! Postpone and cancel an event's on-chain escrow (.issues/199, escrow
//! instructions 9 `reschedule_event` and 10 `cancel_event`).
//!
//! The program checks the rules; these mirror them so the Worker refuses a
//! request before the organizer signs a transaction the chain would reject,
//! and so the times it builds always keep the refund window.

/// `EventEscrow` account size (`bethere-escrow/src/state.rs`).
pub const EVENT_ESCROW_LEN: usize = 192;
const EVENT_ESCROW_DISCRIMINATOR: u8 = 1;
const ESCROW_VERSION: u8 = 1;
const EVENT_END_AT: usize = 1 + 1 + 32 + 8 + 32 + 32 + 8;
const REFUND_DEADLINE_AT: usize = EVENT_END_AT + 8;
const IS_ACTIVE_AT: usize = REFUND_DEADLINE_AT + 8 + 8 + 8 + 8;

/// `refund_deadline` of a cancelled escrow (`cancel_event` sets it).
pub const CANCELLED_REFUND_DEADLINE: i64 = i64::MAX;

/// The schedule fields of an on-chain `EventEscrow`, unix seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EscrowSchedule {
    pub event_end: i64,
    pub refund_deadline: i64,
    pub is_active: bool,
}

/// Why account bytes are not an `EventEscrow` this code understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    Length(usize),
    Discriminator(u8),
    Version(u8),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Length(n) => write!(
                f,
                "escrow account is {n} bytes, expected {EVENT_ESCROW_LEN}"
            ),
            Self::Discriminator(d) => write!(f, "account discriminator {d} is not an event escrow"),
            Self::Version(v) => write!(f, "escrow account version {v} is not supported"),
        }
    }
}

fn i64_at(data: &[u8], at: usize) -> i64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&data[at..at + 8]);
    i64::from_le_bytes(b)
}

impl EscrowSchedule {
    /// Read the schedule from raw account data. Length, discriminator and
    /// version are all checked: offsets have drifted before when the struct grew.
    pub fn decode(data: &[u8]) -> Result<Self, DecodeError> {
        if data.len() != EVENT_ESCROW_LEN {
            return Err(DecodeError::Length(data.len()));
        }
        if data[0] != EVENT_ESCROW_DISCRIMINATOR {
            return Err(DecodeError::Discriminator(data[0]));
        }
        if data[1] != ESCROW_VERSION {
            return Err(DecodeError::Version(data[1]));
        }
        Ok(Self {
            event_end: i64_at(data, EVENT_END_AT),
            refund_deadline: i64_at(data, REFUND_DEADLINE_AT),
            is_active: data[IS_ACTIVE_AT] != 0,
        })
    }

    pub fn is_cancelled(&self) -> bool {
        self.refund_deadline == CANCELLED_REFUND_DEADLINE
    }
}

/// Why a postpone cannot go ahead. The text is shown to the organizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RescheduleRefusal {
    Cancelled,
    NotActive,
    /// The current end has passed: refunds may already be under way.
    AlreadyEnded,
    NewEndInPast,
    Overflow,
}

impl std::fmt::Display for RescheduleRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Cancelled => "this event's escrow is cancelled",
            Self::NotActive => "the escrow is deactivated, so it can no longer be postponed",
            Self::AlreadyEnded => {
                "the event has already ended on chain; postpone only works before the current end"
            }
            Self::NewEndInPast => "the new end time must be in the future",
            Self::Overflow => "the new time is out of range",
        })
    }
}

/// The on-chain times a postpone writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RescheduleTimes {
    pub new_event_end: i64,
    pub new_refund_deadline: i64,
}

/// Plan moving the escrow's end to `new_end` (unix seconds) at `now`. The
/// refund window (`refund_deadline - event_end`) is kept exactly, so the
/// program's "never shorter" rule always holds.
pub fn plan_reschedule(
    now: i64,
    current: &EscrowSchedule,
    new_end: i64,
) -> Result<RescheduleTimes, RescheduleRefusal> {
    if current.is_cancelled() {
        return Err(RescheduleRefusal::Cancelled);
    }
    if !current.is_active {
        return Err(RescheduleRefusal::NotActive);
    }
    if now >= current.event_end {
        return Err(RescheduleRefusal::AlreadyEnded);
    }
    if new_end <= now {
        return Err(RescheduleRefusal::NewEndInPast);
    }
    let window = current
        .refund_deadline
        .checked_sub(current.event_end)
        .filter(|w| *w > 0)
        .ok_or(RescheduleRefusal::Overflow)?;
    let new_refund_deadline = new_end
        .checked_add(window)
        .ok_or(RescheduleRefusal::Overflow)?;
    Ok(RescheduleTimes {
        new_event_end: new_end,
        new_refund_deadline,
    })
}

/// The event times (ms) to record once a cancel is on chain: the end moves to
/// `min(end, now)` as `cancel_event` does, so every "has it ended" reader
/// opens refunds; the start never ends up after the end.
pub fn cancelled_times_ms(start_ms: i64, end_ms: i64, now_ms: i64) -> (i64, i64) {
    let end = match end_ms > 0 {
        true => end_ms.min(now_ms),
        false => now_ms,
    };
    let start = match start_ms > 0 && start_ms < end {
        true => start_ms,
        false => end - 60_000,
    };
    (start, end)
}
