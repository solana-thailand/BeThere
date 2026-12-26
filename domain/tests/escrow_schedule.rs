//! Postpone/cancel planning against the escrow program's own rules.

use event_checkin_domain::escrow_schedule::{
    CANCELLED_REFUND_DEADLINE, DecodeError, EVENT_ESCROW_LEN, EscrowSchedule, RescheduleRefusal,
    cancelled_times_ms, plan_reschedule,
};

/// `bethere-escrow/src/instructions/reschedule_event.rs` `check_reschedule`,
/// copied: a plan must pass the chain's check, or the organizer signs a
/// transaction that fails.
fn program_check(now: i64, end: i64, deadline: i64, new_end: i64, new_deadline: i64) -> bool {
    now < end && new_end > now && new_deadline > new_end && new_deadline - new_end >= deadline - end
}

const DAY: i64 = 86_400;
const NOW: i64 = 1_797_000_000;

fn active(end: i64, window: i64) -> EscrowSchedule {
    EscrowSchedule {
        event_end: end,
        refund_deadline: end + window,
        is_active: true,
    }
}

#[test]
fn every_plan_passes_the_program_check_and_keeps_the_window() {
    for end_offset in [1, 3600, DAY, 30 * DAY] {
        for window in [1, 3600, 7 * DAY] {
            for new_offset in [1, 60, DAY, 400 * DAY] {
                let current = active(NOW + end_offset, window);
                let plan = plan_reschedule(NOW, &current, NOW + new_offset).unwrap();
                assert_eq!(plan.new_refund_deadline - plan.new_event_end, window);
                assert!(program_check(
                    NOW,
                    current.event_end,
                    current.refund_deadline,
                    plan.new_event_end,
                    plan.new_refund_deadline
                ));
            }
        }
    }
}

#[test]
fn refusals_match_what_the_chain_would_refuse() {
    let current = active(NOW + DAY, 3600);
    assert_eq!(
        plan_reschedule(NOW, &current, NOW),
        Err(RescheduleRefusal::NewEndInPast)
    );
    assert_eq!(
        plan_reschedule(NOW + DAY, &current, NOW + 2 * DAY),
        Err(RescheduleRefusal::AlreadyEnded)
    );
    let inactive = EscrowSchedule {
        is_active: false,
        ..current
    };
    assert_eq!(
        plan_reschedule(NOW, &inactive, NOW + 2 * DAY),
        Err(RescheduleRefusal::NotActive)
    );
    let cancelled = EscrowSchedule {
        refund_deadline: CANCELLED_REFUND_DEADLINE,
        is_active: false,
        ..current
    };
    assert!(cancelled.is_cancelled());
    assert_eq!(
        plan_reschedule(NOW, &cancelled, NOW + 2 * DAY),
        Err(RescheduleRefusal::Cancelled)
    );
    assert_eq!(
        plan_reschedule(NOW, &current, i64::MAX - 1),
        Err(RescheduleRefusal::Overflow)
    );
    for r in [
        RescheduleRefusal::Cancelled,
        RescheduleRefusal::NotActive,
        RescheduleRefusal::AlreadyEnded,
        RescheduleRefusal::NewEndInPast,
        RescheduleRefusal::Overflow,
    ] {
        assert!(!r.to_string().contains("://"));
    }
}

fn account(end: i64, deadline: i64, active: bool) -> Vec<u8> {
    let mut data = vec![0u8; EVENT_ESCROW_LEN];
    data[0] = 1;
    data[1] = 1;
    data[114..122].copy_from_slice(&end.to_le_bytes());
    data[122..130].copy_from_slice(&deadline.to_le_bytes());
    data[154] = u8::from(active);
    data
}

#[test]
fn decode_reads_the_layout_and_refuses_anything_else() {
    let s = EscrowSchedule::decode(&account(NOW, NOW + 3600, true)).unwrap();
    assert_eq!(
        (s.event_end, s.refund_deadline, s.is_active),
        (NOW, NOW + 3600, true)
    );
    let mut short = account(NOW, NOW, true);
    short.pop();
    assert_eq!(
        EscrowSchedule::decode(&short),
        Err(DecodeError::Length(191))
    );
    let mut deposit = account(NOW, NOW, true);
    deposit[0] = 2;
    assert_eq!(
        EscrowSchedule::decode(&deposit),
        Err(DecodeError::Discriminator(2))
    );
    let mut v2 = account(NOW, NOW, true);
    v2[1] = 2;
    assert_eq!(EscrowSchedule::decode(&v2), Err(DecodeError::Version(2)));
}

/// The offsets above follow `EventEscrow`'s field order; a reorder or a new
/// field before `is_active` must fail here, not silently on chain data.
#[test]
fn the_program_struct_still_has_this_layout() {
    let src = include_str!("../../bethere-escrow/src/state.rs");
    let body = &src[src.find("pub struct EventEscrow").unwrap()..];
    let body = &body[..body.find('}').unwrap()];
    let fields: Vec<&str> = body
        .lines()
        .filter_map(|l| l.trim().strip_prefix("pub "))
        .filter_map(|l| l.split(':').next())
        .filter(|n| !n.starts_with("struct"))
        .collect();
    assert_eq!(
        fields,
        [
            "version",
            "organizer",
            "event_id",
            "deposit_mint",
            "vault",
            "deposit_amount",
            "event_end",
            "refund_deadline",
            "total_deposited",
            "total_refunded",
            "total_forfeited",
            "is_active",
            "bump",
            "_padding"
        ]
    );
    assert!(src.contains(
        "#[account(discriminator = 1, set_inner)]\n#[seeds(b\"escrow\", organizer: Address, event_id: u64)]\npub struct EventEscrow"
    ));
    assert!(src.contains("pub _padding: [u8; 36],"));
}

#[test]
fn cancelled_times_end_now_and_keep_start_before_end() {
    let now = 1_797_000_000_000;
    assert_eq!(
        cancelled_times_ms(now + 10, now + 20, now),
        (now - 60_000, now)
    );
    assert_eq!(cancelled_times_ms(now - 50, now + 20, now), (now - 50, now));
    assert_eq!(
        cancelled_times_ms(now - 500, now - 100, now),
        (now - 500, now - 100)
    );
    let (s, e) = cancelled_times_ms(0, 0, now);
    assert!(s < e);
}
