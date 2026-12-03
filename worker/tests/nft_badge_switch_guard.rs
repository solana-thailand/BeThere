//! The per-event NFT badge switch (migration 0068) holds on every path.
//!
//! An event run by an outside organization can turn the badge off. Then the
//! Worker must refuse to mint on both mint paths (pre-registered and walk-in),
//! the claim lookup must report no badge, the switch must persist through the
//! D1 mirror (KV misses read D1), and the ticket payload must carry it so the
//! page hides the claim card. The USDC refund (`/api/escrow/refund`) is a
//! separate flow and must not start depending on the switch.
//!
//! Source guards: these paths run against D1, KV and Crossmint, which the
//! native test target has none of.

use std::{fs, path::Path};

fn source(rel: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    let body = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{rel} is unreadable: {e} — was the module moved?"));
    // Drop `//` comments so prose naming a call is not read as the call.
    body.lines()
        .map(|line| match line.find("//") {
            Some(idx) => &line[..idx],
            None => line,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn position(code: &str, needle: &str, file: &str) -> usize {
    code.find(needle)
        .unwrap_or_else(|| panic!("{file} no longer contains `{needle}`"))
}

const GATE: &str = "ensure_badge_enabled(";

#[test]
fn the_gate_refuses_when_the_switch_is_off() {
    let code = source("src/claim/mint/helpers.rs");
    let start = position(&code, "fn ensure_badge_enabled(", "helpers.rs");
    let body = &code[start..];
    let body = &body[..body.find("\n}\n").expect("end of ensure_badge_enabled")];
    assert!(
        body.contains("if event.nft_badge_enabled") && body.contains("return Ok(())"),
        "ensure_badge_enabled must pass only when event.nft_badge_enabled is set"
    );
    assert!(
        body.contains("Err(AppError::Validation("),
        "ensure_badge_enabled must refuse with a validation error when the badge is off"
    );
}

#[test]
fn both_mint_paths_check_the_switch_before_the_lock_and_the_mint() {
    for file in ["src/claim/mint/execute.rs", "src/claim/mint/walkin.rs"] {
        let code = source(file);
        let gate = position(&code, GATE, file);
        let lock = position(&code, "acquire_claim_lock(", file);
        let mint = position(&code, "mint_with_journal(", file);
        assert!(
            gate < lock && gate < mint,
            "{file}: the badge switch must be checked before the claim lock and \
             the mint, or an event with badges off still mints into the shared collection"
        );
    }
}

/// The online virtual check-in is not a mint: it must still happen with the
/// badge off, so the gate sits after it.
#[test]
fn the_virtual_check_in_still_runs_before_the_gate() {
    let file = "src/claim/mint/execute.rs";
    let code = source(file);
    let check_in = position(&code, "commit_virtual_check_in(", file);
    let gate = position(&code, GATE, file);
    assert!(
        check_in < gate,
        "{file}: the badge switch moved above the online virtual check-in"
    );
}

#[test]
fn the_claim_lookup_reports_no_badge_when_the_switch_is_off() {
    let file = "src/claim/mint/lookup.rs";
    let code = source(file);
    let assignments: Vec<&str> = code
        .split("let nft_available =")
        .skip(1)
        .map(|rest| &rest[..rest.find(';').expect("end of nft_available")])
        .collect();
    assert_eq!(
        assignments.len(),
        2,
        "{file}: expected the walk-in and the pre-registered nft_available"
    );
    for expr in assignments {
        assert!(
            expr.contains("event.nft_badge_enabled"),
            "{file}: nft_available = {expr} ignores the event's badge switch"
        );
    }
}

#[test]
fn the_switch_persists_through_the_d1_mirror() {
    let write = source("src/db/events/write.rs");
    assert!(
        write.contains("nft_badge_enabled = excluded.nft_badge_enabled"),
        "write.rs: the upsert's UPDATE SET does not carry nft_badge_enabled"
    );
    assert!(
        write.contains("nft_badge_enabled = config.nft_badge_enabled as i32"),
        "write.rs: the upsert does not bind nft_badge_enabled from the config"
    );
    let row = source("src/db/events/row.rs");
    assert!(
        row.contains("nft_badge_enabled: self.nft_badge_enabled.unwrap_or(1) != 0"),
        "row.rs: a D1 row must map nft_badge_enabled, NULL meaning on"
    );
    let migration = source("migrations/0068_event_nft_badge_enabled.sql");
    assert!(
        migration
            .contains("ALTER TABLE events ADD COLUMN nft_badge_enabled INTEGER NOT NULL DEFAULT 1"),
        "migration 0068 must add the column defaulting to on"
    );
}

#[test]
fn every_writer_of_the_event_carries_the_switch() {
    for (file, needle) in [
        (
            "src/event_store/write/create.rs",
            "nft_badge_enabled: req.nft_badge_enabled",
        ),
        (
            "src/event_store/write/update.rs",
            "config.nft_badge_enabled = v",
        ),
        (
            "src/handlers/events/duplicate.rs",
            "nft_badge_enabled: source.nft_badge_enabled",
        ),
    ] {
        assert!(
            source(file).contains(needle),
            "{file} lost `{needle}`: a create, update or duplicate would drop the switch"
        );
    }
}

#[test]
fn the_ticket_payload_carries_the_switch() {
    let file = "src/handlers/attendee/read.rs";
    assert!(
        source(file).contains("\"nft_badge_enabled\": event.nft_badge_enabled"),
        "{file}: the ticket page cannot hide the claim card without the switch"
    );
}

#[test]
fn the_usdc_refund_does_not_depend_on_the_badge() {
    let file = "src/handlers/deposit/escrow/handlers.rs";
    assert!(
        !source(file).contains("nft_badge_enabled"),
        "{file}: the USDC refund must keep working when the event issues no badge"
    );
}

#[test]
fn the_public_event_payload_carries_the_switch() {
    let handler = source("src/handlers/public_event.rs");
    assert!(
        handler.contains("response[\"nft_badge_enabled\"] = json!(config.nft_badge_enabled)"),
        "the single-event payload must expose nft_badge_enabled to the event page"
    );
}

#[test]
fn the_event_page_never_shows_the_badge_image_when_badges_are_off() {
    let types = source("../frontend-leptos/src/pages/public_event/types.rs");
    let start = position(&types, "fn badge_image_url(", "public_event/types.rs");
    assert!(
        types[start..].contains("false => \"\""),
        "badge_image_url must return an empty string when the badge is off"
    );
    for page in ["page.rs", "ended.rs"] {
        let code = source(&format!("../frontend-leptos/src/pages/public_event/{page}"));
        assert!(
            !code.contains("data.nft_image_url"),
            "public_event/{page} must read the image through badge_image_url(), \
             or a badge-off event shows the badge as its cover and share image"
        );
        assert!(
            code.contains("data.badge_image_url()"),
            "public_event/{page} no longer reads badge_image_url()"
        );
    }
}
