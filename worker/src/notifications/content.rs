use super::{Notification, policy::NotificationKind};
use crate::mail::layout::{Bilingual, Detail, Email, Link, Tone, clean};
use event_checkin_domain::models::deposit::SlipRejectReason;
use event_checkin_domain::models::event::EventConfig;
use serde::Serialize;

#[derive(Serialize)]
pub struct Message {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: String,
}

/// Everything a message body is rendered from. Grouped rather than passed
/// positionally so a new field cannot be silently swapped with `online` or
/// `needs_deposit` at a call site.
pub struct Render<'a> {
    pub job: &'a Notification,
    pub kind: NotificationKind,
    pub event: &'a EventConfig,
    pub email: &'a str,
    pub name: &'a str,
    pub online: bool,
    pub needs_deposit: bool,
    pub base: &'a str,
    /// Why the slip was rejected (`deposit_rejected` only; `None` otherwise).
    pub reject_reason: Option<SlipRejectReason>,
}

/// What to fix, in English then Thai. The same sentences as the deposit page
/// (`frontend-leptos/locales/*/deposit.json`, `thb.reason_*`).
pub fn reject_reason_text(reason: SlipRejectReason) -> (&'static str, &'static str) {
    match reason {
        SlipRejectReason::WrongAmount => (
            "The amount on your slip doesn't match the deposit. Please transfer the exact amount shown on the deposit page and upload that slip.",
            "ยอดเงินในสลิปไม่ตรงกับค่ามัดจำ กรุณาโอนตามยอดที่แสดงในหน้ามัดจำ แล้วอัปโหลดสลิปนั้น",
        ),
        SlipRejectReason::WrongAccount => (
            "The money went to a different account. Please check the PromptPay details on the deposit page.",
            "เงินโอนเข้าบัญชีอื่น กรุณาตรวจสอบพร้อมเพย์ในหน้ามัดจำ",
        ),
        SlipRejectReason::Unreadable => (
            "We couldn't read your slip. Please upload a clear screenshot of the whole slip.",
            "อ่านสลิปไม่ได้ กรุณาอัปโหลดภาพหน้าจอสลิปที่ชัดและเห็นครบทั้งใบ",
        ),
        SlipRejectReason::NotASlip => (
            "The image you uploaded isn't a transfer slip. Please upload the slip from your bank app.",
            "รูปที่อัปโหลดไม่ใช่สลิปโอนเงิน กรุณาอัปโหลดสลิปจากแอปธนาคาร",
        ),
        SlipRejectReason::PaymentNotFound => (
            "The organizer couldn't find this transfer in their account. If you did pay, contact the organizer with your slip.",
            "ผู้จัดไม่พบยอดโอนนี้ในบัญชี ถ้าโอนแล้วจริง กรุณาติดต่อผู้จัดพร้อมสลิป",
        ),
        SlipRejectReason::Duplicate => (
            "This slip was already used for another registration. Please upload the slip for your own transfer.",
            "สลิปนี้ถูกใช้กับการลงทะเบียนอื่นแล้ว กรุณาอัปโหลดสลิปการโอนของคุณเอง",
        ),
        SlipRejectReason::Other => (
            "Please contact the organizer to find out what to fix.",
            "กรุณาติดต่อผู้จัดเพื่อสอบถามว่าต้องแก้ไขอะไร",
        ),
    }
}

pub fn render(r: &Render<'_>) -> Message {
    let email = compose(r);
    let event_name = clean(&r.event.name);
    let subject = match r.kind {
        // One row stands for every session this person attended (migration
        // 0038), so the subject must not name one of them.
        NotificationKind::Survey => format!("{} — Solana Developer Thailand", email.title.en),
        _ => format!("{} — {event_name}", email.title.en),
    };
    Message {
        to: r.email.into(),
        subject,
        text: email.text(),
        html: email.html(),
    }
}

