//! Thin fetch wrapper using `web_sys` directly.
//!
//! Replaces `gloo::net::http::Request` to avoid pulling in the entire gloo crate.
//! Uses `web_sys::window().fetch_with_request()` + `wasm_bindgen_futures::JsFuture`.

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Request, RequestCache, RequestInit, RequestMode, Response};

use super::types::ApiError;

/// Perform a fetch with the given method, URL, optional headers, and optional body.
///
/// Returns the raw `web_sys::Response`.
pub(crate) async fn fetch(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<String>,
) -> Result<Response, ApiError> {
    fetch_inner(method, url, headers, body, false).await
}

/// Shared fetch implementation with optional cache bypass.
async fn fetch_inner(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<String>,
    no_cache: bool,
) -> Result<Response, ApiError> {
    // The page's first load may already be in flight from the boot script.
    if method == "GET"
        && body.is_none()
        && let Some(response) = super::boot_prefetch::take(url, headers).await
    {
        return Ok(response);
    }

    let opts = RequestInit::new();
    opts.set_method(method);
    opts.set_mode(RequestMode::Cors);
    if no_cache {
        opts.set_cache(RequestCache::NoStore);
    }

    if let Some(ref body_str) = body {
        opts.set_body(&JsValue::from_str(body_str));
    }

    let request = Request::new_with_str_and_init(url, &opts).map_err(|e| ApiError {
        message: format!("Failed to create request: {e:?}"),
        status: 0,
    })?;

    let req_headers = request.headers();
    for (key, value) in headers {
        req_headers.set(key, value).map_err(|e| ApiError {
            message: format!("Failed to set header: {e:?}"),
            status: 0,
        })?;
    }

    let window = web_sys::window().ok_or_else(|| ApiError {
        message: "No window".to_string(),
        status: 0,
    })?;

    let promise = window.fetch_with_request(&request);
    let resp_value = JsFuture::from(promise).await.map_err(|e| ApiError {
        message: format!("{}: {e:?}", super::types::NETWORK_ERROR_PREFIX),
        status: 0,
    })?;

    Ok(Response::from(resp_value))
}

/// Read the response body as text.
pub(crate) async fn response_text(response: &Response) -> Result<String, ApiError> {
    let promise = response.text().map_err(|e| ApiError {
        message: format!("Failed to get response text promise: {e:?}"),
        status: 0,
    })?;
    let text_value = JsFuture::from(promise).await.map_err(|e| ApiError {
        message: format!("Failed to read response text: {e:?}"),
        status: 0,
    })?;
    text_value.as_string().ok_or_else(|| ApiError {
        message: "Response text is not a string".to_string(),
        status: 0,
    })
}

/// Read the response body as JSON, parse into type T.
pub(crate) async fn response_json<T: serde::de::DeserializeOwned>(
    response: &Response,
) -> Result<T, ApiError> {
    let text = response_text(response).await?;
    serde_json::from_str(&text).map_err(|e| ApiError {
        message: format!("Failed to parse JSON: {e}"),
        status: 0,
    })
}

/// Read the response body as raw bytes via `ArrayBuffer`.
///
/// Used for the zero-copy wire path (Plan 014 Phase 1.3): when the worker
/// responds with `Content-Type: application/x-bethere-bin`, the body is a
/// BLAKE3-committed binary envelope that decoders cast in place via
/// `bytemuck::from_bytes` — no string round-trip, no JSON parse.
///
/// The single copy here (ArrayBuffer → `Vec<u8>`) is unavoidable in the
/// WASM↔JS boundary; the savings come from skipping `serde_json` on the result.
pub(crate) async fn response_array_buffer(response: &Response) -> Result<Vec<u8>, ApiError> {
    let promise = response.array_buffer().map_err(|e| ApiError {
        message: format!("Failed to get response array_buffer promise: {e:?}"),
        status: 0,
    })?;
    let ab_value = JsFuture::from(promise).await.map_err(|e| ApiError {
        message: format!("Failed to read response array_buffer: {e:?}"),
        status: 0,
    })?;
    let array_buffer: js_sys::ArrayBuffer = ab_value.dyn_into().map_err(|_| ApiError {
        message: "Response body is not an ArrayBuffer".to_string(),
        status: 0,
    })?;
    let u8_array = js_sys::Uint8Array::new(&array_buffer);
    let mut buf = vec![0u8; u8_array.length() as usize];
    u8_array.copy_to(&mut buf);
    Ok(buf)
}

