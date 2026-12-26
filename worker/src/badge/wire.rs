//! The badge wire formats, with no I/O so they test natively.
//!
//! Two signed texts meet here. The badge server signs every request a badge
//! app makes (`badge-http-v1`, solana-os `docs/LUA_API.md`, "What your server
//! receives"); BeThere checks it. BeThere signs organiser commands
//! (`bethere-cmd-v1`), which the badge app `bethere` already checks
//! byte-for-byte (`badge-apps/bethere/lib/live.lua` in the devrel repo), so
//! [`command_text`] must never change shape.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use chrono::{DateTime, FixedOffset};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::Serialize;
use sha2::{Digest, Sha256};

/// The badge app id the requests must carry (`X-Badge-App`).
pub const APP_ID: &str = "bethere";
/// How far a request's `X-Badge-Time` may be from our clock.
pub const CLOCK_SKEW_MS: i64 = 60_000;
/// How long a pairing code lives.
pub const PAIR_TTL_SECS: i64 = 600;
/// How long a signed command stays valid on the badges.
pub const COMMAND_TTL_SECS: i64 = 600;
/// At most this many tickets go to a badge.
pub const MAX_TICKETS: usize = 4;
/// The tickets answer stays under this many bytes (the badge cuts at ~3.5 KB).
pub const TICKETS_MAX_BYTES: usize = 3_000;
/// A command's seq must stay below this: the badge has 32-bit integers.
pub const SEQ_LIMIT: i64 = 1 << 31;
/// An event with no end time counts as over this long after its start.
pub const DEFAULT_EVENT_LENGTH_MS: i64 = 12 * 3_600_000;
/// Event names and places on the badge are cut to this many characters.
pub const TEXT_MAX: usize = 40;
const UTC_PLUS_7_SECS: i32 = 7 * 3600;

/// The fields of one badge request that its signature covers.
#[derive(Debug, Clone, Copy)]
pub struct SignedRequest<'a> {
    pub method: &'a str,
    /// The URL as the badge sent it, without a `#fragment`.
    pub url: &'a str,
    pub body_sha256_hex: &'a str,
    pub app: &'a str,
    pub badge_id: &'a str,
    pub badge_user: &'a str,
    /// `X-Badge-Time` exactly as sent (unix ms, decimal).
    pub time_ms: &'a str,
    pub request_id: &'a str,
}

/// The nine lines the badge server signs, joined by `\n`, no trailing newline.
pub fn http_signed_text(r: &SignedRequest<'_>) -> String {
    [
        "badge-http-v1",
        r.method,
        r.url,
        r.body_sha256_hex,
        r.app,
        r.badge_id,
        r.badge_user,
        r.time_ms,
        r.request_id,
    ]
    .join("\n")
}

/// Lowercase hex SHA-256 of `body` (of the empty string for no body).
pub fn sha256_hex(body: &[u8]) -> String {
    Sha256::digest(body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Whether `sig_b64` is a valid Ed25519 signature of `text` by `public`.
pub fn verify_ed25519(public: &[u8; 32], text: &[u8], sig_b64: &str) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(public) else {
        return false;
    };
    let Ok(raw) = B64.decode(sig_b64.trim()) else {
        return false;
    };
    let Ok(sig) = <[u8; 64]>::try_from(raw.as_slice()) else {
        return false;
    };
    key.verify(text, &Signature::from_bytes(&sig)).is_ok()
}

/// A 32-byte key from standard base64, else `None`.
pub fn key_from_b64(b64: &str) -> Option<[u8; 32]> {
    let raw = B64.decode(b64.trim()).ok()?;
    <[u8; 32]>::try_from(raw.as_slice()).ok()
}

/// Standard base64 of `bytes`.
pub fn to_b64(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

/// A badge id or request id we accept: 1..=64 of `[A-Za-z0-9_-]`. Emulator
/// badge ids start with `e` and pass like any other.
pub fn token_ok(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Whether a request time (unix ms) is within [`CLOCK_SKEW_MS`] of `now_ms`.
pub fn time_fresh(time_ms: i64, now_ms: i64) -> bool {
    (now_ms - time_ms).abs() < CLOCK_SKEW_MS
}

// ── organiser commands ──────────────────────────────────────────────

/// One organiser command, validated as the badge validates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// A countdown of 1..=86400 seconds.
    Count(u32),
    /// An LED colour, `RRGGBB`, kept as sent.
    Led(String),
    /// 1..=32 printable ASCII characters.
    Say(String),
    Stop,
}

/// Why a command was refused. The text is shown to the organiser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandError {
    UnknownCmd,
    CountRange,
    LedFormat,
    SayText,
    StopArg,
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnknownCmd => "cmd must be one of count, led, say, stop",
            Self::CountRange => "count needs whole seconds, 1 to 86400",
            Self::LedFormat => "led needs a colour as RRGGBB",
            Self::SayText => "say needs 1 to 32 printable ASCII characters",
            Self::StopArg => "stop takes no argument",
        })
    }
}

