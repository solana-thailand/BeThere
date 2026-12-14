//! `reschedule_event` (9) and `cancel_event` (10), .issues/199: event times
//! were fixed at `create_event`, so a postponed event could not check anyone
//! in on the new day and every deposit fell into the old no-show window.

use super::*;

/// `event_end` / `refund_deadline` offsets in EventEscrow data:
/// disc(1) version(1) organizer(32) event_id(8) mint(32) vault(32) amount(8).
const EVENT_END_AT: usize = 1 + 1 + 32 + 8 + 32 + 32 + 8;
const REFUND_DEADLINE_AT: usize = EVENT_END_AT + 8;
const IS_ACTIVE_AT: usize = REFUND_DEADLINE_AT + 8 + 8 + 8 + 8;
const WINDOW: i64 = REFUND_DEADLINE - EVENT_END;
/// Before EVENT_END: the svm clock is warped here for "the event has not ended".
const BEFORE_END: i64 = EVENT_END - 86_400;

fn read_i64(data: &[u8], at: usize) -> i64 {
    i64::from_le_bytes(data[at..at + 8].try_into().unwrap())
}

fn escrow_with(end: i64, deadline: i64, active: bool) -> (Pubkey, Account) {
    let (escrow, bump) = find_event_escrow(&ORGANIZER, EVENT_ID);
    let account = event_escrow_account(
        escrow,
        ORGANIZER,
        EVENT_ID,
        USDC_MINT,
        VAULT,
        DEPOSIT_AMOUNT,
        end,
        deadline,
        DEPOSIT_AMOUNT,
        0,
        0,
        active,
        bump,
    );
    (escrow, account)
}

fn reschedule_ix(organizer: Pubkey, escrow: Pubkey, end: i64, deadline: i64) -> Instruction {
    with_signers(
        RescheduleEventInstruction {
            organizer,
            event_escrow: escrow,
            _event_id: EVENT_ID,
            new_event_end: end,
            new_refund_deadline: deadline,
        }
        .into(),
        &[0],
    )
}

fn cancel_ix(organizer: Pubkey, escrow: Pubkey) -> Instruction {
    with_signers(
        CancelEventInstruction {
            organizer,
            event_escrow: escrow,
            _event_id: EVENT_ID,
        }
        .into(),
        &[0],
    )
}

fn reschedule_err(now: i64, end: i64, deadline: i64, code: u32, what: &str) {
    let mut svm = setup();
    svm.warp_to_timestamp(now);
    let (escrow, account) = escrow_with(EVENT_END, REFUND_DEADLINE, true);
    let result = svm.process_instruction(
        &reschedule_ix(ORGANIZER, escrow, end, deadline),
        &[signer(ORGANIZER), account],
    );
    expect_ix_err(
        &result.raw_result,
        quasar_svm::InstructionError::Custom(code),
        what,
    );
}

#[test]
fn reschedule_moves_both_times_later() {
    let mut svm = setup();
    svm.warp_to_timestamp(BEFORE_END);
    let (escrow, account) = escrow_with(EVENT_END, REFUND_DEADLINE, true);
    let new_end = EVENT_END + 7 * 86_400;
    let result = svm.process_instruction(
        &reschedule_ix(ORGANIZER, escrow, new_end, new_end + WINDOW),
        &[signer(ORGANIZER), account],
    );
    assert!(result.is_ok(), "reschedule failed: {:?}", result.raw_result);
    let data = &result.account(&escrow).unwrap().data;
    assert_eq!(read_i64(data, EVENT_END_AT), new_end);
    assert_eq!(read_i64(data, REFUND_DEADLINE_AT), new_end + WINDOW);
    assert_eq!(
        data[IS_ACTIVE_AT], 1,
        "a reschedule keeps the escrow active"
    );
}

#[test]
fn reschedule_may_move_earlier_and_lengthen_the_window() {
    let mut svm = setup();
    svm.warp_to_timestamp(BEFORE_END);
    let (escrow, account) = escrow_with(EVENT_END, REFUND_DEADLINE, true);
    let new_end = BEFORE_END + 3_600;
    let result = svm.process_instruction(
        &reschedule_ix(ORGANIZER, escrow, new_end, new_end + 2 * WINDOW),
        &[signer(ORGANIZER), account],
    );
    assert!(result.is_ok(), "reschedule failed: {:?}", result.raw_result);
}

