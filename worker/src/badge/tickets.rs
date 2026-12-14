//! Rows of `db::TICKETS_SQL` to the badge's tickets answer.

use event_checkin_domain::models::attendee::ParticipationType;
use event_checkin_domain::qr::build_checkin_url;

use super::db::TicketRow;
use super::wire::{self, BadgeTicket, TicketsAnswer};

/// In-person tickets for events that have not ended, one per event, at most
/// [`wire::MAX_TICKETS`], under [`wire::TICKETS_MAX_BYTES`].
pub fn tickets_answer(
    rows: &[TicketRow],
    server_url: &str,
    now_ms: i64,
    admin_key: Option<String>,
) -> TicketsAnswer {
    let mut tickets: Vec<BadgeTicket> = Vec::new();
    let mut slugs: Vec<&str> = Vec::new();
    for row in rows {
        if !ParticipationType::parse(&row.participation_type).is_in_person()
            || !wire::event_not_ended(row.start_ms, row.end_ms, now_ms)
            || row.attendee_id.is_empty()
            || slugs.contains(&row.slug.as_str())
        {
            continue;
        }
        slugs.push(&row.slug);
        tickets.push(BadgeTicket {
            event: wire::event_title(&row.name, &row.slug),
            date: wire::ticket_date(row.start_ms),
            time: wire::ticket_time(row.start_ms, row.end_ms, row.time_tba),
            place: wire::place_text(&row.place),
            scan_url: build_checkin_url(&row.attendee_id, server_url.trim_end_matches('/')),
            status: "approved".into(),
            tag: row.slug.clone(),
        });
    }
    wire::fit_tickets(
        TicketsAnswer {
            linked: true,
            tickets,
            admin_key,
        },
        wire::TICKETS_MAX_BYTES,
    )
}
