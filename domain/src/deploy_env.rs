//! Which BeThere deployment a host belongs to: production, staging or a local
//! dev server.
//!
//! On 12 Dec 2026 (Cinema Prompt) staff scanned production tickets with the
//! staging scanner. Every lookup failed with "No matching attendee found",
//! because staging has its own database. Nothing on screen said "staging".
//! This module drives two guards in the frontend: a banner on every
//! non-production page, and a scanner check that names the other system when
//! a ticket QR was issued by it.
//!
//! The decision is made from the host alone, so a production build can never
//! show the staging banner by a missing setting: an unknown host is
//! production.

/// A BeThere deployment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeployEnv {
    Production,
    Staging,
    /// `wrangler dev`, `trunk serve` and other loopback servers.
    Local,
}

impl DeployEnv {
    /// The deployment serving `host` (`bethere-staging.example.dev`,
    /// `localhost:8787`, …). Case and port are ignored. Anything that is not
    /// recognisably staging or local is production.
    pub fn from_host(host: &str) -> Self {
        let host = strip_port(host.trim()).to_ascii_lowercase();
        match host.as_str() {
            "localhost" | "127.0.0.1" | "[::1]" | "::1" | "0.0.0.0" => Self::Local,
            h if h.ends_with(".localhost") => Self::Local,
            h if h
                .split('.')
                .next()
                .is_some_and(|label| label.contains("staging")) =>
            {
                Self::Staging
            }
            _ => Self::Production,
        }
    }

    /// True when pages should carry the "not the real system" banner.
    ///
    /// Staging only. A local server is plainly not production to whoever
    /// started it, and the e2e suite runs on localhost against pixel
    /// baselines that a banner would shift.
    pub fn shows_banner(self) -> bool {
        matches!(self, Self::Staging)
    }

    /// Short upper-case label for the banner and the tab title.
    pub fn label(self) -> &'static str {
        match self {
            Self::Production => "PRODUCTION",
            Self::Staging => "STAGING",
            Self::Local => "LOCAL",
        }
    }
}

/// The host of a scanned QR value, if it is an `http(s)://` URL.
pub fn qr_host(qr: &str) -> Option<&str> {
    let qr = qr.trim();
    let rest = strip_prefix_ignore_case(qr, "https://")
        .or_else(|| strip_prefix_ignore_case(qr, "http://"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    // Drop any `user:pass@` part; the host is what follows the last '@'.
    let host = authority.rsplit('@').next().unwrap_or(authority);
    (!host.is_empty()).then_some(host)
}

/// When a scanned ticket QR was issued by a different deployment than the
/// scanner page (`here_host`) is running on, the deployment it belongs to.
///
/// Only production vs staging is flagged. A local dev server issues QRs with
/// whatever `SERVER_URL` it was started with, so local scans are never
/// blocked; a QR that is not a URL (a raw id) carries no host and passes.
///
/// Both hosts must share the same parent domain (everything after the first
/// label, `solana-thailand.workers.dev`). The scanner offers a link to the
/// ticket's own scanner, and an unknown host counts as production, so without
/// this a QR pointing anywhere at all would get a "go here" button.
pub fn scan_mismatch(qr: &str, here_host: &str) -> Option<DeployEnv> {
    let ticket_host = qr_host(qr)?;
    if !parent_domain(ticket_host).eq_ignore_ascii_case(parent_domain(here_host)) {
        return None;
    }
    let ticket_env = DeployEnv::from_host(ticket_host);
    let here_env = DeployEnv::from_host(here_host);
    match (ticket_env, here_env) {
        (DeployEnv::Local, _) | (_, DeployEnv::Local) => None,
        (ticket, here) if ticket != here => Some(ticket),
        _ => None,
    }
}

/// `bethere-staging.solana-thailand.workers.dev:443` → `solana-thailand.workers.dev`.
fn parent_domain(host: &str) -> &str {
    let host = strip_port(host.trim());
    host.split_once('.').map_or("", |(_, parent)| parent)
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

fn strip_port(host: &str) -> &str {
    // Bracketed IPv6 keeps its colons: "[::1]:8787" → "[::1]".
    if let Some(end) = host.strip_prefix('[').and_then(|h| h.find(']')) {
        return &host[..end + 2];
    }
    match host.rsplit_once(':') {
        Some((name, port)) if !name.contains(':') && port.bytes().all(|b| b.is_ascii_digit()) => {
            name
        }
        _ => host,
    }
}
