//! "Send test USDC to my wallet": the faucet alone, for attendees of a real
//! event whose escrow runs on devnet (.issues/199). They paste their own
//! address; nothing is signed and no sandbox event is made. The Worker keeps
//! its limits (one grant per wallet per day, a few per connection, a daily cap).

use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::sandbox_faucet;
use crate::i18n::td_string;
use crate::locale::tr;

/// The anchor the event page's deposit card links to (`/sandbox#faucet`).
pub const FAUCET_ANCHOR: &str = "faucet";

/// A Solana address as typed or pasted: base58, 32 to 44 characters.
/// The Worker decodes it properly; this only spares a pointless request.
pub fn looks_like_address(text: &str) -> bool {
    const BASE58: &str = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let text = text.trim();
    (32..=44).contains(&text.len()) && text.chars().all(|c| BASE58.contains(c))
}

#[component]
pub fn FaucetOnly(explorer_tx: fn(&str) -> String) -> impl IntoView {
    let address = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let sent = RwSignal::new(None::<String>);
    let error = RwSignal::new(None::<String>);
    // Read once here: an event handler has no reactive owner to look up i18n.
    let bad_address = tr(|l| td_string!(l, sandbox.faucet_only_bad_address));

    let send = move |_| {
        let wallet = address.get().trim().to_string();
        if !looks_like_address(&wallet) {
            error.set(Some(bad_address.get().to_string()));
            return;
        }
        busy.set(true);
        error.set(None);
        sent.set(None);
        spawn_local(async move {
            match sandbox_faucet(&wallet).await {
                Ok(done) => sent.set(Some(done.signature)),
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    };

    view! {
        <section id=FAUCET_ANCHOR class="sandbox-faucet-only">
            <h2 class="sandbox-signer-title">{tr(|l| td_string!(l, sandbox.faucet_only_title))}</h2>
            <p class="sandbox-note">{tr(|l| td_string!(l, sandbox.faucet_only_body))}</p>
            <input
                class="sandbox-faucet-input"
                type="text"
                inputmode="text"
                autocomplete="off"
                autocapitalize="off"
                spellcheck="false"
                placeholder=tr(|l| td_string!(l, sandbox.faucet_only_placeholder))
                prop:value=move || address.get()
                on:input=move |ev| address.set(event_target_value(&ev))
            />
            <button
                class="btn btn-primary sandbox-action"
                disabled=move || busy.get()
                on:click=send
            >
                {move || match busy.get() {
                    true => tr(|l| td_string!(l, sandbox.working)).into_any(),
                    false => tr(|l| td_string!(l, sandbox.faucet_only_button)).into_any(),
                }}
            </button>
            {move || sent.get().map(|signature| view! {
                <p class="sandbox-note sandbox-faucet-sent">
                    {tr(|l| td_string!(l, sandbox.faucet_only_sent))}
                    " "
                    <a class="sandbox-tx" href=explorer_tx(&signature) target="_blank" rel="noopener">
                        {tr(|l| td_string!(l, sandbox.view_tx))}
                        " ↗"
                    </a>
                </p>
            })}
            {move || error.get().map(|e| view! { <p class="sandbox-error" role="alert">{e}</p> })}
        </section>
    }
}
