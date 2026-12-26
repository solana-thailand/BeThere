//! Guards that `scripts/mutation_check.py` found untested (plan 053): removing
//! any one of them left the whole suite green. Each instruction gets one
//! fixture that succeeds as-is (the `*_baseline_ok` test proves it), and each
//! guard test changes exactly one input and pins the error it must produce.

use super::*;

const WRONG_MINT: Pubkey = Pubkey::new_from_array([20; 32]);
const WRONG_VAULT: Pubkey = Pubkey::new_from_array([21; 32]);

type Raw = Result<(), quasar_svm::InstructionError>;

fn raw(result: &quasar_svm::ExecutionResult) -> Raw {
    result.raw_result.clone().map(|_| ())
}

// ---------------------------------------------------------------------------
// claim_forfeited: a no-show deposit after refund_deadline
// ---------------------------------------------------------------------------

fn claim_forfeited(mint: Pubkey, vault: Pubkey, amount: u64) -> Raw {
    let mut svm = setup();
    svm.warp_to_timestamp(REFUND_DEADLINE + 1);
    let (escrow, escrow_bump) = find_event_escrow(&ORGANIZER, EVENT_ID);
    let (deposit, deposit_bump) = find_attendee_deposit(&escrow, &ATTENDEE);
    let ix = with_writable(
        with_signers(
            ClaimForfeitedInstruction {
                organizer: ORGANIZER,
                event_escrow: escrow,
                attendee_deposit: deposit,
                organizer_ta: ORGANIZER_TA,
                deposit_mint: mint,
                vault,
                rent: RENT,
                token_program: quasar_svm::SPL_TOKEN_PROGRAM_ID,
                system_program: quasar_svm::system_program::ID,
                _event_id: EVENT_ID,
            }
            .into(),
            &[0],
        ),
        &[3],
    );
    let result = svm.process_instruction(
        &ix,
        &[
            signer(ORGANIZER),
            event_escrow_account(
                escrow,
                ORGANIZER,
                EVENT_ID,
                USDC_MINT,
                VAULT,
                DEPOSIT_AMOUNT,
                EVENT_END,
                REFUND_DEADLINE,
                amount,
                0,
                0,
                true,
                escrow_bump,
            ),
            attendee_deposit_account(
                deposit,
                ATTENDEE,
                escrow,
                amount,
                1_699_000_000,
                false,
                false,
                deposit_bump,
            ),
            token_account(ORGANIZER_TA, mint, ORGANIZER, 0),
            mint_account(mint),
            token_account(vault, mint, escrow, amount),
        ],
    );
    raw(&result)
}

#[test]
fn claim_forfeited_baseline_ok() {
    assert_eq!(claim_forfeited(USDC_MINT, VAULT, DEPOSIT_AMOUNT), Ok(()));
}

#[test]
fn claim_forfeited_wrong_mint() {
    let r = claim_forfeited(WRONG_MINT, VAULT, DEPOSIT_AMOUNT);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(11),
        "claim_forfeited_wrong_mint",
    );
}

#[test]
fn claim_forfeited_wrong_vault() {
    let r = claim_forfeited(USDC_MINT, WRONG_VAULT, DEPOSIT_AMOUNT);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(10),
        "claim_forfeited_wrong_vault",
    );
}

#[test]
fn claim_forfeited_zero_amount() {
    let r = claim_forfeited(USDC_MINT, VAULT, 0);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(6),
        "claim_forfeited_zero_amount",
    );
}

// ---------------------------------------------------------------------------
// close_event: inactive, settled, empty vault
// ---------------------------------------------------------------------------

fn close_event(vault: Pubkey, total_refunded: u64) -> Raw {
    let mut svm = setup();
    let (escrow, escrow_bump) = find_event_escrow(&ORGANIZER, EVENT_ID);
    let ix = with_signers(
        CloseEventInstruction {
            organizer: ORGANIZER,
            event_escrow: escrow,
            vault,
            token_program: quasar_svm::SPL_TOKEN_PROGRAM_ID,
            _event_id: EVENT_ID,
        }
        .into(),
        &[0],
    );
    let result = svm.process_instruction(
        &ix,
        &[
            signer(ORGANIZER),
            event_escrow_account(
                escrow,
                ORGANIZER,
                EVENT_ID,
                USDC_MINT,
                VAULT,
                DEPOSIT_AMOUNT,
                EVENT_END,
                REFUND_DEADLINE,
                DEPOSIT_AMOUNT,
                total_refunded,
                0,
                false,
                escrow_bump,
            ),
            token_account(vault, USDC_MINT, escrow, 0),
        ],
    );
    raw(&result)
}

