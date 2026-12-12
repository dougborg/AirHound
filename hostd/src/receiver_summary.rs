//! Bounded capture-status projections, independent of durable record pagination.
use serde_json::{json, Value};

pub const MAX_SUMMARY_BYTES: usize = 4096;

/// Never retain arbitrary observation payloads, identities, or helper error text.
pub fn project(
    value: &Value,
    diagnostics: Option<&airhound_hostd::external_diagnostics::Diagnostics>,
) -> Option<Value> {
    let kind = value.get("type")?.as_str()?;
    let keys: &[&str] = match kind {
        "external_scanner_status" => &[
            "host_dropped_observations",
            "producer_dropped_observations",
            "reconnect_attempts",
        ],
        "ble_source_status" => &[
            "packets",
            "host_dropped_packets",
            "generation",
            "reconnect_attempts",
        ],
        _ => return None,
    };
    let mut result = json!({"type":kind,"schema_version":1,"radio_loss":"unknown"});
    if let Some(state) = value.get("state").and_then(Value::as_str).filter(|state| {
        matches!(
            *state,
            "initializing"
                | "running"
                | "paused"
                | "recovering"
                | "reconnecting"
                | "stopped"
                | "finished"
                | "failed"
                | "unavailable"
        )
    }) {
        result["state"] = json!(state);
    }
    for key in keys {
        if let Some(count) = value.get(*key).and_then(Value::as_u64) {
            result[*key] = json!(count);
        }
    }
    if kind == "external_scanner_status" {
        // This is already validated at the helper boundary. Re-parsing its
        // normalized JSON could incorrectly apply the raw 2KiB ingress limit twice.
        if let Some(diagnostics) = diagnostics {
            result["diagnostics_v1"] = json!(diagnostics);
        }
        if value.get("diagnostics_invalid") == Some(&Value::Bool(true)) {
            result["diagnostics_invalid"] = Value::Bool(true);
        }
    }
    (serde_json::to_vec(&result).ok()?.len() <= MAX_SUMMARY_BYTES).then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maximal_typed_diagnostics_fit_projection_without_reapplying_ingress_limit() {
        // A conservative superset of ingress-valid reports: every optional field,
        // longest enum spellings and integer type maxima, in both failure slots.
        // Some combinations exceed ingress semantic limits, making this bound stricter.
        let failure = json!({"operation":"recovery_shutdown","kind":"mcu_exchange",
            "preparation_stage":"initialize_channel","firmware_uploaded_in_failed_preparation":false,
            "usb_error":"bad_descriptor","mcu_command":u8::MAX,"mcu_sequence":u8::MAX,
            "calibration":{"phase":"initialize","operation":"rx_dc_offset","channel":u8::MAX},
            "retune":{"previous_channel":u8::MAX,"requested_channel":u8::MAX,"previous_epoch":u64::MAX},
            "retune_stage":"disable_automatic_response","drain_failure":"transfer_budget",
            "register_poll":{"reason":"register_busy","register":u32::MAX,"mask":u32::MAX,"last_value":u32::MAX},
            "mcu":{"command":u8::MAX,"sequence":u8::MAX,"output_endpoint":u8::MAX,"input_endpoint":u8::MAX,
                "write_completed":false,"read_attempts":u32::MAX,"read_timeouts":u32::MAX,"replies":u32::MAX,
                "reply_bytes":u64::MAX,"stale_sequences":u32::MAX,"short_replies":u32::MAX,"error_events":u32::MAX,
                "last_reply_sequence":u8::MAX,"last_reply_event":u8::MAX}});
        let diagnostics: airhound_hostd::external_diagnostics::Diagnostics =
            serde_json::from_value(json!({"last_failure":failure,"last_cleanup_failure":failure}))
                .unwrap();
        let summary = project(
            &json!({"type":"external_scanner_status","state":"initializing",
            "host_dropped_observations":u64::MAX,"producer_dropped_observations":u64::MAX,
            "reconnect_attempts":u64::MAX,"diagnostics_invalid":true}),
            Some(&diagnostics),
        )
        .unwrap();
        let bytes = serde_json::to_vec(&summary).unwrap().len();
        assert!(bytes <= MAX_SUMMARY_BYTES, "maximal summary: {bytes} bytes");
        eprintln!("Maximal typed summary: {bytes} bytes");
        assert!(summary.get("diagnostics_v1").is_some());
    }

    #[test]
    fn projections_retain_typed_metrics_and_reject_observations() {
        let value = json!({"type":"ble_source_status","packets":9,"host_dropped_packets":2,
            "state":"running","generation":3,"reconnect_attempts":1,"address":"private"});
        let result = project(&value, None).unwrap();
        assert_eq!(result["packets"], 9);
        assert_eq!(result["host_dropped_packets"], 2);
        assert!(result.get("address").is_none());
        assert!(project(&json!({"type":"ble","packets":9}), None).is_none());
    }

    #[test]
    fn diagnostics_preserve_sticky_invalid_marker_without_opaque_text() {
        let diagnostics: airhound_hostd::external_diagnostics::Diagnostics = serde_json::from_str(
            include_str!("../tests/fixtures/external-diagnostics-v1.json"),
        )
        .unwrap();
        let result = project(
            &json!({"type":"external_scanner_status","diagnostics_v1":diagnostics,
            "diagnostics_invalid":true,"host_dropped_observations":u64::MAX}),
            Some(&diagnostics),
        )
        .unwrap();
        assert_eq!(
            result["diagnostics_v1"]["last_failure"]["kind"],
            "mcu_timeout"
        );
        assert_eq!(
            result["diagnostics_v1"]["last_cleanup_failure"],
            Value::Null
        );
        assert_eq!(result["diagnostics_invalid"], true);
        assert_eq!(result["host_dropped_observations"], u64::MAX);
        let bad = project(
            &json!({"type":"external_scanner_status", "state":"private".repeat(10000),
            "diagnostics_v1":{"last_failure":"private"},"diagnostics_invalid":true,"producer_dropped_observations":-1}),
            None,
        )
        .unwrap();
        assert_eq!(bad["diagnostics_invalid"], true);
        assert!(bad.get("state").is_none());
        assert!(bad.get("producer_dropped_observations").is_none());
        assert!(serde_json::to_vec(&bad).unwrap().len() < MAX_SUMMARY_BYTES);
    }
}
