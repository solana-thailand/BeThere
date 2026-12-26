//! Postpone or cancel an event whose deposits sit in the on-chain escrow
//! (.issues/199). The organizer's wallet signs `reschedule_event` /
//! `cancel_event`; the Worker then reads the escrow back from chain and only
//! then moves the event (`/escrow/confirm-*`). Shown in Admin → Escrow.

use leptos::prelude::*;

use crate::api;
use crate::components::{self, ToastType};
use crate::pages::escrow_init::{
    check_wallet_cluster, sign_and_send_tx_js, simulate_transaction_js,
};
use crate::pages::event_form::{format_datetime_local, parse_date_to_ms};

/// The confirm call retries while the chain catches up (409 = not visible yet).
const CONFIRM_TRIES: u32 = 8;
const CONFIRM_DELAY_MS: u32 = 2_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Postpone,
    Cancel,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Postpone => "Postpone",
            Self::Cancel => "Cancel event",
        }
    }
}

/// Sign `transaction` with the connected wallet after the cluster check and a
/// simulation. `Ok(signature)` once the wallet reports it sent.
async fn sign(wallet: &str, transaction: &str) -> Result<String, String> {
    let cluster = crate::utils::get_cluster();
    check_wallet_cluster(wallet, &cluster)
        .await
        .map_err(|e| e.message(crate::i18n::Locale::en))?;
    if let Ok(sim) = simulate_transaction_js(wallet, transaction).await
        && !sim.ok
    {
        return Err(format!(
            "Transaction would fail: {}",
            sim.error.unwrap_or_else(|| "simulation failed".into())
        ));
    }
    match sign_and_send_tx_js(wallet, transaction).await {
        crate::wallet_error::WalletResult::Success(sig) => Ok(sig),
        crate::wallet_error::WalletResult::Error(e) => Err(
            crate::wallet_error::user_friendly_message(&e, crate::i18n::Locale::en),
        ),
        crate::wallet_error::WalletResult::UnknownFailure => Err("transaction failed".into()),
    }
}

async fn confirm(
    kind: Kind,
    req: Option<api::RescheduleRequest>,
    event_id: String,
) -> Result<api::ScheduleConfirmed, String> {
    let mut last = String::new();
    for _ in 0..CONFIRM_TRIES {
        let result = match (kind, &req) {
            (Kind::Postpone, Some(r)) => api::confirm_reschedule(r).await,
            _ => {
                api::confirm_cancel(&api::EventOnly {
                    event_id: event_id.clone(),
                })
                .await
            }
        };
        match result {
            Ok(done) => return Ok(done),
            Err(e) if e.status == 409 => {
                last = e.message;
                gloo_timers::future::TimeoutFuture::new(CONFIRM_DELAY_MS).await;
            }
            Err(e) => return Err(e.message),
        }
    }
    Err(format!(
        "{last} (the transaction is on chain; press the button again later to record it)"
    ))
}

