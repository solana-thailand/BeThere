//! Close-out section: who still needs a decision after the event, and which
//! lines of a pasted sign-in sheet become walk-ins.

use event_checkin_domain::validation::is_plausible_email;
use event_checkin_frontend::api::AttendeeListItem;
use event_checkin_frontend::pages::close_out::logic::{
    Money, SkipReason, Task, WalkinLine, drafts, money_of, parse_walkins, summarize, task_of,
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

fn came(mut a: AttendeeListItem) -> AttendeeListItem {
    a.checked_in_at = Some("2026-12-13T07:00:00Z".into());
    a
}

fn cash(mut a: AttendeeListItem, verified: bool) -> AttendeeListItem {
    a.thb_source = Some("cash".into());
    a.thb_verified = verified;
    a
}

#[test]
fn settled_money_is_never_a_task() {
    let mut comp = row("Comp", "c@x.io");
    comp.thb_source = Some("comp".into());
    comp.thb_verified = true;
    let mut credit = row("Credit", "k@x.io");
    credit.thb_source = Some("credit".into());
    credit.thb_verified = true;
    let mut refunded = cash(row("Back", "b@x.io"), true);
    refunded.thb_refunded = true;

    assert_eq!(money_of(&comp), Money::Comp);
    assert_eq!(money_of(&credit), Money::Credit);
    assert_eq!(money_of(&refunded), Money::Refunded);
    for a in [comp, credit, refunded] {
        assert_eq!(task_of(&a), None);
        assert_eq!(task_of(&came(a)), None);
    }
}

#[test]
fn a_zero_usdc_amount_is_not_a_deposit() {
    let mut a = row("Zero", "z@x.io");
    a.deposit_amount = Some("0".into());
    assert_eq!(money_of(&a), Money::Nothing);
}

#[test]
fn each_money_state_maps_to_one_task() {
    let held = cash(row("Held", "h@x.io"), true);
    let slip = cash(row("Slip", "s@x.io"), false);
    assert_eq!(task_of(&held), Some(Task::NoShowDecide));
    assert_eq!(task_of(&slip), Some(Task::NoShowCheckSlip));
    assert_eq!(task_of(&came(held)), Some(Task::CameRefund));
    assert_eq!(task_of(&came(slip)), Some(Task::CameCheckSlip));

    let mut usdc = row("Usdc", "u@x.io");
    usdc.deposit_verified = Some("true".into());
    assert_eq!(task_of(&usdc), Some(Task::NoShowDecide));
}

#[test]
fn summary_counts_the_on_site_roster_only() {
    let mut online = cash(row("Online", "o@x.io"), true);
    online.participation_type = "Online".into();
    let mut walk_in = came(row("Walk", "w@x.io"));
    walk_in.participation_type = "walkin".into();
    let roster = vec![
        online,
        walk_in,
        cash(row("Sick", "sick@x.io"), true),
        came(cash(row("Here", "here@x.io"), true)),
        came(row("Free", "free@x.io")),
        row("Ghost", "ghost@x.io"),
    ];
    let s = summarize(&roster);
    assert_eq!((s.expected, s.came, s.walk_ins, s.no_show), (5, 3, 1, 2));
    assert_eq!(s.no_show_decide.len(), 1);
    assert_eq!(s.no_show_decide[0].name, "Sick");
    assert_eq!(s.came_refund[0].name, "Here");
    // The walk-in came without a deposit too, but that is what a walk-in is.
    assert_eq!(s.came_no_deposit.len(), 1);
    assert_eq!(s.came_no_deposit[0].name, "Free");
    assert_eq!(s.open_tasks(), 2);
}

#[test]
fn pasted_lines_split_into_name_and_email() {
    let lines = parse_walkins(
        "1. Somchai Jaidee, Somchai@Example.com\n2) Suda Rakdee\tsuda@example.com\n\nNop Dee <nop@example.com>\n",
        &[],
    );
    let d = drafts(&lines);
    assert_eq!(d.len(), 3);
    assert_eq!(
        (d[0].name.as_str(), d[0].email.as_str()),
        ("Somchai Jaidee", "somchai@example.com")
    );
    assert_eq!(
        (d[1].name.as_str(), d[1].email.as_str()),
        ("Suda Rakdee", "suda@example.com")
    );
    assert_eq!(
        (d[2].name.as_str(), d[2].email.as_str()),
        ("Nop Dee", "nop@example.com")
    );
    assert!(d.iter().all(|x| !x.placeholder));
}

#[test]
fn a_line_without_email_gets_a_unique_undeliverable_placeholder() {
    // Two Thai names: neither keeps any ASCII, so each slug is a hash.
    let lines = parse_walkins(
        "Pat Lee\nสมชาย ใจดี\nสุดา รักดี",
        &[row("Other", "noemail-pat-lee@walkin.invalid")],
    );
    let d = drafts(&lines);
    assert_eq!(d.len(), 3);
    assert_eq!(d[0].email, "noemail-pat-lee-2@walkin.invalid");
    assert_ne!(d[1].email, d[2].email);
    for x in &d {
        assert!(x.placeholder);
        assert!(x.email.is_ascii(), "{}", x.email);
        assert!(x.email.ends_with("@walkin.invalid"));
        // The worker refuses a walk-in whose email fails this check.
        assert!(is_plausible_email(&x.email), "{}", x.email);
    }
}

#[test]
fn someone_already_on_the_roster_is_skipped_not_doubled() {
    let roster = [row("Pol  Creator", "old@example.com")];
    let lines = parse_walkins(
        "pol creator, new@example.com\nNew Person, OLD@example.com\nNew Person\nnew person\nonly@example.com",
        &roster,
    );
    let reasons: Vec<Option<SkipReason>> = lines
        .iter()
        .map(|l| match l {
            WalkinLine::Add(_) => None,
            WalkinLine::Skip { reason, .. } => Some(*reason),
        })
        .collect();
    assert_eq!(
        reasons,
        vec![
            // The same person under a new email: the duplicate to avoid.
            Some(SkipReason::NameOnRoster),
            Some(SkipReason::EmailOnRoster),
            None,
            Some(SkipReason::RepeatedInPaste),
            Some(SkipReason::NoName),
        ]
    );
}
