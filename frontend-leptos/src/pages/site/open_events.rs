//! The open events, in the `/events` head (.plans/045 R4.3, prototype
//! events `h4-side`; the landing's upcoming cards of .plans/043 L3 moved
//! here): each with a poster, when, where and the event's own deposit rule
//! in one line. With nothing open, the empty state says how often the
//! busiest course runs and when it last did (`domain::models::course::cadence`
//! over the courses in D1), points at its last episode, and offers what there
//! is to do meanwhile.

use leptos::prelude::*;
use serde::Deserialize;

use crate::api::ApiResponse;
use crate::i18n::{t_string, use_i18n};

use crate::pages::landing::event_card::{DepositRule, nearest_first};
use event_checkin_domain::models::course::{busiest, cadence};

use super::doors::{TRY_LIVE, TRY_PATH};
use super::subscribe::SubscribeForm;

/// Lightweight event item from the public events API.
#[derive(Clone, Deserialize)]
pub(crate) struct PublicEventItem {
    name: String,
    slug: String,
    event_start_ms: i64,
    #[serde(default)]
    time_tba: bool,
    deposit_enabled: bool,
    /// The configured PromptPay amount; absent from older payloads = unknown.
    #[serde(default)]
    deposit_amount_thb: u64,
    #[serde(default)]
    event_format: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    nft_image_url: String,
    /// Marketing poster, served from R2 as `/api/storage/posters/{event_id}`.
    ///
    /// First tier of the same fallback `event_hero` and the past-events card
    /// use. Without it this card showed `nft_image_url` — which for every event
    /// so far is the generic `badge-hd.svg` — so the one upcoming event on the
    /// landing page was unrecognisable (`.issues/094`).
    #[serde(default)]
    poster_url: String,
    /// Non-empty = postponed (migration 0053); the card shows a badge only.
    #[serde(default)]
    postponed_note: String,
}

#[derive(Clone, Deserialize, Default)]
pub(crate) struct PublicEventsResponse {
    events: Vec<PublicEventItem>,
    /// A seeded demo event to show when nothing is live; absent until set.
    #[serde(default)]
    sample_event_slug: Option<String>,
}

/// The community Discord, for the empty state (prototype, ASKS-4 §6).
const DISCORD_URL: &str = "https://discord.gg/PGbUgNmsns";

/// `GET /api/public/events`: the open events and the demo event's slug. `None`
/// when the request or its parsing fails (logged); callers show nothing open.
pub(crate) async fn fetch_open_events() -> Option<PublicEventsResponse> {
    let origin = web_sys::window()?
        .location()
        .origin()
        .unwrap_or_else(|_| "http://localhost:8787".to_string());
    let url = format!("{origin}/api/public/events");
    match crate::api::fetch::get(&url, &[]).await {
        Ok(resp) if resp.status() == 200 => {
            match crate::api::fetch::response_json::<ApiResponse<PublicEventsResponse>>(&resp).await
            {
                Ok(wrapper) => wrapper.data,
                Err(e) => {
                    log::warn!("[landing] failed to parse events: {e}");
                    None
                }
            }
        }
        Ok(_) => {
            log::warn!("[landing] events API returned non-200");
            None
        }
        Err(e) => {
            log::warn!("[landing] events fetch error: {e}");
            None
        }
    }
}

/// The nearest open event, for the home page's call to action (.plans/049).
#[derive(Clone, Debug, PartialEq)]
pub struct NextEvent {
    pub name: String,
    pub slug: String,
    pub start_ms: i64,
}

/// The open event that starts first, or `None` when nothing is open (or the
/// list could not be read: the home page then offers what it offered before).
pub async fn fetch_next_event() -> Option<NextEvent> {
    let events = fetch_open_events().await?.events;
    let mut order: Vec<(i64, usize)> = events
        .iter()
        .enumerate()
        .map(|(i, e)| (e.event_start_ms, i))
        .collect();
    nearest_first(&mut order);
    let (_, first) = *order.first()?;
    let e = events.get(first)?;
    Some(NextEvent {
        name: e.name.clone(),
        slug: e.slug.clone(),
        start_ms: e.event_start_ms,
    })
}

