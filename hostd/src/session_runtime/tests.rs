use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Default)]
struct RecordingWriter(Arc<Mutex<Vec<u8>>>);
impl Write for RecordingWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl RecordingWriter {
    fn messages(&self) -> Vec<serde_json::Value> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}
fn task<F, Fut>(id: &str, start: F) -> ReceiverTask
where
    F: FnOnce(mpsc::Sender<ScanEvent>, ScanControl) -> Fut + Send + 'static,
    Fut: Future<Output = io::Result<()>> + Send + 'static,
{
    ReceiverTask {
        id: id.into(),
        scanner: Scanner::Ble,
        assignment: serde_json::json!({"mode":"test"}),
        shutdown_budget: Duration::from_millis(50),
        needs_macos_location: false,
        start: Box::new(move |tx, control| Box::pin(start(tx, control))),
    }
}
fn marker(n: usize) -> ScanEvent {
    ScanEvent::BleSourceStatus(
        serde_json::json!({"type":"test_packet","n":n,"source":"original","ts":123}),
    )
}

#[test]
fn explicit_ingress_location_cannot_be_replaced_by_filter_time_evidence() {
    for snapshot in [
        serde_json::Value::Null,
        serde_json::json!({"latitude":10.0,"association":"host_source_ingress"}),
    ] {
        let mut bytes = Vec::new();
        let mut output = SourceWriter::new(&mut bytes, None);
        output.preserve_ingress_location = true;
        output.receiver_location = Some(serde_json::json!({"latitude":11.0}));
        observation::write_json(
            &mut output,
            &serde_json::json!({
                "type":"cellular_observation", "receiver_location":snapshot,
            }),
        )
        .unwrap();
        drop(output);
        let written: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(written["receiver_location"], snapshot);
    }
}
// Outer wall-time safeguard only: policy expiry is separately injected below,
// including on the multi-thread runtime where Tokio cannot pause its clock.
async fn run<W, O, C, CF, S>(
    receivers: Vec<ReceiverTask>,
    config: FilterConfig,
    writer: WigleWriter<W>,
    output: O,
    gps: Option<gpsd::Options>,
    commands: C,
    shutdown: S,
) -> io::Result<()>
where
    W: Write + Send + 'static,
    O: Write + Send + 'static,
    C: FnOnce(Arc<Mutex<FilterConfig>>, Instant, ScanControl) -> CF,
    CF: Future<Output = ()> + Send + 'static,
    S: Future<Output = io::Result<()>>,
{
    tokio::time::timeout(
        Duration::from_secs(120),
        run_controlled_with_shutdown_timer(
            receivers,
            (config, ScanControl::new(true)),
            writer,
            output,
            gps,
            commands,
            (shutdown, |_| std::future::pending()),
        ),
    )
    .await
    .expect("session fixture outer hang guard expired")
}

struct SignalOnDrop(Option<tokio::sync::oneshot::Sender<()>>);
impl Drop for SignalOnDrop {
    fn drop(&mut self) {
        if let Some(signal) = self.0.take() {
            let _ = signal.send(());
        }
    }
}

async fn execute(receivers: Vec<ReceiverTask>, output: RecordingWriter) -> io::Result<()> {
    run(
        receivers,
        FilterConfig::new(),
        WigleWriter::new(Vec::new()).unwrap(),
        output,
        None,
        |_, _, _| std::future::pending(),
        std::future::pending(),
    )
    .await
}

