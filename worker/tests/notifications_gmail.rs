//! Notifications over the free Gmail path: the transport switch, how Gmail's
//! outcomes map onto the outbox's retry rules, the two narrowing switches, and
//! a service mail without list-unsubscribe headers.

use event_checkin_worker::mail::gmail::SendError;
use event_checkin_worker::mail::message::{Mail, rfc5322};
use event_checkin_worker::notifications::filter::SendFilter;
use event_checkin_worker::notifications::transport::{TransportKind, gmail_code};

#[test]
fn only_the_word_gmail_selects_gmail() {
    assert_eq!(TransportKind::parse(Some("gmail")), TransportKind::Gmail);
    assert_eq!(TransportKind::parse(Some(" gmail ")), TransportKind::Gmail);
    for other in [None, Some(""), Some("cloudflare"), Some("Gmail2")] {
        assert_eq!(TransportKind::parse(other), TransportKind::Cloudflare);
    }
}

#[test]
fn gmail_outcomes_follow_the_outbox_retry_rules() {
    // Quota or token trouble: retried later (policy::failure_state → pending).
    assert_eq!(gmail_code(SendError::Refused(429)), "E_RATE_LIMIT_EXCEEDED");
    assert_eq!(gmail_code(SendError::Refused(403)), "E_RATE_LIMIT_EXCEEDED");
    // A refusal of this mail: final.
    assert_eq!(gmail_code(SendError::Refused(400)), "E_VALIDATION_ERROR");
    // May have gone: never replayed.
    assert_eq!(
        gmail_code(SendError::Ambiguous("status 502".into())),
        "UNKNOWN"
    );
}

#[test]
fn an_empty_filter_sends_everything() {
    let f = SendFilter::parse(None, Some(" , "));
    assert_eq!(f, SendFilter::default());
    assert!(f.allows_kind("survey"));
    assert!(f.allows_recipient("anyone@example.com"));
}

#[test]
fn kinds_and_recipients_narrow_independently() {
    let f = SendFilter::parse(
        Some("deposit_rejected, reminder"),
        Some("Tester@Example.com ,second@example.com"),
    );
    assert!(f.allows_kind("reminder"));
    assert!(f.allows_kind("deposit_rejected"));
    assert!(!f.allows_kind("registration"));
    assert!(!f.allows_kind("survey"));
    assert!(f.allows_recipient("tester@example.com"));
    assert!(f.allows_recipient(" SECOND@example.com"));
    assert!(!f.allows_recipient("tester@example.com.evil"));
    assert!(!f.allows_recipient("someone@example.com"));
}

#[test]
fn a_service_mail_has_no_list_unsubscribe_headers() {
    let mail = Mail {
        from_name: "BeThere",
        from_email: "bethere.sol@gmail.com",
        to: "a@example.com",
        subject: "สลิปของคุณต้องแก้ไข",
        text: "What to fix: …",
        html: None,
        unsubscribe_url: None,
    };
    let raw = rfc5322(&mail).expect("valid");
    assert!(!raw.contains("List-Unsubscribe"));
    assert!(raw.contains("Subject: =?UTF-8?B?"));
    // A line break in the address still drops the mail.
    let bad = Mail {
        to: "a@example.com\r\nBcc: b@example.com",
        ..mail
    };
    assert!(rfc5322(&bad).is_none());
}

/// The queue only drains if the cron calls it. It once did not: rows piled
/// up for months with nothing to send them.
#[test]
fn the_hourly_tick_drains_the_notification_queue() {
    let root = env!("CARGO_MANIFEST_DIR");
    let lib = std::fs::read_to_string(format!("{root}/src/lib.rs")).unwrap();
    let announce = lib.find("ScheduledJob::Announce").expect("hourly branch");
    let dispatch = lib
        .find("notifications::dispatch(&env)")
        .expect("dispatch call");
    let end_of_branch = announce + lib[announce..].find("return;").expect("branch end");
    assert!(announce < dispatch && dispatch < end_of_branch);
}

/// With an HTML body the mail is `multipart/alternative`: text first (the
/// fallback), HTML second (preferred), each base64 and decoding back to
/// exactly what was given. Without one it stays a single text/plain part.
#[test]
fn an_html_mail_is_multipart_alternative_and_round_trips() {
    use base64::Engine;
    use event_checkin_worker::mail::message::BOUNDARY;
    let html = "<p>สวัสดี &amp; hello</p>";
    let mail = Mail {
        from_name: "BeThere",
        from_email: "bethere.sol@gmail.com",
        to: "a@example.com",
        subject: "Your seat is confirmed",
        text: "Hi,\nยืนยันที่นั่งแล้ว",
        html: Some(html),
        unsubscribe_url: None,
    };
    let raw = rfc5322(&mail).expect("valid");
    assert!(raw.contains(&format!(
        "Content-Type: multipart/alternative; boundary=\"{BOUNDARY}\""
    )));
    assert!(raw.ends_with(&format!("--{BOUNDARY}--")));
    let parts: Vec<&str> = raw.split(&format!("--{BOUNDARY}")).collect();
    // preamble, text, html, closing "--"
    assert_eq!(parts.len(), 4, "{raw}");
    let decode = |part: &str| {
        let (_, body) = part.split_once("\r\n\r\n").expect("part headers");
        let b64: String = body.split_whitespace().collect();
        String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(b64)
                .unwrap(),
        )
        .unwrap()
    };
    assert!(parts[1].contains("Content-Type: text/plain; charset=UTF-8"));
    assert_eq!(decode(parts[1]), "Hi,\r\nยืนยันที่นั่งแล้ว");
    assert!(parts[2].contains("Content-Type: text/html; charset=UTF-8"));
    assert_eq!(decode(parts[2]), html);

    let plain = rfc5322(&Mail { html: None, ..mail }).expect("valid");
    assert!(plain.contains("Content-Type: text/plain; charset=UTF-8"));
    assert!(!plain.contains("multipart"));
}