/// The head's side panel: the open events, nearest first, or the empty state.
#[component]
pub fn OpenEvents() -> impl IntoView {
    let i18n = use_i18n();
    let (events, set_events) = signal(Vec::<PublicEventItem>::new());
    let (sample_slug, set_sample_slug) = signal(None::<String>);
    let (loaded, set_loaded) = signal(false);

    // Fetch events on mount
    Effect::new(move |_| {
        leptos::task::spawn_local(async move {
            if let Some(data) = fetch_open_events().await {
                set_sample_slug.set(data.sample_event_slug.filter(|s| !s.is_empty()));
                set_events.set(data.events);
            }
            set_loaded.set(true);
        });
    });

    view! {
        <div class="lp-open" id="events">
            {move || {
                let mut evts = events.get();
                if !loaded.get() {
                    return crate::skeleton::skeleton(
                        crate::skeleton::LIST,
                        |l| crate::i18n::td_string!(l, landing.upcoming.loading),
                        false,
                    );
                }
                if evts.is_empty() {
                    return view! { <NothingOpen sample_slug=sample_slug.get() /> }.into_any();
                }
                let mut order: Vec<(i64, usize)> =
                    evts.iter().enumerate().map(|(i, e)| (e.event_start_ms, i)).collect();
                nearest_first(&mut order);
                let mut slots: Vec<Option<PublicEventItem>> = evts.drain(..).map(Some).collect();
                let shown: Vec<PublicEventItem> =
                    order.into_iter().filter_map(|(_, i)| slots[i].take()).collect();
                view! {
                    <div class="lp-event-list lp-one">
                        {shown.into_iter().map(|evt| event_card(i18n, evt)).collect::<Vec<_>>()}
                    </div>
                }.into_any()
            }}
        </div>
    }
}

/// Nothing open: how often the busiest course runs and when it last did
/// (from the courses in D1), any credit the reader holds (R4.13), the
/// subscribe form (R4.12), its last episode, then Discord and hosting your
/// own (and the devnet sandbox once it is live on this site).
#[component]
fn NothingOpen(sample_slug: Option<String>) -> impl IntoView {
    let i18n = use_i18n();
    let courses = LocalResource::new(super::courses_data::courses);
    // (title, id, cadence) of the course held most often, once loaded.
    let quiet = move || {
        let list = courses.get().unwrap_or_default();
        busiest(&list)
            .and_then(|c| cadence(&c.held_starts_ms).map(|k| (c.title.clone(), c.id.clone(), k)))
    };
    let line = move || match quiet() {
        Some((title, _, c)) => crate::locale::fill(
            match c.weekly() {
                true => t_string!(i18n, landing.upcoming.cadence_weekly),
                false => t_string!(i18n, landing.upcoming.cadence),
            },
            &[
                ("course", &title),
                ("times", &c.times.to_string()),
                ("weeks", &c.every_weeks.to_string()),
                ("date", &crate::utils::format_event_day(c.last_ms)),
            ],
        ),
        None => t_string!(i18n, landing.upcoming.none_desc).to_string(),
    };
    let last = move || {
        quiet().map(|(_, id, c)| {
            view! {
                <a class="lp-btn" href=format!("/events/{id}?ep={}", c.times)>
                    {crate::locale::tr(|l| crate::i18n::td_string!(l, landing.upcoming.watch_last))}
                </a>
            }
        })
    };
    view! {
        <div class="lp-card lp-event lp-event-empty">
            <h3>{crate::locale::tr(|l| crate::i18n::td_string!(l, landing.upcoming.none_title))}</h3>
            <p class="lp-rule">{line}</p>
            <CreditHeld />
            <SubscribeForm />
            <div class="lp-row">
                {sample_slug.map(|slug| view! {
                    <a href=format!("/e/{slug}") class="lp-btn lp-btn-primary">
                        {crate::locale::tr(|l| crate::i18n::td_string!(l, landing.upcoming.sample_event))}
                    </a>
                })}
                {last}
                // Only when there is a course to learn from (the section is hidden otherwise).
                {move || courses.get().unwrap_or_default().iter().any(|c| c.held > 0).then(|| view! {
                    <a class="lp-btn" href="#learn">
                        {crate::locale::tr(|l| crate::i18n::td_string!(l, landing.upcoming.learn))}
                    </a>
                })}
            </div>
            <p class="lp-open-or">
                {crate::locale::tr(|l| crate::i18n::td_string!(l, landing.upcoming.or))}
                " "
                {TRY_LIVE.then(|| view! {
                    <a href=TRY_PATH>{crate::locale::tr(|l| crate::i18n::td_string!(l, landing.upcoming.or_try))}</a>
                    " · "
                })}
                <a href=DISCORD_URL target="_blank" rel="noopener noreferrer">"Discord"</a>
                " · "
                <a href="/organizers">{crate::locale::tr(|l| crate::i18n::td_string!(l, landing.upcoming.or_host))}</a>
            </p>
        </div>
    }
}

