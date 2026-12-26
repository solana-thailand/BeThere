//! `/confirm-email?t=` (plan 054): the page the Confirm button in the mail
//! opens. Nothing happens on load: mail scanners open links, and confirming
//! on load would bind a wallet to a stranger's email. The page shows what
//! would be confirmed; the person presses the button. No sign-in, any device.

use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::hooks::use_query_map;

use crate::api::{EmailLinkInfo, EmailLinkState};
use crate::i18n::td_string;
use crate::locale::{fill, tr};
use crate::pages::landing::frame::{SiteFrame, use_site_auth};

use super::doors::SitePage;

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Loading,
    Ask(EmailLinkInfo),
    Sending(EmailLinkInfo),
    Done,
    Failed(EmailLinkInfo),
    Closed(EmailLinkState),
}

#[component]
pub fn ConfirmEmailPage() -> impl IntoView {
    let (auth_state, _) = use_site_auth();
    let token = use_query_map().with_untracked(|q| q.get("t").unwrap_or_default());
    let step = RwSignal::new(Step::Loading);

    let token_info = token.clone();
    leptos::task::spawn_local(async move {
        let next = match crate::api::email_link_info(&token_info).await {
            Ok(info) if info.state == EmailLinkState::Open => Step::Ask(info),
            Ok(info) => Step::Closed(info.state),
            Err(_) => Step::Closed(EmailLinkState::Unknown),
        };
        step.set(next);
    });

    let confirm = move |info: EmailLinkInfo| {
        step.set(Step::Sending(info.clone()));
        let token = token.clone();
        leptos::task::spawn_local(async move {
            let next = match crate::api::email_link_confirm(&token).await {
                Ok(r) if r.confirmed => Step::Done,
                _ => Step::Failed(info),
            };
            step.set(next);
        });
    };

    view! {
        <Title text=tr(|l| td_string!(l, profile.confirm_title)) />
        <SiteFrame here=SitePage::Home auth_state=auth_state>
            <section class="lp-unsub">
                <div class="lp-wrap">
                    <h1 class="lp-h2">{tr(|l| td_string!(l, profile.confirm_page_title))}</h1>
                    {move || match step.get() {
                        Step::Loading => view! {
                            <p class="lp-lede">{tr(|l| td_string!(l, profile.confirm_loading))}</p>
                        }.into_any(),
                        Step::Done => view! {
                            <p class="lp-lede" role="status">{tr(|l| td_string!(l, profile.confirm_page_done))}</p>
                        }.into_any(),
                        Step::Closed(state) => view! {
                            <p class="lp-lede">{closed_text(state)}</p>
                        }.into_any(),
                        Step::Ask(info) => confirm_form(info, false, false, confirm.clone()),
                        Step::Sending(info) => confirm_form(info, true, false, confirm.clone()),
                        Step::Failed(info) => confirm_form(info, false, true, confirm.clone()),
                    }}
                </div>
            </section>
        </SiteFrame>
    }
}

fn closed_text(state: EmailLinkState) -> Signal<&'static str> {
    match state {
        EmailLinkState::Confirmed => tr(|l| td_string!(l, profile.confirm_page_used)),
        EmailLinkState::Expired => tr(|l| td_string!(l, profile.confirm_page_expired)),
        EmailLinkState::Open | EmailLinkState::Unknown => {
            tr(|l| td_string!(l, profile.confirm_page_unknown))
        }
    }
}

fn confirm_form(
    info: EmailLinkInfo,
    sending: bool,
    failed: bool,
    confirm: impl Fn(EmailLinkInfo) + Clone + 'static,
) -> AnyView {
    let replaces = info.replaces.clone().map(|wallet| {
        let line = tr(|l| td_string!(l, profile.confirm_page_replaces));
        view! {
            <p class="lp-lede" role="note">{move || fill(line.get(), &[("wallet", wallet.as_str())])}</p>
        }
    });
    let event = (!info.event_name.is_empty()).then(|| {
        let name = info.event_name.clone();
        view! {
            <dt>{tr(|l| td_string!(l, profile.confirm_page_event))}</dt>
            <dd>{name}</dd>
        }
    });
    let press = info.clone();
    view! {
        <dl class="lp-confirm-facts">
            {event}
            <dt>{tr(|l| td_string!(l, profile.confirm_page_email))}</dt>
            <dd>{info.email.clone()}</dd>
            <dt>{tr(|l| td_string!(l, profile.confirm_page_wallet))}</dt>
            <dd>{info.wallet.clone()}</dd>
        </dl>
        {replaces}
        <button
            class="lp-btn lp-btn-primary"
            type="button"
            disabled=sending
            on:click=move |_| confirm(press.clone())
        >
            {tr(|l| td_string!(l, profile.confirm_page_button))}
        </button>
        {failed.then(|| view! {
            <p class="lp-sub-error" role="alert">{tr(|l| td_string!(l, profile.confirm_page_unknown))}</p>
        })}
        <p class="lp-lede">{tr(|l| td_string!(l, profile.confirm_page_not_me))}</p>
    }
    .into_any()
}
