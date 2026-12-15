//! Streaming local export of a terminal saved run; no receiver access or upload.
use crate::wigle::{Location, WigleWriter};
use airhound_hostd::storage::{Reader, RecordPage, Run, RunPage, StoredRecord};
use chrono::{DateTime, Datelike, Utc};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Default, Debug, Serialize)]
pub(crate) struct Report {
    records_examined: u64,
    exported_wifi: u64,
    exported_estimated_wifi: u64,
    exported_ble: u64,
    skipped: BTreeMap<&'static str, u64>,
    location_association: &'static str,
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn terminal(run: &Run) -> io::Result<()> {
    if run.mode != "live" {
        return Err(invalid(
            "WiGLE export requires a live recording; replay/import location is not inferred",
        ));
    }
    if !matches!(run.state.as_str(), "finished" | "failed") || run.ended_at_us.is_none() {
        return Err(invalid("Finish the recording before exporting WiGLE"));
    }
    if run.record_count < 0 {
        return Err(invalid("invalid recording count"));
    }
    Ok(())
}
struct Destination {
    path: PathBuf,
    file: File,
}
static NEXT: AtomicU64 = AtomicU64::new(0);
impl Destination {
    fn new(output: &Path) -> io::Result<Self> {
        if output.file_name().is_none() {
            return Err(invalid("output must name a new CSV file"));
        }
        if output.symlink_metadata().is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "output already exists",
            ));
        }
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let path = parent.join(format!(
            ".airhound-wigle-{}-{}.partial",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        Ok(Self { path, file })
    }
    fn publish(&self, output: &Path) -> io::Result<()> {
        self.file.sync_all()?;
        std::fs::hard_link(&self.path, output)
    }
}
impl Drop for Destination {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
struct Export<'a> {
    writer: WigleWriter<&'a File>,
    report: Report,
    cursor: i64,
    expected: u64,
}
impl<'a> Export<'a> {
    fn new(file: &'a File, run: &Run) -> io::Result<Self> {
        terminal(run)?;
        Ok(Self {
            writer: WigleWriter::new(file)?,
            report: Report {
                location_association: "stored_receiver_rig_host_processing_time",
                ..Report::default()
            },
            cursor: 0,
            expected: run.record_count as u64,
        })
    }
    fn page(&mut self, page: RecordPage) -> io::Result<bool> {
        if page.records.is_empty() && page.has_more {
            return Err(invalid("empty continuation page"));
        }
        for record in page.records {
            if record.cursor <= self.cursor || self.report.records_examined >= self.expected {
                return Err(invalid("record cursor/count changed during export"));
            }
            self.cursor = record.cursor;
            self.report.records_examined += 1;
            match eligible(&record) {
                Ok(row) => {
                    if row.wifi {
                        self.writer.write_wifi(
                            &row.address,
                            &row.name,
                            &row.auth,
                            &row.seen,
                            row.channel,
                            row.frequency,
                            row.rssi,
                            Some(&row.location),
                        )?;
                        self.report.exported_wifi += 1;
                        self.report.exported_estimated_wifi += u64::from(row.estimated);
                    } else {
                        self.writer.write_ble(
                            &row.address,
                            &row.name,
                            &row.seen,
                            row.rssi,
                            row.manufacturer,
                            Some(&row.location),
                        )?;
                        self.report.exported_ble += 1;
                    }
                }
                Err(reason) => *self.report.skipped.entry(reason).or_default() += 1,
            }
        }
        if self.cursor != page.next_after {
            return Err(invalid("inconsistent record page cursor"));
        }
        Ok(page.has_more)
    }
    fn finish(mut self) -> io::Result<Report> {
        if self.report.records_examined != self.expected {
            return Err(invalid("record count changed during export"));
        }
        self.writer.flush()?;
        Ok(self.report)
    }
}
struct Row {
    wifi: bool,
    estimated: bool,
    address: String,
    name: String,
    auth: String,
    seen: String,
    channel: u8,
    frequency: u32,
    rssi: i8,
    manufacturer: u16,
    location: Location,
}
fn number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|v| v.is_finite())
}
fn timestamp(v: &Value) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}
fn location(v: &Value, received: i64) -> Result<(Location, String), &'static str> {
    if v.is_null() {
        return Err("missing_location");
    }
    if v["schema_version"] != 1
        || v["source"] != "gpsd"
        || v["position_of"] != "receiver_rig"
        || v["association"] != "host_processing_time"
        || v["horizontal_datum"] != "WGS84"
        || v["coordinate_units"] != "degrees"
        || v["capture_time_synchronized"] != false
    {
        return Err("unsupported_location_provenance");
    }
    let associated = timestamp(&v["associated_at"]).ok_or("invalid_location")?;
    let fix = timestamp(&v["fix_time"]).ok_or("invalid_location")?;
    if !(1970..=9999).contains(&associated.year()) {
        return Err("invalid_timestamp");
    }
    let fix_delta = associated.signed_duration_since(fix);
    let age = fix_delta.num_milliseconds();
    let receipt = DateTime::from_timestamp_micros(received).ok_or("invalid_timestamp")?;
    let receipt_delta = receipt.signed_duration_since(associated);
    // Conservative export policy: no future fixes; at most the existing 5s GPS budget.
    if !(chrono::Duration::zero()..=chrono::Duration::milliseconds(5000)).contains(&fix_delta)
        || v["fix_age_ms"].as_i64() != Some(age)
        || v["max_age_ms"].as_u64() != Some(5000)
        || !v["host_fix_age_ms"].as_u64().is_some_and(|n| n <= 5000)
        || !(chrono::Duration::zero()..=chrono::Duration::milliseconds(5000))
            .contains(&receipt_delta)
    {
        return Err("stale_or_inconsistent_location");
    }
    let lat = number(&v["latitude"])
        .filter(|v| (-90.0..=90.0).contains(v))
        .ok_or("invalid_location")?;
    let lon = number(&v["longitude"])
        .filter(|v| (-180.0..=180.0).contains(v))
        .ok_or("invalid_location")?;
    let altitude = if v["altitude_msl_m"].is_null() {
        None
    } else {
        Some(number(&v["altitude_msl_m"]).ok_or("invalid_location")?)
    };
    let accuracy = if v["horizontal_accuracy_m"].is_null() {
        None
    } else {
        Some(
            number(&v["horizontal_accuracy_m"])
                .filter(|v| *v >= 0.0)
                .ok_or("invalid_location")?,
        )
    };
    Ok((
        Location {
            latitude: lat,
            longitude: lon,
            altitude,
            accuracy,
        },
        associated.format("%Y-%m-%d %H:%M:%S").to_string(),
    ))
}
fn address(v: &Value, wifi: bool) -> Option<String> {
    let s = v.as_str()?;
    let bytes = s
        .split(':')
        .map(|part| {
            if part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()) {
                u8::from_str_radix(part, 16).ok()
            } else {
                None
            }
        })
        .collect::<Option<Vec<_>>>()?;
    if bytes.len() != 6
        || bytes.iter().all(|&b| b == 0)
        || bytes.iter().all(|&b| b == 255)
        || (wifi && bytes[0] & 1 != 0)
    {
        return None;
    }
    Some(s.to_ascii_uppercase())
}
/// Only host-normalized, validated AirHound serial summaries may use mac/mfr.
fn firmware_ble(p: &Value) -> Result<(String, u16), &'static str> {
    if p["transport"] != "airhound_serial"
        || p["identity_scope"] != "device_reported_ble_address"
        || p["payload_completeness"] != "firmware_summary_only"
        || p["timestamp_basis"] != "device_uptime_ms_not_utc"
        || p["address_type"] != "unknown"
        || p["connection_generation"].as_u64().is_none()
        || p["boot_generation"].as_u64().is_none()
    {
        return Err("unsupported_address_provenance");
    }
    let producer = &p["producer_record"];
    let bytes = serde_json::to_vec(producer).map_err(|_| "unsupported_address_provenance")?;
    let parsed = airhound_hostd::device_stream::parse(&bytes)
        .ok()
        .flatten()
        .ok_or("unsupported_address_provenance")?;
    let airhound_hostd::device_stream::Kind::Ble { manufacturer, .. } = parsed.kind else {
        return Err("unsupported_address_provenance");
    };
    if ["mac", "name", "rssi", "mfr", "ts"]
        .iter()
        .any(|key| p[*key] != producer[*key])
    {
        return Err("inconsistent_firmware_summary");
    }
    Ok((
        address(&p["mac"], false).ok_or("missing_or_invalid_address")?,
        manufacturer,
    ))
}
fn packet_manufacturer(record: &StoredRecord) -> Result<u16, &'static str> {
    let p = &record.payload;
    let ad = &p["advertisement"];
    if p["packet_completeness"] == "complete_packet" && ad.is_null() {
        return Err("no_decoded_advertisement");
    }
    if p["schema_version"] != 1
        || p["replay"] != false
        || p["identity_scope"] != "ble_air_address"
        || !p["source_id"].as_str().is_some_and(|id| {
            id.len() <= 4096
                && id
                    .strip_prefix("sniffle:")
                    .is_some_and(|port| !port.is_empty())
                && !id.chars().any(char::is_control)
        })
        || ad["receiver_id"] != p["source_id"]
        || p["session_source"]["receiver_id"] != record.source_id
        || p["generation"].as_u64().is_none()
        || p["sequence"].as_u64().is_none()
    {
        return Err("unsupported_packet_provenance");
    }
    if p["crc"] != "valid"
        || p["packet_completeness"] != "complete_advertisement"
        || p["access_address"].as_u64() != Some(0x8e89bed6)
        || p["captured_len"].as_u64().is_none()
        || p["captured_len"] != p["original_len"]
        || !matches!(p["address_type"].as_str(), Some("public" | "random"))
        || ad["address_type"] != p["address_type"]
        || ad["provenance"] != "raw_ble_packet"
        || ad["freshness"] != "single_packet"
        || ad["completeness"] != "complete"
        || ad["rssi_available"] != true
    {
        return Err("incomplete_or_invalid_ble_packet");
    }
    if [
        "omitted_uuids",
        "omitted_manufacturer_records",
        "omitted_service_records",
        "truncated_payloads",
    ]
    .iter()
    .any(|key| ad["capacity"][*key].as_u64() != Some(0))
    {
        return Err("incomplete_or_invalid_ble_packet");
    }
    let manufacturers = ad["manufacturer_data"]
        .as_array()
        .ok_or("incomplete_or_invalid_ble_packet")?;
    match manufacturers.first() {
        None => Ok(0),
        Some(m) => m["company_id"]
            .as_u64()
            .and_then(|v| u16::try_from(v).ok())
            .ok_or("incomplete_or_invalid_ble_packet"),
    }
}
fn eligible_alfa(record: &StoredRecord) -> Result<Row, &'static str> {
    let p = &record.payload;
    let event: crate::external_wifi::Beacon =
        serde_json::from_value(p.clone()).map_err(|_| "invalid_estimate_provenance")?;
    if event.schema_version != 1
        || event.source != "mt7610u-lab"
        || event.rssi_dbm.is_some()
        || event.rssi_validated
        || event.full_calibration
        || event.rssi_estimate_basis != "mt76_eeprom_formula"
    {
        return Err("invalid_estimate_provenance");
    }
    let fields = [
        "signal_strength_dbm",
        "signal_strength_validation",
        "signal_strength_calibration",
        "signal_strength_basis",
    ];
    if fields.iter().any(|key| p.get(*key).is_some())
        && (p.get("signal_strength_dbm") != p.get("estimated_rssi_dbm")
            || p["signal_strength_validation"] != "unvalidated"
            || p["signal_strength_calibration"] != "not_fully_calibrated"
            || p["signal_strength_basis"] != "mt76_eeprom_formula")
    {
        return Err("invalid_estimate_provenance");
    }
    let mac = address(&p["bssid"], true).ok_or("missing_or_invalid_address")?;
    if p["rssi_available"] == false || p["advertisement"]["rssi_available"] == false {
        return Err("missing_or_invalid_signal");
    }
    let rssi = event
        .estimated_rssi_dbm
        .filter(|&v| v < 0 && v != i8::MIN)
        .ok_or("missing_or_invalid_signal")?;
    if !crate::external_wifi::supported_receive_channel(event.receive_channel)
        || event
            .advertised_channel
            .is_some_and(|v| !crate::external_wifi::advertised_channel(v))
    {
        return Err("invalid_channel");
    }
    // WiGLE describes the AP's advertised channel, not the scanner's dwell.
    let channel = event.advertised_channel.unwrap_or(event.receive_channel);
    let frequency = if channel == 14 {
        2484
    } else if channel <= 13 {
        2407 + 5 * u32::from(channel)
    } else {
        5000 + 5 * u32::from(channel)
    };
    if event.ssid_bytes.as_ref().is_some_and(|v| v.len() > 32) {
        return Err("invalid_name");
    }
    let name = event
        .ssid_bytes
        .as_deref()
        .and_then(|v| std::str::from_utf8(v).ok())
        .unwrap_or("")
        .to_owned();
    let (location, seen) = location(&p["receiver_location"], record.received_at_us)?;
    Ok(Row {
        wifi: true,
        estimated: true,
        address: mac,
        name,
        auth: String::new(),
        seen,
        channel,
        frequency,
        rssi,
        manufacturer: 0,
        location,
    })
}
fn eligible(record: &StoredRecord) -> Result<Row, &'static str> {
    let p = &record.payload;
    if p["type"].as_str() != Some(record.kind.as_str()) {
        return Err("invalid_record_type");
    }
    if p["replay"] == true || p.get("capture").is_some() {
        return Err("replay_or_capture_time_unassociated");
    }
    if record.kind == "external_wifi_observation" {
        return eligible_alfa(record);
    }
    let wifi = match record.kind.as_str() {
        "wifi_observation" => true,
        "ble_observation" | "ble_packet_observation" => false,
        _ => return Err("unsupported_record_type"),
    };
    let packet_mfr = if record.kind == "ble_packet_observation" {
        Some(packet_manufacturer(record)?)
    } else {
        None
    };
    let firmware = !wifi && (p["transport"] == "airhound_serial" || p.get("mac").is_some());
    let (mac, firmware_manufacturer) = if firmware {
        let (mac, manufacturer) = firmware_ble(p)?;
        (mac, Some(manufacturer))
    } else {
        (
            address(&p[if wifi { "mac" } else { "address" }], wifi)
                .ok_or("missing_or_invalid_address")?,
            None,
        )
    };
    if p["advertisement"]["rssi_available"] == false || p.get("estimated_rssi_dbm").is_some() {
        return Err("unvalidated_signal");
    }
    let rssi = p["rssi"]
        .as_i64()
        .and_then(|n| i8::try_from(n).ok())
        .filter(|&n| n < 0 && n != i8::MIN)
        .ok_or("missing_or_invalid_signal")?;
    let (location, seen) = location(&p["receiver_location"], record.received_at_us)?;
    let name = p[if wifi { "ssid" } else { "name" }].as_str().unwrap_or("");
    if name.len() > 256 {
        return Err("invalid_name");
    }
    let auth = p["security"].as_str().unwrap_or("");
    if auth.len() > 256 {
        return Err("invalid_security");
    }
    let channel = if wifi {
        p["ch"]
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .ok_or("invalid_channel")?
    } else {
        0
    };
    let frequency = match p.get("frequency_mhz") {
        None | Some(Value::Null) => 0,
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n <= 100_000)
            .ok_or("invalid_frequency")?,
    };
    let manufacturer = if wifi {
        0
    } else if let Some(manufacturer) = packet_mfr {
        manufacturer
    } else if let Some(manufacturer) = firmware_manufacturer {
        manufacturer
    } else {
        p["manufacturer_id"]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .unwrap_or(0)
    };
    Ok(Row {
        wifi,
        estimated: false,
        address: mac,
        name: name.into(),
        auth: auth.into(),
        seen,
        channel,
        frequency,
        rssi,
        manufacturer,
        location,
    })
}
/// Metadata pages use descending (started_at_us, id), not random ID order.
#[derive(Default)]
struct RunCursor(Option<(i64, String)>);
impl RunCursor {
    fn before(&self) -> Option<&str> {
        self.0.as_ref().map(|(_, id)| id.as_str())
    }
    fn advance(&mut self, page: &RunPage) -> io::Result<()> {
        let mut previous = self.0.as_ref().map(|(at, id)| (*at, id.as_str()));
        let mut ids = std::collections::HashSet::new();
        for run in &page.runs {
            let key = (run.started_at_us, run.id.as_str());
            if run.id.is_empty()
                || !ids.insert(run.id.as_str())
                || self.before() == Some(run.id.as_str())
                || previous.is_some_and(|prior| key >= prior)
            {
                return Err(invalid("run page did not advance"));
            }
            previous = Some(key);
        }
        if let Some(last) = page.runs.last() {
            if page.next_before.as_deref() != Some(last.id.as_str()) {
                return Err(invalid("run page has inconsistent continuation cursor"));
            }
            self.0 = Some((last.started_at_us, last.id.clone()));
        } else if page.has_more || page.next_before.as_deref() != self.before() {
            return Err(invalid(
                "empty run page has inconsistent continuation cursor",
            ));
        }
        Ok(())
    }
}
pub(crate) fn database(database: &Path, run_id: &str, output: &Path) -> io::Result<Report> {
    let reader = Reader::open(database)?;
    let mut cursor = RunCursor::default();
    let run = loop {
        let page = reader.run_page(cursor.before(), 100)?;
        cursor.advance(&page)?;
        if let Some(run) = page.runs.into_iter().find(|r| r.id == run_id) {
            break run;
        }
        if !page.has_more {
            return Err(invalid("recording not found"));
        }
    };
    terminal(&run)?;
    let destination = Destination::new(output)?;
    let mut export = Export::new(&destination.file, &run)?;
    loop {
        let page = reader.records(run_id, export.cursor, 100)?;
        if !export.page(page)? {
            break;
        }
    }
    let report = export.finish()?;
    destination.publish(output)?;
    Ok(report)
}
trait History {
    async fn runs(&mut self, before: Option<String>) -> io::Result<RunPage>;
    async fn records(&mut self, run_id: &str, after: i64) -> io::Result<RecordPage>;
}
impl History for airhound_client::Client {
    async fn runs(&mut self, before: Option<String>) -> io::Result<RunPage> {
        let value = self
            .recordings(before, 100)
            .await
            .map_err(io::Error::other)?;
        serde_json::from_value(value).map_err(io::Error::other)
    }
    async fn records(&mut self, run_id: &str, after: i64) -> io::Result<RecordPage> {
        let value = self
            .recording_records(run_id.into(), after, 100)
            .await
            .map_err(io::Error::other)?;
        serde_json::from_value(value).map_err(io::Error::other)
    }
}
pub(crate) async fn service(
    client: &mut airhound_client::Client,
    run_id: &str,
    output: &Path,
) -> io::Result<Report> {
    service_from(client, run_id, output).await
}
async fn service_from(
    client: &mut impl History,
    run_id: &str,
    output: &Path,
) -> io::Result<Report> {
    let mut cursor = RunCursor::default();
    let run = loop {
        let page = client.runs(cursor.before().map(str::to_owned)).await?;
        cursor.advance(&page)?;
        if let Some(run) = page.runs.into_iter().find(|r| r.id == run_id) {
            break run;
        }
        if !page.has_more {
            return Err(invalid("recording not found"));
        }
    };
    terminal(&run)?;
    let destination = Destination::new(output)?;
    let mut export = Export::new(&destination.file, &run)?;
    loop {
        let page = client.records(run_id, export.cursor).await?;
        if !export.page(page)? {
            break;
        }
    }
    let report = export.finish()?;
    destination.publish(output)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use airhound_hostd::storage::{RecordInput, RecordingMode, Store};
    use serde_json::json;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!(
                "ah-wigle-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn payload() -> Value {
        json!({"type":"wifi_observation","mac":"02:00:00:00:00:01","ssid":"comma, quote\"\nand newline","security":"[WPA2-PSK]","rssi":-42,"ch":1,"frequency_mhz":2412,"receiver_location":{"schema_version":1,"source":"gpsd","position_of":"receiver_rig","association":"host_processing_time","associated_at":"2026-01-01T00:00:01Z","fix_time":"2026-01-01T00:00:00Z","fix_age_ms":1000,"host_fix_age_ms":1000,"max_age_ms":5000,"capture_time_synchronized":false,"latitude":1.5,"longitude":2.5,"horizontal_datum":"WGS84","coordinate_units":"degrees","altitude_msl_m":null,"horizontal_accuracy_m":3.0}})
    }
    fn record(p: Value) -> StoredRecord {
        StoredRecord {
            observation_metadata: None,
            cursor: 1,
            source_id: "fixture".into(),
            kind: p["type"].as_str().unwrap().into(),
            received_at_us: 1_767_225_602_000_000,
            payload: p,
        }
    }
    fn setup(f: &Fixture, mode: RecordingMode, finished: bool, records: Vec<Value>) -> String {
        let mut store = Store::open(&f.0.join("db.sqlite")).unwrap();
        let run = store.start(mode, &json!({})).unwrap();
        store.add_source(&run, "fixture", &json!({})).unwrap();
        for batch in records.chunks(100) {
            let inputs: Vec<_> = batch
                .iter()
                .map(|p| RecordInput {
                    source_id: "fixture".into(),
                    received_at_us: record(p.clone()).received_at_us,
                    payload: p.clone(),
                })
                .collect();
            store.append(&run, &inputs).unwrap();
        }
        if finished {
            store.transition(&run, "finished", "fixture").unwrap();
        }
        run
    }
    #[test]
    fn eligible_gps_is_retained_utc_and_not_present_day() {
        let row = eligible(&record(payload())).unwrap();
        assert_eq!(row.seen, "2026-01-01 00:00:01");
        assert_eq!(row.location.latitude, 1.5);
        assert_eq!(row.frequency, 2412);
    }
    #[test]
    fn location_boundaries_and_provenance_fail_closed() {
        for (key, value, reason) in [
            (
                "source",
                json!("unknown"),
                "unsupported_location_provenance",
            ),
            ("latitude", json!(91), "invalid_location"),
            ("horizontal_accuracy_m", json!(-1), "invalid_location"),
            (
                "host_fix_age_ms",
                json!(5001),
                "stale_or_inconsistent_location",
            ),
            ("fix_age_ms", json!(0), "stale_or_inconsistent_location"),
            (
                "fix_time",
                json!("2026-01-01T00:00:02Z"),
                "stale_or_inconsistent_location",
            ),
            ("max_age_ms", json!(60000), "stale_or_inconsistent_location"),
        ] {
            let mut p = payload();
            p["receiver_location"][key] = value;
            assert_eq!(eligible(&record(p)).err(), Some(reason));
        }
        let mut p = payload();
        p["receiver_location"]["fix_time"] = json!("2025-12-31T23:59:56Z");
        p["receiver_location"]["fix_age_ms"] = json!(5000);
        p["receiver_location"]["host_fix_age_ms"] = json!(5000);
        assert!(eligible(&record(p.clone())).is_ok());
        p["receiver_location"]["fix_time"] = json!("2025-12-31T23:59:55.999Z");
        p["receiver_location"]["fix_age_ms"] = json!(5001);
        assert!(eligible(&record(p)).is_err());
    }
    #[test]
    fn signal_identity_replay_and_non_observations_are_explicit() {
        for (key, value, reason) in [
            ("rssi", json!(-128), "missing_or_invalid_signal"),
            ("rssi", Value::Null, "missing_or_invalid_signal"),
            ("mac", json!("opaque-uuid"), "missing_or_invalid_address"),
            (
                "mac",
                json!("+0:00:00:00:00:01"),
                "missing_or_invalid_address",
            ),
            (
                "mac",
                json!("ff:ff:ff:ff:ff:ff"),
                "missing_or_invalid_address",
            ),
            ("replay", json!(true), "replay_or_capture_time_unassociated"),
            (
                "type",
                json!("external_wifi_observation"),
                "invalid_estimate_provenance",
            ),
            ("type", json!("scanner_health"), "unsupported_record_type"),
            ("receiver_location", Value::Null, "missing_location"),
        ] {
            let mut p = payload();
            p[key] = value;
            assert_eq!(eligible(&record(p)).err(), Some(reason));
        }
        let mut p = payload();
        p["type"] = json!("ble_observation");
        p.as_object_mut().unwrap().remove("mac");
        p["address"] = json!("C1:00:00:00:00:02");
        p["name"] = json!("fixture");
        assert!(eligible(&record(p.clone())).is_ok());
        p["advertisement"] = json!({"rssi_available":false});
        assert_eq!(eligible(&record(p)).err(), Some("unvalidated_signal"));
    }
    #[test]
    fn persisted_alfa_signal_retains_provenance_and_exports_only_valid_estimates() {
        for estimate in [json!(-128), json!(-80), json!(0), json!(127), Value::Null] {
            let producer = json!({"schema_version":1,"type":"beacon","source":"mt7610u-lab","session_id":"synthetic","sequence":0,"bssid":"02:00:00:00:00:01","ssid_bytes":[],"advertised_channel":1,"receive_channel":1,"elapsed_ms":1,"observed_at_unix_ms":1,"dwell_elapsed_ms":1,"channel_epoch":0,"rssi_dbm":null,"estimated_rssi_dbm":estimate,"rssi_validated":false,"rssi_estimate_basis":"mt76_eeprom_formula","raw_rssi":[186,0,0,0],"full_calibration":false});
            let event = crate::external_wifi::SessionValidator::default()
                .accept(&serde_json::to_vec(&producer).unwrap())
                .unwrap();
            let mut bytes = Vec::new();
            crate::observation::write_external(
                &mut bytes,
                &event,
                &airhound::mac_index::MacIndex::from_defaults(),
            )
            .unwrap();
            let mut normalized: Value = serde_json::from_slice(&bytes).unwrap();
            normalized["receiver_location"] = payload()["receiver_location"].clone();
            let f = Fixture::new();
            let run = setup(&f, RecordingMode::Live, true, vec![normalized.clone()]);
            let reader = Reader::open(&f.0.join("db.sqlite")).unwrap();
            let page = reader.records(&run, 0, 100).unwrap();
            let retained = &page.records[0].payload;
            assert_eq!(retained, &normalized);
            assert_eq!(retained["signal_strength_dbm"], estimate);
            assert_eq!(retained["signal_strength_validation"], "unvalidated");
            assert_eq!(
                retained["signal_strength_calibration"],
                "not_fully_calibrated"
            );
            assert_eq!(retained["signal_strength_basis"], "mt76_eeprom_formula");
            for key in [
                "estimated_rssi_dbm",
                "raw_rssi",
                "rssi_validated",
                "full_calibration",
                "rssi_estimate_basis",
                "rssi_dbm",
            ] {
                assert_eq!(retained[key], producer[key], "producer field {key} changed");
            }
            let report = database(&f.0.join("db.sqlite"), &run, &f.0.join("out.csv")).unwrap();
            let accepted = estimate == json!(-80);
            assert_eq!(report.exported_wifi, u64::from(accepted));
            assert_eq!(report.exported_estimated_wifi, u64::from(accepted));
            if !accepted {
                assert_eq!(report.skipped["missing_or_invalid_signal"], 1);
            }
            // Legacy records with no normalized fields use the same retained evidence.
            let mut legacy = normalized.clone();
            for key in [
                "signal_strength_dbm",
                "signal_strength_validation",
                "signal_strength_calibration",
                "signal_strength_basis",
            ] {
                legacy.as_object_mut().unwrap().remove(key);
            }
            assert_eq!(eligible(&record(legacy)).is_ok(), accepted);
            if accepted {
                let row = eligible(&record(normalized.clone())).unwrap();
                assert_eq!((row.channel, row.frequency, row.rssi), (1, 2412, -80));
                assert_eq!(row.address, "02:00:00:00:00:01");
                let csv_bytes = std::fs::read(f.0.join("out.csv")).unwrap();
                let first_line = csv_bytes.iter().position(|&b| b == b'\n').unwrap() + 1;
                let mut csv = csv::Reader::from_reader(&csv_bytes[first_line..]);
                let csv_row = csv.records().next().unwrap().unwrap();
                assert_eq!(
                    (&csv_row[0], &csv_row[4], &csv_row[5], &csv_row[6]),
                    ("02:00:00:00:00:01", "1", "2412", "-80")
                );
                let mut five_ghz = normalized.clone();
                five_ghz["receive_channel"] = json!(36);
                five_ghz["advertised_channel"] = Value::Null;
                let five = eligible(&record(five_ghz)).unwrap();
                assert_eq!((five.channel, five.frequency), (36, 5180));
                for (advertised, expected_frequency) in [(6, 2437), (14, 2484), (177, 5885)] {
                    let mut off_channel = normalized.clone();
                    off_channel["advertised_channel"] = json!(advertised);
                    let row = eligible(&record(off_channel)).unwrap();
                    assert_eq!(
                        (row.channel, row.frequency),
                        (advertised, expected_frequency)
                    );
                }

                for (key, bad) in [
                    ("signal_strength_dbm", json!(-70)),
                    ("rssi_validated", json!(true)),
                    ("full_calibration", json!(true)),
                    ("rssi_estimate_basis", json!("unknown")),
                    ("bssid", json!("01:00:00:00:00:01")),
                    ("receive_channel", json!(0)),
                    ("advertised_channel", json!(0)),
                    ("receiver_location", Value::Null),
                    ("rssi_available", json!(false)),
                    ("advertisement", json!({"rssi_available":false})),
                ] {
                    let mut invalid = normalized.clone();
                    invalid[key] = bad;
                    assert!(
                        eligible(&record(invalid)).is_err(),
                        "accepted invalid {key}"
                    );
                }
            }
        }
    }
    #[test]
    fn streams_multiple_pages_and_reports_skips_without_overwriting() {
        let f = Fixture::new();
        let mut records = vec![payload(); 205];
        let mut invalid = payload();
        invalid["rssi"] = Value::Null;
        records.push(invalid);
        records.push(json!({"type":"scanner_health"}));
        let run = setup(&f, RecordingMode::Live, true, records);
        let output = f.0.join("out.csv");
        let result = database(&f.0.join("db.sqlite"), &run, &output).unwrap();
        assert_eq!(result.records_examined, 207);
        assert_eq!(result.exported_wifi, 205);
        assert_eq!(result.skipped["missing_or_invalid_signal"], 1);
        assert_eq!(result.skipped["unsupported_record_type"], 1);
        let bytes = std::fs::read(&output).unwrap();
        let start = bytes.iter().position(|&b| b == b'\n').unwrap() + 1;
        let mut csv = csv::Reader::from_reader(&bytes[start..]);
        let rows = csv.records().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(rows.len(), 205);
        assert_eq!(&rows[0][1], "comma, quote\"\nand newline");
        assert!(database(&f.0.join("db.sqlite"), &run, &output).is_err());
        assert_eq!(std::fs::read(&output).unwrap(), bytes);
        assert!(!std::fs::read_dir(&f.0).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".partial")));
    }
    #[test]
    fn nonterminal_and_replayed_runs_leave_no_output() {
        for (mode, finished) in [
            (RecordingMode::Live, false),
            (RecordingMode::Replay, true),
            (RecordingMode::Import, true),
        ] {
            let f = Fixture::new();
            let run = setup(&f, mode, finished, vec![payload()]);
            let output = f.0.join("out.csv");
            assert!(database(&f.0.join("db.sqlite"), &run, &output).is_err());
            assert!(!output.exists());
        }
    }
    #[test]
    fn atomic_publish_does_not_replace_newly_created_destination() {
        let f = Fixture::new();
        let output = f.0.join("out.csv");
        let d = Destination::new(&output).unwrap();
        std::fs::write(&output, b"existing").unwrap();
        assert!(d.publish(&output).is_err());
        drop(d);
        assert_eq!(std::fs::read(output).unwrap(), b"existing");
    }
    #[test]
    fn corrupt_page_fails_instead_of_repeating_or_silently_truncating() {
        let f = Fixture::new();
        let path = f.0.join("out");
        let d = Destination::new(&path).unwrap();
        let run = Run {
            id: "fixture".into(),
            state: "finished".into(),
            mode: "live".into(),
            started_at_us: 1,
            ended_at_us: Some(2),
            record_count: 1,
            config: json!({}),
        };
        let mut e = Export::new(&d.file, &run).unwrap();
        assert!(e
            .page(RecordPage {
                records: vec![],
                next_after: 0,
                has_more: true
            })
            .is_err());
        assert!(e.finish().is_err());
        assert!(!path.exists());
    }
    #[tokio::test]
    async fn service_export_requests_only_selected_run_pages_and_cleans_up_on_failure() {
        struct Fake {
            calls: Vec<(String, i64)>,
            fail: bool,
        }
        impl History for Fake {
            async fn runs(&mut self, before: Option<String>) -> io::Result<RunPage> {
                assert!(before.is_none());
                Ok(RunPage {
                    runs: vec![Run {
                        id: "selected".into(),
                        state: "failed".into(),
                        mode: "live".into(),
                        started_at_us: 1,
                        ended_at_us: Some(2),
                        record_count: 2,
                        config: json!({}),
                    }],
                    next_before: Some("selected".into()),
                    has_more: false,
                })
            }
            async fn records(&mut self, id: &str, after: i64) -> io::Result<RecordPage> {
                self.calls.push((id.into(), after));
                if self.fail && after == 1 {
                    return Err(io::Error::other("fixture page failure"));
                }
                let mut r = record(payload());
                r.cursor = after + 1;
                Ok(RecordPage {
                    records: vec![r],
                    next_after: after + 1,
                    has_more: after == 0,
                })
            }
        }
        for fail in [false, true] {
            let f = Fixture::new();
            let out = f.0.join("out.csv");
            let mut history = Fake {
                calls: vec![],
                fail,
            };
            let result = service_from(&mut history, "selected", &out).await;
            assert_eq!(
                history.calls,
                vec![("selected".into(), 0), ("selected".into(), 1)]
            );
            if fail {
                assert!(result.is_err());
                assert!(!out.exists());
                assert_eq!(std::fs::read_dir(&f.0).unwrap().count(), 0);
            } else {
                assert_eq!(result.unwrap().exported_wifi, 2);
            }
        }
    }
    fn history_run(id: &str, at: i64) -> Run {
        Run {
            id: id.into(),
            state: "finished".into(),
            mode: "live".into(),
            started_at_us: at,
            ended_at_us: Some(at + 1),
            record_count: 0,
            config: json!({}),
        }
    }
    fn history_page(id: &str, at: i64, more: bool) -> RunPage {
        RunPage {
            runs: vec![history_run(id, at)],
            next_before: Some(id.into()),
            has_more: more,
        }
    }
    #[test]
    fn run_cursor_checks_order_ties_and_continuation_integrity() {
        let mut cursor = RunCursor::default();
        cursor.advance(&history_page("a", 30, true)).unwrap();
        cursor.advance(&history_page("z", 20, true)).unwrap();
        cursor.advance(&history_page("y", 20, true)).unwrap();
        for page in [
            history_page("z", 20, true), // Equal timestamp must decrease ID.
            history_page("x", 21, true), // Older ID cannot hide newer time.
            history_page("y", 19, true), // Repeated cursor even with altered time.
            RunPage {
                next_before: None,
                ..history_page("x", 19, true)
            },
            RunPage {
                next_before: Some("other".into()),
                ..history_page("x", 19, true)
            },
            RunPage {
                runs: vec![],
                next_before: Some("y".into()),
                has_more: true,
            },
        ] {
            assert!(cursor.advance(&page).is_err());
            assert_eq!(cursor.before(), Some("y"));
        }
        cursor
            .advance(&RunPage {
                runs: vec![],
                next_before: Some("y".into()),
                has_more: false,
            })
            .unwrap();
    }
    #[tokio::test]
    async fn service_history_follows_time_then_id_across_four_pages() {
        struct Fake {
            page: usize,
        }
        impl History for Fake {
            async fn runs(&mut self, before: Option<String>) -> io::Result<RunPage> {
                let rows = [("a", 30), ("z", 20), ("y", 20), ("selected", 10)];
                assert_eq!(
                    before.as_deref(),
                    self.page.checked_sub(1).map(|i| rows[i].0)
                );
                let (id, at) = rows[self.page];
                self.page += 1;
                Ok(history_page(id, at, self.page < rows.len()))
            }
            async fn records(&mut self, id: &str, after: i64) -> io::Result<RecordPage> {
                assert_eq!((id, after), ("selected", 0));
                Ok(RecordPage {
                    records: vec![],
                    next_after: 0,
                    has_more: false,
                })
            }
        }
        let f = Fixture::new();
        let mut client = Fake { page: 0 };
        assert_eq!(
            service_from(&mut client, "selected", &f.0.join("out.csv"))
                .await
                .unwrap()
                .records_examined,
            0
        );
        assert_eq!(client.page, 4);
    }
    #[test]
    fn database_history_follows_time_then_id_across_three_pages() {
        let f = Fixture::new();
        let db = f.0.join("history.sqlite");
        drop(Store::open(&db).unwrap());
        let connection = rusqlite::Connection::open(&db).unwrap();
        // Page one has lexically smaller IDs than page two. Page two and three
        // share a timestamp and must then use descending ID as the tie breaker.
        for (base, at, count) in [(0_u32, 30, 100), (1000, 20, 101)] {
            for n in 0..count {
                connection.execute("INSERT INTO runs(id,state,mode,started_at_us,ended_at_us,config_json) VALUES(?1,'finished','live',?2,?3,'{}')",
                    rusqlite::params![format!("{:032x}", base+n), at, at+1]).unwrap();
            }
        }
        drop(connection);
        let reader = Reader::open(&db).unwrap();
        let first = reader.run_page(None, 100).unwrap();
        let second = reader.run_page(first.next_before.as_deref(), 100).unwrap();
        assert!(second.next_before > first.next_before);
        let target = format!("{:032x}", 1000);
        let third = reader.run_page(second.next_before.as_deref(), 100).unwrap();
        assert_eq!(third.runs[0].id, target);
        assert_eq!(
            third.runs[0].started_at_us,
            second.runs.last().unwrap().started_at_us
        );
        assert_eq!(
            database(&db, &target, &f.0.join("out.csv"))
                .unwrap()
                .records_examined,
            0
        );
    }
    #[test]
    fn cli_exposes_local_and_service_export_without_capture_flags() {
        use clap::Parser;
        let direct = crate::Args::try_parse_from([
            "airhound-hostd",
            "export-wigle",
            "--database",
            "saved.sqlite",
            "--run-id",
            "selected",
            "--output",
            "out.csv",
        ])
        .unwrap();
        assert!(matches!(
            direct.command,
            Some(crate::DiscoveryCommand::ExportWigle { .. })
        ));
        let service = crate::Args::try_parse_from([
            "airhound-hostd",
            "client",
            "--socket",
            "private.sock",
            "export-wigle",
            "--run-id",
            "selected",
            "--output",
            "out.csv",
        ])
        .unwrap();
        assert!(matches!(
            service.command,
            Some(crate::DiscoveryCommand::Client {
                command: crate::service_cli::ClientCommand::ExportWigle { .. },
                ..
            })
        ));
        assert!(crate::Args::try_parse_from([
            "airhound-hostd",
            "export-wigle",
            "--database",
            "saved.sqlite",
            "--output",
            "out.csv"
        ])
        .is_err());
    }
    #[test]
    fn submillisecond_future_or_stale_location_is_not_rounded_into_validity() {
        let mut p = payload();
        p["receiver_location"]["fix_time"] = json!("2026-01-01T00:00:01.000001Z");
        p["receiver_location"]["fix_age_ms"] = json!(0);
        assert_eq!(
            eligible(&record(p)).err(),
            Some("stale_or_inconsistent_location")
        );
        let mut p = payload();
        p["receiver_location"]["fix_time"] = json!("2025-12-31T23:59:55.999999Z");
        p["receiver_location"]["fix_age_ms"] = json!(5000);
        assert!(eligible(&record(p)).is_err());
        let mut r = record(payload());
        r.received_at_us = 1_767_225_600_999_999;
        assert!(eligible(&r).is_err());
    }
    #[test]
    fn fractional_producer_fix_age_retains_its_floor_without_requiring_whole_seconds() {
        let mut p = payload();
        p["receiver_location"]["associated_at"] = json!("2026-01-01T00:00:01.123456Z");
        p["receiver_location"]["fix_time"] = json!("2026-01-01T00:00:00.000001Z");
        p["receiver_location"]["fix_age_ms"] = json!(1123);
        assert!(eligible(&record(p)).is_ok());
    }
    fn firmware_fixture() -> Value {
        let parsed=airhound_hostd::device_stream::parse(br#"{"type":"ble","mac":"C1:00:00:00:00:02","name":"fixture","rssi":-61,"mfr":76,"uuid":"0xFEAA","ts":55,"match":[]}"#).unwrap().unwrap();
        let mut p = parsed.output(
            &airhound::filter::FilterConfig::default(),
            &airhound::mac_index::MacIndex::from_defaults(),
        );
        p["receiver_location"] = payload()["receiver_location"].clone();
        p
    }
    #[test]
    fn actual_firmware_summary_exports_mac_and_mfr_with_retained_provenance() {
        let p = firmware_fixture();
        let row = eligible(&record(p.clone())).unwrap();
        assert_eq!(row.address, "C1:00:00:00:00:02");
        assert_eq!(row.manufacturer, 76);
        assert_eq!(row.rssi, -61);
        let f = Fixture::new();
        let run = setup(&f, RecordingMode::Live, true, vec![p]);
        let out = f.0.join("out.csv");
        assert_eq!(
            database(&f.0.join("db.sqlite"), &run, &out)
                .unwrap()
                .exported_ble,
            1
        );
        let text = std::fs::read_to_string(out).unwrap();
        assert!(text.contains(",76,BLE\n"));
    }
    #[test]
    fn firmware_aliases_require_normalized_provenance_and_consistent_validated_producer() {
        for field in [
            "transport",
            "identity_scope",
            "payload_completeness",
            "timestamp_basis",
            "address_type",
            "connection_generation",
            "boot_generation",
            "producer_record",
        ] {
            let mut p = firmware_fixture();
            p.as_object_mut().unwrap().remove(field);
            assert!(eligible(&record(p)).is_err(), "{field}");
        }
        let mut p = firmware_fixture();
        p["mfr"] = json!(77);
        assert_eq!(
            eligible(&record(p)).err(),
            Some("inconsistent_firmware_summary")
        );
        let mut p = firmware_fixture();
        p["producer_record"]["rssi"] = json!(999);
        assert_eq!(
            eligible(&record(p)).err(),
            Some("unsupported_address_provenance")
        );
        let mut p = firmware_fixture();
        p["receiver_location"] = Value::Null;
        assert_eq!(eligible(&record(p)).err(), Some("missing_location"));
    }
    fn packet_fixture() -> Value {
        let mut packet = crate::ble_packet::tests::packet(&[4, 0xff, 76, 0, 1]);
        packet.source_id = "sniffle:/dev/fixture-port".into();
        packet.advertisement.as_mut().unwrap().receiver_id = Some(packet.source_id.clone());
        packet.generation = 1;
        packet.sequence = 2;
        let mut p = serde_json::to_value(packet).unwrap();
        p["type"] = json!("ble_packet_observation");
        p["schema_version"] = json!(1);
        p["identity_scope"] = json!("ble_air_address");
        let mut bytes = Vec::new();
        let source = crate::session_runtime::EventSource::fixture("fixture", 2);
        let mut writer = crate::session_runtime::SourceWriter::new(&mut bytes, Some(&source));
        writer.receiver_location = Some(payload()["receiver_location"].clone());
        crate::observation::write_json(&mut writer, &p).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }
    #[test]
    fn production_decoded_live_packet_exports_with_processing_time_gps() {
        let p = packet_fixture();
        assert_ne!(p["source_id"], p["session_source"]["receiver_id"]);
        assert_eq!(p["advertisement"]["receiver_id"], p["source_id"]);
        let row = eligible(&record(p.clone())).unwrap();
        assert_eq!(row.manufacturer, 76);
        assert_eq!(row.seen, "2026-01-01 00:00:01");
        assert_ne!(p["captured_at_us"].as_u64(), Some(1_767_225_601_000_000));
        let f = Fixture::new();
        let run = setup(&f, RecordingMode::Live, true, vec![p]);
        let out = f.0.join("packet.csv");
        assert_eq!(
            database(&f.0.join("db.sqlite"), &run, &out)
                .unwrap()
                .exported_ble,
            1
        );
    }
    #[test]
    fn complete_packet_without_advertisement_is_reported_separately() {
        let mut p = packet_fixture();
        p["packet_completeness"] = json!("complete_packet");
        p["advertisement"] = Value::Null;
        assert_eq!(eligible(&record(p)).err(), Some("no_decoded_advertisement"));
    }
    #[test]
    fn packet_export_rejects_replay_incomplete_crc_address_and_signal_uncertainty() {
        for (key, value) in [
            ("replay", json!(true)),
            ("replay", Value::Null),
            ("schema_version", json!(2)),
            ("source_id", json!("other")),
            ("session_source", Value::Null),
            ("crc", json!("unknown")),
            ("crc", json!("invalid")),
            ("packet_completeness", json!("extended_chain_incomplete")),
            ("packet_completeness", json!("complete_packet")),
            ("address", Value::Null),
            ("address_type", json!("unknown")),
            ("rssi", Value::Null),
            ("captured_len", json!(1)),
            ("access_address", json!(0)),
            ("receiver_location", Value::Null),
        ] {
            let mut p = packet_fixture();
            p[key] = value;
            assert!(eligible(&record(p)).is_err(), "{key}");
        }
        for (key, value) in [
            ("receiver_id", json!("sniffle:/dev/other-port")),
            ("provenance", json!("os_properties")),
            ("freshness", json!("aggregate")),
            ("completeness", json!("incomplete")),
            ("rssi_available", json!(false)),
            ("capacity", json!({"truncated_payloads":1})),
        ] {
            let mut p = packet_fixture();
            p["advertisement"][key] = value;
            assert!(eligible(&record(p)).is_err(), "{key}");
        }
        let mut p = packet_fixture();
        p["receiver_location"]["host_fix_age_ms"] = json!(5001);
        assert_eq!(
            eligible(&record(p)).err(),
            Some("stale_or_inconsistent_location")
        );
    }
    #[test]
    fn packet_session_identity_remains_scoped_without_conflating_transport_identity() {
        let mut r = record(packet_fixture());
        r.source_id = "other-session-receiver".into();
        assert_eq!(eligible(&r).err(), Some("unsupported_packet_provenance"));
        for id in ["sniffle:", "native:fixture", "sniffle:bad\nport"] {
            let mut p = packet_fixture();
            p["source_id"] = json!(id);
            p["advertisement"]["receiver_id"] = json!(id);
            assert!(eligible(&record(p)).is_err());
        }
    }
}
