//! Whether a verified USDC deposit was already refunded on chain.
//!
//! The attendee signs the escrow refund straight from their wallet, and
//! nothing reports it back to the Worker. Before this, the ticket and the
//! deposit page kept offering "Claim Refund" after the money was back, and a
//! second press failed against the closed account (.issues/199, staging
//! rehearsal 2026-12-14).
//!
//! The chain is the record. A refund closes the `AttendeeDeposit` PDA in the
//! same transaction (SEC-010 pairs `refund` with `close_deposit`). A closed
//! PDA alone is not proof, though: `close_deposit` also garbage-collects after
//! the event escrow closes. So a refund is only reported when a transaction on
//! the PDA paid at least the deposit amount into a token account owned by the
//! attendee's own wallet. A found refund is cached in KV for good: a closed
//! account never reopens.
//!
//! Cost on a read path: one `getAccountInfo` per view once the event is over,
//! while the PDA is still open. The signature scan runs only after the PDA is
//! gone (or flags `refunded`), and stops at the first match.

use event_checkin_domain::models::deposit::{DepositMethod, DepositStatus};
use event_checkin_domain::models::event::EventConfig;

use crate::state::AppState;

/// How many of the PDA's newest successful transactions are read when looking
/// for the refund. The refund closes the PDA, so it is the newest one; the
/// slack covers a late `close_deposit` sent on its own.
const REFUND_SCAN_LIMIT: usize = 3;

/// A refund found on chain: its signature and, when the RPC gave a block time,
/// when it landed (RFC 3339).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct UsdcRefund {
    pub signature: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

fn cache_key(event_id: &str, attendee_id: &str) -> String {
    format!("usdc_refund:{event_id}:{attendee_id}")
}

/// Did `tx` (a `getTransaction` `result`, `jsonParsed`) succeed and pay at
/// least `amount` base units into a token account owned by `wallet`, out of a
/// token account it does not own? Pure.
pub(crate) fn refund_paid_to_wallet(tx: &serde_json::Value, wallet: &str, amount: u64) -> bool {
    let Some(meta) = tx.get("meta") else {
        return false;
    };
    if meta.get("err").is_some_and(|e| !e.is_null()) {
        return false;
    }
    let balances = |field: &str| -> Vec<(u64, String, u64)> {
        meta.get(field)
            .and_then(|b| b.as_array())
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| {
                        let index = row.get("accountIndex")?.as_u64()?;
                        let owner = row.get("owner")?.as_str()?.to_string();
                        let raw = row
                            .get("uiTokenAmount")?
                            .get("amount")?
                            .as_str()?
                            .parse::<u64>()
                            .ok()?;
                        Some((index, owner, raw))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let pre = balances("preTokenBalances");
    let post = balances("postTokenBalances");
    let before = |index: u64| {
        pre.iter()
            .find(|(i, _, _)| *i == index)
            .map_or(0, |(_, _, raw)| *raw)
    };
    let gained = post
        .iter()
        .any(|(i, owner, raw)| owner == wallet && raw.saturating_sub(before(*i)) >= amount);
    let paid_out = pre.iter().any(|(i, owner, raw)| {
        let after = post
            .iter()
            .find(|(j, _, _)| j == i)
            .map_or(0, |(_, _, r)| *r);
        owner != wallet && raw.saturating_sub(after) >= amount
    });
    amount > 0 && gained && paid_out
}

/// The successful signatures in a `getSignaturesForAddress` `result`, newest
/// first, with their block time when given. Pure.
pub(crate) fn successful_signatures(result: &serde_json::Value) -> Vec<(String, Option<i64>)> {
    result
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter(|row| row.get("err").is_none_or(|e| e.is_null()))
                .filter_map(|row| {
                    let signature = row.get("signature")?.as_str()?.to_string();
                    Some((signature, row.get("blockTime").and_then(|t| t.as_i64())))
                })
                .collect()
        })
        .unwrap_or_default()
}

async fn rpc_call(
    rpc_url: &str,
    method: &str,
    params: serde_json::Value,
) -> Option<serde_json::Value> {
    let request = crate::solana_escrow::json_rpc::post_request(
        rpc_url,
        "bethere-refund-seen",
        method,
        params,
    )
    .ok()?;
    let mut response = worker::Fetch::Request(request).send().await.ok()?;
    let text = response.text().await.ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    match crate::solana_escrow::json_rpc::rpc_result(&json) {
        Ok(result) => Some(result.clone()),
        Err(error) => {
            tracing::warn!(method, error = %error, "refund lookup RPC failed");
            None
        }
    }
}

/// The on-chain refund of this attendee's USDC deposit, if there is one.
///
/// `None` for anything that is not a verified USDC deposit with a known
/// wallet, before the event ends, while the PDA is open and unrefunded, and on
/// any RPC failure (the ticket then keeps offering the refund, as before).
pub(crate) async fn find_usdc_refund(
    state: &AppState,
    event: &EventConfig,
    status: &DepositStatus,
    now_ms: i64,
) -> Option<UsdcRefund> {
    match (status.method, status.verified) {
        (DepositMethod::Usdc, true) => {}
        _ => return None,
    }
    if event.event_end_ms <= 0 || now_ms < event.event_end_ms {
        return None;
    }
    let wallet = status.wallet_address.as_deref().filter(|w| !w.is_empty())?;
    let kv = state.events_kv.as_ref();
    let key = cache_key(&event.id, &status.attendee_id);
    if let Some(k) = kv
        && let Ok(Some(raw)) = k.get(&key).text().await
        && let Ok(found) = serde_json::from_str::<UsdcRefund>(&raw)
    {
        return Some(found);
    }

    let escrow = super::recover::escrow_address_for(event).await?;
    let pda = super::discovery::deposit_pda_b58(&escrow, wallet).await?;
    let rpc_url = crate::solana_escrow::rpc_url(&state.config.solana);
    match crate::solana_escrow::wire::fetch_account_data(&rpc_url, &pda).await {
        Ok(None) => {}
        Ok(Some((_, data))) => {
            let refunded = crate::solana_escrow::wire::decode_attendee_deposit(&data)
                .is_some_and(|d| d.refunded);
            if !refunded {
                return None;
            }
        }
        Err(error) => {
            tracing::warn!(error = %error, "refund lookup: deposit account read failed");
            return None;
        }
    }

    let history = rpc_call(
        &rpc_url,
        "getSignaturesForAddress",
        serde_json::json!([pda, { "limit": 10 }]),
    )
    .await?;
    for (signature, block_time) in successful_signatures(&history)
        .into_iter()
        .take(REFUND_SCAN_LIMIT)
    {
        let Some(tx) = rpc_call(
            &rpc_url,
            "getTransaction",
            serde_json::json!([signature, {
                "encoding": "jsonParsed",
                "maxSupportedTransactionVersion": 0,
                "commitment": "confirmed",
            }]),
        )
        .await
        else {
            continue;
        };
        if !refund_paid_to_wallet(&tx, wallet, status.amount) {
            continue;
        }
        let found = UsdcRefund {
            signature,
            at: block_time
                .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                .map(|t| t.to_rfc3339()),
        };
        if let Some(k) = kv
            && let Ok(json) = serde_json::to_string(&found)
            && let Ok(put) = k.put(&key, json)
            && let Err(error) = put.execute().await
        {
            tracing::warn!(error = ?error, "refund lookup: KV cache write failed");
        }
        tracing::info!(event_id = %event.id, "USDC refund found on chain");
        return Some(found);
    }
    None
}
