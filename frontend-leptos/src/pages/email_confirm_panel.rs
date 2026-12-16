//! Plan 054: the "confirm your email" panel for a wallet session.
//!
//! After a wallet registration the mail is already on its way: the panel says
//! where it went, polls until the Confirm button in it is pressed (on any
//! device), and offers the six-digit code as a fallback. On the profile page
//! the person types the email first and sends the mail from here.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gloo_timers::future::TimeoutFuture;
use leptos::prelude::*;

use crate::api::{EmailConfirmCode, EmailConfirmSend, EmailConfirmSent, EmailConfirmStatus};
use crate::i18n::td_string;
use crate::locale::{fill, tr};

/// How often the open page asks whether the mail's button was pressed.
const POLL_MS: u32 = 4_000;
/// The worker issues a verified session for 15 minutes after a confirmation;
/// polling longer than that could never succeed.
const POLL_FOR_MS: u32 = 15 * 60_000;
/// Wait before "Send again" works.
const RESEND_AFTER_SECS: u32 = 60;

#[derive(Clone, Debug, PartialEq)]
enum Phase {
    /// Profile: type the email and send.
    Enter,
    /// The email is linked to another wallet; ask before replacing it.
    Replace(String),
    /// The mail went out: wait for the button, or take the code.
    Sent,
    Done,
}

