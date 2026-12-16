//! API client for the event check-in backend.
//!
//! Provides typed response structs and authenticated request helpers
//! for all backend endpoints.

// ===== Domain modules =====

mod admin;
mod attendee;
pub mod boot_prefetch;
mod campaign;
mod claim;
mod contacts;
mod dashboard;
mod deposit;
mod email_confirm;
mod event;
mod event_series;
pub(crate) mod fetch;
mod org;
mod privacy;
mod profile;
mod sandbox;
pub(crate) mod session;
mod types;
mod wallet;
mod wire;

// Re-export everything so existing `use crate::api::*` still works.
pub use admin::*;
pub use attendee::*;
pub use campaign::*;
pub use claim::*;
pub use contacts::*;
pub use dashboard::*;
pub use deposit::*;
pub use email_confirm::*;
pub use event::*;
pub use event_series::*;
pub use org::*;
pub use privacy::*;
pub use profile::*;
pub use sandbox::*;
pub use types::*;
pub use wallet::*;
pub use wire::*;

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use crate::auth::{get_token, redirect_to_login_expired};
use fetch::{
    delete as http_delete, get as http_get, get_no_cache as http_get_no_cache, post as http_post,
    put as http_put, response_json, response_text,
};

// ---------------------------------------------------------------------------
// B5: Stale-while-revalidate in-memory API response cache
// ---------------------------------------------------------------------------

/// Cache entry holding serialized JSON and insertion timestamp.
struct CacheEntry {
    json: String,
    inserted_at: Duration,
}

// Global API response cache (keyed by URL path).
thread_local! {
    static API_CACHE: RefCell<HashMap<String, CacheEntry>> =
        RefCell::new(HashMap::new());
}

/// TTL for cached GET responses (30 seconds).
const CACHE_TTL: Duration = Duration::from_secs(30);

/// Current time as Duration from some epoch (performance.now in WASM).
fn now_secs() -> Duration {
    // In WASM, use performance.now() for sub-ms precision.
    // Fall back to 0 if window is unavailable.
    let ms = web_sys::window()
        .and_then(|w| w.performance())
        .map(|p| p.now() as u64)
        .unwrap_or(0);
    Duration::from_millis(ms)
}

/// Try to get a cached response for the given path.
/// Returns `None` if not cached or expired.
fn cache_get(path: &str) -> Option<String> {
    let now = now_secs();
    API_CACHE.with(|c| {
        let cache = c.borrow();
        cache.get(path).and_then(|entry| {
            if now.saturating_sub(entry.inserted_at) < CACHE_TTL {
                Some(entry.json.clone())
            } else {
                None
            }
        })
    })
}

/// Store a response in the cache.
fn cache_put(path: &str, json: &str) {
    let now = now_secs();
    API_CACHE.with(|c| {
        c.borrow_mut().insert(
            path.to_string(),
            CacheEntry {
                json: json.to_string(),
                inserted_at: now,
            },
        );
    });
}

/// Invalidate a cached response (e.g. after a mutation).
pub(crate) fn cache_invalidate(path_prefix: &str) {
    API_CACHE.with(|c| {
        c.borrow_mut().retain(|k, _| !k.starts_with(path_prefix));
    });
}

/// Perform a cached GET request. Returns cached response if fresh,
/// otherwise fetches from the server.
///
/// Uses stale-while-revalidate: returns stale data immediately,
/// then fetches fresh data in the background.
pub(crate) async fn cached_get(path: &str) -> Result<String, ApiError> {
    // Check cache first
    if let Some(cached_json) = cache_get(path) {
        return Ok(cached_json);
    }

    // Cache miss — fetch from server
    let response = api_get(path).await?;

    if !response.ok() {
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Request failed".to_string()),
            correlation_id: None,
        });
        // The real status, so callers can tell a missing record from a
        // server failure (the door scanner shows them differently).
        return Err(ApiError {
            message: body.error.unwrap_or_default(),
            status: response.status(),
        });
    }

    let json = response_text(&response).await?;

    // Store in cache
    cache_put(path, &json);

    Ok(json)
}

