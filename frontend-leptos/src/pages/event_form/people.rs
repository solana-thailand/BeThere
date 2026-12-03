//! People and Ticket Announcements sections.

use event_checkin_domain::models::event::{MAX_POSTPONED_NOTE_CHARS, MAX_TICKET_NOTE_CHARS};
use leptos::prelude::*;

use super::ctx::FormCtx;
use super::section::{FormSection, SectionBadge};
use crate::api;

/// Staff and admin emails.
#[component]
pub(super) fn PeopleSection(ctx: FormCtx) -> impl IntoView {
    let FormCtx {
        form,
        set_form,
        is_create,
        ..
    } = ctx;
    view! {
        <FormSection icon_class="form-section-icon-people" title="People" badge=SectionBadge::Optional open=!is_create>
                <div class="quiz-settings-grid">
                <div class="quiz-setting-item">
                    <label class="quiz-field-label">"Organizer Emails"</label>
                    <textarea
                        class="quiz-textarea quiz-textarea-sm"
                        placeholder="admin@example.com, organizer@example.com"
                        prop:value=move || form.get().organizer_emails
                        on:input=move |ev| set_form.update(|f| f.organizer_emails = event_target_value(&ev))
                    ></textarea>
                    <span class="quiz-setting-hint">"Comma-separated"</span>
                </div>
                <div class="quiz-setting-item">
                    <label class="quiz-field-label">"Staff Emails"</label>
                    <textarea
                        class="quiz-textarea quiz-textarea-sm"
                        placeholder="staff1@example.com, staff2@example.com"
                        prop:value=move || form.get().staff_emails
                        on:input=move |ev| set_form.update(|f| f.staff_emails = event_target_value(&ev))
                    ></textarea>
                    <span class="quiz-setting-hint">"Comma-separated"</span>
                </div>
                <OrganizationSelect ctx=ctx />
            </div>
        </FormSection>

    }
}

/// The event's organization. Super admins only: the Worker refuses an
/// organization change from anyone else, so no one else sees the control.
/// The list loads only when the select is shown.
#[component]
fn OrganizationSelect(ctx: FormCtx) -> impl IntoView {
    let FormCtx { form, set_form, .. } = ctx;
    let is_super_admin = crate::components::is_super_admin_in_context();
    let orgs = RwSignal::new(Vec::<api::OrgOption>::new());
    Effect::new(move |loaded: Option<bool>| {
        if loaded == Some(true) || !is_super_admin.get() {
            return loaded.unwrap_or(false);
        }
        leptos::task::spawn_local(async move {
            match api::list_orgs().await {
                Ok(list) => orgs.set(list),
                Err(e) => log::warn!("[event-form] could not load organizations: {e}"),
            }
        });
        true
    });
    view! {
        <Show when=move || is_super_admin.get() fallback=|| ()>
            <div class="quiz-setting-item">
                <label class="quiz-field-label" for="event-org">"Organization"</label>
                <select
                    id="event-org"
                    class="quiz-number-input"
                    prop:value=move || form.get().organization_id
                    on:change=move |ev| set_form.update(|f| f.organization_id = event_target_value(&ev))
                >
                    <option value="">"None (Solana Thailand)"</option>
                    {move || {
                        let selected = form.get().organization_id;
                        let mut list = orgs.get();
                        // Keep an id the list does not (yet) carry selectable.
                        if !selected.is_empty() && !list.iter().any(|o| o.id == selected) {
                            list.push(api::OrgOption { id: selected.clone(), name: selected.clone(), ..Default::default() });
                        }
                        list.into_iter().map(|org| {
                            let is_selected = org.id == selected;
                            view! { <option value=org.id.clone() selected=is_selected>{org.name.clone()}</option> }
                        }).collect_view()
                    }}
                </select>
                <span class="quiz-setting-hint">
                    "Names the organizer on the event page and in the marketing consent. Super admin only."
                </span>
            </div>
        </Show>
    }
}

/// Ticket announcements. Two boxes rather than one: the two audiences need
/// opposite things on the day, and each attendee is shown only the one that
/// matches how they are taking part.
#[component]
pub(super) fn AnnouncementsSection(ctx: FormCtx) -> impl IntoView {
    let FormCtx { form, set_form, .. } = ctx;
    view! {
        <FormSection icon_class="form-section-icon-community" title="Ticket Announcements" badge=SectionBadge::Optional open=false>
                <p class="quiz-setting-hint">
                    "Shown on each attendee's ticket page. Everyone sees only the box that matches how they are attending. Leave one empty to hide it for that audience. Links starting with http:// or https:// become clickable; line breaks are kept."
                </p>
                <div class="quiz-setting-item">
                    <label class="quiz-field-label">"In-person attendees"</label>
                    <textarea
                        class="quiz-textarea"
                        maxlength=MAX_TICKET_NOTE_CHARS
                        placeholder="Doors open 12:30 at Building B. Free parking in the basement — tell the guard you are here for the meetup.\n\nSlides: https://example.com/deck\nJoin the group: https://example.com/invite"
                        prop:value=move || form.get().ticket_note_in_person
                        on:input=move |ev| set_form.update(|f| f.ticket_note_in_person = event_target_value(&ev))
                    ></textarea>
                </div>
                <div class="quiz-setting-item">
                    <label class="quiz-field-label">"Online attendees"</label>
                    <textarea
                        class="quiz-textarea"
                        maxlength=MAX_TICKET_NOTE_CHARS
                        placeholder="The YouTube live link goes up about 30 minutes before we start.\n\nWatch: https://example.com/live\nClaim your badge from this page once the session begins."
                        prop:value=move || form.get().ticket_note_online
                        on:input=move |ev| set_form.update(|f| f.ticket_note_online = event_target_value(&ev))
                    ></textarea>
                </div>
                // Postponed notice (migration 0053). A note, not a
                // status: the event stays Active and keeps taking
                // registrations.
                <div class="quiz-setting-item">
                    <label class="quiz-field-label">"Postponed notice"</label>
                    <p class="quiz-setting-hint">
                        "Leave empty unless the event is postponed. Shown as a banner on the event page and tickets."
                    </p>
                    <textarea
                        class="quiz-textarea"
                        maxlength=MAX_POSTPONED_NOTE_CHARS
                        placeholder="Postponed from 27 Sep because of flooding. New date: 4 Oct, same venue."
                        prop:value=move || form.get().postponed_note
                        on:input=move |ev| set_form.update(|f| f.postponed_note = event_target_value(&ev))
                    ></textarea>
                </div>
        </FormSection>

    }
}
