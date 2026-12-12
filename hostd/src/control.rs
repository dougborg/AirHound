//! Per-session scanner state shared by commands and radio adapters.
use crate::health::{Health, Phase, ReceiverFailure, Scanner, Snapshot};
use std::sync::{atomic::Ordering, Arc, Mutex};
use tokio::sync::{mpsc, watch};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub enabled: bool,
    pub shutdown: bool,
    pub generation: u64,
}

#[derive(Clone)]
struct ReceiverHealth {
    id: String,
    health: Arc<Mutex<Snapshot>>,
    receiver: Arc<Mutex<Option<crate::receiver::Receiver>>>,
    assignment: serde_json::Value,
    summary: Arc<Mutex<Option<serde_json::Value>>>,
}

#[derive(Default)]
struct TerminalResult {
    finished: bool,
    failure: Option<ReceiverFailure>,
}

#[derive(Clone)]
pub struct ScanControl(
    watch::Sender<State>,
    Arc<Mutex<Snapshot>>,
    Arc<Mutex<Option<crate::receiver::Receiver>>>,
    Arc<Mutex<Option<crate::gpsd::Source>>>,
    Arc<Mutex<Vec<ReceiverHealth>>>,
    Arc<Mutex<TerminalResult>>,
    Arc<Mutex<Option<serde_json::Value>>>,
);

