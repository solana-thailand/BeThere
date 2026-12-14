#![allow(dead_code)]
//! R2 storage helpers for slip images, refund proofs, badge SVGs, and NFT metadata.
//!
//! The `ASSETS_BUCKET` R2 binding provides zero-egress object storage on Cloudflare's
//! edge network. Key prefixes organize different asset types:
//!
//! | Prefix | Content | Example Key |
//! |--------|---------|-------------|
//! | `slips/` | THB payment slip images | `slips/{event_id}/{attendee_id}.jpg` |
//! | `refunds/` | Refund transfer receipts | `refunds/{event_id}/{attendee_id}.jpg` |
//! | `badges/` | Event badge SVG files | `badges/{event_id}.svg` |
//! | `posters/` | Event marketing posters | `posters/{event_id}.{ext}` |
//! | `og/` | Browser-made 1200×630 share cards | `og/{event_id}.png` |
//! | `metadata/` | NFT metadata JSON | `metadata/{event_id}.json` |
//! | `exports/` | Walk-in CSV exports | `exports/{event_id}/{timestamp}.csv` |
//! | `credit-payouts/` | Held-credit payout transfer slips | `credit-payouts/{org}/{owner}/{request}.jpg` |

use axum::{
    extract::Path,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use event_checkin_domain::image_kind::{ImageKind, SNIFF_LEN};
use worker::{Bucket, Result};

// `JsString` for building JS string args when calling the raw R2 binding directly.
use js_sys::JsString;

// `Digest` trait is needed for `Md5::digest` (R2 put checksum workaround).
use md5::Digest;

use crate::state::AppState;

/// R2 key prefix for THB payment slip images.
pub const PREFIX_SLIPS: &str = "slips/";

/// R2 key prefix for refund transfer receipt images.
pub const PREFIX_REFUNDS: &str = "refunds/";

/// R2 key prefix for event badge SVG files.
pub const PREFIX_BADGES: &str = "badges/";

/// R2 key prefix for event marketing poster images.
pub const PREFIX_POSTERS: &str = "posters/";

/// R2 key prefix for the per-event share cards (`.issues/183`).
pub const PREFIX_OG: &str = "og/";

/// R2 key prefix for NFT metadata JSON files.
pub const PREFIX_METADATA: &str = "metadata/";

/// R2 key prefix for walk-in CSV export files.
pub const PREFIX_EXPORTS: &str = "exports/";

/// R2 key prefix for the organizer's transfer slip of a held-credit payout
/// (`.issues/190`). Staff-only, like `refunds/`.
pub const PREFIX_CREDIT_PAYOUTS: &str = "credit-payouts/";

/// The R2 key (without extension) of one credit payout's transfer slip:
/// `credit-payouts/{org}/{owner}/{request}`.
///
/// - `org`: the organization the payout is for, `default` for the default
///   (empty-id) organization — a key segment cannot be empty.
/// - `owner`: BLAKE3 of the lowercased contact email, first 16 hex chars. The
///   key is logged on upload, and an email in it would put the address in the
///   log stream (Issue 070).
/// - `request`: the request's `requested_at` reduced to digits, so a new
///   request never overwrites an earlier payout's slip.
///
/// Every segment is `[a-z0-9_-]`, so the key is also a valid URL path.
pub fn credit_payout_key(organization_id: &str, email: &str, requested_at: &str) -> String {
    let org = credit_payout_org_segment(organization_id);
    let owner = blake3::hash(email.trim().to_lowercase().as_bytes()).to_hex();
    let request: String = requested_at.chars().filter(char::is_ascii_digit).collect();
    format!("{PREFIX_CREDIT_PAYOUTS}{org}/{}/{request}", &owner[..16])
}

/// The `{org}` key segment of [`credit_payout_key`]: `default` for the
/// default (empty-id) organization, otherwise the id lowercased with anything
/// outside `[a-z0-9_-]` replaced by `_`.
pub fn credit_payout_org_segment(organization_id: &str) -> String {
    match organization_id.trim() {
        "" => "default".to_string(),
        id => id
            .chars()
            .map(
                |c| match c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    true => c.to_ascii_lowercase(),
                    false => '_',
                },
            )
            .collect(),
    }
}

