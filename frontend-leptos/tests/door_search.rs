//! Door name search: when the manual box holds a name, and which roster rows
//! it finds.

use event_checkin_frontend::api::AttendeeListItem;
use event_checkin_frontend::pages::door_search::{
    DepositNote, MAX_MATCHES, is_name_query, search_roster,
};

fn row(name: &str, email: &str) -> AttendeeListItem {
    AttendeeListItem {
        api_id: format!("id-{email}"),
        name: name.into(),
        email: email.into(),
        participation_type: "In-Person".into(),
        ..Default::default()
    }
}

#[test]
fn ids_and_urls_are_not_names() {
    for id in [
        "gst-abc123",
        "01a20000-0000-7000-8000-000000000101",
        "https://bethere.example/staff/?scan=gst-1",
        "a",
        " ",
    ] {
        assert!(!is_name_query(id), "{id}");
    }
}

#[test]
fn words_thai_and_spaces_are_names() {
    for name in ["somchai", "Somchai Jaidee", "สมชาย", "วัลลภ ทองแดง", "Pat 2"]
    {
        assert!(is_name_query(name), "{name}");
    }
}

#[test]
fn every_word_must_match_name_or_email() {
    let roster = [
        row("Somchai Jaidee", "sj@example.com"),
        row("Somchai Rakdee", "sr@example.com"),
        row("วัลลภ ทองแดง", "tent@example.com"),
    ];
    let names = |q: &str| -> Vec<String> {
        search_roster(q, &roster)
            .into_iter()
            .map(|m| m.name)
            .collect()
    };
    assert_eq!(names("SOMCHAI"), ["Somchai Jaidee", "Somchai Rakdee"]);
    assert_eq!(names("somchai  rak"), ["Somchai Rakdee"]);
    assert_eq!(names("วัลลภ"), ["วัลลภ ทองแดง"]);
    // The nickname is not on file, but the email they give at the door is.
    assert_eq!(names("tent@"), ["วัลลภ ทองแดง"]);
    assert!(names("nobody").is_empty());
    assert!(names("s").is_empty(), "one letter matches half the room");
}

#[test]
fn people_still_outside_come_first_and_the_deposit_is_stated() {
    let mut inside = row("Ann A", "a@x.io");
    inside.checked_in_at = Some("2026-12-13T07:00:00Z".into());
    let mut paid = row("Ann C", "c@x.io");
    paid.thb_source = Some("cash".into());
    paid.thb_verified = true;
    let mut slip = row("Ann D", "d@x.io");
    slip.thb_source = Some("cash".into());
    let mut walk_in = row("Ann E", "e@x.io");
    walk_in.participation_type = "walkin".into();
    let mut online = row("Ann Online", "o@x.io");
    online.participation_type = "Online".into();
    let roster = [inside, row("Ann B", "b@x.io"), paid, slip, walk_in, online];

    let found = search_roster("ann", &roster);
    let got: Vec<(&str, bool, DepositNote)> = found
        .iter()
        .map(|m| (m.name.as_str(), m.checked_in, m.deposit))
        .collect();
    assert_eq!(
        got,
        [
            ("Ann B", false, DepositNote::Nothing),
            ("Ann C", false, DepositNote::Settled),
            ("Ann D", false, DepositNote::SlipUnchecked),
            ("Ann E", false, DepositNote::WalkIn),
            ("Ann A", true, DepositNote::Nothing),
        ]
    );
}

#[test]
fn a_common_name_is_capped() {
    let roster: Vec<AttendeeListItem> = (0..20)
        .map(|n| row(&format!("Nok {n:02}"), &format!("n{n}@x.io")))
        .collect();
    assert_eq!(search_roster("nok", &roster).len(), MAX_MATCHES);
}
