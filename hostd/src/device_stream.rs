//! Bounded ingestion of the existing AirHound firmware NDJSON contract.
//! Device uptime and producer evidence are never presented as host capture time
//! or attached to another sighting by a non-unique (address, uptime) pair.
use airhound::ble_health::{Attempt, Retune};
use airhound::{
    defaults,
    filter::{self, BleAddressType, BleScanInput, FilterConfig, WiFiScanInput},
    mac_index::MacIndex,
};
use serde_json::{json, Value};
use std::io;

pub const MAX_LINE: usize = 4096;

#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BleState {
    Initializing,
    Running,
    Failed,
}
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BleReason {
    IngressMemory,
    IngressMalformed,
    IngressOversized,
    IngressProtectedOverflow,
    IngressReaderBufferTooSmall,
    IngressMixedReadMode,
    InitializationFailed,
    ScanStartFailed,
}
impl BleReason {
    pub fn health_reason(&self) -> &'static str {
        match self {
            Self::IngressMemory => "firmware_ble_ingress_memory",
            Self::IngressMalformed => "firmware_ble_ingress_malformed",
            Self::IngressOversized => "firmware_ble_ingress_oversized",
            Self::IngressProtectedOverflow => "firmware_ble_ingress_protected_overflow",
            Self::IngressReaderBufferTooSmall => "firmware_ble_ingress_reader_buffer_too_small",
            Self::IngressMixedReadMode => "firmware_ble_ingress_mixed_read_mode",
            Self::InitializationFailed => "firmware_ble_initialization_failed",
            Self::ScanStartFailed => "firmware_ble_scan_start_failed",
        }
    }
}
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct BleIngress {
    pub reserved_bytes: u32,
    pub queued_bytes: u32,
    pub queued_packets: u32,
    pub rejected_packets: u32,
    pub rejected_reports: u32,
    pub rejected_bytes: u32,
    pub high_bytes: u32,
    pub high_packets: u32,
}
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct BleHealth {
    pub state: BleState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<BleReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ingress: Option<BleIngress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retune: Option<Retune>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hci_status: Option<std::num::NonZeroU8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<Attempt>,
}

impl BleHealth {
    fn parse(value: &Value) -> io::Result<Self> {
        let health: Self = serde_json::from_value(value.clone()).map_err(|_| invalid())?;
        if health.retune.is_some()
            && (health.state != BleState::Failed
                || health.reason != Some(BleReason::ScanStartFailed))
        {
            return Err(invalid());
        }
        if health.hci_status.is_some()
            && !matches!(
                health.retune,
                Some(Retune::DisableFailed | Retune::EnableFailed)
            )
        {
            return Err(invalid());
        }
        if let Some((_, previous, requested)) = health.attempt {
            if matches!(health.retune, None | Some(Retune::AckClosed))
                || previous == requested
                || [previous, requested]
                    .into_iter()
                    .flatten()
                    .any(|ch| !(37..=39).contains(&ch))
            {
                return Err(invalid());
            }
        }
        Ok(health)
    }

