//! Pure close-out decisions over the roster the admin page already holds.
//!
//! After an event the organizer has four jobs: return or keep the deposits of
//! people who did not come, check slips nobody looked at, refund the people
//! who came, and add the people who signed the paper sheet but are not in the
//! system. The roster has every fact needed; this module sorts it.

use std::collections::HashSet;

use event_checkin_domain::slug::Slug;
use event_checkin_domain::validation::is_plausible_email;

use crate::api::{AttendeeListItem, CheckInStatus};
use crate::utils;

/// Domain of the made-up address a walk-in without an email gets. `.invalid`
/// is reserved (RFC 2606): mail to it can never be delivered to anyone.
pub const PLACEHOLDER_DOMAIN: &str = "walkin.invalid";

/// Where a row's deposit stands, settled states first (the same order as the
/// roster badge, `admin::types::deposit_badge_for`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Money {
    /// No deposit row and nothing verified.
    Nothing,
    /// A slip is in and nobody has checked it.
    Unchecked,
    /// Verified money the organizer is still holding.
    Held,
    /// Paid with rolling credit; it returns by itself.
    Credit,
    /// Waived by staff. Nothing is owed either way.
    Comp,
    /// Already paid back.
    Refunded,
}

pub fn money_of(a: &AttendeeListItem) -> Money {
    let thb = a.thb_source.as_deref();
    let usdc_amount = a
        .deposit_amount
        .as_deref()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .is_some_and(|v| v > 0.0);
    match () {
        _ if a.refund_status.is_some() || a.thb_refunded => Money::Refunded,
        _ if thb == Some("comp") => Money::Comp,
        _ if thb == Some("credit") || a.used_credit => Money::Credit,
        _ if a.thb_verified || a.deposit_verified.as_deref() == Some("true") => Money::Held,
        _ if thb.is_some() || usdc_amount => Money::Unchecked,
        _ => Money::Nothing,
    }
}

pub fn came(a: &AttendeeListItem) -> bool {
    a.checked_in_at.is_some() || a.approval_status == CheckInStatus::CheckedIn
}

/// The one thing to do about a row, or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Task {
    /// Did not come, verified deposit held: refund it or keep it as credit.
    NoShowDecide,
    /// Did not come, slip never checked: check it, then decide.
    NoShowCheckSlip,
    /// Came, slip never checked: check it so the refund can go out.
    CameCheckSlip,
    /// Came, verified deposit held: refund it.
    CameRefund,
}

pub fn task_of(a: &AttendeeListItem) -> Option<Task> {
    match (came(a), money_of(a)) {
        (false, Money::Held) => Some(Task::NoShowDecide),
        (false, Money::Unchecked) => Some(Task::NoShowCheckSlip),
        (true, Money::Unchecked) => Some(Task::CameCheckSlip),
        (true, Money::Held) => Some(Task::CameRefund),
        (_, Money::Nothing | Money::Credit | Money::Comp | Money::Refunded) => None,
    }
}

/// A roster row reduced to what a close-out list shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub api_id: String,
    pub name: String,
    pub email: String,
}

impl Person {
    fn of(a: &AttendeeListItem) -> Person {
        Person {
            api_id: a.api_id.clone(),
            name: a.name.clone(),
            email: a.email.clone(),
        }
    }
}

/// The close-out picture of one event's on-site roster.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// On-site rows: registered in-person plus walk-ins.
    pub expected: usize,
    pub came: usize,
    pub walk_ins: usize,
    pub no_show: usize,
    pub no_show_decide: Vec<Person>,
    pub no_show_check_slip: Vec<Person>,
    pub came_check_slip: Vec<Person>,
    pub came_refund: Vec<Person>,
    /// Came on a deposit-free path and is not a walk-in. Nothing is owed;
    /// listed so the organizer can see who was let in without one.
    pub came_no_deposit: Vec<Person>,
    /// Rows the worker flagged as possibly the same person as another row.
    pub duplicates: Vec<Person>,
}

impl Summary {
    pub fn open_tasks(&self) -> usize {
        self.no_show_decide.len()
            + self.no_show_check_slip.len()
            + self.came_check_slip.len()
            + self.came_refund.len()
    }
}

pub fn summarize(roster: &[AttendeeListItem]) -> Summary {
    let mut s = Summary::default();
    for a in roster
        .iter()
        .filter(|a| utils::is_on_site_roster(&a.participation_type))
    {
        let walk_in = utils::is_walkin(&a.participation_type);
        let here = came(a);
        s.expected += 1;
        s.came += usize::from(here);
        s.no_show += usize::from(!here);
        s.walk_ins += usize::from(walk_in);
        match task_of(a) {
            Some(Task::NoShowDecide) => s.no_show_decide.push(Person::of(a)),
            Some(Task::NoShowCheckSlip) => s.no_show_check_slip.push(Person::of(a)),
            Some(Task::CameCheckSlip) => s.came_check_slip.push(Person::of(a)),
            Some(Task::CameRefund) => s.came_refund.push(Person::of(a)),
            None => {}
        }
        if here && !walk_in && money_of(a) == Money::Nothing {
            s.came_no_deposit.push(Person::of(a));
        }
        if !a.possible_duplicates.is_empty() {
            s.duplicates.push(Person::of(a));
        }
    }
    s
}

