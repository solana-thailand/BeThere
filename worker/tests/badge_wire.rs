//! The badge app wire formats (`crate::badge`).
//!
//! `fixtures/badge_live.json` is copied from the devrel repo
//! (`tests/badge_apps/fixtures/live.json`): the commands the badge app's own
//! tests accept. Every fixture signature must verify against our
//! `command_text`, so the server signs exactly the text the badge checks.

use axum::http::{HeaderMap, HeaderValue, Uri};
use ed25519_dalek::{Signer, SigningKey};
use event_checkin_worker::badge::db::TicketRow;
use event_checkin_worker::badge::sign::CommandSigner;
use event_checkin_worker::badge::tickets::tickets_answer;
use event_checkin_worker::badge::verify::{BadgeAuthError, precheck, request_url};
use event_checkin_worker::badge::wire::{self, Command, CommandError};

const FIXTURE: &str = include_str!("fixtures/badge_live.json");

fn fixture() -> serde_json::Value {
    serde_json::from_str(FIXTURE).expect("fixture json")
}

#[test]
fn every_fixture_command_verifies_against_our_text() {
    let f = fixture();
    let key = wire::key_from_b64(f["key"].as_str().unwrap()).expect("32-byte key");
    let cases = f["cases"].as_object().unwrap();
    assert!(cases.len() >= 7, "fixture lost its cases");
    for (name, case) in cases {
        let msg = &case["msg"];
        let cmd = Command::parse(msg["c"].as_str().unwrap(), msg["a"].as_str().unwrap())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let tag = if name == "other_event" {
            "other-event"
        } else {
            "shabu-1912"
        };
        let text = wire::command_text(
            tag,
            msg["s"].as_i64().unwrap(),
            msg["x"].as_i64().unwrap(),
            &cmd,
        );
        assert_eq!(text, case["text"].as_str().unwrap(), "{name}: text");
        assert!(
            wire::verify_ed25519(&key, text.as_bytes(), msg["g"].as_str().unwrap()),
            "{name}: signature"
        );
    }
}

#[test]
fn a_command_for_another_tag_fails_on_the_badge() {
    let f = fixture();
    let key = wire::key_from_b64(f["key"].as_str().unwrap()).unwrap();
    let msg = &f["cases"]["other_event"]["msg"];
    let cmd = Command::parse("say", "Wrong room").unwrap();
    let as_shabu = wire::command_text("shabu-1912", 6, 0, &cmd);
    assert!(!wire::verify_ed25519(
        &key,
        as_shabu.as_bytes(),
        msg["g"].as_str().unwrap()
    ));
}

#[test]
fn our_signer_round_trips_and_has_no_trailing_newline() {
    let signer = CommandSigner::from_seed_b64(&wire::to_b64(&[7u8; 32])).unwrap();
    let key = wire::key_from_b64(signer.public_b64()).unwrap();
    let m = signer.mesh_message("lunch-1912", 41, 1_800_000_600, &Command::Stop);
    assert_eq!(
        (m.s, m.x, m.c.as_str(), m.a.as_str()),
        (41, 1_800_000_600, "stop", "")
    );
    let text = wire::command_text("lunch-1912", 41, 1_800_000_600, &Command::Stop);
    assert!(text.ends_with("\nstop\n"), "stop keeps an empty last line");
    assert!(!text.ends_with("\n\n"));
    assert!(wire::verify_ed25519(&key, text.as_bytes(), &m.g));
    let json = serde_json::to_string(&m).unwrap();
    assert!(json.len() <= 200, "mesh message is {} bytes", json.len());
    assert!(CommandSigner::from_seed_b64("short").is_none());
    assert!(!format!("{signer:?}").contains(&wire::to_b64(&[7u8; 32])));
}

#[test]
fn commands_are_validated_like_the_badge() {
    use CommandError::*;
    assert_eq!(Command::parse("count", "300"), Ok(Command::Count(300)));
    assert_eq!(Command::parse("count", "86400"), Ok(Command::Count(86_400)));
    for bad in ["0", "86401", "-5", "+5", "1.5", "", "abc"] {
        assert_eq!(Command::parse("count", bad), Err(CountRange), "{bad:?}");
    }
    assert_eq!(
        Command::parse("led", "9945ff"),
        Ok(Command::Led("9945ff".into()))
    );
    for bad in ["9945F", "9945FFF", "GG45FF", "#9945F"] {
        assert_eq!(Command::parse("led", bad), Err(LedFormat), "{bad:?}");
    }
    assert!(Command::parse("say", &"x".repeat(32)).is_ok());
    for bad in [String::new(), "x".repeat(33), "สวัสดี".into(), "a\nb".into()] {
        assert_eq!(Command::parse("say", &bad), Err(SayText), "{bad:?}");
    }
    assert_eq!(Command::parse("stop", ""), Ok(Command::Stop));
    assert_eq!(Command::parse("stop", "x"), Err(StopArg));
    assert_eq!(Command::parse("reboot", ""), Err(UnknownCmd));
}

