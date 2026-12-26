//! Plan 014 Phase 2.4 R1 — EscrowStatus transition allowlist contract test.
//!
//! katgpt-rs demands that monetary state machines be unambiguous. Our
//! equivalent: **the escrow lifecycle allowlist must be pinned and drift-proof**.
//!
//! The Phase 2.4 type-state audit (handover 116) found that the runtime
//! transition allowlist for `EscrowStatus` lived in TWO independent copies —
//! one in the async, DB-backed `update_event`, one in the pure `apply_update`.
//! They have since been collapsed: `update_event` loads the config, calls
//! `apply_update`, and persists. So Layer 2 below pins the *opposite* property
//! to the one this file was written for — the allowlist must appear exactly
//! ONCE, and a reintroduced second copy fails the guard.
//!
//! The allowlist now lives in `worker/src/event_store/write/update.rs` (issue
//! #052 split the old single `write.rs` into a directory); `WRITE_RS_REL` is
//! the single place that path is written down.
//!
//! The allowlist enumerates 8 legal transitions:
//!
//!   None → Initialized
//!   Initialized → Deactivated
//!   Deactivated → Closed
//!   Closed → None
//!   Cancelled → None
//!   Initialized → Cancelled   (cancel_event, PR 375)
//!   Deactivated → Cancelled   (cancel_event, PR 375)
//!   Cancelled → Closed
//!
//! All other 17 pairs (including self-transitions) are rejected with:
//!   `"invalid escrow status transition: {source} → {target}"`
//!
//! This file encodes the discipline as a regression guard with two layers:
//!
//! ## Layer 1 — Behavioral contract (exhaustive 25-case matrix)
//!
//! Drives `apply_update` — the pure, IO-free function — with every
//! (source, target) pair in the 5×5 cartesian product. Asserts the 8 legal
//! transitions succeed (and mutate `config.escrow_status`), and the 17
//! illegal transitions produce the exact error format and leave the config
//! unchanged.
//!
//! ## Layer 2 — Source-scan drift guard
//!
//! Reads the allowlist's source file as raw text and asserts that:
//!   - Each of the 5 canonical arm-strings appears exactly 1×. A second copy of
//!     the allowlist, or an edited arm, moves the count off 1 and fires.
//!   - The total `(EscrowStatus::` arm-pattern count is exactly 5 — one per
//!     legal transition. A 6th transition raises it and fires.
//!   - The error format string appears exactly 1×.
//!
//! ## Layer 3 — Writer-set guard
//!
//! Layers 1 and 2 pin the allowlist but not *who may bypass it*. Every event
//! write persists a whole `EventConfig` through `save_event_config` / the D1
//! `upsert_event`, so a handler that loads a config, assigns `escrow_status`
//! and saves would skip `apply_update` entirely with both layers above still
//! green. Layer 3 walks `worker/src` and fails on any `.escrow_status =`
//! assignment outside the licensed file. (`==` comparisons and the SQL
//! `escrow_status = ?` bind text are excluded — neither is a transition.)
//!
//! ## What this guard deliberately allows
//!
//! - Adding a new `EscrowStatus` variant — as long as the allowlist and
//!   `LEGAL_TRANSITIONS` in this file are updated in the same diff.
//! - Changing the error message wording — as long as this file is updated too.
//!
//! ## What this guard deliberately forbids
//!
//! - Reintroducing a second copy of the allowlist (the original drift risk).
//! - Changing the allowlist without updating the canonical list in this file.
//! - Any writer of `escrow_status` other than `apply_update`.
//!
//! ## Audit baseline (2026-06-27)
//!
//! The Phase 2.4 audit confirmed: 5 legal transitions, 20 illegal, exact error
//! format with U+2192 arrow, and — at the time — two copies of the allowlist.
//! This test pins all of those properties, with the copy count now pinned at
//! one (plan 022 §7).
//!
//! ## Run
//!
//! ```sh
//! cargo test -p event-checkin-worker --test escrow_transition_contract
//! ```
//!
//! ## Note on visibility
//!
//! This test calls `apply_update` via `event_checkin_worker::event_store::apply_update`.
//! If the `event_store` module is not `pub` in `worker/src/lib.rs`, this test
//! will fail to compile. The fix is a one-word change (`mod` → `pub mod`) in
//! `lib.rs` — this exposes an already-internal module to tests without
//! changing any production behavior.

