//! Name search in the scanner's manual box: fetch the roster, list the
//! matches, and hand the picked row to the normal lookup + check-in flow.

use leptos::prelude::*;

use crate::api;
use crate::components::{self, ToastType};
use crate::pages::door_search::{DepositNote, DoorMatch, is_name_query, search_roster};

/// Whether an empty result is worth a toast.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OnEmpty {
    Tell,
    /// The text was also tried as a booking code; that path reports.
    Silent,
}

/// Search the selected event's roster for `query` and publish the matches.
pub(super) fn start_name_search(
    query: String,
    on_empty: OnEmpty,
    event_id: Option<String>,
    set_matches: WriteSignal<Vec<DoorMatch>>,
    set_toast: WriteSignal<Option<components::ToastMessage>>,
) {
    let Some(event_id) = event_id.filter(|e| !e.is_empty()) else {
        components::show_toast(
            &set_toast,
            "Pick an event first, then search by name",
            ToastType::Warning,
        );
        return;
    };
    leptos::task::spawn_local(async move {
        match api::get_all_attendees(Some(&event_id)).await {
            Ok(data) => {
                let found = search_roster(&query, &data.attendees);
                if found.is_empty() && on_empty == OnEmpty::Tell {
                    components::show_toast(
                        &set_toast,
                        &format!("No one named \"{query}\" on this event's list"),
                        ToastType::Warning,
                    );
                }
                set_matches.set(found);
            }
            Err(e) => {
                log::warn!("[scanner] name search failed: {e}");
                // No connection: search the roster saved on this phone.
                let saved = super::offline::unreachable(&e)
                    .then(|| super::offline::search_snapshot(&event_id, &query))
                    .flatten()
                    .filter(|rows| !rows.is_empty());
                if let Some(rows) = saved {
                    set_matches.set(
                        rows.into_iter()
                            .map(|(api_id, name, checked_in)| DoorMatch {
                                api_id,
                                name,
                                email: String::new(),
                                checked_in,
                                deposit: DepositNote::SavedList,
                            })
                            .collect(),
                    );
                    return;
                }
                set_matches.set(Vec::new());
                components::show_toast(
                    &set_toast,
                    "Could not load the list to search. Check the connection and try again.",
                    ToastType::Error,
                );
            }
        }
    });
}

/// "Thanat" is six booking-code letters and also a name. The manual box tries
/// it as a code; this searches the roster as well, quietly, so the person is
/// still found when the code lookup says no.
pub(super) fn search_code_shaped_name(
    text: &str,
    event_id: Option<String>,
    set_matches: WriteSignal<Vec<DoorMatch>>,
    set_toast: WriteSignal<Option<components::ToastMessage>>,
) {
    let code_shaped = event_checkin_domain::models::attendee::DisplayCode::parse(text).is_ok();
    if code_shaped && is_name_query(text) {
        start_name_search(
            text.trim().to_string(),
            OnEmpty::Silent,
            event_id,
            set_matches,
            set_toast,
        );
    }
}

/// The matches as tap targets. Renders nothing when there are none.
pub(super) fn name_matches_view(
    matches: ReadSignal<Vec<DoorMatch>>,
    on_pick: impl Fn(String) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    view! {
        <div class="scanner-name-matches">
            {move || matches
                .get()
                .into_iter()
                .map(|m| {
                    let id = m.api_id.clone();
                    let status = match m.checked_in {
                        true => "already checked in",
                        false => m.deposit.label(),
                    };
                    view! {
                        <button
                            type="button"
                            class="scanner-name-match"
                            on:click=move |_| on_pick(id.clone())
                        >
                            <span class="scanner-name-match-name">{m.name}</span>
                            <span class="scanner-name-match-meta">{m.email} " · " {status}</span>
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}
