//! Choose payment method view for the deposit page.
//!
//! Extracted from `mod.rs` to keep the main deposit component under 1024 lines.
//! Renders the THB (PromptPay slip upload) and USDC (wallet/QR) payment forms.

use leptos::prelude::*;

use crate::api::DepositStatusResponse;
use crate::i18n::{t, t_string, use_i18n};
use crate::icons::{Icon, wallet_icon_name};

use super::types::*;

// Note: ReadSignal + WriteSignal come from leptos::prelude::* above.

/// Renders the "Choose Payment" view — the first step of the deposit wizard.
///
/// Shows deadline banners, payment method cards, and the selected method's form
/// (USDC wallet connect + QR, or THB PromptPay slip upload).
#[allow(clippy::too_many_arguments)]
pub fn choose_payment_view(
    data: DepositStatusResponse,
    detected_wallets: ReadSignal<Vec<String>>,
    has_wallets: impl Fn() -> bool + Clone + Send + Sync + 'static,
    payment_choice: ReadSignal<Option<PaymentChoice>>,
    set_payment_choice: WriteSignal<Option<PaymentChoice>>,
    wallet_input: ReadSignal<String>,
    set_wallet_input: WriteSignal<String>,
    slip_url_input: ReadSignal<String>,
    set_slip_url_input: WriteSignal<String>,
    file_input_ref: NodeRef<leptos::html::Input>,
    slip_preview: ReadSignal<Option<String>>,
    set_slip_preview: WriteSignal<Option<String>>,
    bank_account_input: ReadSignal<String>,
    set_bank_account_input: WriteSignal<String>,
    bank_name_input: ReadSignal<String>,
    set_bank_name_input: WriteSignal<String>,
    account_name_input: ReadSignal<String>,
    set_account_name_input: WriteSignal<String>,
    show_bank_dropdown: ReadSignal<bool>,
    set_show_bank_dropdown: WriteSignal<bool>,
    handle_connect_wallet: impl Fn(String) + Clone + Send + Sync + 'static,
    handle_pay_usdc_qr: impl Fn() + Clone + Send + Sync + 'static,
    handle_upload_slip: impl Fn() + Clone + Send + Sync + 'static,
) -> impl IntoView {
    let i18n = use_i18n();
    let data_clone = data.clone();
    let event_slug = data_clone.event_slug.clone();
    let wallets = detected_wallets.get();
    let usdc_accepted = data.usdc_deposits_accepted;
    let show_usdc = usdc_accepted;
    let deposit_deadline = data_clone.deposit_deadline_hours;
    let deadline_expired = data_clone.deadline_expired;
    let can_reclaim = data_clone.in_person_available.unwrap_or(false);
    let usdc_formatted = format_usdc(data.deposit_amount_usdc);
    let thb_amount = data_clone.deposit_amount_thb;
    let show_thb = thb_amount > 0;
    // Grid becomes single-column when exactly one method is available.
    let single_card = show_usdc != show_thb;
    // Degenerate case: admin set neither THB nor USDC amounts.
    let no_methods = !show_usdc && !show_thb;
    // One method means nothing to choose: open it directly. A chooser with a
    // single "Pay with PromptPay" button was one more click for every
    // attendee (Klylo test, 2026-12-07).
    // Only where the form shows: past the deadline (and no reclaim) the step
    // indicator would otherwise claim "step 2" over an empty page.
    let form_shown = !deadline_expired || can_reclaim;
    if single_card && form_shown && payment_choice.get_untracked().is_none() {
        set_payment_choice.set(Some(match show_thb {
            true => PaymentChoice::Thb,
            false => PaymentChoice::Usdc,
        }));
    }

    // Reactive countdown for the deposit deadline banner.
    // Computes deadline from registration_date + deposit_deadline_hours, then ticks every second.
    // The signal holds the remaining seconds, not text, so the view formats it
    // in the current language (`None` = no registration date to count from).
    let deadline_ms = compute_deadline_ms(&data_clone.registration_date, deposit_deadline);
    let (countdown_secs, set_countdown_secs) = signal(None::<i64>);
    let (countdown_expired, set_countdown_expired) = signal(false);
    if let Some(dl_ms) = deadline_ms {
        let now_ms = js_sys::Date::now();
        let remaining_ms = dl_ms - now_ms;
        if remaining_ms <= 0.0 {
            set_countdown_expired.set(true);
        } else {
            let remaining_secs = (remaining_ms / 1000.0) as i64;
            set_countdown_secs.set(Some(remaining_secs));
            if let Ok(handle) = set_interval_with_handle(
                move || {
                    let now = js_sys::Date::now();
                    let remaining = dl_ms - now;
                    if remaining <= 0.0 {
                        set_countdown_secs.set(None);
                        set_countdown_expired.set(true);
                    } else {
                        set_countdown_secs.set(Some((remaining / 1000.0) as i64));
                    }
                },
                std::time::Duration::from_secs(1),
            ) {
                on_cleanup(move || handle.clear());
            }
        }
    }

    view! {
        // Amount hero
        {if !deadline_expired || can_reclaim {
            view! {
                <div class="dep2-amount-hero">
                    {if show_usdc && thb_amount > 0 {
                        format!("฿{} / {} USDC", thb_amount, usdc_formatted)
                    } else if show_usdc {
                        format!("{} USDC", usdc_formatted)
                    } else {
                        format!("฿{}", thb_amount)
                    }}
                </div>
                <div class="dep2-amount-unit">{crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.hero_sub))}</div>
            }.into_any()
        } else {
            view! { <div></div> }.into_any()
        }}

        // Deadline banners
        {if deadline_expired && !can_reclaim {
            view! {
                <div class="dep2-deadline dep2-deadline--danger">
                    <span class="dep2-deadline-text">
                        {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.deadline_moved))}
                    </span>
                </div>
            }.into_any()
        } else if deadline_expired && can_reclaim {
            view! {
                <div class="dep2-deadline dep2-deadline--success">
                    <span class="dep2-deadline-text">
                        {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.deadline_reclaim))}
                    </span>
                </div>
            }.into_any()
        } else if let Some(_hours) = deposit_deadline {
            view! {
                <div class="dep2-deadline dep2-deadline--warning">
                    <span class="dep2-deadline-text">
                        {move || {
                            let locale = i18n.get_locale();
                            let secs = countdown_secs.get();
                            let expired = countdown_expired.get();
                            match (expired, secs) {
                                (true, _) => view! {
                                    {t_string!(i18n, deposit.choose.deadline_passed)}
                                }.into_any(),
                                // Fallback when no registration_date available
                                (false, None) => view! {
                                    {t_string!(i18n, deposit.choose.time_left_before)}
                                    {format_duration_label(locale, _hours)}
                                    {t_string!(i18n, deposit.choose.time_left_after)}
                                }.into_any(),
                                (false, Some(secs)) => view! {
                                    {t_string!(i18n, deposit.choose.time_left_before)}
                                    <span class="dep2-countdown-timer">{format_countdown(locale, secs)}</span>
                                    {t_string!(i18n, deposit.choose.time_left_after)}
                                }.into_any(),
                            }
                        }}
                    </span>
                </div>
            }.into_any()
        } else {
            view! { <div></div> }.into_any()
        }}

        {if !deadline_expired || can_reclaim {
            let hcw = handle_connect_wallet.clone();
            let hqr = handle_pay_usdc_qr.clone();
            let hus = handle_upload_slip.clone();
            view! {
                {move || match payment_choice.get() {
                    None => {
                        if no_methods {
                            // Admin set neither THB nor USDC — surface a clear
                            // message instead of an empty grid.
                            view! {
                                <div class="dep2-deadline dep2-deadline--danger">
                                    <span class="dep2-deadline-text">
                                        {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.no_methods))}
                                    </span>
                                </div>
                            }.into_any()
                        } else {
                            view! {
                                <div class="dep2-method-grid"
                                    class:dep2-method-grid--single={single_card}>
                                    // THB card — shown only when admin set a THB amount
                                    {if show_thb {
                                        view! {
                                            // "Recommended" only means something next to
                                            // another option (.issues/173).
                                            <div class="dep2-method-card"
                                                class:dep2-method-card--recommended=!single_card
                                                on:click=move |_| set_payment_choice.set(Some(PaymentChoice::Thb))>
                                                // With one method the amount hero above already
                                                // says it; repeating it here was the third time
                                                // (.issues/173 C3).
                                                {(!single_card).then(|| view! {
                                                    <div class="dep2-method-name">"THB"</div>
                                                    <div class="dep2-method-amount">
                                                        {format!("฿{} THB", thb_amount)}
                                                    </div>
                                                })}
                                                <div class="dep2-method-label">{crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.via_promptpay))}</div>
                                                <button class="dep2-method-cta"
                                                    on:click=move |ev| {
                                                        ev.stop_propagation();
                                                        set_payment_choice.set(Some(PaymentChoice::Thb));
                                                    }>
                                                    {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.pay_promptpay))}
                                                </button>
                                            </div>
                                        }.into_any()
                                    } else {
                                        view! { <div></div> }.into_any()
                                    }}

                                    // USDC card — only if accepted
                                    {if show_usdc {
                                        view! {
                                            <div class="dep2-method-card"
                                                on:click=move |_| set_payment_choice.set(Some(PaymentChoice::Usdc))>
                                                // With one method the amount hero above already
                                                // says it; repeating it here was the third time
                                                // (.issues/173 C3).
                                                {(!single_card).then(|| view! {
                                                    <div class="dep2-method-name">"USDC"</div>
                                                    <div class="dep2-method-amount">
                                                        {format!("{} USDC", usdc_formatted)}
                                                    </div>
                                                })}
                                                <div class="dep2-method-label">{crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.via_solana))}</div>
                                                <button class="dep2-method-cta"
                                                    on:click=move |ev| {
                                                        ev.stop_propagation();
                                                        set_payment_choice.set(Some(PaymentChoice::Usdc));
                                                    }>
                                                    {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.pay_usdc))}
                                                </button>
                                            </div>
                                        }.into_any()
                                    } else {
                                        view! { <div></div> }.into_any()
                                    }}
                                </div>
                            }.into_any()
                        }
                    }.into_any(),

                    Some(PaymentChoice::Usdc) => view! {
                        // Nothing to change to when there is one method.
                        {(!single_card).then(|| view! {
                            <button class="dep2-back"
                                on:click=move |_| set_payment_choice.set(None)>
                                {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.change_method))}
                            </button>
                        })}

                        {if show_usdc {
                            view! {
                                <div class="dep2-card">
                                    <div class="dep2-amount-hero">
                                        {format!("{} USDC", usdc_formatted)}
                                    </div>

                                    {if has_wallets() {
                                        let wallets_for_click = wallets.clone();
                                        view! {
                                            <div class="wallet-list">
                                                <p class="wallet-prompt">
                                                            {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.connect_prompt))}
                                                        </p>
                                                {wallets_for_click.into_iter().map(|w| {
                                                    let w_clone = w.clone();
                                                    let wallet_icon = wallet_icon_name(&w);
                                                    let hcw = hcw.clone();
                                                    view! {
                                                        <button
                                                            class="btn btn-primary btn-block wallet-btn-inner"
                                                            on:click={
                                                                let w = w.clone();
                                                                move |_| hcw(w.clone())
                                                            }
                                                        >
                                                            <Icon icon=wallet_icon class="icon-md wallet-icon-white" />
                                                            <span>{t!(i18n, deposit.connect_wallet, wallet = w_clone)}</span>
                                                        </button>
                                                    }
                                                }).collect::<Vec<_>>()}
                                            </div>
                                        }.into_any()
                                    } else {
                                        view! { <div></div> }.into_any()
                                    }}

                                    <div class="dep2-qr-secondary">
                                        <p class="dep2-qr-secondary-label">
                                            {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.no_wallet_qr))}
                                        </p>
                                        <div class="u-mb-sm">
                                            <input
                                                type="text"
                                                class="form-input dep-input"
                                                placeholder=crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.wallet_placeholder))
                                                prop:value=move || wallet_input.get()
                                                on:input=move |ev| {
                                                    let val = event_target_value(&ev);
                                                    set_wallet_input.set(val);
                                                }
                                            />
                                        </div>
                                        <button
                                            class="btn btn-outline btn-block"
                                            on:click={
                                                let hqr = hqr.clone();
                                                move |_| hqr()
                                            }
                                        >
                                            {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.generate_qr))}
                                        </button>
                                    </div>
                                </div>
                            }.into_any()
                        } else {
                            view! { <div></div> }.into_any()
                        }}
                    }.into_any(),

                    Some(PaymentChoice::Thb) => view! {
                        // Nothing to change to when there is one method.
                        {(!single_card).then(|| view! {
                            <button class="dep2-back"
                                on:click=move |_| set_payment_choice.set(None)>
                                {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.choose.change_method))}
                            </button>
                        })}
                        {super::thb_payment::thb_payment_form_view(
                            &data_clone,
                            file_input_ref,
                            slip_url_input,
                            set_slip_url_input,
                            slip_preview,
                            set_slip_preview,
                            bank_account_input,
                            set_bank_account_input,
                            bank_name_input,
                            set_bank_name_input,
                            account_name_input,
                            set_account_name_input,
                            show_bank_dropdown,
                            set_show_bank_dropdown,
                            hus.clone(),
                        )}
                    }.into_any(),
                }}
            }.into_any()
        } else {
            view! { <div></div> }.into_any()
        }}

        // Back to event
        {
            if !event_slug.is_empty() {
                view! {
                    <a href=format!("/e/{event_slug}") class="dep2-back">
                        {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.back_event))}
                    </a>
                }.into_any()
            } else {
                view! {
                    <a href="/" class="dep2-back">
                        {crate::locale::tr(|l| crate::i18n::td_string!(l, deposit.back_home))}
                    </a>
                }.into_any()
            }
        }
    }
}
