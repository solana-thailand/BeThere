//! Scanner glue for the offline door (`pages::door_offline` has the rules):
//! keeps a roster snapshot and the offline check-in queue in localStorage,
//! sends the queue when the server answers again, and renders the card staff
//! see when a scan had to be judged from the snapshot.

use leptos::prelude::*;

use crate::api::{self, ApiError};
use crate::components::{self, ToastType};
use crate::pages::door_offline::{
    Queue, QueuedCheckIn, Snapshot, SyncOutcome, Verdict, should_fall_back, sync_outcome, verdict,
};

use super::interop::{feedback_error_js, feedback_success_js, feedback_warning_js};
use super::state::CheckInState;

const SNAPSHOT_KEY: &str = "bethere_door_snapshot_v1";
const QUEUE_KEY: &str = "bethere_door_queue_v1";

/// How often the background loop wakes to send the queue.
const TICK_MS: u32 = 15_000;
/// The snapshot is refreshed every this many ticks (3 minutes).
const SNAPSHOT_EVERY_TICKS: u32 = 12;

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()
        .and_then(|w| w.local_storage().ok())
        .flatten()
}

fn load<T: serde::de::DeserializeOwned>(key: &str) -> Option<T> {
    let raw = storage()?.get_item(key).ok().flatten()?;
    serde_json::from_str(&raw).ok()
}

fn save<T: serde::Serialize>(key: &str, value: &T) {
    let (Some(store), Ok(json)) = (storage(), serde_json::to_string(value)) else {
        return;
    };
    if let Err(e) = store.set_item(key, &json) {
        log::warn!("[door] could not save {key}: {e:?}");
    }
}

fn load_queue() -> Queue {
    load(QUEUE_KEY).unwrap_or_default()
}

/// Whether a failed request should be answered from the snapshot.
pub(super) fn unreachable(err: &ApiError) -> bool {
    err.is_network() || should_fall_back(err.status)
}

/// A scan judged from the snapshot because the server could not be asked.
#[derive(Clone)]
pub(super) struct OfflineCard {
    pub verdict: Verdict,
    pub id: String,
    pub event_id: String,
    /// Minutes since the snapshot was taken.
    pub age_min: u32,
    pub stale: bool,
}

/// The offline door's live state, shared by the scanner page.
#[derive(Clone, Copy)]
pub(super) struct Door {
    /// Check-ins waiting to be sent.
    pending: RwSignal<usize>,
    /// Check-ins the server refused when they were finally sent.
    refused: RwSignal<Vec<String>>,
}

impl Door {
    /// Start the background loop: keep the snapshot of the selected event
    /// fresh and send queued check-ins. It ends when the page unmounts.
    pub(super) fn start(
        active_event_id: ReadSignal<Option<String>>,
        set_toast: WriteSignal<Option<components::ToastMessage>>,
    ) -> Door {
        let door = Door {
            pending: RwSignal::new(load_queue().len()),
            refused: RwSignal::new(Vec::new()),
        };
        // Snapshot at once when an event is selected or changed: the phone
        // may lose its connection seconds after the scanner opens.
        Effect::new(move |_| {
            if let Some(event_id) = active_event_id.get().filter(|e| !e.is_empty()) {
                leptos::task::spawn_local(async move {
                    refresh_snapshot(&event_id).await;
                });
            }
        });
        leptos::task::spawn_local(async move {
            let mut tick = 1u32;
            // `try_get_untracked` is `None` once the page is gone.
            while let Some(event_id) = active_event_id.try_get_untracked() {
                door.flush(set_toast).await;
                let event_id = event_id.unwrap_or_default();
                if tick.is_multiple_of(SNAPSHOT_EVERY_TICKS) && !event_id.is_empty() {
                    refresh_snapshot(&event_id).await;
                }
                tick = tick.wrapping_add(1);
                gloo_timers::future::TimeoutFuture::new(TICK_MS).await;
            }
        });
        door
    }

    /// Record that staff let someone in while the server was unreachable.
    fn enqueue(self, event_id: &str, id: &str, name: &str) {
        let mut queue = load_queue();
        queue.push(QueuedCheckIn {
            event_id: event_id.to_string(),
            id: id.to_string(),
            name: name.to_string(),
            at_ms: js_sys::Date::now(),
        });
        save(QUEUE_KEY, &queue);
        let _ = self.pending.try_set(queue.len());
    }

