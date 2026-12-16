//! Sending a confirmation mail and finishing a confirmation (plan 054).

use worker::{D1Database, Env};

use super::content;
use super::secret::{self, SecretKind, SendRefusal};
use super::store;
use crate::state::AppState;

/// Why a mail did not go out.
#[derive(Debug)]
pub enum SendFailure {
    Limited(SendRefusal),
    /// No D1, no Env, no Gmail secrets: a deploy problem, not the person's.
    Unavailable(&'static str),
    Failed(String),
}

impl SendFailure {
    pub fn log_code(&self) -> String {
        match self {
            SendFailure::Limited(r) => format!("limited:{r:?}"),
            SendFailure::Unavailable(what) => format!("unavailable:{what}"),
            SendFailure::Failed(e) => format!("failed:{e}"),
        }
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The page a confirm link opens.
pub fn confirm_url(server_url: &str, token: &str) -> String {
    format!(
        "{}/confirm-email?t={token}",
        server_url.trim_end_matches('/')
    )
}

async fn send_mail(
    env: &Env,
    to: &str,
    subject: &str,
    email: &crate::mail::layout::Email,
) -> Result<(), SendFailure> {
    let gmail = match crate::mail::gmail::Gmail::connect(env).await {
        Ok(Some(g)) => g,
        Ok(None) => return Err(SendFailure::Unavailable("gmail secrets")),
        Err(e) => return Err(SendFailure::Failed(e)),
    };
    let (text, html) = (email.text(), email.html());
    let mail = crate::mail::message::Mail {
        from_name: "BeThere",
        from_email: &gmail.from,
        to,
        subject,
        text: &text,
        html: Some(&html),
        unsubscribe_url: None,
    };
    let raw = crate::mail::message::gmail_raw(&mail)
        .ok_or_else(|| SendFailure::Failed("message build".into()))?;
    gmail
        .send(&raw)
        .await
        .map(|_| ())
        .map_err(|e| SendFailure::Failed(crate::notifications::transport::gmail_code(e)))
}

/// Store a confirmation and mail it. `event_id`/`event_name` are empty when
/// the person asked from their profile.
pub async fn send(
    state: &AppState,
    email: &str,
    wallet: &str,
    event_id: &str,
    event_name: &str,
) -> Result<(), SendFailure> {
    let db = state.d1.as_deref().ok_or(SendFailure::Unavailable("d1"))?;
    let env = state
        .worker_env
        .clone()
        .ok_or(SendFailure::Unavailable("env"))?;
    let now = now_ms();
    let counts = store::counts(db, email, wallet, now)
        .await
        .map_err(SendFailure::Failed)?;
    secret::check_send(counts).map_err(SendFailure::Limited)?;

    let token = secret::token_from_bytes(
        &crate::crypto::random_bytes::<32>().map_err(SendFailure::Failed)?,
    );
    let code =
        secret::code_from_bytes(crate::crypto::random_bytes::<8>().map_err(SendFailure::Failed)?);
    let key = secret::hash_key(&state.config.jwt_secret);
    let id = uuid::Uuid::now_v7().to_string();
    let link_hash = secret::keyed_hash(&key, SecretKind::Link, &token);
    let code_hash = secret::keyed_hash(&key, SecretKind::Code, &code);
    store::insert(
        db,
        &store::NewConfirmation {
            id: &id,
            email,
            wallet,
            event_id,
            link_hash: &link_hash,
            code_hash: &code_hash,
            now_ms: now,
        },
    )
    .await
    .map_err(SendFailure::Failed)?;

    let url = confirm_url(&state.config.server.url, &token);
    let (subject, body) =
        content::confirmation(event_name, &secret::short_wallet(wallet), &code, &url);
    send_mail(&env, email, &subject, &body).await
}

/// Send in the background after a registration; the response does not wait.
pub fn send_after_registration(
    state: &AppState,
    email: String,
    wallet: String,
    event_id: String,
    event_name: String,
) {
    let fingerprint = state.log_fingerprint(&email);
    let state_bg = state.clone();
    let task = async move {
        match send(&state_bg, &email, &wallet, &event_id, &event_name).await {
            Ok(()) => {
                tracing::info!(attendee_fingerprint = %fingerprint, %event_id, "email confirmation sent")
            }
            Err(e) => {
                tracing::warn!(attendee_fingerprint = %fingerprint, %event_id, reason = %e.log_code(), "email confirmation not sent")
            }
        }
    };
    match state.worker_ctx.as_ref() {
        Some(ctx) => ctx.wait_until(task),
        None => tracing::warn!("email confirmation skipped: no worker context"),
    }
}

/// Bind the pair, enrol its registrations, and tell the address if this
/// replaced another wallet. `previous` is the wallet linked before.
pub async fn finish(
    state: &AppState,
    db: &D1Database,
    email: &str,
    wallet: &str,
) -> Result<(), String> {
    let previous = store::linked_wallet(db, email).await.unwrap_or(None);
    store::finish(db, email, wallet, now_ms()).await?;
    tracing::info!(
        attendee_fingerprint = %state.log_fingerprint(email),
        wallet_fingerprint = %state.log_fingerprint(wallet),
        "email confirmed for wallet"
    );
    if let Some(old) = previous.filter(|old| !old.eq_ignore_ascii_case(wallet)) {
        notify_replaced(state, email.to_string(), old, wallet.to_string());
    }
    Ok(())
}

fn notify_replaced(state: &AppState, email: String, old: String, new: String) {
    let Some(env) = state.worker_env.clone() else {
        return;
    };
    let fingerprint = state.log_fingerprint(&email);
    let profile = format!("{}/profile", state.config.server.url.trim_end_matches('/'));
    let task = async move {
        let (subject, body) = content::wallet_replaced(
            &secret::short_wallet(&old),
            &secret::short_wallet(&new),
            &profile,
        );
        if let Err(e) = send_mail(&env, &email, &subject, &body).await {
            tracing::warn!(attendee_fingerprint = %fingerprint, reason = %e.log_code(), "wallet-replaced notice not sent");
        }
    };
    if let Some(ctx) = state.worker_ctx.as_ref() {
        ctx.wait_until(task);
    }
}
