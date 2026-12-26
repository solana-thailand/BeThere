//! Plan 054: confirm the email a wallet user typed. Mirrors the worker's
//! `email_confirm::handlers` (send, code, status, and the public link page).

use serde::{Deserialize, Serialize};

use super::{ApiError, api_get_json, api_post_json};

/// `POST /api/auth/email-confirm/send`.
#[derive(Debug, Clone, Serialize)]
pub struct EmailConfirmSend {
    pub email: String,
    pub replace: bool,
}

/// What the send answered.
#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EmailConfirmSent {
    #[default]
    Sent,
    /// The email is linked to another wallet (short form); ask first.
    NeedsReplace {
        linked_wallet: String,
    },
    AlreadyConfirmed,
}

/// `POST /api/auth/email-confirm/code`.
#[derive(Debug, Clone, Serialize)]
pub struct EmailConfirmCode {
    pub email: String,
    pub code: String,
}

/// Answer of the code and status endpoints.
#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
pub struct EmailConfirmStatus {
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub email: Option<String>,
    /// A verified session to store like the wallet sign-in token.
    #[serde(default)]
    pub token: Option<String>,
}

/// State of a confirm link (`GET /api/public/email-confirm?t=`).
#[derive(Debug, Clone, Copy, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EmailLinkState {
    Open,
    Confirmed,
    Expired,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq, Eq)]
pub struct EmailLinkInfo {
    #[serde(default)]
    pub state: EmailLinkState,
    #[serde(default)]
    pub event_name: String,
    #[serde(default)]
    pub wallet: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub replaces: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct LinkPress<'a> {
    t: &'a str,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct EmailLinkConfirmed {
    #[serde(default)]
    pub confirmed: bool,
}

pub async fn email_confirm_send(body: &EmailConfirmSend) -> Result<EmailConfirmSent, ApiError> {
    api_post_json("/auth/email-confirm/send", body).await
}

pub async fn email_confirm_code(body: &EmailConfirmCode) -> Result<EmailConfirmStatus, ApiError> {
    api_post_json("/auth/email-confirm/code", body).await
}

pub async fn email_confirm_status() -> Result<EmailConfirmStatus, ApiError> {
    api_get_json("/auth/email-confirm/status").await
}

/// The link token only ever contains hex; anything else is sent as is and
/// the worker answers "unknown".
pub async fn email_link_info(token: &str) -> Result<EmailLinkInfo, ApiError> {
    api_get_json(&format!("/public/email-confirm?t={token}")).await
}

pub async fn email_link_confirm(token: &str) -> Result<EmailLinkConfirmed, ApiError> {
    api_post_json("/public/email-confirm", &LinkPress { t: token }).await
}
