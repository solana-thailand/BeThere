//! create_market, bet and claim must refuse bad input and bad timing.
mod common;
use {common::*, quasar_svm::Pubkey};

const BETTOR: Pubkey = Pubkey::new_from_array([31; 32]);

fn world() -> (World, Pubkey, Pubkey) {
    let mut w = World::new();
    let (escrow, _) = w.escrow_event(1, 3, 2);
    let market = w.create_market(escrow, 8_000);
    w.wallet(BETTOR, 50_000_000);
    (w, escrow, market)
}

#[test]
fn control_a_normal_bet_is_accepted() {
    let (mut w, escrow, market) = world();
    w.bet(market, escrow, BETTOR, 1, 5_000_000).expect("bet");
    w.bet(market, escrow, BETTOR, 0, 1_000_000)
        .expect("second bet, other side");
    let m = w.market(&market);
    assert_eq!((m.yes_pool, m.no_pool), (5_000_000, 1_000_000));
}

#[test]
fn bet_at_or_after_close_fails() {
    let (mut w, escrow, market) = world();
    for t in [CLOSE_TS, CLOSE_TS + 1, EVENT_END + 1] {
        w.svm.warp_to_timestamp(t);
        w.bet(market, escrow, BETTOR, 1, 5_000_000)
            .assert_error(custom(E_BETTING_CLOSED));
    }
}

#[test]
fn organizer_wallet_cannot_bet() {
    let (mut w, escrow, market) = world();
    w.wallet(ORGANIZER, 50_000_000);
    w.bet(market, escrow, ORGANIZER, 0, 5_000_000)
        .assert_error(custom(E_ORGANIZER_CANNOT_BET));
}

#[test]
fn bad_side_and_zero_stake_fail() {
    let (mut w, escrow, market) = world();
    w.bet(market, escrow, BETTOR, 2, 5_000_000)
        .assert_error(custom(E_INVALID_SIDE));
    w.bet(market, escrow, BETTOR, 1, 0)
        .assert_error(custom(E_INVALID_AMOUNT));
}

#[test]
fn bet_with_another_events_escrow_fails() {
    let (mut w, _escrow, market) = world();
    let (other, _) = w.escrow_event(2, 1, 0);
    w.bet(market, other, BETTOR, 1, 5_000_000)
        .assert_error(custom(E_WRONG_EVENT));
}

#[test]
fn create_market_rejects_bad_close_time_and_threshold() {
    let mut w = World::new();
    let (escrow, _) = w.escrow_event(1, 1, 0);
    for close in [T0, T0 - 1, EVENT_END, EVENT_END + 1] {
        let i = w.create_market_ix(escrow, 8_000, close);
        w.run(&i).assert_error(custom(E_INVALID_CLOSE_TIME));
    }
    for bps in [0u16, 10_001] {
        let i = w.create_market_ix(escrow, bps, CLOSE_TS);
        w.run(&i).assert_error(custom(E_INVALID_THRESHOLD));
    }
}

#[test]
fn claim_before_settlement_fails() {
    let (mut w, escrow, market) = world();
    w.bet(market, escrow, BETTOR, 1, 5_000_000).expect("bet");
    w.claim(market, BETTOR).assert_error(custom(E_NOT_SETTLED));
}

#[test]
fn one_sided_market_refunds_every_stake() {
    let (mut w, escrow, market) = world();
    w.bet(market, escrow, BETTOR, 1, 5_000_000).expect("bet");
    w.svm.warp_to_timestamp(EVENT_END + 1);
    let deps: Vec<Pubkey> = {
        let e = escrow_pda(1);
        let mut v: Vec<(Vec<u8>, Pubkey)> = (0..3)
            .map(|i| {
                let a = key(101, i);
                (a.to_bytes().to_vec(), deposit_pda(&e, &a))
            })
            .collect();
        v.sort();
        v.into_iter().map(|(_, d)| d).collect()
    };
    w.resolve(market, escrow, &deps).expect("resolve"); // 2/3 < 80% -> No
    assert_eq!(w.market(&market).status, RESOLVED_NO);
    // No side is empty, so the lone Yes bettor gets the stake back.
    w.claim(market, BETTOR).expect("refund");
    assert_eq!(w.balance(&ta_of(&BETTOR)), 50_000_000);
}
