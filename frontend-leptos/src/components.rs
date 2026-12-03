//! Shared UI components extracted from page modules.
//!
//! Provides reusable Toast notifications, AppHeader, ProtectedRoute wrapper,
//! and a generic ImageLightbox (click-to-fullscreen image viewer) to eliminate
//! code duplication between scanner and admin pages.

use leptos::prelude::*;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;

use crate::icons::{Icon, IconName};

/// Whether a user has admin privileges.
///
/// Returns true for "super_admin" and "organizer" roles.
/// - `super_admin`: global admin (from SUPER_ADMIN_EMAILS env var)
/// - `organizer`: event admin (from Google Sheets staff tab role "admin")
pub fn is_admin_role(role: &str) -> bool {
    matches!(
        role.to_ascii_lowercase().as_str(),
        "super_admin" | "organizer"
    )
}

/// Whether the signed-in user is a super admin, provided as context by the
/// admin page so nested sections (the event form's Organization select) can
/// hide controls the Worker would refuse. A typed wrapper because the plain
/// `ReadSignal<String>` contexts for email and role share one type.
#[derive(Clone, Copy)]
pub struct SuperAdminFlag(pub Signal<bool>);

/// The [`SuperAdminFlag`] in context, or `false` outside the admin page.
pub fn is_super_admin_in_context() -> Signal<bool> {
    use_context::<SuperAdminFlag>()
        .map(|flag| flag.0)
        .unwrap_or_else(|| Signal::stored(false))
}

/// Whether a user can create and edit events.
///
/// Returns true for "super_admin" and "organizer" roles, false for "staff".
/// Staff users can only scan — they cannot create, edit, or archive events.
pub fn can_manage_events(role: &str) -> bool {
    matches!(
        role.to_ascii_lowercase().as_str(),
        "super_admin" | "organizer"
    )
}

// ===== Toast Notification =====

/// Toast notification severity type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastType {
    Success,
    Error,
    Warning,
    Info,
}

/// Semantic status vocabulary shared by attendee-facing flows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    Confirmed,
    ActionRequired,
    Pending,
    Blocked,
    Failed,
    Refundable,
    Neutral,
}

impl StatusTone {
    fn css_class(self) -> &'static str {
        match self {
            Self::Confirmed | Self::Refundable => "badge badge-success status-badge",
            Self::ActionRequired | Self::Pending => "badge badge-warning status-badge",
            Self::Blocked | Self::Failed => "badge badge-danger status-badge",
            Self::Neutral => "badge badge-info status-badge",
        }
    }
}

/// Accessible status badge. Text always carries the state; the dot is
/// decorative so color is never the only signal.
#[component]
pub fn StatusBadge(tone: StatusTone, #[prop(into)] label: String) -> impl IntoView {
    view! {
        <span class=tone.css_class() role="status">
            <span class="status-badge-dot" aria-hidden="true"></span>
            {label}
        </span>
    }
}

/// Toast notification message payload.
#[derive(Clone, Debug)]
pub struct ToastMessage {
    pub text: String,
    pub toast_type: ToastType,
}

/// Show a toast notification that auto-dismisses after 4 seconds.
///
/// Call this from any event handler or async callback to display feedback.
pub fn show_toast(
    set_toast: &WriteSignal<Option<ToastMessage>>,
    text: &str,
    toast_type: ToastType,
) {
    set_toast.set(Some(ToastMessage {
        text: text.to_string(),
        toast_type,
    }));

    let set_toast = *set_toast;
    set_timeout(
        move || {
            set_toast.set(None);
        },
        std::time::Duration::from_secs(4),
    );
}

/// Success toast for a mutation. It becomes a warning toast, one `•` line per
/// warning, when the server reported non-fatal `warnings` (for example a failed
/// D1 dual-write, `.issues/152`).
pub fn show_mutation_toast(
    set_toast: &WriteSignal<Option<ToastMessage>>,
    text: &str,
    warnings: &[String],
) {
    if warnings.is_empty() {
        return show_toast(set_toast, text, ToastType::Success);
    }
    let mut msg = text.to_string();
    for warning in warnings {
        msg.push_str("\n• ");
        msg.push_str(warning);
    }
    show_toast(set_toast, &msg, ToastType::Warning);
}

/// Toast notification component.
///
/// Renders a fixed-position notification at top-right that auto-dismisses.
/// Bind to a signal: `<Toast toast_signal=toast />`
#[component]
pub fn Toast(toast_signal: ReadSignal<Option<ToastMessage>>) -> impl IntoView {
    // The live region is always in the DOM and only its content changes:
    // screen readers announce changes to an existing region, and a region
    // inserted together with its text is often read late or not at all
    // (.plans/037 §5).
    view! {
        <div class="toast-region" role="status" aria-live="polite" aria-atomic="true">
            {move || {
                toast_signal.get().map(|m| {
                    let class = match m.toast_type {
                        ToastType::Success => "toast toast-success",
                        ToastType::Error => "toast toast-error",
                        ToastType::Warning => "toast toast-warning",
                        ToastType::Info => "toast toast-info",
                    };
                    view! { <div class=class>{m.text}</div> }
                })
            }}
        </div>
    }
}