/// Waits before the 2nd and 3rd GET attempt after a network error (ms).
const GET_RETRY_DELAYS_MS: [u32; 2] = [700, 2_000];

/// GET, retried on a network error (no response at all; `ApiError::is_network`). A GET does
/// not change anything, so a second try is safe; one dropped packet on venue
/// Wi-Fi used to end in a raw "Failed to fetch" stack trace on the deposit
/// page (2026-12-07). HTTP errors (4xx/5xx) are answers and are not retried.
async fn get_with_retry(
    url: &str,
    headers: &[(&str, &str)],
    no_cache: bool,
) -> Result<Response, ApiError> {
    let mut result = fetch_inner("GET", url, headers, None, no_cache).await;
    for delay in GET_RETRY_DELAYS_MS {
        match &result {
            Err(e) if e.is_network() => {
                log::warn!("[fetch] GET network error, retrying in {delay} ms: {e}");
                gloo_timers::future::TimeoutFuture::new(delay).await;
                result = fetch_inner("GET", url, headers, None, no_cache).await;
            }
            _ => break,
        }
    }
    result
}

/// Convenience: GET request (retried on a network error).
pub(crate) async fn get(url: &str, headers: &[(&str, &str)]) -> Result<Response, ApiError> {
    get_with_retry(url, headers, false).await
}

/// Convenience: GET request that bypasses browser HTTP cache (retried on a
/// network error).
pub(crate) async fn get_no_cache(
    url: &str,
    headers: &[(&str, &str)],
) -> Result<Response, ApiError> {
    get_with_retry(url, headers, true).await
}

/// Convenience: POST request with optional JSON body.
pub(crate) async fn post(
    url: &str,
    headers: &[(&str, &str)],
    body: Option<String>,
) -> Result<Response, ApiError> {
    fetch("POST", url, headers, body).await
}

/// Convenience: PUT request with optional JSON body.
pub(crate) async fn put(
    url: &str,
    headers: &[(&str, &str)],
    body: Option<String>,
) -> Result<Response, ApiError> {
    fetch("PUT", url, headers, body).await
}

/// Convenience: PATCH request with optional JSON body.
pub(crate) async fn patch(
    url: &str,
    headers: &[(&str, &str)],
    body: Option<String>,
) -> Result<Response, ApiError> {
    fetch("PATCH", url, headers, body).await
}

/// POST request with a raw (non-string) body — used for binary uploads like
/// the event poster. The caller passes a `JsValue` body (e.g. a `web_sys::Blob`
/// from a file input) and a `Content-Type` header in `headers`.
pub(crate) async fn post_raw(
    url: &str,
    headers: &[(&str, &str)],
    body: web_sys::Blob,
) -> Result<Response, ApiError> {
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_mode(RequestMode::Cors);
    opts.set_body(&body);

    let request = Request::new_with_str_and_init(url, &opts).map_err(|e| ApiError {
        message: format!("Failed to create request: {e:?}"),
        status: 0,
    })?;

    let req_headers = request.headers();
    for (key, value) in headers {
        req_headers.set(key, value).map_err(|e| ApiError {
            message: format!("Failed to set header: {e:?}"),
            status: 0,
        })?;
    }

    let window = web_sys::window().ok_or_else(|| ApiError {
        message: "No window".to_string(),
        status: 0,
    })?;

    let promise = window.fetch_with_request(&request);
    let resp_value = JsFuture::from(promise).await.map_err(|e| ApiError {
        message: format!("{}: {e:?}", super::types::NETWORK_ERROR_PREFIX),
        status: 0,
    })?;

    Ok(Response::from(resp_value))
}

/// Convenience: DELETE request.
pub(crate) async fn delete(url: &str, headers: &[(&str, &str)]) -> Result<Response, ApiError> {
    fetch("DELETE", url, headers, None).await
}
