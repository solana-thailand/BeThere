//! The admin "Close out" section: counts, the lists that still need a
//! decision, and a paste box that turns the paper sign-in sheet into walk-ins.

use leptos::prelude::*;

use super::logic::{self, Person, WalkinDraft, WalkinLine};
use crate::api::{self, AttendeeListItem, WalkinRegisterRequest};
use crate::components::{self, ToastType};
use crate::utils::deposit_copy::THB_REFUND_WINDOW;

/// One list of people with the action it asks for. Renders nothing when empty.
fn task_list(
    title: &'static str,
    action: String,
    people: Vec<Person>,
    badge: &'static str,
) -> Option<AnyView> {
    if people.is_empty() {
        return None;
    }
    let count = people.len();
    Some(
        view! {
            <section class="close-out-list">
                <h4 class="close-out-list-title">
                    {title} " " <span class=badge>{count}</span>
                </h4>
                <p class="close-out-list-action">{action}</p>
                <div class="admin-cancel-scroll-list">
                    {people
                        .into_iter()
                        .map(|p| view! {
                            <div class="admin-cancel-queue-item">
                                <div class="admin-cancel-queue-left">
                                    <span class="admin-cancel-queue-name">{p.name}</span>
                                    <span class="admin-cancel-queue-wallet">{p.email}</span>
                                </div>
                            </div>
                        })
                        .collect_view()}
                </div>
            </section>
        }
        .into_any(),
    )
}

fn stat(value: usize, label: &'static str) -> impl IntoView {
    view! {
        <div class="admin-cancel-stat-card">
            <div class="admin-cancel-stat-value">{value}</div>
            <div class="admin-cancel-stat-label">{label}</div>
        </div>
    }
}