// ---------------------------------------------------------------------------
// Walk-ins pasted from the paper sheet
// ---------------------------------------------------------------------------

/// One walk-in ready to be registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkinDraft {
    pub name: String,
    pub email: String,
    /// The email was made up because the line had none.
    pub placeholder: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// The line has an email and nothing that reads as a name.
    NoName,
    /// That email is already on the roster.
    EmailOnRoster,
    /// That name is already on the roster, whatever email the line gives: a
    /// second row under a new email is the commonest duplicate.
    NameOnRoster,
    /// The same person appears earlier in the paste.
    RepeatedInPaste,
}

impl SkipReason {
    pub fn label(self) -> &'static str {
        match self {
            SkipReason::NoName => "no name on the line",
            SkipReason::EmailOnRoster => "email already on the roster",
            SkipReason::NameOnRoster => "name already on the roster",
            SkipReason::RepeatedInPaste => "repeated in the list",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalkinLine {
    Add(WalkinDraft),
    Skip { line: String, reason: SkipReason },
}

/// Lowercased, with runs of whitespace collapsed: how two names are compared.
pub fn name_key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Drop a leading list number such as `12.`, `12)` or `12 `.
fn strip_list_number(line: &str) -> &str {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return line;
    }
    let rest = &line[digits..];
    let after = rest.trim_start_matches(['.', ')', ':']);
    match after.len() < rest.len() || after.starts_with(char::is_whitespace) {
        true => after.trim_start(),
        false => line,
    }
}

/// Split one line into a name and, when one is present, an email. Fields may
/// be separated by commas, tabs or semicolons, or the email may simply be the
/// last word (`Somchai Jaidee somchai@example.com`, `Somchai <s@example.com>`).
fn split_line(line: &str) -> (String, Option<String>) {
    let mut email = None;
    let mut name_words = Vec::new();
    for word in line.split([',', '\t', ';']).flat_map(str::split_whitespace) {
        let bare = word.trim_matches(['<', '>', '(', ')']);
        match email.is_none() && is_plausible_email(bare) {
            true => email = Some(bare.to_lowercase()),
            false => name_words.push(word),
        }
    }
    (name_words.join(" "), email)
}

/// A unique `noemail-<slug>@walkin.invalid` for a walk-in with no email.
/// A Thai name has no ASCII to keep, so its slug is a short hash.
fn placeholder_email(name: &str, taken: &HashSet<String>) -> String {
    let slug = Slug::from_text(name).or_prefixed("guest");
    let first = format!("noemail-{slug}@{PLACEHOLDER_DOMAIN}");
    if !taken.contains(&first) {
        return first;
    }
    (2u32..)
        .map(|n| format!("noemail-{slug}-{n}@{PLACEHOLDER_DOMAIN}"))
        .find(|candidate| !taken.contains(candidate))
        .unwrap_or(first)
}

/// Turn a pasted list into walk-ins, one line per person.
///
/// A line that names someone already on the roster is skipped, not added:
/// the usual reason a name is "missing" is that the person registered under
/// another spelling or email, and a second row for them is the duplicate the
/// organizer then has to clean up by hand.
pub fn parse_walkins(text: &str, roster: &[AttendeeListItem]) -> Vec<WalkinLine> {
    let mut emails: HashSet<String> = roster
        .iter()
        .map(|a| a.email.trim().to_lowercase())
        .collect();
    let roster_names: HashSet<String> = roster.iter().map(|a| name_key(&a.name)).collect();
    let mut pasted_names: HashSet<String> = HashSet::new();

    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let skip = |reason| WalkinLine::Skip {
                line: line.to_string(),
                reason,
            };
            let (name, email) = split_line(strip_list_number(line));
            let key = name_key(&name);
            if key.is_empty() {
                return skip(SkipReason::NoName);
            }
            if roster_names.contains(&key) {
                return skip(SkipReason::NameOnRoster);
            }
            if let Some(e) = email.as_ref().filter(|e| emails.contains(*e)) {
                let on_roster = roster
                    .iter()
                    .any(|a| a.email.trim().eq_ignore_ascii_case(e));
                return skip(match on_roster {
                    true => SkipReason::EmailOnRoster,
                    false => SkipReason::RepeatedInPaste,
                });
            }
            if !pasted_names.insert(key) {
                return skip(SkipReason::RepeatedInPaste);
            }
            let placeholder = email.is_none();
            let email = email.unwrap_or_else(|| placeholder_email(&name, &emails));
            emails.insert(email.clone());
            WalkinLine::Add(WalkinDraft {
                name,
                email,
                placeholder,
            })
        })
        .collect()
}

pub fn drafts(lines: &[WalkinLine]) -> Vec<WalkinDraft> {
    lines
        .iter()
        .filter_map(|l| match l {
            WalkinLine::Add(d) => Some(d.clone()),
            WalkinLine::Skip { .. } => None,
        })
        .collect()
}
