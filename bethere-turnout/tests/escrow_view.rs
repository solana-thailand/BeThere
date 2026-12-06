//! The escrow view must point at the deployed escrow and read its layout.
mod common;
use common::*;

#[test]
fn view_id_matches_the_escrow_programs_declare_id() {
    let src = std::fs::read_to_string("../bethere-escrow/src/lib.rs").unwrap();
    let declared = src
        .lines()
        .find_map(|l| l.trim().strip_prefix("declare_id!(\""))
        .and_then(|l| l.split('"').next())
        .expect("declare_id! in bethere-escrow/src/lib.rs");
    assert_eq!(ESCROW.to_string(), declared);
}

#[test]
fn real_escrow_accounts_have_the_sizes_the_view_expects() {
    let mut w = World::new();
    let (escrow, deps) = w.escrow_event(1, 1, 1);
    // Sizes from bethere-escrow/src/state.rs doc comments (192 and 96 bytes).
    assert_eq!(w.account(&escrow).data.len(), 192);
    assert_eq!(w.account(&deps[0]).data.len(), 96);
}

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
