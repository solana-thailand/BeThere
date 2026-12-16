use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use worker::{Bucket, Context, D1Database, Env, KvStore, ObjectNamespace, RateLimiter};

// JsCast for converting the raw R2 binding handle to `js_sys::Object`.
use wasm_bindgen::JsCast;

// ---------------------------------------------------------------------------
// Cached bindings — stable per Workers isolate, avoid JS interop on every request
// ---------------------------------------------------------------------------

/// Cached stable bindings (KV + D1 + DO) — read once per isolate, not per request.
///
/// `env.kv()`, `env.d1()`, and `env.durable_object()` cross the WASM↔JS boundary.
/// Since bindings don't change within an isolate's lifetime, cache them alongside config.
struct CachedBindings {
    quiz_kv: Option<KvStore>,
    events_kv: Option<KvStore>,
    d1: Option<Arc<D1Database>>,
    r2: Option<Bucket>,
    /// Raw JS handle to the R2 binding. `worker` 0.8.x's `get` builder sends a
    /// `range: null` option that makes R2 throw internal error 10001 on every
    /// get (even missing keys). We call `bucket.get(key)` directly via this raw
    /// object (no options) to bypass that bug. See `storage::get_object`.
    r2_raw: Option<js_sys::Object>,
    event_do: Option<ObjectNamespace>,
    auth_rate_limiter: Option<Arc<RateLimiter>>,
    claim_rate_limiter: Option<Arc<RateLimiter>>,
    deposit_rate_limiter: Option<Arc<RateLimiter>>,
    webhook_rate_limiter: Option<Arc<RateLimiter>>,
    sheets_fallback_rate_limiter: Option<Arc<RateLimiter>>,
}

static CACHED_BINDINGS: OnceLock<CachedBindings> = OnceLock::new();

use event_checkin_domain::config::{
    AppConfig, EventDefaults, GoogleOAuthConfig, GoogleServiceAccountConfig, NftConfig,
    ServerConfig, SheetsConfig, SolanaConfig,
};

/// Global cache for the parsed `AppConfig`.
///
/// Built once per Workers isolate, reused across all subsequent fetch requests.
/// Only the KV bindings and `webhook_secret` are re-read per request (cheap
/// single calls to `env.kv()` / `env.var()`).
///
/// Safe because `AppConfig` is pure Rust data — no JS interop objects — so it
/// is `Send + Sync`.
static CACHED_CONFIG: OnceLock<Arc<AppConfig>> = OnceLock::new();

/// Whether the `WEBHOOK_SECRET` empty-warning has already been emitted.
/// Prevents log spam on every request when the var is not set.
static WARNED_WEBHOOK_SECRET: OnceLock<()> = OnceLock::new();

/// Application state available to all Axum handlers on Workers.
///
/// Holds the parsed config. The `Env` is not stored here — the SPA fallback
/// uses `include_str!` for `index.html` instead of the ASSETS binding.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    /// KV namespace for quiz questions and progress (Issue 002).
    /// `None` if the `QUIZ` binding is not configured in `wrangler.toml`.
    pub quiz_kv: Option<KvStore>,
    /// KV namespace for event registry and per-event config (Issue 004).
    /// `None` if the `EVENTS` binding is not configured in `wrangler.toml`.
    pub events_kv: Option<KvStore>,
    /// D1 database for claim locks and audit trail (Issue 037).
    /// `None` if the `DB` binding is not configured in `wrangler.toml`.
    /// Wrapped in `Arc` because `D1Database` is not `Clone`.
    pub d1: Option<Arc<D1Database>>,
    /// Shared secret for validating webhook `Authorization: Bearer <token>` header.
    /// Webhook handlers fail closed when this is empty.
    pub webhook_secret: String,
    /// Workers fetch-event context — used for `wait_until()` to detach background
    /// tasks (e.g. Google Sheets sync) so the HTTP response returns immediately.
    /// `None` outside the fetch lifecycle (tests, scheduled events).
    pub worker_ctx: Option<Arc<Context>>,
    /// This request's `Env`, for work that reads secrets at request time
    /// (the plan 054 confirmation mail connects to Gmail). `None` outside the
    /// fetch lifecycle, like `worker_ctx`.
    pub worker_env: Option<Arc<Env>>,
    /// R2 bucket for NFT metadata, badge SVGs, slip images, refund proofs (Issue #039).
    /// `None` if the `ASSETS_BUCKET` binding is not configured.
    #[allow(dead_code)]
    pub r2: Option<Bucket>,
    /// Raw JS handle to the R2 binding — used to bypass the `worker` 0.8.x
    /// get-options bug (see `CachedBindings.r2_raw`).
    pub r2_raw: Option<js_sys::Object>,
    /// Durable Object namespace for ACID event writes (Issue #050).
    /// `None` if the `EVENT_DO` binding is not configured.
    pub event_do: Option<ObjectNamespace>,
    /// What the THB slip upload handlers do when an uploaded payment slip is
    /// byte-identical to another attendee's (`THB_SLIP_DUPLICATE_MODE`).
    ///
    /// Worker-local rather than a field on the shared `AppConfig`: this is an
    /// operational dial for one handler pair, not part of the domain contract
    /// the frontend mirrors.
    pub thb_slip_duplicate_mode: String,
    /// The Anthropic API key for the slip agent's vision fallback
    /// (`slip_vision.rs`), present only when `ANTHROPIC_API_KEY` is set AND
    /// `SLIP_AGENT_VISION=on`. `None` means no slip image leaves the worker.
    pub slip_vision_key: Option<String>,
    pub auth_rate_limiter: Option<Arc<RateLimiter>>,
    pub claim_rate_limiter: Option<Arc<RateLimiter>>,
    pub deposit_rate_limiter: Option<Arc<RateLimiter>>,
    pub webhook_rate_limiter: Option<Arc<RateLimiter>>,
    pub sheets_fallback_rate_limiter: Option<Arc<RateLimiter>>,
}

