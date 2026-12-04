//! "Add to calendar" used to send only the event name. These pin that the
//! Google link and the .ics file carry the date, time, place and a link back.

use event_checkin_domain::calendar::{CalendarEvent, google_calendar_url, ics_file};

// 12 Dec 2026, 13:00–17:00 Bangkok = 06:00–10:00 UTC.
const START: i64 = 1_797_055_200_000;
const END: i64 = 1_797_069_600_000;

fn event(time_tba: bool) -> CalendarEvent<'static> {
    CalendarEvent {
        name: "Cinema Prompt: AI Filmmaking, Meetup",
        start_ms: START,
        end_ms: END,
        time_tba,
        location: "FabCafe Bangkok; 3F",
        url: "https://bethere.example/e/cinema-prompt",
    }
}

#[test]
fn google_link_has_dates_place_and_link_back() {
    let url = google_calendar_url(&event(false));
    assert!(
        url.contains("&dates=20261212T060000Z/20261212T100000Z"),
        "{url}"
    );
    assert!(url.contains("&location=FabCafe%20Bangkok%3B%203F"), "{url}");
    assert!(
        url.contains("&details=https%3A%2F%2Fbethere.example%2Fe%2Fcinema-prompt"),
        "{url}"
    );
}

#[test]
fn time_tba_becomes_an_all_day_entry() {
    let url = google_calendar_url(&event(true));
    assert!(url.contains("&dates=20261212/20261213"), "{url}");
    let ics = ics_file(&event(true), "cinema-prompt").expect("ics");
    assert!(ics.contains("DTSTART;VALUE=DATE:20261212\r\n"), "{ics}");
}

#[test]
fn no_start_date_offers_no_date() {
    let mut ev = event(false);
    ev.start_ms = 0;
    assert!(!google_calendar_url(&ev).contains("&dates="));
    assert!(ics_file(&ev, "x").is_none());
}

#[test]
fn a_missing_end_defaults_to_two_hours() {
    let mut ev = event(false);
    ev.end_ms = 0;
    assert!(google_calendar_url(&ev).contains("/20261212T080000Z"));
}

#[test]
fn ics_escapes_text_and_uses_crlf() {
    let ics = ics_file(&event(false), "cinema-prompt").expect("ics");
    assert!(
        ics.contains("SUMMARY:Cinema Prompt: AI Filmmaking\\, Meetup\r\n"),
        "{ics}"
    );
    assert!(ics.contains("LOCATION:FabCafe Bangkok\\; 3F\r\n"), "{ics}");
    assert!(ics.contains("DTSTART:20261212T060000Z\r\n"));
    assert!(ics.contains("UID:cinema-prompt@bethere\r\n"));
    assert!(ics.ends_with("END:VCALENDAR\r\n"));
    assert!(!ics.replace("\r\n", "").contains('\n'), "bare LF in ics");
}