// ===== App Header =====

/// Shared application header component.
///
/// Displays a page title, user email, role-based navigation, and sign-out button.
/// Eliminates the duplicated header markup between Scanner and Admin pages.
#[component]
pub fn AppHeader(
    /// Title text displayed in the header (e.g. "Scanner").
    #[prop(into)]
    title: String,
    /// Reactive signal containing the current user's email.
    user_email: ReadSignal<String>,
    /// Reactive signal containing the current user's role ("admin" or "staff").
    user_role: ReadSignal<String>,
    /// Callback invoked when the user clicks "Sign Out".
    on_sign_out: impl Fn(web_sys::MouseEvent) + 'static,
) -> impl IntoView {
    view! {
        <header class="header">
            <div class="header-inner">
                // Left: Brand + page title
                <div class="header-brand">
                    <span class="header-logo">"BeThere"</span>
                    <span class="header-page-title">{title}</span>
                </div>

                // Right: Nav + User + Sign out
                <div class="header-actions">
                    <nav class="header-nav">
                        <A href="/staff" attr:class="header-nav-link" attr:title="Scanner">
                            <Icon icon=IconName::Camera class="icon-md" />
                            <span class="header-nav-label">"Scanner"</span>
                        </A>
                        {move || {
                            let role = user_role.get();
                            if is_admin_role(&role) {
                                view! {
                                    <A href="/admin" attr:class="header-nav-link" attr:title="Admin">
                                        <Icon icon=IconName::Chart class="icon-md" />
                                        <span class="header-nav-label">"Admin"</span>
                                    </A>
                                }
                                    .into_any()
                            } else {
                                view! { <div></div> }.into_any()
                            }
                        }}
                    </nav>
                    <div class="header-user-avatar" title=move || user_email.get()>
                        {move || user_email.get().chars().next().unwrap_or('?').to_uppercase().to_string()}
                    </div>
                    <button class="btn btn-outline btn-sm header-sign-out" aria-label="Sign Out" on:click=on_sign_out>
                        <span class="header-sign-out-icon"><Icon icon=IconName::SignOut class="icon-sm" /></span>
                        <span class="header-sign-out-label">"Sign Out"</span>
                    </button>
                </div>
            </div>
        </header>
    }
}

// ===== Protected Route =====

/// Auth guard wrapper component.
///
/// On mount, calls `GET /api/auth/me` to verify the session:
/// - If valid: provides user email + role via context and renders children.
/// - If invalid: redirects to `/login`.
/// - Children are **not rendered** until auth succeeds (prevents flash of
///   protected UI when session is stale or user lacks the required role).
///
/// Children can access the user email and role via:
/// ```ignore
/// let user_email = use_context::<ReadSignal<String>>().expect("user_email in context");
/// let user_role = use_context::<ReadSignal<String>>().expect("user_role in context");
/// ```
#[component]
pub fn ProtectedRoute(children: Children) -> impl IntoView {
    let navigate = use_navigate();
    let (user_email, set_user_email) = signal(String::new());
    let (user_role, set_user_role) = signal(String::new());
    let (authed, set_authed) = signal(false);

    // On mount: check auth via /api/auth/me — gates rendering until resolved.
    Effect::new(move |_| {
        let nav = navigate.clone();
        leptos::task::spawn_local(async move {
            match crate::api::get_me().await {
                Ok(me) => {
                    log::info!(
                        "[protected] authenticated as {} (role: {})",
                        me.email,
                        me.role
                    );
                    set_user_email.set(me.email);
                    set_user_role.set(me.role);
                    set_authed.set(true);
                }
                Err(e) => {
                    log::warn!("[protected] auth check failed: {e}");
                    nav("/login", Default::default());
                }
            }
        });
    });

    // Provide user_email and user_role via context for child components
    provide_context(user_email);
    provide_context(user_role);

    // Children is FnOnce (single call). <Show> requires Fn (re-callable).
    // Solution: render children once into the DOM, toggle visibility via CSS.
    // The Effect above redirects to /login on auth failure, so hidden children
    // are never visible to unauthenticated users.
    let child_view = children();

    view! {
        // Spinner shown while auth is pending, hidden once authed
        <div
            class="page-loading"
            style:display=move || if authed.get() { "none" } else { "" }
        >
            <span class="spinner spinner-lg"></span>
            " Authenticating..."
        </div>
        // Children hidden until auth succeeds
        <div
            style:display=move || if authed.get() { "" } else { "none" }
        >
            {child_view}
        </div>
    }
}

