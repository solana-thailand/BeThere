//! Auth handlers for the Cloudflare Worker.
//!
//! Mirrors `src/handlers/auth.rs` from the Axum build but uses async JWT
//! operations (SubtleCrypto via `crate::crypto`) and `worker::Fetch` (via
//! `crate::http`) instead of sync `jsonwebtoken` + `reqwest`.

use axum::{
    Extension,
    extract::Query,
    http::{HeaderValue, header},
    response::{IntoResponse, Redirect, Response},
};
use serde::Deserialize;
use serde_json::json;

use event_checkin_domain::models::auth::Claims;

use crate::auth;
use crate::error::ApiOk;
use event_checkin_domain::models::api::ApiResponse;

#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    pub code: Option<String>,
    pub error: Option<String>,
    /// OAuth state parameter — used to pass redirect URL for non-staff users.
    pub state: Option<String>,
}

/// GET /api/auth/url
/// Returns the Google OAuth 2.0 authorization URL for login.
/// Accepts optional `redirect` query param passed as OAuth state.
#[derive(Debug, Deserialize)]
pub struct AuthUrlQuery {
    pub redirect: Option<String>,
}

#[worker::send]
pub async fn auth_url(
    crate::state::RequestState(state): crate::state::RequestState,
    Query(query): Query<AuthUrlQuery>,
) -> ApiOk<serde_json::Value> {
    let url = auth::get_auth_url(&state, query.redirect.as_deref());
    ApiOk::new(json!({
        "auth_url": url,
    }))
}