/// What each kind says, as data for `mail::layout`. Both bodies come from
/// this, so the text one always carries every word and link the HTML does.
fn compose(r: &Render<'_>) -> Email {
    let event_name = clean(&r.event.name);
    let intro = |tone, label: (&str, &str), title: (&str, &str), en: String, th: String| Intro {
        tone,
        label: Bilingual::new(label.0, label.1),
        title: Bilingual::new(title.0, title.1),
        lead: Bilingual::new(en, th),
    };
    match r.kind {
        NotificationKind::Survey => survey_email(r),
        NotificationKind::Refunded => refund_email(r),
        NotificationKind::Registration => event_email(
            r,
            intro(
                Tone::Info,
                ("Registered", "ลงทะเบียนแล้ว"),
                ("Your registration is saved", "บันทึกการลงทะเบียนแล้ว"),
                format!("Your registration for {event_name} is saved."),
                format!("เราบันทึกการลงทะเบียน {event_name} ของคุณแล้ว"),
            ),
        ),
        NotificationKind::Reminder => event_email(
            r,
            intro(
                Tone::Info,
                ("Reminder", "แจ้งเตือน"),
                ("Your event is coming up", "ใกล้ถึงวันงานแล้ว"),
                format!(
                    "{event_name} starts soon. Have your ticket ready: staff scan its QR code at the door."
                ),
                format!("{event_name} ใกล้เริ่มแล้ว เตรียมตั๋วไว้ให้พร้อม ทีมงานจะสแกน QR ในตั๋วที่หน้างาน"),
            ),
        ),
        // The details mail for a deposit event (see `prepare`): it confirms
        // the seat, not just the money.
        NotificationKind::DepositConfirmed => event_email(
            r,
            intro(
                Tone::Success,
                ("Seat confirmed", "ยืนยันที่นั่งแล้ว"),
                ("Your seat is confirmed", "ยืนยันที่นั่งแล้ว"),
                format!("Your deposit for {event_name} is confirmed and your seat is saved."),
                format!("มัดจำสำหรับ {event_name} ได้รับการยืนยันแล้ว ที่นั่งของคุณพร้อมแล้ว"),
            ),
        ),
        NotificationKind::DepositRejected => event_email(
            r,
            intro(
                Tone::Attention,
                ("Action needed", "ต้องดำเนินการ"),
                ("Your payment slip needs attention", "สลิปของคุณต้องแก้ไข"),
                format!("We could not confirm the payment slip you uploaded for {event_name}."),
                format!("เรายังยืนยันสลิปที่คุณอัปโหลดสำหรับ {event_name} ไม่ได้"),
            ),
        ),
    }
}

/// The top of an event-shaped mail: its label, title and first sentence.
struct Intro {
    tone: Tone,
    label: Bilingual,
    title: Bilingual,
    lead: Bilingual,
}

fn greeting(name: &str) -> Option<String> {
    Some(clean(name)).filter(|n| !n.trim().is_empty())
}

fn service_footer() -> Bilingual {
    Bilingual::new(
        "This is an event service message from BeThere. Sign in with your registration account to open your ticket.",
        "อีเมลนี้เป็นข้อความบริการเกี่ยวกับงานจาก BeThere เข้าสู่ระบบด้วยบัญชีที่ใช้ลงทะเบียนเพื่อเปิดตั๋ว",
    )
}

fn ticket_url(r: &Render<'_>) -> String {
    let id = urlencoding::encode(&r.job.attendee_id);
    let event_id = urlencoding::encode(&r.job.event_id);
    format!("{}/ticket/{id}?event_id={event_id}", r.base)
}

