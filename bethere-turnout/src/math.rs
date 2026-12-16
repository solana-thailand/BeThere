//! Pure arithmetic for outcome and payout, kept free of account types so the
//! host tests can drive it directly.

use crate::state::{MarketStatus, BPS_DENOMINATOR};

/// "checked_in / count >= threshold_bps / 10_000" without division.
/// `count == 0` has no turnout to measure, so the market is void.
pub fn outcome(checked_in: u32, count: u32, threshold_bps: u16) -> MarketStatus {
    if count == 0 {
        return MarketStatus::Void;
    }
    let lhs = (checked_in as u64) * BPS_DENOMINATOR;
    let rhs = (threshold_bps as u64) * (count as u64);
    match lhs >= rhs {
        true => MarketStatus::ResolvedYes,
        false => MarketStatus::ResolvedNo,
    }
}

/// What one position receives. Parimutuel: winners get their stake back plus
/// a pro-rata share of the losing pool (rounded down; dust stays in the
/// vault). Void, or a market where either pool is empty, refunds every stake.
pub fn payout(
    status: MarketStatus,
    yes_pool: u64,
    no_pool: u64,
    yes_amount: u64,
    no_amount: u64,
) -> Option<u64> {
    let refund_all = || yes_amount.checked_add(no_amount);
    match status {
        MarketStatus::Open => None,
        MarketStatus::Void => refund_all(),
        _ if yes_pool == 0 || no_pool == 0 => refund_all(),
        MarketStatus::ResolvedYes => win(yes_amount, yes_pool, no_pool),
        MarketStatus::ResolvedNo => win(no_amount, no_pool, yes_pool),
    }
}

fn win(stake: u64, win_pool: u64, lose_pool: u64) -> Option<u64> {
    let share = (stake as u128) * (lose_pool as u128) / (win_pool as u128);
    stake.checked_add(u64::try_from(share).ok()?)
}
