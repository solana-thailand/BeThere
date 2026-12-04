//! Ask for the real full name the venue needs (migration 0069).
//!
//! Shown on an in-person ticket when the event turned on "real name for
//! venue entry" and this person has not given one yet: typically someone who
//! registered before the organizer turned it on. Saving needs the Google
//! session they registered with (`POST /api/my-registration/{slug}/legal-name`).

use event_checkin_domain::models::attendee::{LegalNameError, normalize_legal_name};
use leptos::prelude::*;

use crate::api;
use crate::icons::{Icon, IconName};

#[derive(Clone, Copy)]
enum CardState {
    Idle,
    Saving,
    Saved,
    /// A message from the locale files, shown under the input.
    Failed(fn(crate::i18n::Locale) -> &'static str),
}

fn invalid_msg(e: LegalNameError) -> fn(crate::i18n::Locale) -> &'static str {
    match e {
        LegalNameError::InvalidCharacters => {
            |l| crate::i18n::td_string!(l, event.err_legal_name_invalid)
        }
        _ => |l| crate::i18n::td_string!(l, event.err_legal_name_required),
    }
}

#[component]
pub fn LegalNameCard(slug: String) -> impl IntoView {
    let (value, set_value) = signal(String::new());
    let (state, set_state) = signal(CardState::Idle);
    let slug = StoredValue::new(slug);

    let save = move || {
        let name = match normalize_legal_name(&value.get_untracked()) {
            Ok(name) => name,
            Err(e) => {
                set_state.set(CardState::Failed(invalid_msg(e)));
                return;
            }
        };
        set_state.set(CardState::Saving);
        leptos::task::spawn_local(async move {
            let outcome = api::save_my_legal_name(&slug.get_value(), &name).await;
            set_state.set(match outcome {
                Ok(_) => CardState::Saved,
                Err(e) if e.status == 401 || e.status == 404 => {
                    CardState::Failed(|l| crate::i18n::td_string!(l, ticket.legal_name.err_signin))
                }
                Err(e) => {
                    log::warn!("[legal_name_card] save failed: {e}");
                    CardState::Failed(|l| crate::i18n::td_string!(l, ticket.legal_name.err_generic))
                }
            });
        });
    };

    view! {
        <div class="ticket-action-card ticket-action-card--legal-name" id="ticket-legal-name">
            <div class="ticket-action-icon">
                <Icon icon=IconName::User class="icon-sm" />
            </div>
            <div>
                <div class="ticket-action-title">
                    {crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.legal_name.title))}
                </div>
                {move || match state.get() {
                    CardState::Saved => view! {
                        <div class="ticket-action-desc">
                            <Icon icon=IconName::Check class="icon-sm" />
                            " "
                            {crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.legal_name.saved))}
                        </div>
                    }.into_any(),
                    current => view! {
                        <div class="ticket-action-desc">
                            {crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.legal_name.body))}
                        </div>
                        <input
                            type="text"
                            autocomplete="name"
                            class="form-input dep-input u-mt-xs"
                            placeholder=crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.legal_name.placeholder))
                            prop:value=move || value.get()
                            on:input=move |ev| {
                                set_value.set(event_target_value(&ev));
                                set_state.set(CardState::Idle);
                            }
                        />
                        {match current {
                            CardState::Failed(msg) => view! {
                                <div class="ticket-action-desc ticket-action-title-danger" role="alert">
                                    {crate::locale::tr(msg)}
                                </div>
                            }.into_any(),
                            _ => ().into_any(),
                        }}
                        <button
                            class="btn btn-primary btn-sm ticket-action-btn u-mt-xs"
                            disabled=move || matches!(state.get(), CardState::Saving)
                            on:click=move |_| save()
                        >
                            {move || match state.get() {
                                CardState::Saving => crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.legal_name.saving)),
                                _ => crate::locale::tr(|l| crate::i18n::td_string!(l, ticket.legal_name.save)),
                            }}
                        </button>
                    }.into_any(),
                }}
            </div>
        </div>
    }
}
