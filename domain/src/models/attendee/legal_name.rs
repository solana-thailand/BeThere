//! The real full name a venue needs for building entry
//! (`EventConfig::require_legal_name`, migration 0069).
//!
//! It is separate from the registration `name`, which people fill with a
//! nickname and which the ticket greets them by. Shared by the Worker (the
//! check that counts) and the registration form (early feedback), so both
//! accept exactly the same names.

/// Fewest characters a name may have (the migration's CHECK).
pub const LEGAL_NAME_MIN_CHARS: usize = 3;
/// Most characters a name may have (the migration's CHECK).
pub const LEGAL_NAME_MAX_CHARS: usize = 120;

/// Why a typed name was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegalNameError {
    /// Nothing typed.
    Empty,
    /// Over [`LEGAL_NAME_MAX_CHARS`] characters.
    TooLong,
    /// One word only: the venue needs a first name and a surname.
    NeedsFirstAndLast,
    /// Digits, an email address, a link or control characters.
    InvalidCharacters,
}

impl LegalNameError {
    /// English text for an API error. Keeps `://` out (the error redactor
    /// would turn it into `[redacted-url]`).
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "please enter your real first name and surname",
            Self::TooLong => "that name is too long (120 characters at most)",
            Self::NeedsFirstAndLast => {
                "please enter both your first name and your surname, as on your ID card"
            }
            Self::InvalidCharacters => "a name cannot contain numbers, an email address or a link",
        }
    }
}

/// Trim the name, squeeze runs of whitespace to one space, and check it.
/// Returns the cleaned name to store.
pub fn normalize_legal_name(raw: &str) -> Result<String, LegalNameError> {
    let cleaned = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars = cleaned.chars().count();
    match () {
        _ if chars == 0 => Err(LegalNameError::Empty),
        _ if chars > LEGAL_NAME_MAX_CHARS => Err(LegalNameError::TooLong),
        _ if cleaned.chars().any(is_refused_char) => Err(LegalNameError::InvalidCharacters),
        _ if chars < LEGAL_NAME_MIN_CHARS || !has_first_and_last(&cleaned) => {
            Err(LegalNameError::NeedsFirstAndLast)
        }
        _ => Ok(cleaned),
    }
}

/// Two words or more, the first and the last at least two characters each
/// ("A B" is initials, not a name; "John F Kennedy" is fine).
fn has_first_and_last(cleaned: &str) -> bool {
    let words = cleaned.split(' ').collect::<Vec<_>>();
    match (words.first(), words.last()) {
        (Some(first), Some(last)) if words.len() >= 2 => {
            first.chars().count() >= 2 && last.chars().count() >= 2
        }
        _ => false,
    }
}

/// Digits (ASCII and Thai), `@`, `/`, `:` and control characters: none of
/// them belong in a name on an ID card.
fn is_refused_char(c: char) -> bool {
    c.is_ascii_digit()
        || ('\u{0E50}'..='\u{0E59}').contains(&c)
        || matches!(c, '@' | '/' | ':' | '<' | '>')
        || c.is_control()
}