#[test]
fn reschedule_is_refused_once_the_event_has_ended() {
    // Refunds may already be under way; EventEnded (16).
    reschedule_err(
        EVENT_END,
        EVENT_END + 86_400,
        EVENT_END + 86_400 + WINDOW,
        16,
        "reschedule at event_end",
    );
}

#[test]
fn reschedule_into_the_past_is_refused() {
    // EventEndInPast (13).
    reschedule_err(
        BEFORE_END,
        BEFORE_END,
        BEFORE_END + WINDOW,
        13,
        "new end == now",
    );
}

#[test]
fn reschedule_with_the_deadline_before_the_end_is_refused() {
    // RefundDeadlineNotPassed (3), as in create_event.
    let new_end = EVENT_END + 86_400;
    reschedule_err(BEFORE_END, new_end, new_end, 3, "deadline == end");
}

#[test]
fn reschedule_may_not_shorten_the_refund_window() {
    // RefundWindowShortened (23).
    let new_end = EVENT_END + 86_400;
    reschedule_err(BEFORE_END, new_end, new_end + WINDOW - 1, 23, "window - 1s");
}

#[test]
fn reschedule_by_someone_else_is_refused() {
    let mut svm = setup();
    svm.warp_to_timestamp(BEFORE_END);
    let (escrow, account) = escrow_with(EVENT_END, REFUND_DEADLINE, true);
    let new_end = EVENT_END + 86_400;
    let result = svm.process_instruction(
        &reschedule_ix(WRONG_ORGANIZER, escrow, new_end, new_end + WINDOW),
        &[signer(WRONG_ORGANIZER), account],
    );
    // 3002 = Quasar InvalidPda: the escrow PDA is seeded by the organizer.
    expect_ix_err(
        &result.raw_result,
        quasar_svm::InstructionError::Custom(3002),
        "reschedule by another wallet",
    );
}

#[test]
fn reschedule_of_an_inactive_escrow_is_refused() {
    let mut svm = setup();
    svm.warp_to_timestamp(BEFORE_END);
    let (escrow, account) = escrow_with(EVENT_END, REFUND_DEADLINE, false);
    let new_end = EVENT_END + 86_400;
    let result = svm.process_instruction(
        &reschedule_ix(ORGANIZER, escrow, new_end, new_end + WINDOW),
        &[signer(ORGANIZER), account],
    );
    // EventNotActive (7).
    expect_ix_err(
        &result.raw_result,
        quasar_svm::InstructionError::Custom(7),
        "reschedule inactive",
    );
}

#[test]
fn cancel_opens_refunds_now_with_no_deadline_and_stops_deposits() {
    let mut svm = setup();
    svm.warp_to_timestamp(BEFORE_END);
    let (escrow, account) = escrow_with(EVENT_END, REFUND_DEADLINE, true);
    let result =
        svm.process_instruction(&cancel_ix(ORGANIZER, escrow), &[signer(ORGANIZER), account]);
    assert!(result.is_ok(), "cancel failed: {:?}", result.raw_result);
    let data = &result.account(&escrow).unwrap().data;
    assert_eq!(read_i64(data, EVENT_END_AT), BEFORE_END, "end moves to now");
    assert_eq!(read_i64(data, REFUND_DEADLINE_AT), i64::MAX);
    assert_eq!(data[IS_ACTIVE_AT], 0, "no deposits after a cancel");
}

#[test]
fn cancel_after_the_event_keeps_the_end_and_reopens_no_show_refunds() {
    let mut svm = setup();
    svm.warp_to_timestamp(REFUND_DEADLINE + 1);
    let (escrow, account) = escrow_with(EVENT_END, REFUND_DEADLINE, false);
    let result =
        svm.process_instruction(&cancel_ix(ORGANIZER, escrow), &[signer(ORGANIZER), account]);
    assert!(result.is_ok(), "cancel failed: {:?}", result.raw_result);
    let data = &result.account(&escrow).unwrap().data;
    assert_eq!(
        read_i64(data, EVENT_END_AT),
        EVENT_END,
        "an earlier end is kept"
    );
    assert_eq!(read_i64(data, REFUND_DEADLINE_AT), i64::MAX);
}

#[test]
fn cancel_twice_is_refused() {
    let mut svm = setup();
    svm.warp_to_timestamp(BEFORE_END);
    let (escrow, account) = escrow_with(BEFORE_END, i64::MAX, false);
    let result =
        svm.process_instruction(&cancel_ix(ORGANIZER, escrow), &[signer(ORGANIZER), account]);
    // EventCancelled (24).
    expect_ix_err(
        &result.raw_result,
        quasar_svm::InstructionError::Custom(24),
        "second cancel",
    );
}