impl ScanControl {
    pub fn new(enabled: bool) -> Self {
        Self(
            watch::channel(State {
                enabled,
                shutdown: false,
                generation: 0,
            })
            .0,
            Arc::new(Mutex::new(Snapshot::default())),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(None)),
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(Mutex::new(TerminalResult::default())),
            Arc::new(Mutex::new(None)),
        )
    }
    /// Shares session pause/shutdown and location, but keeps receiver health isolated.
    pub fn fork_receiver(&self, id: String, assignment: serde_json::Value) -> Self {
        let health = Arc::new(Mutex::new(Snapshot::default()));
        let receiver = Arc::new(Mutex::new(None));
        let summary = Arc::new(Mutex::new(None));
        self.4
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(ReceiverHealth {
                id,
                health: health.clone(),
                receiver: receiver.clone(),
                assignment,
                summary: summary.clone(),
            });
        Self(
            self.0.clone(),
            health,
            receiver,
            self.3.clone(),
            Arc::new(Mutex::new(Vec::new())),
            Arc::new(Mutex::new(TerminalResult::default())),
            summary,
        )
    }
    pub fn set_location_source(&self, source: crate::gpsd::Source) {
        *self.3.lock().unwrap_or_else(|e| e.into_inner()) = Some(source);
    }
    #[cfg(test)]
    pub(crate) fn fixture_location_source(&self) -> Option<crate::gpsd::Source> {
        self.3.lock().unwrap().clone()
    }
    /// Outer Some means an explicit external provider; no silent fallback.
    pub fn external_location(&self) -> Option<Option<crate::wigle::Location>> {
        self.3
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|source| source.location())
    }
    pub fn external_location_evidence(&self) -> Option<serde_json::Value> {
        self.3
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|source| source.evidence())
    }
    pub fn health(&self) -> Snapshot {
        *self.1.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn set_health(&self, scanner: Scanner, state: Phase, reason: &'static str) {
        let finished = self.5.lock().unwrap_or_else(|e| e.into_inner());
        if finished.finished {
            return;
        }
        let mut snapshot = self.1.lock().unwrap_or_else(|e| e.into_inner());
        let health = Health { state, reason };
        match scanner {
            Scanner::Cellular => snapshot.cellular = health,
            Scanner::Ble => snapshot.ble = health,
            Scanner::Wifi => snapshot.wifi = health,
        }
    }
    /// Terminal lifecycle state wins over delayed backend status events.
    pub fn finish_receiver(&self, scanner: Scanner, failed: bool) {
        self.finish_receiver_with_failure(scanner, failed.then_some(ReceiverFailure::Unknown));
    }
    pub fn finish_receiver_with_failure(&self, scanner: Scanner, failure: Option<ReceiverFailure>) {
        let mut finished = self.5.lock().unwrap_or_else(|e| e.into_inner());
        let mut snapshot = self.1.lock().unwrap_or_else(|e| e.into_inner());
        let health = match scanner {
            Scanner::Cellular => &mut snapshot.cellular,
            Scanner::Ble => &mut snapshot.ble,
            Scanner::Wifi => &mut snapshot.wifi,
        };
        // Source and relay completion can arrive in either order. Preserve an
        // explicit result independently of the last adapter health snapshot.
        if finished.finished {
            let upgrades = matches!((finished.failure, failure), (None, Some(_)))
                || matches!((finished.failure, failure), (Some(ReceiverFailure::Unknown), Some(next)) if next != ReceiverFailure::Unknown);
            if !upgrades {
                return;
            }
        }
        if let Some(failure) = failure {
            *health = Health {
                state: Phase::Unavailable,
                reason: failure.reason(),
            };
        } else if matches!(
            health.state,
            Phase::Running | Phase::Initializing | Phase::Paused
        ) {
            *health = Health {
                state: Phase::Stopped,
                reason: "receiver_finished",
            };
        }
        finished.finished = true;
        finished.failure = failure;
    }
    pub fn set_receiver(&self, receiver: crate::receiver::Receiver) {
        *self.2.lock().unwrap_or_else(|e| e.into_inner()) = Some(receiver);
    }
    pub fn set_receiver_firmware(
        &self,
        firmware: Option<airhound_hostd::discovery::identify::Firmware>,
    ) {
        if let Some(receiver) = self.2.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            if receiver.backend == "sniffle" {
                receiver.adapter_info = firmware
                    .as_ref()
                    .map(|firmware| {
                        format!(
                            "Sniffle {}/API{} (reported by firmware)",
                            firmware.version(),
                            firmware.api_level
                        )
                    })
                    .unwrap_or_else(|| "Sniffle source; firmware not currently identified".into());
            }
            receiver.firmware = firmware;
        }
    }
    pub fn receiver_id(&self) -> Option<String> {
        self.2
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|r| r.adapter_id.clone())
    }
    pub fn clear_producer_identity(&self) {
        if let Some(receiver) = self.2.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            receiver.producer_identity = None;
        }
    }
    pub fn set_bridge_identity(&self, identity: Option<serde_json::Value>) {
        if let Some(receiver) = self.2.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            receiver.bridge_identity = identity;
        }
    }
    pub fn set_bridge_status(&self, status: serde_json::Value) {
        if let Some(receiver) = self.2.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            receiver.bridge_status = Some(status);
        }
    }
    pub fn set_receiver_availability(&self, availability: &'static str) {
        if let Some(receiver) = self.2.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            receiver.availability = availability;
        }
    }
    /// Last processed status projection. Separate from durable health messages to
    /// avoid emitting extra records whenever counters change.
    pub fn set_receiver_summary(
        &self,
        value: &serde_json::Value,
        diagnostics: Option<&airhound_hostd::external_diagnostics::Diagnostics>,
    ) {
        if let Some(summary) = crate::receiver_summary::project(value, diagnostics) {
            *self.6.lock().unwrap_or_else(|e| e.into_inner()) = Some(summary);
        }
    }
    pub fn receiver_summaries(&self) -> serde_json::Value {
        let sources = self.4.lock().unwrap_or_else(|e| e.into_inner());
        serde_json::Value::Object(
            sources
                .iter()
                .filter_map(|source| {
                    source
                        .summary
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone()
                        .map(|summary| (source.id.clone(), summary))
                })
                .collect(),
        )
    }
    pub fn health_message(&self) -> serde_json::Value {
        let mut value = serde_json::json!({"type":"scanner_health", "schema_version":1,
            "scan_requested":self.load(Ordering::Relaxed), "scanners":self.health()});
        if let Some(receiver) = self.2.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            value["receiver"] =
                serde_json::to_value(receiver).expect("receiver metadata is serializable");
        }
        if let Some(source) = self.3.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            value["location"] = source.health();
        }
        let receivers = self.4.lock().unwrap_or_else(|e| e.into_inner());
        if !receivers.is_empty() {
            value.as_object_mut().unwrap().remove("scanners");
            value["receivers"] = serde_json::Value::Array(
                receivers
                    .iter()
                    .map(|source| {
                        serde_json::json!({
                            "id":source.id,
                            "scanners":*source.health.lock().unwrap_or_else(|e| e.into_inner()),
                            "receiver":*source.receiver.lock().unwrap_or_else(|e| e.into_inner()),
                            "requested_assignment":source.assignment,
                            "queue_capacity":32,
                            "relay_queue_policy":"bounded_backpressure",
                            "backend_ingress_policy":"backend_specific",
                            "radio_loss":"unknown_unless_reported_by_backend"
                        })
                    })
                    .collect(),
            );
        }
        value
    }
    pub fn load(&self, _: Ordering) -> bool {
        self.0.borrow().enabled
    }
    pub fn store(&self, enabled: bool, _: Ordering) {
        self.0.send_if_modified(|state| {
            if state.shutdown || state.enabled == enabled {
                return false;
            }
            let pause = |snapshot: &Arc<Mutex<Snapshot>>| {
                let mut health = snapshot.lock().unwrap_or_else(|e| e.into_inner());
                let health = &mut *health;
                for scanner in [&mut health.ble, &mut health.wifi, &mut health.cellular] {
                    if !enabled && matches!(scanner.state, Phase::Running | Phase::Initializing) {
                        *scanner = Health {
                            state: Phase::Paused,
                            reason: "pause_requested",
                        };
                    }
                }
            };
            pause(&self.1);
            for receiver in self.4.lock().unwrap_or_else(|e| e.into_inner()).iter() {
                pause(&receiver.health);
            }
            state.enabled = enabled;
            state.generation = state.generation.wrapping_add(1);
            true
        });
    }
    pub fn shutdown(&self) {
        self.0.send_modify(|state| {
            state.shutdown = true;
            state.generation = state.generation.wrapping_add(1);
        });
    }
    pub fn subscribe(&self) -> watch::Receiver<State> {
        self.0.subscribe()
    }
}