/// GET /api/auth/callback?code=...
/// Handles the OAuth callback:
/// 1. Exchanges the authorization code for tokens
/// 2. Fetches user info from Google
/// 3. Creates a JWT session token for ALL users (staff and non-staff)
/// 4. Redirects admins/organizers to `/admin`, staff to `/staff`, non-staff to the `state` param (or `/`)
/// 5. Sets HttpOnly cookie with JWT
#[worker::send]
pub async fn auth_callback(
    crate::state::RequestState(state): crate::state::RequestState,
    headers: axum::http::HeaderMap,
    Query(query): Query<CallbackQuery>,
) -> Response {
    // An email-link round trip (plan 025) must never fall through to a login:
    // that would switch the session to the email being added.
    let email_link_state = query
        .state
        .as_deref()
        .and_then(|s| s.strip_prefix(crate::handlers::email_link::STATE_PREFIX));
    if email_link_state.is_some() && (query.error.is_some() || query.code.is_none()) {
        return Redirect::to("/profile?email_link=cancelled").into_response();
    }

    // Check for OAuth error from Google
    if let Some(ref error) = query.error {
        tracing::warn!("oauth callback error: {error}");
        return Redirect::to("/?error=oauth_failed").into_response();
    }

    // Extract authorization code
    let Some(code) = query.code else {
        return Redirect::to("/login?error=missing_code").into_response();
    };

    // A keyed fingerprint of the one-time code, never the code: two log lines
    // with the same fingerprint are the same sign-in loaded twice.
    let code_fingerprint = state.log_fingerprint(&code);
    tracing::info!(%code_fingerprint, "oauth callback received");

    // Exchange code for user info via Google APIs (uses worker::Fetch)
    let user_info = match auth::handle_callback(&code, &state).await {
        Ok(info) => info,
        Err((reason, ref detail)) => {
            tracing::error!(
                %code_fingerprint,
                reason = reason.as_str(),
                "oauth callback failed: {detail}"
            );
            if email_link_state.is_some() {
                return Redirect::to("/profile?email_link=error").into_response();
            }
            // The same callback URL loaded a second time (a reopened tab, a
            // double tap, Back): the first load already signed this browser
            // in, so the dead code is not news. Carry on instead of showing
            // an error over a working session.
            let token = auth::extract_token_from_headers(&headers);
            if reason == auth::CallbackFailure::CodeUsed
                && auth::verify_token(&token, &state).await.is_ok()
            {
                let target = query
                    .state
                    .as_deref()
                    .and_then(event_checkin_domain::validation::safe_redirect_path)
                    .unwrap_or("/");
                tracing::info!(%code_fingerprint, "oauth code already used; session present, continuing");
                return Redirect::to(target).into_response();
            }
            return Redirect::to(&format!(
                "/login?error=auth_failed&reason={}",
                reason.as_str()
            ))
            .into_response();
        }
    };

    if let Some(signed_state) = email_link_state {
        return crate::handlers::email_link::finish(
            &state,
            &headers,
            signed_state,
            &user_info.email,
        )
        .await;
    }

    // Resolve role using the same hierarchy as auth_me:
    // super_admin → organizer → staff → attendee
    let is_super_admin = state
        .config
        .super_admin_emails
        .iter()
        .any(|e| e.eq_ignore_ascii_case(&user_info.email));

    let is_staff_user = auth::is_staff(&user_info.email, &state).await;

    let role = if is_super_admin {
        "super_admin"
    } else if !is_staff_user {
        "attendee"
    } else {
        match auth::get_staff_role(&user_info.email, &state)
            .await
            .as_deref()
        {
            Some("admin" | "organizer") => "organizer",
            Some("staff") => "staff",
            None if auth::is_event_organizer_any(&user_info.email, &state).await => "organizer",
            Some(_) | None => "staff",
        }
    };

    // Log user sign-in to Google Sheet (fire-and-forget — errors don't block login)
    if let Err(e) =
        crate::handlers::user_log::upsert_user_log(&user_info.email, &user_info.id, role, &state)
            .await
    {
        tracing::warn!(error = ?e, "user log upsert failed");
    }

    // Create JWT session token for ALL users (staff and non-staff)
    let token = match crate::crypto::create_verified_email_jwt(
        &user_info.email,
        &user_info.id,
        &state.config.jwt_secret,
    )
    .await
    {
        Ok(token) => token,
        Err(ref e) => {
            tracing::error!("jwt creation failed: {e}");
            return Redirect::to("/login?error=token_failed").into_response();
        }
    };

    // Determine redirect: prefer explicit state param (event page redirect),
    // fall back to role-based defaults. `state` is whatever the sign-in link
    // carried, so anyone can set it: only a same-origin path is honoured, or a
    // crafted Google link would land the victim on any site after a real login.
    let safe_state = query
        .state
        .as_deref()
        .and_then(event_checkin_domain::validation::safe_redirect_path);
    let redirect_url = if let Some(state_url) = safe_state {
        tracing::info!(
            "login successful with redirect: {} (role={role})",
            state_url,
        );
        state_url.to_string()
    } else if is_staff_user {
        let dashboard = if matches!(role, "super_admin" | "organizer") {
            "/admin"
        } else {
            "/staff"
        };
        tracing::info!(
            identity_fingerprint = %state.log_fingerprint(&user_info.email),
            role = %role,
            redirect = %dashboard,
            "staff login successful",
        );
        dashboard.to_string()
    } else {
        tracing::info!(
            identity_fingerprint = %state.log_fingerprint(&user_info.email),
            role = %role,
            "attendee login successful",
        );
        "/".to_string()
    };

    // Set HttpOnly cookie for browser-based auth. The frontend calls GET /api/auth/me
    // which reads the JWT from this cookie (no localStorage or URL token passing needed).
    // Cookie is scoped to /api so it's only sent on API requests.
    let http_only_cookie = format!(
        "event_checkin_token={token}; HttpOnly; Secure; SameSite=Lax; Path=/api; Max-Age=86400"
    );

    let mut response = Redirect::to(&redirect_url).into_response();

    if let Ok(cookie_value) = HeaderValue::from_str(&http_only_cookie) {
        response
            .headers_mut()
            .insert(header::SET_COOKIE, cookie_value);
    }

    response
}

