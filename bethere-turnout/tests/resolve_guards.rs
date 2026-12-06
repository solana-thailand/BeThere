//! Every way to lie to `resolve` must fail. Each test starts from a real
//! escrow event (6 depositors, 5 checked in) and changes one thing.
mod common;
use {
    common::*,
    quasar_svm::{Account, Pubkey},
};

const OTHER_PROGRAM: Pubkey = Pubkey::new_from_array([77; 32]);

fn world() -> (World, Pubkey, Vec<Pubkey>, Pubkey) {
    let mut w = World::new();
    let (escrow, deps) = w.escrow_event(1, 6, 5);
    let market = w.create_market(escrow, 8_000);
    w.svm.warp_to_timestamp(EVENT_END + 1);
    (w, escrow, deps, market)
}

/// A second, unrelated escrow event. The escrow refuses to create an event
/// whose end is already past, so step back in time to make it.
fn other_event(w: &mut World) -> (Pubkey, Vec<Pubkey>) {
    w.svm.warp_to_timestamp(T0);
    let other = w.escrow_event(2, 1, 1);
    w.svm.warp_to_timestamp(EVENT_END + 1);
    other
}

/// Copy a real deposit's bytes to a new address with a chosen owner.
fn forge(w: &mut World, from: &Pubkey, at: Pubkey, owner: Pubkey) -> Pubkey {
    let real = w.account(from);
    w.svm.set_account(Account {
        address: at,
        owner,
        ..real
    });
    at
}

#[test]
fn control_the_unchanged_world_resolves() {
    // Without this, every "must fail" below could be failing for a reason
    // that has nothing to do with the change it makes.
    let (mut w, escrow, deps, market) = world();
    w.resolve(market, escrow, &deps).expect("resolve");
}

#[test]
fn deposit_owned_by_another_program_fails() {
    let (mut w, escrow, mut deps, market) = world();
    deps[2] = forge(&mut w, &deps[2].clone(), key(70, 1), OTHER_PROGRAM);
    w.resolve(market, escrow, &deps)
        .assert_error(illegal_owner());
}

#[test]
fn escrow_owned_by_another_program_fails_at_create() {
    let mut w = World::new();
    let (escrow, _) = w.escrow_event(1, 2, 1);
    let fake = key(71, 1);
    let real = w.account(&escrow);
    w.svm.set_account(Account {
        address: fake,
        owner: OTHER_PROGRAM,
        ..real
    });
    let i = w.create_market_ix(fake, 8_000, CLOSE_TS);
    w.run(&i).assert_error(illegal_owner());
}

#[test]
fn deposit_at_a_non_pda_address_fails() {
    // Escrow-owned bytes at the wrong address: cannot happen on chain, but
    // proves the PDA re-derivation is checked, not assumed.
    let (mut w, escrow, mut deps, market) = world();
    deps[2] = forge(&mut w, &deps[2].clone(), key(72, 1), ESCROW);
    w.resolve(market, escrow, &deps)
        .assert_error(custom(E_WRONG_DEPOSIT_ADDRESS));
}

#[test]
fn duplicate_deposit_fails() {
    let (mut w, escrow, mut deps, market) = world();
    deps[3] = deps[2]; // still 6 accounts, one counted twice
                       // Within one transaction Quasar itself rejects a repeated remaining
                       // account (RemainingAccountDuplicate, 3016) before our code runs. Our
                       // own ordering check is the layer that catches it across chunks
                       // (duplicate_across_chunks_fails) and out-of-order lists (below).
    w.resolve(market, escrow, &deps)
        .assert_error(custom(QUASAR_REMAINING_DUPLICATE));
}

#[test]
fn duplicate_across_chunks_fails() {
    let (mut w, escrow, deps, market) = world();
    w.resolve_partial(market, escrow, &deps[..3])
        .expect("chunk 1");
    w.resolve_partial(market, escrow, &deps[2..])
        .assert_error(custom(E_DUPLICATE_OR_UNORDERED));
}

#[test]
fn unordered_deposits_fail() {
    let (mut w, escrow, mut deps, market) = world();
    deps.swap(1, 4);
    w.resolve(market, escrow, &deps)
        .assert_error(custom(E_DUPLICATE_OR_UNORDERED));
}

#[test]
fn missing_depositor_fails_one_shot() {
    // Hiding the one no-show would turn 5/6 into 5/5.
    let (mut w, escrow, deps, market) = world();
    w.resolve(market, escrow, &deps[..5])
        .assert_error(custom(E_DEPOSITOR_COUNT_MISMATCH));
}

#[test]
fn missing_depositor_never_settles_in_chunks() {
    let (mut w, escrow, deps, market) = world();
    w.resolve_partial(market, escrow, &deps[..3])
        .expect("chunk 1");
    w.resolve_partial(market, escrow, &deps[3..5])
        .expect("chunk 2");
    let m = w.market(&market);
    assert_eq!((m.status, m.tally_count), (OPEN, 5));
}

#[test]
fn deposit_from_another_event_fails() {
    let (mut w, escrow, mut deps, market) = world();
    let (_, other) = other_event(&mut w);
    deps[2] = other[0];
    w.resolve(market, escrow, &deps)
        .assert_error(custom(E_WRONG_EVENT));
}

#[test]
fn another_events_escrow_account_fails() {
    let (mut w, _escrow, _deps, market) = world();
    let (other_escrow, other) = other_event(&mut w);
    w.resolve(market, other_escrow, &other)
        .assert_error(custom(E_WRONG_EVENT));
}

#[test]
fn resolve_before_event_end_fails() {
    let (mut w, escrow, deps, market) = world();
    // Check-in is still allowed at exactly event_end, so that second fails too.
    for t in [CLOSE_TS, EVENT_END - 1, EVENT_END] {
        w.svm.warp_to_timestamp(t);
        w.resolve(market, escrow, &deps)
            .assert_error(custom(E_EVENT_NOT_ENDED));
    }
}

#[test]
fn resolve_after_the_window_fails() {
    let (mut w, escrow, deps, market) = world();
    w.svm.warp_to_timestamp(EVENT_END + RESOLVE_WINDOW + 1);
    w.resolve(market, escrow, &deps)
        .assert_error(custom(E_RESOLVE_WINDOW_CLOSED));
}

#[test]
fn second_resolve_fails() {
    let (mut w, escrow, deps, market) = world();
    w.resolve(market, escrow, &deps).expect("resolve");
    w.resolve(market, escrow, &deps)
        .assert_error(custom(E_MARKET_NOT_OPEN));
}

#[test]
fn late_deposit_restarts_the_chunked_tally() {
    let (mut w, escrow, deps, market) = world();
    w.resolve_partial(market, escrow, &deps[..2])
        .expect("chunk 1");
    // The escrow takes deposits while active, even after event_end.
    let late = w.escrow_deposit(1, key(101, 200));
    let mut all = deps.clone();
    all.push(late);
    all.sort_by_key(|d| w.account(d).data[2..34].to_vec());
    // Finishing the old tally would miss the new depositor; it restarts.
    w.resolve_partial(market, escrow, &deps[2..])
        .expect("chunk 2");
    let m = w.market(&market);
    assert_eq!((m.status, m.tally_count), (OPEN, 4));
    w.resolve(market, escrow, &all).expect("full resolve");
    let m = w.market(&market);
    assert_eq!(
        (m.status, m.tally_count, m.tally_checked_in),
        (RESOLVED_NO, 7, 5)
    ); // 5/7 = 71% < 80%
}