impl Command {
    pub fn parse(cmd: &str, arg: &str) -> Result<Self, CommandError> {
        match cmd {
            "count" => match arg.parse::<u32>() {
                Ok(secs) if (1..=86_400).contains(&secs) && !arg.starts_with('+') => {
                    Ok(Self::Count(secs))
                }
                _ => Err(CommandError::CountRange),
            },
            "led" if arg.len() == 6 && arg.bytes().all(|b| b.is_ascii_hexdigit()) => {
                Ok(Self::Led(arg.to_string()))
            }
            "led" => Err(CommandError::LedFormat),
            "say"
                if (1..=32).contains(&arg.len()) && arg.bytes().all(|b| (32..127).contains(&b)) =>
            {
                Ok(Self::Say(arg.to_string()))
            }
            "say" => Err(CommandError::SayText),
            "stop" if arg.is_empty() => Ok(Self::Stop),
            "stop" => Err(CommandError::StopArg),
            _ => Err(CommandError::UnknownCmd),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Count(_) => "count",
            Self::Led(_) => "led",
            Self::Say(_) => "say",
            Self::Stop => "stop",
        }
    }

    pub fn arg(&self) -> String {
        match self {
            Self::Count(secs) => secs.to_string(),
            Self::Led(rgb) => rgb.clone(),
            Self::Say(text) => text.clone(),
            Self::Stop => String::new(),
        }
    }
}

/// The six lines BeThere signs for a command. Fixed: the badge checks exactly
/// this (`bethere-cmd-v1`, tag, seq, expires, cmd, arg; no trailing newline).
pub fn command_text(tag: &str, seq: i64, expires: i64, cmd: &Command) -> String {
    format!(
        "bethere-cmd-v1\n{tag}\n{seq}\n{expires}\n{}\n{}",
        cmd.name(),
        cmd.arg()
    )
}

/// The mesh message the organiser's badge broadcasts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MeshMessage {
    pub s: i64,
    pub x: i64,
    pub c: String,
    pub a: String,
    /// The Ed25519 signature of [`command_text`], base64.
    pub g: String,
}

// ── pairing codes ───────────────────────────────────────────────────

/// Pairing code letters: no 0/O, 1/I/L, so a code read off a badge types back.
pub const PAIR_ALPHABET: &[u8; 31] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";

/// A code `XXXX-XXXX` from random bytes, rejection-sampled so every letter is
/// equally likely. `None` if the bytes run out first (pass 32: the chance is
/// below 1e-20).
pub fn pair_code_from_bytes(bytes: &[u8]) -> Option<String> {
    let n = PAIR_ALPHABET.len();
    let limit = (256 / n * n) as u8; // 248
    let letters: Vec<u8> = bytes
        .iter()
        .filter(|&&b| b < limit)
        .take(8)
        .map(|&b| PAIR_ALPHABET[usize::from(b) % n])
        .collect();
    if letters.len() < 8 {
        return None;
    }
    let text = String::from_utf8(letters).ok()?;
    Some(format!("{}-{}", &text[..4], &text[4..]))
}

/// A code as typed or taken from a URL, normalized to `XXXX-XXXX`, else `None`.
pub fn normalize_pair_code(input: &str) -> Option<String> {
    let letters: String = input
        .trim()
        .chars()
        .filter(|c| *c != '-' && *c != ' ')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if letters.len() != 8 || !letters.bytes().all(|b| PAIR_ALPHABET.contains(&b)) {
        return None;
    }
    Some(format!("{}-{}", &letters[..4], &letters[4..]))
}

// ── tickets ─────────────────────────────────────────────────────────