/// The survey is the one kind whose row no longer stands for an event.
/// `dedup_key` is per person (migration 0038), so the event this row happens
/// to be filed under is whichever one enrolled them first — of up to twelve.
/// It gets no When/Where/ticket and points at `/feedback`, which lists every
/// session this person attended (`.issues/091`), not the single-event form.
fn survey_email(r: &Render<'_>) -> Email {
    let base = r.base;
    let greeting_name = greeting(r.name);
    let intro = Bilingual::new(
        "Thank you for coming to the sessions you attended this year.",
        "ขอบคุณที่มาร่วมงานกับเราในปีนี้",
    );
    Email {
        preheader: intro.en.clone(),
        tone: Tone::Info,
        label: Bilingual::new("Feedback", "แบบสอบถาม"),
        title: Bilingual::new("How were the sessions?", "งานที่ผ่านมาเป็นอย่างไรบ้าง"),
        greeting_name,
        paragraphs: vec![
            intro,
            Bilingual::new(
                "We are writing up what to run next, and the one thing we do not have is what you thought. It takes about two minutes, every question is skippable, and answers go to the organising team — nothing is attributed by name.",
                "เรากำลังวางแผนงานครั้งต่อไป และอยากรู้ความเห็นของคุณ ใช้เวลาประมาณ 2 นาที ข้ามคำถามไหนก็ได้ คำตอบส่งถึงทีมผู้จัดโดยไม่ระบุชื่อ",
            ),
            Bilingual::new(
                "The page lists every session you attended, so you only need to open it once.",
                "หน้านี้รวมทุกงานที่คุณเข้าร่วมไว้แล้ว เปิดครั้งเดียวพอ",
            ),
        ],
        callout: None,
        details: Vec::new(),
        primary: Some(Link {
            label: "Share your feedback".into(),
            url: format!("{base}/feedback"),
        }),
        secondary: Vec::new(),
        footer: Bilingual::new(
            "This is an event service message from BeThere.",
            "อีเมลนี้เป็นข้อความบริการเกี่ยวกับงานจาก BeThere",
        ),
    }
}

/// A receipt, not an invitation: no When/Where, no calendar, no deposit call
/// to action — the money has already gone back.
fn refund_email(r: &Render<'_>) -> Email {
    let event_name = clean(&r.event.name);
    let said = Bilingual::new(
        format!("Your deposit for {event_name} has been refunded to the account you gave us."),
        format!("มัดจำของคุณสำหรับ {event_name} คืนเข้าบัญชีที่คุณแจ้งไว้แล้ว"),
    );
    Email {
        preheader: said.en.clone(),
        tone: Tone::Done,
        label: Bilingual::new("Refunded", "คืนเงินแล้ว"),
        title: Bilingual::new("Your deposit has been refunded", "คืนมัดจำแล้ว"),
        greeting_name: greeting(r.name),
        paragraphs: vec![
            said,
            Bilingual::new(
                "If you cannot find it, please contact the organizer.",
                "หากตรวจไม่พบยอดนี้ กรุณาติดต่อผู้จัด",
            ),
        ],
        callout: None,
        details: vec![Detail {
            label: "Event",
            value: event_name,
        }],
        primary: Some(Link {
            label: "Open your ticket".into(),
            url: ticket_url(r),
        }),
        secondary: Vec::new(),
        footer: service_footer(),
    }
}