    pub fn failure_reason(&self) -> &'static str {
        match self.retune {
            Some(Retune::DisableFailed) => "firmware_ble_retune_disable_failed",
            Some(Retune::DisableTimeout) => "firmware_ble_retune_disable_timeout",
            Some(Retune::SelectorMismatch) => "firmware_ble_retune_selector_mismatch",
            Some(Retune::EnableFailed) => "firmware_ble_retune_enable_failed",
            Some(Retune::EnableTimeout) => "firmware_ble_retune_enable_timeout",
            Some(Retune::AckClosed) => "firmware_ble_retune_ack_closed",
            None => self
                .reason
                .as_ref()
                .map_or("firmware_ble_failed", BleReason::health_reason),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Record {
    pub value: Value,
    pub kind: Kind,
    pub connection_generation: u64,
    pub boot_generation: u64,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Wifi {
        mac: [u8; 6],
        ssid: String,
        rssi: i8,
    },
    Ble {
        mac: [u8; 6],
        name: String,
        rssi: i8,
        manufacturer: u16,
        uuid16: Option<u16>,
    },
    Status {
        board: String,
        version: String,
        uptime: u32,
        scanning: bool,
        ble: Option<BleHealth>,
    },
    Stats,
    Evidence,
}

impl Record {
    pub fn observation(&self) -> bool {
        matches!(self.kind, Kind::Wifi { .. } | Kind::Ble { .. })
    }

    pub fn output(&self, config: &FilterConfig, index: &MacIndex) -> Value {
        // Only validated protocol fields may enter normalized records. Retain
        // arbitrary producer extensions exclusively inside producer_record.
        let keys: &[&str] = match self.kind {
            Kind::Wifi { .. } => &["mac", "ssid", "rssi", "ch", "frame", "ts"],
            Kind::Ble { .. } => &[
                "mac",
                "name",
                "rssi",
                "mfr",
                "uuid",
                "ts",
                "configured_scan_channel",
            ],
            Kind::Status { .. } => &["board", "version", "uptime", "scanning", "heap_free"],
            Kind::Stats => &[
                "scan_drops",
                "output_drops",
                "ble_output_drops",
                "serialize_errors",
            ],
            Kind::Evidence => &["id", "scope", "ts"],
        };
        let mut value = json!({});
        for key in keys {
            if let Some(field) = self.value.get(*key) {
                value[*key] = field.clone();
            }
        }
        if let Kind::Status { ble: Some(ble), .. } = &self.kind {
            // Normalize only validated nested fields, preserving extensions solely
            // in producer_record rather than promoting arbitrary producer values.
            value["ble"] = serde_json::to_value(ble).expect("bounded BLE health serializes");
        }
        value["producer_record"] = self.value.clone();
        value["connection_generation"] = json!(self.connection_generation);
        value["boot_generation"] = json!(self.boot_generation);
        value["boot_generation_basis"] = json!("connection_and_sampled_status_uptime");
        value["transport"] = json!("airhound_serial");
        value["timestamp_basis"] = json!("device_uptime_ms_not_utc");
        value["wigle_exported"] = json!(false);
        // Producer hints are retained inside producer_record, separately from
        // host evaluation with the current signature pack and policy.
        value.as_object_mut().unwrap().remove("match");
        value.as_object_mut().unwrap().remove("rule");
        match &self.kind {
            Kind::Wifi { mac, ssid, rssi } => {
                let result = filter::filter_wifi_with_rules(
                    &WiFiScanInput {
                        mac,
                        ssid,
                        rssi: *rssi,
                    },
                    config,
                    &defaults::DEFAULT_RULE_DB,
                    index,
                );
                value["type"] = json!("wifi_observation");
                value["detection"] = serde_json::to_value(result.detection(config.alert_policy))
                    .expect("serializable detection");
                value["frequency_mhz"] = Value::Null;
                value["band"] = Value::Null;
                value["security"] = Value::Null;
            }
            Kind::Ble {
                mac,
                name,
                rssi,
                manufacturer,
                uuid16,
            } => {
                let uuids: Vec<u16> = uuid16.iter().copied().collect();
                let result = filter::filter_ble_with_rules(
                    &BleScanInput {
                        address_type: BleAddressType::Unknown,
                        mac,
                        name,
                        rssi: *rssi,
                        service_uuids_16: &uuids,
                        manufacturer_id: *manufacturer,
                        raw_ad: &[],
                    },
                    config,
                    &defaults::DEFAULT_RULE_DB,
                    index,
                );
                value["type"] = json!("ble_observation");
                value["address_type"] = json!("unknown");
                value["identity_scope"] = json!("device_reported_ble_address");
                value["payload_completeness"] = json!("firmware_summary_only");
                value["detection"] = serde_json::to_value(result.detection(config.alert_policy))
                    .expect("serializable detection");
            }
            Kind::Status { .. } => {
                value["type"] = json!("airhound_device_status");
                value["timestamp_basis"] = json!("device_uptime_seconds_not_utc");
            }
            Kind::Stats => {
                value["type"] = json!("airhound_device_stream_stats");
                value["counter_scope"] = json!("producer_since_boot");
                value["timestamp_basis"] = json!("not_reported");
            }
            Kind::Evidence => {
                value["type"] = json!("airhound_device_detection");
                value["association"] = json!("unassociated_producer_evidence");
                value["producer_evidence"] = self.value["detection"].clone();
            }
        }
        value
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid AirHound firmware record",
    )
}
fn text<'a>(v: &'a Value, key: &str, max: usize) -> io::Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| s.len() <= max)
        .ok_or_else(invalid)
}
fn uint(v: &Value, key: &str, max: u64) -> io::Result<u64> {
    v[key].as_u64().filter(|n| *n <= max).ok_or_else(invalid)
}
fn address(v: &Value) -> io::Result<[u8; 6]> {
    let s = text(v, "mac", 17)?;
    let mut bytes = [0; 6];
    let mut parts = s.split(':');
    for b in &mut bytes {
        let part = parts.next().filter(|s| s.len() == 2).ok_or_else(invalid)?;
        *b = u8::from_str_radix(part, 16).map_err(|_| invalid())?;
    }
    if parts.next().is_some() {
        return Err(invalid());
    }
    Ok(bytes)
}

