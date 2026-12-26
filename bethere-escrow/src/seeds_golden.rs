//! The program's own `#[seeds]` against the pinned golden vectors
//! (`domain/tests/fixtures/golden_vectors.json`, values from
//! `solana find-program-derived-address`). A host unit test inside the crate,
//! because `state` is private and the SVM tests (svm-tests/) cannot link this
//! crate. They check the same fixture with explicit seeds.
extern crate std;

use {
    crate::state::{AttendeeDeposit, EventEscrow},
    core::str::FromStr,
    quasar_lang::prelude::*,
    serde_json::Value,
};

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../domain/tests/fixtures/golden_vectors.json"
    ))
    .expect("golden_vectors.json parses")
}

fn address(v: &Value) -> Address {
    Address::from_str(v.as_str().expect("address is a string")).expect("valid base58 address")
}

#[test]
fn program_seeds_match_the_golden_pdas() {
    let f = fixture();
    let pda = &f["escrow_pda"];
    assert_eq!(address(&pda["program_id"]), crate::ID);
    let organizer = address(&pda["organizer"]);
    let attendee = address(&pda["attendee"]);
    let cases = pda["cases"].as_array().expect("cases array");
    assert!(!cases.is_empty());
    for case in cases {
        let event_id = case["event_id"].as_u64().expect("event_id is u64");
        let (escrow, escrow_bump) = Address::find_program_address(
            &EventEscrow::seeds(&organizer, event_id).as_slices(),
            &crate::ID,
        );
        assert_eq!(escrow, address(&case["escrow"]), "escrow, event {event_id}");
        assert_eq!(
            u64::from(escrow_bump),
            case["escrow_bump"].as_u64().unwrap(),
            "escrow bump"
        );
        let (deposit, deposit_bump) = Address::find_program_address(
            &AttendeeDeposit::seeds(&escrow, &attendee).as_slices(),
            &crate::ID,
        );
        assert_eq!(
            deposit,
            address(&case["deposit"]),
            "deposit, event {event_id}"
        );
        assert_eq!(
            u64::from(deposit_bump),
            case["deposit_bump"].as_u64().unwrap(),
            "deposit bump"
        );
    }
}
