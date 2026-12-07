use quasar_lang::prelude::*;

/// Codes start at 100 so they never collide with bethere-escrow's own
/// codes (0..=22), which `validate_version` on the escrow view returns.
#[error_code]
pub enum TurnoutError {
    /// threshold_bps must be 1..=10_000.
    InvalidThreshold = 100,
    /// close_ts must be in the future and before the escrow's event_end.
    InvalidCloseTime = 101,
    /// Betting is closed (now >= close_ts).
    BettingClosed = 102,
    /// The market is not open for this action.
    MarketNotOpen = 103,
    /// Stake must be greater than zero.
    InvalidAmount = 104,
    /// side must be 0 (No) or 1 (Yes).
    InvalidSide = 105,
    /// The escrow organizer sets check-ins, so that wallet may not bet.
    OrganizerCannotBet = 106,
    /// Resolution is only allowed after the escrow's event_end.
    EventNotEnded = 107,
    /// The resolve window has passed; the market can only be voided.
    ResolveWindowClosed = 108,
    /// A deposit account belongs to a different escrow event.
    WrongEvent = 109,
    /// A deposit account is not at its PDA address.
    WrongDepositAddress = 110,
    /// Deposits must be passed in strictly ascending attendee order (no duplicates).
    DuplicateOrUnordered = 111,
    /// The deposits counted do not match the escrow's depositor count.
    DepositorCountMismatch = 112,
    /// The escrow's totals are not a whole number of deposits.
    InconsistentEscrow = 113,
    /// The market is not settled yet.
    NotSettled = 114,
    /// This position has already been claimed.
    AlreadyClaimed = 115,
    /// The market can not be voided yet.
    VoidNotAllowed = 116,
    /// Account does not belong to this market.
    MarketMismatch = 117,
    /// Mint does not match the market's mint.
    MintMismatch = 118,
    /// Vault does not match the market's vault.
    VaultMismatch = 119,
    /// Arithmetic overflow.
    Overflow = 120,
    /// Nothing to pay out for this position.
    NothingToClaim = 121,
    /// Market schema version not supported.
    VersionMismatch = 122,
}