#[test]
fn pair_codes_use_the_unambiguous_alphabet() {
    let bytes: Vec<u8> = (0u8..=255).collect();
    let code = wire::pair_code_from_bytes(&bytes).unwrap();
    assert_eq!(code.len(), 9);
    assert_eq!(&code[4..5], "-");
    assert!(
        code.bytes()
            .filter(|b| *b != b'-')
            .all(|b| wire::PAIR_ALPHABET.contains(&b))
    );
    // bytes at or above 248 are skipped, not folded (no modulo bias)
    assert_eq!(wire::pair_code_from_bytes(&[250u8; 32]), None);
    assert_eq!(
        wire::normalize_pair_code(" k7q2m9xd "),
        Some("K7Q2-M9XD".into())
    );
    assert_eq!(
        wire::normalize_pair_code("K7Q2-M9XD"),
        Some("K7Q2-M9XD".into())
    );
    for bad in ["K7Q2-M9X", "K7Q2-M9XO", "K7Q2-M9X1", "../../x", ""] {
        assert_eq!(wire::normalize_pair_code(bad), None, "{bad:?}");
    }
}

#[test]
fn badge_text_is_ascii() {
    assert_eq!(wire::event_title("Shabu Lunch", "x"), "Shabu Lunch");
    assert_eq!(
        wire::event_title(
            "ชาบู Lunch",
            "solana-developer-thailand-shabu-lunch-dec-2026"
        ),
        "Solana Developer Thailand Shabu Lunch De"
    );
    assert_eq!(wire::place_text("Shabu Lab สามย่าน"), "Shabu Lab");
    assert_eq!(wire::place_text("สามย่าน"), "");
    assert_eq!(wire::ascii_text("a\tb\n  c", 40), "a b c");
}

const DEC_19_1130_BKK: i64 = 1_797_654_600_000; // 2026-12-19 04:30 UTC

#[test]
fn dates_and_times_are_bangkok() {
    assert_eq!(wire::ticket_date(DEC_19_1130_BKK), "Sat 19 Dec 2026");
    assert_eq!(
        wire::ticket_time(DEC_19_1130_BKK, DEC_19_1130_BKK + 7_200_000, false),
        "11:30-13:30"
    );
    assert_eq!(wire::ticket_time(DEC_19_1130_BKK, 0, false), "11:30");
    assert_eq!(wire::ticket_time(DEC_19_1130_BKK, 0, true), "TBA");
}

fn row(id: &str, slug: &str, pt: &str, start_ms: i64) -> TicketRow {
    TicketRow {
        attendee_id: id.into(),
        slug: slug.into(),
        name: "Shabu Lunch".into(),
        start_ms,
        end_ms: start_ms + 7_200_000,
        time_tba: false,
        place: "Shabu Lab Samyan".into(),
        participation_type: pt.into(),
        escrow_pda: String::new(),
        escrow_status: String::new(),
    }
}

#[test]
fn tickets_are_in_person_upcoming_one_per_event_at_most_four() {
    let now = DEC_19_1130_BKK - 86_400_000;
    let rows = vec![
        row("a1", "lunch", "in_person", DEC_19_1130_BKK),
        row("a2", "lunch", "in_person", DEC_19_1130_BKK), // second email, same event
        row("o1", "stream", "online", DEC_19_1130_BKK),
        row("w1", "walk", "walkin", DEC_19_1130_BKK + 1),
        row("p1", "past", "in_person", now - 86_400_000),
        row("b", "e2", "", DEC_19_1130_BKK + 2),
        row("c", "e3", "in_person", DEC_19_1130_BKK + 3),
        row("d", "e4", "in_person", DEC_19_1130_BKK + 4),
    ];
    let answer = tickets_answer(
        &rows,
        "https://bethere.example/",
        "devnet",
        now,
        Some("K".into()),
    );
    let slugs: Vec<&str> = answer.tickets.iter().map(|t| t.tag.as_str()).collect();
    assert_eq!(slugs, ["lunch", "walk", "e2", "e3"]);
    let first = &answer.tickets[0];
    assert_eq!(first.scan_url, "https://bethere.example/staff/?scan=a1");
    assert_eq!(
        (first.date.as_str(), first.time.as_str()),
        ("Sat 19 Dec 2026", "11:30-13:30")
    );
    assert!(answer.linked);
    let json = serde_json::to_string(&answer).unwrap();
    assert!(json.len() <= wire::TICKETS_MAX_BYTES);
    assert!(json.is_ascii());
}