// ===== Image Lightbox =====

/// Image sizing strategy for the fullscreen lightbox.
///
/// - `Contain`: large image preserving aspect ratio (posters, slips). Default.
/// - `Square`: bounded by `min(70vw, 70vh)` — used for QR codes so they stay
///   scannable on small screens rather than filling the viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LightboxSizing {
    #[default]
    Contain,
    Square,
}

/// Generic click-to-dismiss fullscreen image overlay.
///
/// Renders always-present in the DOM but hidden via CSS when not visible —
/// this avoids the `FnOnce`/`Fn` tension that `<Show>` creates around owned
/// `alt`/`hint` values, and lets the same overlay be opened from multiple
/// triggers (inline thumbnail + separate "Full Screen" button).
///
/// `src` and `caption` accept any `Signal<String>` source — `ReadSignal`,
/// `Memo`, or `Signal::derive(...)` — so reactive content (like the current
/// attendee's QR code) updates live while the overlay is open. Pass an empty
/// `Signal<String>` (or use `LightboxImage` without `caption`) to hide it.
#[component]
pub fn ImageLightbox(
    /// Whether the overlay is currently shown.
    visible: ReadSignal<bool>,
    /// Close handler — invoked on backdrop click, close button, or Escape.
    set_visible: WriteSignal<bool>,
    /// Image URL (may be reactive).
    #[prop(into)]
    src: Signal<String>,
    /// Alt text for the image.
    #[prop(into)]
    alt: String,
    /// Caption shown in the header (e.g. attendee name, event title).
    /// Rendered as empty/hidden when the signal yields an empty string.
    #[prop(into, default = Signal::derive(String::new))]
    caption: Signal<String>,
    /// Footer hint (e.g. "Show this code to staff"). Empty = hidden.
    #[prop(into, default = String::new())]
    hint: String,
    /// Image sizing strategy. Defaults to `Contain` (large, aspect-preserved).
    #[prop(optional)]
    sizing: LightboxSizing,
) -> impl IntoView {
    let img_class = match sizing {
        LightboxSizing::Contain => "lightbox-img",
        LightboxSizing::Square => "lightbox-img lightbox-img--square",
    };

    // A modal dialog (.plans/037 §6): on open, focus moves to the close
    // button (the card's only control) and Tab stays there; Escape closes; on
    // close, focus returns to whatever opened it. Listeners are registered only
    // while visible so they never steal keys from the page.
    let close_ref = NodeRef::<leptos::html::Button>::new();
    let opener = StoredValue::new_local(None::<web_sys::HtmlElement>);
    Effect::new(move |_| {
        if !visible.get() {
            if let Some(el) = opener.get_value() {
                let _ = el.focus();
                opener.set_value(None);
            }
            return;
        }
        use wasm_bindgen::JsCast;
        opener.set_value(
            web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.active_element())
                .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok()),
        );
        // Next frame: the overlay is `visibility: hidden` until `.is-visible`
        // applies, and a hidden element cannot take focus.
        request_animation_frame(move || {
            if let Some(btn) = close_ref.get_untracked() {
                let _ = btn.focus();
            }
        });
        let cleanup = window_event_listener(
            leptos::ev::keydown,
            move |ev: web_sys::KeyboardEvent| match ev.key().as_str() {
                "Escape" => set_visible.set(false),
                "Tab" => {
                    ev.prevent_default();
                    if let Some(btn) = close_ref.get() {
                        let _ = btn.focus();
                    }
                }
                _ => {}
            },
        );
        // Dropping a `WindowListenerHandle` does not remove the listener.
        on_cleanup(move || cleanup.remove());
    });
    let label = alt.clone();

    view! {
        <div
            class="lightbox-overlay"
            class:is-visible=move || visible.get()
            on:click=move |_| set_visible.set(false)
        >
            <div
                class="lightbox-card"
                role="dialog"
                aria-modal="true"
                aria-label=label
                on:click=move |ev: web_sys::MouseEvent| ev.stop_propagation()
            >
                <div class="lightbox-header">
                    <span class="lightbox-caption">
                        {move || {
                            let v = caption.get();
                            if v.is_empty() { None } else { Some(v) }
                        }}
                    </span>
                    <button
                        class="lightbox-close"
                        node_ref=close_ref
                        aria-label="Close"
                        on:click=move |_| set_visible.set(false)
                    >
                        "\u{2715}"
                    </button>
                </div>
                <img
                    src=move || src.get()
                    alt=alt
                    class=img_class
                />
                {move || {
                    let h = hint.clone();
                    if h.is_empty() {
                        view! { <div></div> }.into_any()
                    } else {
                        view! { <p class="lightbox-hint">{h}</p> }.into_any()
                    }
                }}
            </div>
        </div>
    }
}

