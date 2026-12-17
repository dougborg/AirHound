//! Explicit firmware UART owner. Pause drains/discards observations while retaining
//! the port; it does not stop the device's autonomous radios or toggle its pins.
use crate::{
    control::ScanControl,
    health::{Phase, Scanner},
    observation::ScanEvent,
    receiver::{Feature, Receiver},
};
use airhound::ble_plan::Plan;
use airhound_hostd::device_stream::{self, Kind, MAX_LINE};
use serde_json::{json, Value};
use std::{
    hash::{BuildHasher, RandomState},
    io,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::mpsc,
};
use tokio_serial::SerialPortBuilderExt;

const CAPABILITY: &[u8] = b"INFO - AirHound BLE control v1";
const CAPABILITY_WAIT: Duration = Duration::from_secs(10);
const WRITE_WAIT: Duration = Duration::from_secs(1);
const ACK_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    Capability,
    DisconnectedBeforeWrite,
    Write,
    Ack,
}

#[derive(Default)]
struct Stats {
    plan: Option<Plan>,
    pending: Option<Pending>,
    token: u32,
    unconfirmed_discarded: u64,
    incompatible_ble: u64,
    records: u64,
    host_drops: u64,
    malformed: u64,
    oversized: u64,
    paused_discarded: u64,
    reconnects: u64,
    connection: u64,
    boot: u64,
    uptime: Option<u32>,
    producer: Option<Value>,
    ble: Option<device_stream::BleHealth>,
    unconfirmed_retune: Option<device_stream::BleHealth>,
    scanning: Option<bool>,
}
impl Stats {
    fn transport_error(&mut self, error: io::Error) -> io::Error {
        if self.pending == Some(Pending::Capability) {
            self.pending = Some(Pending::DisconnectedBeforeWrite);
        }
        error
    }

    fn made_progress(&self, before: u64) -> bool {
        // Unconfirmed startup records must not reset the reconnect budget.
        self.pending.is_none() && self.records > before
    }

    fn negotiation_failed(&self) -> bool {
        matches!(
            self.pending,
            Some(Pending::Capability | Pending::Write | Pending::Ack)
        )
    }

    fn rearm(
        &mut self,
        control: &ScanControl,
        mut deadline: std::pin::Pin<&mut tokio::time::Sleep>,
    ) -> io::Result<()> {
        self.unconfirmed_retune = None;
        if self.pending == Some(Pending::Ack) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "AirHound reset before BLE plan acknowledgement",
            ));
        }
        if self.uptime.take().is_some() || self.pending.is_none() {
            self.boot += 1;
        }
        self.producer = None;
        self.ble = None;
        self.scanning = None;
        control.clear_producer_identity();
        // Repeated resets before acknowledgement cannot extend the timeout.
        if self.pending.is_none() {
            deadline
                .as_mut()
                .reset(tokio::time::Instant::now() + CAPABILITY_WAIT);
        }
        self.pending = Some(Pending::Capability);
        Ok(())
    }

    fn status(&self, state: &str) -> ScanEvent {
        let mut status = json!({
            "type":"airhound_serial_status", "schema_version":1, "state":state,
            "records":self.records, "host_dropped_records":self.host_drops,
            "malformed_records":self.malformed,"oversized_lines":self.oversized,
            "paused_discarded_records":self.paused_discarded,"reconnect_attempts":self.reconnects,
            "connection_generation":self.connection,"boot_generation":self.boot,
            "producer_counters":self.producer,"ble":self.ble,"radio_loss":"unknown",
            "pause_scope":"host_ingestion_only", "device_radios_controlled":false
        });
        if self.plan.is_some() {
            let disconnected = matches!(state, "reconnecting" | "failed" | "stopped");
            status["device_radios_controlled"] = json!(!disconnected && self.pending.is_none());
            status["ble_plan_state"] = json!(match self.pending {
                None if disconnected => "disconnected",
                Some(Pending::Capability) => "awaiting_capability",
                Some(Pending::DisconnectedBeforeWrite) => "disconnected",
                Some(Pending::Write) => "writing",
                Some(Pending::Ack) => "awaiting_ack",
                None => "acknowledged",
            });
            if let Some(failure) = &self.unconfirmed_retune {
                status["unconfirmed_retune_failure"] = json!(failure);
            }
            status["unconfirmed_discarded_records"] = json!(self.unconfirmed_discarded);
            status["incompatible_ble_records"] = json!(self.incompatible_ble);
        }
        ScanEvent::FirmwareStatus(status)
    }
}
// Firmware diagnostics and observations use separate queues, so a report
// from the previous scan plan can arrive after the new acknowledgement.
fn accepts_ble(plan: Plan, record: &Value) -> bool {
    let Some(channel) = record.get("configured_scan_channel") else {
        return plan == Plan::Automatic;
    };
    // The serial parser accepts only integer channels 37..=39.
    let Some(channel) = channel.as_u64() else {
        return false;
    };
    match plan {
        Plan::Automatic => false,
        Plan::Fixed(expected) => channel == u64::from(expected),
        Plan::Rotating { channels, len, .. } => channels
            .iter()
            .take(usize::from(len))
            .any(|&allowed| channel == u64::from(allowed)),
    }
}

fn health(control: &ScanControl, phase: Phase, reason: &'static str) {
    control.set_health(Scanner::Wifi, phase, reason);
    control.set_health(Scanner::Ble, phase, reason);
}

fn project_ble(
    control: &ScanControl,
    ble: &device_stream::BleHealth,
    scanning: bool,
    enabled: bool,
) {
    use device_stream::BleState;
    // Pausing host ingestion cannot hide a failure of the autonomous radio.
    if !enabled && ble.state != BleState::Failed {
        control.set_health(
            Scanner::Ble,
            Phase::Paused,
            "serial_ingestion_paused_device_continues",
        );
        return;
    }
    if !scanning && ble.state != BleState::Failed {
        control.set_health(Scanner::Ble, Phase::Paused, "firmware_scanning_disabled");
        return;
    }
    let (phase, reason) = match ble.state {
        BleState::Initializing => (Phase::Initializing, "firmware_ble_initializing"),
        BleState::Running => (Phase::Running, "firmware_ble_running"),
        BleState::Failed => (Phase::Unavailable, ble.failure_reason()),
    };
    control.set_health(Scanner::Ble, phase, reason);
}

