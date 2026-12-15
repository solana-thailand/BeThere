//! One mail as Gmail's `users.messages.send` wants it: RFC 5322, UTF-8
//! throughout (Thai subjects as RFC 2047 encoded words, bodies as base64), with
//! one-click unsubscribe headers (RFC 8058), then base64url. Plain text alone,
//! or `multipart/alternative` (text, then HTML) when an HTML body is given.

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};

/// What a mail says and where its unsubscribe goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mail<'a> {
    pub from_name: &'a str,
    pub from_email: &'a str,
    pub to: &'a str,
    pub subject: &'a str,
    pub text: &'a str,
    /// The same content as HTML (`mail::layout`). `None` sends text only.
    pub html: Option<&'a str>,
    /// The one-click unsubscribe endpoint (POST), for `List-Unsubscribe`.
    /// `None` for service mail about the person's own registration (the
    /// event notifications), which is not a list they can leave.
    pub unsubscribe_url: Option<&'a str>,
}

/// An RFC 2047 encoded word: ASCII text as is, anything else as UTF-8 base64.
pub fn header_word(text: &str) -> String {
    match text.is_ascii() && !text.contains(['\r', '\n']) {
        true => text.to_string(),
        false => format!("=?UTF-8?B?{}?=", STANDARD.encode(text)),
    }
}

/// Header values may not carry a line break (header injection): one in an
/// address or URL drops the mail rather than sending something else.
fn single_line(value: &str) -> Option<&str> {
    (!value.contains(['\r', '\n'])).then_some(value)
}

/// The message as RFC 5322 text with CRLF line ends, or `None` when an
/// address or URL would break a header line.
pub fn rfc5322(mail: &Mail<'_>) -> Option<String> {
    let from = single_line(mail.from_email)?;
    let to = single_line(mail.to)?;
    let unsub = match mail.unsubscribe_url {
        Some(url) => Some(single_line(url)?),
        None => None,
    };
    let mut lines = vec![
        format!("From: {} <{from}>", header_word(mail.from_name)),
        format!("To: <{to}>"),
        format!("Subject: {}", header_word(mail.subject)),
        "MIME-Version: 1.0".to_string(),
    ];
    if let Some(unsub) = unsub {
        lines.push(format!("List-Unsubscribe: <{unsub}>"));
        lines.push("List-Unsubscribe-Post: List-Unsubscribe=One-Click".to_string());
    }
    let text_part = base64_lines(mail.text);
    match mail.html {
        None => {
            lines.push("Content-Type: text/plain; charset=UTF-8".to_string());
            lines.push("Content-Transfer-Encoding: base64".to_string());
            lines.push(String::new());
            lines.push(text_part);
        }
        Some(html) => {
            lines.push(format!(
                "Content-Type: multipart/alternative; boundary=\"{BOUNDARY}\""
            ));
            lines.push(String::new());
            for (kind, part) in [("plain", text_part), ("html", base64_lines(html))] {
                lines.push(format!("--{BOUNDARY}"));
                lines.push(format!("Content-Type: text/{kind}; charset=UTF-8"));
                lines.push("Content-Transfer-Encoding: base64".to_string());
                lines.push(String::new());
                lines.push(part);
            }
            lines.push(format!("--{BOUNDARY}--"));
        }
    }
    Some(lines.join("\r\n"))
}

/// The `multipart/alternative` boundary. `_` is not in the base64 alphabet, so
/// the boundary can never occur inside a base64 part.
pub const BOUNDARY: &str = "bethere_alt_7c1f";

/// A body as base64, CRLF-normalised first, wrapped at 76 columns.
fn base64_lines(body: &str) -> String {
    let encoded = STANDARD.encode(body.replace("\r\n", "\n").replace('\n', "\r\n"));
    encoded
        .as_bytes()
        .chunks(76)
        .map(|c| std::str::from_utf8(c).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// The `raw` field of `users.messages.send`: the message, base64url.
pub fn gmail_raw(mail: &Mail<'_>) -> Option<String> {
    rfc5322(mail).map(|m| URL_SAFE_NO_PAD.encode(m))
}