use std::fs;
use std::path::Path;

use event_checkin_domain::models::event::{EscrowStatus, EventConfig, UpdateEventRequest};
use event_checkin_worker::event_store::apply_update;

// ================================================================================================
// Canonical source of truth
// ================================================================================================

/// The 8 legal `EscrowStatus` transitions.
///
/// This is the single source of truth for what the allowlist should contain.
/// Both the behavioral test (Layer 1) and the source-scan drift guard
/// (Layer 2) derive their expectations from this constant. If you add or
/// remove a transition, update this list AND both copies in
/// the allowlist's source file (see `WRITE_RS_REL`).
const LEGAL_TRANSITIONS: &[(EscrowStatus, EscrowStatus)] = &[
    (EscrowStatus::None, EscrowStatus::Initialized),
    (EscrowStatus::Initialized, EscrowStatus::Deactivated),
    (EscrowStatus::Deactivated, EscrowStatus::Closed),
    (EscrowStatus::Closed, EscrowStatus::None),
    (EscrowStatus::Cancelled, EscrowStatus::None),
    // cancel_event on chain (PR 375): a live or deactivated escrow can be
    // cancelled; a cancelled one is closed once its vault is empty.
    (EscrowStatus::Initialized, EscrowStatus::Cancelled),
    (EscrowStatus::Deactivated, EscrowStatus::Cancelled),
    (EscrowStatus::Cancelled, EscrowStatus::Closed),
];

/// All 5 `EscrowStatus` variants, in canonical order.
///
/// Used to enumerate the full 5×5 = 25 (source, target) cartesian product.
const ALL_STATUSES: &[EscrowStatus] = &[
    EscrowStatus::None,
    EscrowStatus::Initialized,
    EscrowStatus::Deactivated,
    EscrowStatus::Closed,
    EscrowStatus::Cancelled,
];

// ================================================================================================
// Helpers
// ================================================================================================

/// Render an `EscrowStatus` variant as it appears in the `matches!` arms of
/// the allowlist source — e.g., `EscrowStatus::None`.
///
/// Used to construct arm-strings for the source-scan drift guard. Takes a
/// reference because `EscrowStatus` is `Clone` but not `Copy`; the const
/// arrays in this file cannot be moved out of.
fn arm_str(s: &EscrowStatus) -> &'static str {
    match s {
        EscrowStatus::None => "EscrowStatus::None",
        EscrowStatus::Initialized => "EscrowStatus::Initialized",
        EscrowStatus::Deactivated => "EscrowStatus::Deactivated",
        EscrowStatus::Closed => "EscrowStatus::Closed",
        EscrowStatus::Cancelled => "EscrowStatus::Cancelled",
    }
}

/// Whether a (source, target) pair is in the legal transitions allowlist.
///
/// Takes references because the caller iterates over `&EscrowStatus` from the
/// const arrays (`EscrowStatus` is not `Copy`).
fn is_legal(from: &EscrowStatus, to: &EscrowStatus) -> bool {
    LEGAL_TRANSITIONS.iter().any(|(f, t)| f == from && t == to)
}

/// Construct a minimal `EventConfig` with the given `escrow_status`.
///
/// Uses the proven minimal JSON from `serde_contract.rs` (which tests the
/// same struct's serde defaults), then overrides `escrow_status`. All other
/// fields are either empty strings, zero, or their serde defaults.
///
/// `escrow_address` is empty (default), which causes `apply_update` to skip
/// the SEC-002 escrow-critical field lock — ensuring the test cleanly
/// reaches the `escrow_status` transition check.
fn make_config(status: &EscrowStatus) -> EventConfig {
    let json = r#"{"id":"x","name":"E","slug":"x","tagline":"","link":"","status":"draft","event_start_ms":0,"event_end_ms":0,"sheet_id":"","sheet_name":"","staff_sheet_name":"","created_at":"","updated_at":""}"#;
    let mut config: EventConfig =
        serde_json::from_str(json).expect("minimal EventConfig JSON must parse");
    config.escrow_status.clone_from(status);
    config
}

/// Construct an `UpdateEventRequest` that requests a transition to `target`.
///
/// All other fields are `None` (default), ensuring `apply_update` processes
/// ONLY the `escrow_status` field and reaches the transition check without
/// triggering any other validation (SEC-002 lock, SEC-003 cap, etc.).
fn make_request(target: &EscrowStatus) -> UpdateEventRequest {
    UpdateEventRequest {
        escrow_status: Some((*target).clone()),
        ..Default::default()
    }
}