// ===== Base URL helper =====

/// Get the API base URL from the current window location.
pub(crate) fn api_base() -> String {
    let window = web_sys::window().expect("no window");
    let location = window.location();
    let origin = location
        .origin()
        .unwrap_or_else(|_| "http://localhost:8787".to_string());
    format!("{origin}/api")
}

// ===== Authenticated request helpers =====

/// Make an authenticated GET request to the API.
pub(crate) async fn api_get(path: &str) -> Result<web_sys::Response, ApiError> {
    let url = format!("{}{path}", api_base());
    let token = get_token();

    let mut hdrs: Vec<(&str, &str)> = Vec::new();
    let auth_val;
    if let Some(ref t) = token {
        auth_val = format!("Bearer {t}");
        hdrs.push(("Authorization", &auth_val));
    }

    let response = http_get(&url, &hdrs).await?;

    if response.status() == 401 {
        redirect_to_login_expired();
        return Err(ApiError {
            message: "Session expired".to_string(),
            status: 401,
        });
    }

    if response.status() == 403 {
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Access denied".to_string()),
            correlation_id: None,
        });
        return Err(ApiError {
            message: body.error.unwrap_or("Access denied".to_string()),
            status: 403,
        });
    }

    Ok(response)
}

/// Make an authenticated GET request that bypasses browser HTTP cache.
///
/// Uses `RequestCache::NoStore` to ensure the browser never returns a
/// stale cached response. Use for user-specific data that must always be
/// fresh (e.g., ticket data, deposit status).
pub(crate) async fn api_get_no_cache(path: &str) -> Result<web_sys::Response, ApiError> {
    let url = format!("{}{path}", api_base());
    let token = get_token();

    let mut hdrs: Vec<(&str, &str)> = Vec::new();
    let auth_val;
    if let Some(ref t) = token {
        auth_val = format!("Bearer {t}");
        hdrs.push(("Authorization", &auth_val));
    }

    let response = http_get_no_cache(&url, &hdrs).await?;

    if response.status() == 401 {
        redirect_to_login_expired();
        return Err(ApiError {
            message: "Session expired".to_string(),
            status: 401,
        });
    }

    if response.status() == 403 {
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Access denied".to_string()),
            correlation_id: None,
        });
        return Err(ApiError {
            message: body.error.unwrap_or("Access denied".to_string()),
            status: 403,
        });
    }

    Ok(response)
}

/// Make an authenticated POST request to the API.
pub(crate) async fn api_post(path: &str) -> Result<web_sys::Response, ApiError> {
    let url = format!("{}{path}", api_base());
    let token = get_token();

    let mut hdrs: Vec<(&str, &str)> = vec![("Content-Type", "application/json")];
    let auth_val;
    if let Some(ref t) = token {
        auth_val = format!("Bearer {t}");
        hdrs.push(("Authorization", &auth_val));
    }

    let response = http_post(&url, &hdrs, None).await?;

    if response.status() == 401 {
        redirect_to_login_expired();
        return Err(ApiError {
            message: "Session expired".to_string(),
            status: 401,
        });
    }

    Ok(response)
}

/// Make an authenticated DELETE request to the API.
pub(crate) async fn api_delete(path: &str) -> Result<web_sys::Response, ApiError> {
    let url = format!("{}{path}", api_base());
    let token = get_token();

    let mut hdrs: Vec<(&str, &str)> = Vec::new();
    let auth_val;
    if let Some(ref t) = token {
        auth_val = format!("Bearer {t}");
        hdrs.push(("Authorization", &auth_val));
    }

    let response = http_delete(&url, &hdrs).await?;

    if response.status() == 401 {
        redirect_to_login_expired();
        return Err(ApiError {
            message: "Session expired".to_string(),
            status: 401,
        });
    }

    Ok(response)
}

