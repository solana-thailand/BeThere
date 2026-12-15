# 200: Mail at the key steps: a refund notice, and opening mail to everyone

**Status:** in progress. The refund notice is built on
`feature/refund-notification` (not merged, not deployed). Opening mail to
everyone waits on the backlog numbers below and an owner go.
**Found:** 2026-12-15, session `event-checkin-60`. Owner priority that day:
mail at the important steps (registration done, refund done) ahead of
multi-seat booking.

## Where mail stands (checked 2026-12-15 on `origin/main` and `origin/develop`)

- Prod sends real mail since 2026-12-06 (pull 334): `NOTIFICATIONS_ENABLED =
  "1"`, Gmail transport, 20 per hourly run.
- **Only to the project inbox:** `NOTIFICATIONS_ONLY_TO =
  "bethere.sol@gmail.com"`. Everyone else's row is *held*: re-checked hourly,
  no attempt spent, sent once the list is cleared.
- Kinds on: registration, reminder, deposit_confirmed, deposit_rejected.
  "Registration done" is already covered: an in-person seat on a deposit event
  gets "Your seat is confirmed" when the slip is approved; everyone else gets
  "Your registration is saved" (`docs/notifications.md`).
- Only new self-registrations with a verified Google email are enrolled.
  Wallet sessions, imports, walk-ins and older registrations get no mail.
- A local branch `feature/notifications-via-gmail` looked unmerged; it is the
  same change as pull 334 (identical file list), squash-merged on 6 Dec.

## Built: the refund notice (`refunded`)

- Migration `0072_notification_refunded.sql` rebuilds `notification_outbox`
  with `refunded` in the kind CHECK. Every trigger and the inbox view are
  recreated from a dump of the 0001..0071 schema; a before/after dump differs
  only in the CHECK and the new trigger.
- Trigger `notification_refunded` fires when `attendees.deposit_status`
  becomes `refunded`. Only the THB refund handlers write that (single, batch,
  manual, via `db::attendees::mark_refund`); the sheet upsert ranks
  `refunded` below every known status, so a sync cannot fire it. UPDATE only,
  so a restore or backfill INSERT queues nothing. One row per attendee per
  event.
- New delivery window `Anytime`: refunds land after the event or on a
  cancelled one, so `cancel.sql` exempts the kind from both its approved-
  attendee and its timing checks (test `cancel_sql_exempts_every_anytime_kind`).
- `prepare` re-checks that the attendee is still `refunded` before sending.
  It does not compare `refund_marked_at`: re-marking the same refund (to attach
  the proof) does not re-fire the trigger, so a mismatch would cancel the only
  notice.
- Mail: "Your deposit has been refunded — {event}", English and Thai, ticket
  link, no When/Where/calendar. In-app inbox: "Deposit refunded".
- `refunded` added to `NOTIFICATIONS_KINDS` in prod and staging. While
  `ONLY_TO` is set it only reaches the project inbox.
- Tests: `worker/tests/notification_refunded_migration.rs` runs the whole
  migration chain in SQLite (rows kept through the rebuild; one notice per
  refund; walk-ins, re-marks and restored rows queue nothing; `cancel.sql`
  keeps refund notices and still retires pre-event mail on a finished event).

**Not covered yet:**
- USDC escrow refunds: the attendee signs them on chain and nothing is written
  to D1, so there is no row to trigger on.
- Credit payouts (`credit_ledger` reason `refund`): they belong to a person,
  not an event and attendee, which the outbox is keyed by.

## Built: one house style for every mail (owner, 2026-12-15: "styled to a standard first")

Before this, the Gmail path sent plain text only; the HTML each kind built was
dropped. Now every kind renders through `mail::layout` and goes out as
`multipart/alternative` (details in `docs/notifications.md`). Checked by eye:
desktop (680 px) and mobile (375 px, in an iframe) screenshots of every kind
from headless Chrome; tests pin that the text part carries every HTML link and
that the multipart message decodes back to both bodies.

## Before clearing `NOTIFICATIONS_ONLY_TO`: the held backlog

**Read on prod, 2026-12-15 (owner go to run them):** 3 `deposit_confirmed`
and 4 `reminder` rows held, all for the 19 Dec lunch (reminders due 18 Dec
04:30 UTC); 181 `survey` rows from September, older than the survey's 3-day
limit and so withheld by the age guard; one mail ever accepted (the 6 Dec
test). Clearing the list would send 3 mails at once. Only 3–4 of the lunch's
attendees are enrolled, because enrollment needs a verified Google
self-registration.

Clearing the list releases every held row that is still within its age limit
(`NOTIFICATIONS_STALENESS = "report"` keeps older ones back: reminder 2 days,
survey 3, the rest 14). Read-only queries for the owner (remote D1 reads are
blocked in the agent's mode):

```sql
-- 1. What is queued, by kind and state
SELECT kind, status, COUNT(*) AS n,
       datetime(MIN(due_at),'unixepoch') AS oldest,
       datetime(MAX(due_at),'unixepoch') AS newest
FROM notification_outbox
WHERE status IN ('pending','failed','uncertain')
GROUP BY kind, status ORDER BY kind, status;

-- 2. What would go out once the list is cleared, per event
SELECT e.slug, n.kind, COUNT(*) AS n
FROM notification_outbox n JOIN events e ON e.id = n.event_id
WHERE n.status = 'pending' AND n.due_at <= unixepoch()
  AND n.due_at > unixepoch() - CASE n.kind
        WHEN 'reminder' THEN 172800 WHEN 'survey' THEN 259200 ELSE 1209600 END
GROUP BY e.slug, n.kind ORDER BY n DESC;
```

The 19 Dec lunch is in that window: its attendees' "Your seat is confirmed"
mails are held now, and its reminders fall due on 18 Dec. Clearing the list
before then sends them; after, the seat mails still go (14 days) and the
reminders do not.

## Steps left

1. Owner: run the two queries; decide whether the lunch's held mail should go.
2. Merge `feature/refund-notification` (CI), apply 0072 on staging, then prod
   (backup first; `deploy.sh` does not apply migrations).
3. Mark one THB refund on staging with `NOTIFICATIONS_ENABLED = "1"` for the
   project inbox only and read the mail.
4. Owner go: clear `NOTIFICATIONS_ONLY_TO` in prod; watch the hourly sends and
   the Gmail quota for a day.
