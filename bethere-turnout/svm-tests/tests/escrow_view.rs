//! The escrow view must point at the deployed escrow and read its layout.
mod common;
use common::*;

#[test]
fn view_id_matches_the_escrow_programs_declare_id() {
    assert_eq!(declared("../../bethere-escrow/src/lib.rs"), ESCROW_ID);
    assert_eq!(declared("../escrow-view/src/lib.rs"), ESCROW_ID);
}

#[test]
fn turnout_id_matches_the_programs_declare_id() {
    assert_eq!(declared("../src/lib.rs"), TURNOUT_ID);
}

fn declared(path: &str) -> String {
    let src = std::fs::read_to_string(path).unwrap();
    src.lines()
        .find_map(|l| l.trim().strip_prefix("declare_id!(\""))
        .and_then(|l| l.split('"').next())
        .unwrap_or_else(|| panic!("declare_id! in {path}"))
        .to_string()
}

#[test]
fn real_escrow_accounts_have_the_sizes_the_view_expects() {
    let mut w = World::new();
    let (escrow, deps) = w.escrow_event(1, 1, 1);
    // Sizes from bethere-escrow/src/state.rs doc comments (192 and 96 bytes).
    assert_eq!(w.account(&escrow).data.len(), 192);
    assert_eq!(w.account(&deps[0]).data.len(), 96);
}
