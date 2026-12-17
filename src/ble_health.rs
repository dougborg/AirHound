//! Bounded BLE health independent of Wi-Fi's scanning state.
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Initializing,
    Running,
    Failed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Failure {
    IngressMemory = 2,
    IngressMalformed = 3,
    IngressOversized = 4,
    IngressProtectedOverflow = 5,
    IngressReaderBufferTooSmall = 6,
    InitializationFailed = 7,
    ScanStartFailed = 8,
    IngressMixedReadMode = 9,
}
impl Failure {
    pub const fn code(self) -> u8 {
        self as u8
    }
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            2 => Some(Self::IngressMemory),
            3 => Some(Self::IngressMalformed),
            4 => Some(Self::IngressOversized),
            5 => Some(Self::IngressProtectedOverflow),
            6 => Some(Self::IngressReaderBufferTooSmall),
            7 => Some(Self::InitializationFailed),
            8 => Some(Self::ScanStartFailed),
            9 => Some(Self::IngressMixedReadMode),
            _ => None,
        }
    }
}
/// Optional detail under the legacy scan_start_failed reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Retune {
    DisableFailed = 1,
    DisableTimeout,
    SelectorMismatch,
    EnableFailed,
    EnableTimeout,
    AckClosed,
}

impl Retune {
    pub const ALL: [Self; 6] = [
        Self::DisableFailed,
        Self::DisableTimeout,
        Self::SelectorMismatch,
        Self::EnableFailed,
        Self::EnableTimeout,
        Self::AckClosed,
    ];
}

