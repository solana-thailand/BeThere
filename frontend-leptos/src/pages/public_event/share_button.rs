use super::types::*;
use crate::icons::{Icon, IconName};
use leptos::prelude::*;

pub fn share_button(
    current_slug: &str,
    data: &PublicEventData,
    share_copied: ReadSignal<bool>,
    set_share_copied: WriteSignal<bool>,
) -> AnyView {
    let share_slug = current_slug.to_string();
    let share_name = data.name.clone();
    let set_copied = set_share_copied;

    // Date, time, place and a link back, not just the name (the entry used
    // to land with no date at all).
    let page_url = format!(
        "{}/e/{current_slug}",
        web_sys::window()
            .and_then(|w| w.location().origin().ok())
            .unwrap_or_default()
    );
    let cal_event = event_checkin_domain::calendar::CalendarEvent {
        name: &data.name,
        start_ms: data.event_start_ms,
        end_ms: data.event_end_ms,
        time_tba: data.time_tba,
        location: &data.location,
        url: &page_url,
    };
    let google_cal_url = event_checkin_domain::calendar::google_calendar_url(&cal_event);
    let ics_href = event_checkin_domain::calendar::ics_file(&cal_event, current_slug).map(|body| {
        format!(
            "data:text/calendar;charset=utf-8,{}",
            urlencoding::encode(&body)
        )
    });

    view! {
        <div class="pe-share-row" style="display: flex; align-items: center; gap: 8px; flex-wrap: wrap;">
            <button
                class="btn btn-outline btn-sm"
                on:click=move |_| {
                    let share_slug = share_slug.clone();
                    let share_name = share_name.clone();
                    let set_c = set_copied;
                    leptos::task::spawn_local(async move {
                        let window = web_sys::window().expect("no window");
                        let url = format!("{}/e/{share_slug}", window.location().origin().unwrap_or_default());
                        let _ = wasm_bindgen_futures::JsFuture::from(
                            share_event_js(&share_name, &url)
                        ).await;
                        set_c.set(true);
                        gloo_timers::future::TimeoutFuture::new(2000).await;
                        set_c.set(false);
                    });
                }
            >
                <Icon icon=IconName::Link class="icon-sm" />" "{crate::locale::tr(|l| crate::i18n::td_string!(l, event.share_event))}" ↗"
            </button>
            <a
                href=google_cal_url
                target="_blank"
                rel="noopener noreferrer"
                class="btn btn-outline btn-sm"
            >
                <Icon icon=IconName::Calendar class="icon-sm" />" "{crate::locale::tr(|l| crate::i18n::td_string!(l, event.add_to_calendar))}
            </a>
            {ics_href.map(|href| view! {
                <a href=href download="event.ics" class="btn btn-outline btn-sm">
                    <Icon icon=IconName::Calendar class="icon-sm" />" "{crate::locale::tr(|l| crate::i18n::td_string!(l, event.add_to_calendar_ics))}
                </a>
            })}
            {move || {
                if share_copied.get() {
                    view! {
                        <span class="pe-share-copied">{crate::locale::tr(|l| crate::i18n::td_string!(l, event.link_copied))}</span>
                    }.into_any()
                } else {
                    ().into_any()
                }
            }}
        </div>
    }.into_any()
}
