# 055 — Post-event report mail to organizers

> **Status**: planned 2026-12-17. Build after the 19 Dec 2026 lunch; the owner
> agreed to the direction ("ทำตามแนะนำ"). No code yet.

## 1. Why

Idea borrowed from FoodBear (a Thai Grab growth agency): it sells a **monthly report**,
which gives a number for the problem and proves the result against a target.
BeThere's organizer pitch is "Know who will really come before you order food".
The proof of that pitch is a number the organizer gets without asking for it: how many
registered, how many came, and what the deposit changed.

Today that number exists but almost nobody sees it. Someone has to open
`/events/:id/summary`, which is staff-only.

## 2. What already exists (checked on develop `ac92f888`)

| Piece | Where | State |
|---|---|---|
| Frozen post-event summary | `worker/src/db/event_summaries.rs`, `handlers/events/summary.rs` (plan 008 phase 1) | Shipped. It freezes **only on read** (`GET …/summary` after `event_end_ms`) or by a manual `POST …/summary/freeze`. |
| Funnel numbers | `domain/src/models/event_summary.rs` `FunnelSnapshot` | registered, deposited, checked_in, no_show (in-person only), claimed, refunded, in-person denominator |
| Money numbers | `FinancialSnapshot` | USDC and THB deposited; THB refunded. **`usdc_refunded_total` is always 0** (not summed, plan 008 §v1). |
| Hourly cron | `worker/src/lib.rs` `#[event(scheduled)]`, `crons = ["17 * * * *"]` | Runs the subscriber announce, notification dispatch, sandbox reclaim, and the nightly cleanup |
| Mail sender | `worker/src/mail/{gmail,message,layout}.rs` | Gmail API from the project sender. Live in prod since 2026-10-10. |
| Organizers | `EventConfig.organizer_emails: Vec<String>` | Set per event |
| Attendee notifications | `worker/src/notifications/` | Attendee-facing only, gated by `NOTIFICATIONS_ENABLED`. **There is no organizer mail of any kind.** |

## 3. Scope

### Phase 1: freeze automatically
- In the hourly cron, find events that ended at least 2 h ago (`event_end_ms`) or are
  `Completed`, with no `event_summaries` row, then compute and persist the summary.
  `frozen_by = ''` already means "auto-freeze" in the model.
- Bound each run (for example 5 events) so the cron stays inside the CPU cap
  (memory `free-plan-cpu-cap-is-binding`).
- Freeze only. The snapshot is the same one the read path would make.

### Phase 2: the mail
- One mail per event to its `organizer_emails`, sent after the freeze.
  Idempotent: a new column `event_summaries.report_sent_ms` (migration), claimed with
  `UPDATE … WHERE report_sent_ms IS NULL RETURNING`, before the send.
- Content: **aggregates only**. No attendee names, emails, wallets or bank fields.
  - Registered / came (in person) / no-show rate
  - Deposits held (count, THB and USDC totals). "Every deposit goes back"; never
    wording that implies forfeiture (owner rule, memory `deposit-policy-decisions`).
  - The same numbers for this organizer's previous frozen event, if there is one,
    as "last time".
  - A link to `/events/:id/summary` for the details.
- USDC refunds are not summed (see §2), so the mail shows **counts** of returned
  deposits, not a USDC refunded total, until that follow-up exists.
- Gate: its own flag `ORGANIZER_REPORTS_ENABLED` (default `"0"`), separate from
  attendee `NOTIFICATIONS_ENABLED`. Organizer mail is operational, and turning one on
  must not turn on the other.
- Window: send only for events that ended in the last 7 days. The first deploy then
  mails the organizers of recent events once, not every past event. With the deploy
  soon after 19 Dec, the shabu lunch gets the first real report.

### Not in this plan (later, from the same idea list)
- A confirmed headcount mailed to the venue before the food order.
- A public "how many really came" score page for organizers. It is static, with no
  backend.
- A written pass/fail pilot offer for organizers. This is copy for the pitch, with no
  code.

## 4. Tests
- Python SQL tests (`worker/tests/security/`) against the real migrations: the "due to
  freeze" query, the "due to send" claim (a second claim returns no row), and the
  7-day window.
- Content test: the mail body contains no field from attendee rows (a guard like
  `log_guard`), and no wording that implies forfeiture.
- Cron-bound test: no more than N events per run.
- Staging: an event that ends soon (`BETHERE_DEMO_END_MIN`), with the project inbox as
  organizer and the flag set to `"1"` on staging only. Read the mail itself, not only
  the log.

## 5. Open questions for the owner
1. Language: English, Thai, or both in one mail? Other mails follow the event, but
   organizers here are mostly Thai.
2. Recipients: all `organizer_emails`, or only the first one?
3. "Last time": the organizer's previous event, or the previous event in the same
   series when there is one?

## 6. Rollout
Phase 1 and phase 2 can ship in one PR. Staging first with the flag on. Prod only with
an explicit owner go, and with the flag off until the owner turns it on.