#[component]
pub fn CloseOut(
    attendees: ReadSignal<Vec<AttendeeListItem>>,
    active_event_id: ReadSignal<Option<String>>,
    set_toast: WriteSignal<Option<components::ToastMessage>>,
    set_refresh_counter: WriteSignal<u32>,
) -> impl IntoView {
    let summary = Memo::new(move |_| attendees.with(|rows| logic::summarize(rows)));

    // Paste box
    let (pasted, set_pasted) = signal(String::new());
    let (adding, set_adding) = signal(false);
    let (failed, set_failed) = signal(Vec::<String>::new());
    let parsed = Memo::new(move |_| {
        let text = pasted.get();
        attendees.with(|rows| logic::parse_walkins(&text, rows))
    });
    let to_add = move || logic::drafts(&parsed.get());

    let handle_add = move |_: web_sys::MouseEvent| {
        let Some(event_id) = active_event_id.get_untracked() else {
            return;
        };
        let batch: Vec<WalkinDraft> = logic::drafts(&parsed.get_untracked());
        if batch.is_empty() || adding.get_untracked() {
            return;
        }
        set_adding.set(true);
        set_failed.set(Vec::new());
        leptos::task::spawn_local(async move {
            let mut added = 0usize;
            let mut errors = Vec::new();
            // One at a time: each request writes D1 and the door limiter
            // counts them; a burst would only earn 429s.
            for draft in batch {
                let req = WalkinRegisterRequest {
                    event_id: event_id.clone(),
                    name: draft.name.clone(),
                    email: draft.email,
                    phone: None,
                    // These people were in the room; capacity is history now.
                    override_capacity: true,
                };
                match api::register_walkin(&req).await {
                    Ok(_) => added += 1,
                    Err(e) => {
                        log::warn!("[close-out] walk-in failed: {e}");
                        errors.push(format!("{}: {e}", draft.name));
                    }
                }
            }
            let (text, kind) = match errors.len() {
                0 => (format!("Added {added} walk-ins"), ToastType::Success),
                n => (
                    format!("Added {added}, {n} failed (listed below)"),
                    ToastType::Warning,
                ),
            };
            components::show_toast(&set_toast, &text, kind);
            if errors.is_empty() {
                set_pasted.set(String::new());
            }
            set_failed.set(errors);
            set_adding.set(false);
            // The roster is cached client-side; without this the reload
            // returns the list from before the walk-ins.
            api::invalidate_attendee_cache();
            set_refresh_counter.update(|c| *c += 1);
        });
    };

    view! {
        <div class="admin-escrow">
            <div class="admin-section-header close-out-header">
                <h3>"Close out"</h3>
                <p class="admin-section-subtitle">
                    "What is left after the event: deposits to return or keep, slips nobody checked, and people on the paper sheet who are not in the system. Nothing here changes a deposit; it tells you where to go."
                </p>
            </div>

            <Show
                when=move || active_event_id.get().is_some()
                fallback=|| view! { <div class="admin-empty-state">"Select an event to close it out."</div> }
            >
                {move || {
                    let s = summary.get();
                    let done = s.open_tasks() == 0;
                    view! {
                        <div class="admin-cancel-stats-grid">
                            {stat(s.expected, "On the list")}
                            {stat(s.came, "Came")}
                            {stat(s.walk_ins, "Walk-ins")}
                            {stat(s.no_show, "Did not come")}
                            {stat(s.open_tasks(), "Still to do")}
                        </div>
                        {done.then(|| view! {
                            <div class="admin-empty-state">"No deposit is waiting on you for this event."</div>
                        })}
                        {task_list(
                            "Did not come, deposit held",
                            format!("Agree with the organizer: refund it or keep it as credit for the next event. A THB refund is due {THB_REFUND_WINDOW}. Do it under Deposits."),
                            s.no_show_decide,
                            "badge badge-warning",
                        )}
                        {task_list(
                            "Did not come, slip not checked",
                            "Check the slip under Deposits first; if the money did arrive, it moves to the list above.".to_string(),
                            s.no_show_check_slip,
                            "badge badge-warning",
                        )}
                        {task_list(
                            "Came, slip not checked",
                            "They were here and their deposit cannot go back until someone verifies the slip under Deposits.".to_string(),
                            s.came_check_slip,
                            "badge badge-warning",
                        )}
                        {task_list(
                            "Came, refund due",
                            format!("Pay these back from the refund queue under Deposits. A THB refund is due {THB_REFUND_WINDOW}."),
                            s.came_refund,
                            "badge badge-success",
                        )}
                        {task_list(
                            "Came without a deposit",
                            "Nothing is owed. Listed so you can see who was let in without one.".to_string(),
                            s.came_no_deposit,
                            "badge badge-neutral",
                        )}
                        {task_list(
                            "Possible duplicates",
                            "The same name, wallet or contact under two emails. Check on the Attendance roster and remove the extra row.".to_string(),
                            s.duplicates,
                            "badge badge-neutral",
                        )}
                    }
                }}

                <section class="close-out-list">
                    <h4 class="close-out-list-title">"Add walk-ins from the paper sheet"</h4>
                    <p class="close-out-list-action">
                        "One person per line: a name, then an email if you have one. No email is fine; a placeholder that cannot receive mail is used. Each person is added as a checked-in walk-in, over capacity if needed."
                    </p>
                    <textarea
                        class="form-input close-out-paste"
                        rows=6
                        placeholder="Somchai Jaidee, somchai@example.com\nSuda Rakdee"
                        prop:value=move || pasted.get()
                        on:input=move |ev| set_pasted.set(event_target_value(&ev))
                        disabled=move || adding.get()
                    ></textarea>
                    <div class="admin-cancel-scroll-list">
                        {move || parsed
                            .get()
                            .into_iter()
                            .map(|line| match line {
                                WalkinLine::Add(d) => {
                                    let note = match d.placeholder {
                                        true => "placeholder email",
                                        false => "",
                                    };
                                    view! {
                                        <div class="admin-cancel-queue-item">
                                            <div class="admin-cancel-queue-left">
                                                <span class="admin-cancel-queue-name">{d.name}</span>
                                                <span class="admin-cancel-queue-wallet">{d.email} " " {note}</span>
                                            </div>
                                            <span class="badge badge-success">"will add"</span>
                                        </div>
                                    }
                                    .into_any()
                                }
                                WalkinLine::Skip { line, reason } => view! {
                                    <div class="admin-cancel-queue-item">
                                        <div class="admin-cancel-queue-left">
                                            <span class="admin-cancel-queue-name">{line}</span>
                                            <span class="admin-cancel-queue-wallet">{reason.label()}</span>
                                        </div>
                                        <span class="badge badge-neutral">"skipped"</span>
                                    </div>
                                }
                                .into_any(),
                            })
                            .collect_view()}
                    </div>
                    {move || failed
                        .get()
                        .into_iter()
                        .map(|line| view! { <p class="close-out-failed">{line}</p> })
                        .collect_view()}
                    <div class="admin-actions-row">
                        <button
                            class="btn btn-outline btn-sm"
                            on:click=handle_add
                            disabled=move || adding.get() || to_add().is_empty()
                        >
                            {move || match (adding.get(), to_add().len()) {
                                (true, _) => "Adding...".to_string(),
                                (false, n) => format!("Add {n} walk-ins"),
                            }}
                        </button>
                    </div>
                </section>
            </Show>
        </div>
    }
}