/// One card: poster, when, name, where, chips, and the deposit rule.
fn event_card(
    i18n: leptos_i18n::I18nContext<crate::i18n::Locale>,
    evt: PublicEventItem,
) -> impl IntoView {
    let event_url = format!("/e/{}", evt.slug);
    // A closure so the date and "TBA" follow a language switch.
    let (start_ms, time_tba) = (evt.event_start_ms, evt.time_tba);
    let date_str = move || match (start_ms > 0, time_tba) {
        (false, _) => t_string!(i18n, landing.upcoming.date_tba).to_string(),
        (true, true) => format!(
            "{} · {}",
            crate::utils::format_event_day(start_ms),
            t_string!(i18n, landing.upcoming.time_tba)
        ),
        (true, false) => crate::utils::format_event_datetime(start_ms),
    };
    let rule = DepositRule::for_event(
        evt.deposit_enabled,
        evt.deposit_amount_thb,
        &evt.event_format,
    );
    let rule_text = move || match rule {
        Some(DepositRule::BackWhenYouShowUp(n)) => crate::locale::fill(
            t_string!(i18n, landing.upcoming.rule_back),
            &[("amount", &n.to_string())],
        ),
        Some(DepositRule::OnlineFree) => {
            t_string!(i18n, landing.upcoming.rule_online_free).to_string()
        }
        Some(DepositRule::Free) => t_string!(i18n, landing.upcoming.rule_free).to_string(),
        None => String::new(),
    };
    // Hybrid says "also online": beside an in-person deposit, a bare
    // "online, free" reads as if the whole event were free.
    let online_chip = match evt.event_format.as_str() {
        "online" => Some(view! {
            <span class="lp-chip">{crate::locale::tr(|l| crate::i18n::td_string!(l, landing.upcoming.chip_online))}</span>
        }.into_any()),
        "hybrid" => Some(view! {
            <span class="lp-chip">{crate::locale::tr(|l| crate::i18n::td_string!(l, landing.upcoming.chip_hybrid))}</span>
        }.into_any()),
        _ => None,
    };
    // Poster first, badge second — the order `event_hero` and `past_events` use.
    let has_poster = !evt.poster_url.is_empty();
    let image_url = match has_poster {
        true => evt.poster_url.clone(),
        false => evt.nft_image_url.clone(),
    };
    let image_alt = move || match has_poster {
        true => t_string!(i18n, landing.upcoming.poster_alt),
        false => t_string!(i18n, landing.upcoming.badge_alt),
    };
    // No poster and no badge: the generated poster `event_hero` draws from
    // the slug, so the card matches the event page it opens.
    let image_url = match image_url.is_empty() {
        true => crate::utils::poster::poster_data_url(&evt.slug),
        false => image_url,
    };
    let cover = view! {
        <img class="lp-cover" src=image_url alt=image_alt loading="lazy" width="800" height="1000" />
    };
    let location = (!evt.location.is_empty())
        .then(|| view! { <span class="lp-meta">{evt.location.clone()}</span> });
    view! {
        <a class="lp-card lp-event" href=event_url>
            {cover}
            <span class="lp-when">{date_str}</span>
            {crate::components::postponed_badge(&evt.postponed_note)}
            <h3>{evt.name}</h3>
            {location}
            {online_chip.map(|chip| view! { <div class="lp-row">{chip}</div> })}
            {(rule.is_some()).then(|| view! { <p class="lp-rule">{rule_text}</p> })}
            // A span, not a link: the whole card is already the link.
            <span class="lp-btn lp-btn-primary lp-event-cta">
                {crate::locale::tr(|l| crate::i18n::td_string!(l, landing.upcoming.cta))}
            </span>
        </a>
    }
}

/// R4.13: a signed-in reader holding THB credit is told it can pay their
/// next deposit. Nothing renders when signed out, at zero, or if the read
/// fails (`get_credit_balance` never redirects to /login).
#[component]
pub(super) fn CreditHeld() -> impl IntoView {
    let i18n = use_i18n();
    let thb = LocalResource::new(|| async {
        crate::api::get_credit_balance()
            .await
            .map_or(0, |b| b.credit_thb)
    });
    move || {
        let amount = thb.get().unwrap_or(0);
        (amount > 0).then(|| {
            let line = crate::locale::fill(
                t_string!(i18n, landing.site.credit_held),
                &[(
                    "amount",
                    &crate::pages::landing::stats::group_thousands(amount),
                )],
            );
            view! { <p class="lp-credit-held">{line}</p> }
        })
    }
}
