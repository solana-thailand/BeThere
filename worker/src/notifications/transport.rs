use super::content::Message;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use worker::Env;

/// Which provider carries the notifications (`NOTIFICATION_TRANSPORT`).
///
/// `gmail` is the free path: the same bethere.sol@gmail.com account and
/// `gmail.send` token the subscriber announcer uses (`crate::mail`). Anything
/// else keeps Cloudflare Email Sending, which needs Workers Paid and a domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    Cloudflare,
    Gmail,
}

impl TransportKind {
    pub fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("gmail") => Self::Gmail,
            _ => Self::Cloudflare,
        }
    }
}

enum Provider {
    Cloudflare {
        binding: JsValue,
        send: js_sys::Function,
        from: String,
    },
    Gmail(crate::mail::gmail::Gmail),
}

pub struct Sender {
    provider: Provider,
    pub base_url: String,
}
impl Sender {
    pub async fn from_env(env: &Env) -> Result<Self, String> {
        let base_url = env
            .var("SERVER_URL")
            .map_err(|_| "SERVER_URL missing")?
            .to_string();
        let url = worker::Url::parse(&base_url).map_err(|_| "SERVER_URL invalid")?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || url.path() != "/"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("SERVER_URL must be an HTTPS origin".into());
        }
        let kind = TransportKind::parse(
            env.var("NOTIFICATION_TRANSPORT")
                .ok()
                .map(|v| v.to_string())
                .as_deref(),
        );
        let provider = match kind {
            TransportKind::Gmail => Provider::Gmail(
                crate::mail::gmail::Gmail::connect(env)
                    .await?
                    .ok_or("gmail secrets missing")?,
            ),
            TransportKind::Cloudflare => Self::cloudflare(env)?,
        };
        Ok(Self {
            provider,
            base_url: base_url.trim_end_matches('/').into(),
        })
    }
    fn cloudflare(env: &Env) -> Result<Provider, String> {
        let from = env
            .var("NOTIFICATION_FROM")
            .map_err(|_| "NOTIFICATION_FROM missing")?
            .to_string();
        if !event_checkin_domain::validation::is_plausible_email(&from) {
            return Err("NOTIFICATION_FROM invalid".into());
        }
        let binding = js_sys::Reflect::get(env, &JsValue::from_str("EMAIL"))
            .map_err(|_| "EMAIL binding missing")?;
        let send = js_sys::Reflect::get(&binding, &JsValue::from_str("send"))
            .map_err(|_| "EMAIL binding missing")?
            .dyn_into::<js_sys::Function>()
            .map_err(|_| "EMAIL.send invalid")?;
        Ok(Provider::Cloudflare {
            binding,
            send,
            from,
        })
    }
    pub async fn send(&self, message: &Message) -> Result<String, String> {
        match &self.provider {
            Provider::Cloudflare {
                binding,
                send,
                from,
            } => {
                let mut body = serde_json::to_value(message).map_err(|_| "E_VALIDATION_ERROR")?;
                body["from"] = serde_json::json!({"email":from,"name":"BeThere"});
                let payload =
                    js_sys::JSON::parse(&body.to_string()).map_err(|_| "E_VALIDATION_ERROR")?;
                let promise = send
                    .call1(binding, &payload)
                    .map_err(error_code)?
                    .dyn_into::<js_sys::Promise>()
                    .map_err(|_| "UNKNOWN")?;
                let result = JsFuture::from(promise).await.map_err(error_code)?;
                js_sys::Reflect::get(&result, &JsValue::from_str("messageId"))
                    .ok()
                    .and_then(|v| v.as_string())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "UNKNOWN".into())
            }
            Provider::Gmail(gmail) => {
                // multipart/alternative: the house-style HTML (`mail::layout`)
                // and the text body, which carries every word and link the
                // HTML does. `crate::mail::message` is proven against header
                // injection and Thai subjects.
                let mail = crate::mail::message::Mail {
                    from_name: "BeThere",
                    from_email: &gmail.from,
                    to: &message.to,
                    subject: &message.subject,
                    text: &message.text,
                    html: Some(&message.html),
                    unsubscribe_url: None,
                };
                let raw = crate::mail::message::gmail_raw(&mail).ok_or("E_VALIDATION_ERROR")?;
                gmail.send(&raw).await.map_err(gmail_code)
            }
        }
    }
}

/// Gmail's outcome in the outbox's code vocabulary (`policy::failure_state`).
/// 403 and 429 are quota or token trouble that a later run can get past; any
/// other refusal is about this mail and is final; an ambiguous send is never
/// replayed, because the mail may have gone.
pub fn gmail_code(error: crate::mail::gmail::SendError) -> String {
    use crate::mail::gmail::SendError;
    match error {
        SendError::Refused(403 | 429) => "E_RATE_LIMIT_EXCEEDED".into(),
        SendError::Refused(_) => "E_VALIDATION_ERROR".into(),
        SendError::Ambiguous(_) => "UNKNOWN".into(),
    }
}
fn error_code(e: JsValue) -> String {
    // Store only recognized code-shaped values, never raw provider errors with PII.
    js_sys::Reflect::get(&e, &JsValue::from_str("code"))
        .ok()
        .and_then(|v| v.as_string())
        .filter(|s| {
            s.len() < 80
                && s.starts_with("E_")
                && s.chars().all(|c| c.is_ascii_uppercase() || c == '_')
        })
        .unwrap_or_else(|| "UNKNOWN".into())
}
