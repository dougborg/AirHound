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
/// First failure is sticky until a new boot creates a new latch. Late startup
/// completion and sibling failures cannot erase its cause.
pub struct Latch(core::sync::atomic::AtomicU8);
impl Default for Latch {
    fn default() -> Self {
        Self::new()
    }
}
impl Latch {
    pub const fn new() -> Self {
        Self(core::sync::atomic::AtomicU8::new(0))
    }
    pub fn running(&self) {
        use core::sync::atomic::Ordering;
        let _ = self
            .0
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
    }
    pub fn fail(&self, failure: Failure) {
        use core::sync::atomic::Ordering;
        // Keep compatibility with the pinned Rust 1.90 ESP toolchain, which
        // predates the try_update replacement used by newer host toolchains.
        #[allow(deprecated)]
        let _ = self
            .0
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                (state < 2).then_some(failure.code())
            });
    }
    pub fn code(&self) -> u8 {
        self.0.load(core::sync::atomic::Ordering::Acquire)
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct BleHealth {
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Failure>,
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
    fn maximum_health_fits_existing_status_frame() {
        let max = u32::MAX;
        let msg = crate::protocol::DeviceMessage::Status {
            scanning: true,
            uptime: max,
            heap_free: max,
            ble_clients: u8::MAX,
            board: "m5stickc_plus2",
            version: crate::protocol::VERSION,
            ble: Some(BleHealth::from_code(
                Failure::IngressReaderBufferTooSmall.code(),
                Some(Ingress {
                    reserved_bytes: max,
                    queued_bytes: max,
                    queued_packets: max,
                    rejected_packets: max,
                    rejected_reports: max,
                    rejected_bytes: max,
                    high_bytes: max,
                    high_packets: max,
                }),
            )),
        };
        let mut bytes = [0; crate::protocol::MAX_MSG_LEN];
        let length =
            crate::comm::serialize_message(&msg, &mut bytes).expect("bounded health fits frame");
        assert!(core::str::from_utf8(&bytes[..length])
            .unwrap()
            .contains("\"scanning\":true"));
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