impl AppState {
    /// The capability-token replay window for this request (Issue 071).
    ///
    /// One place turns configuration into a policy, so the window cannot drift
    /// between the claim, quiz and adventure paths.
    pub(crate) fn claim_token_policy(&self) -> crate::claim::ClaimTokenPolicy {
        crate::claim::ClaimTokenPolicy::enforced(self.config.claim_token_ttl_secs)
    }

    /// Build `AppConfig` from Workers environment (called once, cached globally).
    ///
    /// Reads 22+ env vars, creates 2 `HashSet`s, and performs string
    /// allocation. Expensive enough to justify caching.
    fn build_config(env: &Env) -> Result<AppConfig, String> {
        let server_url = get_var(env, "SERVER_URL")
            .unwrap_or_else(|_| "https://bethere.solana-thailand.workers.dev".to_string());

        let claim_base_url =
            get_var(env, "CLAIM_BASE_URL").unwrap_or_else(|_| format!("{server_url}/claim"));

        let raw_redirect_uri = get_secret(env, "GOOGLE_REDIRECT_URI")
            .or_else(|_| get_var(env, "GOOGLE_REDIRECT_URI"))
            .unwrap_or_else(|_| format!("{server_url}/api/auth/callback"));

        let redirect_uri =
            if raw_redirect_uri.contains("localhost") && server_url.contains("workers.dev") {
                format!("{server_url}/api/auth/callback")
            } else {
                raw_redirect_uri
            };

        let google_oauth = GoogleOAuthConfig {
            client_id: get_secret(env, "GOOGLE_CLIENT_ID").unwrap_or_default(),
            client_secret: get_secret(env, "GOOGLE_CLIENT_SECRET").unwrap_or_default(),
            redirect_uri,
        };

        let service_account = GoogleServiceAccountConfig {
            client_email: get_secret(env, "GOOGLE_SERVICE_ACCOUNT_EMAIL").unwrap_or_default(),
            private_key: get_secret(env, "GOOGLE_SERVICE_ACCOUNT_PRIVATE_KEY").unwrap_or_default(),
            token_uri: get_secret(env, "GOOGLE_SERVICE_ACCOUNT_TOKEN_URI").unwrap_or_default(),
        };

        let sheets = SheetsConfig {
            sheet_id: get_secret(env, "GOOGLE_SHEET_ID").unwrap_or_default(),
            sheet_name: get_var(env, "GOOGLE_SHEET_NAME")
                .unwrap_or_else(|_| "Attendees".to_string()),
            staff_sheet_name: get_var(env, "GOOGLE_STAFF_SHEET_NAME")
                .unwrap_or_else(|_| "staff".to_string()),
            contacts_sheet_id: get_var(env, "CONTACTS_SHEET_ID").unwrap_or_default(),
            contacts_sheet_name: get_var(env, "CONTACTS_SHEET_NAME")
                .unwrap_or_else(|_| "Contacts".to_string()),
            events_sheet_name: get_var(env, "EVENTS_SHEET_NAME")
                .unwrap_or_else(|_| "Events".to_string()),
            platform_sheet_id: get_var(env, "PLATFORM_SHEET_ID").unwrap_or_default(),
        };

        let staff_emails_str = get_secret(env, "STAFF_EMAILS").unwrap_or_default();
        let staff_emails: HashSet<String> = staff_emails_str
            .split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();

        let super_admin_emails_str = get_secret(env, "SUPER_ADMIN_EMAILS")
            .or_else(|_| get_var(env, "SUPER_ADMIN_EMAILS"))
            .unwrap_or_else(|_| String::new());
        let super_admin_emails: HashSet<String> = super_admin_emails_str
            .split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();

        let server = ServerConfig {
            // host/port unused on Workers — placeholder values
            host: "0.0.0.0".to_string(),
            port: 0,
            url: server_url,
            claim_base_url,
        };

        // Base Helius RPC host (non-sensitive) — used for DAS reads only now.
        // The api-key is appended separately from HELIUS_API_KEY. Read from secret
        // first, then plain var (wrangler.toml) so the cluster host can live in
        // version control.
        let helius_rpc_url = get_secret(env, "HELIUS_RPC_URL")
            .or_else(|_| get_var(env, "HELIUS_RPC_URL"))
            .unwrap_or_else(|_| "https://devnet.helius-rpc.com".to_string());
        // Crossmint host selects the mint cluster. Default from the Helius cluster
        // so devnet↔mainnet flips with one existing knob; override via CROSSMINT_HOST.
        let crossmint_host = get_secret(env, "CROSSMINT_HOST")
            .or_else(|_| get_var(env, "CROSSMINT_HOST"))
            .unwrap_or_else(|_| {
                if helius_rpc_url.contains("mainnet") {
                    "www.crossmint.com".to_string()
                } else {
                    "staging.crossmint.com".to_string()
                }
            });
        let solana = SolanaConfig {
            rpc_url: helius_rpc_url,
            api_key: get_secret(env, "HELIUS_API_KEY").unwrap_or_else(|_| String::new()),
            crossmint_host,
            // Secret (never in version control).
            crossmint_api_key: get_secret(env, "CROSSMINT_API_KEY")
                .unwrap_or_else(|_| String::new()),
            // Non-sensitive collection id — secret first, then wrangler var.
            crossmint_collection_id: get_secret(env, "CROSSMINT_COLLECTION_ID")
                .or_else(|_| get_var(env, "CROSSMINT_COLLECTION_ID"))
                .unwrap_or_else(|_| String::new()),
        };

        let nft = NftConfig {
            collection_mint: get_secret(env, "NFT_COLLECTION_MINT")
                .unwrap_or_else(|_| String::new()),
            metadata_uri: get_secret(env, "NFT_METADATA_URI").unwrap_or_else(|_| String::new()),
            image_url: get_secret(env, "NFT_IMAGE_URL").unwrap_or_else(|_| String::new()),
        };

        let event_defaults = EventDefaults {
            name: get_var(env, "EVENT_NAME").unwrap_or_else(|_| {
                "Solana x AI Builders: The Road to Mainnet #1 (Bangkok)".to_string()
            }),
            tagline: get_var(env, "EVENT_TAGLINE").unwrap_or_else(|_| {
                "Deep Dive into Rust, AI Agents, and the Solana Ecosystem".to_string()
            }),
            link: get_var(env, "EVENT_LINK").unwrap_or_else(|_| {
                "https://solana-thailand.github.io/genesis/events/road-to-mainnet-1-bangkok/"
                    .to_string()
            }),
            start_ms: get_var(env, "EVENT_START_MS")
                .ok()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(1_777_170_600_000),
            end_ms: get_var(env, "EVENT_END_MS")
                .ok()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(1_777_183_200_000),
            deposit_enabled: get_var(env, "EVENT_DEPOSIT_ENABLED")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false),
            deposit_amount_usdc: get_var(env, "EVENT_DEPOSIT_AMOUNT_USDC")
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0),
            deposit_amount_thb: get_var(env, "EVENT_DEPOSIT_AMOUNT_THB")
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0),
            promptpay_id: get_var(env, "EVENT_PROMPTPAY_ID").unwrap_or_default(),
        };

        let dev_mode = get_var(env, "DEV_MODE")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);

        let dev_email = get_var(env, "DEV_EMAIL").unwrap_or_else(|_| {
            super_admin_emails
                .iter()
                .next()
                .cloned()
                .unwrap_or_else(|| "dev@localhost".to_string())
        });

        let log_fingerprint_key = log_fingerprint_key(env);
        if dev_mode {
            // Refuse DEV_MODE on live production domain only
            let is_live_production = google_oauth
                .redirect_uri
                .contains("bethere.solana-thailand.workers.dev")
                && !google_oauth.redirect_uri.contains("staging");
            if is_live_production {
                return Err(
                    "SECURITY: DEV_MODE=1 is set but redirect_uri looks like live production domain."
                        .to_string(),
                );
            }
            // The impersonated account is a fingerprint like every other
            // identifier in the log stream (Issue 070), keyed with the same
            // key `AppConfig` stores below so the value still correlates.
            tracing::warn!(
                identity_fingerprint = %crate::crypto::identity_fingerprint(&dev_email, &log_fingerprint_key),
                "⚠️  DEV_MODE enabled — JWT verification bypassed, accepting \"dev-token\" as valid"
            );
        }

        Ok(AppConfig {
            google_oauth,
            service_account,
            sheets,
            jwt_secret: jwt_secret(env),
            log_fingerprint_key,
            staff_emails,
            super_admin_emails,
            server,
            solana,
            nft,
            event_defaults,
            dev_mode,
            dev_email,
            github_client_id: get_secret(env, "GITHUB_CLIENT_ID").unwrap_or_default(),
            github_client_secret: get_secret(env, "GITHUB_CLIENT_SECRET").unwrap_or_default(),
            github_redirect_uri: get_secret(env, "GITHUB_REDIRECT_URI")
                .or_else(|_| get_var(env, "GITHUB_REDIRECT_URI"))
                .unwrap_or_default(),
            telegram_bot_token: get_secret(env, "TELEGRAM_BOT_TOKEN").unwrap_or_default(),
            telegram_bot_username: get_secret(env, "TELEGRAM_BOT_USERNAME")
                .or_else(|_| get_var(env, "TELEGRAM_BOT_USERNAME"))
                .unwrap_or_default(),
            sample_event_slug: get_var(env, "SAMPLE_EVENT_SLUG")
                .unwrap_or_default()
                .trim()
                .to_string(),
            turnstile_site_key: get_secret(env, "TURNSTILE_SITE_KEY")
                .or_else(|_| get_var(env, "TURNSTILE_SITE_KEY"))
                .unwrap_or_default(),
            turnstile_secret_key: get_secret(env, "TURNSTILE_SECRET_KEY").unwrap_or_default(),
            slack_webhook_url: get_secret(env, "SLACK_WEBHOOK_URL").unwrap_or_default(),
            // Issue 071: bounds the replay window opened by carrying capability
            // tokens in the URL path, where Cloudflare's request log records
            // them. A non-numeric or absent value falls back to the default;
            // an explicit `0` disables the check (operational kill switch).
            claim_token_ttl_secs: get_var(env, "CLAIM_TOKEN_TTL_SECS")
                .ok()
                .and_then(|raw| raw.trim().parse::<i64>().ok())
                .unwrap_or(crate::claim::DEFAULT_CLAIM_TOKEN_TTL_SECS),
        })
    }

    /// Build `AppState` from Workers environment bindings.
    ///
    /// Caches the expensive `AppConfig` parsing (22+ env var reads, 2 HashSets)
    /// behind a global `OnceLock` so it runs once per Workers isolate.
    /// Only the cheap KV bindings and `webhook_secret` are re-read per request.
    pub fn from_env(env: &Env) -> Result<Self, String> {
        // Use cached config if available, otherwise build + cache it
        let config = match CACHED_CONFIG.get() {
            Some(cached) => Arc::clone(cached),
            None => {
                let cfg = Self::build_config(env)?;
                let arc = Arc::new(cfg);
                // Best-effort: if another invocation beat us, that's fine —
                // both produce identical configs from the same env.
                let _ = CACHED_CONFIG.set(arc.clone());
                arc
            }
        };

        // Bindings are stable per isolate — cache to avoid JS interop on every request
        let bindings = match CACHED_BINDINGS.get() {
            Some(cached) => cached,
            None => {
                let r2 = env.bucket("ASSETS_BUCKET").ok();
                // Raw JS handle for direct `bucket.get(key)` calls — bypasses
                // the worker 0.8.x get-options `range: null` bug (R2 error 10001).
                // Only needed for reads; falls back to the typed `Bucket` if absent.
                let r2_raw = js_sys::Reflect::get(
                    env.as_ref(),
                    &wasm_bindgen::JsValue::from("ASSETS_BUCKET"),
                )
                .ok()
                .filter(|v| !v.is_undefined() && !v.is_null())
                .and_then(|v| v.dyn_into::<js_sys::Object>().ok());
                let b = CachedBindings {
                    quiz_kv: env.kv("QUIZ").ok(),
                    events_kv: env.kv("EVENTS").ok(),
                    d1: env.d1("DB").ok().map(Arc::new),
                    r2,
                    r2_raw,
                    event_do: env.durable_object("EVENT_DO").ok(),
                    auth_rate_limiter: env.rate_limiter("AUTH_RATE_LIMITER").ok().map(Arc::new),
                    claim_rate_limiter: env.rate_limiter("CLAIM_RATE_LIMITER").ok().map(Arc::new),
                    deposit_rate_limiter: env
                        .rate_limiter("DEPOSIT_RATE_LIMITER")
                        .ok()
                        .map(Arc::new),
                    webhook_rate_limiter: env
                        .rate_limiter("WEBHOOK_RATE_LIMITER")
                        .ok()
                        .map(Arc::new),
                    sheets_fallback_rate_limiter: env
                        .rate_limiter("SHEETS_FALLBACK_RATE_LIMITER")
                        .ok()
                        .map(Arc::new),
                };
                let _ = CACHED_BINDINGS.set(b);
                CACHED_BINDINGS.get().unwrap()
            }
        };

        let quiz_kv = bindings.quiz_kv.clone();
        let events_kv = bindings.events_kv.clone();
        let d1 = bindings.d1.clone();
        let r2 = bindings.r2.clone();
        let r2_raw = bindings.r2_raw.clone();
        let event_do = bindings.event_do.clone();
        let auth_rate_limiter = bindings.auth_rate_limiter.clone();
        let claim_rate_limiter = bindings.claim_rate_limiter.clone();
        let deposit_rate_limiter = bindings.deposit_rate_limiter.clone();
        let webhook_rate_limiter = bindings.webhook_rate_limiter.clone();
        let sheets_fallback_rate_limiter = bindings.sheets_fallback_rate_limiter.clone();

        let webhook_secret = get_var(env, "WEBHOOK_SECRET").unwrap_or_default();
        if webhook_secret.is_empty() {
            // VULN-005: Only warn in dev mode, but still allow startup.
            // Production deployments MUST set WEBHOOK_SECRET — the deposit
            // webhook handler now rejects requests when it's empty.
            let _ = WARNED_WEBHOOK_SECRET.get_or_init(|| {
                tracing::error!(
                    "WEBHOOK_SECRET not set — deposit webhook handler will reject all requests. \
                     Set WEBHOOK_SECRET in your environment."
                );
            });
        }

        // Seed the escrow cluster selector from the Env binding. std::env is empty in the
        // wasm Workers runtime, so solana_escrow can only learn the target cluster this way.
        // Seeded once per isolate; defaults to devnet when SOLANA_CLUSTER is unset.
        crate::solana_escrow::seed_cluster_from_env(env);
        // The devnet sandbox reads the cluster, so it is seeded after it.
        crate::sandbox::config::seed_from_env(env);

        Ok(Self {
            config,
            quiz_kv,
            events_kv,
            d1,
            r2,
            r2_raw,
            event_do,
            auth_rate_limiter,
            claim_rate_limiter,
            deposit_rate_limiter,
            webhook_rate_limiter,
            sheets_fallback_rate_limiter,
            webhook_secret,
            // Unset is not an error: `DuplicateMode::parse` maps anything
            // unrecognised to Report, which records the collision without
            // blocking anyone.
            thb_slip_duplicate_mode: get_var(env, "THB_SLIP_DUPLICATE_MODE").unwrap_or_default(),
            // Two switches on purpose: the key may be set for another reason,
            // and sending slip images out is an owner decision (plan 033 §4 Q3).
            slip_vision_key: match get_var(env, "SLIP_AGENT_VISION").as_deref() {
                Ok("on") => get_secret(env, "ANTHROPIC_API_KEY")
                    .ok()
                    .filter(|k| !k.is_empty()),
                _ => None,
            },
            worker_ctx: None,
            worker_env: None,
        })
    }

    /// Attach the Workers fetch-event context so handlers can call `wait_until()`.
    pub fn with_ctx(mut self, ctx: Context) -> Self {
        self.worker_ctx = Some(Arc::new(ctx));
        self
    }

    /// Check if a given email is in the staff emails allowlist.
    pub fn is_staff(&self, email: &str) -> bool {
        self.config.staff_emails.contains(&email.to_lowercase())
    }

    /// Mint a keyed, one-way correlation value for one identifier (Issue 070).
    ///
    /// Use this for every email, wallet address, or transaction signature that
    /// would otherwise be written into the Worker log stream. Handlers hold
    /// `AppState`, so this keeps the deployment secret at a single call site
    /// instead of spelling out the key at each `tracing!` field.
    pub(crate) fn log_fingerprint(&self, identifier: &str) -> String {
        crate::crypto::identity_fingerprint(identifier, &self.config.log_fingerprint_key)
    }

    /// Borrow a [`LogRedactor`] to hand down into stateless helpers.
    ///
    /// Prefer [`Self::log_fingerprint`] inside a handler. This exists for the
    /// pure parsers and background tasks that must emit correlatable log fields
    /// but have no reason to hold `AppState` — or the raw secret — themselves.
    pub(crate) fn log_redactor(&self) -> crate::crypto::LogRedactor<'_> {
        crate::crypto::LogRedactor::new(&self.config.log_fingerprint_key)
    }
}