#[component]
pub fn EscrowSchedulePanel(
    event_id: ReadSignal<Option<String>>,
    wallet_name: ReadSignal<String>,
    escrow_status: ReadSignal<api::EscrowStatus>,
    set_toast: WriteSignal<Option<components::ToastMessage>>,
) -> impl IntoView {
    let new_start = RwSignal::new(String::new());
    let new_end = RwSignal::new(String::new());
    let busy = RwSignal::new(None::<Kind>);
    let confirm_cancel = RwSignal::new(false);
    let result = RwSignal::new(None::<Result<String, String>>);

    // Prefill with the event's current times.
    Effect::new(move |_| {
        let Some(id) = event_id.get() else { return };
        result.set(None);
        confirm_cancel.set(false);
        leptos::task::spawn_local(async move {
            if let Ok(d) = api::get_event_detail(&id).await {
                new_start.set(format_datetime_local(d.event.event_start_ms));
                new_end.set(format_datetime_local(d.event.event_end_ms));
            }
        });
    });

    let run = move |kind: Kind| {
        let Some(id) = event_id.get_untracked() else {
            return;
        };
        let wallet = wallet_name.get_untracked();
        let req = match kind {
            Kind::Postpone => {
                let (Some(start), Some(end)) = (
                    parse_date_to_ms(&new_start.get_untracked()),
                    parse_date_to_ms(&new_end.get_untracked()),
                ) else {
                    result.set(Some(Err("Enter the new start and end".into())));
                    return;
                };
                Some(api::RescheduleRequest {
                    event_id: id.clone(),
                    new_start_ms: start,
                    new_end_ms: end,
                })
            }
            Kind::Cancel => None,
        };
        busy.set(Some(kind));
        result.set(None);
        leptos::task::spawn_local(async move {
            let built = match &req {
                Some(r) => api::reschedule_event(r).await,
                None => {
                    api::cancel_event(&api::EventOnly {
                        event_id: id.clone(),
                    })
                    .await
                }
            };
            let outcome = match built {
                Err(e) => Err(e.message),
                Ok(tx) => match sign(&wallet, &tx.transaction).await {
                    Err(e) => Err(e),
                    Ok(sig) => confirm(kind, req, id).await.map(|done| {
                        format!(
                            "{} recorded: {} to {} (tx {})",
                            kind.label(),
                            crate::utils::format_event_datetime(done.event_start_ms),
                            crate::utils::format_event_datetime(done.event_end_ms),
                            &sig[..16.min(sig.len())]
                        )
                    }),
                },
            };
            match &outcome {
                Ok(msg) => components::show_toast(&set_toast, msg, ToastType::Success),
                Err(msg) => components::show_toast(&set_toast, msg, ToastType::Error),
            }
            result.set(Some(outcome));
            busy.set(None);
            confirm_cancel.set(false);
        });
    };

    let can_postpone = move || escrow_status.get() == api::EscrowStatus::Initialized;
    let can_cancel = move || {
        matches!(
            escrow_status.get(),
            api::EscrowStatus::Initialized | api::EscrowStatus::Deactivated
        )
    };

    view! {
        <Show when=move || can_postpone() || can_cancel() fallback=|| ()>
            <div class="panel-box admin-escrow-info-mt">
                <div class="panel-title">"Postpone or cancel"</div>
                <Show when=can_postpone fallback=|| ()>
                    <div class="hint-text">
                        "Moves the escrow's end on chain and keeps the refund window the same length. "
                        "Only before the current end."
                    </div>
                    <div class="flex-wrap-row">
                        <label>"New start "
                            <input type="datetime-local" prop:value=move || new_start.get()
                                on:input=move |ev| new_start.set(event_target_value(&ev)) />
                        </label>
                        <label>"New end "
                            <input type="datetime-local" prop:value=move || new_end.get()
                                on:input=move |ev| new_end.set(event_target_value(&ev)) />
                        </label>
                        <button class="btn-primary" disabled=move || busy.get().is_some()
                            on:click=move |_| run(Kind::Postpone)>
                            {move || match busy.get() {
                                Some(Kind::Postpone) => "Postponing...",
                                _ => "Postpone on chain",
                            }}
                        </button>
                    </div>
                </Show>
                <Show when=can_cancel fallback=|| ()>
                    <div class="hint-text admin-escrow-info-mt">
                        "Cancel: every deposit becomes refundable now, nothing can be forfeited, and new deposits stop. It cannot be undone."
                    </div>
                    <Show when=move || confirm_cancel.get() fallback=move || view! {
                        <button class="btn btn-outline" disabled=move || busy.get().is_some()
                            on:click=move |_| confirm_cancel.set(true)>
                            "Cancel event..."
                        </button>
                    }>
                        <div class="flex-wrap-row">
                            <button class="btn-danger" disabled=move || busy.get().is_some()
                                on:click=move |_| run(Kind::Cancel)>
                                {move || match busy.get() {
                                    Some(Kind::Cancel) => "Cancelling...",
                                    _ => "Yes, cancel on chain",
                                }}
                            </button>
                            <button class="btn btn-outline" on:click=move |_| confirm_cancel.set(false)>
                                "Keep the event"
                            </button>
                        </div>
                    </Show>
                </Show>
                {move || result.get().map(|r| match r {
                    Ok(msg) => view! { <div class="escrow-result escrow-result-success">{msg}</div> }.into_any(),
                    Err(msg) => view! { <div class="escrow-result escrow-result-error">{msg}</div> }.into_any(),
                })}
            </div>
        </Show>
    }
}