/// GET /api/auth/me
/// Returns the current authenticated user's info from their JWT claims.
/// Requires valid JWT in the Authorization header or cookie (enforced by middleware).
///
/// Returns the user's role using the Phase 4 hierarchy:
/// - "super_admin" — global admin (from SUPER_ADMIN_EMAILS env var)
/// - "organizer"  — event manager (from Google Sheets staff tab role "admin")
/// - "staff"      — scanner only (from Google Sheets staff tab or STAFF_EMAILS env var)
#[worker::send]
pub async fn auth_me(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
) -> ApiOk<serde_json::Value> {
    let role = if state
        .config
        .super_admin_emails
        .iter()
        .any(|e| e.eq_ignore_ascii_case(&claims.email))
    {
        "super_admin".to_string()
    } else if !auth::is_staff(&claims.email, &state).await {
        // Non-staff user (attendee who signed in via Google)
        "attendee".to_string()
    } else {
        match auth::get_staff_role(&claims.email, &state).await.as_deref() {
            Some("admin" | "organizer") => "organizer".to_string(),
            Some("staff") => "staff".to_string(),
            // Per-event organizer (not in global sources) → report as organizer
            None if auth::is_event_organizer_any(&claims.email, &state).await => {
                "organizer".to_string()
            }
            // Any other role (including per-event staff) → staff
            Some(_) | None => "staff".to_string(),
        }
    };

    // Plan 017: a wallet-only session has a synthetic `wallet:<address>` email.
    // Expose that so the frontend can render a friendly address label and prompt
    // for a real email at reservation, instead of showing `wallet:<address>`.
    let wallet_only = claims.email.starts_with("wallet:");
    let wallet_address = if wallet_only {
        Some(claims.sub.clone())
    } else {
        None
    };

    ApiOk::new(json!({
        "email": claims.email,
        "sub": claims.sub,
        "role": role,
        "wallet_only": wallet_only,
        "wallet_address": wallet_address,
        "email_verified": claims.email_verified,
    }))
}

/// GET /api/auth/logout
/// Clears the session cookie, blacklists the JWT (VULN-011), and returns JSON 200.
/// The frontend calls this via fetch(), then navigates client-side.
/// Clears cookies at both Path=/api and Path=/ to handle stale cookies
/// from earlier development iterations.
#[worker::send]
pub async fn auth_logout(
    crate::state::RequestState(state): crate::state::RequestState,
    req: axum::extract::Request,
) -> Response {
    // Extract and blacklist the JWT before clearing cookies
    let token = auth::extract_token_from_request(&req);
    if let Some(ref token_str) = token
        && let Ok(claims) = auth::verify_session_jwt(token_str, &state.config.jwt_secret).await
    {
        auth::blacklist_token(token_str, &claims, &state).await;
    }

    let cookie_api = "event_checkin_token=; HttpOnly; Secure; SameSite=Lax; Path=/api; Max-Age=0";
    let cookie_root = "event_checkin_token=; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=0";

    let mut headers = axum::http::HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(cookie_api) {
        headers.append(header::SET_COOKIE, v);
    }
    if let Ok(v) = HeaderValue::from_str(cookie_root) {
        headers.append(header::SET_COOKIE, v);
    }

    (headers, axum::Json(ApiResponse::message("logged out"))).into_response()
}

/// POST /api/auth/wallet/nonce
/// Generates a SIWS challenge nonce for a given wallet address.
#[worker::send]
pub async fn wallet_nonce(
    crate::state::RequestState(state): crate::state::RequestState,
    axum::Json(req): axum::Json<event_checkin_domain::models::auth::WalletNonceRequest>,
) -> Result<ApiOk<event_checkin_domain::models::auth::WalletNonceResponse>, crate::error::WorkerError>
{
    if let Err(e) = crate::solana::validate_wallet_address(&req.wallet_address) {
        return Err(event_checkin_domain::models::error::AppError::Validation(e).into());
    }

    let now = chrono::Utc::now().timestamp() as u64;
    let expires_at = now + 300; // 5 minutes
    // Random, not derived from the clock: a `now ^ const` nonce made the whole
    // challenge predictable, so a victim phished into signing a future
    // challenge could be impersonated when that second came (`.issues/143`).
    // 128 bits from the runtime CSPRNG; fail closed if it is unavailable.
    let nonce = crate::crypto::random_hex(16).map_err(|e| {
        tracing::error!("SIWS nonce generation failed: {e}");
        crate::error::WorkerError::from(event_checkin_domain::models::error::AppError::Internal(
            "wallet sign-in unavailable".into(),
        ))
    })?;
    let message = format!(
        "BeThere Protocol Sign-In With Solana\nWallet: {}\nNonce: {}\nExpires: {}",
        req.wallet_address, nonce, expires_at
    );

    // Persist the exact challenge message in KV with a 5-minute TTL. The verify
    // step reads it back and checks the wallet's signature against *this* server
    // copy — never a client-supplied message — so the challenge can't be forged.
    // Fail closed: if KV is unavailable the challenge can't be stored and
    // wallet_verify will (correctly) refuse to authenticate.
    if let Some(ref kv) = state.events_kv {
        let kv_key = format!("siws_msg_{}", req.wallet_address);
        if let Ok(put) = kv.put(&kv_key, &message) {
            let _ = put.expiration_ttl(300).execute().await;
        }
    } else {
        tracing::error!("SIWS nonce cannot be stored — EVENTS KV binding missing");
    }

    Ok(ApiOk::new(
        event_checkin_domain::models::auth::WalletNonceResponse {
            nonce,
            message,
            expires_at,
        },
    ))
}

