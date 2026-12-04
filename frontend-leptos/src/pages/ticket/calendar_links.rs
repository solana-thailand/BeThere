//! "Add to calendar" on the ticket, plus the organization's calendar
//! subscribe link when the event has one.
//!
//! The entry carries the date, time and place, and links back to this ticket,
//! so opening it from the calendar on the day brings up the QR.

use event_checkin_domain::calendar::{CalendarEvent, google_calendar_url, ics_file};
use leptos::prelude::*;

use super::view_data::TicketViewData;
use crate::icons::{Icon, IconName};

/// The fields an "add to calendar" entry needs, taken from the ticket.
#[derive(Clone, Default)]
pub struct CalendarAdd {
    name: String,
    start_ms: i64,
    end_ms: i64,
    location: String,
    ticket_path: String,
    uid: String,
    /// Over, or no start date: offer nothing.
    hidden: bool,
}

impl CalendarAdd {
    pub fn from_view(v: &TicketViewData) -> Self {
        Self {
            name: v.event_name.clone(),
            start_ms: v.event_start_ms,
            end_ms: v.event_end_ms,
            // An online seat has no venue to go to.
            location: match v.is_online {
                true => String::new(),
                false => v.event_location.clone(),
            },
            ticket_path: format!(
                "/ticket/{}?event_id={}",
                urlencoding::encode(&v.api_id),
                urlencoding::encode(&v.event_id)
            ),
            uid: format!("{}-{}", v.event_id, v.api_id),
            hidden: v.event_over || v.event_start_ms <= 0,
        }
    }
}

/// The page origin (`https://host`), or "" outside a browser.
fn origin() -> String {
    web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_default()
}

#[component]
pub fn CalendarLinks(
    /// Google Calendar embed/subscribe URL from event config ("" = none).
    subscribe_url: String,
    /// This ticket's event, for the add-to-calendar entry.
    #[prop(optional)]
    add: Option<CalendarAdd>,
) -> impl IntoView {
    let add = add.filter(|a| !a.hidden);
    if subscribe_url.is_empty() && add.is_none() {
        return ().into_any();
    }

    let entry = add.map(|a| {
        let url = format!("{}{}", origin(), a.ticket_path);
        let ev = CalendarEvent {
            name: &a.name,
            start_ms: a.start_ms,
            end_ms: a.end_ms,
            time_tba: false,
            location: &a.location,
            url: &url,
        };
        let google = google_calendar_url(&ev);
        let ics = ics_file(&ev, &a.uid).map(|body| {
            format!(
                "data:text/calendar;charset=utf-8,{}",
                urlencoding::encode(&body)
            )
        });
        (google, ics)
    });

    view! {
        <div class="ticket-calendar-links">
            {entry.map(|(google, ics)| view! {
                <a href=google target="_blank" rel="noopener noreferrer" class="ticket-calendar-link">
                    <Icon icon=IconName::Calendar class="icon-sm" />
                    {crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.calendar_add_google))}
                </a>
                {ics.map(|href| view! {
                    <a href=href download="event.ics" class="ticket-calendar-link">
                        <Icon icon=IconName::Calendar class="icon-sm" />
                        {crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.calendar_add_ics))}
                    </a>
                })}
            })}
            {(!subscribe_url.is_empty()).then(|| view! {
                <a href=subscribe_url.clone() target="_blank" rel="noopener noreferrer" class="ticket-calendar-link">
                    <Icon icon=IconName::Calendar class="icon-sm" />
                    {crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.calendar))}
                </a>
            })}
        </div>
    }
    .into_any()
}
