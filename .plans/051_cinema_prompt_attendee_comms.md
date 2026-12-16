# 051: Attendee comms before Cinema Prompt (12 Dec 2026)

Status: **in progress.** Release 9 **deployed to prod 2026-12-06** (main
31a96c7f, version 5740a6f2; previous e2295eb1). Migration 0070 applied after
backup `backup-prod-20261206-1205.sql`; wasm 30×200, health stamp matches,
write smoke green. Email is on in prod but limited to bethere.sol@gmail.com;
the first real mail waits on the owner registering for the public test event
`bethere-email-test-1206` (delete it after). Release 10 is PR 337, not merged.

## Why

Cinema Prompt: AI Filmmaking Meetup, Sat 12 Dec 2026 13:00–16:00, FabCafe
Bangkok (TCDC, Back Lobby entrance), 100 in-person seats, ฿300 deposit by
PromptPay slip, real names for the venue's guest list.

Before this plan an attendee whose slip was rejected was told nothing about
why, and no email was ever sent: the notification queue had only a paid
transport (Cloudflare Email Sending) and no cron drained it. The owner's
rule for mail (2026-12-06): one mail with the details per person, nothing
repeated, and only what the attendee needs to know.

## Release 9 (owner go 2026-12-06)

| PR | What |
|---|---|
| 332 | The organizer picks a reason when rejecting a slip (fixed list, never free text: the status endpoint is public). The attendee's deposit page shows a sentence in EN/TH. Migration 0070 `deposit_statuses.reject_reason`. |
| 333 | Confirm Reject was pushed out of the slip card on a phone; the button row now wraps. |
| 334 | Notifications through Gmail (`NOTIFICATION_TRANSPORT = "gmail"`, the announcer's account and `gmail.send` token), drained by the hourly cron. One details mail per person; Bangkok time in EN/TH; the reject reason in the mail. Switches `NOTIFICATIONS_KINDS` and `NOTIFICATIONS_ONLY_TO`. |
| 336 | The reject reason sat beside the notice on a phone; it now has its own line. |

Mail a person gets (`docs/notifications.md`):

| Seat | Mails |
|---|---|
| In person, deposit event | "Your seat is confirmed" (details, ticket, calendar link) when the slip is approved; "needs attention" with the reason only if rejected; the reminder the day before. |
| Online, or no deposit | "Your registration is saved"; the reminder. |

Checks done: CI green on every PR; staging smoke green; on staging at 390 px
the reject flow saved `wrong_amount` and the attendee page showed the reason
in EN and TH. Not yet done: a real mail.

### Remaining steps

1. ~~Prod deploy~~ done 2026-12-06 (see Status).
2. **First real mail.** A public online test event with no deposit,
   `bethere-email-test-1206` (a private event admits only its organizers and
   staff, not a normal self-registration); the owner registers while signed in as bethere.sol@gmail.com; the
   "registration saved" mail should arrive by the next :17. Check its row in
   the organizer's Notifications panel (`accepted` + a Gmail message id).
   Delete the test event afterwards.
3. **Owner go to clear `NOTIFICATIONS_ONLY_TO`** (set it to `""`, redeploy).
   Held mail (for example Cinema Prompt's "seat confirmed") then goes out
   at the next :17. Until then every other recipient's row is held, not
   retired.
4. Watch the first day: outbox counts by status; anything `failed` with a
   quota code is retried from the Notifications panel.

### If Gmail fails or the quota runs out

- Volume: at most 20 a run × 23 runs = 460 a day, shared with the
  subscriber announcer; Cinema Prompt needs about 200.
- 403/429 are retried (5 tries with backoff), then `failed`; retry by hand.
- An ambiguous send is never replayed (it may have gone).
- The ticket page, deposit page and in-app inbox show the same status, so a
  lost mail loses a nudge, not information. The LINE group is the fallback
  for announcements.
- A second Gmail sender is possible later (another account and token); free
  third-party senders need our own domain to avoid spam folders.

## Release 10 (needs its own owner go)

- **Open the only payment method straight away.** With PromptPay alone the
  deposit page made people tap a single "Pay with PromptPay" card first, and
  "Change payment method" led back to it. Now `types::only_method` opens the
  one method at load; "Change payment method" is hidden when there is nothing
  to change to; with two methods the choice stays. Test
  `tests/deposit_only_method.rs` (3).
- Steps: PR → CI → staging (check the PromptPay screen opens at once, EN/TH,
  390 px) → release PR → owner go → prod (no migration).

## Owner, before 12 Dec

- Real-name switch for Cinema Prompt: **done** (2026-12-06).
- Send the attendee message (Thai + English, agreed 2026-12-06) in the LINE
  group; fill the Agenda and contact line first.
- Event page: description, Agenda, Back Lobby directions (currently empty).
- Door rehearsal 9–10 Dec: register a test person, scan at the door, check
  the venue names list. Download "Venue names" before the event; delete it
  after.

## After the event

- Split the wasm by page so a first load is faster (deferred until after
  12 Dec).
- Thai text for server errors; hide "+ Create Event" from per-event
  organizers.
- Post-event survey (turn on the `survey` kind with a form).
- UX research against real numbers from this event (no-shows, rejected
  slips, door problems); the deep-research run was stopped on 2026-12-06 and
  is better done with that data.