#[test]
fn close_event_baseline_ok() {
    assert_eq!(close_event(VAULT, DEPOSIT_AMOUNT), Ok(()));
}

#[test]
fn close_event_wrong_vault() {
    let r = close_event(WRONG_VAULT, DEPOSIT_AMOUNT);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(10),
        "close_event_wrong_vault",
    );
}

#[test]
fn close_event_unsettled_accounting() {
    // Vault is empty but the books say one deposit is still owed.
    let r = close_event(VAULT, 0);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(15),
        "close_event_unsettled_accounting",
    );
}

// ---------------------------------------------------------------------------
// create_event
// ---------------------------------------------------------------------------

fn create_event(deposit_amount: u64, now: i64) -> Raw {
    let mut svm = setup();
    svm.warp_to_timestamp(now);
    let (escrow, _) = find_event_escrow(&ORGANIZER, EVENT_ID);
    let ix = with_writable(
        with_signers(
            CreateEventInstruction {
                organizer: ORGANIZER,
                event_escrow: escrow,
                deposit_mint: USDC_MINT,
                vault: VAULT,
                rent: RENT,
                token_program: quasar_svm::SPL_TOKEN_PROGRAM_ID,
                system_program: quasar_svm::system_program::ID,
                event_id: EVENT_ID,
                deposit_amount,
                event_end: EVENT_END,
                refund_deadline: REFUND_DEADLINE,
            }
            .into(),
            &[0],
        ),
        &[3],
    );
    let result = svm.process_instruction(
        &ix,
        &[
            signer(ORGANIZER),
            empty(escrow),
            mint_account(USDC_MINT),
            token_account(VAULT, USDC_MINT, escrow, 0),
        ],
    );
    raw(&result)
}

#[test]
fn create_event_baseline_ok() {
    assert_eq!(create_event(DEPOSIT_AMOUNT, EVENT_END - 60), Ok(()));
}

#[test]
fn create_event_zero_deposit() {
    let r = create_event(0, EVENT_END - 60);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(12),
        "create_event_zero_deposit",
    );
}

#[test]
fn create_event_end_in_past() {
    let r = create_event(DEPOSIT_AMOUNT, EVENT_END);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(13),
        "create_event_end_in_past",
    );
}

// ---------------------------------------------------------------------------
// refund (+ close_deposit, as the program requires)
// ---------------------------------------------------------------------------

fn refund(mint: Pubkey, vault: Pubkey) -> Raw {
    let mut svm = setup();
    svm.warp_to_timestamp(EVENT_END + 1);
    let system_program = quasar_svm::system_program::ID;
    let (escrow, escrow_bump) = find_event_escrow(&ORGANIZER, EVENT_ID);
    let (deposit, deposit_bump) = find_attendee_deposit(&escrow, &ATTENDEE);
    let refund_ix = with_writable(
        with_signers(
            RefundInstruction {
                attendee: ATTENDEE,
                event_escrow: escrow,
                deposit_mint: mint,
                attendee_deposit: deposit,
                attendee_ta: ATTENDEE_TA,
                vault,
                instruction_sysvar: INSTRUCTIONS_SYSVAR,
                rent: RENT,
                token_program: quasar_svm::SPL_TOKEN_PROGRAM_ID,
                system_program,
                _event_id: EVENT_ID,
            }
            .into(),
            &[0],
        ),
        &[4],
    );
    let close_ix = with_signers(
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
        &[refund_ix, close_ix],
        &[
            signer(ATTENDEE),
            event_escrow_account(
                escrow,
                ORGANIZER,
                EVENT_ID,
                USDC_MINT,
                VAULT,
                DEPOSIT_AMOUNT,
                EVENT_END,
                REFUND_DEADLINE,
                DEPOSIT_AMOUNT,
                0,
                0,
                true,
                escrow_bump,
            ),
            mint_account(mint),
            attendee_deposit_account(
                deposit,
                ATTENDEE,
                escrow,
                DEPOSIT_AMOUNT,
                1_699_000_000,
                true,
                false,
                deposit_bump,
            ),
            token_account(ATTENDEE_TA, mint, ATTENDEE, 0),
            token_account(vault, mint, escrow, DEPOSIT_AMOUNT),
        ],
    );
    raw(&result)
}