// ================================================================================================
// Layer 1 — Behavioral contract (exhaustive 25-case matrix on apply_update)
// ================================================================================================

#[test]
fn all_legal_transitions_succeed_and_mutate_config() {
    for (source, target) in LEGAL_TRANSITIONS {
        // source, target: &EscrowStatus (EscrowStatus is Clone but not Copy).
        // Helpers take references; assertions compare &EscrowStatus == &EscrowStatus.
        let mut config = make_config(source);
        let req = make_request(target);

        let result = apply_update(&mut config, &req);

        assert!(
            result.is_ok(),
            "legal transition {:?} → {:?} should succeed, got Err({})",
            source,
            target,
            result.unwrap_err()
        );
        assert_eq!(
            &config.escrow_status, target,
            "after legal transition {:?} → {:?}, config.escrow_status must be the target",
            source, target
        );
    }
}

#[test]
fn all_illegal_transitions_fail_with_exact_error_format() {
    let mut illegal_count = 0usize;

    for source in ALL_STATUSES {
        for target in ALL_STATUSES {
            if is_legal(source, target) {
                continue;
            }
            illegal_count += 1;

            let mut config = make_config(source);
            let req = make_request(target);

            let result = apply_update(&mut config, &req);

            let expected_error =
                format!("invalid escrow status transition: {} → {}", source, target);

            assert_eq!(
                result,
                Err(expected_error.clone()),
                "illegal transition {:?} → {:?} must produce exact error {:?}",
                source,
                target,
                expected_error
            );
        }
    }

    // Sanity: 5 variants × 5 variants = 25 total pairs; 8 legal; 17 illegal.
    assert_eq!(
        illegal_count, 17,
        "expected exactly 17 illegal transitions in the 5×5 matrix, found {illegal_count}"
    );
}

#[test]
fn illegal_transition_leaves_config_unchanged() {
    // Spot-check: a rejected transition must not mutate config.escrow_status.
    // This guards against a bug where the assignment happens before the check.
    let illegal_pairs: [(EscrowStatus, EscrowStatus); 4] = [
        (EscrowStatus::None, EscrowStatus::Closed),
        (EscrowStatus::Initialized, EscrowStatus::None),
        (EscrowStatus::Closed, EscrowStatus::Initialized),
        (EscrowStatus::Cancelled, EscrowStatus::Initialized),
    ];

    for (source, target) in &illegal_pairs {
        let mut config = make_config(source);
        let req = make_request(target);

        let _ = apply_update(&mut config, &req);

        assert_eq!(
            &config.escrow_status, source,
            "rejected transition {:?} → {:?} must not mutate config.escrow_status",
            source, target
        );
    }
}

// ================================================================================================
// Layer 2 — Source-scan drift guard
// ================================================================================================

/// Root of the worker crate, resolved from `CARGO_MANIFEST_DIR`.
const WORKER_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"));

/// Relative path to the file containing the allowlist.
const WRITE_RS_REL: &str = "src/event_store/write/update.rs";

/// Read the allowlist's source file (`WRITE_RS_REL`) as a string.
fn read_write_rs() -> String {
    let path = Path::new(WORKER_ROOT).join(WRITE_RS_REL);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

#[test]
fn each_canonical_arm_appears_exactly_once_in_source() {
    // The allowlist has one home: `apply_update`. A count of 2 means a second
    // copy was reintroduced (the shape this file was written for); a count of
    // 0 means an arm was edited or removed.
    let source = read_write_rs();

    for (from, to) in LEGAL_TRANSITIONS {
        let arm = format!("({}, {})", arm_str(from), arm_str(to));
        let count = source.matches(&arm).count();
        assert_eq!(
            count, 1,
            "arm `{arm}` must appear exactly 1× in write/update.rs (in apply_update); \
             found {count}. More than one means the allowlist was duplicated \
             again; none means you added/removed a transition, in which case \
             update LEGAL_TRANSITIONS in this test to match."
        );
    }
}

#[test]
fn escrow_init_confirm_rejects_a_repoint_with_a_clear_error() {
    // `Initialized → Initialized` is illegal by design (repointing a live escrow
    // strands the deposits held at the old address). The confirm handler must
    // therefore catch that case itself and explain it — falling through to
    // `update_event` turns a legitimate operator state conflict into an opaque
    // 500 "failed to persist escrow state".
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/handlers/deposit/escrow/status.rs");
    let src = fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));

    let guard_at = src
        .find("event.escrow_status == EscrowStatus::Initialized && !already_persisted")
        .expect(
            "confirm_escrow_init must reject a repoint explicitly; without it the illegal              self-transition surfaces as a 500 with no recovery instructions",
        );
    let persist_at = src
        .find("event_store::update_event(")
        .expect("confirm_escrow_init must persist through update_event");
    assert!(
        guard_at < persist_at,
        "the repoint guard must run BEFORE update_event, or the allowlist rejects it first"
    );
    assert!(
        src[guard_at..persist_at].contains("AppError::Validation"),
        "a repoint is an operator state conflict, not a server fault — it must be a \
         Validation error, not an Internal one"
    );
    assert!(
        src[guard_at..persist_at].contains("Deactivated"),
        "the error must name the wind-down path (Initialized → Deactivated → Closed → \
         None); a refusal with no recovery just moves the confusion"
    );
}

