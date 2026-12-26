-- Solana badge app "bethere": link a badge to a BeThere account, and sign
-- organiser Live commands (devrel badge-apps/bethere-server-api.md).

-- One badge, one account. Keyed by the badge server's X-Badge-Id (emulator
-- ids start with "e"). Relinking a badge replaces its row.
CREATE TABLE IF NOT EXISTS badge_links (
  badge_id   TEXT PRIMARY KEY,
  email      TEXT NOT NULL,
  badge_user TEXT NOT NULL DEFAULT '',
  linked_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_badge_links_email ON badge_links(email);

-- A pairing code the badge shows; the phone confirms it once, within 10 minutes.
CREATE TABLE IF NOT EXISTS badge_pairings (
  code       TEXT PRIMARY KEY,
  badge_id   TEXT NOT NULL,
  badge_user TEXT NOT NULL DEFAULT '',
  expires_ms INTEGER NOT NULL,
  used_ms    INTEGER
);
CREATE INDEX IF NOT EXISTS idx_badge_pairings_badge ON badge_pairings(badge_id);

-- Badge request ids seen in the last minutes (replay guard). INSERT OR IGNORE
-- is the check and the claim in one statement.
CREATE TABLE IF NOT EXISTS badge_requests (
  request_id TEXT PRIMARY KEY,
  seen_ms    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_badge_requests_seen ON badge_requests(seen_ms);

-- The Live command counter per event tag (the slug the command is signed
-- for): strictly increasing, below 2^31. Keyed by tag, not event id, because
-- badges remember the last seq per tag: a slug reused by a new event keeps
-- counting up instead of restarting below what the badges already saw.
CREATE TABLE IF NOT EXISTS badge_command_seq (
  tag TEXT PRIMARY KEY,
  seq INTEGER NOT NULL
);
