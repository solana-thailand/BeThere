# 054: Email code to verify a wallet user's email

Status: **design, waiting on owner answers** (§8). Nothing built. Written
2026-12-16, session `event-checkin-60`.

## Why

A person who signs in with a Solana wallet and types an email has never
proved they own that mailbox. Today that costs them:

- **No mail.** Notification enrollment needs a Google-verified email
  (`db/attendees/writes.rs`, `notify_verified_email`), so wallet users get no
  "seat confirmed", reminder or refund mail (`.issues/200`).
- **No inbox, no feedback.** `handlers/notifications.rs` and
  `handlers/feedback.rs` refuse sessions without `email_verified`.
- **No wallet bind from a wallet session.** `wallet_bind` needs a verified
  email; the only way to get one is Google, which some wallet users don't use.
- **Plan 017 residual §5.6** (email squatting) was accepted "until OTP"
  because there was no way to send mail. Gmail sending is live since pull 334,
  so that reason is gone.

## What (v1)

A six-digit code sent to the email, typed back within 10 minutes. Success
means the same as a Google sign-in proving that email:

1. `developer_profiles` gets `wallet_email_verified = 1`, issuer
   `email-code`, for (email, wallet): `find_verified_email_by_wallet` then
   resolves the wallet to that email at every later wallet sign-in.
2. The session is re-issued with `email_verified = true`
   (`create_verified_email_jwt`).
3. Their existing registrations for upcoming events are enrolled for mail
   (open question 3).

Not in v1: signing in with an email code alone (no wallet, no Google).
That is a second login method with its own account-takeover surface; see §8.

## Flow

```
wallet session ──► POST /api/auth/email-code/start  {email}
                     rate limits ─► code (6 digits, CSPRNG)
                     store keyed hash + expiry + attempts (D1)
                     send via the Gmail transport (house layout, EN + TH)
                   ◄─ 200 {sent: true}   (same answer whether or not the
                                          email is known: no enumeration)
user types code ─► POST /api/auth/email-code/verify {email, code}
                     constant-time compare, ≤ 5 tries, single use
                     bind (email, wallet) as verified, enroll, new JWT
                   ◄─ 200 + session cookie
```

Both routes sit in the **authed** router (they take `Extension<Claims>`;
memory `worker-router-claims-wiring`) and accept only wallet sessions.

## Storage: migration 0073 `email_codes`

| column | |
|---|---|
| `email` TEXT | lower-cased |
| `wallet` TEXT | the session's wallet; a code only verifies for the wallet that asked |
| `code_hash` TEXT | blake3 keyed with a Worker secret, never the code |
| `expires_ms` INTEGER | now + 10 min |
| `attempts` INTEGER | verify tries, max 5, then the code is dead |
| `used_ms` INTEGER NULL | single use |
| `created_ms` INTEGER | for the send rate limit and purge |

D1, not KV: the attempt counter must be read-your-write. A new send replaces
the previous code for the same (email, wallet). Rows older than a day are
purged by the existing cleanup cron.

## Abuse and limits

- Sends: 3 per email per hour, 5 per wallet per hour, 20 per IP per day.
- Gmail consumer quota is about 500 mails a day for the whole project. OTP
  counts against the same quota as notifications; a cap of 100 OTP mails per
  day keeps notifications safe (open question 2).
- The code, the hash and the email never go into logs: fingerprints only
  (`state.log_fingerprint`), checked by the PII log probe.
- Error texts contain no `://` (redactor).
- CPU: one blake3 and one D1 write per call, far under the 10 ms cap.

## Frontend

- Profile, wallet session, unverified email: a "Verify your email" card,
  email field, "Send code", six-digit input, resend after 60 s.
- After registering with a wallet: one line under the ticket, "Verify your
  email to get reminders", linking to that card.
- EN + TH strings in `locales/*/profile.json`; mail copy in `mail::layout`.

## Tests

- `domain`: code format, keyed-hash round trip, constant-time compare.
- `worker/tests`: router placement (authed), rate limits, expiry, 5-try
  lockout, single use, wrong wallet rejected, no enumeration (same body for
  known and unknown emails), migration test in SQLite.
- Staging: a wallet session verifies the project inbox end to end; the code
  mail is read in that inbox.

## Order

1. Owner answers §8.
2. Migration 0073 + domain + worker handlers + tests (one PR).
3. Frontend card + locales (second PR, same feature branch).
4. Staging end to end, then a release with an owner go.

## 8. Questions for the owner

1. **Scope:** v1 is "verify the email of a wallet user". Do you also want
   "sign in with an email code" (no wallet, no Google) now, or later?
2. **Quota:** cap OTP at 100 mails a day? Prod notifications are still
   limited to the project inbox (`NOTIFICATIONS_ONLY_TO`); OTP mail must go
   to the person's own address, so it would bypass that list. OK?
3. **Back-enrollment:** after verifying, enroll the person's existing
   registrations for upcoming events (they would then get reminders and
   refund mail), or only new registrations?
4. **Existing binding:** if the email is already bound to a different
   wallet, the mailbox owner has now proved ownership. Replace the old
   binding (one wallet per email, plan 017 §5.4), or refuse and ask them to
   unlink from the profile first?