#[tokio::test]
async fn concurrent_bursts_preserve_each_source_order_and_identity() {
    let output = RecordingWriter::default();
    let receivers = ["left", "right"]
        .into_iter()
        .map(|id| {
            task(id, |tx, control| async move {
                control.set_health(Scanner::Ble, Phase::Running, "test_running");
                for n in 0..160 {
                    tx.send(marker(n)).await.map_err(io::Error::other)?;
                }
                Ok(())
            })
        })
        .collect();
    execute(receivers, output.clone()).await.unwrap();
    let messages = output.messages();
    let session = messages[0]["session_id"].clone();
    assert_eq!(messages[0]["receiver_count"], 2);
    for id in ["left", "right"] {
        let packets: Vec<_> = messages
            .iter()
            .filter(|m| m["type"] == "test_packet" && m["session_source"]["receiver_id"] == id)
            .collect();
        assert_eq!(packets.len(), 160);
        for (n, packet) in packets.into_iter().enumerate() {
            assert_eq!(packet["n"], n);
            assert_eq!(packet["session_source"]["ingress_sequence"], n);
            assert_eq!(packet["session_source"]["session_id"], session);
            assert_eq!(packet["source"], "original");
            assert_eq!(packet["ts"], 123);
        }
    }
    let health = messages
        .iter()
        .rev()
        .find(|m| m["type"] == "scanner_health")
        .unwrap();
    for receiver in health["receivers"].as_array().unwrap() {
        assert_eq!(receiver["scanners"]["ble"]["state"], "stopped");
        assert_eq!(receiver["scanners"]["wifi"]["state"], "disabled");
    }
}