    /// Try to send every queued check-in once.
    async fn flush(self, set_toast: WriteSignal<Option<components::ToastMessage>>) {
        let queued = load_queue().items;
        if queued.is_empty() {
            return;
        }
        let mut sent = 0usize;
        for item in queued {
            let result = api::check_in(&item.id, Some(&item.event_id), false).await;
            let error = result.as_ref().err().map(|e| match e.is_network() {
                true => (0, e.message.as_str()),
                false => (e.status, e.message.as_str()),
            });
            match sync_outcome(error) {
                SyncOutcome::Done => sent += 1,
                // The server is still away: the rest would fail the same way.
                SyncOutcome::Retry => break,
                SyncOutcome::Refused => {
                    let reason = error.map(|(_, m)| m).unwrap_or_default();
                    log::warn!("[door] queued check-in refused: {reason}");
                    let _ = self
                        .refused
                        .try_update(|r| r.push(format!("{}: {reason}", item.name)));
                }
            }
            // Re-read before writing: staff may have queued another meanwhile.
            let mut queue = load_queue();
            queue.remove(&item.event_id, &item.id);
            save(QUEUE_KEY, &queue);
            let _ = self.pending.try_set(queue.len());
        }
        if sent > 0 {
            api::invalidate_attendee_cache();
            components::show_toast(
                &set_toast,
                &match sent {
                    1 => "1 offline check-in recorded".to_string(),
                    n => format!("{n} offline check-ins recorded"),
                },
                ToastType::Success,
            );
        }
    }

    /// A lookup failed because the server could not be reached: answer from
    /// the snapshot. Returns false when the snapshot does not know the id, so
    /// the caller shows its own "no connection" card.
    pub(super) fn fall_back(
        id: &str,
        event_id: Option<&str>,
        set_state: WriteSignal<CheckInState>,
    ) -> bool {
        let Some(event_id) = event_id.filter(|e| !e.is_empty()) else {
            return false;
        };
        let snapshot: Option<Snapshot> = load(SNAPSHOT_KEY);
        let verdict = verdict(snapshot.as_ref(), &load_queue(), event_id, id);
        let (Some(snapshot), false) = (snapshot, verdict == Verdict::Unknown) else {
            return false;
        };
        let now = js_sys::Date::now();
        match verdict {
            Verdict::LetIn { .. } => {}
            Verdict::AlreadyIn { .. } | Verdict::AlreadyQueued { .. } => feedback_warning_js(),
            _ => feedback_error_js(),
        }
        set_state.set(CheckInState::Offline(OfflineCard {
            verdict,
            id: id.to_string(),
            event_id: event_id.to_string(),
            age_min: ((now - snapshot.taken_at_ms).max(0.0) / 60_000.0) as u32,
            stale: snapshot.is_stale(now),
        }));
        true
    }

    /// The check-in POST failed after an online lookup. If the server was
    /// unreachable, keep the check-in on the phone instead of losing it.
    /// Returns true when it was queued.
    pub(super) fn keep_failed_check_in(
        self,
        err: &ApiError,
        event_id: Option<&str>,
        id: &str,
        name: &str,
        set_state: WriteSignal<CheckInState>,
        set_toast: WriteSignal<Option<components::ToastMessage>>,
    ) -> bool {
        let Some(event_id) = event_id.filter(|e| !e.is_empty() && unreachable(err)) else {
            return false;
        };
        self.enqueue(event_id, id, name);
        feedback_success_js();
        set_state.set(CheckInState::Idle);
        components::show_toast(&set_toast, &saved_toast(name), ToastType::Warning);
        true
    }
}

fn saved_toast(name: &str) -> String {
    format!("{name}: saved on this phone. It is recorded when the connection is back.")
}

/// Fetch the roster and store its snapshot. A failed fetch keeps the old one.
async fn refresh_snapshot(event_id: &str) {
    match api::get_all_attendees(Some(event_id)).await {
        Ok(data) => {
            let snapshot = Snapshot::from_roster(event_id, js_sys::Date::now(), &data.attendees);
            save(SNAPSHOT_KEY, &snapshot);
        }
        Err(e) => log::warn!("[door] roster snapshot not refreshed: {e}"),
    }
}

/// Names from the snapshot for the manual box when the roster cannot be
/// fetched. `None` when there is no snapshot for this event.
pub(super) fn search_snapshot(event_id: &str, query: &str) -> Option<Vec<(String, String, bool)>> {
    let snapshot: Snapshot = load(SNAPSHOT_KEY)?;
    (snapshot.event_id == event_id).then(|| {
        snapshot
            .search(query)
            .into_iter()
            .map(|r| (r.id.clone(), r.name.clone(), r.checked_in))
            .collect()
    })
}