/// First failure is sticky until a new boot creates a new latch. Late startup
/// completion and sibling failures cannot erase its cause.
pub struct Latch {
    state: core::sync::atomic::AtomicU32,
    ordinal: core::sync::atomic::AtomicU32,
}
impl Default for Latch {
    fn default() -> Self {
        Self::new()
    }
}
impl Latch {
    pub const fn new() -> Self {
        Self {
            state: core::sync::atomic::AtomicU32::new(0),
            ordinal: core::sync::atomic::AtomicU32::new(0),
        }
    }
    pub fn running(&self) {
        use core::sync::atomic::Ordering;
        let _ = self
            .state
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
    }
    pub fn fail(&self, failure: Failure) {
        self.latch(failure.code().into());
    }
    // Publish the reason, stage and optional controller status atomically.
    pub fn fail_retune(
        &self,
        stage: Retune,
        status: Option<core::num::NonZeroU8>,
        attempt: Option<Attempt>,
    ) {
        use core::sync::atomic::Ordering;
        let attempt = attempt.filter(|(_, previous, requested)| {
            stage != Retune::AckClosed
                && previous != requested
                && [*previous, *requested]
                    .into_iter()
                    .flatten()
                    .all(|c| (37..=39).contains(&c))
        });
        let status =
            status.filter(|_| matches!(stage, Retune::DisableFailed | Retune::EnableFailed));
        // A nonzero ordinal reserves the single retune failure slot. The
        // release on state publishes it only if this was the first fault.
        let channels = if let Some((n, previous, requested)) = attempt {
            if self
                .ordinal
                .compare_exchange(0, n.get(), Ordering::Relaxed, Ordering::Relaxed)
                .is_err()
            {
                return;
            }
            let mode = |ch: Option<u8>| ch.map_or(0, |c| c - 36);
            0x80 | mode(previous) << 2 | mode(requested)
        } else {
            0
        };
        let status = status.map_or(0, core::num::NonZeroU8::get);
        self.latch(u32::from_le_bytes([
            Failure::ScanStartFailed.code(),
            stage as u8,
            status,
            channels,
        ]));
    }
    fn latch(&self, code: u32) {
        use core::sync::atomic::Ordering;
        // Keep compatibility with the pinned Rust 1.90 ESP toolchain, which
        // predates the try_update replacement used by newer host toolchains.
        #[allow(deprecated)]
        let _ = self
            .state
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                (state < 2).then_some(code)
            });
    }
    pub fn code(&self) -> u8 {
        self.state.load(core::sync::atomic::Ordering::Acquire) as u8
    }
    pub fn snapshot(&self, ingress: Option<Ingress>) -> BleHealth {
        let [code, stage, status, channels] = self
            .state
            .load(core::sync::atomic::Ordering::Acquire)
            .to_le_bytes();
        let mut health = BleHealth::from_code(code, ingress);
        health.retune = Retune::ALL.into_iter().find(|v| *v as u8 == stage);
        if channels != 0 {
            let channel = |mode: u8| (mode != 0).then_some(mode + 36);
            health.attempt = core::num::NonZeroU32::new(
                self.ordinal.load(core::sync::atomic::Ordering::Relaxed),
            )
            .map(|n| (n, channel((channels >> 2) & 3), channel(channels & 3)));
        }
        health.hci_status = core::num::NonZeroU8::new(status);
        health
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Ingress {
    /// Queue payload reservation; excludes allocator header and rounding.
    pub reserved_bytes: u32,
    pub queued_bytes: u32,
    pub queued_packets: u32,
    pub rejected_packets: u32,
    pub rejected_reports: u32,
    pub rejected_bytes: u32,
    pub high_bytes: u32,
    pub high_packets: u32,
}
/// One-based retune number, previous setting and requested setting. None
/// denotes automatic mode. Compact tuple keeps the maximum frame under 512 B.
pub type Attempt = (core::num::NonZeroU32, Option<u8>, Option<u8>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct BleHealth {
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Failure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retune: Option<Retune>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempt: Option<Attempt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hci_status: Option<core::num::NonZeroU8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ingress: Option<Ingress>,
}
impl BleHealth {
    pub fn from_code(code: u8, ingress: Option<Ingress>) -> Self {
        let reason = Failure::from_code(code);
        Self {
            state: if reason.is_some() {
                State::Failed
            } else if code == 1 {
                State::Running
            } else {
                State::Initializing
            },
            reason,
            retune: None,
            hci_status: None,
            attempt: None,
            ingress,
        }
    }
}
/// Stop polling BLE sibling futures as soon as terminal evidence is signalled.
/// The caller retains the SDK controller itself; dropping that controller may
/// enter blocking SDK teardown, which is not part of failure recovery here.
#[cfg(any(feature = "firmware", test))]
#[inline(always)]
pub fn until_terminal<W, T>(work: W, terminal: T) -> embassy_futures::select::Select<W, T>
where
    W: core::future::Future,
    T: core::future::Future,
{
    // Return the combinator directly: an async wrapper duplicates storage for
    // the large BLE future inside the statically allocated embedded task.
    embassy_futures::select::select(work, terminal)
}

/// Isolate startup-only polling scratch from the long-lived radio task frame.
/// This contains exactly the inner future; it adds no allocation or async state.
#[cfg(any(feature = "firmware", test))]
#[repr(transparent)]
pub struct StartupPoll<F>(F);

#[cfg(any(feature = "firmware", test))]
pub fn startup_poll<F: core::future::Future>(future: F) -> StartupPoll<F> {
    StartupPoll(future)
}

#[cfg(any(feature = "firmware", test))]
impl<F: core::future::Future> core::future::Future for StartupPoll<F> {
    type Output = F::Output;

    #[inline(never)]
    fn poll(
        self: core::pin::Pin<&mut Self>,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Self::Output> {
        // SAFETY: the private field is structurally pinned. No mutable accessor
        // or custom Drop can move it after this wrapper has been pinned.
        unsafe { self.map_unchecked_mut(|this| &mut this.0) }.poll(cx)
    }
}

pub fn clear_clients_and_drain(
    clients: &core::sync::atomic::AtomicU8,
    mut take_one: impl FnMut() -> bool,
) -> u32 {
    clients.store(0, core::sync::atomic::Ordering::Release);
    let mut drained = 0u32;
    while take_one() {
        drained = drained.saturating_add(1);
    }
    drained
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_poll_preserves_result_and_cancellation_without_extra_storage() {
        use core::{
            cell::Cell,
            future::Future,
            pin::pin,
            task::{Context, Poll, Waker},
        };
        let dropped = Cell::new(0);
        struct Guard<'a>(&'a Cell<u8>);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        {
            let future = startup_poll(async {
                let guard = Guard(&dropped);
                core::future::pending::<()>().await;
                drop(guard);
            });
            assert_eq!(
                core::mem::size_of_val(&future),
                core::mem::size_of_val(&future.0)
            );
            let mut future = pin!(future);
            assert!(future
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending());
        }
        assert_eq!(dropped.get(), 1);
        let mut ready = pin!(startup_poll(core::future::ready(Err::<(), u8>(7))));
        assert_eq!(
            ready.as_mut().poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(Err(7))
        );
    }

    #[test]
    fn terminal_signal_cancels_ble_siblings_and_clears_notification_backlog() {
        use core::{
            cell::Cell,
            future::Future,
            pin::pin,
            task::{Context, Poll, Waker},
        };
        use embassy_sync::{blocking_mutex::raw::NoopRawMutex, signal::Signal};
        struct Guard<'a>(&'a Cell<u8>);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let dropped = Cell::new(0);
        let polls = Cell::new(0);
        let terminal = Signal::<NoopRawMutex, ()>::new();
        let sibling = || async {
            let guard = Guard(&dropped);
            polls.set(polls.get() + 1);
            core::future::pending::<()>().await;
            drop(guard);
        };
        let work = embassy_futures::join::join3(sibling(), sibling(), sibling());
        {
            let mut supervised = pin!(until_terminal(work, terminal.wait()));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(supervised.as_mut().poll(&mut cx).is_pending());
            assert_eq!(polls.get(), 3);
            assert_eq!(dropped.get(), 0);
            terminal.signal(());
            assert!(matches!(
                supervised.as_mut().poll(&mut cx),
                Poll::Ready(embassy_futures::select::Either::Second(()))
            ));
        }
        assert_eq!(dropped.get(), 3);
        let clients = core::sync::atomic::AtomicU8::new(1);
        let mut backlog = std::collections::VecDeque::from([1, 2, 3]);
        assert_eq!(
            clear_clients_and_drain(&clients, || {
                assert_eq!(clients.load(core::sync::atomic::Ordering::Acquire), 0);
                backlog.pop_front().is_some()
            }),
            3
        );
        assert!(backlog.is_empty());
    }
    #[test]
    fn terminal_failure_survives_both_startup_completion_orderings() {
        for running_first in [false, true] {
            let latch = Latch::new();
            if running_first {
                latch.running();
            }
            latch.fail(Failure::IngressProtectedOverflow);
            latch.running();
            latch.fail(Failure::ScanStartFailed);
            assert_eq!(
                Failure::from_code(latch.code()),
                Some(Failure::IngressProtectedOverflow)
            );
        }
        let fresh = Latch::new();
        assert_eq!(fresh.code(), 0);
        fresh.running();
        assert_eq!(fresh.code(), 1);
    }
    #[test]
    fn retune_details_are_sticky_and_never_invent_channels_or_status() {
        let n = core::num::NonZeroU32::MAX;
        let status = core::num::NonZeroU8::new(12);
        for previous in [None, Some(0), Some(38), Some(39), Some(255)] {
            let latch = Latch::new();
            let attempt = Some((n, previous, Some(39)));
            latch.fail_retune(Retune::EnableTimeout, status, attempt);
            latch.fail_retune(Retune::DisableFailed, status, Some((n, Some(37), None)));
            let health = latch.snapshot(None);
            assert_eq!(health.retune, Some(Retune::EnableTimeout));
            assert_eq!(health.hci_status, None);
            assert_eq!(
                health.attempt,
                if matches!(previous, None | Some(38)) {
                    attempt
                } else {
                    None
                }
            );
        }
        let latch = Latch::new();
        latch.fail(Failure::IngressMalformed);
        latch.fail_retune(Retune::DisableFailed, status, Some((n, Some(39), None)));
        assert_eq!(
            latch.snapshot(None),
            BleHealth::from_code(Failure::IngressMalformed.code(), None)
        );
    }

    #[test]
    fn maximum_health_fits_existing_status_frame() {
        let max = u32::MAX;
        let latch = Latch::new();
        latch.running();
        latch.fail_retune(
            Retune::DisableFailed,
            core::num::NonZeroU8::new(255),
            Some((core::num::NonZeroU32::MAX, None, Some(39))),
        );
        latch.fail(Failure::InitializationFailed);
        let msg = crate::protocol::DeviceMessage::Status {
            scanning: false,
            uptime: max,
            heap_free: max,
            ble_clients: u8::MAX,
            board: "m5stickc_plus2",
            version: crate::protocol::VERSION,
            ble: Some(latch.snapshot(Some(Ingress {
                reserved_bytes: max,
                queued_bytes: max,
                queued_packets: max,
                rejected_packets: max,
                rejected_reports: max,
                rejected_bytes: max,
                high_bytes: max,
                high_packets: max,
            }))),
        };
        let mut bytes = [0; crate::protocol::MAX_MSG_LEN];
        let length =
            crate::comm::serialize_message(&msg, &mut bytes).expect("bounded health fits frame");
        let text = core::str::from_utf8(&bytes[..length]).unwrap();
        assert!(text.contains(r#""retune":"disable_failed""#));
        assert!(text.contains(r#""attempt":[4294967295,null,39]"#));
        assert!(text.contains(r#""hci_status":255"#));
        assert!(text.contains(r#""scanning":false"#));
    }
    #[test]
    fn failure_codes_are_typed_and_independent_of_wifi() {
        for failure in [
            Failure::IngressMemory,
            Failure::IngressMalformed,
            Failure::IngressOversized,
            Failure::IngressProtectedOverflow,
            Failure::IngressReaderBufferTooSmall,
            Failure::InitializationFailed,
            Failure::ScanStartFailed,
            Failure::IngressMixedReadMode,
        ] {
            let health = BleHealth::from_code(failure.code(), Some(Ingress::default()));
            assert_eq!(health.state, State::Failed);
            assert_eq!(health.reason, Some(failure));
        }
        assert_eq!(BleHealth::from_code(0, None).state, State::Initializing);
        assert_eq!(BleHealth::from_code(1, None).state, State::Running);
    }
}