pub async fn scan(
    port: &str,
    baud: u32,
    tx: mpsc::Sender<ScanEvent>,
    control: ScanControl,
    plan: Option<Plan>,
) -> io::Result<()> {
    // Coordinate with every updated AirHound serial source before opening UART.
    // Keep the guard across pause/recovery; the transport closes before release.
    let _lease = airhound_hostd::serial_lease::acquire(port)
        .inspect_err(|_| {
            health(
                &control,
                Phase::Unavailable,
                crate::health::ReceiverFailure::SerialTransport.reason(),
            );
        })
        .map_err(|error| crate::health::ReceiverFailure::SerialTransport.wrap(error))?;
    let mut state = control.subscribe();
    let mut stats = Stats {
        plan,
        pending: plan.map(|_| Pending::Capability),
        // Correlate responses across reconnects and process restarts. This is
        // a freshness token, not authentication of the attached device.
        token: RandomState::new().hash_one(port) as u32,
        ..Stats::default()
    };
    let mut failures = 0;
    loop {
        if state.borrow().shutdown || tx.is_closed() {
            break;
        }
        // This explicit source may reset some UART-bridged boards on open.
        // No bootloader handshake, DTR/RTS manipulation or sound command.
        let opened = tokio_serial::new(port, baud).open_native_async();
        let result = match opened {
            Ok(mut serial) => {
                // serialport opens exclusively by default (TIOCEXCL + advisory lock).
                stats.connection += 1;
                stats.boot += 1;
                stats.uptime = None;
                stats.producer = None;
                stats.ble = None;
                stats.unconfirmed_retune = None;
                stats.scanning = None;
                control.set_receiver(Receiver {
                    firmware: None,
                    producer_identity: None,
                    external_identity: None,
                    bridge_identity: None,
                    bridge_status: None,
                    backend: "airhound_serial",
                    adapter_id: port.into(),
                    adapter_info: "AirHound firmware identity pending status".into(),
                    controller_address: None,
                    selection: "explicit",
                    availability: "initializing",
                    scan_configuration: if plan.is_some() {
                        "ble_plan_requested"
                    } else {
                        "device_managed"
                    },
                    extended_advertising: Feature::default(),
                    coded_rx: Feature::default(),
                    controller_phy: None,
                    capability_query: "firmware_reported",
                });
                let before = stats.records;
                let result = consume(&mut serial, port, &tx, &control, &mut stats).await;
                if stats.negotiation_failed() {
                    if let Err(error) = result {
                        control.clear_producer_identity();
                        control.set_receiver_availability("unavailable");
                        health(&control, Phase::Unavailable, "serial_ble_plan_unconfirmed");
                        let _ = tx.try_send(stats.status("failed"));
                        return Err(crate::health::ReceiverFailure::SerialTransport.wrap(error));
                    }
                }
                if stats.made_progress(before) {
                    failures = 0;
                }
                result
            }
            Err(error) => Err(io::Error::other(error)),
        };
        if state.borrow().shutdown || tx.is_closed() {
            break;
        }
        failures += 1;
        if failures >= 10 || stats.connection == 0 {
            control.clear_producer_identity();
            control.set_receiver_availability("unavailable");
            let _ = tx.send(stats.status("failed")).await;
            let error = result.err().unwrap_or_else(|| {
                io::Error::new(io::ErrorKind::UnexpectedEof, "serial stream ended")
            });
            let cause = if crate::health::ReceiverFailure::from_error(&error)
                == crate::health::ReceiverFailure::SerialNoRecords
            {
                crate::health::ReceiverFailure::SerialNoRecords
            } else {
                crate::health::ReceiverFailure::SerialTransport
            };
            health(&control, Phase::Unavailable, cause.reason());
            return Err(cause.wrap(error));
        }
        control.clear_producer_identity();
        stats.reconnects += 1;
        health(&control, Phase::Unavailable, "serial_reconnecting");
        control.set_receiver_availability("reconnecting");
        let _ = tx.send(stats.status("reconnecting")).await;
        tokio::select! {_=tokio::time::sleep(Duration::from_secs(2))=>{},_=state.changed()=>{},_=tx.closed()=>break}
    }
    control.clear_producer_identity();
    health(
        &control,
        Phase::Stopped,
        "serial_transport_closed_device_may_continue",
    );
    control.set_receiver_availability("stopped");
    let _ = tx.send(stats.status("stopped")).await;
    Ok(())
}

