//! Links in an event description become clickable; nothing else does.

use event_checkin_frontend::utils::linkify::{Segment, segments};

fn text(s: &str) -> Segment {
    Segment::Text(s.to_string())
}
fn link(s: &str) -> Segment {
    Segment::Link(s.to_string())
}

#[test]
fn a_url_between_thai_words_is_a_link_and_the_thai_stays_text() {
    assert_eq!(
        segments("กดรับที่ https://bethere.solana-thailand.workers.dev/sandbox (ได้ 1 USDC)"),
        vec![
            text("กดรับที่ "),
            link("https://bethere.solana-thailand.workers.dev/sandbox"),
            text(" (ได้ 1 USDC)"),
        ]
    );
    assert_eq!(
        segments("https://x.dev/aที่ร้าน"),
        vec![link("https://x.dev/a"), text("ที่ร้าน")]
    );
}

#[test]
fn sentence_punctuation_is_not_part_of_the_link() {
    assert_eq!(
        segments("see https://a.dev/x. then (https://b.dev/y), ok"),
        vec![
            text("see "),
            link("https://a.dev/x"),
            text(". then ("),
            link("https://b.dev/y"),
            text("), ok"),
        ]
    );
    assert_eq!(
        segments("https://en.wikipedia.org/wiki/Shabu_(food)"),
        vec![link("https://en.wikipedia.org/wiki/Shabu_(food)")]
    );
}

#[test]
fn only_http_and_https_become_links() {
    assert_eq!(
        segments("javascript:alert(1) data:text/html,x ftp://a.dev"),
        vec![text("javascript:alert(1) data:text/html,x ftp://a.dev")]
    );
    assert_eq!(segments("https:// alone"), vec![text("https:// alone")]);
    assert_eq!(segments("no links here"), vec![text("no links here")]);
    assert_eq!(segments(""), Vec::<Segment>::new());
}

#[test]
fn several_links_and_newlines_keep_their_order() {
    assert_eq!(
        segments("one http://a.dev\ntwo https://b.dev/p?q=1&r=2#f"),
        vec![
            text("one "),
            link("http://a.dev"),
            text("\ntwo "),
            link("https://b.dev/p?q=1&r=2#f"),
        ]
    );
}