/// The session-signing secret, with the local-dev fallback.
fn jwt_secret(env: &Env) -> String {
    get_secret(env, "JWT_SECRET").unwrap_or_else(|_| "bethere_dev_jwt_secret_2026".to_string())
}

/// The log-fingerprint key (plan 029, ISO 27001 8.11): its own secret, so a
/// leaked log fingerprint cannot be brute-forced with, and does not rotate
/// with, the key that signs sessions. Until `LOG_FINGERPRINT_KEY` is
/// provisioned it is `JWT_SECRET`, i.e. every fingerprint stays what it was.
/// Setting it changes every fingerprint once: logs from before and after the
/// switch no longer correlate.
fn log_fingerprint_key(env: &Env) -> String {
    match get_secret(env, "LOG_FINGERPRINT_KEY") {
        Ok(key) if !key.trim().is_empty() => key,
        _ => jwt_secret(env),
    }
}

/// Read a secret from Workers environment (set via `wrangler secret put`).
fn get_secret(env: &Env, key: &str) -> Result<String, String> {
    env.secret(key)
        .map(|s| s.to_string())
        .map_err(|e| format!("secret '{key}' not configured: {e}"))
}

/// Read a variable from Workers environment (set in `wrangler.toml` [vars]).
fn get_var(env: &Env, key: &str) -> Result<String, String> {
    env.var(key)
        .map(|v| v.to_string())
        .map_err(|e| format!("var '{key}' not configured: {e}"))
}

