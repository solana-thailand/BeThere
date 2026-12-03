//! Super-admin Organizations section: list, create and edit organizations.
//!
//! Outside companies run events on BeThere under their own organization
//! (`domain/src/models/org.rs`). The API existed with no screen for it. The
//! Worker refuses create and update from anyone but a super admin
//! (`worker/src/handlers/orgs.rs`), and the sidebar shows this section only to
//! super admins, so an organizer never sees a form that would answer 403.

use leptos::prelude::*;

use event_checkin_domain::models::org::{CreateOrgRequest, UpdateOrgRequest};

use crate::api::{self, OrgOption};
use crate::components::{self, ToastMessage, ToastType};

/// Owner emails as typed: commas or new lines, trimmed and lowercased, blanks
/// dropped. The Worker lowercases on create too; doing it here keeps the
/// change check in [`org_update_request`] from seeing case-only edits.
pub fn owner_emails_from_text(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .collect()
}

/// The update body for an edited organization: only the fields that changed,
/// so an untouched field is never rewritten. `None` when nothing changed.
pub fn org_update_request(
    original: &OrgOption,
    name: &str,
    owners_text: &str,
    contacts_sheet_id: &str,
) -> Option<UpdateOrgRequest> {
    let name = name.trim();
    let owners = owner_emails_from_text(owners_text);
    let sheet = contacts_sheet_id.trim();
    let req = UpdateOrgRequest {
        name: (name != original.name).then(|| name.to_string()),
        contacts_sheet_id: (sheet != original.contacts_sheet_id).then(|| sheet.to_string()),
        contacts_sheet_name: None,
        events_sheet_name: None,
        owner_emails: (owners != original.owner_emails).then_some(owners),
    };
    let changed =
        req.name.is_some() || req.contacts_sheet_id.is_some() || req.owner_emails.is_some();
    changed.then_some(req)
}

