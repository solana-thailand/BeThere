# 198 — Adding an email to the deposit-waiver list does not reach someone already registered

**Status:** open. No code change before Cinema Prompt (12 Dec 2026, deploy
freeze); the door workaround is below.
**Found:** 2026-12-11, owner report on Cinema Prompt. A person registered for
an in-person event with a THB deposit, did not pay, and sat on the PromptPay QR
page. The organizer then added their email to "Deposit-waived emails"
(`EventConfig::comp_emails`) and saved. After a refresh the person still saw
the payment page.
**Severity:** medium. Nobody loses money; the organizer cannot complete a
waiver they meant to give, and the attendee has no ticket QR.

## Why (read in prod code `ec8a0781`, 2026-12-11)

- The waiver for an existing registrant runs only in `POST /api/register`,
  on the duplicate-return path: `worker/src/handlers/register/signup.rs:304-313`
  writes a comp status when the email is on the list and no deposit status
  exists ("Repair on re-entry").
- A signed-in person who already registered never reaches that path. The event
  page calls `GET /api/my-registration/{slug}` and shows "continue to deposit"
  (`frontend-leptos/src/pages/public_event/page.rs:212-250`,
  `registered_state.rs`). `my_registration.rs` and the deposit page do not apply
  the waiver.
- The organizer's comp action, `POST /api/deposit/thb/comp`
  (`worker/src/handlers/deposit/thb/handlers/comp.rs:62-71`), returns 404 for
  someone with no slip: "an attendee who never submitted one is comped at
  signup".
- "Record Slip" (`/deposit/thb/admin-upload`) needs a slip image and refund bank
  details, so using it here means inventing payment evidence. Not acceptable.

So for an already-registered, unpaid attendee, no path in the product applies
a waiver added after their registration.

## Workaround for 12 Dec (no deploy)

1. Tell the person they do not need to pay; ignore the QR page and give their
   name at the door.
2. Door staff find them in the staff list and check them in by hand. In-person
   check-in requires only approval, not a deposit
   (`domain/src/models/attendee/core.rs:108-121`). Before the event, confirm in
   Admin that the person is **Approved**; approve them first if not.
3. If a ticket QR is truly needed: delete the registration in Admin and have
   them register again with the same email. Signup then applies the waiver and
   issues a ticket. Costs a new ticket code; use only if check-in by name does
   not work.

## Fix (after the event)

1. Apply the same repair on the read paths: when `my-registration` (and the
   deposit page's status read) finds no deposit status for an in-person
   attendee whose email is on `comp_emails`, write the comp status, as
   `signup.rs:304-313` does, so a refresh is enough.
2. Let the organizer's comp action handle "no slip": write a comp deposit
   status without inventing a `thb_deposits` row, so an organizer can waive one
   person from Admin.
3. Tests: an attendee registered before their email joins `comp_emails` gets a
   ticket after one refresh; the admin comp of a no-slip attendee succeeds and
   puts nothing in the refund queue; an attendee NOT on the list still sees the
   deposit page (the waiver must not leak).

## Related: the staff/comp waiver trusts a typed email (found 2026-12-11)

`signup.rs:196-209` decides `staff_waived` from `email`, which for a wallet
session is the email typed in the request body, not a proven one. Anyone who
knows an address on the comp list, the staff list or the super-admin list can
type it and skip the deposit. The regular rule right below already requires a
proven email ("a typed email must not ride someone else's record"). Fix with
the rest of this issue: apply the same proven-email gate to `staff_waived`,
and add a test that a wallet session typing a comp-listed email still gets a
deposit. Low risk for 12 Dec: the lists are not public.