// ---------------------------------------------------------------------------
// Per-request context on a per-isolate router
// ---------------------------------------------------------------------------

/// This request's Workers `Context`, carried in the request's extensions.
///
/// The API router is built once per isolate (`lib.rs`): building its ~200
/// routes cost about 4.7 ms of CPU per request on the 10 ms free plan
/// (measured on staging 2026-12-13). Its stored `AppState` therefore has no
/// `worker_ctx`; `fetch` inserts the live one here on every request.
#[derive(Clone)]
pub struct RequestCtx(pub Arc<Context>);

/// This request's `Env`, carried next to [`RequestCtx`] for the same reason.
#[derive(Clone)]
pub struct RequestEnv(pub Arc<Env>);

/// The app state for this request: the router's shared state plus this
/// request's `worker_ctx` (for `wait_until`).
///
/// Every handler and middleware takes this instead of `State<AppState>`.
/// `State<AppState>` would hand back the cached router's state, whose
/// `worker_ctx` is `None`, and every background write (Sheets sync, edge
/// cache store, alerts) would be skipped or run inline.
/// `tests/request_state_guard.rs` keeps `State<AppState>` out of `src/`.
pub struct RequestState(pub AppState);

impl axum::extract::FromRequestParts<AppState> for RequestState {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let mut state = state.clone();
        if let Some(RequestCtx(ctx)) = parts.extensions.get::<RequestCtx>() {
            state.worker_ctx = Some(Arc::clone(ctx));
        }
        if let Some(RequestEnv(env)) = parts.extensions.get::<RequestEnv>() {
            state.worker_env = Some(Arc::clone(env));
        }
        Ok(Self(state))
    }
}