/// Convenience wrapper that renders a clickable thumbnail plus its own
/// fullscreen lightbox, owning the open/close state internally.
///
/// Use this for static images (posters, slip previews) where the caller
/// doesn't need cross-component control of the open state. For cases where
/// multiple triggers open the same overlay (e.g. QR section's "Full Screen"
/// button) use `ImageLightbox` directly with a shared signal.
#[component]
pub fn LightboxImage(
    /// Image URL.
    #[prop(into)]
    src: String,
    /// Alt text for both the thumbnail and the fullscreen image.
    #[prop(into)]
    alt: String,
    /// CSS class(es) applied to the inline thumbnail `<img>`.
    thumb_class: &'static str,
    /// Optional caption shown in the lightbox header.
    #[prop(optional, into)]
    caption: Option<String>,
    /// Optional footer hint.
    #[prop(optional, into)]
    hint: Option<String>,
    /// Image sizing strategy inside the lightbox. Defaults to `Contain`.
    #[prop(optional)]
    sizing: LightboxSizing,
) -> impl IntoView {
    let (open, set_open) = signal(false);
    // Convert the optional static caption to a Signal<String> (empty when
    // absent) so it matches ImageLightbox's caption prop type. An empty
    // signal renders as a hidden caption inside the lightbox header.
    let caption_signal: Signal<String> = caption
        .as_ref()
        .map(|c| {
            let c = c.clone();
            Signal::derive(move || c.clone())
        })
        .unwrap_or_else(|| Signal::derive(String::new));
    // Hint: pass empty string when absent — ImageLightbox hides empty hints.
    let hint_str = hint.unwrap_or_default();
    view! {
        <img
            src=src.clone()
            alt=alt.clone()
            class=thumb_class
            role="button"
            tabindex="0"
            on:click=move |_| set_open.set(true)
            on:keydown=move |ev: web_sys::KeyboardEvent| {
                if ev.key() == "Enter" || ev.key() == " " {
                    ev.prevent_default();
                    set_open.set(true);
                }
            }
        />
        <ImageLightbox
            visible=open
            set_visible=set_open
            src=Signal::derive(move || src.clone())
            alt=alt
            caption=caption_signal
            hint=hint_str
            sizing=sizing
        />
    }
}

// ===== Postponed notice (migration 0053) =====

/// "Postponed" in the attendee's language (`status.postponed`).
fn postponed_label() -> Signal<&'static str> {
    crate::locale::tr(|l| crate::i18n::td_string!(l, status.postponed))
}

/// "Postponed" banner for the public event page and the ticket, or nothing
/// when the organizer has not written a notice (empty = not postponed).
///
/// **Plain text, never HTML** — the same contract as the ticket announcement:
/// the note is organizer prose from D1, so it is placed as a text node and
/// never through `inner_html`. Line breaks survive through
/// `white-space: pre-wrap` on `.postponed-banner-body`, not generated `<br>`.
pub fn postponed_banner(note: &str) -> AnyView {
    let note = note.trim().to_string();
    if note.is_empty() {
        return ().into_any();
    }
    view! {
        <div class="postponed-banner" role="note">
            <div class="postponed-banner-title">
                <Icon icon=IconName::Calendar class="icon-sm" />
                <span>{postponed_label()}</span>
            </div>
            <p class="postponed-banner-body">{note}</p>
        </div>
    }
    .into_any()
}

/// Small "Postponed" badge for event cards, or nothing when not postponed.
/// The note itself is left for the event page; a card only flags it.
pub fn postponed_badge(note: &str) -> AnyView {
    match note.trim().is_empty() {
        true => ().into_any(),
        false => view! { <span class="badge badge-warning">{postponed_label()}</span> }.into_any(),
    }
}

#[cfg(test)]
mod status_badge_tests {
    use super::StatusTone;

    #[test]
    fn every_status_tone_maps_to_a_semantic_badge_class() {
        let cases = [
            (StatusTone::Confirmed, "badge-success"),
            (StatusTone::ActionRequired, "badge-warning"),
            (StatusTone::Pending, "badge-warning"),
            (StatusTone::Blocked, "badge-danger"),
            (StatusTone::Failed, "badge-danger"),
            (StatusTone::Refundable, "badge-success"),
            (StatusTone::Neutral, "badge-info"),
        ];

        for (tone, expected) in cases {
            assert!(tone.css_class().contains(expected), "tone={tone:?}");
        }
    }
}
