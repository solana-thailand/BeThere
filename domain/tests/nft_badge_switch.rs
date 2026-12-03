//! The per-event NFT badge switch (migration 0068): the serde contract that
//! keeps every event written before the field on, and the explicit `null` that
//! `serde(default)` alone does not cover (.issues/133).

use event_checkin_domain::models::event::{CreateEventRequest, EventConfig, UpdateEventRequest};
use serde_json::{Value, json};

fn sample_config() -> EventConfig {
    EventConfig::from_global_config(
        "Cinema Prompt",
        "",
        "",
        1_797_000_000_000,
        1_797_003_600_000,
        "sheet",
        "Attendees",
        "staff",
        "",
        "",
        "",
        "",
        vec![],
        vec![],
        "",
        "",
    )
}

fn config_with(value: Option<Value>) -> EventConfig {
    let mut json = serde_json::to_value(sample_config()).unwrap();
    let obj = json.as_object_mut().unwrap();
    obj.remove("nft_badge_enabled");
    if let Some(v) = value {
        obj.insert("nft_badge_enabled".into(), v);
    }
    serde_json::from_value(json).unwrap()
}

#[test]
fn a_new_config_issues_the_badge() {
    assert!(sample_config().nft_badge_enabled);
}

/// Every event already in KV was written without the field: it keeps today's
/// behaviour, the badge.
#[test]
fn kv_json_without_the_field_keeps_the_badge_on() {
    assert!(config_with(None).nft_badge_enabled);
}

#[test]
fn an_explicit_null_keeps_the_badge_on_instead_of_failing_the_event() {
    assert!(config_with(Some(Value::Null)).nft_badge_enabled);
}

#[test]
fn false_switches_the_badge_off_and_survives_a_round_trip() {
    let config = config_with(Some(json!(false)));
    assert!(!config.nft_badge_enabled);
    let back: EventConfig = serde_json::from_value(serde_json::to_value(&config).unwrap()).unwrap();
    assert!(!back.nft_badge_enabled);
}

fn create_request(value: Option<Value>) -> CreateEventRequest {
    let mut json =
        json!({ "name": "Cinema Prompt", "event_start_ms": 1, "event_end_ms": 2, "sheet_id": "s" });
    if let Some(v) = value {
        json["nft_badge_enabled"] = v;
    }
    serde_json::from_value(json).unwrap()
}

#[test]
fn a_create_request_defaults_to_the_badge_on() {
    assert!(create_request(None).nft_badge_enabled);
    assert!(create_request(Some(Value::Null)).nft_badge_enabled);
    assert!(!create_request(Some(json!(false))).nft_badge_enabled);
}

/// An update that does not mention the switch must leave it alone.
#[test]
fn an_update_without_the_field_does_not_touch_the_switch() {
    let req: UpdateEventRequest = serde_json::from_value(json!({ "name": "x" })).unwrap();
    assert_eq!(req.nft_badge_enabled, None);
    let req: UpdateEventRequest =
        serde_json::from_value(json!({ "nft_badge_enabled": false })).unwrap();
    assert_eq!(req.nft_badge_enabled, Some(false));
}