/// Printable ASCII only, spaces collapsed, cut to `max` characters.
pub fn ascii_text(s: &str, max: usize) -> String {
    let kept: String = s
        .chars()
        .map(|c| if c.is_ascii_graphic() { c } else { ' ' })
        .collect();
    let joined = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    joined
        .chars()
        .take(max)
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn has_words(s: &str) -> bool {
    s.chars().filter(char::is_ascii_alphanumeric).count() >= 3
}

/// The event name for the badge: the name when it is all ASCII, else the slug
/// as words (`shabu-lunch-dec-2026` -> `Shabu Lunch Dec 2026`).
pub fn event_title(name: &str, slug: &str) -> String {
    let trimmed = name.trim();
    if !trimmed.is_empty()
        && trimmed
            .chars()
            .all(|c| c.is_ascii() && !c.is_ascii_control())
    {
        return ascii_text(trimmed, TEXT_MAX);
    }
    let words: Vec<String> = slug
        .split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect();
    ascii_text(&words.join(" "), TEXT_MAX)
}

/// The place for the badge: its ASCII part when that still says something,
/// else empty (the badge shows the event without a place).
pub fn place_text(location: &str) -> String {
    let text = ascii_text(location, TEXT_MAX);
    if has_words(&text) {
        text
    } else {
        String::new()
    }
}

fn bangkok(ms: i64) -> Option<DateTime<FixedOffset>> {
    let tz = FixedOffset::east_opt(UTC_PLUS_7_SECS)?;
    DateTime::from_timestamp_millis(ms).map(|t| t.with_timezone(&tz))
}

/// `Sat 19 Dec 2026` in Bangkok time.
pub fn ticket_date(start_ms: i64) -> String {
    bangkok(start_ms)
        .map(|t| t.format("%a %-d %b %Y").to_string())
        .unwrap_or_default()
}

/// `11:30-13:30` in Bangkok time; `11:30` with no end; `TBA` when unset.
pub fn ticket_time(start_ms: i64, end_ms: i64, time_tba: bool) -> String {
    if time_tba {
        return "TBA".into();
    }
    let Some(start) = bangkok(start_ms) else {
        return String::new();
    };
    match bangkok(end_ms) {
        Some(end) if end_ms > start_ms => {
            format!("{}-{}", start.format("%H:%M"), end.format("%H:%M"))
        }
        _ => start.format("%H:%M").to_string(),
    }
}

/// When an event ends (ms): its end, or start + [`DEFAULT_EVENT_LENGTH_MS`]
/// when it has none.
pub fn event_end_ms(start_ms: i64, end_ms: i64) -> i64 {
    if end_ms > start_ms {
        end_ms
    } else {
        start_ms + DEFAULT_EVENT_LENGTH_MS
    }
}

/// Whether an event is still to come or running at `now_ms`.
pub fn event_not_ended(start_ms: i64, end_ms: i64, now_ms: i64) -> bool {
    event_end_ms(start_ms, end_ms) > now_ms
}

/// A tag is at most this long (it rides in every meet and command check).
pub const TAG_MAX: usize = 24;

/// An event's tag: short ASCII, unique per event, stable. Binds meets and Live
/// commands to the event (it is inside the signed command text). The slug
/// when it fits; else the slug's leading words that fit in 15 characters and
/// 8 hex of the slug's blake3 (`solana-1a2b3c4d`).
pub fn event_tag(slug: &str) -> String {
    let slug = slug.trim().to_ascii_lowercase();
    if (1..=TAG_MAX).contains(&slug.len())
        && slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return slug;
    }
    let mut prefix = String::new();
    for word in slug
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let next = match prefix.is_empty() {
            true => word.to_string(),
            false => format!("{prefix}-{word}"),
        };
        if next.len() > 15 {
            break;
        }
        prefix = next;
    }
    let hash = blake3::hash(slug.as_bytes()).to_hex();
    match prefix.is_empty() {
        true => format!("ev-{}", &hash[..8]),
        false => format!("{prefix}-{}", &hash[..8]),
    }
}

/// One ticket as the badge shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BadgeTicket {
    pub event: String,
    pub date: String,
    pub time: String,
    pub place: String,
    /// As good as the ticket: sent only to the badge linked to its owner.
    pub scan_url: String,
    pub status: String,
    /// Start and end, unix seconds (no end time: start + 12 h). The badge makes
    /// the ticket whose window holds now the current event.
    pub starts: i64,
    pub ends: i64,
    /// [`event_tag`]: what Live commands for this event are signed with.
    pub tag: String,
    /// The event's escrow account, when it has an on-chain deposit.
    pub escrow: Option<String>,
    /// The escrow's cluster (`devnet`, `mainnet-beta`), with `escrow`.
    pub cluster: Option<String>,
}

/// The `GET /api/badge/tickets` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TicketsAnswer {
    pub linked: bool,
    pub tickets: Vec<BadgeTicket>,
    /// The public key Live commands verify with (base64, 32 bytes), when this
    /// server signs commands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin_key: Option<String>,
}

/// Keep at most [`MAX_TICKETS`], then drop from the end until the JSON fits
/// in `max_bytes`.
pub fn fit_tickets(mut answer: TicketsAnswer, max_bytes: usize) -> TicketsAnswer {
    answer.tickets.truncate(MAX_TICKETS);
    while !answer.tickets.is_empty()
        && serde_json::to_vec(&answer).map_or(usize::MAX, |v| v.len()) > max_bytes
    {
        answer.tickets.pop();
    }
    answer
}