#[test]
fn total_arm_count_matches_the_allowlist() {
    // One `(EscrowStatus::` occurrence per legal transition. Adding a 6th
    // transition, or duplicating the `matches!`, changes this count.
    //
    // The pattern `(EscrowStatus::` is specific enough that it only matches
    // the `matches!` arm tuples — it does not match the standalone
    // `matches!(s, EscrowStatus::None)` in the is_escrow_reset check (which
    // lacks the leading paren).
    let source = read_write_rs();
    let total = source.matches("(EscrowStatus::").count();

    assert_eq!(
        total,
        LEGAL_TRANSITIONS.len(),
        "expected one `(EscrowStatus::` arm-pattern occurrence per legal \
         transition in write/update.rs; found {total}. A change here means a \
         transition was added or removed, or the allowlist was duplicated. \
         Update LEGAL_TRANSITIONS in this test to match."
    );
}

#[test]
fn error_format_string_appears_exactly_once_in_source() {
    // One home for the error wording, matching the one home for the allowlist.
    let source = read_write_rs();
    let error_prefix = "invalid escrow status transition:";
    let count = source.matches(error_prefix).count();

    assert_eq!(
        count, 1,
        "error format string `{error_prefix}` must appear exactly 1× in \
         write/update.rs (in apply_update); found {count}."
    );
}

// ================================================================================================
// Self-tests
// ================================================================================================

mod self_tests {
    use super::*;

    #[test]
    fn canonical_constants_are_well_formed() {
        // LEGAL_TRANSITIONS must have exactly 8 entries.
        assert_eq!(
            LEGAL_TRANSITIONS.len(),
            8,
            "LEGAL_TRANSITIONS must contain exactly 8 transitions"
        );
        // ALL_STATUSES must have exactly 5 entries.
        assert_eq!(
            ALL_STATUSES.len(),
            5,
            "ALL_STATUSES must contain exactly 5 variants"
        );
        // The cartesian product is 5 × 5 = 25.
        let total_pairs = ALL_STATUSES.len() * ALL_STATUSES.len();
        assert_eq!(total_pairs, 25);
        // Legal + illegal = total.
        let illegal = total_pairs - LEGAL_TRANSITIONS.len();
        assert_eq!(illegal, 17);
    }

    #[test]
    fn no_duplicate_legal_transitions() {
        // Each (source, target) pair must be unique — no duplicates.
        // Iterate by reference (EscrowStatus is not Copy). Using
        // enumerate-skip instead of indexing avoids needless_range_loop.
        for (i, a) in LEGAL_TRANSITIONS.iter().enumerate() {
            for (j, b) in LEGAL_TRANSITIONS.iter().enumerate().skip(i + 1) {
                assert_ne!(
                    a, b,
                    "duplicate legal transition found at indices {i} and {j}"
                );
            }
        }
    }

    #[test]
    fn legal_transitions_use_only_known_statuses() {
        // Every status referenced in LEGAL_TRANSITIONS must be in ALL_STATUSES.
        for (from, to) in LEGAL_TRANSITIONS {
            assert!(
                ALL_STATUSES.contains(from),
                "LEGAL_TRANSITIONS references {:?} which is not in ALL_STATUSES",
                from
            );
            assert!(
                ALL_STATUSES.contains(to),
                "LEGAL_TRANSITIONS references {:?} which is not in ALL_STATUSES",
                to
            );
        }
    }