/// Unknown records/logs are ignored. Recognized but malformed records are errors.
pub fn parse(line: &[u8]) -> io::Result<Option<Record>> {
    if line.len() > MAX_LINE {
        return Err(invalid());
    }
    // Strip ANSI terminal codes used by firmware log prefixes. Keep UTF-8 bytes.
    let mut clean = Vec::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        if line[i] == 0x1b && line.get(i + 1) == Some(&b'[') {
            i += 2;
            while i < line.len() && !(0x40..=0x7e).contains(&line[i]) {
                i += 1;
            }
            i += usize::from(i < line.len());
        } else {
            clean.push(line[i]);
            i += 1;
        }
    }
    let Some(start) = clean.iter().position(|b| *b == b'{') else {
        return Ok(None);
    };
    if start > 128 {
        return Err(invalid());
    }
    let value: Value = serde_json::from_slice(&clean[start..]).map_err(|_| invalid())?;
    let kind = match value["type"].as_str() {
        Some("wifi" | "ble") => {
            let mac = address(&value)?;
            let rssi = value["rssi"]
                .as_i64()
                .and_then(|n| i8::try_from(n).ok())
                .ok_or_else(invalid)?;
            uint(&value, "ts", u32::MAX.into())?;
            if value["type"] == "wifi" {
                uint(&value, "ch", u8::MAX.into())?;
                if !["beacon", "probe_req", "probe_resp", "data", "other"]
                    .contains(&text(&value, "frame", 16)?)
                {
                    return Err(invalid());
                }
                Kind::Wifi {
                    mac,
                    ssid: text(&value, "ssid", 32)?.into(),
                    rssi,
                }
            } else {
                if let Some(channel) = value.get("configured_scan_channel") {
                    if !matches!(channel.as_u64(), Some(37..=39)) {
                        return Err(invalid());
                    }
                }
                let uuid = value
                    .get("uuid")
                    .filter(|v| !v.is_null())
                    .map(|_| text(&value, "uuid", 36))
                    .transpose()?;
                let uuid16 = uuid
                    .and_then(|s| s.strip_prefix("0x"))
                    .filter(|s| s.len() == 4)
                    .and_then(|s| u16::from_str_radix(s, 16).ok());
                Kind::Ble {
                    mac,
                    name: text(
                        &value,
                        "name",
                        airhound::protocol::NameString::new().capacity(),
                    )?
                    .into(),
                    rssi,
                    manufacturer: uint(&value, "mfr", u16::MAX.into())? as u16,
                    uuid16,
                }
            }
        }
        Some("status") => {
            uint(&value, "heap_free", u32::MAX.into())?;
            if text(&value, "board", 64)?.is_empty() || text(&value, "version", 64)?.is_empty() {
                return Err(invalid());
            }
            Kind::Status {
                board: text(&value, "board", 64)?.into(),
                version: text(&value, "version", 64)?.into(),
                uptime: uint(&value, "uptime", u32::MAX.into())? as u32,
                scanning: value["scanning"].as_bool().ok_or_else(invalid)?,
                ble: value.get("ble").map(BleHealth::parse).transpose()?,
            }
        }
        Some("stream_stats") => {
            for key in [
                "scan_drops",
                "output_drops",
                "ble_output_drops",
                "serialize_errors",
            ] {
                uint(&value, key, u32::MAX.into())?;
            }
            Kind::Stats
        }
        Some("detection") => {
            text(&value, "id", 64)?;
            text(&value, "scope", 32)?;
            uint(&value, "ts", u32::MAX.into())?;
            if !value["detection"].is_object() {
                return Err(invalid());
            }
            Kind::Evidence
        }
        _ => return Ok(None),
    };
    Ok(Some(Record {
        value,
        kind,
        connection_generation: 0,
        boot_generation: 0,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_ble_health_is_bounded_and_legacy_remains_unknown() {
        let mut status = json!({"type":"status","board":"fixture","version":"0.2.0","uptime":1,"scanning":true,"heap_free":3000});
        let record = parse(status.to_string().as_bytes()).unwrap().unwrap();
        assert!(matches!(record.kind, Kind::Status { ble: None, .. }));
        status["ble"] = json!({"state":"failed","reason":"ingress_memory","ingress":{"reserved_bytes":500,"queued_bytes":300,"queued_packets":2,"rejected_packets":1,"rejected_reports":1,"rejected_bytes":50,"high_bytes":700,"high_packets":3},"extra":"unvalidated"});
        let record = parse(status.to_string().as_bytes()).unwrap().unwrap();
        let Kind::Status { ble: Some(ble), .. } = record.kind else {
            panic!("missing health")
        };
        assert_eq!(ble.state, BleState::Failed);
        assert_eq!(ble.ingress.as_ref().unwrap().reserved_bytes, 500);
        assert!(serde_json::to_value(ble).unwrap().get("extra").is_none());
        status["ble"]["ingress"]["queued_bytes"] = json!(u64::from(u32::MAX) + 1);
        assert!(parse(status.to_string().as_bytes()).is_err());
        for reason in [
            "ingress_memory",
            "ingress_malformed",
            "ingress_oversized",
            "ingress_protected_overflow",
            "ingress_reader_buffer_too_small",
            "ingress_mixed_read_mode",
            "initialization_failed",
            "scan_start_failed",
        ] {
            status["ble"] = json!({"state":"failed","reason":reason});
            assert!(parse(status.to_string().as_bytes()).is_ok(), "{reason}");
        }
        status["ble"] = json!({"state":"unknown"});
        assert!(parse(status.to_string().as_bytes()).is_err());
    }

    #[test]
    fn retune_status_is_bounded_and_contextual() {
        let mut value = json!({"state":"failed","reason":"scan_start_failed","retune":"disable_failed","attempt":[2,38,39],"hci_status":12});
        let health = BleHealth::parse(&value).unwrap();
        assert_eq!(serde_json::to_value(health).unwrap(), value);
        for (key, bad) in [
            ("state", json!("running")),
            ("reason", json!("ingress_memory")),
            ("hci_status", json!(0)),
            ("hci_status", json!(256)),
            ("attempt", json!([0, 38, 39])),
            ("attempt", json!([1, 37, 37])),
            ("attempt", json!([1, 36, 37])),
            ("retune", json!("enable_timeout")),
            ("retune", json!("other")),
        ] {
            let mut invalid = value.clone();
            invalid[key] = bad;
            assert!(BleHealth::parse(&invalid).is_err());
        }
        value.as_object_mut().unwrap().remove("hci_status");
        for stage in Retune::ALL {
            value["retune"] = json!(stage);
            if stage == Retune::AckClosed {
                assert!(BleHealth::parse(&value).is_err());
                value.as_object_mut().unwrap().remove("attempt");
            }
            let health = BleHealth::parse(&value).unwrap();
            assert_eq!(
                health.failure_reason(),
                format!("firmware_ble_retune_{}", value["retune"].as_str().unwrap())
            );
        }
    }

    #[test]
    fn bounded_prefixed_stream_validates_and_preserves_provenance() {
        let raw=br#"INFO - {"type":"wifi","mac":"02:00:00:00:00:01","ssid":"test","rssi":-48,"ch":6,"frame":"beacon","ts":42,"match":[]}"#;
        let record = parse(raw).unwrap().unwrap();
        let output = record.output(&FilterConfig::default(), &MacIndex::from_defaults());
        assert_eq!(output["type"], "wifi_observation");
        assert_eq!(output["ts"], 42);
        assert_eq!(output["producer_record"]["type"], "wifi");
        assert!(output["producer_record"].get("boot_generation").is_none());
        assert_eq!(output["timestamp_basis"], "device_uptime_ms_not_utc");
        assert!(output.get("detection").is_some());
        assert!(parse(&vec![b'x'; MAX_LINE + 1]).is_err());
        assert!(parse(b"INFO - scanning started").unwrap().is_none());
        assert!(parse(br#"{"type":"wifi","mac":"invalid"}"#).is_err());
        assert!(parse(br#"{"type":"future","x":1}"#).unwrap().is_none());
    }
    #[test]
    fn corrupted_ble_records_are_rejected_even_when_json_is_valid() {
        // Sanitized shapes from adjacent damaged records in a physical capture.
        // JSON syntax alone cannot establish an observation's integrity.
        let damaged =
            br#"{"type":"ble","mac":"02:00:00:00:00:01","name":"","rssi":-61,"mfr":18502977}"#;
        assert!(serde_json::from_slice::<Value>(damaged).is_ok());
        assert!(parse(damaged).is_err());
        let mut value: Value = serde_json::from_slice(damaged).unwrap();
        value["ts"] = json!(1062963);
        assert!(
            parse(value.to_string().as_bytes()).is_err(),
            "manufacturer exceeds u16"
        );
        value["mfr"] = json!(1850);
        value.as_object_mut().unwrap().remove("ts");
        assert!(
            parse(value.to_string().as_bytes()).is_err(),
            "timestamp is required"
        );
        let spliced = br#"{"type":"ble","mac":"02:00:00:00:00:01","name"00:00:00:00","name":"fixture","rssi":-61,"mfr":0,"match":[],"ts":1062963}"#;
        assert!(parse(spliced).is_err());
    }

    #[test]
    fn legacy_ble_without_match_remains_accepted() {
        let legacy = br#"{"type":"ble","mac":"02:00:00:00:00:01","name":"","rssi":-61,"mfr":1850,"ts":1062963}"#;
        assert!(parse(legacy).unwrap().unwrap().observation());
    }

    #[test]
    fn producer_extensions_cannot_inject_host_metadata() {
        let mut input = json!({"type":"wifi","mac":"02:00:00:00:00:01","ssid":"fixture","rssi":-50,"ch":1,"frame":"beacon","ts":1});
        for key in [
            "session_source",
            "source",
            "receiver",
            "received_at_us",
            "timestamp",
            "location",
            "evidence",
            "detection",
            "frequency_mhz",
            "security",
            "connection_generation",
            "boot_generation",
        ] {
            input[key] = json!({"injected":true});
        }
        let record = parse(serde_json::to_string(&input).unwrap().as_bytes())
            .unwrap()
            .unwrap();
        let output = record.output(&FilterConfig::default(), &MacIndex::from_defaults());
        assert_eq!(output["producer_record"], input);
        for key in [
            "session_source",
            "source",
            "receiver",
            "received_at_us",
            "timestamp",
            "location",
            "evidence",
        ] {
            assert!(output.get(key).is_none(), "{key}");
        }
        assert_eq!(output["connection_generation"], 0);
        assert_eq!(output["boot_generation"], 0);
        assert!(output["frequency_mhz"].is_null());
        assert!(output["detection"].get("injected").is_none());
    }

    #[test]
    fn producer_evidence_is_not_attached_by_address_and_uptime() {
        let r=parse(br#"{"type":"detection","id":"02:00:00:00:00:01","scope":"ble_address","ts":1,"detection":{"sig":[1]}}"#).unwrap().unwrap();
        assert!(!r.observation());
        assert_eq!(
            r.output(&FilterConfig::default(), &MacIndex::from_defaults())["association"],
            "unassociated_producer_evidence"
        );
    }
    #[test]
    fn ble_name_limit_matches_firmware_utf8_byte_capacity() {
        for name in [
            "a".repeat(32),
            "a".repeat(33),
            "a".repeat(34),
            format!("{}a", "é".repeat(16)),
            "é".repeat(17),
        ] {
            let wire = json!({"type":"ble", "mac":"02:00:00:00:00:01",
                "name":name, "rssi":-60, "mfr":0, "ts":55});
            let parsed = parse(&serde_json::to_vec(&wire).unwrap());
            let firmware_name = airhound::protocol::NameString::try_from(name.as_str());
            assert_eq!(
                parsed.is_ok(),
                firmware_name.is_ok(),
                "{} bytes",
                name.len()
            );
            if firmware_name.is_ok() {
                let record = parsed.unwrap().unwrap();
                let output = record.output(&FilterConfig::default(), &MacIndex::from_defaults());
                assert_eq!(output["name"], name);
            }
        }
    }
    #[test]
    fn configured_scan_channel_is_ble_configuration_only() {
        let mut wire = json!({"type":"ble","mac":"02:00:00:00:00:01","name":"","rssi":-61,
            "mfr":0,"ts":1,"channel":38,"receive_channel":38,"rf_channel":12,"frequency_mhz":2426});
        let output = |wire: &Value| {
            parse(wire.to_string().as_bytes())
                .unwrap()
                .unwrap()
                .output(&FilterConfig::default(), &MacIndex::from_defaults())
        };
        assert!(output(&wire).get("configured_scan_channel").is_none());
        for channel in 37..=39 {
            wire["configured_scan_channel"] = json!(channel);
            let normalized = output(&wire);
            assert_eq!(normalized["configured_scan_channel"], channel);
            assert_eq!(normalized["producer_record"], wire);
            for key in [
                "ch",
                "channel",
                "receive_channel",
                "rf_channel",
                "frequency_mhz",
            ] {
                assert!(normalized.get(key).is_none());
            }
        }
        for invalid in [
            json!(null),
            json!(true),
            json!("37"),
            json!(37.5),
            json!(-1),
            json!(36),
            json!(40),
        ] {
            wire["configured_scan_channel"] = invalid;
            assert!(parse(wire.to_string().as_bytes()).is_err());
        }
        let wifi = json!({"type":"wifi","mac":"02:00:00:00:00:01","ssid":"test","rssi":-48,
            "ch":6,"frame":"beacon","ts":42,"configured_scan_channel":37});
        let normalized = output(&wifi);
        assert_eq!(normalized["ch"], 6);
        assert!(normalized.get("configured_scan_channel").is_none());
        assert_eq!(normalized["producer_record"], wifi);
    }

    #[test]
    fn summaries_do_not_invent_raw_advertisements_or_address_types() {
        let r=parse(br#"{"type":"ble","mac":"02:00:00:00:00:01","name":"sensor","rssi":-60,"mfr":0,"uuid":"0xFEAA","ts":55,"match":[]}"#).unwrap().unwrap();
        let o = r.output(&FilterConfig::default(), &MacIndex::from_defaults());
        assert_eq!(o["type"], "ble_observation");
        assert_eq!(o["address_type"], "unknown");
        assert_eq!(o["payload_completeness"], "firmware_summary_only");
        assert!(o.get("advertisement").is_none());
    }
}