/// Make an authenticated POST request with a raw `Blob` body (binary upload).
/// Used for file uploads like the event poster where the body is image bytes,
/// not JSON. `content_type` becomes the `Content-Type` header and selects the
/// R2 key extension on the backend.
pub(crate) async fn api_post_blob(
    path: &str,
    blob: &web_sys::Blob,
    content_type: &str,
) -> Result<web_sys::Response, ApiError> {
    use fetch::post_raw as http_post_raw;
    let url = format!("{}{path}", api_base());
    let token = get_token();

    let mut hdrs: Vec<(&str, &str)> = vec![("Content-Type", content_type)];
    let auth_val;
    if let Some(ref t) = token {
        auth_val = format!("Bearer {t}");
        hdrs.push(("Authorization", &auth_val));
    }

    let response = http_post_raw(&url, &hdrs, blob.clone()).await?;

    if response.status() == 401 {
        redirect_to_login_expired();
        return Err(ApiError {
            message: "Session expired".to_string(),
            status: 401,
        });
    }

    Ok(response)
}

/// HTTP method for JSON body requests.
enum HttpMethod {
    Post,
    Put,
    Patch,
}

/// Shared implementation for POST/PUT requests with JSON body.
async fn api_json_with_body<T: serde::de::DeserializeOwned + Default>(
    method: HttpMethod,
    path: &str,
    body: &impl serde::Serialize,
) -> Result<T, ApiError> {
    let url = format!("{}{path}", api_base());
    let token = get_token();

    let json_body = serde_json::to_string(body).map_err(|e| ApiError {
        message: format!("Failed to serialize request: {e}"),
        status: 0,
    })?;

    let mut hdrs: Vec<(&str, &str)> = vec![("Content-Type", "application/json")];
    let auth_val;
    if let Some(ref t) = token {
        auth_val = format!("Bearer {t}");
        hdrs.push(("Authorization", &auth_val));
    }

    let response = match method {
        HttpMethod::Post => http_post(&url, &hdrs, Some(json_body)).await?,
        HttpMethod::Put => http_put(&url, &hdrs, Some(json_body)).await?,
        HttpMethod::Patch => fetch::patch(&url, &hdrs, Some(json_body)).await?,
    };

    if response.status() == 401 {
        redirect_to_login_expired();
        return Err(ApiError {
            message: "Session expired".to_string(),
            status: 401,
        });
    }

    if !response.ok() {
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Request failed".to_string()),
            correlation_id: None,
        });
        return Err(ApiError {
            message: body
                .error
                .unwrap_or_else(|| format!("HTTP {}", response.status())),
            status: response.status(),
        });
    }

    let result: ApiResponse<T> = response_json(&response).await.map_err(|e| ApiError {
        message: format!("Failed to parse response: {e}"),
        status: 0,
    })?;

    if !result.success {
        return Err(ApiError {
            message: result.error.unwrap_or("Unknown error".to_string()),
            status: 0,
        });
    }

    result.data.ok_or_else(|| ApiError {
        message: "No data in response".to_string(),
        status: 0,
    })
}

/// Authenticated GET for surfaces where being signed out is a normal state.
///
/// Unlike [`api_get_json`] this never calls `redirect_to_login_expired()`: no
/// live token, a 401, a non-2xx or an unparsable body all come back as `None`.
/// A component mounted on a public page (the ticket page is "no auth required")
/// that reached `api_get_json` sent signed-out attendees to /login the moment it
/// mounted (`.issues/099`, `.issues/142`).
pub(crate) async fn api_get_json_if_signed_in<T: serde::de::DeserializeOwned + Default>(
    path: &str,
) -> Option<T> {
    if !crate::auth::is_authenticated() {
        return None;
    }
    let auth_val = format!("Bearer {}", get_token()?);
    let url = format!("{}{path}", api_base());
    let response = http_get(&url, &[("Authorization", &auth_val)]).await.ok()?;
    if !response.ok() {
        return None;
    }
    let body: ApiResponse<T> = response_json(&response).await.ok()?;
    match body.success {
        true => body.data,
        false => None,
    }
}