/// "3 waiting to sync" under the session line; nothing when all is sent.
pub(super) fn pending_pill(door: Door) -> impl IntoView {
    let has_pending = move || door.pending.get() > 0;
    view! {
        <Show when=has_pending fallback=|| ()>
            <p class="scanner-offline-pill">
                {move || match door.pending.get() {
                    1 => "1 check-in saved on this phone, waiting for a connection".to_string(),
                    n => format!("{n} check-ins saved on this phone, waiting for a connection"),
                }}
            </p>
        </Show>
        {move || door
            .refused
            .get()
            .into_iter()
            .map(|line| view! { <p class="scanner-offline-pill scanner-offline-refused">"Not recorded: " {line}</p> })
            .collect_view()}
    }
}

/// The card for a scan judged from the snapshot.
pub(super) fn offline_overlay<R>(
    check_in_state: ReadSignal<CheckInState>,
    door: Door,
    set_toast: WriteSignal<Option<components::ToastMessage>>,
    on_reset: R,
) -> impl IntoView
where
    R: Fn(web_sys::MouseEvent) + Copy + Send + Sync + 'static,
{
    move || {
        let CheckInState::Offline(card) = check_in_state.get() else {
            return ().into_any();
        };
        let (class, title, name, detail, detail_th) = match card.verdict.clone() {
            Verdict::LetIn { name } => (
                "result-warning",
                "No connection: on the list",
                name,
                "You can let them in. The check-in is saved on this phone and recorded when the connection is back.",
                "เน็ตหลุด แต่มีชื่อในรายชื่อ ให้เข้าได้ ระบบจะบันทึกเมื่อเน็ตกลับมา",
            ),
            Verdict::AlreadyIn { name } => (
                "result-warning",
                "No connection: already checked in",
                name,
                "The saved list had this ticket checked in already.",
                "รายชื่อที่บันทึกไว้ระบุว่าบัตรนี้เช็กอินแล้ว",
            ),
            Verdict::AlreadyQueued { name } => (
                "result-warning",
                "Already let in on this phone",
                name,
                "This ticket was let in here while offline and is waiting to be recorded.",
                "บัตรนี้ให้เข้าจากเครื่องนี้แล้ว รอบันทึกเมื่อเน็ตกลับมา",
            ),
            Verdict::NotApproved { name } => (
                "result-error",
                "No connection: not approved",
                name,
                "The saved list has this registration as not approved.",
                "รายชื่อที่บันทึกไว้ระบุว่ายังไม่อนุมัติ",
            ),
            Verdict::NotOnSite { name } => (
                "result-error",
                "No connection: online ticket",
                name,
                "The saved list has this person registered for the online track.",
                "รายชื่อที่บันทึกไว้ระบุว่าลงทะเบียนแบบออนไลน์",
            ),
            Verdict::Unknown => ("result-error", "No connection", String::new(), "", ""),
        };
        let age = match (card.stale, card.age_min) {
            (true, m) => format!(
                "The list was saved {m} min ago, so it may be out of date. Another phone may have checked this ticket in since."
            ),
            (false, m) => format!(
                "List saved {m} min ago. Another phone may have checked this ticket in since."
            ),
        };
        let can_let_in = matches!(card.verdict, Verdict::LetIn { .. });
        let let_in_name = name.clone();
        let on_let_in = move |ev: web_sys::MouseEvent| {
            door.enqueue(&card.event_id, &card.id, &let_in_name);
            feedback_success_js();
            components::show_toast(&set_toast, &saved_toast(&let_in_name), ToastType::Warning);
            on_reset(ev);
        };
        view! {
            <div>
                <div class=class>
                    <h2>{title}</h2>
                    <div class="result-details">
                        <p class="scanner-attendee-name">{name}</p>
                        <p>{detail}</p>
                        <p>{detail_th}</p>
                        <p>{age}</p>
                    </div>
                </div>
                {can_let_in.then(|| view! {
                    <button class="btn btn-primary btn-block scanner-mt-1" on:click=on_let_in>
                        "Let in, record later"
                    </button>
                })}
                <button class="btn btn-outline btn-block scanner-mt-1" on:click=on_reset>
                    {if can_let_in { "Cancel" } else { "Scan Another" }}
                </button>
            </div>
        }
        .into_any()
    }
}
