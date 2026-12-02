//! M5 runtime UART ownership. No runtime log call waits on the UART.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use airhound::serial_output::{self, Fifo, Step};
use esp_hal::{uart::UartTx, Blocking};

use crate::{LOG_CHANNEL, OUTPUT_DROPS, SERIALIZE_ERRORS};

// The pinned HAL keeps this NOLOAD RTC slow-memory section across supported
// warm resets. All bit patterns are valid for [u32; 4]. Power loss, ROM startup,
// flashing, or layout changes can erase/invalidate it; absence is inconclusive.
struct RetainedMarker([AtomicU32; 4]);
// SAFETY: AtomicU32 has the same bit validity as u32; every retained pattern is
// accepted as storage, and the complete marker is validated before use.
unsafe impl esp_hal::Persistable for RetainedMarker {}

#[esp_hal::ram(unstable(rtc_slow, persistent))]
static FATAL_MARKER: RetainedMarker = RetainedMarker([const { AtomicU32::new(0) }; 4]);

pub fn report_boot_evidence() {
    // Called once before RTOS/radio startup. Consume before logging so a later
    // reset cannot attribute an old valid marker to another boot.
    let words = core::array::from_fn(|index| FATAL_MARKER.0[index].load(Ordering::Relaxed));
    FATAL_MARKER.0[0].store(0, Ordering::Relaxed);
    log::info!(
        "Firmware evidence: revision={} dirty={} reset_pro={:?} reset_app={:?} prior_fatal_hook={}",
        env!("AIRHOUND_FIRMWARE_REVISION"),
        env!("AIRHOUND_FIRMWARE_DIRTY"),
        esp_hal::rtc_cntl::reset_reason(esp_hal::system::Cpu::ProCpu),
        esp_hal::rtc_cntl::reset_reason(esp_hal::system::Cpu::AppCpu),
        airhound::fatal_marker::valid(words),
    );
}

static RUNTIME: AtomicBool = AtomicBool::new(false);
pub static PANICKED: AtomicBool = AtomicBool::new(false);
pub static LOG_DROPS: AtomicU32 = AtomicU32::new(0);
pub static FORMAT_ERRORS: AtomicU32 = AtomicU32::new(0);
pub static WRITE_ERRORS: AtomicU32 = AtomicU32::new(0);

// Internal atomic counters only; callable by the logger without PSRAM access.
pub fn increment(counter: &core::sync::atomic::AtomicU32) {
    let _ = counter.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
        Some(n.saturating_add(1))
    });
}

struct Logger;

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) || PANICKED.load(Ordering::Relaxed) {
            return;
        }
        if !RUNTIME.load(Ordering::Acquire) {
            let printed = critical_section::with(|_| {
                if RUNTIME.load(Ordering::Relaxed) {
                    return false;
                }
                // Before the UART task takes ownership and before radio starts.
                esp_println::println!("{} - {}", record.level(), record.args());
                true
            });
            if printed {
                return;
            }
        }
        match serial_output::enqueue_diagnostic(record.level(), *record.args(), |line| {
            LOG_CHANNEL.try_send(line).is_ok()
        }) {
            serial_output::Enqueue::Queued => {}
            serial_output::Enqueue::Full => {
                increment(&LOG_DROPS);
                increment(&OUTPUT_DROPS);
            }
            serial_output::Enqueue::FormatError => {
                increment(&FORMAT_ERRORS);
                increment(&SERIALIZE_ERRORS);
            }
        }
    }

    fn flush(&self) {}
}

pub fn init() {
    // Called once before the RTOS and radio tasks. Matches ESP_LOG=info in the
    // checked-in firmware configuration; no dynamically allocated filters.
    unsafe {
        log::set_logger_racy(&Logger).unwrap();
        log::set_max_level_racy(log::LevelFilter::Info);
    }
}

pub fn take_runtime_ownership() {
    // The application starts all runtime tasks on this executor. Startup waits
    // for OUTPUT_READY before starting either radio. No boot logger is in flight
    // when this task first runs.
    critical_section::with(|_| RUNTIME.store(true, Ordering::Release));
}

struct HardwareFifo<'a>(&'a mut UartTx<'static, Blocking>);

impl Fifo for HardwareFifo<'_> {
    type Error = esp_hal::uart::TxError;

    fn ready(&mut self) -> bool {
        self.0.write_ready()
    }

    fn write(&mut self, bytes: &[u8]) -> Result<usize, Self::Error> {
        self.0.write(bytes)
    }
}

pub fn step(
    uart: &mut UartTx<'static, Blocking>,
    line: &[u8],
    offset: &mut usize,
) -> Result<Step, ()> {
    critical_section::with(|_| {
        if PANICKED.load(Ordering::Relaxed) {
            return Err(());
        }
        // Public pinned HAL contract: write_ready=true means write will not
        // block. The sole writer and this CS exclude another writer/panic
        // handoff between readiness and the <=16-byte FIFO copy. No wait,
        // formatting, logging, flush, or await occurs under this lock.
        serial_output::step(&mut HardwareFifo(uart), line, offset).map_err(|_| ())
    })
}

/// Fatal ownership transfer used by esp-backtrace before it prints a newline.
/// A partial ordinary line is abandoned, never resumed after the backtrace.
#[no_mangle]
pub extern "Rust" fn custom_pre_backtrace() {
    retain_fatal_marker();
    // Deliberately never release: the panic handler never returns. This also
    // prevents a runtime writer on another core from continuing after handoff.
    let _token = unsafe { critical_section::acquire() };
    PANICKED.store(true, Ordering::Relaxed);
}

// Keep the diagnostic write independent of the legacy fatal UART lock. Identical
// concurrent writers are harmless; interrupted writes may produce a false
// negative, never a partially valid payload. No flash-backed data is accessed.
#[esp_hal::ram]
fn retain_fatal_marker() {
    FATAL_MARKER.0[0].store(0, Ordering::Relaxed);
    FATAL_MARKER.0[1].store(airhound::fatal_marker::VERSION, Ordering::Relaxed);
    FATAL_MARKER.0[2].store(!airhound::fatal_marker::VERSION, Ordering::Relaxed);
    FATAL_MARKER.0[3].store(!airhound::fatal_marker::COMMIT, Ordering::Relaxed);
    FATAL_MARKER.0[0].store(airhound::fatal_marker::COMMIT, Ordering::SeqCst);
}