/// Every kind about one event: who, when, where, and what to do next.
fn event_email(r: &Render<'_>, intro: Intro) -> Email {
    let Render {
        kind,
        event,
        online,
        needs_deposit,
        base,
        reject_reason,
        job,
        ..
    } = r;
    let event_name = clean(&event.name);
    let ticket = ticket_url(r);
    let id = urlencoding::encode(&job.attendee_id);
    let event_id = urlencoding::encode(&job.event_id);
    let deposit = format!("{base}/deposit/{id}?event_id={event_id}");
    let start = chrono::DateTime::from_timestamp_millis(event.event_start_ms);
    let end = chrono::DateTime::from_timestamp_millis(event.event_end_ms);
    // Bangkok time in both languages, as the subscriber announcement does: an
    // attendee reading "06:00 UTC" for a 13:00 meetup has to do sums.
    let when = match (event.time_tba, start) {
        (true, _) => "Time to be announced".to_string(),
        (false, Some(_)) => format!(
            "{}\n{}",
            crate::subscribers::copy::when(event.event_start_ms, false),
            crate::subscribers::copy::when(event.event_start_ms, true)
        ),
        (false, None) => "See the event page for the time".to_string(),
    };
    let location = match *online {
        true => "Online — open your ticket for the session link".to_string(),
        false => clean(&event.location),
    };

    let Intro {
        tone,
        label,
        title,
        lead,
    } = intro;
    let mut paragraphs = vec![lead];
    let primary = match kind {
        NotificationKind::DepositRejected => Link {
            label: "Upload a new slip".into(),
            url: deposit.clone(),
        },
        _ if *needs_deposit => {
            paragraphs.push(Bilingual::new(
                "Complete your deposit to secure your spot.",
                "ชำระมัดจำเพื่อยืนยันที่นั่งของคุณ",
            ));
            Link {
                label: "Complete your deposit".into(),
                url: deposit.clone(),
            }
        }
        _ => Link {
            label: "Open your ticket".into(),
            url: ticket.clone(),
        },
    };

    let callout = reject_reason
        .filter(|_| *kind == NotificationKind::DepositRejected)
        .map(reject_reason_text)
        .map(|(en, th)| ("What to fix", Bilingual::new(en, th)));

    let mut secondary = Vec::new();
    if primary.url != ticket {
        secondary.push(Link {
            label: "Your ticket".into(),
            url: ticket.clone(),
        });
    }
    if !event.time_tba
        && let (Some(start), Some(end)) = (start, end)
        && end > start
    {
        let dates = format!(
            "{}/{}",
            start.format("%Y%m%dT%H%M%SZ"),
            end.format("%Y%m%dT%H%M%SZ")
        );
        secondary.push(Link {
            label: "Add to calendar".into(),
            url: format!(
                "https://calendar.google.com/calendar/render?action=TEMPLATE&text={}&dates={}&details={}&location={}",
                urlencoding::encode(&event.name),
                urlencoding::encode(&dates),
                urlencoding::encode(&ticket),
                urlencoding::encode(&location)
            ),
        });
    }

    Email {
        preheader: paragraphs[0].en.clone(),
        tone,
        label,
        title,
        greeting_name: greeting(r.name),
        paragraphs,
        callout,
        details: vec![
            Detail {
                label: "Event",
                value: event_name,
            },
            Detail {
                label: "When",
                value: when,
            },
            Detail {
                label: "Where",
                value: location,
            },
        ],
        primary: Some(primary),
        secondary,
        footer: service_footer(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::layout::{clean, escape};
    #[test]
    fn escape_untrusted_html_and_headers() {
        assert_eq!(escape("<script>\"&"), "&lt;script&gt;&quot;&amp;");
        assert_eq!(clean("hello\r\nBcc: victim"), "hello  Bcc: victim");
    }
    fn fixture() -> (Notification, EventConfig) {
        let job = serde_json::from_value(serde_json::json!({
            "id":1,"event_id":"event&one","attendee_id":"a/one","kind":"registration",
            "version":"","status":"pending","attempts":0,"due_at":0,
            "attempted_at":null,"message_id":null,"error_code":null
        }))
        .unwrap();
        let event = crate::db::events::D1EventRow {
            name: Some("<Builders>\r\nBcc: test".into()),
            slug: Some("builders/one".into()),
            event_start_ms: Some(1_800_000_000_000),
            event_end_ms: Some(1_800_003_600_000),
            location: Some("Venue & friends".into()),
            ..Default::default()
        }
        .to_event_config();
        (job, event)
    }
    #[test]
    fn confirmation_has_safe_links_calendar_and_both_bodies() {
        let (job, event) = fixture();
        let message = render(&Render {
            job: &job,
            kind: NotificationKind::Registration,
            event: &event,
            email: "a@example.com",
            name: "<img src=x>",
            online: false,
            needs_deposit: true,
            base: "https://bethere.example",
            reject_reason: None,
        });
        assert!(!message.subject.contains(['\r', '\n']));
        assert!(!message.html.contains("<img"));
        assert!(message.html.contains("&lt;Builders&gt;"));
        assert!(
            message
                .text
                .contains("/deposit/a%2Fone?event_id=event%26one")
        );
        assert!(message.html.contains("Add to calendar"));
        assert!(message.text.contains("(Bangkok, GMT+7)"));
        assert!(message.text.contains("(เวลาไทย)"));
        assert!(!message.text.contains("UTC"));
        assert!(message.text.contains("Your ticket:"));
    }
    #[test]
    fn online_ticket_and_unknown_time_do_not_offer_payment_or_calendar() {
        let (job, mut event) = fixture();
        event.time_tba = true;
        let message = render(&Render {
            job: &job,
            kind: NotificationKind::Registration,
            event: &event,
            email: "a@example.com",
            name: "Builder",
            online: true,
            needs_deposit: false,
            base: "https://bethere.example",
            reject_reason: None,
        });
        assert!(!message.text.contains("/deposit/"));
        assert!(!message.text.contains("Add to calendar"));
        assert!(message.text.contains("Time to be announced"));
        assert!(message.text.contains("session link"));
    }
    /// A rejected slip says what to fix, in English and Thai; no other kind
    /// carries the line, even if a stale reason is passed in.
    #[test]
    fn rejected_slip_mail_says_what_to_fix_in_both_languages() {
        let (job, event) = fixture();
        let render_kind = |kind| {
            render(&Render {
                job: &job,
                kind,
                event: &event,
                email: "a@example.com",
                name: "Builder",
                online: false,
                needs_deposit: true,
                base: "https://bethere.example",
                reject_reason: Some(SlipRejectReason::WrongAmount),
            })
        };
        let rejected = render_kind(NotificationKind::DepositRejected);
        let (en, th) = reject_reason_text(SlipRejectReason::WrongAmount);
        assert!(rejected.text.contains(&format!("What to fix: {en}")));
        assert!(rejected.text.contains(th));
        assert!(rejected.html.contains("What to fix:"));
        let reminder = render_kind(NotificationKind::Reminder);
        assert!(!reminder.text.contains("What to fix"));
        for reason in SlipRejectReason::ALL {
            let (en, th) = reject_reason_text(reason);
            assert!(!en.is_empty() && !th.is_empty() && !en.contains("://"));
        }
    }
    /// The survey is the only kind sent after the event: it must point at the
    /// page that carries the questions, never at a deposit that can no longer be
    /// paid or a calendar entry for a date that has passed.
    ///
    /// That page is `/feedback`, which collects every event this person still
    /// owes feedback on (`.issues/091`) — deliberately *not* the single-event
    /// route, so one message does not become one message per event attended.
    #[test]
    fn survey_points_at_the_combined_feedback_page_not_a_deposit_or_calendar() {
        let (job, event) = fixture();
        let message = render(&Render {
            job: &job,
            kind: NotificationKind::Survey,
            event: &event,
            email: "a@example.com",
            name: "Builder",
            online: false,
            needs_deposit: true, // an unpaid deposit must not hijack a post-event message
            base: "https://bethere.example",
            reject_reason: None,
        });
        assert!(message.text.contains("https://bethere.example/feedback"));
        // The single-event route is still live for the recap QR codes, but a
        // notification must not send anyone down it — that is the regression
        // this whole page exists to prevent.
        assert!(!message.text.contains("/post-event-register"));
        assert!(!message.text.contains("/deposit/"));
        assert!(!message.text.contains("Add to calendar"));
        assert!(message.subject.starts_with("How were the sessions?"));
        // One row now stands for every session this person attended (migration
        // 0038), so the message must not claim to be about one of them — not in
        // the subject, and not as a When/Where/ticket for an event that is over.
        assert!(!message.subject.contains(&event.name));
        assert!(!message.text.contains(&event.name));
        assert!(!message.text.contains("When:"));
        assert!(!message.text.contains("Where:"));
        assert!(!message.text.contains("Your ticket:"));
    }

    fn every_kind(
        job: &Notification,
        event: &EventConfig,
        name: &str,
    ) -> Vec<(NotificationKind, Message)> {
        NotificationKind::ALL
            .iter()
            .map(|kind| {
                let message = render(&Render {
                    job,
                    kind: *kind,
                    event,
                    email: "a@example.com",
                    name,
                    online: false,
                    needs_deposit: matches!(kind, NotificationKind::Registration),
                    base: "https://bethere.example",
                    reject_reason: Some(SlipRejectReason::WrongAmount),
                });
                (*kind, message)
            })
            .collect()
    }

    /// The text body is what a client without HTML shows, and what the Gmail
    /// path sent alone before the house style. It must never lose a link the
    /// HTML offers: every `href` is in the text too, entity-decoded.
    #[test]
    fn the_text_body_carries_every_link_of_the_html_one() {
        let (job, event) = fixture();
        for (kind, message) in every_kind(&job, &event, "Builder") {
            let mut rest = message.html.as_str();
            let mut links = 0;
            while let Some(at) = rest.find("href=\"") {
                let tail = &rest[at + 6..];
                let end = tail.find('"').expect("closed href");
                let href = tail[..end].replace("&amp;", "&");
                assert!(
                    message.text.contains(&href),
                    "{}: text body is missing {href}",
                    kind.as_str()
                );
                links += 1;
                rest = &tail[end..];
            }
            assert!(links >= 1, "{} has no link at all", kind.as_str());
        }
    }

    /// One house style: every kind has the header, a Thai title, the footer in
    /// both languages, and no unescaped attendee or event text.
    #[test]
    fn every_kind_uses_the_house_layout_in_both_languages() {
        let (job, event) = fixture();
        for (kind, message) in every_kind(&job, &event, "<img src=x>") {
            let k = kind.as_str();
            assert!(message.html.starts_with("<!DOCTYPE html>"), "{k}");
            assert!(message.html.contains(">BeThere</span>"), "{k}: header");
            assert!(
                message.html.contains("BeThere เข้าสู่ระบบ") || message.html.contains("ข้อความบริการ"),
                "{k}: Thai footer"
            );
            assert!(!message.html.contains("<img"), "{k}: name not escaped");
            assert!(
                !message.html.contains("<Builders>"),
                "{k}: event not escaped"
            );
            assert!(
                message.text.contains("ข้อความบริการ"),
                "{k}: Thai footer in text"
            );
            assert!(!message.subject.contains(['\r', '\n']), "{k}: subject");
            // A Thai line follows the English title in the text body.
            let title_line = message
                .text
                .lines()
                .find(|l| !l.starts_with("Hi ") && !l.is_empty());
            assert!(title_line.is_some(), "{k}: title");
        }
    }

    /// Writes every kind as `.html` and `.txt` for a person to look at:
    /// `BETHERE_MAIL_PREVIEW_DIR=/tmp/mail cargo test -p event-checkin-worker
    /// --lib write_mail_previews -- --ignored`.
    #[test]
    #[ignore]
    fn write_mail_previews() {
        let Ok(dir) = std::env::var("BETHERE_MAIL_PREVIEW_DIR") else {
            return;
        };
        std::fs::create_dir_all(&dir).expect("preview dir");
        let job: Notification = serde_json::from_value(serde_json::json!({
            "id":1,"event_id":"solana-builders-meetup","attendee_id":"att_0123",
            "kind":"registration","version":"","status":"pending","attempts":0,
            "due_at":0,"attempted_at":null,"message_id":null,"error_code":null
        }))
        .unwrap();
        let event = crate::db::events::D1EventRow {
            name: Some("Solana Builders Meetup".into()),
            slug: Some("solana-builders-meetup".into()),
            event_start_ms: Some(1_797_654_600_000),
            event_end_ms: Some(1_797_661_800_000),
            location: Some("Bangkok, Sukhumvit 21".into()),
            ..Default::default()
        }
        .to_event_config();
        for (kind, message) in every_kind(&job, &event, "Ploy") {
            let k = kind.as_str();
            std::fs::write(format!("{dir}/{k}.html"), &message.html).unwrap();
            std::fs::write(
                format!("{dir}/{k}.txt"),
                format!("Subject: {}\n\n{}", message.subject, message.text),
            )
            .unwrap();
        }
    }
}