/// The staff-only serving URL of a payout slip stored under `key`
/// (`GET /api/storage/credit-payouts/…`).
pub fn credit_payout_url(key: &str) -> String {
    format!("/api/storage/{key}")
}

/// A payout slip URL as recorded in the audit log, made servable. Payouts
/// before 2026-10-09 recorded `/api/credit-payouts/…`, which no route serves
/// (the slip itself is in R2 under the same key).
pub fn servable_credit_payout_url(recorded: &str) -> String {
    match recorded.strip_prefix("/api/") {
        Some(key) if key.starts_with(PREFIX_CREDIT_PAYOUTS) => credit_payout_url(key),
        _ => recorded.to_string(),
    }
}

/// Build an R2 key for a THB payment slip image.
pub fn slip_key(event_id: &str, attendee_id: &str) -> String {
    format!("{PREFIX_SLIPS}{event_id}/{attendee_id}")
}

/// Build an R2 key for a refund transfer receipt.
pub fn refund_key(event_id: &str, attendee_id: &str) -> String {
    format!("{PREFIX_REFUNDS}{event_id}/{attendee_id}")
}

/// Build an R2 key for an event badge SVG.
pub fn badge_key(event_id: &str) -> String {
    format!("{PREFIX_BADGES}{event_id}.svg")
}

/// Build an R2 key for an event marketing poster.
/// Extension is derived from the uploaded content-type (png/jpg/webp/svg).
pub fn poster_key(event_id: &str, ext: &str) -> String {
    format!("{PREFIX_POSTERS}{event_id}.{ext}")
}

/// Build the R2 key of an event's share card. Keyed by event id, never by
/// slug: a slug can change and be reused.
pub fn og_card_key(event_id: &str) -> String {
    format!("{PREFIX_OG}{event_id}.png")
}

/// Build the R2 key for an event's "I showed up" card (Super GOAT SG4).
pub fn og_showed_key(event_id: &str) -> String {
    format!("{PREFIX_OG}showed/{event_id}.png")
}

/// Build an R2 key for an NFT metadata JSON file.
pub fn metadata_key(event_id: &str) -> String {
    format!("{PREFIX_METADATA}{event_id}.json")
}

/// Build an R2 key for a walk-in CSV export.
pub fn export_key(event_id: &str, timestamp: &str) -> String {
    format!("{PREFIX_EXPORTS}{event_id}/{timestamp}.csv")
}

/// Upload bytes to R2 with the given key. Returns the public URL path
/// (not the full URL — Workers serves via route).
///
/// NOTE: `content_type` is intentionally NOT set as R2 `http_metadata`, and
/// an MD5 checksum IS provided via `.md5(...)`. Both work around defects in
/// `worker` 0.8.x:
///   - The default `HttpMetadata.cache_expiry` (`Option::None`) serializes to
///     JS `null`, which Cloudflare's R2 binding rejects ("cacheExpiry ... not
///     of type 'date'"). Serving (`serve_r2_object`) derives Content-Type
///     from the key extension via `content_type_from_key`, so the stored
///     metadata is unused anyway.
///   - `PutOptionsBuilder` unconditionally sends an `md5` field (the default
///     `checksum_algorithm` is "md5") whose value is `null` when no checksum
///     is set — also rejected ("md5 ... not of type 'JsBufferSource or
///     string''). We compute the real MD5 so the field is valid.
///
/// The `content_type` arg is kept for logging/tracing only.
pub async fn put_bytes(
    bucket: &Bucket,
    key: &str,
    data: Vec<u8>,
    content_type: &str,
) -> Result<String> {
    // R2 expects an MD5 digest here (matches the builder's default algorithm).
    let digest = md5::Md5::digest(&data).to_vec();

    bucket
        .put(key, data)
        .md5(digest)
        .execute()
        .await
        .map_err(|e| worker::Error::RustError(format!("R2 put failed for key '{key}': {e:?}")))?;

    tracing::debug!(key = %key, content_type = %content_type, "R2 object written");
    Ok(key.to_string())
}

/// An R2 object that has been located but whose body has not been read.
///
/// Split from reading the body so a caller can answer a conditional request
/// from the entity tag alone. For a 3.9 MB poster, a revalidation that matches
/// used to copy the whole object into WASM memory and send it again; now it
/// costs one R2 lookup and a 304.
pub struct R2Found {
    /// R2's `httpEtag` — already quoted, ready for an `ETag` header.
    pub http_etag: Option<String>,
    obj: js_sys::Object,
}

