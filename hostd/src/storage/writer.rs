//! Bounded, dedicated SQLite writer. Enqueue is nonblocking; finish is a durable
//! barrier and must be called outside an async executor thread.
use super::{invalid, json, EncodedRecord, RecordInput, RecordingMode, Store, MAX_BATCH_RECORDS};
use serde_json::Value;
use std::{
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::{self, JoinHandle},
};

// Independently bound small-record bursts and large payloads. The worker
// may additionally hold one transaction of up to MAX_BATCH_RECORDS records.
const QUEUE_RECORDS: usize = 4096;
const QUEUE_BYTES: usize = 16 * 1024 * 1024;

struct QueuedRecord {
    record: EncodedRecord,
    bytes: Arc<AtomicUsize>,
}

impl QueuedRecord {
    fn into_batch(self) -> EncodedRecord {
        self.bytes
            .fetch_sub(self.record.payload.len(), Ordering::Relaxed);
        self.record
    }
}

enum Command {
    Record(QueuedRecord),
    Transition {
        paused: bool,
        ack: mpsc::SyncSender<io::Result<()>>,
    },
    Finish(bool),
}
type Failure = Arc<Mutex<Option<String>>>;

pub struct Writer {
    pub run_id: String,
    sender: Option<mpsc::SyncSender<Command>>,
    worker: Option<JoinHandle<io::Result<()>>>,
    failure: Failure,
    queued_bytes: Arc<AtomicUsize>,
}

impl Writer {
    /// Queue a lifecycle barrier without blocking ingestion. The returned
    /// acknowledgement is sent only after the transition transaction commits.
    pub fn transition(&self, paused: bool) -> io::Result<mpsc::Receiver<io::Result<()>>> {
        check(&self.failure)?;
        let (ack, received) = mpsc::sync_channel(1);
        let result = self
            .sender
            .as_ref()
            .expect("live writer")
            .try_send(Command::Transition { paused, ack })
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "recording queue full during transition",
                ),
                mpsc::TrySendError::Disconnected(_) => io::Error::other("recording writer stopped"),
            });
        if let Err(error) = &result {
            self.fail(&error.to_string());
        }
        result?;
        Ok(received)
    }
    pub(crate) fn fail(&self, message: &str) {
        remember(&self.failure, message.to_owned());
    }
    /// Returns only after the run and its source metadata are committed. No
    /// receiver should be started before this succeeds.
    pub fn start(
        path: PathBuf,
        mode: RecordingMode,
        config: Value,
        sources: Vec<(String, Value)>,
    ) -> io::Result<Self> {
        Self::start_request(path, mode, config, sources, None)
    }
    pub fn start_request(
        path: PathBuf,
        mode: RecordingMode,
        config: Value,
        sources: Vec<(String, Value)>,
        request: Option<(String, Value)>,
    ) -> io::Result<Self> {
        let (sender, receiver) = mpsc::sync_channel(QUEUE_RECORDS);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let failure: Failure = Arc::default();
        let worker_failure = failure.clone();
        let worker = thread::Builder::new()
            .name("airhound-sqlite".into())
            .spawn(move || {
                let result = (|| {
                    let mut store = Store::open(&path)?;
                    // Validate metadata before creating a run so bad input cannot
                    // leave a partially configured recording behind.
                    let mut ids = std::collections::HashSet::new();
                    for (id, metadata) in &sources {
                        super::identifier(id)?;
                        json(metadata, 65536)?;
                        if !ids.insert(id) {
                            return Err(invalid("duplicate recording source"));
                        }
                    }
                    let run = store.start_request(
                        mode,
                        &config,
                        request.as_ref().map(|(id, value)| (id.as_str(), value)),
                    )?;
                    for (id, metadata) in sources {
                        if let Err(error) = store.add_source(&run, &id, &metadata) {
                            let _ =
                                store.transition(&run, "failed", "source initialization failed");
                            return Err(error);
                        }
                    }
                    if ready_tx.send(run.clone()).is_err() {
                        return Ok(());
                    }
                    let result = consume(&mut store, &run, receiver, &worker_failure);
                    if let Err(error) = &result {
                        // Full storage can prevent even the terminal transaction.
                        // The capture actor retries while idle; restart recovery
                        // marks an unknown unclosed run interrupted, never finished.
                        let _ = store.transition(
                            &run,
                            "failed",
                            &super::failure_reason(&error.to_string()),
                        );
                    }
                    result
                })();
                if let Err(error) = &result {
                    remember(&worker_failure, error.to_string());
                }
                result
            })?;
        let run_id = match ready_rx.recv() {
            Ok(id) => id,
            Err(_) => {
                return match worker.join() {
                    Ok(Err(error)) => Err(error),
                    _ => Err(io::Error::other("recording writer failed during startup")),
                };
            }
        };
        Ok(Self {
            run_id,
            sender: Some(sender),
            worker: Some(worker),
            failure,
            queued_bytes: Arc::default(),
        })
    }

    /// Acceptance means queued, not committed. Any rejection permanently fails
    /// this recording, so a caller cannot ignore a gap and later report success.
    pub fn append(&self, record: RecordInput) -> io::Result<()> {
        let result = (|| {
            check(&self.failure)?;
            let record = record.encode()?;
            let size = record.payload.len();
            self.queued_bytes
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                    (used + size <= QUEUE_BYTES).then_some(used + size)
                })
                .map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "recording queue full (payload byte limit); capture must stop",
                    )
                })?;
            self.sender
                .as_ref()
                .expect("live writer")
                .try_send(Command::Record(QueuedRecord {
                    record,
                    bytes: self.queued_bytes.clone(),
                }))
                .map_err(|error| {
                    self.queued_bytes.fetch_sub(size, Ordering::Relaxed);
                    match error {
                        mpsc::TrySendError::Full(_) => io::Error::new(
                            io::ErrorKind::WouldBlock,
                            "recording queue full; capture must stop",
                        ),
                        mpsc::TrySendError::Disconnected(_) => {
                            io::Error::other("recording writer stopped")
                        }
                    }
                })
        })();
        if let Err(error) = &result {
            remember(&self.failure, error.to_string());
        }
        result
    }

    /// Call after receivers have stopped and their output is drained. A failed
    /// capture still drains accepted records, but is never marked finished.
    pub fn finish(mut self, capture_succeeded: bool) -> io::Result<()> {
        let sender = self.sender.take().expect("live writer");
        let sent = sender.send(Command::Finish(capture_succeeded));
        drop(sender);
        self.worker
            .take()
            .expect("live worker")
            .join()
            .map_err(|_| io::Error::other("recording writer panicked"))??;
        sent.map_err(|_| io::Error::other("recording writer stopped before finish"))?;
        check(&self.failure)
    }
}