#[test]
fn refund_baseline_ok() {
    assert_eq!(refund(USDC_MINT, VAULT), Ok(()));
}

#[test]
fn refund_wrong_mint() {
    let r = refund(WRONG_MINT, VAULT);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(11),
        "refund_wrong_mint",
    );
}

#[test]
fn refund_wrong_vault() {
    let r = refund(USDC_MINT, WRONG_VAULT);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(10),
        "refund_wrong_vault",
    );
}

// ---------------------------------------------------------------------------
// rollover_deposit: checked-in source deposit moves to an active target
// ---------------------------------------------------------------------------

fn rollover(source_vault: Pubkey, target_vault: Pubkey, mint: Pubkey) -> Raw {
    let mut svm = setup();
    let (source_escrow, source_bump) = find_event_escrow(&ORGANIZER, EVENT_ID);
    let (source_deposit, source_deposit_bump) = find_attendee_deposit(&source_escrow, &ATTENDEE);
    let (target_escrow, target_bump) = find_event_escrow(&ORGANIZER, TARGET_EVENT_ID);
    let (target_deposit, _) = find_attendee_deposit(&target_escrow, &ATTENDEE);
    let ix = with_writable(
        with_signers(
            RolloverDepositInstruction {
                attendee: ATTENDEE,
                source_escrow,
                source_deposit,
                source_vault,
                target_escrow,
                target_deposit,
                target_vault,
                deposit_mint: mint,
                rent: RENT,
                token_program: quasar_svm::SPL_TOKEN_PROGRAM_ID,
                system_program: quasar_svm::system_program::ID,
                _source_event_id: EVENT_ID,
                _target_event_id: TARGET_EVENT_ID,
            }
            .into(),
            &[0],
        ),
        &[5],
    );
    let mut accounts = vec![
        signer(ATTENDEE),
        event_escrow_account(
            source_escrow,
            ORGANIZER,
            EVENT_ID,
            USDC_MINT,
            VAULT,
            DEPOSIT_AMOUNT,
            EVENT_END,
            REFUND_DEADLINE,
            DEPOSIT_AMOUNT,
            0,
            0,
            false,
            source_bump,
        ),
        attendee_deposit_account(
            source_deposit,
            ATTENDEE,
            source_escrow,
            DEPOSIT_AMOUNT,
            1_699_000_000,
            true,
            false,
            source_deposit_bump,
        ),
        token_account(source_vault, mint, source_escrow, DEPOSIT_AMOUNT),
        event_escrow_account(
            target_escrow,
            ORGANIZER,
            TARGET_EVENT_ID,
            USDC_MINT,
            TARGET_VAULT,
            DEPOSIT_AMOUNT,
            EVENT_END + 86_400 * 30,
            REFUND_DEADLINE + 86_400 * 30,
            0,
            0,
            0,
            true,
            target_bump,
        ),
        empty(target_deposit),
        token_account(target_vault, mint, target_escrow, 0),
        mint_account(mint),
    ];
    if mint != USDC_MINT {
        accounts.push(mint_account(USDC_MINT));
    }
    raw(&svm.process_instruction(&ix, &accounts))
}

#[test]
fn rollover_baseline_ok() {
    assert_eq!(rollover(VAULT, TARGET_VAULT, USDC_MINT), Ok(()));
}

#[test]
fn rollover_wrong_source_vault() {
    let r = rollover(WRONG_VAULT, TARGET_VAULT, USDC_MINT);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(10),
        "rollover_wrong_source_vault",
    );
}

#[test]
fn rollover_wrong_target_vault() {
    let r = rollover(VAULT, WRONG_VAULT, USDC_MINT);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(10),
        "rollover_wrong_target_vault",
    );
}

#[test]
fn rollover_wrong_mint() {
    let r = rollover(VAULT, TARGET_VAULT, WRONG_MINT);
    expect_ix_err(
        &r,
        quasar_svm::InstructionError::Custom(11),
        "rollover_wrong_mint",
    );
}
