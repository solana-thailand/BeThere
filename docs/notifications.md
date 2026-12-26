# Attendee notifications

> **Budget constraint (2026-09-09): $0; no paid services or upgrades.**
> Cloudflare Email Sending needs Workers Paid, so it stays unused. Since
> 2026-12-06 the free path is **Gmail** (`NOTIFICATION_TRANSPORT = "gmail"`):
> the bethere.sol@gmail.com account and `gmail.send` token the subscriber
> announcer already uses (`worker/src/mail`, `docs/gmail_sender_setup.md`).
> A consumer Gmail account has a hard daily sending cap and no paid overage.
> Source for the Cloudflare price: https://developers.cloudflare.com/email-service/platform/pricing/

## Switches (`worker/wrangler.toml` `[vars]`)

| Var | Meaning |
|---|---|
| `NOTIFICATIONS_ENABLED` | `"1"` sends; anything else leaves the queue untouched. Prod: `"1"` since 2026-12-06, limited to the project inbox by `NOTIFICATIONS_ONLY_TO`; staging `"0"`. |
| `NOTIFICATION_TRANSPORT` | `"gmail"` (free) or anything else for Cloudflare Email Sending. |
| `NOTIFICATIONS_KINDS` | Comma list of kinds to send; others are retired as `KIND_OFF`. |
| `NOTIFICATIONS_ONLY_TO` | Comma list of addresses; when set, everyone else's row is held (re-checked hourly, no attempt spent) and sent once the list is cleared. |

The hourly cron (`17 * * * *`, every tick except 03:xx UTC) calls
`notifications::dispatch` after the subscriber announcer. Before 2026-12-06 no
cron called it, so the queue only ever filled.

**Which mail a person gets** (owner, 2026-12-06: one details mail, nothing
repeated):

| Seat | Mails |
|---|---|
| In person, event with a deposit | "Your seat is confirmed" (details, ticket, calendar link) when the slip is approved; "Your payment slip needs attention" only if it is rejected; the reminder the day before. No registration mail. |
| Online, or no deposit | "Your registration is saved" (details, ticket, calendar link); the reminder. |
| Anyone whose deposit is refunded | "Your deposit has been refunded" (English and Thai, ticket link), once per event, at any time, even after the event or a cancelled registration (`refunded`, migration 0072). |

The refund mail is queued by trigger `notification_refunded` when
`attendees.deposit_status` becomes `refunded`, which only the THB refund
handlers write (single, batch, manual). USDC escrow refunds are signed by the
attendee on chain and write nothing to D1, so they send no mail yet.

At 20 per hourly run the queue sends at most 460 a day, under the Gmail
account's daily cap, which the subscriber announcer shares. A send refused
for quota (403/429) is retried later; after five tries it is `failed`, and the
organizer's **Notifications** panel can retry it. The ticket page, deposit page
and in-app inbox show the same status whether or not a mail arrives.

Every mail uses one house style (`worker/src/mail/layout.rs`): a navy BeThere
header, a paper card, a coloured status label, the title and every sentence in
English with Thai under it, the event in a dashed "ticket stub" (Event, When,
Where), one orange button and quieter links under it. It goes out as
`multipart/alternative` (`mail/message.rs`): a plain-text part built from the
same data, which carries every word and link of the HTML (test
`the_text_body_carries_every_link_of_the_html_one`), then the HTML. Inline
styles and tables only (no `<style>`, web fonts or images); every text colour
is at least 4.5:1 on its background, so the button has ink text on the brand
orange (white would be 3.07:1). Times are Bangkok time in English and Thai; a
rejected slip's mail names the reason (`deposit_rejected`, `SlipRejectReason`).
The subscriber announcer still sends plain text.

Preview every kind as `.html` and `.txt`:
`BETHERE_MAIL_PREVIEW_DIR=/tmp/mail cargo test -p event-checkin-worker --lib write_mail_previews -- --ignored`.