    #[test]
    fn cancelled_exits_only_to_reset_or_closed() {
        // A cancelled escrow never goes back to Initialized or Deactivated.
        // Its exits are a reset (→ None) or the on-chain close once the vault
        // is empty (→ Closed; the close flow PUTs Closed after close_event).
        // Collect targets as references (EscrowStatus is not Copy — avoid
        // deref-move out of the const slice).
        let cancelled_targets: Vec<&EscrowStatus> = LEGAL_TRANSITIONS
            .iter()
            .filter_map(|(from, to)| (*from == EscrowStatus::Cancelled).then_some(to))
            .collect();
        assert_eq!(
            cancelled_targets,
            vec![&EscrowStatus::None, &EscrowStatus::Closed],
            "Cancelled may only exit to None (reset) or Closed (vault closed)"
        );
    }

    #[test]
    fn arm_str_format_matches_real_source() {
        // Live injection: verify that arm_str produces text that actually
        // appears in write/update.rs. If the source format changes (e.g., someone
        // aliases the import), this catches it.
        let source = read_write_rs();
        let first = &LEGAL_TRANSITIONS[0];
        let first_arm = format!("({}, {})", arm_str(&first.0), arm_str(&first.1));
        assert!(
            source.contains(&first_arm),
            "arm_str output `{first_arm}` does not appear in write/update.rs. \
             The arm format may have changed — update arm_str to match."
        );
    }

    #[test]
    fn simulated_arm_removal_would_fail_drift_guard() {
        // Verify the set logic: if the arm is removed from the source, the
        // count drops to 0 and the guard fires.
        let source = read_write_rs();
        let first = &LEGAL_TRANSITIONS[0];
        let arm = format!("({}, {})", arm_str(&first.0), arm_str(&first.1));

        // Simulate removing the occurrence (replace the match with spaces).
        let simulated = source.replacen(&arm, &" ".repeat(arm.len()), 1);
        let count = simulated.matches(&arm).count();
        assert_eq!(
            count, 0,
            "after simulated removal, count must be 0 (would trigger the \
             drift guard)"
        );
    }
}

// ---------------------------------------------------------------------------
// Layer 3 — writer-set guard (plan 022 §7)
// ---------------------------------------------------------------------------

/// The allowlist only protects the transition if `apply_update` is the *only*
/// place that assigns `escrow_status`. Every event write ultimately persists a
/// whole `EventConfig` (`save_event_config` / the D1 `upsert_event`), so a
/// handler that loads a config, mutates the field and saves would bypass the
/// allowlist entirely while compiling and passing every test above — the
/// recurring defect shape plan 022 exists for.
///
/// Today the only assignment is in `apply_update`; the creation paths
/// (`write/create.rs`, `write/seed.rs`, `duplicate.rs`) hard-code
/// `EscrowStatus::None` in a struct literal, which cannot be a transition.
#[test]
fn apply_update_is_the_only_writer_of_escrow_status() {
    const LICENSED: &str = "src/event_store/write/update.rs";

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut offenders = Vec::new();
    walk(&root.join("src"), &mut |path, contents| {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        if rel == LICENSED {
            return;
        }
        for line in contents.lines() {
            let l = line.trim_start();
            // `==` is a comparison, not a write; the SQL `escrow_status =
            // excluded.escrow_status` has no leading dot on the left-hand side.
            if l.starts_with("//") {
                continue;
            }
            if let Some(rest) = l.split(".escrow_status =").nth(1)
                && !rest.starts_with('=')
            {
                offenders.push(format!("{rel}: {}", l.trim()));
            }
        }
    });

    assert!(
        offenders.is_empty(),
        "these sites assign `escrow_status` outside `apply_update`, so they \
         bypass the 5-transition allowlist while still persisting through \
         `save_event_config` / `upsert_event`: {offenders:?}"
    );
}

fn walk(dir: &Path, f: &mut impl FnMut(&Path, &str)) {
    for entry in std::fs::read_dir(dir)
        .expect("worker/src must be readable")
        .flatten()
    {
        let path = entry.path();
        match path.is_dir() {
            true => walk(&path, f),
            false if path.extension().is_some_and(|e| e == "rs") => {
                let contents =
                    std::fs::read_to_string(&path).expect("source file must be readable");
                f(&path, &contents);
            }
            false => {}
        }
    }
}