/// POST /api/auth/wallet/verify
/// Verifies SIWS signature, finds or binds user, and issues a JWT session token.
#[worker::send]
pub async fn wallet_verify(
    crate::state::RequestState(state): crate::state::RequestState,
    axum::Json(req): axum::Json<event_checkin_domain::models::auth::WalletVerifyRequest>,
) -> Result<Response, crate::error::WorkerError> {
    if let Err(e) = crate::solana::validate_wallet_address(&req.wallet_address) {
        return Err(event_checkin_domain::models::error::AppError::Validation(e).into());
    }

    // Fetch the server-issued challenge message from KV. Fail closed if the KV
    // binding is missing, the challenge expired, or one was never issued.
    let kv = state.events_kv.as_ref().ok_or_else(|| {
        event_checkin_domain::models::error::AppError::Internal(
            "wallet sign-in unavailable (nonce store not configured)".into(),
        )
    })?;
    let kv_key = format!("siws_msg_{}", req.wallet_address);
    let stored_message = kv
        .get(&kv_key)
        .text()
        .await
        .map_err(|e| {
            event_checkin_domain::models::error::AppError::Internal(format!(
                "failed to read SIWS challenge: {e:?}"
            ))
        })?
        .ok_or_else(|| {
            event_checkin_domain::models::error::AppError::Validation(
                "sign-in challenge expired or not found — please retry".into(),
            )
        })?;

    // Verify the wallet's signature over the server's stored challenge message.
    if let Err(e) =
        crate::solana::verify_siws_signature(&req.wallet_address, &stored_message, &req.signature)
    {
        tracing::warn!(
            wallet_fingerprint = %state.log_fingerprint(&req.wallet_address),
            "SIWS signature verification failed: {e}"
        );
        return Err(event_checkin_domain::models::error::AppError::Validation(
            "wallet signature verification failed".into(),
        )
        .into());
    }

    // Single-use: delete the challenge so the signature can't be replayed.
    let _ = kv.delete(&kv_key).await;

    // Upgrade to an email identity only when a prior flow proved both the
    // mailbox (Google) and this wallet (SIWS). Contact and badge wallets are
    // not authentication bindings.
    let linked_email = if let Some(ref d1) = state.d1 {
        crate::db::contacts::find_verified_email_by_wallet(d1, &req.wallet_address)
            .await
            .unwrap_or(None)
    } else {
        None
    };

    let user_id = linked_email
        .clone()
        .unwrap_or_else(|| format!("wallet:{}", req.wallet_address));

    // Create session JWT token
    let jwt_token =
        auth::create_session_jwt(&user_id, &req.wallet_address, &state.config.jwt_secret)
            .await
            .map_err(event_checkin_domain::models::error::AppError::Internal)?;

    let cookie_api = format!(
        "event_checkin_token={}; HttpOnly; Secure; SameSite=Lax; Path=/api; Max-Age=86400",
        jwt_token
    );

    let mut headers = axum::http::HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&cookie_api) {
        headers.append(header::SET_COOKIE, v);
    }

    let resp_body = event_checkin_domain::models::auth::WalletVerifyResponse {
        token: jwt_token,
        wallet_address: req.wallet_address,
        linked_email,
        authenticated: true,
    };

    Ok((
        headers,
        axum::Json(event_checkin_domain::models::api::ApiResponse::data(
            resp_body,
        )),
    )
        .into_response())
}