#[test]
fn the_answer_is_cut_to_fit() {
    let big = wire::BadgeTicket {
        event: "x".repeat(40),
        date: "Sat 19 Dec 2026".into(),
        time: "11:30-13:30".into(),
        place: "y".repeat(40),
        scan_url: format!("https://h/staff/?scan={}", "z".repeat(900)),
        status: "approved".into(),
        starts: 1_797_654_600,
        ends: 1_797_661_800,
        tag: "t".into(),
        escrow: None,
        cluster: None,
    };
    let answer = wire::fit_tickets(
        wire::TicketsAnswer {
            linked: true,
            tickets: vec![big; 4],
            admin_key: None,
        },
        wire::TICKETS_MAX_BYTES,
    );
    assert_eq!(answer.tickets.len(), 2);
}

#[test]
fn the_end_rule_matches_the_sql() {
    let start = 1_000_000_000_000;
    assert!(wire::event_not_ended(start, start + 10, start + 9));
    assert!(!wire::event_not_ended(start, start + 10, start + 10));
    assert!(wire::event_not_ended(
        start,
        0,
        start + wire::DEFAULT_EVENT_LENGTH_MS - 1
    ));
    assert!(!wire::event_not_ended(
        start,
        0,
        start + wire::DEFAULT_EVENT_LENGTH_MS
    ));
}

// ── request signatures ──────────────────────────────────────────────

const NOW: i64 = 1_790_000_000_000;
const URL: &str = "https://bethere.example/api/badge/command";

fn signed_headers(key: &SigningKey, body: &[u8], app: &str, time: i64) -> HeaderMap {
    let time = time.to_string();
    let text = wire::http_signed_text(&wire::SignedRequest {
        method: "POST",
        url: URL,
        body_sha256_hex: &wire::sha256_hex(body),
        app,
        badge_id: "e7K2Q9M",
        badge_user: "2f1c-user",
        time_ms: &time,
        request_id: "4c1f0e9a7b2d6e83",
    });
    let sig = wire::to_b64(&key.sign(text.as_bytes()).to_bytes());
    let mut h = HeaderMap::new();
    for (k, v) in [
        ("x-badge-app", app),
        ("x-badge-id", "e7K2Q9M"),
        ("x-badge-user", "2f1c-user"),
        ("x-badge-time", time.as_str()),
        ("x-badge-request", "4c1f0e9a7b2d6e83"),
        ("x-badge-key", "9d2b7e41c0a8f356"),
        ("x-badge-signature", sig.as_str()),
    ] {
        h.insert(k, HeaderValue::from_str(v).unwrap());
    }
    h
}

fn check(h: &HeaderMap, body: &[u8], url: &str, key: &SigningKey) -> Result<(), BadgeAuthError> {
    let (text, key_id, caller) = precheck(h, "POST", url, body, NOW)?;
    assert_eq!(key_id, "9d2b7e41c0a8f356");
    assert_eq!(caller.badge_id, "e7K2Q9M", "emulator ids are accepted");
    let sig = h.get("x-badge-signature").unwrap().to_str().unwrap();
    match wire::verify_ed25519(key.verifying_key().as_bytes(), text.as_bytes(), sig) {
        true => Ok(()),
        false => Err(BadgeAuthError::BadSignature),
    }
}

#[test]
fn the_signed_request_text_is_nine_lines() {
    let text = wire::http_signed_text(&wire::SignedRequest {
        method: "GET",
        url: "u",
        body_sha256_hex: &wire::sha256_hex(b""),
        app: "bethere",
        badge_id: "b",
        badge_user: "",
        time_ms: "1",
        request_id: "r",
    });
    assert_eq!(text.split('\n').count(), 9);
    assert!(!text.ends_with('\n'));
    assert!(text.contains("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"));
}