/// Locate an R2 object by key. Returns `None` if the key doesn't exist.
///
/// Calls the R2 `get` binding **directly** via the raw JS handle instead of
/// `worker::Bucket::get`, because the `worker` 0.8.x get builder always sends
/// `{ onlyIf: null, range: null }`, and the `range: null` makes R2 throw
/// internal error 10001 on every get (even for missing keys). Calling
/// `bucket.get(key)` with no options avoids the bug.
pub async fn get_object(bucket: &js_sys::Object, key: &str) -> Result<Option<R2Found>> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    // bucket.get(key) — call the JS method with no options object.
    let get_fn = js_sys::Reflect::get(bucket.as_ref(), &JsString::from("get"))
        .map_err(|e| worker::Error::RustError(format!("R2 get lookup failed: {e:?}")))?;
    let get_fn: js_sys::Function = get_fn
        .dyn_into()
        .map_err(|_| worker::Error::RustError("R2 bucket.get is not a function".into()))?;

    let promise = get_fn
        .call1(bucket.as_ref(), &JsString::from(key))
        .map_err(|e| worker::Error::RustError(format!("R2 get(key) threw: {e:?}")))?;
    let promise: js_sys::Promise = promise.into();

    let value = JsFuture::from(promise).await?;

    // Missing key → R2 returns null.
    if value.is_null() || value.is_undefined() {
        return Ok(None);
    }

    let obj = js_sys::Object::from(value);
    let http_etag = js_sys::Reflect::get(&obj, &JsString::from("httpEtag"))
        .ok()
        .and_then(|v| v.as_string())
        .filter(|e| !e.is_empty());
    Ok(Some(R2Found { http_etag, obj }))
}

/// Materialize a located object's body via `new Response(body).arrayBuffer()`.
pub async fn read_body(found: &R2Found) -> Result<Vec<u8>> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    let r2_obj = &found.obj;

    // body is a ReadableStream (or undefined if the object has no body).
    let body = js_sys::Reflect::get(r2_obj, &JsString::from("body"))
        .map_err(|e| worker::Error::RustError(format!("R2 object.body access failed: {e:?}")))?;
    if body.is_null() || body.is_undefined() {
        return Err(worker::Error::RustError(
            "R2 object has no body (onlyIf precondition may have failed)".into(),
        ));
    }

    // Materialize the stream via Response.arrayBuffer().
    let response = web_sys::Response::new_with_opt_readable_stream(Some(body.unchecked_ref()))
        .map_err(|e| worker::Error::RustError(format!("new Response(stream) failed: {e:?}")))?;
    let ab_promise = response
        .array_buffer()
        .map_err(|e| worker::Error::RustError(format!("Response.arrayBuffer() failed: {e:?}")))?;
    let ab = JsFuture::from(ab_promise).await?;

    let arr = js_sys::Uint8Array::new(&ab);
    let mut out = vec![0u8; arr.length() as usize];
    arr.copy_to(&mut out);
    Ok(out)
}

/// Who may keep a copy of a served object.
///
/// Chosen by the route, because only the route knows what the bytes are. The
/// serving path used to hard-code `public, max-age=86400` for every prefix, so
/// staff-only THB payment slips and refund receipts went out marked `public` —
/// which under RFC 9111 §3.5 is precisely the directive that lets a shared
/// cache store a response to an authenticated request (`.issues/114`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    /// Marketing assets anyone may see: posters, badges.
    Public,
    /// Personal or financial documents: never stored by any cache.
    Private,
    /// Public, but must be removable on request: the landing's event photos.
    /// Kept for an hour at most, so a photo taken down stops showing soon.
    Removable,
    /// Public and redrawn whenever the organizer saves the event: the share
    /// cards. An hour, so an edit reaches a fresh crawl the same day.
    Regenerated,
}

impl Visibility {
    pub fn cache_control(self) -> &'static str {
        match self {
            Self::Public => "public, max-age=86400",
            Self::Private => "private, no-store",
            Self::Removable | Self::Regenerated => "public, max-age=3600",
        }
    }
}

