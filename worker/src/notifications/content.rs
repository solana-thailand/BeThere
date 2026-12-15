use super::{Notification, policy::NotificationKind};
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
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn clean(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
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

pub fn render(
    Render {
        job,
        kind,
        event,
        email,
        name,
        online,
        needs_deposit,
        base,
        reject_reason,
    }: &Render<'_>,
) -> Message {
    let title = match *kind {
        NotificationKind::Registration => "Your registration is saved",
        NotificationKind::Reminder => "Your event is coming up",
        // The details mail for a deposit event (see `prepare`): it confirms
        // the seat, not just the money.
        NotificationKind::DepositConfirmed => "Your seat is confirmed",
        NotificationKind::DepositRejected => "Your payment slip needs attention",
        NotificationKind::Survey => "How were the sessions?",
        NotificationKind::Refunded => "Your deposit has been refunded",
    };

    // The survey is the one kind whose row no longer stands for an event.
    // `dedup_key` is per person (migration 0038), so the event this row happens
    // to be filed under is whichever one enrolled them first — of up to twelve.
    // Every event-shaped part of the message below is therefore wrong for it:
    // the subject would name one of twelve, When/Where would describe a session
    // that is over, and "Your ticket" would link to a past event's ticket.
    //
    // So it gets its own message rather than the shared one with a different
    // title. `/feedback` enumerates the sessions; the mail does not try to.
    if *kind == NotificationKind::Survey {
        let feedback = format!("{base}/feedback");
        let name = clean(name);
        return Message {
            to: (*email).into(),
            subject: format!("{title} — Solana Developer Thailand"),
            text: format!(
                "Hi {name},\n\nThank you for coming to the sessions you attended this year.\n\nWe are writing up what to run next, and the one thing we do not have is what you thought. It takes about two minutes, every question is skippable, and answers go to the organising team — nothing is attributed by name.\n\nShare your feedback: {feedback}\n\nThe page lists every session you attended, so you only need to open it once.\n\nThis is an event service message from BeThere."
            ),
            html: format!(
                "<h1>{}</h1><p>Hi {},</p><p>Thank you for coming to the sessions you attended this year.</p><p>We are writing up what to run next, and the one thing we do not have is what you thought. It takes about two minutes, every question is skippable, and answers go to the organising team — nothing is attributed by name.</p><p><a href=\"{}\">Share your feedback</a></p><p>The page lists every session you attended, so you only need to open it once.</p><p>This is an event service message from BeThere.</p>",
                escape(title),
                escape(&name),
                escape(&feedback)
            ),
        };
    }
    let id = urlencoding::encode(&job.attendee_id);
    let event_id = urlencoding::encode(&job.event_id);
    let ticket = format!("{base}/ticket/{id}?event_id={event_id}");
    // A receipt, not an invitation: no When/Where, no calendar, no deposit
    // call to action — the money has already gone back. The ticket page shows
    // the refund and its proof.
    if *kind == NotificationKind::Refunded {
        let name = clean(name);
        let event_name = clean(&event.name);
        return Message {
            to: (*email).into(),
            subject: format!("{title} — {event_name}"),
            text: format!(
                "Hi {name},\n\nYour deposit for {event_name} has been refunded to the account you gave us.\nมัดจำของคุณสำหรับ {event_name} คืนเข้าบัญชีที่คุณแจ้งไว้แล้ว\n\nIf you cannot find it, please contact the organizer.\nหากตรวจไม่พบยอดนี้ กรุณาติดต่อผู้จัด\n\nYour ticket: {ticket}\n\nThis is an event service message from BeThere. Sign in with your registration account to open your ticket."
            ),
            html: format!(
                "<h1>{}</h1><p>Hi {},</p><p>Your deposit for <strong>{}</strong> has been refunded to the account you gave us.<br>มัดจำของคุณสำหรับ <strong>{}</strong> คืนเข้าบัญชีที่คุณแจ้งไว้แล้ว</p><p>If you cannot find it, please contact the organizer.<br>หากตรวจไม่พบยอดนี้ กรุณาติดต่อผู้จัด</p><p><a href=\"{}\">Your ticket</a></p><p>This is an event service message from BeThere. Sign in with your registration account to open your ticket.</p>",
                escape(title),
                escape(&name),
                escape(&event_name),
                escape(&event_name),
                escape(&ticket)
            ),
        };
    }
    // The survey's questions are asked by the post-event registration form, not
    // by the mail — sending someone to their ticket would be a dead end, and
    // there is nothing left to deposit for an event that is already over.
    let (action, action_label) = match *kind {
        // One page for every event this person still owes feedback on, so a
        // regular attendee follows one link instead of one per event
        // (`.issues/091`). The single-event route is unchanged and still
        // serves the QR codes on the recap posters.
        NotificationKind::Survey => (format!("{base}/feedback"), "Share your feedback"),
        NotificationKind::DepositRejected => (
            format!("{base}/deposit/{id}?event_id={event_id}"),
            "Review your payment and upload a new slip",
        ),
        _ if *needs_deposit => (
            format!("{base}/deposit/{id}?event_id={event_id}"),
            "Complete your deposit to secure your spot",
        ),
        _ => (ticket.clone(), "Open your ticket"),
    };
    let start = chrono::DateTime::from_timestamp_millis(event.event_start_ms);
    let end = chrono::DateTime::from_timestamp_millis(event.event_end_ms);
    // Bangkok time in both languages, as the subscriber announcement does: an
    // attendee reading "06:00 UTC" for a 13:00 meetup has to do sums.
    let when = match (event.time_tba, start) {
        (true, _) => "Time to be announced".into(),
        (false, Some(_)) => format!(
            "{} / {}",
            crate::subscribers::copy::when(event.event_start_ms, false),
            crate::subscribers::copy::when(event.event_start_ms, true)
        ),
        (false, None) => "See the event page for the time".into(),
    };
    let location = if *online {
        "Online — open your ticket for the session link"
    } else {
        &event.location
    };
    let mut text = format!(
        "Hi {},\n\n{title}: {}\nWhen: {when}\nWhere: {location}\n\n{action_label}: {action}\nYour ticket: {ticket}\n",
        clean(name),
        clean(&event.name)
    );
    let reason = reject_reason
        .filter(|_| *kind == NotificationKind::DepositRejected)
        .map(reject_reason_text);
    if let Some((en, th)) = reason {
        text.push_str(&format!("\nWhat to fix: {en}\nสิ่งที่ต้องแก้: {th}\n"));
    }
    let mut html = format!(
        "<h1>{}</h1><p>Hi {},</p><h2>{}</h2><p><strong>When:</strong> {}<br><strong>Where:</strong> {}</p>{}<p><a href=\"{}\">{}</a></p><p><a href=\"{}\">Your ticket</a></p>",
        escape(title),
        escape(name),
        escape(&event.name),
        escape(&when),
        escape(location),
        reason
            .map(|(en, th)| format!(
                "<p><strong>What to fix:</strong> {}<br>{}</p>",
                escape(en),
                escape(th)
            ))
            .unwrap_or_default(),
        escape(&action),
        escape(action_label),
        escape(&ticket)
    );
    if *kind != NotificationKind::Survey
        && !event.time_tba
        && let (Some(start), Some(end)) = (start, end)
        && end > start
    {
        let dates = format!(
            "{}/{}",
            start.format("%Y%m%dT%H%M%SZ"),
            end.format("%Y%m%dT%H%M%SZ")
        );
        let calendar = format!(
            "https://calendar.google.com/calendar/render?action=TEMPLATE&text={}&dates={}&details={}&location={}",
            urlencoding::encode(&event.name),
            urlencoding::encode(&dates),
            urlencoding::encode(&ticket),
            urlencoding::encode(location)
        );
        text.push_str(&format!("Add to calendar: {calendar}\n"));
        html.push_str(&format!(
            "<p><a href=\"{}\">Add to calendar</a></p>",
            escape(&calendar)
        ));
    }
    text.push_str("\nThis is an event service message from BeThere. Sign in with your registration account to open your ticket.");
    html.push_str("<p>This is an event service message from BeThere. Sign in with your registration account to open your ticket.</p>");
    Message {
        to: (*email).into(),
        subject: format!("{title} — {}", clean(&event.name)),
        text,
        html,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