#[test]
fn a_good_request_passes_and_each_tamper_fails() {
    let key = SigningKey::from_bytes(&[9u8; 32]);
    let body = br#"{"event":"lunch","cmd":"stop","arg":""}"#;
    let h = signed_headers(&key, body, "bethere", NOW);
    assert_eq!(check(&h, body, URL, &key), Ok(()));
    // body, URL, or any signed header changed
    assert_eq!(
        check(&h, br#"{"event":"other"}"#, URL, &key),
        Err(BadgeAuthError::BadSignature)
    );
    assert_eq!(
        check(&h, body, "https://evil.example/api/badge/command", &key),
        Err(BadgeAuthError::BadSignature)
    );
    let mut other_badge = h.clone();
    other_badge.insert("x-badge-id", HeaderValue::from_static("e0THER1"));
    assert!(precheck(&other_badge, "POST", URL, body, NOW).is_ok());
    let (text, _, _) = precheck(&other_badge, "POST", URL, body, NOW).unwrap();
    let sig = h.get("x-badge-signature").unwrap().to_str().unwrap();
    assert!(!wire::verify_ed25519(
        key.verifying_key().as_bytes(),
        text.as_bytes(),
        sig
    ));
    // wrong app, stale clock, missing header, junk id
    let other_app = signed_headers(&key, body, "snake", NOW);
    assert_eq!(
        check(&other_app, body, URL, &key),
        Err(BadgeAuthError::WrongApp)
    );
    let stale = signed_headers(&key, body, "bethere", NOW - 60_000);
    assert_eq!(check(&stale, body, URL, &key), Err(BadgeAuthError::Stale));
    let mut missing = h.clone();
    missing.remove("x-badge-signature");
    assert_eq!(
        check(&missing, body, URL, &key),
        Err(BadgeAuthError::MissingHeaders)
    );
    let mut junk = h.clone();
    junk.insert("x-badge-id", HeaderValue::from_static("../x"));
    assert_eq!(
        check(&junk, body, URL, &key),
        Err(BadgeAuthError::MissingHeaders)
    );
}

#[test]
fn the_url_is_the_one_sent() {
    let absolute: Uri = "https://bethere.example/api/badge/tickets?x=1"
        .parse()
        .unwrap();
    assert_eq!(
        request_url(&absolute, "https://other"),
        "https://bethere.example/api/badge/tickets?x=1"
    );
    let relative: Uri = "/api/badge/tickets".parse().unwrap();
    assert_eq!(
        request_url(&relative, "https://bethere.example/"),
        "https://bethere.example/api/badge/tickets"
    );
}

#[test]
fn errors_carry_no_scheme_text() {
    for e in [
        BadgeAuthError::MissingHeaders,
        BadgeAuthError::WrongApp,
        BadgeAuthError::Stale,
        BadgeAuthError::UnknownKey,
        BadgeAuthError::BadSignature,
        BadgeAuthError::Replay,
        BadgeAuthError::Backend("x".into()),
    ] {
        assert!(!e.message().contains("://"));
    }
}

#[test]
fn tags_are_short_stable_and_distinct() {
    assert_eq!(wire::event_tag("shabu-1912"), "shabu-1912");
    let long = wire::event_tag("solana-developer-thailand-shabu-lunch-dec-2026");
    assert!(long.len() <= wire::TAG_MAX, "{long}");
    assert!(long.starts_with("solana-"), "{long}");
    assert_eq!(
        long,
        wire::event_tag("solana-developer-thailand-shabu-lunch-dec-2026")
    );
    assert_ne!(
        long,
        wire::event_tag("solana-developer-thailand-shabu-lunch-jan-2027")
    );
    assert!(wire::event_tag("ชาบู").starts_with("ev-"));
    for slug in ["a", "road-to-mainnet-5-bangkok-copy-2", "x_y"] {
        let tag = wire::event_tag(slug);
        assert!(
            tag.len() <= wire::TAG_MAX && tag.is_ascii(),
            "{slug} -> {tag}"
        );
    }
}

#[test]
fn a_ticket_carries_its_window_and_escrow() {
    let now = DEC_19_1130_BKK - 86_400_000;
    let mut onchain = row("a1", "shabu-1912", "in_person", DEC_19_1130_BKK);
    onchain.escrow_pda = "Hv33PKkcRtbANTcM5ttMsBb2cNntGjhNK2WvCFPUVq2v".into();
    onchain.escrow_status = "initialized".into();
    let mut pending = row("a2", "later", "in_person", DEC_19_1130_BKK + 1000);
    pending.escrow_pda = "NotYetOnChain".into();
    pending.escrow_status = "pending".into();
    let mut no_end = row("a3", "open", "in_person", DEC_19_1130_BKK + 2000);
    no_end.end_ms = 0;
    let answer = tickets_answer(
        &[onchain, pending, no_end],
        "https://h",
        "devnet",
        now,
        None,
    );
    let [a, b, c] = &answer.tickets[..] else {
        panic!("three tickets")
    };
    assert_eq!((a.starts, a.ends), (1_797_654_600, 1_797_661_800));
    assert_eq!(
        a.escrow.as_deref(),
        Some("Hv33PKkcRtbANTcM5ttMsBb2cNntGjhNK2WvCFPUVq2v")
    );
    assert_eq!(a.cluster.as_deref(), Some("devnet"));
    assert_eq!((b.escrow.as_deref(), b.cluster.as_deref()), (None, None));
    assert_eq!(c.ends - c.starts, wire::DEFAULT_EVENT_LENGTH_MS / 1000);
    let json = serde_json::to_string(&answer).unwrap();
    assert!(
        json.contains(r#""escrow":null,"cluster":null"#),
        "null, not missing"
    );
}