BeThere creates registration confirmations, event reminders, deposit confirmations,
rejected-slip notices and refund notices for **new self-registrations with proven email ownership**.
Wallet sessions whose wallet has no verified link to the registering email,
legacy sessions without the verification claim, imports, walk-ins, and historical
registrations are not enrolled. A wallet whose verified link (made after a Google
sign-in or a plan 054 confirmation) is that same email does enrol (owner,
2026-12-16).
Fresh Google sessions carry a signed `email_verified` attestation only after the
provider response passes verification. Legacy users can sign in again to obtain
this attestation for future registrations. Since plan 054 a wallet user can prove
the mailbox too, with the Confirm button or code in a mail sent to it: that
confirmation enrols the email's registrations at events that have not ended, and
the session that confirms (or polls within 15 minutes of it) gets the same
attestation. A stored wallet↔email link alone still earns none. These are event service messages, not marketing.

## Setup

1. Apply migration `0030_notifications.sql` **before deploying the worker**. The
   registration write now batches the attendee and notification enrollment in D1;
   a missing migration correctly fails the registration instead of losing its jobs.
2. Deploy the worker and frontend together. Due messages appear in the signed-in
   attendee's landing-page inbox without a scheduled job or external service.

### Optional future email transport

1. Onboard a sender domain that you own and verify its DNS setup. A `workers.dev`
   hostname cannot be used because its DNS zone is owned by Cloudflare.
2. In `worker/wrangler.toml`, uncomment `[[send_email]]` / `name = "EMAIL"`, set
   `NOTIFICATION_FROM` to an address on that domain, and set
   `NOTIFICATIONS_ENABLED = "1"` when ready to send. `SERVER_URL` must be the public
   HTTPS origin. Staging needs its own explicit settings and a restricted recipient
   binding; never point local tests at production recipients.
3. Add a dispatch schedule suitable for the chosen provider. The checked-in config
   keeps only the existing daily cleanup and reconciliation cron.
4. Test with an explicitly authorized address you control, then inspect the event's
   **Notifications** panel and Cloudflare Email logs. A provider `messageId` means
   acceptance, not confirmed inbox delivery. No real messages are sent by tests.

Sending is disabled in the checked-in config. New registrations still create jobs
while disabled. Review queued registrations before enabling; registration and
payment messages are cancelled once the event ends. There is no historical backfill.
A missing binding or invalid sender stops dispatch before jobs are claimed.