#[test]
fn cancel_by_someone_else_is_refused() {
    let mut svm = setup();
    let (escrow, account) = escrow_with(EVENT_END, REFUND_DEADLINE, true);
    let result = svm.process_instruction(
        &cancel_ix(WRONG_ORGANIZER, escrow),
        &[signer(WRONG_ORGANIZER), account],
    );
    expect_ix_err(
        &result.raw_result,
        quasar_svm::InstructionError::Custom(3002),
        "cancel by another wallet",
    );
}

/// After a cancel, a no-show refunds long past the old deadline and the
/// organizer can never claim the deposit.
#[test]
fn after_cancel_a_no_show_refunds_late_and_nothing_is_forfeited() {
    let mut svm = setup();
    svm.warp_to_timestamp(BEFORE_END);
    let token_program = quasar_svm::SPL_TOKEN_PROGRAM_ID;
    let system_program = quasar_svm::system_program::ID;
    let (escrow, account) = escrow_with(EVENT_END, REFUND_DEADLINE, true);
    let (deposit, deposit_bump) = find_attendee_deposit(&escrow, &ATTENDEE);
    let cancelled =
        svm.process_instruction(&cancel_ix(ORGANIZER, escrow), &[signer(ORGANIZER), account]);
    assert!(
        cancelled.is_ok(),
        "cancel failed: {:?}",
        cancelled.raw_result
    );
    let escrow_after = cancelled.account(&escrow).unwrap().clone();
    let no_show = || {
        attendee_deposit_account(
            deposit,
            ATTENDEE,
            escrow,
            DEPOSIT_AMOUNT,
            1_699_000_000,
            false,
            false,
            deposit_bump,
        )
    };

    // A year past the old deadline: the forfeit path stays shut.
    svm.warp_to_timestamp(REFUND_DEADLINE + 365 * 86_400);
    let claim = with_writable(
        with_signers(
            ClaimForfeitedInstruction {
                organizer: ORGANIZER,
                event_escrow: escrow,
                attendee_deposit: deposit,
                organizer_ta: ORGANIZER_TA,
                deposit_mint: USDC_MINT,
                vault: VAULT,
                rent: RENT,
                token_program,
                system_program,
                _event_id: EVENT_ID,
            }
            .into(),
            &[0],
        ),
        &[3],
    );
    let result = svm.process_instruction(
        &claim,
        &[
            signer(ORGANIZER),
            escrow_after.clone(),
            no_show(),
            token_account(ORGANIZER_TA, USDC_MINT, ORGANIZER, 0),
            mint_account(USDC_MINT),
            token_account(VAULT, USDC_MINT, escrow, DEPOSIT_AMOUNT),
        ],
    );
    // RefundDeadlineNotPassed (3): the deadline is i64::MAX.
    expect_ix_err(
        &result.raw_result,
        quasar_svm::InstructionError::Custom(3),
        "claim_forfeited after cancel",
    );

    let refund = with_writable(
        with_signers(
            RefundInstruction {
                attendee: ATTENDEE,
                event_escrow: escrow,
                deposit_mint: USDC_MINT,
                attendee_deposit: deposit,
                attendee_ta: ATTENDEE_TA,
                vault: VAULT,
                instruction_sysvar: INSTRUCTIONS_SYSVAR,
                rent: RENT,
                token_program,
                system_program,
                _event_id: EVENT_ID,
            }
            .into(),
            &[0],
        ),
        &[4],
    );
    let close = with_signers(
        CloseDepositInstruction {
            signer: ATTENDEE,
            event_escrow: escrow,
            attendee_deposit: deposit,
            system_program,
            _event_id: EVENT_ID,
        }
        .into(),
        &[0],
    );
    let result = svm.process_instruction_chain(
        &[refund, close],
        &[
            signer(ATTENDEE),
            escrow_after,
            mint_account(USDC_MINT),
            no_show(),
            token_account(ATTENDEE_TA, USDC_MINT, ATTENDEE, 0),
            token_account(VAULT, USDC_MINT, escrow, DEPOSIT_AMOUNT),
        ],
    );
    assert!(
        result.is_ok(),
        "no-show refund after cancel failed: {:?}",
        result.raw_result
    );
}
