//! Outcome and payout arithmetic (host test, no SVM).

#[test]
fn outcome_and_payout_math() {
    use bethere_turnout::{math, state::MarketStatus::*};
    assert_eq!(math::outcome(4, 5, 8_000), ResolvedYes); // exactly 80%
    assert_eq!(math::outcome(3, 4, 8_000), ResolvedNo); // 75%
    assert_eq!(math::outcome(0, 0, 8_000), Void);
    assert_eq!(math::payout(ResolvedYes, 40, 20, 10, 0), Some(15));
    assert_eq!(math::payout(ResolvedYes, 40, 20, 0, 5), Some(0));
    assert_eq!(math::payout(ResolvedNo, 40, 0, 7, 0), Some(7)); // empty side: refund
    assert_eq!(math::payout(Void, 40, 20, 3, 4), Some(7));
    assert_eq!(math::payout(Open, 40, 20, 3, 4), None);
    // Large pools do not overflow (u128 intermediate).
    assert_eq!(
        math::payout(ResolvedYes, u64::MAX / 2, u64::MAX / 2, u64::MAX / 4, 0),
        Some(u64::MAX / 4 * 2)
    );
}
