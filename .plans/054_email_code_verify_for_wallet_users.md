# 054: Confirm a wallet user's email from the first mail

Status: **design agreed 2026-12-16; PR 1 (worker) built, PR 2 (frontend) next.** Session
`event-checkin-60`. Owner answers (2026-12-16): easiest flow for the user
wins; confirm button in the first mail with a code as fallback; enrol past
registrations; replace an old wallet link with a confirm step and a notice
mail; confirmation mail bypasses `NOTIFICATIONS_ONLY_TO`, capped per day;
email-code sign-in (no wallet, no Google) is phase 2.

## Why

A person who signs in with a Solana wallet and types an email has never
proved they own that mailbox. Today that costs them:

- **No mail.** Enrollment needs a Google-verified email
  (`db/attendees/writes.rs`, `notify_verified_email`): no "seat confirmed",
  reminder or refund mail (`.issues/200`).
- **No inbox, no feedback** (`handlers/notifications.rs`, `feedback.rs`).
- **No PromptPay seat and no credit**: a wallet session with a typed email
  is refused a THB-only deposit and cannot spend credit
  (`handlers/register/signup.rs`, `credit_identity_ok`).
- Plan 017 §5.6 accepted this "until OTP" because nothing could send mail.
  Gmail sending is live since pull 334.

## The flow (phase 1)

1. **Register as today.** A wallet user types their email; nothing new on
   the form. (Wallet sessions can only register a brand-new email; an email
   with an account is already refused, plan 017 §5.)
2. **One mail, sent at once** (not through the hourly outbox): "Confirm your
   email for BeThere", event name, a **Confirm** button and a six-digit code.
   Sent from the request with `wait_until`, through the Gmail transport, in
   the house layout, EN + TH.
3. **The button opens `/confirm-email?t=…`** on any device or browser. The
   page shows the event and the wallet (`7Xk9…Qm3p`) and one **Confirm**
   button. A person must press it: Gmail and Outlook link scanners open
   links on their own, and an auto-confirm would let someone type another
   person's email and have it confirmed for their own wallet.
4. **Fallback code.** Under the "check your inbox" line, after registering,
   a six-digit box (`autocomplete="one-time-code"`) for anyone who can't use
   the link (Phantom's in-app browser opens mail elsewhere).
5. **On confirm** (either path), in one D1 batch:
   - `developer_profiles`: (email, wallet) with `wallet_email_verified = 1`,
     issuer `email-confirm`. Every later wallet sign-in resolves to the email
     (`find_verified_email_by_wallet`).
   - Enrol that email's registrations for events that have not ended, so
     reminders, seat and refund mail reach them (subject to the outbox's own
     rules and `NOTIFICATIONS_ONLY_TO`).
6. **The open page updates itself.** The registration page polls
   `/api/auth/email-confirm/status`; once confirmed it gets a session
   re-issued as verified, and the "check your inbox" line becomes
   "Email confirmed".
7. **Profile card** for people who skipped it: "Confirm your email" sends the
   same mail. Only here can the email already be linked to another wallet:
   the page asks "This email is linked to wallet 7Xk9…Qm3p. Replace it with
   this wallet?", and after replacing, a notice mail goes to the address.

Phase 2 (later): sign in with an email code alone, reusing the same table,
mail and limits.

## Storage: migration 0073 `email_confirmations`

| column | |
|---|---|
| `id` TEXT PK | uuid v7 |
| `email` TEXT | lower-cased |
| `wallet` TEXT | the session's wallet; confirms only for this wallet |
| `event_id` TEXT | for the mail and the page ('' from the profile card) |
| `link_hash` TEXT UNIQUE | keyed blake3 of a 32-byte random link token |
| `code_hash` TEXT | keyed blake3 of the six-digit code |
| `expires_ms` INTEGER | link 7 days, code 30 minutes |
| `attempts` INTEGER | wrong codes, max 5, then the code is dead (the link still works) |
| `confirmed_ms` INTEGER NULL | single use |
| `created_ms` INTEGER | rate limits, purge after 30 days |

D1, not KV: the attempt counter must be read-your-write. Secrets never stored
in clear; the keyed hash uses the existing `JWT_SECRET`-derived key.

## Limits and safety

- Sends: 1 per registration; resend 3 per email per hour; 5 per wallet per
  hour; whole project 100 confirmation mails per day (the Gmail account allows
  about 500 a day in total, shared with notifications).
- The mail carries only the event name, the button and the code: nothing
  from the ticket. Someone who receives it without registering can ignore it;
  it says so in both languages.
- No email, code, token or wallet in logs: fingerprints only.
- No `://` in error texts (redactor).
- Routes: send/status/verify-code take `Extension<Claims>` and sit in the
  authed router; the link confirm is public (the token is the proof) and is a
  POST from the page, never a GET.

## Tests

- domain: token and code generation, keyed hash, constant-time compare.
- worker: migration in SQLite; link confirm single use and expiry; code
  lockout after 5; wrong wallet refused; enrolment covers only events not
  ended; rate limits; router placement guard; no PII in logs.
- frontend: confirm page needs a press (no auto-POST); one-time-code input.
- Staging end to end with the project inbox.

## Found while building (PR 1)

- `developer_profiles.wallet_email_issuer` had `CHECK IN ('google')` (0031),
  so the bind would have failed in production. 0073 rebuilds the table with
  `'email-confirm'` allowed; columns, rows and indexes kept (SQL test).
- A wallet can be verified for one email only (unique index). Confirming a
  wallet for a new email clears its verified link to the old one first: the
  wallet moves to the mailbox its owner just proved.
- **Verified sessions stay "fresh proof only"** (`docs/notifications.md`,
  guard `notification_identity_guard`): wallet sign-in does not become
  verified because a link exists. Only the session that types the code, or
  polls within 15 minutes of a confirmation by its wallet, gets one.
- **Open (owner):** because of that, a confirmed wallet user's *later*
  registrations are not enrolled for mail; only registrations that existed
  at confirmation are. Options: (a) accept, and offer "confirm again" on the
  ticket; (b) enrol at registration when the wallet's verified link matches
  the email, which relaxes the September hardening rule.

## Order

1. Migration 0073 + domain + worker + tests (PR 1).
2. Frontend: confirm page, post-registration line and code box, profile card,
   EN + TH (PR 2).
3. Staging end to end; release with an owner go.
