//! The reason an organizer picks when rejecting a THB slip.
//!
//! The attendee sees a sentence for it on their deposit page, so they can fix
//! the slip themselves instead of messaging the organizer to ask why. The
//! list is fixed (`SlipRejectReason`), never free text: the deposit status
//! endpoint is public.

use leptos::prelude::*;

use crate::api::SlipRejectReason;

/// The organizer's label. The admin screens are English-only; the attendee's
/// sentence lives in the locale files (`deposit.thb.reason_*`).
pub fn reason_label(reason: SlipRejectReason) -> &'static str {
    match reason {
        SlipRejectReason::WrongAmount => "Wrong amount",
        SlipRejectReason::WrongAccount => "Paid to another account",
        SlipRejectReason::Unreadable => "Can't read the slip",
        SlipRejectReason::NotASlip => "Not a transfer slip",
        SlipRejectReason::PaymentNotFound => "Transfer not in our account",
        SlipRejectReason::Duplicate => "Slip already used by someone else",
        SlipRejectReason::Other => "Other (ask them to contact you)",
    }
}

/// A reason dropdown with a cancel link, shown between the first and second
/// click on Reject. Reject stays disabled until a reason is picked.
#[component]
pub fn RejectReasonSelect(
    pick: RwSignal<Option<SlipRejectReason>>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    view! {
        <select
            class="admin-refund-form-select admin-reject-reason-select"
            aria-label="Reason the attendee will see"
            on:change=move |ev| {
                let value = event_target_value(&ev);
                pick.set((!value.is_empty()).then(|| SlipRejectReason::parse(&value)));
            }
        >
            <option value="" disabled=true selected=move || pick.get().is_none()>
                "Why? (the attendee sees this)"
            </option>
            {SlipRejectReason::ALL
                .into_iter()
                .map(|reason| {
                    view! {
                        <option value=reason.as_str() selected=move || pick.get() == Some(reason)>
                            {reason_label(reason)}
                        </option>
                    }
                })
                .collect_view()}
        </select>
        <button class="btn btn-outline btn-sm" on:click=move |_| on_cancel.run(())>
            "Cancel"
        </button>
    }
}
