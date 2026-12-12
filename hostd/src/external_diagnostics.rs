//! Optional bounded companion diagnostics. This MIT protocol decoder does not link driver code.
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_BYTES: usize = 2048;
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Diagnostics {
    pub last_failure: Option<Failure>,
    pub last_cleanup_failure: Option<Failure>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Failure {
    operation: Operation,
    kind: Kind,
    preparation_stage: Option<Stage>,
    firmware_uploaded_in_failed_preparation: Option<bool>,
    usb_error: Option<UsbError>,
    mcu_command: Option<u8>,
    mcu_sequence: Option<u8>,
    mcu: Option<Exchange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    calibration: Option<Calibration>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retune: Option<Retune>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retune_stage: Option<RetuneStage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    register_poll: Option<PollFailure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    drain_failure: Option<DrainFailure>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum RetuneStage {
    ValidateChannel,
    DisableMac,
    DisableAutomaticResponse,
    DisableBeacon,
    EnableRxDrain,
    WaitMacIdle,
    DrainOldChannel,
    DisableDma,
    WaitDmaIdle,
    ConfigureChannel,
    EnablePassiveRx,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
enum PollFailure {
    RegisterUnavailable {
        register: u32,
        mask: u32,
    },
    RegisterBusy {
        register: u32,
        mask: u32,
        last_value: u32,
    },
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum DrainFailure {
    ElapsedBudget,
    TransferBudget,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
struct Calibration {
    phase: CalibrationPhase,
    operation: CalibrationOperation,
    channel: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CalibrationPhase {
    Initialize,
    Retune,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CalibrationOperation {
    Resistance,
    Vco,
    RxDcOffset,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
struct Retune {
    previous_channel: u8,
    requested_channel: u8,
    previous_epoch: u64,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Initialize,
    Receive,
    PauseShutdown,
    RecoveryShutdown,
    StopShutdown,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    McuTimeout,
    Usb,
    McuExchange,
    Other,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    FirmwareLoad,
    InitializeChannel,
    InitialRetune,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum UsbError {
    Io,
    InvalidParam,
    Access,
    NoDevice,
    NotFound,
    Busy,
    Timeout,
    Overflow,
    Pipe,
    Interrupted,
    NoMem,
    NotSupported,
    BadDescriptor,
    Other,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
struct Exchange {
    command: u8,
    sequence: u8,
    output_endpoint: u8,
    input_endpoint: u8,
    write_completed: bool,
    read_attempts: u32,
    read_timeouts: u32,
    replies: u32,
    reply_bytes: u64,
    stale_sequences: u32,
    short_replies: u32,
    error_events: u32,
    last_reply_sequence: Option<u8>,
    last_reply_event: Option<u8>,
}
impl Diagnostics {
    /// Unknown fields are discarded by typed decoding; never forward opaque JSON.
    pub fn parse(value: &Value) -> Option<Self> {
        if serde_json::to_vec(value).ok()?.len() > MAX_BYTES {
            return None;
        }
        let result: Self = serde_json::from_value(value.clone()).ok()?;
        for failure in [&result.last_failure, &result.last_cleanup_failure]
            .into_iter()
            .flatten()
        {
            if failure.mcu_command.is_some_and(|c| c >= 128)
                || failure.mcu_sequence.is_some_and(|s| s >= 16)
            {
                return None;
            }
            if let Some(calibration) = &failure.calibration {
                if failure.mcu_command != Some(31)
                    || !crate::external_wifi::supported_receive_channel(calibration.channel)
                    || (calibration.phase == CalibrationPhase::Retune
                        && calibration.operation == CalibrationOperation::Resistance)
                {
                    return None;
                }
            }
            if let Some(retune) = &failure.retune {
                if !crate::external_wifi::supported_receive_channel(retune.previous_channel)
                    || !crate::external_wifi::supported_receive_channel(retune.requested_channel)
                    || failure.calibration.as_ref().is_some_and(|calibration| {
                        calibration.phase != CalibrationPhase::Retune
                            || calibration.channel != retune.requested_channel
                    })
                {
                    return None;
                }
            }
            if let Some(m) = &failure.mcu {
                if m.command >= 128
                    || m.sequence >= 16
                    || !(1..=15).contains(&m.output_endpoint)
                    || !(0x81..=0x8f).contains(&m.input_endpoint)
                    || m.last_reply_sequence.is_some_and(|s| s >= 16)
                    || m.last_reply_event.is_some_and(|e| e >= 16)
                    || m.read_timeouts.saturating_add(m.replies) > m.read_attempts
                    || m.stale_sequences > m.replies
                    || m.short_replies > m.replies
                    || m.error_events > m.replies
                    || m.reply_bytes > u64::from(m.replies) * 1024
                    || failure.mcu_command != Some(m.command)
                    || failure.mcu_sequence != Some(m.sequence)
                {
                    return None;
                }
            }
        }
        Some(result)
    }
}

/// A malformed optional extension never bypasses process cleanup or hides its primary error.
#[derive(Default)]
pub struct Snapshot {
    pub value: Option<Box<Diagnostics>>,
    pub invalid: bool,
}
impl Snapshot {
    pub fn observe(&mut self, message: &Value) {
        if let Some(value) = message.get("diagnostics_v1") {
            match Diagnostics::parse(value) {
                Some(value) => self.value = Some(Box::new(value)),
                None => self.invalid = true,
            }
        }
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    #[test]
    fn optional_retune_substage_roundtrips_and_rejects_unknown_vocabulary() {
        let mut value = sample();
        value["last_failure"]["retune_stage"] = serde_json::json!("wait_mac_idle");
        value["last_failure"]["register_poll"] =
            serde_json::json!({"reason":"register_busy","register":4608,"mask":3,"last_value":3});
        let parsed = Diagnostics::parse(&value).unwrap();
        let output = serde_json::to_value(parsed).unwrap();
        assert_eq!(
            output["last_failure"]["register_poll"],
            value["last_failure"]["register_poll"]
        );
        value["last_failure"]["retune_stage"] = serde_json::json!("arbitrary opaque error");
        assert!(Diagnostics::parse(&value).is_none());
        assert!(Diagnostics::parse(&sample()).is_some());
        for extra in [
            serde_json::json!({"register_poll":{"reason":"register_unavailable","register":4608,"mask":3}}),
            serde_json::json!({"drain_failure":"elapsed_budget"}),
            serde_json::json!({"drain_failure":"transfer_budget"}),
        ] {
            let mut legacy = sample();
            for (key, expected) in extra.as_object().unwrap() {
                legacy["last_failure"][key] = expected.clone();
            }
            let encoded = serde_json::to_value(Diagnostics::parse(&legacy).unwrap()).unwrap();
            for (key, expected) in extra.as_object().unwrap() {
                assert_eq!(&encoded["last_failure"][key], expected);
            }
        }
    }

    fn sample() -> Value {
        serde_json::from_str(include_str!(
            "../tests/fixtures/external-diagnostics-v1.json"
        ))
        .unwrap()
    }
    #[test]
    fn optional_diagnostics_are_bounded_typed_and_never_forward_opaque_fields() {
        let mut value = sample();
        value["raw_reply"] = serde_json::json!("private");
        let result = Diagnostics::parse(&value).unwrap();
        let serialized = serde_json::to_value(result).unwrap();
        assert_eq!(serialized, sample());
        assert!(serialized.get("raw_reply").is_none());
        for (pointer, bad) in [
            ("/last_failure/operation", serde_json::json!("arbitrary")),
            ("/last_failure/mcu_command", serde_json::json!(256)),
            ("/last_failure/mcu/input_endpoint", serde_json::json!(2)),
            ("/last_failure/mcu/read_timeouts", serde_json::json!(7)),
            ("/last_failure/mcu/reply_bytes", serde_json::json!(1025)),
            (
                "/last_failure/mcu/last_reply_sequence",
                serde_json::json!(16),
            ),
        ] {
            let mut value = sample();
            *value.pointer_mut(pointer).unwrap() = bad;
            assert!(Diagnostics::parse(&value).is_none(), "{pointer}");
        }
        let mut saturated = sample();
        saturated["last_failure"]["mcu"]["read_attempts"] = serde_json::json!(u32::MAX);
        saturated["last_failure"]["mcu"]["read_timeouts"] = serde_json::json!(u32::MAX);
        assert!(Diagnostics::parse(&saturated).is_some());
        let mut value = sample();
        value["padding"] = serde_json::json!("x".repeat(MAX_BYTES));
        assert!(Diagnostics::parse(&value).is_none());
    }
    #[test]
    fn calibration_context_is_optional_bounded_and_consistent_with_the_exchange() {
        let sample: Value = serde_json::from_str(include_str!(
            "../tests/fixtures/external-calibration-diagnostics-v1.json"
        ))
        .unwrap();
        assert_eq!(
            serde_json::to_value(Diagnostics::parse(&sample).unwrap()).unwrap(),
            sample
        );
        for (pointer, invalid) in [
            (
                "/last_failure/calibration/operation",
                serde_json::json!("opaque command bytes"),
            ),
            (
                "/last_failure/calibration/operation",
                serde_json::json!("resistance"),
            ),
            (
                "/last_failure/calibration/phase",
                serde_json::json!("initialize"),
            ),
            ("/last_failure/calibration/channel", serde_json::json!(6)),
            (
                "/last_failure/retune/requested_channel",
                serde_json::json!(0),
            ),
            (
                "/last_failure/retune/previous_channel",
                serde_json::json!(255),
            ),
            ("/last_failure/retune/previous_epoch", serde_json::json!(-1)),
        ] {
            let mut value = sample.clone();
            *value.pointer_mut(pointer).unwrap() = invalid;
            assert!(Diagnostics::parse(&value).is_none(), "{pointer}");
        }
        let mut value = sample.clone();
        value["last_failure"]["mcu_command"] = serde_json::json!(12);
        value["last_failure"]["mcu"]["command"] = serde_json::json!(12);
        assert!(Diagnostics::parse(&value).is_none());
        let mut value = sample.clone();
        value["last_failure"]["retune"]["previous_epoch"] = serde_json::json!(u64::MAX);
        value["last_cleanup_failure"] = value["last_failure"].clone();
        assert!(serde_json::to_vec(&value).unwrap().len() <= MAX_BYTES);
        assert!(Diagnostics::parse(&value).is_some());
        let mut value = sample;
        value["last_failure"]
            .as_object_mut()
            .unwrap()
            .remove("retune");
        value["last_failure"]["calibration"]["phase"] = serde_json::json!("initialize");
        value["last_failure"]["calibration"]["operation"] = serde_json::json!("resistance");
        assert!(Diagnostics::parse(&value).is_some());
    }

    #[test]
    fn valid_report_after_invalid_replaces_details_but_preserves_invalid_history() {
        let mut snapshot = Snapshot::default();
        snapshot.observe(&serde_json::json!({"diagnostics_v1":sample()}));
        snapshot.observe(&serde_json::json!({"diagnostics_v1":"bad"}));
        let later = serde_json::json!({"last_failure":null,"last_cleanup_failure":null});
        snapshot.observe(&serde_json::json!({"diagnostics_v1":later.clone()}));
        assert!(
            snapshot.invalid,
            "invalid records remain part of the history"
        );
        assert_eq!(
            serde_json::to_value(snapshot.value.unwrap()).unwrap(),
            later
        );
    }

    #[test]
    fn missing_optional_metadata_is_compatible_and_malformed_evidence_is_explicit() {
        let mut snapshot = Snapshot::default();
        snapshot.observe(&serde_json::json!({"state":"running"}));
        assert!(snapshot.value.is_none());
        assert!(!snapshot.invalid);
        snapshot.observe(&serde_json::json!({"diagnostics_v1":sample()}));
        snapshot.observe(&serde_json::json!({"diagnostics_v1":"bad"}));
        assert!(snapshot.invalid);
        assert!(snapshot.value.is_some());
        snapshot.observe(&serde_json::json!({"type":"stopped"}));
        assert!(snapshot.invalid);
        assert!(snapshot.value.is_some());
    }
}
