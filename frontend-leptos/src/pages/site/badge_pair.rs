//! `/badge/pair/:code`: the QR a Solana badge shows to link itself to this
//! account (the badge app `bethere`; worker `handlers::badge`). Signed in with
//! Google, as `/me/record`; nothing links until the person presses the button.
//! [`LinkedBadges`] lists the account's badges with Unlink, on `/profile`.

use leptos::prelude::*;
use leptos_meta::Title;
use leptos_router::hooks::use_params_map;
use serde::Deserialize;

use crate::i18n::{t_string, td_string, use_i18n};
use crate::locale::{fill, tr};
use crate::pages::landing::AuthState;
use crate::pages::landing::frame::{SiteFrame, use_site_auth};

use super::doors::SitePage;

#[derive(Clone, Debug, Default, Deserialize)]
struct PairingView {
    code: String,
    badge_id: String,
    email: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Linked {
    #[allow(dead_code)]
    badge_id: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct LinkedBadge {
    badge_id: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Ask,
    Sending,
    Done,
    Gone,
    Failed,
}

#[component]
pub fn BadgePairPage() -> impl IntoView {
    let (auth_state, _) = use_site_auth();
    let code = use_params_map().with_untracked(|p| p.get("code").unwrap_or_default());
    let next = format!("/login?next=/badge/pair/{}", urlencoding::encode(&code));
    view! {
        <Title text=tr(|l| td_string!(l, profile.badge_pair_page)) />
        <SiteFrame here=SitePage::Home auth_state=auth_state>
            <section class="lp-unsub">
                <div class="lp-wrap">
                    <h1 class="lp-h2">{tr(|l| td_string!(l, profile.badge_pair_title))}</h1>
                    {move || match auth_state.get() {
                        AuthState::Checking => ().into_any(),
                        AuthState::SignedIn(_) => view! { <PairBody code=code.clone() /> }.into_any(),
                        _ => view! {
                            <p class="lp-lede">{tr(|l| td_string!(l, profile.badge_pair_signin))}</p>
                            <a class="lp-btn lp-btn-primary" href=next.clone()>
                                {tr(|l| td_string!(l, profile.badge_pair_signin_cta))}
                            </a>
                        }.into_any(),
                    }}
                </div>
            </section>
        </SiteFrame>
    }
}

#[component]
fn PairBody(code: String) -> impl IntoView {
    let i18n = use_i18n();
    let path = format!("/badge/pair/{}", urlencoding::encode(&code));
    let view_path = path.clone();
    let pairing = LocalResource::new(move || {
        let p = view_path.clone();
        async move { crate::api::api_get_json_if_signed_in::<PairingView>(&p).await }
    });
    let step = RwSignal::new(Step::Ask);
    let confirm = move |_| {
        step.set(Step::Sending);
        let p = path.clone();
        leptos::task::spawn_local(async move {
            let next = match crate::api::api_post_json::<Linked>(&p, &serde_json::json!({})).await {
                Ok(_) => Step::Done,
                Err(e) if e.status == 410 || e.status == 404 => Step::Gone,
                Err(_) => Step::Failed,
            };
            step.set(next);
        });
    };
    move || {
        match (pairing.get(), step.get()) {
        (None, _) => ().into_any(),
        (_, Step::Done) => view! {
            <p class="lp-lede">{tr(|l| td_string!(l, profile.badge_pair_done))}</p>
            <p><a href="/profile">{tr(|l| td_string!(l, profile.badges))}</a></p>
        }
        .into_any(),
        (Some(None), _) | (_, Step::Gone) => view! {
            <p class="lp-sub-error" role="alert">{tr(|l| td_string!(l, profile.badge_pair_gone))}</p>
        }
        .into_any(),
        (Some(Some(p)), s) => {
            let ask = move || {
                fill(
                    t_string!(i18n, profile.badge_pair_ask),
                    &[("badge", &p.badge_id), ("email", &p.email)],
                )
            };
            view! {
                <p class="lp-lede">{ask}</p>
                <p class="lp-lede"><strong>{p.code.clone()}</strong></p>
                <button
                    class="lp-btn lp-btn-primary"
                    type="button"
                    disabled=s == Step::Sending
                    on:click=confirm.clone()
                >
                    {tr(|l| td_string!(l, profile.badge_pair_confirm))}
                </button>
                {(s == Step::Failed).then(|| view! {
                    <p class="lp-sub-error" role="alert">{tr(|l| td_string!(l, profile.badge_pair_error))}</p>
                })}
            }
            .into_any()
        }
    }
    }
}

/// The account's linked badges, each with Unlink (a lent or lost badge).
#[component]
pub fn LinkedBadges() -> impl IntoView {
    let i18n = use_i18n();
    let reload = RwSignal::new(0u32);
    let badges = LocalResource::new(move || {
        reload.get();
        async { crate::api::api_get_json_if_signed_in::<Vec<LinkedBadge>>("/me/badges").await }
    });
    let failed = RwSignal::new(false);
    let unlink = move |badge_id: String| {
        failed.set(false);
        leptos::task::spawn_local(async move {
            let path = format!("/me/badges/{}", urlencoding::encode(&badge_id));
            match crate::api::api_delete(&path).await {
                Ok(resp) if resp.ok() => reload.update(|n| *n += 1),
                _ => failed.set(true),
            }
        });
    };
    view! {
        <div class="dev-profile-field">
            <label class="dev-profile-label">{tr(|l| td_string!(l, profile.badges))}</label>
            {move || {
                let list = badges.get().flatten().unwrap_or_default();
                match list.is_empty() {
                    true => view! {
                        <span class="dev-profile-hint">{tr(|l| td_string!(l, profile.badges_none))}</span>
                    }
                    .into_any(),
                    false => list
                        .into_iter()
                        .map(|b| {
                            let id = b.badge_id.clone();
                            let line = move || {
                                fill(t_string!(i18n, profile.badge_line), &[("badge", &b.badge_id)])
                            };
                            view! {
                                <div class="dev-profile-readonly">
                                    {line}
                                    " "
                                    <button
                                        class="dev-profile-social-connect-btn"
                                        type="button"
                                        on:click=move |_| unlink(id.clone())
                                    >
                                        {tr(|l| td_string!(l, profile.badge_unlink))}
                                    </button>
                                </div>
                            }
                        })
                        .collect::<Vec<_>>()
                        .into_any(),
                }
            }}
            <span class="dev-profile-hint">{tr(|l| td_string!(l, profile.badges_hint))}</span>
            {move || failed.get().then(|| view! {
                <p class="lp-sub-error" role="alert">{tr(|l| td_string!(l, profile.badge_unlink_failed))}</p>
            })}
        </div>
    }
}
