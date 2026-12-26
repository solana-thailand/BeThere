-- Plan 054: a wallet user confirms the email they typed, from a button in
-- the first mail (or a six-digit code as fallback). One row per mail sent.
--
-- Only keyed hashes are stored: the link token and the code never sit in D1
-- in clear. `wallet` is the session wallet that asked; a confirmation only
-- binds (email, wallet) for that wallet.
CREATE TABLE IF NOT EXISTS email_confirmations (
  id           TEXT PRIMARY KEY,
  email        TEXT NOT NULL,
  wallet       TEXT NOT NULL,
  event_id     TEXT NOT NULL DEFAULT '',
  link_hash    TEXT NOT NULL UNIQUE,
  code_hash    TEXT NOT NULL,
  link_expires_ms INTEGER NOT NULL,
  code_expires_ms INTEGER NOT NULL,
  attempts     INTEGER NOT NULL DEFAULT 0,
  confirmed_ms INTEGER,
  created_ms   INTEGER NOT NULL
);

-- Send limits: per email and per wallet in the last hour, all in the last day.
CREATE INDEX IF NOT EXISTS idx_email_confirmations_email ON email_confirmations(email, created_ms);
CREATE INDEX IF NOT EXISTS idx_email_confirmations_wallet ON email_confirmations(wallet, created_ms);
CREATE INDEX IF NOT EXISTS idx_email_confirmations_created ON email_confirmations(created_ms);

-- developer_profiles.wallet_email_issuer accepted only 'google' (0031, a
-- column CHECK added by ALTER, which SQLite cannot change in place). Rebuild
-- the table with 'email-confirm' allowed. Columns are listed in the order
-- 0002 + 0025 + 0031 left them; no other table or trigger references it,
-- only its own indexes, recreated below as they were.
CREATE TABLE developer_profiles_v2 (
    email              TEXT PRIMARY KEY,
    display_name       TEXT NOT NULL DEFAULT '',
    wallet_address     TEXT,
    github_handle      TEXT,
    discord_handle     TEXT,
    twitter_handle     TEXT,
    experience_level   TEXT,
    primary_role       TEXT,
    tech_stack         TEXT NOT NULL DEFAULT '[]',
    interests          TEXT NOT NULL DEFAULT '[]',
    learning_goals     TEXT NOT NULL DEFAULT '',
    expectations       TEXT NOT NULL DEFAULT '',
    company_org        TEXT NOT NULL DEFAULT '',
    location_city      TEXT NOT NULL DEFAULT '',
    consent_outreach   INTEGER NOT NULL DEFAULT 0,
    first_seen_at      TEXT NOT NULL DEFAULT (datetime('now')),
    last_active_at     TEXT NOT NULL DEFAULT (datetime('now')),
    total_events       INTEGER NOT NULL DEFAULT 0,
    badges_earned      TEXT NOT NULL DEFAULT '[]',
    created_at         TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at         TEXT NOT NULL DEFAULT (datetime('now')),
    telegram_handle    TEXT,
    telegram_id        TEXT,
    github_verified    INTEGER NOT NULL DEFAULT 0,
    telegram_verified  INTEGER NOT NULL DEFAULT 0,
    discord_verified   INTEGER NOT NULL DEFAULT 0,
    github_verified_at TEXT,
    telegram_verified_at TEXT,
    discord_verified_at TEXT,
    wallet_email_verified INTEGER NOT NULL DEFAULT 0 CHECK(wallet_email_verified IN (0,1)),
    wallet_email_verified_at TEXT,
    wallet_email_issuer TEXT CHECK(wallet_email_issuer IS NULL OR wallet_email_issuer IN ('google','email-confirm'))
);

INSERT INTO developer_profiles_v2 (
    email, display_name, wallet_address, github_handle, discord_handle, twitter_handle,
    experience_level, primary_role, tech_stack, interests, learning_goals, expectations,
    company_org, location_city, consent_outreach, first_seen_at, last_active_at,
    total_events, badges_earned, created_at, updated_at, telegram_handle, telegram_id,
    github_verified, telegram_verified, discord_verified, github_verified_at,
    telegram_verified_at, discord_verified_at, wallet_email_verified,
    wallet_email_verified_at, wallet_email_issuer)
SELECT
    email, display_name, wallet_address, github_handle, discord_handle, twitter_handle,
    experience_level, primary_role, tech_stack, interests, learning_goals, expectations,
    company_org, location_city, consent_outreach, first_seen_at, last_active_at,
    total_events, badges_earned, created_at, updated_at, telegram_handle, telegram_id,
    github_verified, telegram_verified, discord_verified, github_verified_at,
    telegram_verified_at, discord_verified_at, wallet_email_verified,
    wallet_email_verified_at, wallet_email_issuer
FROM developer_profiles;

DROP TABLE developer_profiles;
ALTER TABLE developer_profiles_v2 RENAME TO developer_profiles;

CREATE INDEX idx_dev_profiles_experience ON developer_profiles(experience_level);
CREATE INDEX idx_dev_profiles_role       ON developer_profiles(primary_role);
CREATE INDEX idx_dev_profiles_location   ON developer_profiles(location_city);
CREATE INDEX idx_dev_profiles_consent    ON developer_profiles(consent_outreach) WHERE consent_outreach = 1;
CREATE UNIQUE INDEX idx_dev_profiles_verified_wallet
ON developer_profiles(LOWER(wallet_address))
WHERE wallet_email_verified = 1 AND wallet_address IS NOT NULL;