/// POST /api/auth/wallet/bind
/// Binds a wallet address to an existing authenticated Google email account in D1.
#[worker::send]
pub async fn wallet_bind(
    crate::state::RequestState(state): crate::state::RequestState,
    Extension(claims): Extension<Claims>,
    axum::Json(req): axum::Json<event_checkin_domain::models::auth::WalletBindRequest>,
) -> Result<ApiOk<serde_json::Value>, crate::error::WorkerError> {
    if !claims.email_verified {
        return Err(event_checkin_domain::models::error::AppError::Forbidden(
            "verify your email with Google before linking a wallet".into(),
        )
        .into());
    }

    if let Err(e) = crate::solana::validate_wallet_address(&req.wallet_address) {
        return Err(event_checkin_domain::models::error::AppError::Validation(e).into());
    }

    let d1 = state.d1.as_ref().ok_or_else(|| {
        event_checkin_domain::models::error::AppError::Internal("D1 database not configured".into())
    })?;

    // Prove wallet ownership before binding: verify the SIWS signature over the
    // server-issued challenge (same nonce mechanism as wallet_verify). Without
    // this, a logged-in user could claim any address and earn the on-chain badge.
    let kv = state.events_kv.as_ref().ok_or_else(|| {
        event_checkin_domain::models::error::AppError::Internal(
            "wallet binding unavailable (nonce store not configured)".into(),
        )
    })?;
    let kv_key = format!("siws_msg_{}", req.wallet_address);
    let stored_message = kv
        .get(&kv_key)
        .text()
        .await
        .map_err(|e| {
            event_checkin_domain::models::error::AppError::Internal(format!(
                "failed to read SIWS challenge: {e:?}"
            ))
        })?
        .ok_or_else(|| {
            event_checkin_domain::models::error::AppError::Validation(
                "wallet challenge expired or not found — please retry".into(),
            )
        })?;

    if let Err(e) =
        crate::solana::verify_siws_signature(&req.wallet_address, &stored_message, &req.signature)
    {
        tracing::warn!(
            identity_fingerprint = %state.log_fingerprint(&claims.email),
            wallet_fingerprint = %state.log_fingerprint(&req.wallet_address),
            "wallet bind signature verification failed: {e}"
        );
        return Err(event_checkin_domain::models::error::AppError::Validation(
            "wallet signature verification failed".into(),
        )
        .into());
    }
    let _ = kv.delete(&kv_key).await; // single-use

    // Exclusive binding: a wallet maps to at most ONE email. If this wallet is
    // already linked to a DIFFERENT account, refuse — otherwise the wallet would
    // resolve to multiple emails and wallet-login / credit-ownership checks become
    // nondeterministic. Binding requires proving BOTH wallet (SIWS above) and
    // email (session) ownership, so this is an identity-integrity guard, not a
    // theft fix. Re-binding to the SAME email is idempotent and allowed.
    if let Ok(Some(existing)) =
        crate::db::contacts::find_bound_email_by_wallet(d1, &req.wallet_address).await
        && !existing.eq_ignore_ascii_case(claims.email.trim())
    {
        tracing::warn!(
            identity_fingerprint = %state.log_fingerprint(&claims.email),
            wallet_fingerprint = %state.log_fingerprint(&req.wallet_address),
            "wallet bind rejected: already linked to another account"
        );
        return Err(event_checkin_domain::models::error::AppError::Validation(
            "This wallet is already linked to another account. Sign in with that account, or use a different wallet.".into(),
        )
        .into());
    }

    // Persist the two-sided identity proof on the developer profile.
    crate::db::contacts::link_verified_wallet_to_email(d1, &claims.email, &req.wallet_address)
        .await
        .map_err(event_checkin_domain::models::error::AppError::Internal)?;

    Ok(ApiOk::new(json!({
        "status": "linked",
        "email": claims.email,
        "wallet_address": req.wallet_address,
    })))
}
