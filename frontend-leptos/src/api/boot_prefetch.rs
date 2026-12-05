//! The page's own data, fetched while the wasm is still downloading.
//!
//! On `/e/{slug}` and `/ticket/{id}`, the boot script in index.html starts
//! the page's API request at once and parks the promise on
//! `window.__bethereBoot`. The first GET of exactly that URL with the same
//! Authorization takes it instead of asking again, so the request runs in
//! parallel with the 1 MB wasm rather than after it.
//!
//! One use only, and only while fresh: anything else falls through to a
//! normal fetch, as does a prefetch that failed (no network), so offline and
//! error handling are unchanged.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::Response;

/// Where the boot script parks its request.
const BOOT_KEY: &str = "__bethereBoot";
/// A prefetch older than this is not used: the page is long past boot.
pub const MAX_AGE_MS: f64 = 20_000.0;

/// What the boot script recorded about its request.
pub struct BootRequest<'a> {
    pub url: &'a str,
    /// The Authorization header it sent ("" = none).
    pub auth: &'a str,
    pub started_ms: f64,
}

/// Whether the app's GET may take the boot request's response: same URL,
/// same Authorization (so the server answered the same question), and young
/// enough to be the page's first load.
pub fn usable(boot: &BootRequest, url: &str, auth: &str, now_ms: f64) -> bool {
    boot.url == url && boot.auth == auth && now_ms - boot.started_ms <= MAX_AGE_MS
}

/// The Authorization value in a header list ("" = none).
pub fn auth_header<'a>(headers: &[(&str, &'a str)]) -> &'a str {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
        .map(|(_, v)| *v)
        .unwrap_or("")
}

fn field(obj: &JsValue, key: &str) -> Option<JsValue> {
    js_sys::Reflect::get(obj, &JsValue::from_str(key))
        .ok()
        .filter(|v| !v.is_undefined() && !v.is_null())
}

/// The boot request's response, if it answers this GET. Taken once: a
/// match removes it, whatever the outcome.
pub(crate) async fn take(url: &str, headers: &[(&str, &str)]) -> Option<Response> {
    let window = web_sys::window()?;
    let boot = field(&window, BOOT_KEY)?;
    let boot_url = field(&boot, "url")?.as_string()?;
    let boot_auth = field(&boot, "auth")
        .and_then(|v| v.as_string())
        .unwrap_or_default();
    let started_ms = field(&boot, "at")?.as_f64()?;
    let request = BootRequest {
        url: &boot_url,
        auth: &boot_auth,
        started_ms,
    };
    if !usable(&request, url, auth_header(headers), js_sys::Date::now()) {
        return None;
    }
    let _ = js_sys::Reflect::delete_property(
        window.unchecked_ref::<js_sys::Object>(),
        &JsValue::from_str(BOOT_KEY),
    );
    let promise: js_sys::Promise = field(&boot, "res")?.dyn_into().ok()?;
    let response = JsFuture::from(promise)
        .await
        .ok()?
        .dyn_into::<Response>()
        .ok()?;
    log::info!("[boot] used the prefetched {url}");
    Some(response)
}
