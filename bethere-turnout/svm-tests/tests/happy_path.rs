//! End to end on the real escrow program: 6 depositors, 5 check in (83%),
//! a market "at least 80% show up", three bettors, resolve, claim.
mod common;
use common::*;

const YES1: quasar_svm::Pubkey = quasar_svm::Pubkey::new_from_array([21; 32]);
const YES2: quasar_svm::Pubkey = quasar_svm::Pubkey::new_from_array([22; 32]);
const NO1: quasar_svm::Pubkey = quasar_svm::Pubkey::new_from_array([23; 32]);

fn setup() -> (
    World,
    quasar_svm::Pubkey,
    Vec<quasar_svm::Pubkey>,
    quasar_svm::Pubkey,
) {
    let mut w = World::new();
    let (escrow, deps) = w.escrow_event(1, 6, 5);
    let market = w.create_market(escrow, 8_000);
    for b in [YES1, YES2, NO1] {
        w.wallet(b, 100_000_000);
    }
    w.bet(market, escrow, YES1, 1, 10_000_000)
        .expect("bet yes1");
    w.bet(market, escrow, YES2, 1, 30_000_000)
        .expect("bet yes2");
    w.bet(market, escrow, NO1, 0, 20_000_000).expect("bet no1");
    (w, escrow, deps, market)
}

#[test]
fn one_shot_resolve_pays_winners_pro_rata() {
    let (mut w, escrow, deps, market) = setup();
    let m = w.market(&market);
    assert_eq!(
        (m.yes_pool, m.no_pool, m.status),
        (40_000_000, 20_000_000, OPEN)
    );

    w.svm.warp_to_timestamp(EVENT_END + 1);
    w.resolve(market, escrow, &deps).expect("resolve");
    let m = w.market(&market);
    assert_eq!(
        (m.status, m.tally_count, m.tally_checked_in),
        (RESOLVED_YES, 6, 5)
    );

    // Yes pool 40, No pool 20: YES1 staked 10 -> 10 + 10*20/40 = 15; YES2 30 -> 45.
    w.claim(market, YES1).expect("claim yes1");
    w.claim(market, YES2).expect("claim yes2");
    assert_eq!(
        w.balance(&ta_of(&YES1)),
        100_000_000 - 10_000_000 + 15_000_000
    );
    assert_eq!(
        w.balance(&ta_of(&YES2)),
        100_000_000 - 30_000_000 + 45_000_000
    );
    assert_eq!(w.balance(&vault_pda(&market)), 0);

    // The loser has nothing to claim; a winner cannot claim twice.
    assert!(w.claim(market, NO1).is_err());
    w.claim(market, YES1)
        .assert_error(custom(E_ALREADY_CLAIMED));
}

#[test]
fn chunked_resolve_reaches_the_same_outcome() {
    let (mut w, escrow, deps, market) = setup();
    w.svm.warp_to_timestamp(EVENT_END + 1);
    for chunk in deps.chunks(2) {
        w.resolve_partial(market, escrow, chunk).expect("chunk");
    }
    let m = w.market(&market);
    assert_eq!(
        (m.status, m.tally_count, m.tally_checked_in),
        (RESOLVED_YES, 6, 5)
    );
}

#[test]
fn below_threshold_resolves_no() {
    let mut w = World::new();
    let (escrow, deps) = w.escrow_event(2, 6, 4); // 4/6 = 67% < 80%
    let market = w.create_market(escrow, 8_000);
    w.svm.warp_to_timestamp(EVENT_END + 1);
    w.resolve(market, escrow, &deps).expect("resolve");
    assert_eq!(w.market(&market).status, RESOLVED_NO);
}

#[test]
fn unresolved_market_voids_after_the_window_and_refunds() {
    let (mut w, _escrow, _deps, market) = setup();
    w.svm.warp_to_timestamp(EVENT_END + RESOLVE_WINDOW);
    w.void(market).assert_error(custom(E_VOID_NOT_ALLOWED));
    w.svm.warp_to_timestamp(EVENT_END + RESOLVE_WINDOW + 1);
    w.void(market).expect("void");
    assert_eq!(w.market(&market).status, VOID);
    for b in [YES1, YES2, NO1] {
        w.claim(market, b).expect("refund");
        assert_eq!(w.balance(&ta_of(&b)), 100_000_000);
    }
}