/// Does an `If-None-Match` header match this entity tag? (RFC 9110 §13.1.2)
///
/// Weak comparison, which is what `If-None-Match` specifies: a `W/` prefix on
/// either side is ignored. `*` matches any existing representation. The header
/// may list several tags separated by commas.
pub fn if_none_match_hits(header: &str, etag: &str) -> bool {
    let opaque = |tag: &str| tag.trim().trim_start_matches("W/").to_string();
    let wanted = opaque(etag);
    header
        .split(',')
        .map(str::trim)
        .any(|candidate| candidate == "*" || (!candidate.is_empty() && opaque(candidate) == wanted))
}

/// Delete an object from R2 by key.
pub async fn delete(bucket: &Bucket, key: &str) -> Result<()> {
    bucket.delete(key).await
}

/// Check if an object exists in R2 (head only, no body download).
pub async fn exists(bucket: &Bucket, key: &str) -> Result<bool> {
    let object = bucket.head(key).await?;
    Ok(object.is_some())
}

/// Identify the image in a base64 payload (the part of a data URL after the
/// comma) from its leading bytes.
///
/// Decodes only the base64 quanta that cover [`SNIFF_LEN`] bytes, so a
/// multi-megabyte slip costs 16 characters of decoding. `None` means the
/// payload is not valid base64 at its start, or not a JPEG, PNG or WebP.
pub fn sniff_base64_image(payload: &str) -> Option<ImageKind> {
    use base64::Engine;
    let prefix_len = SNIFF_LEN.div_ceil(3) * 4;
    let bytes = payload.trim_start().as_bytes();
    let prefix = &bytes[..bytes.len().min(prefix_len)];
    let head = base64::engine::general_purpose::STANDARD
        .decode(prefix)
        .ok()?;
    ImageKind::sniff(&head)
}

/// The declared type, with parameters like "; charset=utf-8" stripped.
pub fn base_mime(ct: &str) -> &str {
    ct.split(';').next().unwrap_or("").trim()
}

/// Accept a poster only when the label and the bytes agree on PNG, JPEG or
/// WebP. Anything else (SVG included) is refused.
pub fn poster_kind(content_type: &str, bytes: &[u8]) -> std::result::Result<ImageKind, String> {
    let declared = ImageKind::from_mime(base_mime(content_type)).ok_or_else(|| {
        format!("unsupported poster content-type '{content_type}' (expected image/png, image/jpeg or image/webp)")
    })?;
    match ImageKind::sniff(bytes) {
        Some(found) if found == declared => Ok(found),
        Some(found) => Err(format!(
            "poster bytes are {} but the upload says '{content_type}'",
            found.mime()
        )),
        None => Err("poster bytes are not a PNG, JPEG or WebP image".into()),
    }
}

/// Extract file extension from a filename for content-type mapping.
///
/// Used when serving R2 objects to set the correct `Content-Type` header.
pub fn content_type_from_key(key: &str) -> &'static str {
    match key.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "json" => "application/json",
        "csv" => "text/csv",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Legacy alias — prefer `content_type_from_key`.
pub fn content_type_from_filename(filename: &str) -> &'static str {
    content_type_from_key(filename)
}

// ---------------------------------------------------------------------------
// R2 serving handlers — specific routes per prefix
// ---------------------------------------------------------------------------

/// GET /api/storage/slips/{event_id}/{attendee_id}
///
/// Serves a THB payment slip image from R2. Staff-only financial document.
#[worker::send]
pub async fn serve_slip(
    crate::state::RequestState(state): crate::state::RequestState,
    Path((event_id, attendee_id)): Path<(String, String)>,
) -> Response {
    let key = format!("{PREFIX_SLIPS}{event_id}/{attendee_id}");
    serve_r2_object(&state, &key, Visibility::Private, None).await
}

/// GET /api/storage/refunds/{event_id}/{attendee_id}
///
/// Serves a refund transfer receipt image from R2. Staff-only financial document.
#[worker::send]
pub async fn serve_refund(
    crate::state::RequestState(state): crate::state::RequestState,
    Path((event_id, attendee_id)): Path<(String, String)>,
) -> Response {
    let key = format!("{PREFIX_REFUNDS}{event_id}/{attendee_id}");
    serve_r2_object(&state, &key, Visibility::Private, None).await
}