/// The Organizations admin section.
#[component]
pub fn AdminOrgs(set_toast: WriteSignal<Option<ToastMessage>>) -> impl IntoView {
    let orgs = RwSignal::new(Vec::<OrgOption>::new());
    let loading = RwSignal::new(true);
    let reload = RwSignal::new(0u32);
    // `Some(id)` while an existing organization is being edited; `None` = create.
    let editing = RwSignal::new(None::<OrgOption>);
    let name = RwSignal::new(String::new());
    let owners = RwSignal::new(String::new());
    let sheet = RwSignal::new(String::new());
    let pending = RwSignal::new(false);

    Effect::new(move |_| {
        reload.track();
        loading.set(true);
        leptos::task::spawn_local(async move {
            match api::list_orgs().await {
                Ok(list) => orgs.set(list),
                Err(e) => components::show_toast(
                    &set_toast,
                    &format!("Could not load organizations: {e}"),
                    ToastType::Error,
                ),
            }
            loading.set(false);
        });
    });

    let clear_form = move || {
        editing.set(None);
        name.set(String::new());
        owners.set(String::new());
        sheet.set(String::new());
    };

    let start_edit = move |org: OrgOption| {
        name.set(org.name.clone());
        owners.set(org.owner_emails.join(", "));
        sheet.set(org.contacts_sheet_id.clone());
        editing.set(Some(org));
    };

    let save = move |_| {
        let done = move |message: String| {
            components::show_toast(&set_toast, &message, ToastType::Success);
            clear_form();
            reload.update(|n| *n += 1);
        };
        let fail = move |message: String| {
            components::show_toast(&set_toast, &message, ToastType::Error);
        };
        match editing.get_untracked() {
            None => {
                let req = CreateOrgRequest {
                    name: name.get_untracked().trim().to_string(),
                    contacts_sheet_id: sheet.get_untracked().trim().to_string(),
                    contacts_sheet_name: String::new(),
                    events_sheet_name: String::new(),
                    owner_emails: owner_emails_from_text(&owners.get_untracked()),
                };
                pending.set(true);
                leptos::task::spawn_local(async move {
                    match api::create_org(&req).await {
                        Ok(created) => done(format!("Created {} ({})", created.name, created.id)),
                        Err(e) => fail(format!("Create failed: {e}")),
                    }
                    pending.set(false);
                });
            }
            Some(original) => {
                let Some(req) = org_update_request(
                    &original,
                    &name.get_untracked(),
                    &owners.get_untracked(),
                    &sheet.get_untracked(),
                ) else {
                    clear_form();
                    return;
                };
                pending.set(true);
                leptos::task::spawn_local(async move {
                    match api::update_org(&original.id, &req).await {
                        Ok(_) => done(format!("Saved {}", original.id)),
                        Err(e) => fail(format!("Save failed: {e}")),
                    }
                    pending.set(false);
                });
            }
        }
    };

    view! {
        <div class="card admin-orgs">
            <h2 class="admin-section-heading">"Organizations"</h2>
            <p class="panel-hint">
                "An organization groups the events of one organizer. Its name is shown to \
                 attendees as the organizer, its owners can manage its events, and its \
                 contacts sheet receives registrations instead of the global one. Super admin only."
            </p>
            {move || {
                if loading.get() {
                    return view! { <p class="panel-hint">"Loading…"</p> }.into_any();
                }
                let list = orgs.get();
                if list.is_empty() {
                    return view! { <p class="panel-hint">"No organizations yet."</p> }.into_any();
                }
                view! {
                    <table class="table">
                        <thead>
                            <tr>
                                <th>"Name"</th>
                                <th>"ID"</th>
                                <th>"Owners"</th>
                                <th>"Contacts sheet"</th>
                                <th></th>
                            </tr>
                        </thead>
                        <tbody>
                            {list.into_iter().map(|org| {
                                let for_edit = org.clone();
                                let sheet_label = if org.contacts_sheet_id.is_empty() {
                                    "global".to_string()
                                } else {
                                    org.contacts_sheet_id.clone()
                                };
                                view! {
                                    <tr>
                                        <td>{org.name.clone()}</td>
                                        <td><code>{org.id.clone()}</code></td>
                                        <td>{org.owner_emails.join(", ")}</td>
                                        <td>{sheet_label}</td>
                                        <td>
                                            <button
                                                class="btn btn-outline btn-sm"
                                                on:click=move |_| start_edit(for_edit.clone())
                                            >
                                                "Edit"
                                            </button>
                                        </td>
                                    </tr>
                                }
                            }).collect_view()}
                        </tbody>
                    </table>
                }.into_any()
            }}

            <h3>{move || match editing.get() {
                Some(org) => format!("Edit {}", org.id),
                None => "New organization".to_string(),
            }}</h3>
            <div class="quiz-settings-grid">
                <div class="quiz-setting-item">
                    <label class="quiz-field-label" for="org-name">"Name"</label>
                    <input
                        id="org-name"
                        type="text"
                        class="quiz-number-input"
                        placeholder="Cinema Prompt"
                        prop:value=move || name.get()
                        on:input=move |ev| name.set(event_target_value(&ev))
                    />
                    <span class="quiz-setting-hint">
                        {move || if editing.get().is_some() {
                            "Renaming keeps the ID."
                        } else {
                            "The ID is made from the name and cannot change later."
                        }}
                    </span>
                </div>
                <div class="quiz-setting-item">
                    <label class="quiz-field-label" for="org-owners">"Owner emails"</label>
                    <textarea
                        id="org-owners"
                        class="quiz-textarea quiz-textarea-sm"
                        placeholder="owner@example.com, second@example.com"
                        prop:value=move || owners.get()
                        on:input=move |ev| owners.set(event_target_value(&ev))
                    ></textarea>
                    <span class="quiz-setting-hint">"Comma-separated or one per line"</span>
                </div>
                <div class="quiz-setting-item">
                    <label class="quiz-field-label" for="org-sheet">"Contacts sheet ID (optional)"</label>
                    <input
                        id="org-sheet"
                        type="text"
                        class="quiz-number-input"
                        placeholder="Google Sheet ID; empty = the global contacts sheet"
                        prop:value=move || sheet.get()
                        on:input=move |ev| sheet.set(event_target_value(&ev))
                    />
                </div>
            </div>
            <div class="admin-orgs-actions">
                <button
                    class="btn btn-primary btn-sm"
                    disabled=move || pending.get() || name.get().trim().is_empty()
                    on:click=save
                >
                    {move || if editing.get().is_some() { "Save changes" } else { "Create organization" }}
                </button>
                <Show when=move || editing.get().is_some() fallback=|| ()>
                    <button class="btn btn-outline btn-sm" on:click=move |_| clear_form()>
                        "Cancel"
                    </button>
                </Show>
            </div>
        </div>
    }
}