#[tokio::test]
async fn error_and_panic_do_not_stop_the_other_receiver() {
    for panic in [false, true] {
        let output = RecordingWriter::default();
        let (failed, failure_complete) = tokio::sync::oneshot::channel();
        let error = execute(
            vec![
                task("failed", move |_, control| async move {
                    let _signal = SignalOnDrop(Some(failed));
                    control.set_health(Scanner::Ble, Phase::Running, "test_running");
                    assert!(!panic, "injected receiver panic");
                    Err(io::Error::other("injected receiver failure"))
                }),
                task("survivor", move |tx, _| async move {
                    failure_complete.await.unwrap();
                    tx.send(marker(7)).await.map_err(io::Error::other)?;
                    Ok(())
                }),
            ],
            output.clone(),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("failed"), "{error}");
        let messages = output.messages();
        assert!(messages
            .iter()
            .any(|m| m["n"] == 7 && m["session_source"]["receiver_id"] == "survivor"));
        let health = messages
            .iter()
            .rev()
            .find(|m| m["type"] == "scanner_health")
            .unwrap();
        let failed = health["receivers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "failed")
            .unwrap();
        assert_eq!(failed["scanners"]["ble"]["state"], "unavailable");
    }
}

#[tokio::test]
async fn shutdown_reaches_every_receiver_and_drains_their_final_records() {
    let stopped = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (ready_tx, mut ready_rx) = mpsc::channel(2);
    let receivers = ["first", "second"]
        .into_iter()
        .map(|id| {
            let stopped = stopped.clone();
            let ready = ready_tx.clone();
            task(id, move |tx, control| async move {
                let mut state = control.subscribe();
                ready.send(()).await.unwrap();
                while !state.borrow().shutdown {
                    state.changed().await.unwrap();
                }
                tx.send(marker(9)).await.map_err(io::Error::other)?;
                stopped.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
        })
        .collect();
    let output = RecordingWriter::default();
    run(
        receivers,
        FilterConfig::new(),
        WigleWriter::new(Vec::new()).unwrap(),
        output.clone(),
        None,
        |_, _, _| std::future::pending(),
        async move {
            ready_rx.recv().await.unwrap();
            ready_rx.recv().await.unwrap();
            Ok(())
        },
    )
    .await
    .unwrap();
    assert_eq!(stopped.load(Ordering::SeqCst), 2);
    assert_eq!(output.messages().iter().filter(|m| m["n"] == 9).count(), 2);
}

struct Dropped(Arc<AtomicBool>);
impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}
#[tokio::test]
async fn shutdown_deadline_aborts_unresponsive_receiver_and_reports_uncertainty() {
    let dropped = Arc::new(AtomicBool::new(false));
    let held = dropped.clone();
    let (ready, started) = tokio::sync::oneshot::channel();
    let receiver = task("stuck", move |tx, _| async move {
        let _held = (Dropped(held), tx);
        let _ = ready.send(());
        std::future::pending().await
    });
    let (registered, registration) = tokio::sync::oneshot::channel();
    let (expire, expiry) = tokio::sync::oneshot::channel();
    let scenario = async {
        let session = run_controlled_with_shutdown_timer(
            vec![receiver],
            (FilterConfig::new(), ScanControl::new(true)),
            WigleWriter::new(Vec::new()).unwrap(),
            RecordingWriter::default(),
            None,
            |_, _, _| std::future::pending(),
            (
                async move {
                    started.await.unwrap();
                    Ok(())
                },
                move |budget| async move {
                    assert_eq!(budget, Duration::from_millis(50));
                    registered.send(()).unwrap();
                    expiry.await.unwrap();
                },
            ),
        );
        let observed_drop = dropped.clone();
        let driver = async move {
            registration.await.unwrap();
            assert!(!observed_drop.load(Ordering::SeqCst));
            expire.send(()).unwrap();
        };
        let (result, ()) = tokio::join!(session, driver);
        result.unwrap_err()
    };
    let error = tokio::time::timeout(Duration::from_secs(120), scenario)
        .await
        .expect("shutdown fixture outer hang guard expired");
    assert!(error.to_string().contains("cleanup unverified"), "{error}");
    assert!(dropped.load(Ordering::SeqCst));
}

#[tokio::test]
async fn cleanup_completion_wins_simultaneous_expiry() {
    // No receivers leaves the actual JoinSet drain immediately ready. The
    // injected expiry is also ready on its first poll, with no clock passage.
    let invoked = AtomicBool::new(false);
    let result = run_controlled_with_shutdown_timer(
        Vec::new(),
        (FilterConfig::new(), ScanControl::new(true)),
        WigleWriter::new(Vec::new()).unwrap(),
        RecordingWriter::default(),
        None,
        |_, _, _| std::future::pending(),
        (async { Ok(()) }, |budget| {
            assert_eq!(budget, Duration::from_secs(5));
            invoked.store(true, Ordering::SeqCst);
            std::future::ready(())
        }),
    );
    tokio::time::timeout(Duration::from_secs(120), result)
        .await
        .expect("completion-precedence fixture outer hang guard expired")
        .unwrap();
    assert!(invoked.load(Ordering::SeqCst));
}

struct FailRecords;
impl Write for FailRecords {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes
            .windows(b"session_source".len())
            .any(|w| w == b"session_source")
        {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed consumer"))
        } else {
            Ok(bytes.len())
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
#[tokio::test]
async fn failed_output_shuts_down_remaining_receiver() {
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = stopped.clone();
    let receiver = task("producer", move |tx, control| async move {
        let mut state = control.subscribe();
        tx.send(marker(1)).await.map_err(io::Error::other)?;
        while !state.borrow().shutdown {
            state.changed().await.unwrap();
        }
        flag.store(true, Ordering::SeqCst);
        Ok(())
    });
    let error = run(
        vec![receiver],
        FilterConfig::new(),
        WigleWriter::new(Vec::new()).unwrap(),
        FailRecords,
        None,
        |_, _, _| std::future::pending(),
        std::future::pending(),
    )
    .await
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert!(stopped.load(Ordering::SeqCst));
}

fn identity() -> EventSource {
    EventSource {
        session_id: "session".into(),
        receiver_id: "receiver".into(),
        ingress_sequence: 7,
    }
}
#[test]
fn source_writer_handles_fragmented_and_multiple_records_without_replacing_payload() {
    let identity = identity();
    let mut bytes = Vec::new();
    let mut writer = SourceWriter::new(&mut bytes, Some(&identity));
    writer.write_all(b"{\"type\":\"one\",\"ts\":42,").unwrap();
    writer
        .write_all(b"\"source\":\"raw\"}\n{\"type\":\"two\"}\n")
        .unwrap();
    writer.flush().unwrap();
    drop(writer);
    let records: Vec<serde_json::Value> = String::from_utf8(bytes)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["source"], "raw");
    assert_eq!(records[0]["ts"], 42);
    for record in records {
        assert_eq!(record["session_source"]["ingress_sequence"], 7);
    }
}
#[test]
fn source_writer_rejects_malformed_nonobject_oversized_and_incomplete_records() {
    let id = identity();
    for input in [
        b"not json\n".as_slice(),
        b"[]\n",
        &vec![b'x'; LINE_LIMIT + 1],
    ] {
        let mut bytes = Vec::new();
        let mut writer = SourceWriter::new(&mut bytes, Some(&id));
        assert!(writer.write_all(input).is_err());
        assert!(bytes.is_empty());
    }
    let mut bytes = Vec::new();
    let mut writer = SourceWriter::new(&mut bytes, Some(&id));
    writer.write_all(b"{\"unfinished\":").unwrap();
    assert!(writer.flush().is_err());
}
#[test]
fn source_writer_legacy_passthrough_and_underlying_failure() {
    let mut bytes = Vec::new();
    let mut writer = SourceWriter::new(&mut bytes, None);
    writer.write_all(b"not framed").unwrap();
    writer.flush().unwrap();
    drop(writer);
    assert_eq!(bytes, b"not framed");
    let id = identity();
    let mut failing = FailRecords;
    let mut writer = SourceWriter::new(&mut failing, Some(&id));
    assert_eq!(
        writer.write_all(b"{}\n").unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
}

struct TempFile(std::path::PathBuf);
impl TempFile {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        Self(std::env::temp_dir().join(format!(
            "airhound-session-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
}
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
#[test]
fn session_file_loading_is_bounded_and_validates_before_starting() {
    let file = TempFile::new();
    assert_eq!(load(&file.0).unwrap_err().kind(), io::ErrorKind::NotFound);
    for input in [
        b"{}".as_slice(),
        b"not json",
        b"{\"version\":2,\"receivers\":[]}",
        &vec![b' '; 65_537],
    ] {
        std::fs::write(&file.0, input).unwrap();
        assert!(load(&file.0).is_err());
    }
    std::fs::write(&file.0, br#"{"version":1,"receivers":[{"id":"saved","source":{"kind":"ble_pcap","path":"test.pcap"}}]}"#).unwrap();
    let plan = load(&file.0).unwrap();
    assert_eq!(plan.receivers[0].id, "saved");
}

#[tokio::test]
async fn prepare_validates_platform_without_starting_hardware() {
    let plan: SessionConfig = serde_json::from_value(serde_json::json!({"version":1,"receivers":[
        {"id":"native","source":{"kind":"native_ble"}},
        {"id":"sniffle","source":{"kind":"sniffle","port":"/unavailable/serial","python":"python3","helper":"helper.py"}},
        {"id":"saved","source":{"kind":"ble_pcap","path":"saved.pcap"}},
        {"id":"alfa","source":{"kind":"external_wifi","executable":"helper","firmware":"firmware.bin","channels":[1,6,11],"dwell_ms":100}}
    ]})).unwrap();
    let tasks = prepare(plan).await.unwrap();
    assert_eq!(tasks.len(), 4);
    assert_eq!(tasks[1].assignment["channel"], 37);
    assert!(matches!(tasks[3].scanner, Scanner::Wifi));
    assert_eq!(tasks[3].shutdown_budget, Duration::from_secs(40));
    let invalid_adapter: SessionConfig =
        serde_json::from_value(serde_json::json!({"version":1,"receivers":[
            {"id":"bad","source":{"kind":"native_ble","adapter":"invalid"}}
        ]}))
        .unwrap();
    assert!(prepare(invalid_adapter).await.is_err());
    #[cfg(target_os = "macos")]
    let wrong_platform = "linux_wifi";
    #[cfg(not(target_os = "macos"))]
    let wrong_platform = "native_wifi";
    let source = if wrong_platform == "linux_wifi" {
        serde_json::json!({"kind":wrong_platform,"interface":"mon0"})
    } else {
        serde_json::json!({"kind":wrong_platform})
    };
    let unsupported: SessionConfig = serde_json::from_value(
        serde_json::json!({"version":1,"receivers":[{"id":"unsupported","source":source}]}),
    )
    .unwrap();
    assert!(prepare(unsupported).await.is_err());
}

#[tokio::test]
async fn missing_replay_is_attributed_and_does_not_prevent_other_sources() {
    let file = TempFile::new();
    let plan: SessionConfig = serde_json::from_value(serde_json::json!({"version":1,"receivers":[
        {"id":"missing-capture","source":{"kind":"ble_pcap","path":file.0}}
    ]}))
    .unwrap();
    let mut tasks = prepare(plan).await.unwrap();
    tasks.push(task("survivor", |tx, _| async move {
        tx.send(marker(12)).await.map_err(io::Error::other)?;
        Ok(())
    }));
    let output = RecordingWriter::default();
    let error = execute(tasks, output.clone()).await.unwrap_err();
    assert!(error.to_string().contains("missing-capture"));
    assert!(output.messages().iter().any(|m| m["n"] == 12));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn final_health_identifies_single_panicked_receiver() {
    for _ in 0..30 {
        let output = RecordingWriter::default();
        let _ = execute(
            vec![task("panic", |_, control| async move {
                control.set_health(Scanner::Ble, Phase::Running, "test_running");
                panic!("single receiver panic");
            })],
            output.clone(),
        )
        .await
        .unwrap_err();
        let messages = output.messages();
        let last = messages
            .iter()
            .rev()
            .find(|m| m["type"] == "scanner_health")
            .unwrap();
        assert_eq!(
            last["receivers"][0]["scanners"]["ble"]["state"],
            "unavailable"
        );
    }
}

#[tokio::test]
async fn explicit_unavailable_backend_state_survives_clean_return() {
    let output = RecordingWriter::default();
    execute(
        vec![task("unavailable", |_, control| async move {
            control.set_health(Scanner::Ble, Phase::Unavailable, "adapter_powered_off");
            Ok(())
        })],
        output.clone(),
    )
    .await
    .unwrap();
    let messages = output.messages();
    let last = messages
        .iter()
        .rev()
        .find(|m| m["type"] == "scanner_health")
        .unwrap();
    assert_eq!(
        last["receivers"][0]["scanners"]["ble"]["state"],
        "unavailable"
    );
    assert_eq!(
        last["receivers"][0]["scanners"]["ble"]["reason"],
        "adapter_powered_off"
    );
}

#[tokio::test]
async fn delayed_external_status_cannot_resurrect_finished_receiver() {
    let output = RecordingWriter::default();
    let mut receiver = task("wifi", |tx, control| async move {
        control.finish_receiver(Scanner::Wifi, true);
        tx.send(ScanEvent::ExternalStatus {
            diagnostics: None,
            diagnostics_invalid: false,
            identity: Default::default(),
            usb_selector: Some("usb:1:2".into()),
            state: "running".into(),
            dropped: 3,
            producer_dropped: 4,
            reconnect_attempts: 2,
        })
        .await
        .map_err(io::Error::other)?;
        Ok(())
    });
    receiver.scanner = Scanner::Wifi;
    execute(vec![receiver], output.clone()).await.unwrap();
    let messages = output.messages();
    let historical = messages
        .iter()
        .find(|m| m["type"] == "external_scanner_status")
        .unwrap();
    assert_eq!(historical["host_dropped_observations"], 3);
    assert_eq!(historical["session_source"]["receiver_id"], "wifi");
    let current = messages
        .iter()
        .rev()
        .find(|m| m["type"] == "scanner_health")
        .unwrap();
    assert_eq!(
        current["receivers"][0]["scanners"]["wifi"]["state"],
        "unavailable"
    );
}

#[test]
fn receiver_location_attaches_to_live_evidence_but_never_replay() {
    for replay in [false, true] {
        let mut bytes = Vec::new();
        let mut output = SourceWriter::new(&mut bytes, None);
        output.receiver_location = Some(
            serde_json::json!({"position_of":"receiver_rig","latitude":10.,"association":"host_processing_time"}),
        );
        observation::write_json(
            &mut output,
            &serde_json::json!({"type":"remote_id","replay":replay,"latitude":25.,"ts":123}),
        )
        .unwrap();
        output.flush().unwrap();
        drop(output);
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["latitude"], 25.);
        assert_eq!(value["ts"], 123);
        if replay {
            assert!(value.get("receiver_location").is_none());
        } else {
            assert_eq!(value["receiver_location"]["latitude"], 10.);
        }
    }
}

#[tokio::test]
async fn explicit_gps_preserves_only_native_wifi_location_permission_requirement() {
    let config = |kind: &str| {
        SessionConfig::from_json(serde_json::json!({"version":1,"location":{"kind":"gpsd","endpoint":"127.0.0.1:2947"},"receivers":[{"id":"test","source":{"kind":kind}}]})).unwrap()
    };
    assert!(!prepare(config("native_ble")).await.unwrap()[0].needs_macos_location);
    #[cfg(target_os = "macos")]
    assert!(prepare(config("native_wifi")).await.unwrap()[0].needs_macos_location);
}

#[test]
fn firmware_observation_preserves_producer_evidence_but_uses_host_source_and_gps() {
    let producer = serde_json::json!({
        "type":"wifi", "mac":"02:00:00:00:00:01", "ssid":"fixture",
        "rssi":-50, "ch":1, "frame":"beacon", "ts":1234,
        "session_source":{"receiver_id":"spoofed"},
        "receiver_location":{"latitude":80., "position_of":"transmitter"}
    });
    let record = airhound_hostd::device_stream::parse(&serde_json::to_vec(&producer).unwrap())
        .unwrap()
        .unwrap();
    let normalized = record.output(&FilterConfig::default(), &MacIndex::from_defaults());
    assert!(normalized.get("receiver_location").is_none());
    let source = EventSource {
        session_id: "run".into(),
        receiver_id: "m5".into(),
        ingress_sequence: 7,
    };
    let mut bytes = Vec::new();
    let mut output = SourceWriter::new(&mut bytes, Some(&source));
    output.receiver_location = Some(serde_json::json!({
        "source":"gpsd", "device":"/dev/cu.gps-fixture", "latitude":10.,
        "position_of":"receiver_rig", "association":"host_processing_time"
    }));
    observation::write_json(&mut output, &normalized).unwrap();
    output.flush().unwrap();
    drop(output);
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["session_source"]["receiver_id"], "m5");
    assert_eq!(value["session_source"]["ingress_sequence"], 7);
    assert_eq!(value["receiver_location"]["latitude"], 10.);
    assert_eq!(value["receiver_location"]["position_of"], "receiver_rig");
    assert_eq!(value["producer_record"], producer);
    assert_eq!(value["timestamp_basis"], "device_uptime_ms_not_utc");
    assert_eq!(value["ts"], 1234);
    assert!(value["detection"].is_object());
}

#[tokio::test]
async fn external_failure_diagnostics_reach_source_attributed_saved_records() {
    crate::test_support::manual_time(async {
        use airhound_hostd::{
            external_diagnostics::Diagnostics,
            storage::{self, writer::Writer},
        };
        let directory = crate::test_directory::create("external-diagnostics").unwrap();
        let database = directory.join("recordings.sqlite");
        let writer = Writer::start(
            database.clone(),
            storage::RecordingMode::Live,
            serde_json::json!({}),
            vec![
                ("receiver".into(), serde_json::json!({})),
                (
                    storage::output::SESSION_SOURCE.into(),
                    serde_json::json!({}),
                ),
            ],
        )
        .unwrap();
        let run = writer.run_id.clone();
        let live = RecordingWriter::default();
        let (output, completion) = storage::output::attach(live.clone(), writer);
        let sample: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/external-calibration-diagnostics-v1.json"
        ))
        .unwrap();
        let control = ScanControl::new(false);
        let (tx, rx) = mpsc::channel(1);
        tx.send(ScanEvent::Sourced {
            identity: identity(),
            control: control.clone(),
            event: Box::new(ScanEvent::ExternalStatus {
                identity: Default::default(),
                usb_selector: None,
                state: "failed".into(),
                dropped: 0,
                producer_dropped: 0,
                reconnect_attempts: 2,
                diagnostics: Some(Box::new(Diagnostics::parse(&sample).unwrap())),
                diagnostics_invalid: false,
            }),
        })
        .await
        .unwrap();
        drop(tx);
        filter_task(
            rx,
            Arc::new(Mutex::new(FilterConfig::new())),
            Arc::new(MacIndex::from_defaults()),
            Instant::now(),
            WigleWriter::new(io::sink()).unwrap(),
            output,
            control,
        )
        .await
        .unwrap();
        completion.finish(false).unwrap();
        let reader = storage::Reader::open(&database).unwrap();
        assert_eq!(reader.runs(1).unwrap()[0].state, "failed");
        let page = reader.records(&run, 0, 100).unwrap();
        let saved = page
            .records
            .iter()
            .find(|r| r.kind == "external_scanner_status")
            .unwrap();
        assert_eq!(saved.source_id, "receiver");
        assert_eq!(saved.payload["session_source"]["session_id"], "session");
        assert_eq!(saved.payload["diagnostics_v1"], sample);
        assert_eq!(saved.payload["state"], "failed");
        assert_eq!(
            live.messages()
                .into_iter()
                .find(|m| m["type"] == "external_scanner_status")
                .unwrap(),
            saved.payload
        );
        drop(reader);
        std::fs::remove_dir_all(directory).unwrap();
    })
    .await;
}

#[test]
fn planned_ble_coverage_uses_resolved_channels_only() {
    use serde_json::json;
    let mut plan = SessionConfig::from_json(json!({"version":1,"receivers":[
        {"id":"auto","source":{"kind":"airhound_serial","port":"a","baud":115200,"ble_scan":{"mode":"automatic"}}},
        {"id":"legacy","source":{"kind":"airhound_serial","port":"b","baud":115200}},
        {"id":"native","source":{"kind":"native_ble"}},
        {"id":"pin","source":{"kind":"sniffle","port":"c","python":"python3","helper":"helper.py","channel":38}},
        {"id":"rotate","source":{"kind":"airhound_serial","port":"d","baud":115200,"ble_scan":{"mode":"rotating","channels":[38,37],"dwell_ms":500}}},
        {"id":"saved","source":{"kind":"ble_pcap","path":"saved.pcap"}}
    ]})).unwrap().resolve().unwrap();
    assert_eq!(
        planned_ble_coverage(&plan).unwrap(),
        json!({
            "channels":[
                {"channel":37,"fixed":[],"rotating":["rotate"],"gap":false,"overlap":false},
                {"channel":38,"fixed":["pin"],"rotating":["rotate"],"gap":false,"overlap":true},
                {"channel":39,"fixed":[],"rotating":[],"gap":true,"overlap":false}
            ],
            "automatic":["auto"],"unknown":["legacy","native"]
        })
    );
    plan.receivers.retain(|receiver| receiver.id == "saved");
    assert!(planned_ble_coverage(&plan).is_none());
}

#[tokio::test]
async fn planned_ble_coverage_includes_coordinated_rotation_and_unpinned_sniffle() {
    let plan = SessionConfig::from_json(serde_json::json!({"version":1,"receivers":[
        {"id":"m5","source":{"kind":"airhound_serial","port":"a","baud":115200,"ble_scan":{"mode":"coordinated"}}},
        {"id":"sniff","source":{"kind":"sniffle","port":"b","python":"python3","helper":"helper.py"}}
    ]})).unwrap();
    let result = preview(plan).await.unwrap();
    assert_eq!(result["readiness"], "unverified");
    let coverage = &result["planned_ble_coverage"];
    let channels = &coverage["channels"];
    assert_eq!(channels[0]["fixed"][0], "sniff");
    assert_eq!(channels[1]["rotating"][0], "m5");
    assert_eq!(channels[2]["rotating"][0], "m5");
}