/// Authenticated GET that unwraps the `ApiResponse<T>` envelope — collapses the
/// ok()/parse/`ok_or_else` boilerplate every `get_*` handler used to repeat. 401
/// and 403 are handled inside `api_get` (redirect / access-denied).
pub(crate) async fn api_get_json<T: serde::de::DeserializeOwned + Default>(
    path: &str,
) -> Result<T, ApiError> {
    let response = api_get(path).await?;

    if !response.ok() {
        let body: ApiResponse<()> = response_json(&response).await.unwrap_or(ApiResponse {
            success: false,
            data: None,
            error: Some("Request failed".to_string()),
            correlation_id: None,
        });
        return Err(ApiError {
            message: body
                .error
                .unwrap_or_else(|| format!("HTTP {}", response.status())),
            status: response.status(),
        });
    }

    let result: ApiResponse<T> = response_json(&response).await.map_err(|e| ApiError {
        message: format!("Failed to parse response: {e}"),
        status: 0,
    })?;

    if !result.success {
        return Err(ApiError {
            message: result.error.unwrap_or("Unknown error".to_string()),
            status: 0,
        });
    }

    result.data.ok_or_else(|| ApiError {
        message: "No data in response".to_string(),
        status: 0,
    })
}

/// Make an authenticated POST request with JSON body to the API.
pub(crate) async fn api_post_json<T: serde::de::DeserializeOwned + Default>(
    path: &str,
    body: &impl serde::Serialize,
) -> Result<T, ApiError> {
    api_json_with_body(HttpMethod::Post, path, body).await
}

/// Make an authenticated PUT request with JSON body to the API.
pub(crate) async fn api_put_json<T: serde::de::DeserializeOwned + Default>(
    path: &str,
    body: &impl serde::Serialize,
) -> Result<T, ApiError> {
    api_json_with_body(HttpMethod::Put, path, body).await
}

/// Make an authenticated PATCH request with JSON body to the API.
///
/// Used for partial-field updates on a resource (e.g. flipping an attendee's
/// participation_type without touching any other field).
pub(crate) async fn api_patch_json<T: serde::de::DeserializeOwned + Default>(
    path: &str,
    body: &impl serde::Serialize,
) -> Result<T, ApiError> {
    api_json_with_body(HttpMethod::Patch, path, body).await
}

// ===== Public Auth API functions =====

/// GET /api/auth/url
/// Returns the Google OAuth 2.0 authorization URL.
///
/// `redirect` is an optional path/URL that the worker will thread through the
/// OAuth `state` param and use as the post-login redirect target. Pass it when
/// the user is signing in from a deep link they should return to (e.g. the
/// deposit page after a 401 on slip upload). When `None`, the worker falls
/// back to role-based defaults (`/admin`, `/staff`, or `/`).
pub async fn get_auth_url(redirect: Option<&str>) -> Result<AuthUrlResponse, ApiError> {
    let url = match redirect {
        Some(r) if !r.is_empty() => {
            format!(
                "{}/auth/url?redirect={}",
                api_base(),
                urlencoding::encode(r)
            )
        }
        _ => format!("{}/auth/url", api_base()),
    };
    let response = http_get(&url, &[]).await?;

    if !response.ok() {
        return Err(ApiError {
            message: "Failed to get auth URL".to_string(),
            status: response.status(),
        });
    }

    let result: ApiResponse<AuthUrlResponse> =
        response_json(&response).await.map_err(|e| ApiError {
            message: format!("Failed to parse auth URL response: {e}"),
            status: 0,
        })?;

    result.data.ok_or_else(|| ApiError {
        message: "No data in auth URL response".to_string(),
        status: 0,
    })
}

/// GET /api/auth/me
/// Returns the current authenticated user info.
pub async fn get_me() -> Result<MeResponse, ApiError> {
    let response = api_get("/auth/me").await?;

    if !response.ok() {
        return Err(ApiError {
            message: "Failed to get user info".to_string(),
            status: response.status(),
        });
    }

    let result: ApiResponse<MeResponse> = response_json(&response).await.map_err(|e| ApiError {
        message: format!("Failed to parse user info: {e}"),
        status: 0,
    })?;

    result.data.ok_or_else(|| ApiError {
        message: "No data in user info response".to_string(),
        status: 0,
    })
}