Cloudflare references:
[domain setup](https://developers.cloudflare.com/email-service/get-started/send-emails/),
[Workers binding API](https://developers.cloudflare.com/email-service/api/send-emails/workers-api/).
The installed workers-rs version lacks the structured email builder wrapper, so
`notifications/transport.rs` calls the documented native binding through a small
JS bridge. Provider payloads include both text and escaped HTML; no SMTP or REST
API token is needed.

## Delivery and duplicate behavior

- Registration and outbox enrollment are committed in one D1 batch. A trigger
  creates one confirmation and one reminder; replayed enrollments are no-ops.
- Reminders become due 24 hours before the event, or immediately for registrations
  made within that window. Unknown times wait for the organizer to set a time.
  Changes to event dates reschedule pending reminders. A time change detected
  after claiming defers the reminder without consuming a retry attempt; unrelated
  event saves preserve backoff. Already accepted reminders
  are not sent again. Date-change notifications are outside this implementation.
- Deposit triggers journal actual verified/rejected transitions using the payment
  attempt's `deposited_at` value. Identical writes do not create another message;
  a newly uploaded slip can receive a new rejection notice.
- Each job is atomically claimed before transport. The dispatcher rereads the
  event, attendee and deposit, suppresses obsolete payment notices, and skips
  reminders for checked-in attendees. URLs point to authenticated ticket/deposit
  pages, with event time in UTC and an Add to calendar link when dates are known.
- Known rate/quota rejections retry with 5/10/20/40-minute backoff, at most five
  attempts. Known validation, sender and recipient failures require organizer
  retry after their cause has been fixed. Pre-send preparation failures also use
  bounded retries. Delivery history is paginated in groups of 50.
- **There is no exactly-once delivery guarantee across the database/provider
  boundary.** Cloudflare's documented binding has no idempotency key. Unknown
  transport errors and interrupted sends are marked `uncertain`; they are never
  automatically retried and the UI does not offer resend for them. Inspect the
  provider logs before any manual recovery. A crash after provider acceptance but
  before persisting the result therefore cannot cause an automatic duplicate.
- Accepted messages keep the provider ID for diagnosis. The outbox stores record
  references and error codes, not recipient addresses or rendered bodies. Listing
  resolves current attendee details behind the event organizer authorization gate.
  Attendee deletion, email erasure/change and event deletion remove enrollment and
  delivery records. Ordinary delivery history otherwise follows event retention.

## Age guard and send rate

The queue has never drained, so the first successful dispatch run meets a
backlog rather than a trickle (`.issues/128`). Two controls bound what that run
can do, both in `[vars]` and both applying at *send* time, not enqueue time — a
genuinely delayed message still goes out.

**`NOTIFICATIONS_STALENESS`** — what a run does with a message that has sat past
its kind's useful life.

| kind | still delivered up to |
|---|---|
| `reminder` | 2 days past `due_at` |
| `survey` | 3 days past `due_at` |
| `registration`, `deposit_confirmed`, `deposit_rejected`, `refunded` | 14 days past `due_at` |

The ages are per kind because one cutoff cannot fit both clocks: a registration
confirmation stays true until its event ends, which can be months out, while a
survey is wrong days after its event ended. They live in
`notifications::policy::max_age_secs` and are spliced into the SQL from there —
the Rust tests and `worker/tests/notifications/test_outbox.py` both read them
back out of that function, so there is no second copy to drift.

- `off` — no age check; every due row is claimable. Escape hatch only.
- `report` (**default**) — stale rows are withheld from the claim loop and
  logged per kind with the oldest `due_at`, but not modified. Withholding
  happens in `claim.sql`, so a stale row never spends one of the run's slots and
  the backlog does not drain past the guard while it is being watched.
- `cancel` — stale rows are retired with `status='cancelled'` and
  `error_code='STALE'`. Deliberately not `NO_LONGER_ELIGIBLE`: the message was
  eligible, the queue was simply too slow, and the two are worth telling apart.
  Only `pending` and `failed` rows are touched; an `accepted`, `sending` or
  `uncertain` row keeps its outcome.

Unset or unrecognised parses as `report`, so a typo can neither disable the
guard nor start deleting queued mail.

**`NOTIFICATIONS_MAX_PER_RUN`** — how many messages one run sends. Default 25,
the value the claim loop previously hardcoded; clamped to `1..=100`, with
anything unparseable falling back to 25 rather than stopping the queue. The cron
is daily, so this is also the daily ceiling — the backlog was never capable of
going out "all at once". A run that spends its whole budget logs a warning,
which is the only outward sign that the queue is behind.

Before a first enable, run with `NOTIFICATIONS_STALENESS = "report"` and read
the per-kind counts out of the logs. Move to `cancel` once those counts are what
you expect.

## Organizer endpoints

- `GET /api/events/{id}/notifications?before={cursor}` — newest 50 messages;
  `next_before` is the cursor for older results.
- `POST /api/events/{id}/notifications/retry` with `{ "notification_id": 123 }` —
  requeue a known `failed` message. Requires Organizer or SuperAdmin for that event;
  rejects pending, sending, accepted, uncertain and cancelled messages.

## Attendee inbox endpoints

- `GET /api/my-notifications?before={cursor}` returns due notifications and the
  unread count, newest first in pages of 50.
- `POST /api/my-notifications/{id}/read` marks one owned notification as read.
- `POST /api/my-notifications/read-all` marks all due owned notifications as read.

All three require a JWT with `email_verified=true` and scope every D1 query to the
attendee row matching that email. Read state never changes email delivery state.

## Verification

The UI is covered by `e2e/notifications.spec.ts`. Against a locally served current
frontend, run `BASE_URL=http://127.0.0.1:3001 npm run test:e2e -- notifications.spec.ts`
from `worker/`. The tests intercept API requests and block external network calls;
they do not require a real worker, identity provider, or email service. They cover
retry, pagination, stale responses on close/reopen, and mobile table sizing.


```sh
python3 -m unittest discover -s worker/tests/notifications -v
cargo test -p event-checkin-worker
cargo check -p event-checkin-worker --target wasm32-unknown-unknown
cargo check --manifest-path frontend-leptos/Cargo.toml --target wasm32-unknown-unknown
```

The CI workflow runs the Python SQL suite alongside the workspace Rust tests.
SQLite tests execute all production migrations and the exact dispatcher SQL,
including concurrent claims, rollback, replay, event-scoped retries, date changes,
and erasure. Live Cloudflare binding delivery remains an activation check.
