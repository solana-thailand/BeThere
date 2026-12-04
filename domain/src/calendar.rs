//! "Add to calendar" for one event: a Google Calendar link and an .ics file
//! (Apple Calendar, Outlook), shared by the event page and the ticket.
//!
//! Both used to send only the event name, so the saved entry had no date,
//! time or place. Times are written in UTC (`…Z`); every calendar shows them
//! in the viewer's own time zone.

use chrono::{DateTime, Utc};

/// What a calendar entry needs.
#[derive(Debug, Clone, Copy)]
pub struct CalendarEvent<'a> {
    pub name: &'a str,
    pub start_ms: i64,
    pub end_ms: i64,
    /// The time is not set yet: the entry becomes all-day on the start date.
    pub time_tba: bool,
    pub location: &'a str,
    /// The event page, so the entry links back.
    pub url: &'a str,
}

/// The entry's dates in calendar form: `YYYYMMDDTHHMMSSZ` for a timed event,
/// `YYYYMMDD` (end = next day) when the time is TBA. `None` when the start is
/// missing or unreadable; then no date is offered at all.
fn date_pair(ev: &CalendarEvent) -> Option<(String, String, bool)> {
    let start = DateTime::<Utc>::from_timestamp_millis(ev.start_ms).filter(|_| ev.start_ms > 0)?;
    match ev.time_tba {
        true => {
            let day = start.date_naive();
            let next = day.succ_opt()?;
            Some((
                day.format("%Y%m%d").to_string(),
                next.format("%Y%m%d").to_string(),
                true,
            ))
        }
        false => {
            // A missing or inverted end becomes start + 2 h, a typical meetup.
            let end = DateTime::<Utc>::from_timestamp_millis(ev.end_ms)
                .filter(|end| *end > start)
                .unwrap_or(start + chrono::Duration::hours(2));
            Some((
                start.format("%Y%m%dT%H%M%SZ").to_string(),
                end.format("%Y%m%dT%H%M%SZ").to_string(),
                false,
            ))
        }
    }
}

/// A Google Calendar "add event" link with title, dates, place and a link
/// back to the event page.
pub fn google_calendar_url(ev: &CalendarEvent) -> String {
    let mut url = format!(
        "https://calendar.google.com/calendar/render?action=TEMPLATE&text={}",
        urlencoding::encode(ev.name)
    );
    if let Some((start, end, _)) = date_pair(ev) {
        url.push_str(&format!("&dates={start}/{end}"));
    }
    if !ev.location.trim().is_empty() {
        url.push_str(&format!(
            "&location={}",
            urlencoding::encode(ev.location.trim())
        ));
    }
    if !ev.url.is_empty() {
        url.push_str(&format!("&details={}", urlencoding::encode(ev.url)));
    }
    url
}

/// Escape a text value for an .ics property (RFC 5545 §3.3.11).
fn ics_text(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
}

/// An .ics file for the event. `uid` must be stable for the event (the slug
/// works) so adding it twice updates rather than duplicates. `None` when
/// there is no start date to put in it.
pub fn ics_file(ev: &CalendarEvent, uid: &str) -> Option<String> {
    let (start, end, all_day) = date_pair(ev)?;
    let stamp = DateTime::<Utc>::from_timestamp_millis(ev.start_ms)?
        .format("%Y%m%dT%H%M%SZ")
        .to_string();
    let (dtstart, dtend) = match all_day {
        true => (
            format!("DTSTART;VALUE=DATE:{start}"),
            format!("DTEND;VALUE=DATE:{end}"),
        ),
        false => (format!("DTSTART:{start}"), format!("DTEND:{end}")),
    };
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//BeThere//Event//EN".to_string(),
        "BEGIN:VEVENT".to_string(),
        format!("UID:{}@bethere", ics_text(uid)),
        format!("DTSTAMP:{stamp}"),
        dtstart,
        dtend,
        format!("SUMMARY:{}", ics_text(ev.name)),
    ];
    if !ev.location.trim().is_empty() {
        lines.push(format!("LOCATION:{}", ics_text(ev.location.trim())));
    }
    if !ev.url.is_empty() {
        lines.push(format!("URL:{}", ev.url));
        lines.push(format!("DESCRIPTION:{}", ics_text(ev.url)));
    }
    lines.push("END:VEVENT".to_string());
    lines.push("END:VCALENDAR".to_string());
    Some(lines.join("\r\n") + "\r\n")
}