/// Wait without polling while paused; closed output or shutdown terminates scanning.
pub async fn wait_running<T>(state: &mut watch::Receiver<State>, tx: &mpsc::Sender<T>) -> bool {
    loop {
        let current = *state.borrow_and_update();
        if current.shutdown || tx.is_closed() {
            return false;
        }
        if current.enabled {
            return true;
        }
        tokio::select! {
            _ = tx.closed() => return false,
            result = state.changed() => if result.is_err() { return false; },
        }
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    #[test]
    fn receiver_summaries_are_source_scoped_and_do_not_change_durable_health() {
        let root = ScanControl::new(true);
        let first = root.fork_receiver("one".into(), serde_json::json!({}));
        let second = root.fork_receiver("two".into(), serde_json::json!({}));
        let before = root.health_message();
        assert_eq!(root.receiver_summaries(), serde_json::json!({}));
        first.set_receiver_summary(
            &serde_json::json!({"type":"ble_source_status","packets":10}),
            None,
        );
        second.set_receiver_summary(
            &serde_json::json!({"type":"ble_source_status","packets":20}),
            None,
        );
        first.set_receiver_summary(
            &serde_json::json!({"type":"ble_source_status","packets":30}),
            None,
        );
        assert_eq!(root.receiver_summaries()["one"]["packets"], 30);
        assert_eq!(root.receiver_summaries()["two"]["packets"], 20);
        assert_eq!(root.health_message(), before);
        let next = ScanControl::new(true);
        next.fork_receiver("one".into(), serde_json::json!({}));
        assert_eq!(next.receiver_summaries(), serde_json::json!({}));
    }

    #[test]
    fn terminal_result_does_not_infer_failure_from_adapter_phase() {
        let control = ScanControl::new(true);
        control.set_health(
            Scanner::Wifi,
            Phase::Unavailable,
            "adapter_temporarily_unavailable",
        );
        control.finish_receiver(Scanner::Wifi, false);
        control.finish_receiver(Scanner::Wifi, true);
        assert_eq!(control.health().wifi.reason, "receiver_task_failed");
    }

    #[test]
    fn specific_failure_wins_over_generic_in_both_completion_orders() {
        for order in [
            [ReceiverFailure::Unknown, ReceiverFailure::SerialNoRecords],
            [ReceiverFailure::SerialNoRecords, ReceiverFailure::Unknown],
        ] {
            let control = ScanControl::new(true);
            for failure in order {
                control.finish_receiver_with_failure(Scanner::Wifi, Some(failure));
            }
            control.finish_receiver(Scanner::Wifi, false);
            control.set_health(Scanner::Wifi, Phase::Running, "late_event");
            assert_eq!(control.health().wifi.reason, "serial_no_valid_records");
            assert_eq!(control.health().wifi.state, Phase::Unavailable);
        }
    }

    #[test]
    fn typed_failure_survives_completion_and_delayed_status() {
        for failure in [
            ReceiverFailure::HelperIncompatible,
            ReceiverFailure::SerialNoRecords,
            ReceiverFailure::SerialTransport,
            ReceiverFailure::ExternalReceiver,
            ReceiverFailure::Unknown,
        ] {
            let root = ScanControl::new(true);
            let child = root.fork_receiver("fixture".into(), serde_json::json!({}));
            child.finish_receiver_with_failure(Scanner::Wifi, Some(failure));
            child.set_health(Scanner::Wifi, Phase::Running, "late_running");
            child.finish_receiver(Scanner::Wifi, true);
            child.finish_receiver(Scanner::Wifi, false);
            let health = root.health_message();
            assert_eq!(
                health["receivers"][0]["scanners"]["wifi"]["state"],
                "unavailable"
            );
            assert_eq!(
                health["receivers"][0]["scanners"]["wifi"]["reason"],
                failure.reason()
            );
        }
    }

    #[test]
    fn children_share_commands_but_keep_independent_health() {
        let root = ScanControl::new(true);
        let first = root.fork_receiver("one".into(), serde_json::json!({"channel":37}));
        let second = root.fork_receiver("two".into(), serde_json::json!({"channel":38}));
        first.set_health(Scanner::Ble, Phase::Running, "ready");
        second.set_health(Scanner::Ble, Phase::Unavailable, "missing");
        root.store(false, Ordering::Relaxed);
        assert!(!first.load(Ordering::Relaxed));
        assert!(!second.load(Ordering::Relaxed));
        assert_eq!(first.health().ble.state, Phase::Paused);
        assert_eq!(second.health().ble.state, Phase::Unavailable);
        root.store(true, Ordering::Relaxed);
        assert!(first.load(Ordering::Relaxed));
        // A command is not confirmation that a backend restarted.
        assert_eq!(first.health().ble.state, Phase::Paused);
        let message = root.health_message();
        assert!(message.get("scanners").is_none());
        assert_eq!(message["receivers"][0]["id"], "one");
        assert_eq!(
            message["receivers"][1]["scanners"]["ble"]["reason"],
            "missing"
        );
        assert_eq!(
            message["receivers"][1]["requested_assignment"]["channel"],
            38
        );
        root.shutdown();
        assert!(first.subscribe().borrow().shutdown);
        assert!(second.subscribe().borrow().shutdown);
    }

    #[test]
    fn requested_state_does_not_hide_permission_or_adapter_failures() {
        let control = ScanControl::new(true);
        control.set_health(
            Scanner::Wifi,
            Phase::Blocked,
            "location_permission_denied_or_disabled",
        );
        control.set_health(Scanner::Ble, Phase::Running, "scan_started");
        control.store(false, Ordering::Relaxed);
        assert_eq!(control.health().wifi.state, Phase::Blocked);
        assert_eq!(control.health().ble.state, Phase::Paused);
        control.store(true, Ordering::Relaxed);
        assert_eq!(control.health().wifi.state, Phase::Blocked);
        // Only the adapter can confirm recovery, independently of user intent.
        control.set_health(Scanner::Wifi, Phase::Running, "scan_completed");
        let message = control.health_message();
        assert_eq!(message["scan_requested"], true);
        assert_eq!(message["scanners"]["wifi"]["state"], "running");
        control.set_health(Scanner::Ble, Phase::Unavailable, "adapter_failed");
        control.store(false, Ordering::Relaxed);
        assert_eq!(control.health().ble.state, Phase::Unavailable);
    }

    #[tokio::test]
    async fn pause_resume_shutdown_and_consumer_close() {
        let control = ScanControl::new(false);
        let (tx, rx) = mpsc::channel::<()>(1);
        let mut state = control.subscribe();
        {
            let waiting = wait_running(&mut state, &tx);
            tokio::pin!(waiting);
            assert!(
                std::future::poll_fn(|cx| std::task::Poll::Ready(
                    std::future::Future::poll(waiting.as_mut(), cx).is_pending()
                ))
                .await
            );
        }
        control.store(true, Ordering::Relaxed);
        assert!(wait_running(&mut state, &tx).await);
        let generation = state.borrow().generation;
        control.store(true, Ordering::Relaxed);
        assert_eq!(state.borrow().generation, generation);
        control.shutdown();
        control.store(false, Ordering::Relaxed);
        assert!(!wait_running(&mut state, &tx).await);
        let control = ScanControl::new(true);
        drop(rx);
        assert!(!wait_running(&mut control.subscribe(), &tx).await);
    }
}