// Dropping without finish closes the queue. The worker drains accepted records
// but leaves the run open for interruption recovery; Drop cannot certify finish.
fn remember(failure: &Failure, message: String) {
    failure
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert(message);
}
fn check(failure: &Failure) -> io::Result<()> {
    match &*failure.lock().unwrap_or_else(|p| p.into_inner()) {
        Some(message) => Err(io::Error::other(message.clone())),
        None => Ok(()),
    }
}
fn consume(
    store: &mut Store,
    run: &str,
    receiver: mpsc::Receiver<Command>,
    failure: &Failure,
) -> io::Result<()> {
    let mut pending = None;
    loop {
        let command = pending.take().or_else(|| receiver.recv().ok());
        match command {
            Some(Command::Record(first)) => {
                let mut batch = vec![first.into_batch()];
                while batch.len() < MAX_BATCH_RECORDS {
                    match receiver.try_recv() {
                        Ok(Command::Record(record)) => batch.push(record.into_batch()),
                        Ok(other) => {
                            pending = Some(other);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                store.append_encoded(run, &batch)?;
            }
            Some(Command::Finish(succeeded)) => {
                let healthy = check(failure);
                let state = if succeeded && healthy.is_ok() {
                    "finished"
                } else {
                    "failed"
                };
                // The first terminal transition is final. Persist the sticky failure
                // here, before the worker returns it to the capture owner.
                let reason = healthy
                    .as_ref()
                    .err()
                    .map(|error| super::failure_reason(&error.to_string()));
                store.transition(
                    run,
                    state,
                    reason
                        .as_deref()
                        .unwrap_or("capture stopped; accepted records committed"),
                )?;
                return healthy;
            }
            Some(Command::Transition { paused, ack }) => {
                let result = store.transition(
                    run,
                    if paused { "paused" } else { "recording" },
                    if paused {
                        "pause requested; receiver stop acknowledgement is separate"
                    } else {
                        "resume requested; receiver readiness is separate"
                    },
                );
                let reply = result
                    .as_ref()
                    .map(|_| ())
                    .map_err(|error| io::Error::new(error.kind(), error.to_string()));
                let _ = ack.send(reply);
                result?;
            }
            None => return Ok(()),
        }
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;

    // Fill the real bounded channel before polling the worker, independently
    // of the scheduler, host filesystem or throughput of the test machine.
    fn held_writer() -> (Writer, mpsc::Receiver<Command>) {
        let (sender, receiver) = mpsc::sync_channel(QUEUE_RECORDS);
        (
            Writer {
                run_id: "test".into(),
                sender: Some(sender),
                worker: None,
                failure: Arc::default(),
                queued_bytes: Arc::default(),
            },
            receiver,
        )
    }

    fn record(sequence: i64) -> RecordInput {
        RecordInput {
            source_id: "receiver-a".into(),
            received_at_us: sequence,
            payload: serde_json::json!({"type":"observation", "sequence":sequence}),
        }
    }

    #[test]
    fn queue_overflow_is_permanent_even_after_capacity_returns() {
        let (writer, receiver) = held_writer();
        for i in 0..QUEUE_RECORDS {
            writer.append(record(i as i64)).unwrap();
        }
        let before = writer.queued_bytes.load(Ordering::Relaxed);
        assert_eq!(
            writer.append(record(0)).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(writer.queued_bytes.load(Ordering::Relaxed), before);
        let Command::Record(first) = receiver.recv().unwrap() else {
            panic!()
        };
        first.into_batch();
        assert!(writer.append(record(1)).is_err());
        assert!(writer.transition(true).is_err());
    }

    #[test]
    fn overflow_drains_accepted_prefix_and_persists_failure_even_on_successful_finish() {
        use crate::storage::tests::{setup, Fixture};
        let fixture = Fixture::new();
        let (mut store, run) = setup(&fixture);
        let (mut writer, receiver) = held_writer();
        for i in 0..QUEUE_RECORDS {
            writer.append(record(i as i64)).unwrap();
        }
        let failure = writer.append(record(QUEUE_RECORDS as i64)).unwrap_err();
        assert_eq!(failure.kind(), io::ErrorKind::WouldBlock);
        let sender = writer.sender.take().unwrap();
        let finish = thread::spawn(move || sender.send(Command::Finish(true)).unwrap());
        let result = consume(&mut store, &run, receiver, &writer.failure);
        finish.join().unwrap();
        assert_eq!(result.unwrap_err().to_string(), failure.to_string());
        let (state, count, reason): (String, i64, String) = store
            .connection
            .query_row(
                "SELECT runs.state,record_count,transitions.reason FROM runs
             JOIN transitions ON runs.id=transitions.run_id
             WHERE runs.id=?1 AND transitions.state='failed'",
                [&run],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(state, "failed");
        assert_eq!(count, QUEUE_RECORDS as i64);
        assert_eq!(reason, failure.to_string());
        assert!(reason.contains("recording queue full"));
    }

    #[test]
    fn payload_budget_is_independent_of_queue_slots_and_released_on_dequeue() {
        use crate::storage::MAX_RECORD_BYTES;
        let (writer, receiver) = held_writer();
        let mut large = record(0);
        large.payload["data"] = Value::String(String::new());
        let overhead = large.encode().unwrap().payload.len();
        large.payload["data"] = Value::String("x".repeat(MAX_RECORD_BYTES - overhead));
        for _ in 0..QUEUE_BYTES / MAX_RECORD_BYTES {
            writer.append(large.clone()).unwrap();
        }
        assert_eq!(writer.queued_bytes.load(Ordering::Relaxed), QUEUE_BYTES);
        let Command::Record(first) = receiver.recv().unwrap() else {
            panic!()
        };
        first.into_batch();
        writer.append(large).unwrap();
        let error = writer.append(record(1)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert!(error.to_string().contains("payload byte limit"));
        let Command::Record(next) = receiver.recv().unwrap() else {
            panic!()
        };
        next.into_batch();
        assert!(writer.append(record(2)).is_err());
    }

    #[test]
    fn held_writer_drains_multi_second_burst_in_order_across_barriers() {
        use crate::storage::tests::{setup, Fixture};
        let fixture = Fixture::new();
        let (mut store, run) = setup(&fixture);
        // Observe committed count at each transition without wall-clock races.
        store
            .connection
            .execute_batch(
                "CREATE TEMP TABLE observed(state TEXT, count INTEGER);
             CREATE TEMP TRIGGER observe AFTER INSERT ON transitions BEGIN
                INSERT INTO observed SELECT NEW.state,record_count FROM runs WHERE id=NEW.run_id;
             END;",
            )
            .unwrap();
        let (writer, receiver) = held_writer();
        for i in 0..3200 {
            writer.append(record(i)).unwrap();
        }
        let paused = writer.transition(true).unwrap();
        writer.append(record(3200)).unwrap();
        let resumed = writer.transition(false).unwrap();
        writer.append(record(3201)).unwrap();
        writer
            .sender
            .as_ref()
            .unwrap()
            .try_send(Command::Finish(true))
            .unwrap();
        assert!(matches!(paused.try_recv(), Err(mpsc::TryRecvError::Empty)));
        consume(&mut store, &run, receiver, &writer.failure).unwrap();
        paused.try_recv().unwrap().unwrap();
        resumed.try_recv().unwrap().unwrap();
        assert_eq!(writer.queued_bytes.load(Ordering::Relaxed), 0);
        let transitions: Vec<(String, i64)> = store
            .connection
            .prepare("SELECT state,count FROM observed ORDER BY rowid")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            transitions,
            [
                ("paused".into(), 3200),
                ("recording".into(), 3201),
                ("finished".into(), 3202)
            ]
        );
        let records: Vec<i64> = store
            .connection
            .prepare("SELECT json_extract(payload_json,'$.sequence') FROM records ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(records.into_iter().eq(0..3202));
    }
}
