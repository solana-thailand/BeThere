//! The two mails of plan 054, in the house layout (`mail::layout`), English
//! with Thai under it. Pure: the host tests render them.
//!
//! They carry only the event name, the wallet's short form, the button and
//! the code. Nothing from the ticket: the address is not proven yet, and a
//! stranger who receives it should learn nothing beyond "someone typed your
//! email".

use crate::mail::layout::{Bilingual, Detail, Email, Link, Tone};

/// The confirmation mail: subject and body.
pub fn confirmation(
    event_name: &str,
    wallet_short: &str,
    code: &str,
    confirm_url: &str,
) -> (String, Email) {
    let event_line = match event_name.trim() {
        "" => Bilingual::new(
            "You asked to confirm this email for your BeThere account.",
            "คุณขอยืนยันอีเมลนี้สำหรับบัญชี BeThere",
        ),
        name => Bilingual::new(
            format!("You registered for {name} on BeThere with this email."),
            format!("คุณลงทะเบียน {name} บน BeThere ด้วยอีเมลนี้"),
        ),
    };
    let subject = format!("{code} is your BeThere code · Confirm your email");
    let email = Email {
        preheader: format!("Tap Confirm, or enter {code}. รหัสของคุณ {code}"),
        tone: Tone::Info,
        label: Bilingual::new("Confirm your email", "ยืนยันอีเมล"),
        title: Bilingual::new("Is this your email?", "อีเมลนี้เป็นของคุณใช่ไหม"),
        greeting_name: None,
        paragraphs: vec![
            event_line,
            Bilingual::new(
                "Confirm it to get your reminders and deposit updates by mail.",
                "ยืนยันเพื่อรับการแจ้งเตือนและข่าวเรื่องมัดจำทางอีเมล",
            ),
            Bilingual::new(
                "Didn't do this? Ignore this mail. Nothing changes unless someone presses Confirm.",
                "ถ้าไม่ได้ทำ ไม่ต้องทำอะไร จะไม่มีอะไรเปลี่ยนจนกว่าจะมีคนกดยืนยัน",
            ),
        ],
        callout: None,
        details: vec![
            Detail {
                label: "Code",
                value: code.to_string(),
            },
            Detail {
                label: "Wallet",
                value: wallet_short.to_string(),
            },
        ],
        primary: Some(Link {
            label: "Confirm my email · ยืนยันอีเมล".into(),
            url: confirm_url.to_string(),
        }),
        secondary: vec![],
        footer: Bilingual::new(
            "The button works for 7 days, the code for 30 minutes.",
            "ปุ่มใช้ได้ 7 วัน รหัสใช้ได้ 30 นาที",
        ),
    };
    (subject, email)
}

/// Sent to the address when a confirmation replaced the wallet linked to it.
pub fn wallet_replaced(old_short: &str, new_short: &str, profile_url: &str) -> (String, Email) {
    let subject = "The wallet linked to your BeThere email changed".to_string();
    let email = Email {
        preheader: format!("Now {new_short}, was {old_short}."),
        tone: Tone::Attention,
        label: Bilingual::new("Wallet changed", "เปลี่ยนกระเป๋าแล้ว"),
        title: Bilingual::new(
            "A different wallet now signs in as you",
            "ตอนนี้กระเป๋าอีกใบเข้าสู่ระบบเป็นคุณ",
        ),
        greeting_name: None,
        paragraphs: vec![
            Bilingual::new(
                "This email was confirmed for a new wallet, which replaced the old one.",
                "อีเมลนี้ถูกยืนยันกับกระเป๋าใบใหม่ แทนใบเดิม",
            ),
            Bilingual::new(
                "If that was not you, sign in with Google and link your own wallet again from your profile.",
                "ถ้าไม่ใช่คุณ ให้เข้าสู่ระบบด้วย Google แล้วผูกกระเป๋าของคุณใหม่จากหน้าโปรไฟล์",
            ),
        ],
        callout: None,
        details: vec![
            Detail {
                label: "New wallet",
                value: new_short.to_string(),
            },
            Detail {
                label: "Old wallet",
                value: old_short.to_string(),
            },
        ],
        primary: Some(Link {
            label: "Open my profile · เปิดโปรไฟล์".into(),
            url: profile_url.to_string(),
        }),
        secondary: vec![],
        footer: Bilingual::new(
            "You get this because the wallet linked to your email changed.",
            "คุณได้รับเมลนี้เพราะกระเป๋าที่ผูกกับอีเมลของคุณเปลี่ยน",
        ),
    };
    (subject, email)
}
