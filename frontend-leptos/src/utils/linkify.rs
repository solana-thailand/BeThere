//! Clickable links in organizer-written plain text (the event description).
//!
//! Only `http://` and `https://` URLs become links, so a description can never
//! produce a `javascript:` or `data:` href. Everything else stays text, and
//! Leptos escapes it. A URL ends at whitespace or at the first non-ASCII
//! character, so Thai written straight after a link is not swallowed into it.

use leptos::prelude::*;

/// One run of a description: plain text or a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Text(String),
    Link(String),
}

/// Characters that end a sentence more often than they end a URL.
const TRAILING: &[char] = &['.', ',', ';', ':', '!', '?', '\'', '"', ']', '}', '>'];

fn url_len(rest: &str) -> usize {
    let end = rest
        .char_indices()
        .find(|(_, c)| c.is_whitespace() || !c.is_ascii() || matches!(c, '<' | '"'))
        .map_or(rest.len(), |(i, _)| i);
    let mut url = &rest[..end];
    loop {
        let trimmed = url.trim_end_matches(TRAILING);
        // A closing parenthesis belongs to the URL only when it opened one.
        let trimmed = match trimmed.strip_suffix(')') {
            Some(inner) if !inner.contains('(') => inner,
            _ => trimmed,
        };
        if trimmed.len() == url.len() {
            return url.len();
        }
        url = trimmed;
    }
}

/// Split text into plain runs and `http(s)://` links.
pub fn segments(text: &str) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| rest.find(scheme))
        .min()
    {
        let len = url_len(&rest[start..]);
        let scheme_len = if rest[start..].starts_with("https://") {
            8
        } else {
            7
        };
        if len <= scheme_len {
            // A bare scheme with no host: keep it as text and move on.
            out.push(Segment::Text(rest[..start + scheme_len].to_string()));
            rest = &rest[start + scheme_len..];
            continue;
        }
        if start > 0 {
            out.push(Segment::Text(rest[..start].to_string()));
        }
        out.push(Segment::Link(rest[start..start + len].to_string()));
        rest = &rest[start + len..];
    }
    if !rest.is_empty() {
        out.push(Segment::Text(rest.to_string()));
    }
    // Merge neighbouring text runs (left by the bare-scheme case).
    out.into_iter().fold(Vec::new(), |mut acc, seg| {
        match (acc.last_mut(), seg) {
            (Some(Segment::Text(prev)), Segment::Text(next)) => prev.push_str(&next),
            (_, seg) => acc.push(seg),
        }
        acc
    })
}

/// The description as text with its links clickable; they open in a new tab.
pub fn linkified(text: &str) -> AnyView {
    segments(text)
        .into_iter()
        .map(|seg| match seg {
            Segment::Text(t) => t.into_any(),
            Segment::Link(url) => {
                let href = url.clone();
                view! {
                    <a href=href target="_blank" rel="noopener noreferrer nofollow ugc">{url}</a>
                }
                .into_any()
            }
        })
        .collect_view()
        .into_any()
}