async fn consume<R: AsyncRead + AsyncWrite + Unpin>(
    input: &mut R,
    port: &str,
    tx: &mpsc::Sender<ScanEvent>,
    control: &ScanControl,
    stats: &mut Stats,
) -> io::Result<()> {
    stats.pending = stats.plan.map(|_| Pending::Capability);
    let mut state = control.subscribe();
    if state.borrow().shutdown || tx.is_closed() {
        return Ok(());
    }
    // A reconnect can begin while already paused; watch::changed does not emit
    // the subscription's initial value, so publish that state before reading.
    let enabled = state.borrow().enabled;
    health(
        control,
        if enabled {
            Phase::Initializing
        } else {
            Phase::Paused
        },
        if enabled {
            "firmware_status_pending"
        } else {
            "serial_ingestion_paused_device_continues"
        },
    );
    control.set_receiver_availability(if enabled { "initializing" } else { "paused" });
    let mut line = Vec::with_capacity(MAX_LINE);
    let mut discard = false;
    let mut boundary = false;
    let mut bytes = [0u8; 1024];
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let idle = tokio::time::sleep(Duration::from_secs(60));
    tokio::pin!(idle);
    let deadline = tokio::time::sleep(CAPABILITY_WAIT);
    tokio::pin!(deadline);
    loop {
        let count = tokio::select! {
            biased;
            _=tx.closed()=>return Ok(()),
            _=&mut deadline, if stats.pending.is_some()=>return Err(io::Error::new(
                io::ErrorKind::TimedOut, if stats.pending == Some(Pending::Capability) {
                    "AirHound BLE control capability not received"
                } else {
                    "AirHound BLE plan acknowledgement not received"
                }
            )),
            _=state.changed()=>{
                let current=*state.borrow_and_update();
                if current.shutdown{return Ok(());}
                // Keep boot banners, status and control framing intact across a
                // pause while still dropping any observation at the boundary.
                if stats.plan.is_some() { boundary = true; }
                else { line.clear(); discard = true; }
                health(control,if current.enabled{Phase::Initializing}else{Phase::Paused},if current.enabled{"serial_waiting_for_records"}else{"serial_ingestion_paused_device_continues"});
                if let Some(ble) = &stats.ble { project_ble(control, ble, stats.scanning.unwrap_or(true), current.enabled); }
                control.set_receiver_availability(if current.enabled{"initializing"}else{"paused"});
                let update = stats.status(if current.enabled{"resuming"}else{"paused"});
                if stats.pending.is_some() { let _ = tx.try_send(update); }
                else { let _ = tx.send(update).await; }
                continue;
            },
            _=&mut idle=>return Err(crate::health::ReceiverFailure::SerialNoRecords.wrap(io::Error::new(io::ErrorKind::TimedOut,"no AirHound firmware records for 60 seconds; check port, baud and firmware"))),
            _=tick.tick()=>{let _=tx.try_send(stats.status(if state.borrow().enabled{"receiving"}else{"paused"}));continue;},
            result=input.read(&mut bytes)=>result.map_err(|e|stats.transport_error(e))?,
        };
        if count == 0 {
            return Err(stats.transport_error(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "AirHound serial disconnected",
            )));
        }
        for byte in &bytes[..count] {
            if *byte != b'\n' {
                if !discard {
                    if line.len() == MAX_LINE {
                        line.clear();
                        discard = true;
                        stats.oversized += 1;
                    } else {
                        line.push(*byte);
                    }
                }
                continue;
            }
            let crossed_boundary = std::mem::take(&mut boundary);
            if discard {
                discard = false;
                line.clear();
                continue;
            }
            if let Some(plan) = stats.plan {
                let raw = line.strip_suffix(b"\r").unwrap_or(&line);
                if raw.starts_with(b"INFO - AirHound v")
                    && raw.ends_with(b" starting on m5stickc_plus2")
                {
                    stats.rearm(control, deadline.as_mut())?;
                } else if raw == CAPABILITY && stats.pending == Some(Pending::Capability) {
                    stats.pending = Some(Pending::Write);
                } else if stats.pending == Some(Pending::Ack)
                    && raw == plan.ack(stats.token).as_bytes()
                {
                    stats.pending = None;
                    stats.unconfirmed_retune = None;
                    let _ = tx.try_send(stats.status("ble_plan_acknowledged"));
                }
            }
            let parsed = device_stream::parse(&line);
            line.clear();
            let mut record = match parsed {
                Ok(Some(r)) => r,
                Ok(None) => continue,
                Err(_) => {
                    stats.malformed += 1;
                    continue;
                }
            };
            idle.as_mut()
                .reset(tokio::time::Instant::now() + Duration::from_secs(60));
            stats.records += 1;
            let current = *state.borrow();
            if let Kind::Status { uptime, .. } = &record.kind {
                if stats.uptime.is_some_and(|old| *uptime < old) {
                    if stats.plan.is_some() {
                        stats.rearm(control, deadline.as_mut())?;
                    } else {
                        stats.boot += 1;
                        stats.producer = None;
                        stats.ble = None;
                        if current.enabled {
                            health(
                                control,
                                Phase::Initializing,
                                "firmware_new_boot_status_pending",
                            );
                        } else {
                            health(
                                control,
                                Phase::Paused,
                                "serial_ingestion_paused_device_continues",
                            );
                        }
                    }
                }
                stats.uptime = Some(*uptime);
            }
            if stats.pending.is_some() {
                // This could be a queued failure from an earlier owner. Keep
                // diagnostics separate from confirmed health and observations.
                if let Kind::Status { ble: Some(ble), .. } = &record.kind {
                    if ble.retune.is_some() {
                        stats.unconfirmed_retune = Some(ble.clone());
                    }
                }
                stats.unconfirmed_discarded += 1;
                continue;
            }
            if matches!(record.kind, Kind::Ble { .. })
                && stats
                    .plan
                    .is_some_and(|plan| !accepts_ble(plan, &record.value))
            {
                stats.incompatible_ble += 1;
                continue;
            }
            match &record.kind {
                Kind::Status {
                    board,
                    version,
                    scanning,
                    ble,
                    ..
                } => {
                    stats.scanning = Some(*scanning);
                    if let Some(ble) = ble {
                        stats.ble = Some(ble.clone());
                    }
                    if current.enabled && !scanning {
                        if stats.ble.is_none() {
                            // Legacy status described global scanning; retain
                            // its both-radio pause semantics when BLE is unknown.
                            health(control, Phase::Paused, "firmware_scanning_disabled");
                        } else {
                            control.set_health(
                                Scanner::Wifi,
                                Phase::Paused,
                                "firmware_scanning_disabled",
                            );
                        }
                    }
                    if let Some(ble) = &stats.ble {
                        project_ble(
                            control,
                            ble,
                            stats.scanning.unwrap_or(true),
                            current.enabled,
                        );
                    }
                    control.set_receiver(Receiver {
                        firmware: None,
                        external_identity: None,
                        bridge_identity: None,
                        bridge_status: None,
                        producer_identity: Some(crate::receiver::ProducerIdentity {
                            application: "AirHound",
                            version: version.clone(),
                            board: board.clone(),
                            evidence: "device_status",
                            connection_generation: stats.connection,
                            boot_generation: stats.boot,
                        }),
                        backend: "airhound_serial",
                        adapter_id: port.into(),
                        adapter_info: format!("AirHound {version} on {board} (reported)"),
                        controller_address: None,
                        selection: "explicit",
                        availability: if current.enabled {
                            "available"
                        } else {
                            "paused"
                        },
                        scan_configuration: if stats.plan.is_some() {
                            "ble_plan_requested"
                        } else {
                            "device_managed"
                        },
                        extended_advertising: Feature::default(),
                        coded_rx: Feature::default(),
                        controller_phy: None,
                        capability_query: "firmware_reported",
                    });
                }
                Kind::Stats => stats.producer = Some(record.value.clone()),
                _ => {}
            }
            record.connection_generation = stats.connection;
            record.boot_generation = stats.boot;
            if record.observation() && (!current.enabled || crossed_boundary) {
                stats.paused_discarded += 1;
                continue;
            }
            if record.observation() {
                // A queued BLE observation cannot erase an explicitly reported
                // firmware failure; recovery needs explicit status or a new boot.
                if !matches!(record.kind, Kind::Ble { .. })
                    || !stats
                        .ble
                        .as_ref()
                        .is_some_and(|ble| ble.state == device_stream::BleState::Failed)
                {
                    control.set_health(
                        if matches!(record.kind, Kind::Wifi { .. }) {
                            Scanner::Wifi
                        } else {
                            Scanner::Ble
                        },
                        Phase::Running,
                        if stats.plan.is_some() {
                            "serial_observations_received_ble_plan_acknowledged"
                        } else {
                            "serial_observations_received_device_managed"
                        },
                    );
                }
                control.set_receiver_availability("available");
                let event = ScanEvent::Firmware {
                    record,
                    generation: current.generation,
                };
                if let Err(error) = tx.try_send(event) {
                    if matches!(error, mpsc::error::TrySendError::Closed(_)) {
                        return Ok(());
                    }
                    stats.host_drops += 1;
                }
            } else {
                // Producer health/evidence remains visible during ingestion pause;
                // it is namespaced and never interpreted as current host control.
                let output = record.output(
                    &airhound::filter::FilterConfig::default(),
                    &airhound::mac_index::MacIndex::new(),
                );
                if let Err(error) = tx.try_send(ScanEvent::FirmwareStatus(output)) {
                    if matches!(error, mpsc::error::TrySendError::Closed(_)) {
                        return Ok(());
                    }
                    stats.host_drops += 1;
                }
            }
        }
        if let Some(plan) = stats.plan {
            if stats.pending.is_some() {
                health(control, Phase::Initializing, "serial_ble_plan_pending");
                control.set_receiver_availability("initializing");
            }
            if stats.pending == Some(Pending::Write) {
                // Defer the write until this read is drained. An acknowledgement
                // buffered alongside the capability cannot confirm a later request.
                stats.token = stats.token.wrapping_add(1);
                let command = plan.command(stats.token);
                let mut shutdown = state.clone();
                tokio::select! {
                    biased;
                    _ = tx.closed() => return Ok(()),
                    _ = shutdown.wait_for(|s| s.shutdown) => return Ok(()),
                    result = tokio::time::timeout(WRITE_WAIT, input.write_all(command.as_bytes())) => {
                        result.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "AirHound BLE plan write timed out"))??;
                    }
                }
                stats.pending = Some(Pending::Ack);
                deadline
                    .as_mut()
                    .reset(tokio::time::Instant::now() + ACK_WAIT);
            }
        }
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use std::future::Future;
    const WIFI:&[u8]=b"{\"type\":\"wifi\",\"mac\":\"02:00:00:00:00:01\",\"ssid\":\"test\",\"rssi\":-40,\"ch\":1,\"frame\":\"beacon\",\"ts\":1}\n";
    fn firmware_status(uptime: u32, ble: Option<Value>) -> Value {
        let mut status = json!({"type":"status","board":"fixture","version":"0.2.0","uptime":uptime,"scanning":true,"heap_free":3000});
        if let Some(ble) = ble {
            status["ble"] = ble;
        }
        status
    }

    async fn read_fixture(records: &[Value]) -> (ScanControl, Stats) {
        crate::test_support::manual_time(async {
            let bytes: Vec<u8> = records
                .iter()
                .flat_map(|value| format!("{value}\n").into_bytes())
                .collect();
            let mut input = tokio::io::join(bytes.as_slice(), tokio::io::sink());
            let (tx, _rx) = mpsc::channel(32);
            let control = ScanControl::new(true);
            let mut stats = Stats::default();
            let error = consume(&mut input, "fixture", &tx, &control, &mut stats)
                .await
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
            assert_eq!(stats.malformed, 0);
            (control, stats)
        })
        .await
    }

    async fn pending<F: std::future::Future>(mut future: std::pin::Pin<&mut F>) {
        assert!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(
                future.as_mut().poll(cx).is_pending()
            ))
            .await
        );
    }
    #[tokio::test(start_paused = true)]
    async fn only_pre_write_disconnects_can_reconnect_during_negotiation() {
        let (tx, _rx) = mpsc::channel(4);
        let control = ScanControl::new(true);
        let mut stats = Stats {
            plan: Some(Plan::Fixed(37)),
            ..Stats::default()
        };
        let (mut peer, mut port) = tokio::io::duplex(128);
        peer.write_all(WIFI).await.unwrap();
        drop(peer);
        let err = consume(&mut port, "fixture", &tx, &control, &mut stats)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        assert!(!stats.negotiation_failed());
        assert_eq!(stats.records, 1);
        assert!(!stats.made_progress(0));
        let (mut peer, mut port) = tokio::io::duplex(128);
        peer.write_all(b"INFO - AirHound BLE control v1\n")
            .await
            .unwrap();
        peer.shutdown().await.unwrap();
        let err = consume(&mut port, "fixture", &tx, &control, &mut stats)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        assert!(stats.negotiation_failed());
        assert_eq!(stats.token, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_during_open_skips_handshake() {
        let (_device, mut port) = tokio::io::duplex(64);
        let (tx, _rx) = mpsc::channel(1);
        let control = ScanControl::new(true);
        control.shutdown();
        let mut stats = Stats {
            plan: Some(Plan::Fixed(38)),
            ..Stats::default()
        };
        consume(&mut port, "fixture", &tx, &control, &mut stats)
            .await
            .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn only_explicit_plan_and_exact_capability_allow_writing() {
        for plan in [None, Some(Plan::Fixed(37))] {
            let (mut device, mut port) = tokio::io::duplex(4096);
            let (tx, _rx) = mpsc::channel(32);
            let control = ScanControl::new(true);
            let mut stats = Stats {
                plan,
                ..Stats::default()
            };
            let mut reader = Box::pin(consume(&mut port, "fixture", &tx, &control, &mut stats));
            device
                .write_all(
                    b"prefix INFO - AirHound BLE control v1\nINFO - AirHound BLE control v10\n",
                )
                .await
                .unwrap();
            device.write_all(WIFI).await.unwrap();
            if plan.is_none() {
                device
                    .write_all(b"INFO - AirHound BLE control v1\n")
                    .await
                    .unwrap();
            }
            pending(reader.as_mut()).await;
            pending(Box::pin(device.read_u8()).as_mut()).await;
            if plan.is_some() {
                tokio::time::advance(CAPABILITY_WAIT).await;
                let error = reader.await.unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::TimedOut);
                assert!(error.to_string().contains("capability"));
            } else {
                control.shutdown();
                reader.await.unwrap();
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stalled_control_write_has_a_deadline() {
        let (mut device, mut port) = tokio::io::duplex(64);
        // Fill only the outbound direction so the command cannot progress.
        port.write_all(&[0; 64]).await.unwrap();
        device
            .write_all(b"INFO - AirHound BLE control v1\n")
            .await
            .unwrap();
        let (tx, _rx) = mpsc::channel(32);
        let control = ScanControl::new(true);
        let mut stats = Stats {
            plan: Some(Plan::Automatic),
            ..Stats::default()
        };
        let mut reader = Box::pin(consume(&mut port, "fixture", &tx, &control, &mut stats));
        pending(reader.as_mut()).await;
        tokio::time::advance(WRITE_WAIT).await;
        let error = reader.await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("write timed out"));
    }

    #[tokio::test(start_paused = true)]
    async fn pending_retune_failure_is_isolated_and_cleared_on_ack_or_reboot() {
        for outcome in ["timeout", "ack", "reboot"] {
            let plan = Plan::Fixed(37);
            let (mut device, mut port) = tokio::io::duplex(4096);
            let (tx, mut rx) = mpsc::channel(32);
            let control = ScanControl::new(true);
            let mut stats = Stats {
                plan: Some(plan),
                ..Stats::default()
            };
            let mut reader = Box::pin(consume(&mut port, "fixture", &tx, &control, &mut stats));
            device
                .write_all(b"INFO - AirHound BLE control v1\n")
                .await
                .unwrap();
            pending(reader.as_mut()).await;
            let failure = json!({"state":"failed","reason":"scan_start_failed","retune":"disable_timeout","attempt":[2,38,37]});
            let record = firmware_status(15, Some(failure.clone()));
            device
                .write_all(format!("{record}\n").as_bytes())
                .await
                .unwrap();
            device.write_all(WIFI).await.unwrap();
            pending(reader.as_mut()).await;
            match outcome {
                "ack" => {
                    device
                        .write_all(format!("{}\n", plan.ack(1)).as_bytes())
                        .await
                        .unwrap();
                    pending(reader.as_mut()).await;
                    control.shutdown();
                    reader.await.unwrap();
                }
                "reboot" => {
                    device
                        .write_all(b"INFO - AirHound v0.3.0 starting on m5stickc_plus2\n")
                        .await
                        .unwrap();
                    assert_eq!(reader.await.unwrap_err().kind(), io::ErrorKind::Interrupted);
                }
                _ => {
                    tokio::time::advance(ACK_WAIT).await;
                    assert_eq!(reader.await.unwrap_err().kind(), io::ErrorKind::TimedOut);
                }
            }
            let ScanEvent::FirmwareStatus(status) = stats.status("stopped") else {
                unreachable!()
            };
            assert_eq!(
                status["unconfirmed_retune_failure"],
                if outcome == "timeout" {
                    failure
                } else {
                    Value::Null
                }
            );
            assert!(stats.ble.is_none());
            assert!(!std::iter::from_fn(|| rx.try_recv().ok())
                .any(|event| matches!(event, ScanEvent::Firmware { .. })));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn pending_command_requires_matching_ack_and_never_retries_on_timeout() {
        let plan = Plan::Fixed(37);
        let (mut device, mut port) = tokio::io::duplex(4096);
        let (tx, mut rx) = mpsc::channel(32);
        let control = ScanControl::new(true);
        let mut stats = Stats {
            plan: Some(plan),
            ..Stats::default()
        };
        let mut reader = Box::pin(consume(&mut port, "fixture", &tx, &control, &mut stats));
        // Even an exact line in the same read predates the host write.
        device
            .write_all(format!("INFO - AirHound BLE control v1\n{}\n", plan.ack(1)).as_bytes())
            .await
            .unwrap();
        pending(reader.as_mut()).await;
        let mut command = vec![0; plan.command(1).len()];
        device.read_exact(&mut command).await.unwrap();
        assert_eq!(command, plan.command(1).as_bytes());
        device
            .write_all(
                format!(
                    "{}\n{}\n{} extra\nINFO - AirHound BLE control v1\n",
                    plan.ack(2),
                    Plan::Fixed(38).ack(1),
                    plan.ack(1)
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        device.write_all(WIFI).await.unwrap();
        pending(reader.as_mut()).await;
        pending(Box::pin(device.read_u8()).as_mut()).await;
        tokio::time::advance(ACK_WAIT).await;
        let error = reader.await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("acknowledgement"));
        assert!(!std::iter::from_fn(|| rx.try_recv().ok())
            .any(|event| matches!(event, ScanEvent::Firmware { .. })));
    }

    #[tokio::test(start_paused = true)]
    async fn queued_ble_must_match_acknowledged_plan_even_after_reboot() {
        for (plan, expected) in [
            (Plan::Automatic, vec![None]),
            (Plan::Fixed(38), vec![Some(38)]),
            (
                Plan::rotation(&[37, 39], 1000).unwrap(),
                vec![Some(37), Some(39)],
            ),
        ] {
            let (mut device, mut port) = tokio::io::duplex(4096);
            let (tx, mut rx) = mpsc::channel(32);
            let control = ScanControl::new(true);
            let mut stats = Stats {
                plan: Some(plan),
                ..Stats::default()
            };
            let mut reader = Box::pin(consume(&mut port, "fixture", &tx, &control, &mut stats));
            for token in 1..=2 {
                device.write_all(b"INFO - AirHound v0.3.0 starting on m5stickc_plus2\nINFO - AirHound BLE control v1\n").await.unwrap();
                pending(reader.as_mut()).await;
                device
                    .write_all(format!("{}\n", plan.ack(token)).as_bytes())
                    .await
                    .unwrap();
                for channel in [None, Some(37), Some(38), Some(39)] {
                    let mut value = json!({"type":"ble","mac":"02:00:00:00:00:02","name":"fixture","rssi":-40,"mfr":0,"ts":1});
                    if let Some(channel) = channel {
                        value["configured_scan_channel"] = json!(channel);
                    }
                    device
                        .write_all(format!("{value}\n").as_bytes())
                        .await
                        .unwrap();
                }
                pending(reader.as_mut()).await;
                let channels = std::iter::from_fn(|| rx.try_recv().ok())
                    .filter_map(|event| match event {
                        ScanEvent::Firmware { record, .. } => {
                            Some(record.value["configured_scan_channel"].as_u64())
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                assert_eq!(channels, expected);
            }
            control.shutdown();
            reader.await.unwrap();
            let ScanEvent::FirmwareStatus(status) = stats.status("stopped") else {
                unreachable!()
            };
            assert_eq!(status["incompatible_ble_records"], 2 * (4 - expected.len()));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn confirmed_plan_rearms_after_startup_or_regressed_uptime() {
        let plan = Plan::Automatic;
        let (mut device, mut port) = tokio::io::duplex(4096);
        let (tx, mut rx) = mpsc::channel(32);
        let control = ScanControl::new(true);
        let mut stats = Stats {
            plan: Some(plan),
            ..Stats::default()
        };
        let mut reader = Box::pin(consume(&mut port, "fixture", &tx, &control, &mut stats));
        for token in 1..=3 {
            if token == 2 {
                device.write_all(b"INFO - AirHound v0.3.0").await.unwrap();
                pending(reader.as_mut()).await;
                control.store(false, std::sync::atomic::Ordering::Relaxed);
                pending(reader.as_mut()).await;
                device
                    .write_all(b" starting on m5stickc_plus2\n")
                    .await
                    .unwrap();
            } else if token == 3 {
                device
                    .write_all(format!("{}\n", firmware_status(1, None)).as_bytes())
                    .await
                    .unwrap();
            }
            device.write_all(WIFI).await.unwrap();
            device.write_all(b"INFO - AirHound BLE ").await.unwrap();
            pending(reader.as_mut()).await;
            pending(Box::pin(device.read_u8()).as_mut()).await;
            if token == 2 {
                assert!(control.health_message()["receiver"]["producer_identity"].is_null());
                assert_eq!(
                    control.health_message()["receiver"]["scan_configuration"],
                    "ble_plan_requested"
                );
                control.store(true, std::sync::atomic::Ordering::Relaxed);
                pending(reader.as_mut()).await;
            }
            device.write_all(b"control v1\r\n").await.unwrap();
            pending(reader.as_mut()).await;
            let mut command = vec![0; plan.command(token).len()];
            device.read_exact(&mut command).await.unwrap();
            assert_eq!(command, plan.command(token).as_bytes());
            device
                .write_all(format!("{}\n", plan.ack(token - 1)).as_bytes())
                .await
                .unwrap();
            device.write_all(WIFI).await.unwrap();
            device
                .write_all(
                    format!("{}\r\n{}\n", plan.ack(token), firmware_status(50, None)).as_bytes(),
                )
                .await
                .unwrap();
            device.write_all(WIFI).await.unwrap();
            pending(reader.as_mut()).await;
            let observations = std::iter::from_fn(|| rx.try_recv().ok())
                .filter(|event| matches!(event, ScanEvent::Firmware { .. }))
                .count();
            assert_eq!(observations, 1);
            assert_eq!(control.health().wifi.state, Phase::Running);
        }
        control.shutdown();
        reader.await.unwrap();
        assert_eq!(stats.boot, 2);
        assert!(stats.pending.is_none());
    }

    #[tokio::test]
    async fn explicit_ble_failure_does_not_fail_wifi_or_lose_to_queued_observations() {
        let wifi: Value = serde_json::from_slice(WIFI).unwrap();
        let ble = json!({"type":"ble","mac":"02:00:00:00:00:02","name":"fixture","rssi":-40,"mfr":0,"ts":1});
        let failed = firmware_status(
            20,
            Some(json!({"state":"failed","reason":"ingress_memory"})),
        );
        let (control, stats) = read_fixture(&[wifi.clone(), failed.clone(), ble.clone()]).await;
        assert_eq!(control.health().wifi.state, Phase::Running);
        assert_eq!(control.health().ble.state, Phase::Unavailable);
        assert_eq!(control.health().ble.reason, "firmware_ble_ingress_memory");
        assert!(matches!(
            stats.ble.unwrap().state,
            device_stream::BleState::Failed
        ));
        let (control, _) = read_fixture(&[wifi, ble, failed]).await;
        assert_eq!(control.health().wifi.state, Phase::Running);
        assert_eq!(control.health().ble.state, Phase::Unavailable);
    }

    #[tokio::test]
    async fn ble_recovery_requires_explicit_status_or_new_boot_not_missing_field() {
        let failed = firmware_status(
            20,
            Some(json!({"state":"failed","reason":"scan_start_failed"})),
        );
        let (control, _) = read_fixture(&[failed.clone(), firmware_status(21, None)]).await;
        assert_eq!(control.health().ble.state, Phase::Unavailable);
        let (control, _) = read_fixture(&[
            failed.clone(),
            firmware_status(22, Some(json!({"state":"running"}))),
        ])
        .await;
        assert_eq!(control.health().ble.state, Phase::Running);
        let (control, stats) = read_fixture(&[failed, firmware_status(1, None)]).await;
        assert_eq!(control.health().ble.state, Phase::Initializing);
        assert!(stats.ble.is_none());
        let (control, _) = read_fixture(&[firmware_status(1, None)]).await;
        assert_eq!(control.health().ble.state, Phase::Initializing);
    }

    #[tokio::test]
    async fn retune_failure_preserves_wifi_and_controller_evidence() {
        let ble = json!({"state":"failed","reason":"scan_start_failed","retune":"enable_failed","hci_status":12,"attempt":[1832,39,38]});
        let wifi = serde_json::from_slice(WIFI).unwrap();
        let (control, stats) = read_fixture(&[wifi, firmware_status(20, Some(ble.clone()))]).await;
        assert_eq!(control.health().wifi.state, Phase::Running);
        assert_eq!(
            control.health().ble.reason,
            "firmware_ble_retune_enable_failed"
        );
        assert_eq!(serde_json::to_value(stats.ble).unwrap(), ble);
    }

    #[tokio::test]
    async fn legacy_scanning_false_pauses_both_without_erasing_explicit_ble_failure() {
        let ble = json!({"type":"ble","mac":"02:00:00:00:00:02","name":"fixture","rssi":-40,"mfr":0,"ts":1});
        let mut stopped = firmware_status(20, None);
        stopped["scanning"] = json!(false);
        let (control, _) = read_fixture(&[ble, stopped.clone()]).await;
        assert_eq!(control.health().wifi.state, Phase::Paused);
        assert_eq!(control.health().ble.state, Phase::Paused);
        stopped["ble"] = json!({"state":"running"});
        let (control, _) = read_fixture(&[stopped.clone()]).await;
        assert_eq!(control.health().wifi.state, Phase::Paused);
        assert_eq!(control.health().ble.state, Phase::Paused);
        stopped["ble"] = json!({"state":"failed","reason":"ingress_mixed_read_mode"});
        let (control, _) = read_fixture(&[stopped]).await;
        assert_eq!(control.health().wifi.state, Phase::Paused);
        assert_eq!(
            control.health().ble.reason,
            "firmware_ble_ingress_mixed_read_mode"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn no_valid_records_timeout_has_typed_cause_at_deadline() {
        let (_writer, mut reader) = tokio::io::duplex(128);
        let (tx, _rx) = mpsc::channel(32);
        let control = ScanControl::new(true);
        let mut stats = Stats::default();
        let pending = consume(&mut reader, "fixture", &tx, &control, &mut stats);
        tokio::pin!(pending);
        assert!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(
                pending.as_mut().poll(cx).is_pending()
            ))
            .await
        );
        tokio::time::advance(Duration::from_millis(59_999)).await;
        assert!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(
                pending.as_mut().poll(cx).is_pending()
            ))
            .await
        );
        tokio::time::advance(Duration::from_millis(1)).await;
        let error = pending.await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(
            crate::health::ReceiverFailure::from_error(&error),
            crate::health::ReceiverFailure::SerialNoRecords
        );
    }
    #[tokio::test]
    async fn shared_lease_denies_reader_before_serial_open() {
        use std::os::fd::{FromRawFd, OwnedFd};
        let (mut master, mut slave) = (-1, -1);
        let mut name = [0i8; 128];
        assert_eq!(
            unsafe {
                libc::openpty(
                    &mut master,
                    &mut slave,
                    name.as_mut_ptr(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            },
            0
        );
        let (_master, _slave) =
            unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        let port = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) }
            .to_str()
            .unwrap();
        let lease = airhound_hostd::serial_lease::acquire(port).unwrap();
        let control = ScanControl::new(true);
        let (tx, mut rx) = mpsc::channel(16);
        let error = scan(port, 115200, tx, control.clone(), None)
            .await
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(
            crate::health::ReceiverFailure::from_error(&error),
            crate::health::ReceiverFailure::SerialTransport
        );
        assert_eq!(control.health().wifi.state, Phase::Unavailable);
        assert_eq!(control.health().ble.state, Phase::Unavailable);
        assert!(
            rx.recv().await.is_none(),
            "denied source must emit no producer records"
        );
        assert!(airhound_hostd::serial_lease::acquire(port).is_err());
        drop(lease);
        assert!(airhound_hostd::serial_lease::acquire(port).is_ok());
    }

    #[tokio::test]
    async fn reconnect_while_paused_preserves_both_health_states() {
        let (mut writer, mut reader) = tokio::io::duplex(8192);
        let (tx, mut rx) = mpsc::channel(16);
        let control = ScanControl::new(false);
        health(&control, Phase::Initializing, "fixture_reconnecting");
        let c = control.clone();
        let task = tokio::spawn(async move {
            let mut stats = Stats::default();
            let result = consume(&mut reader, "fixture", &tx, &c, &mut stats).await;
            (stats, result)
        });
        writer.write_all(b"{\"type\":\"status\",\"board\":\"fixture\",\"version\":\"0.1.1\",\"uptime\":1,\"scanning\":true,\"heap_free\":3000}\n").await.unwrap();
        writer.write_all(WIFI).await.unwrap();
        drop(writer);
        let (stats, result) = task.await.unwrap();
        assert!(result.is_err());
        assert_eq!(stats.paused_discarded, 1);
        assert_eq!(control.health().wifi.state, Phase::Paused);
        assert_eq!(control.health().ble.state, Phase::Paused);
        assert_eq!(
            control.health_message()["receiver"]["availability"],
            "paused"
        );
        while let Some(event) = rx.recv().await {
            assert!(!matches!(event, ScanEvent::Firmware { .. }));
        }
    }

    #[tokio::test]
    async fn framing_recovers_from_oversized_and_malformed_lines() {
        let (mut writer, mut reader) = tokio::io::duplex(8192);
        let (tx, mut rx) = mpsc::channel(16);
        let control = ScanControl::new(true);
        let task = tokio::spawn(async move {
            let mut s = Stats::default();
            let result = consume(&mut reader, "fixture", &tx, &control, &mut s).await;
            (s, result)
        });
        writer.write_all(&vec![b'x'; MAX_LINE + 20]).await.unwrap();
        writer.write_all(b"\n{malformed}\n").await.unwrap();
        writer.write_all(WIFI).await.unwrap();
        drop(writer);
        let (mut s, result) = task.await.unwrap();
        assert!(result.is_err());
        assert_eq!(s.oversized, 1);
        assert_eq!(s.malformed, 1);
        assert_eq!(s.records, 1);
        let mut observations = 0;
        while let Some(e) = rx.recv().await {
            if matches!(e, ScanEvent::Firmware { .. }) {
                observations += 1;
            }
        }
        assert_eq!(observations, 1);
        s.boot = 2;
        assert!(matches!(s.status("stopped"), ScanEvent::FirmwareStatus(_)));
    }
    #[tokio::test]
    async fn reset_and_producer_counters_are_distinct_from_host_loss() {
        let (mut writer, mut reader) = tokio::io::duplex(8192);
        let (tx, mut rx) = mpsc::channel(16);
        let control = ScanControl::new(true);
        let c = control.clone();
        let task = tokio::spawn(async move {
            let mut s = Stats {
                connection: 1,
                boot: 1,
                ..Stats::default()
            };
            let result = consume(&mut reader, "fixture", &tx, &c, &mut s).await;
            (s, result)
        });
        for uptime in [70, 5] {
            let value = json!({"type":"status","board":"fixture","version":"0.1.1","uptime":uptime,"scanning":true,"heap_free":3000});
            writer
                .write_all(format!("{value}\n").as_bytes())
                .await
                .unwrap();
        }
        writer.write_all(b"{\"type\":\"stream_stats\",\"scan_drops\":3,\"output_drops\":4,\"ble_output_drops\":5,\"serialize_errors\":0}\n").await.unwrap();
        writer.write_all(WIFI).await.unwrap();
        drop(writer);
        let (s, r) = task.await.unwrap();
        assert!(r.is_err());
        assert_eq!(s.boot, 2);
        assert_eq!(s.host_drops, 0);
        assert_eq!(s.producer.unwrap()["scan_drops"], 3);
        let identity = control.health_message()["receiver"]["producer_identity"].clone();
        assert_eq!(identity["version"], "0.1.1");
        assert_eq!(identity["boot_generation"], 2);
        assert_eq!(control.health().wifi.state, Phase::Running);
        assert_ne!(control.health().ble.state, Phase::Running);
        let mut generations = vec![];
        while let Some(event) = rx.recv().await {
            if let ScanEvent::FirmwareStatus(v) = event {
                if v["type"] == "airhound_device_status" {
                    generations.push(v["boot_generation"].clone());
                }
            }
        }
        assert_eq!(generations, vec![json!(1), json!(2)]);
        control.clear_producer_identity();
        assert!(control.health_message()["receiver"]["producer_identity"].is_null());
    }

    #[tokio::test]
    async fn full_queue_counts_host_drop_and_disconnection_ends_reader() {
        let (mut writer, mut reader) = tokio::io::duplex(1024);
        let (tx, _rx) = mpsc::channel(1);
        tx.try_send(ScanEvent::FirmwareStatus(json!({}))).unwrap();
        writer.write_all(WIFI).await.unwrap();
        drop(writer);
        let mut stats = Stats::default();
        assert!(consume(
            &mut reader,
            "fixture",
            &tx,
            &ScanControl::new(true),
            &mut stats
        )
        .await
        .is_err());
        assert_eq!(stats.host_drops, 1);
        assert_eq!(stats.records, 1);
    }

    #[tokio::test]
    async fn paused_status_preserves_failure_until_explicit_recovery_or_new_boot() {
        crate::test_support::manual_time(async {
            let (mut writer, mut input) = tokio::io::duplex(8192);
            let (tx, mut rx) = mpsc::channel(32);
            let control = ScanControl::new(false);
            let mut stats = Stats::default();
            {
                let mut reader =
                    Box::pin(consume(&mut input, "fixture", &tx, &control, &mut stats));
                let failed = || Some(json!({"state":"failed","reason":"ingress_memory"}));
                for (status, phase, reason) in [
                    (
                        firmware_status(20, failed()),
                        Phase::Unavailable,
                        "firmware_ble_ingress_memory",
                    ),
                    (
                        firmware_status(21, None),
                        Phase::Unavailable,
                        "firmware_ble_ingress_memory",
                    ),
                    (
                        firmware_status(22, Some(json!({"state":"running"}))),
                        Phase::Paused,
                        "serial_ingestion_paused_device_continues",
                    ),
                    (
                        firmware_status(23, failed()),
                        Phase::Unavailable,
                        "firmware_ble_ingress_memory",
                    ),
                    (
                        firmware_status(1, None),
                        Phase::Paused,
                        "serial_ingestion_paused_device_continues",
                    ),
                ] {
                    writer
                        .write_all(format!("{status}\n").as_bytes())
                        .await
                        .unwrap();
                    assert!(
                        std::future::poll_fn(|cx| std::task::Poll::Ready(
                            reader.as_mut().poll(cx).is_pending()
                        ))
                        .await
                    );
                    assert_eq!(control.health().wifi.state, Phase::Paused);
                    assert_eq!(control.health().ble.state, phase);
                    assert_eq!(control.health().ble.reason, reason);
                    assert_eq!(
                        control.health_message()["receiver"]["availability"],
                        "paused"
                    );
                    while rx.try_recv().is_ok() {}
                }
                control.store(true, std::sync::atomic::Ordering::Relaxed);
                assert!(
                    std::future::poll_fn(|cx| std::task::Poll::Ready(
                        reader.as_mut().poll(cx).is_pending()
                    ))
                    .await
                );
                assert_eq!(control.health().ble.state, Phase::Initializing);
                control.shutdown();
                reader.await.unwrap();
            }
            assert_eq!(stats.boot, 1);
            assert!(stats.ble.is_none());
            assert_eq!(stats.records, 5);
            assert_eq!(stats.malformed, 0);
        })
        .await;
    }

    #[tokio::test]
    async fn pause_keeps_transport_open_and_discards_without_replaying() {
        crate::test_support::manual_time(async {
            let (mut writer, mut input) = tokio::io::duplex(8192);
            let (tx, mut rx) = mpsc::channel(16);
            let control = ScanControl::new(true);
            let mut stats = Stats::default();
            {
                let mut reader =
                    Box::pin(consume(&mut input, "fixture", &tx, &control, &mut stats));
                let failed = firmware_status(
                    20,
                    Some(json!({"state":"failed","reason":"ingress_memory"})),
                );
                writer
                    .write_all(format!("{failed}\n").as_bytes())
                    .await
                    .unwrap();
                writer.write_all(WIFI).await.unwrap();
                pending(reader.as_mut()).await;
                assert!(std::iter::from_fn(|| rx.try_recv().ok())
                    .any(|event| matches!(event, ScanEvent::Firmware { .. })));
                assert_eq!(control.health().ble.state, Phase::Unavailable);
                control.store(false, std::sync::atomic::Ordering::Relaxed);
                pending(reader.as_mut()).await;
                assert_eq!(control.health().wifi.state, Phase::Paused);
                assert_eq!(control.health().ble.state, Phase::Unavailable);
                assert_eq!(control.health().ble.reason, "firmware_ble_ingress_memory");
                assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(
                    |event| matches!(event, ScanEvent::FirmwareStatus(v) if v["state"]=="paused")
                ));
                writer.write_all(b"\n").await.unwrap();
                writer.write_all(WIFI).await.unwrap();
                // This poll consumes the complete paused input and returns only
                // at the next empty read. Resume cannot overtake the discard.
                pending(reader.as_mut()).await;
                assert!(!std::iter::from_fn(|| rx.try_recv().ok())
                    .any(|event| matches!(event, ScanEvent::Firmware { .. })));
                control.store(true, std::sync::atomic::Ordering::Relaxed);
                pending(reader.as_mut()).await;
                assert!(std::iter::from_fn(|| rx.try_recv().ok()).any(
                    |event| matches!(event, ScanEvent::FirmwareStatus(v) if v["state"]=="resuming")
                ));
                assert_eq!(control.health().ble.state, Phase::Unavailable);
                assert_eq!(control.health().ble.reason, "firmware_ble_ingress_memory");
                writer.write_all(b"\n").await.unwrap();
                writer.write_all(WIFI).await.unwrap();
                pending(reader.as_mut()).await;
                let generation =
                    std::iter::from_fn(|| rx.try_recv().ok()).find_map(|event| match event {
                        ScanEvent::Firmware { generation, .. } => Some(generation),
                        _ => None,
                    });
                assert_eq!(generation, Some(2));
                control.shutdown();
                reader.await.unwrap();
            }
            assert_eq!(stats.paused_discarded, 1);
            assert_eq!(stats.host_drops, 0);
        })
        .await;
    }
}
