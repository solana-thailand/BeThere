//! Plan 054: the pure parts of an email confirmation, and the two mails.

use event_checkin_worker::email_confirm::content;
use event_checkin_worker::email_confirm::secret::*;

#[test]
fn codes_are_six_digits_with_leading_zeros() {
    assert_eq!(code_from_bytes([0; 8]), "000000");
    assert_eq!(code_from_bytes(7u64.to_le_bytes()), "000007");
    assert_eq!(code_from_bytes(u64::MAX.to_le_bytes()).len(), 6);
}

#[test]
fn tokens_are_64_hex() {
    let token = token_from_bytes(&[0xab; 32]);
    assert_eq!(token.len(), 64);
    assert!(is_token_shaped(&token));
    assert!(!is_token_shaped(&token[..63]));
    assert!(!is_token_shaped(&format!("{}g", &token[..63])));
}

#[test]
fn typed_codes_tolerate_spaces_and_dashes_only() {
    assert_eq!(normalize_code(" 123 456 ").as_deref(), Some("123456"));
    assert_eq!(normalize_code("123-456").as_deref(), Some("123456"));
    assert_eq!(normalize_code("12345"), None);
    assert_eq!(normalize_code("1234567"), None);
    assert_eq!(normalize_code("12a456"), None);
    assert_eq!(
        normalize_code("１２３４５６"),
        None,
        "full-width digits are not ASCII"
    );
}

#[test]
fn hashes_are_keyed_and_kind_separated() {
    let key = hash_key("secret-a");
    let link = keyed_hash(&key, SecretKind::Link, "123456");
    assert_eq!(link, keyed_hash(&key, SecretKind::Link, "123456"));
    assert_ne!(link, keyed_hash(&key, SecretKind::Code, "123456"));
    assert_ne!(
        link,
        keyed_hash(&hash_key("secret-b"), SecretKind::Link, "123456")
    );
    assert_eq!(link.len(), 64);
    assert!(!link.contains("123456"));
}

#[test]
fn wallets_shorten_to_four_and_four() {
    assert_eq!(
        short_wallet("AqdrF1bMEayzZC72R7SxsC2KFqybT5rHPYswkFWe5Mkn"),
        "Aqdr…5Mkn"
    );
    assert_eq!(short_wallet("short"), "short");
}

#[test]
fn send_limits() {
    let ok = SendCounts::default();
    assert_eq!(check_send(ok), Ok(()));
    let at = |email_hour, wallet_hour, project_day| SendCounts {
        email_hour,
        wallet_hour,
        project_day,
    };
    assert_eq!(check_send(at(EMAIL_PER_HOUR - 1, 0, 0)), Ok(()));
    assert_eq!(
        check_send(at(EMAIL_PER_HOUR, 0, 0)),
        Err(SendRefusal::EmailHour)
    );
    assert_eq!(
        check_send(at(0, WALLET_PER_HOUR, 0)),
        Err(SendRefusal::WalletHour)
    );
    assert_eq!(
        check_send(at(0, 0, PROJECT_PER_DAY)),
        Err(SendRefusal::ProjectDay)
    );
    for r in [
        SendRefusal::EmailHour,
        SendRefusal::WalletHour,
        SendRefusal::ProjectDay,
    ] {
        assert!(
            !r.message().contains("://"),
            "the error redactor eats '://'"
        );
    }
}

#[test]
fn the_confirmation_mail_has_button_code_and_nothing_from_the_ticket() {
    let url = "https://bethere.example/confirm-email?t=abc";
    let (subject, mail) = content::confirmation("Shabu Lunch", "Aqdr…5Mkn", "042917", url);
    assert!(
        subject.starts_with("042917 "),
        "code first, readable from the notification"
    );
    let text = mail.text();
    let html = mail.html();
    for body in [&text, &html] {
        assert!(body.contains("042917"));
        assert!(body.contains("Shabu Lunch"));
        assert!(body.contains("Aqdr…5Mkn"));
        assert!(
            !body.contains("/ticket/"),
            "no ticket link to an unproven address"
        );
    }
    assert!(text.contains(url));
    assert!(html.contains("confirm-email?t=abc"));
}

#[test]
fn the_profile_confirmation_names_no_event() {
    let (_, mail) = content::confirmation("", "Aqdr…5Mkn", "000001", "https://x.example/c");
    assert!(mail.text().contains("BeThere account"));
}

#[test]
fn the_replaced_notice_names_both_wallets() {
    let (subject, mail) =
        content::wallet_replaced("Old1…aaaa", "New2…bbbb", "https://x.example/profile");
    assert!(subject.contains("wallet"));
    let text = mail.text();
    assert!(text.contains("Old1…aaaa") && text.contains("New2…bbbb"));
}