/// GET /api/storage/credit-payouts/{org}/{owner}/{request}
///
/// Serves a held-credit payout transfer slip (`credit_payout_key`). Staff-only
/// financial document, like the refund receipts above.
#[worker::send]
pub async fn serve_credit_payout(
    crate::state::RequestState(state): crate::state::RequestState,
    Path((org, owner, request)): Path<(String, String, String)>,
) -> Response {
    let key = format!("{PREFIX_CREDIT_PAYOUTS}{org}/{owner}/{request}");
    serve_r2_object(&state, &key, Visibility::Private, None).await
}

/// GET /api/storage/badges/{event_id}
///
/// Serves an event badge SVG from R2.
#[worker::send]
pub async fn serve_badge(
    crate::state::RequestState(state): crate::state::RequestState,
    Path(event_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    serve_r2_object(
        &state,
        &badge_key(&event_id),
        Visibility::Public,
        if_none_match(&headers),
    )
    .await
}

/// GET /api/storage/posters/{event_id}
///
/// Serves an event marketing poster from R2. `serve_r2_object` tries common
/// image extensions (.png/.jpg/.webp/.svg) so the served path is extension-agnostic,
/// letting organizers re-upload in a different format without changing the stored URL.
#[worker::send]
pub async fn serve_poster(
    crate::state::RequestState(state): crate::state::RequestState,
    Path(event_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let key = format!("{PREFIX_POSTERS}{event_id}");
    serve_r2_object(&state, &key, Visibility::Public, if_none_match(&headers)).await
}

/// GET /api/storage/og/{event_id}
///
/// Serves an event's browser-made share card (`og/{event_id}.png`,
/// `.issues/183`). The exact key is tried first, so a hit costs one R2 get.
#[worker::send]
pub async fn serve_og_card(
    crate::state::RequestState(state): crate::state::RequestState,
    Path(event_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !crate::og_meta::is_safe_id(&event_id) {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    serve_r2_object(
        &state,
        &og_card_key(&event_id),
        Visibility::Regenerated,
        if_none_match(&headers),
    )
    .await
}

/// GET /api/storage/og-showed/{event_id}: the event's "I showed up" card
/// (Super GOAT SG4). Public, like the event card: it names the event only.
#[worker::send]
pub async fn serve_og_showed(
    crate::state::RequestState(state): crate::state::RequestState,
    Path(event_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !crate::og_meta::is_safe_id(&event_id) {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    serve_r2_object(
        &state,
        &og_showed_key(&event_id),
        Visibility::Regenerated,
        if_none_match(&headers),
    )
    .await
}

/// GET /api/storage/landing-photos/{name}
///
/// Serves a landing photo or thumbnail from R2, but only a name on the list
/// in `landing-photos.jsonl`: deleting a line takes the photo down even
/// before its object is deleted, and nothing else under the prefix is
/// reachable (.plans/043 L9).
#[worker::send]
pub async fn serve_landing_photo(
    crate::state::RequestState(state): crate::state::RequestState,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    if !crate::landing_photos::is_listed(&crate::landing_photos::photos(), &name) {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    }
    let key = format!("{}{name}", crate::landing_photos::PREFIX);
    serve_r2_object(&state, &key, Visibility::Removable, if_none_match(&headers)).await
}

fn if_none_match(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
}

/// Internal: serve an R2 object by key, trying common image extensions if
/// the exact key isn't found.
///
/// Distinguishes "key not found" (HTTP 404) from an actual R2 error
/// (HTTP 500). Previously *any* R2 error was masked as 404, which hid
/// failures like the `worker` 0.8.x get-options `null`-serialization bug.
///
/// `if_none_match` is honoured only for [`Visibility::Public`]: a private
/// document carries no validator, so there is nothing for a client to match.
async fn serve_r2_object(
    state: &AppState,
    key: &str,
    visibility: Visibility,
    if_none_match: Option<&str>,
) -> Response {
    // Reads use the RAW R2 handle to bypass the worker 0.8.x get-options bug
    // (see get_object). Head/exists use the typed Bucket, which is unaffected.
    let Some(bucket_raw) = state.r2_raw.as_ref() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "R2 storage not configured (raw binding missing)",
        )
            .into_response();
    };
    let bucket_typed = state.r2.as_ref();

    // Try the exact key first, then common image extensions.
    let candidates = [
        key.to_string(),
        format!("{key}.jpg"),
        format!("{key}.png"),
        format!("{key}.webp"),
        format!("{key}.svg"),
    ];

    // Track the most recent R2 error separately from "not found" so we can
    // return 500 (R2 broken) vs 404 (genuinely missing).
    let mut last_error: Option<String> = None;

    for candidate in &candidates {
        match get_object(bucket_raw, candidate).await {
            Ok(Some(found)) => {
                let content_type = content_type_from_key(candidate);
                let cache_control = visibility.cache_control();
                let etag = match visibility {
                    Visibility::Public | Visibility::Removable | Visibility::Regenerated => {
                        found.http_etag.as_deref()
                    }
                    Visibility::Private => None,
                };
                // A matching validator means the client already holds these
                // bytes: answer before the body is copied into WASM memory.
                if let (Some(etag), Some(wanted)) = (etag, if_none_match)
                    && if_none_match_hits(wanted, etag)
                {
                    tracing::debug!(key = %candidate, "R2 object not modified");
                    return (
                        StatusCode::NOT_MODIFIED,
                        [(header::CACHE_CONTROL, cache_control), (header::ETAG, etag)],
                    )
                        .into_response();
                }
                let bytes = match read_body(&found).await {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        tracing::warn!(key = %candidate, error = ?e, "R2 body read error");
                        last_error = Some(format!("{e:?}"));
                        continue;
                    }
                };
                tracing::info!(key = %candidate, content_type = %content_type, size = bytes.len(), "serving R2 object");
                let mut response = (
                    StatusCode::OK,
                    [
                        (header::CONTENT_TYPE, content_type),
                        (header::CACHE_CONTROL, cache_control),
                    ],
                    bytes,
                )
                    .into_response();
                if let Some(value) = etag.and_then(|e| header::HeaderValue::from_str(e).ok()) {
                    response.headers_mut().insert(header::ETAG, value);
                }
                // A legacy SVG poster is a document that can run script.
                // `<img>` ignores this header and still draws it; opening the
                // URL directly now downloads it instead of rendering it on
                // this origin (see `poster_kind`).
                if candidate.ends_with(".svg") {
                    response.headers_mut().insert(
                        header::CONTENT_DISPOSITION,
                        header::HeaderValue::from_static("attachment"),
                    );
                }
                return response;
            }
            Ok(None) => {
                tracing::debug!(key = %candidate, "R2 object not found, trying next extension");
                continue;
            }
            Err(e) => {
                // Record the error but keep trying other extensions — a
                // transient/serialization error on one key shouldn't mask a
                // valid object stored under a different extension.
                tracing::warn!(key = %candidate, error = ?e, "R2 get error");
                last_error = Some(format!("{e:?}"));
                continue;
            }
        }
    }

    if let Some(err) = last_error {
        // An R2-level error occurred (not merely "missing"). Surface it as 500
        // with the underlying error so it is diagnosable instead of masked.
        tracing::error!(base_key = %key, error = %err, "R2 serve failed after trying all extensions");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("R2 read failed: {err}"),
        )
            .into_response();
    }

    tracing::info!(base_key = %key, "R2 object not found under any extension");

    // Independent existence probe via `head` (uses a different code path than
    // `get` — no options object — so it helps distinguish "object genuinely
    // missing" from a broken `get` builder).
    if let Some(bucket_typed) = bucket_typed {
        for probe_ext in ["png", "jpg", "webp", "svg"] {
            let probe_key = format!("{key}.{probe_ext}");
            match exists(bucket_typed, &probe_key).await {
                Ok(true) => {
                    tracing::error!(probe_key = %probe_key, "HEAD says object EXISTS but get returned nothing — get builder is broken");
                }
                Ok(false) => {
                    tracing::debug!(probe_key = %probe_key, "HEAD confirms object absent");
                }
                Err(e) => {
                    tracing::warn!(probe_key = %probe_key, error = ?e, "HEAD probe failed");
                }
            }
        }
    }

    (StatusCode::NOT_FOUND, "object not found").into_response()
}
