//! Two switches that narrow what the queue sends, read from `[vars]`:
//!
//! - `NOTIFICATIONS_KINDS`: a comma list of kinds to send (`registration`,
//!   `reminder`, `deposit_confirmed`, `deposit_rejected`, `survey`, `refunded`). A kind
//!   not listed is retired as `cancelled` with code `KIND_OFF`, so turning a
//!   kind on later does not release a backlog of stale messages.
//! - `NOTIFICATIONS_ONLY_TO`: a comma list of addresses. When set, mail to
//!   anyone else is held (deferred an hour, no attempt spent), not retired.
//!   This is the first-run guard: the queue can be switched on against real
//!   rows while only test inboxes receive anything, and clearing the list
//!   sends the held mail.
//!
//! Absent or blank means "no narrowing" for both.

/// What the queue may send this run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SendFilter {
    kinds: Option<Vec<String>>,
    only_to: Option<Vec<String>>,
}

fn list(value: Option<&str>) -> Option<Vec<String>> {
    let items: Vec<String> = value?
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    (!items.is_empty()).then_some(items)
}

impl SendFilter {
    pub fn parse(kinds: Option<&str>, only_to: Option<&str>) -> Self {
        Self {
            kinds: list(kinds),
            only_to: list(only_to),
        }
    }

    pub fn allows_kind(&self, kind: &str) -> bool {
        match &self.kinds {
            None => true,
            Some(kinds) => kinds.iter().any(|k| k == kind),
        }
    }

    /// Addresses compare case-insensitively and ignore surrounding space.
    pub fn allows_recipient(&self, email: &str) -> bool {
        match &self.only_to {
            None => true,
            Some(list) => {
                let email = email.trim().to_ascii_lowercase();
                list.contains(&email)
            }
        }
    }
}