/// `email`: the address the mail already went to (after registering), or
/// `None` to ask for one (profile).
#[component]
pub fn EmailConfirmPanel(#[prop(optional)] email: Option<String>) -> impl IntoView {
    let already_sent = email.is_some();
    let address = RwSignal::new(email.unwrap_or_default());
    let phase = RwSignal::new(match already_sent {
        true => Phase::Sent,
        false => Phase::Enter,
    });
    let code = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let resend_in = RwSignal::new(if already_sent { RESEND_AFTER_SECS } else { 0 });
    let resent = RwSignal::new(false);

    // Stop the timers when the panel goes away.
    let alive = Arc::new(AtomicBool::new(true));
    let alive_cleanup = Arc::clone(&alive);
    on_cleanup(move || alive_cleanup.store(false, Ordering::Relaxed));

    let finish = move |status: EmailConfirmStatus| {
        if let Some(token) = status.token.as_deref() {
            crate::auth::set_token(token);
        }
        phase.set(Phase::Done);
    };

    // Poll while waiting for the button in the mail.
    let alive_poll = Arc::clone(&alive);
    Effect::new(move |started: Option<bool>| {
        if started == Some(true) || phase.get() != Phase::Sent {
            return started.unwrap_or(false);
        }
        let alive = Arc::clone(&alive_poll);
        leptos::task::spawn_local(async move {
            let mut waited = 0;
            while waited < POLL_FOR_MS && alive.load(Ordering::Relaxed) {
                TimeoutFuture::new(POLL_MS).await;
                waited += POLL_MS;
                if phase.get_untracked() == Phase::Done {
                    return;
                }
                if let Ok(status) = crate::api::email_confirm_status().await
                    && status.confirmed
                {
                    finish(status);
                    return;
                }
            }
        });
        true
    });

    // The resend countdown.
    let alive_tick = Arc::clone(&alive);
    Effect::new(move |_| {
        if resend_in.get() == 0 {
            return;
        }
        let alive = Arc::clone(&alive_tick);
        leptos::task::spawn_local(async move {
            TimeoutFuture::new(1_000).await;
            if alive.load(Ordering::Relaxed) {
                resend_in.update(|s| *s = s.saturating_sub(1));
            }
        });
    });

    let send = move |replace: bool| {
        let email = address.get_untracked().trim().to_string();
        if email.is_empty() || busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            let body = EmailConfirmSend { email, replace };
            match crate::api::email_confirm_send(&body).await {
                Ok(EmailConfirmSent::Sent) => {
                    resent.set(phase.get_untracked() == Phase::Sent);
                    phase.set(Phase::Sent);
                    resend_in.set(RESEND_AFTER_SECS);
                }
                Ok(EmailConfirmSent::NeedsReplace { linked_wallet }) => {
                    phase.set(Phase::Replace(linked_wallet));
                }
                Ok(EmailConfirmSent::AlreadyConfirmed) => phase.set(Phase::Done),
                Err(e) => error.set(Some(e.user_text())),
            }
            busy.set(false);
        });
    };

    let submit_code = move || {
        let email = address.get_untracked().trim().to_string();
        let typed = code.get_untracked();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            let body = EmailConfirmCode { email, code: typed };
            match crate::api::email_confirm_code(&body).await {
                Ok(status) if status.confirmed => finish(status),
                Ok(_) => error.set(None),
                Err(e) => error.set(Some(e.user_text())),
            }
            busy.set(false);
        });
    };

    view! {
        <div class="email-confirm" aria-live="polite">
            <p class="email-confirm-title">{tr(|l| td_string!(l, profile.confirm_title))}</p>
            {move || match phase.get() {
                Phase::Done => view! {
                    <p class="email-confirm-done" role="status">{tr(|l| td_string!(l, profile.confirm_done))}</p>
                }.into_any(),
                Phase::Enter => view! {
                    <p class="email-confirm-text">{tr(|l| td_string!(l, profile.confirm_why))}</p>
                    <label class="email-confirm-label">
                        {tr(|l| td_string!(l, profile.confirm_email_label))}
                        <input
                            class="email-confirm-input"
                            type="email"
                            autocomplete="email"
                            prop:value=move || address.get()
                            on:input=move |ev| address.set(event_target_value(&ev))
                        />
                    </label>
                    <button class="btn btn-primary btn-sm" type="button" disabled=move || busy.get()
                        on:click=move |_| send(false)>
                        {tr(|l| td_string!(l, profile.confirm_send))}
                    </button>
                }.into_any(),
                Phase::Replace(wallet) => {
                    let question = tr(|l| td_string!(l, profile.confirm_replace_q));
                    view! {
                        <p class="email-confirm-text">{move || fill(question.get(), &[("wallet", wallet.as_str())])}</p>
                        <button class="btn btn-primary btn-sm" type="button" disabled=move || busy.get()
                            on:click=move |_| send(true)>
                            {tr(|l| td_string!(l, profile.confirm_replace_yes))}
                        </button>
                    }.into_any()
                }
                Phase::Sent => view! {
                    <p class="email-confirm-text">
                        {tr(|l| td_string!(l, profile.confirm_sent_to))}" "
                        <strong>{move || address.get()}</strong>". "
                        {tr(|l| td_string!(l, profile.confirm_press_button))}
                    </p>
                    <label class="email-confirm-label">
                        {tr(|l| td_string!(l, profile.confirm_or_code))}
                        <span class="email-confirm-code-row">
                            <input
                                class="email-confirm-input email-confirm-code"
                                type="text"
                                inputmode="numeric"
                                autocomplete="one-time-code"
                                maxlength="7"
                                pattern="[0-9 ]*"
                                prop:value=move || code.get()
                                on:input=move |ev| code.set(event_target_value(&ev))
                            />
                            <button class="btn btn-primary btn-sm" type="button"
                                disabled=move || busy.get() || code.get().chars().filter(char::is_ascii_digit).count() != 6
                                on:click=move |_| submit_code()>
                                {tr(|l| td_string!(l, profile.confirm_code_button))}
                            </button>
                        </span>
                    </label>
                    <p class="email-confirm-hint">
                        {move || match resent.get() {
                            true => tr(|l| td_string!(l, profile.confirm_resent)).get(),
                            false => tr(|l| td_string!(l, profile.confirm_check_spam)).get(),
                        }}
                        " "
                        <button class="btn-link" type="button"
                            disabled=move || busy.get() || (resend_in.get() > 0)
                            on:click=move |_| send(false)>
                            {move || match resend_in.get() {
                                0 => tr(|l| td_string!(l, profile.confirm_resend)).get().to_string(),
                                secs => fill(
                                    tr(|l| td_string!(l, profile.confirm_resend_wait)).get(),
                                    &[("secs", &secs.to_string())],
                                ),
                            }}
                        </button>
                    </p>
                }.into_any(),
            }}
            {move || error.get().map(|e| view! { <p class="email-confirm-error" role="alert">{e}</p> })}
        </div>
    }
}

/// What the success card shows a wallet session whose email is not proven:
/// the confirm panel when a mail went out, otherwise the plan 017 note.
pub fn after_wallet_registration(confirm_email: Option<String>) -> AnyView {
    match confirm_email {
        Some(email) => view! { <EmailConfirmPanel email=email /> }.into_any(),
        None => view! {
            <div class="email-confirm-note">
                <strong>{tr(|l| td_string!(l, event.heads_up))}" "</strong>
                {tr(|l| td_string!(l, event.wallet_not_linked))}
            </div>
        }
        .into_any(),
    }
}
