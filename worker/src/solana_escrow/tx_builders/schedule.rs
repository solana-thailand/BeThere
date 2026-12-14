//! Postpone and cancel (.issues/199): `reschedule_event` (9) and
//! `cancel_event` (10), plus reading the escrow's schedule back from chain.
//! Accounts for both: organizer (signer, writable), event_escrow (writable).

use event_checkin_domain::escrow_schedule::EscrowSchedule;
use event_checkin_domain::onchain::{EscrowIxData, EventIx};

use super::super::EscrowError;
use super::super::crypto::pubkey_to_base58;
use super::{EscrowCtx, acct_sw, acct_w, finalize_tx};

/// Build an unsigned `reschedule_event` transaction (base64) moving the
/// escrow's end and refund deadline (unix seconds).
pub async fn build_reschedule_event_transaction(
    rpc_url: &str,
    organizer_pubkey: &str,
    event_id: u64,
    new_event_end: i64,
    new_refund_deadline: i64,
) -> Result<String, EscrowError> {
    let ctx = EscrowCtx::resolve(organizer_pubkey, event_id).await?;
    let data = EscrowIxData::RescheduleEvent {
        event_id,
        new_event_end,
        new_refund_deadline,
    }
    .encode();
    finalize_tx(
        rpc_url,
        &ctx,
        vec![acct_sw(ctx.organizer), acct_w(ctx.event_escrow)],
        data,
        &[],
    )
    .await
}

/// Build an unsigned `cancel_event` transaction (base64): every deposit
/// becomes refundable at once and nothing can be forfeited.
pub async fn build_cancel_event_transaction(
    rpc_url: &str,
    organizer_pubkey: &str,
    event_id: u64,
) -> Result<String, EscrowError> {
    let ctx = EscrowCtx::resolve(organizer_pubkey, event_id).await?;
    finalize_tx(
        rpc_url,
        &ctx,
        vec![acct_sw(ctx.organizer), acct_w(ctx.event_escrow)],
        ctx.ix_data(EventIx::CancelEvent),
        &[],
    )
    .await
}

/// The event escrow's schedule as the chain has it now (confirmed).
pub async fn fetch_escrow_schedule(
    rpc_url: &str,
    organizer_pubkey: &str,
    event_id: u64,
) -> Result<EscrowSchedule, EscrowError> {
    let ctx = EscrowCtx::resolve(organizer_pubkey, event_id).await?;
    let escrow_b58 = pubkey_to_base58(&ctx.event_escrow);
    let Some((owner, data)) = super::super::wire::fetch_account_data(rpc_url, &escrow_b58).await?
    else {
        return Err(EscrowError::AccountNotFound(
            "escrow account does not exist on-chain".to_string(),
        ));
    };
    if owner != super::super::escrow_program_id() {
        return Err(EscrowError::AccountNotFound(format!(
            "escrow account is owned by {owner}, not the escrow program"
        )));
    }
    EscrowSchedule::decode(&data).map_err(|e| EscrowError::AccountNotFound(e.to_string()))
}
