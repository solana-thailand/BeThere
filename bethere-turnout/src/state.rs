use quasar_lang::prelude::*;

pub const MARKET_VERSION: u8 = 1;
pub const POSITION_VERSION: u8 = 1;

/// After event_end, anyone has this long to resolve; after it, anyone may void.
/// Three days: the escrow lets checked-in attendees refund (and close their
/// deposit account) from event_end, so a late resolve can find accounts gone.
pub const RESOLVE_WINDOW_SECS: i64 = 3 * 24 * 60 * 60;

pub const BPS_DENOMINATOR: u64 = 10_000;

/// Market lifecycle, stored as a u8 in `Market::status`.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MarketStatus {
    Open = 0,
    ResolvedYes = 1,
    ResolvedNo = 2,
    Void = 3,
}

impl MarketStatus {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Open),
            1 => Some(Self::ResolvedYes),
            2 => Some(Self::ResolvedNo),
            3 => Some(Self::Void),
            _ => None,
        }
    }
}

/// Which outcome a stake backs.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    No = 0,
    Yes = 1,
}

impl Side {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::No),
            1 => Some(Self::Yes),
            _ => None,
        }
    }
}

/// One binary market on one BeThere escrow event:
/// "checked-in depositors / all depositors >= threshold_bps / 10_000".
/// Seeds: ["market", creator, escrow, threshold_bps]
#[account(discriminator = 1, set_inner)]
#[seeds(b"market", creator: Address, escrow: Address, threshold_bps: u16)]
pub struct Market {
    pub version: u8,
    pub creator: Address,
    /// The bethere-escrow EventEscrow this market reads.
    pub escrow: Address,
    /// Stake mint (the escrow's deposit mint: devnet USDC).
    pub mint: Address,
    /// Token account owned by this market PDA (seeds ["vault", market]).
    pub vault: Address,
    pub threshold_bps: u16,
    /// Bets accepted while now < close_ts.
    pub close_ts: i64,
    /// Copied from the escrow at creation; resolve needs now > event_end.
    pub event_end: i64,
    /// event_end + RESOLVE_WINDOW_SECS; after it an unresolved market is void.
    pub resolve_deadline: i64,
    pub yes_pool: u64,
    pub no_pool: u64,
    /// MarketStatus as u8.
    pub status: u8,
    /// escrow.total_deposited when the current tally started.
    pub tally_total_deposited: u64,
    /// Deposits counted so far in the current tally.
    pub tally_count: u32,
    pub tally_checked_in: u32,
    /// Last attendee counted; the next must be strictly greater.
    pub tally_cursor: Address,
    pub bump: u8,
    pub vault_bump: u8,
    pub _padding: [u8; 32],
}

/// One bettor's stakes in one market.
/// Seeds: ["position", market, bettor]
#[account(discriminator = 2, set_inner)]
#[seeds(b"position", market: Address, bettor: Address)]
pub struct Position {
    pub version: u8,
    pub market: Address,
    pub bettor: Address,
    pub yes_amount: u64,
    pub no_amount: u64,
    pub claimed: bool,
    pub bump: u8,
    pub _padding: [u8; 16],
}

/// Token vault PDA owned by the market.
#[derive(Seeds)]
#[seeds(b"vault", market: Address)]
pub struct MarketVault;
