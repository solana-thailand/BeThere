//! The pure parts of an email confirmation (plan 054): the link token and the
//! six-digit code, their keyed hashes, and the send limits. No I/O, so the
//! host tests in `tests/email_confirm_secret.rs` cover all of it.

/// The confirm link works for a week: people open mail late.
pub const LINK_TTL_MS: i64 = 7 * 24 * 3_600_000;
/// The typed code is short, so it lives 30 minutes and allows 5 tries.
pub const CODE_TTL_MS: i64 = 30 * 60_000;
pub const MAX_CODE_ATTEMPTS: i64 = 5;

/// Resends per email per hour.
pub const EMAIL_PER_HOUR: i64 = 3;
/// Mails per session wallet per hour.
pub const WALLET_PER_HOUR: i64 = 5;
/// Confirmation mails per day for the whole project. The Gmail account sends
/// about 500 a day in total, shared with the notifications.
pub const PROJECT_PER_DAY: i64 = 100;

pub const HOUR_MS: i64 = 3_600_000;
pub const DAY_MS: i64 = 24 * HOUR_MS;

/// Derivation context for the hash key; changing it voids every stored hash.
const KEY_CONTEXT: &str = "bethere email-confirm v1 2026-12-16";

/// What a stored hash is of, so a code can never match a link hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretKind {
    Link,
    Code,
}

impl SecretKind {
    fn tag(self) -> &'static [u8] {
        match self {
            SecretKind::Link => b"link",
            SecretKind::Code => b"code",
        }
    }
}

/// The 32-byte key for [`keyed_hash`], derived from a Worker secret.
pub fn hash_key(secret: &str) -> [u8; 32] {
    blake3::derive_key(KEY_CONTEXT, secret.as_bytes())
}

/// Hex keyed blake3 of `value`: what D1 stores instead of the secret.
pub fn keyed_hash(key: &[u8; 32], kind: SecretKind, value: &str) -> String {
    let mut hasher = blake3::Hasher::new_keyed(key);
    hasher.update(kind.tag());
    hasher.update(&[0]);
    hasher.update(value.as_bytes());
    hasher.finalize().to_hex().to_string()
}

/// The link token: 32 random bytes as 64 lowercase hex characters.
pub fn token_from_bytes(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A token as it can arrive from a URL: exactly 64 hex characters.
pub fn is_token_shaped(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Six digits from 8 random bytes. The modulo bias over 2^64 is below 1e-13.
pub fn code_from_bytes(bytes: [u8; 8]) -> String {
    format!("{:06}", u64::from_le_bytes(bytes) % 1_000_000)
}

/// A typed code with spaces and dashes removed; `None` unless six digits.
pub fn normalize_code(input: &str) -> Option<String> {
    let digits: String = input
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '\u{a0}'))
        .collect();
    match digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_digit()) {
        true => Some(digits),
        false => None,
    }
}

/// `7Xk9…Qm3p`: how a wallet is shown on the confirm page and in mail.
pub fn short_wallet(wallet: &str) -> String {
    let chars: Vec<char> = wallet.chars().collect();
    match chars.len() {
        0..=10 => wallet.to_string(),
        n => {
            let head: String = chars[..4].iter().collect();
            let tail: String = chars[n - 4..].iter().collect();
            format!("{head}…{tail}")
        }
    }
}

/// How many confirmation mails went out recently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SendCounts {
    pub email_hour: i64,
    pub wallet_hour: i64,
    pub project_day: i64,
}

/// Why a send was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendRefusal {
    EmailHour,
    WalletHour,
    ProjectDay,
}

impl SendRefusal {
    /// The message the person sees (no `://`: the error redactor eats it).
    pub fn message(self) -> &'static str {
        match self {
            SendRefusal::EmailHour | SendRefusal::WalletHour => {
                "Too many confirmation mails. Wait an hour, then try again."
            }
            SendRefusal::ProjectDay => "Confirmation mail is paused for today. Try again tomorrow.",
        }
    }
}

/// May one more mail go out?
pub fn check_send(counts: SendCounts) -> Result<(), SendRefusal> {
    match counts {
        c if c.project_day >= PROJECT_PER_DAY => Err(SendRefusal::ProjectDay),
        c if c.email_hour >= EMAIL_PER_HOUR => Err(SendRefusal::EmailHour),
        c if c.wallet_hour >= WALLET_PER_HOUR => Err(SendRefusal::WalletHour),
        _ => Ok(()),
    }
}
