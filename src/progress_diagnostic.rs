//! Opt-in ESP32 diagnostic; no peripheral/storage/task footprint when disabled.
use airhound::retained_progress::{self as model, Task};
use core::sync::atomic::{fence, AtomicBool, AtomicU32, Ordering};

struct Retained([AtomicU32; model::WORDS]);
// SAFETY: all bit patterns are valid; boot validates the header and fields.
unsafe impl esp_hal::Persistable for Retained {}
#[esp_hal::ram(unstable(rtc_slow, persistent))]
static RECORD: Retained = Retained([const { AtomicU32::new(0) }; model::WORDS]);
static ARMED: AtomicBool = AtomicBool::new(false);

pub fn boot() -> bool {
    let mut prior = core::array::from_fn(|i| RECORD.0[i].load(Ordering::Relaxed));
    // Consume before any logging. Never attribute a logging reset to this boot.
    RECORD.0[0].store(0, Ordering::SeqCst);
    let valid = model::valid(&prior);
    if valid {
        log::info!(
        "Progress evidence: valid={} version={} selftest={} revision={:08x}{:08x}{:08x}{:08x}{:08x} dirty={} mode={} feeder={:08x} button={:08x} display={:08x} uart={:08x} filter={:08x}",
        valid, prior[1], valid && prior[15] == model::SELFTEST,
        prior[4], prior[5], prior[6], prior[7], prior[8], prior[9], prior[3],
        prior[10], prior[11], prior[12], prior[13], prior[14],
    );
    } else {
        log::info!("Progress evidence: unavailable (uninitialized, reset-cleared, incompatible or corrupt)");
    }
    if !model::initialize(
        &mut prior,
        env!("AIRHOUND_FIRMWARE_REVISION"),
        env!("AIRHOUND_FIRMWARE_DIRTY"),
        cfg!(feature = "m5-retained-progress-selftest"),
    ) {
        log::warn!("Progress evidence disabled: build metadata unavailable");
        return false;
    }
    for (slot, word) in RECORD.0[1..].iter().zip(&prior[1..]) {
        slot.store(*word, Ordering::Relaxed);
    }
    // Xtensa atomics' SeqCst fence/store supply MEMW ordering before publishing
    // the commit. This is not a power-loss durability guarantee; retention must
    // pass the exact-board/watchdog/boot-chain trial described in the runbook.
    fence(Ordering::SeqCst);
    RECORD.0[0].store(model::COMMIT, Ordering::SeqCst);
    true
}

/// Exactly one task writes each slot. No RMW, locks, formatting, allocation,
/// clock read or PSRAM access. Records are not a coherent multi-task snapshot.
#[esp_hal::ram]
pub fn mark(task: Task, phase: u8) {
    let slot = &RECORD.0[model::SLOT_START + task as usize];
    slot.store(
        model::next(slot.load(Ordering::Relaxed), phase),
        Ordering::Relaxed,
    );
}

#[embassy_executor::task]
pub async fn feeder(mut wdt: esp_hal::timer::timg::Wdt<esp_hal::peripherals::TIMG1<'static>>) {
    use esp_hal::timer::timg::MwdtStage;
    wdt.set_timeout(
        MwdtStage::Stage0,
        esp_hal::time::Duration::from_millis(model::TIMEOUT_MS),
    );
    // On ESP32 action3 resets the digital main system, excluding RTC (TRM
    // 11.3.2). HAL enable sets action3 and disables subsequent stages. Do NOT
    // substitute CPU-only reset: TIMG1 CPU reset affects only APP_CPU.
    wdt.enable();
    wdt.feed();
    mark(Task::Feeder, 3);
    ARMED.store(true, Ordering::Release);
    report();
    loop {
        mark(Task::Feeder, 2);
        wdt.feed();
        mark(Task::Feeder, 3);
        embassy_time::Timer::after(embassy_time::Duration::from_millis(model::FEED_MS)).await;
    }
}

/// Reserved health admission bypasses the four-entry best-effort log channel.
/// Still bounded/best-effort: repeat from the existing status task, and require
/// an observed receipt before a gesture. Never await admission or UART here.
#[inline(never)]
pub fn report() {
    let configured = ARMED.load(Ordering::Acquire);
    let progress = RECORD.0[model::SLOT_START + Task::Feeder as usize].load(Ordering::Relaxed);
    match model::readiness_line(
        configured,
        cfg!(feature = "m5-retained-progress-selftest"),
        progress,
    ) {
        Ok(line) => {
            crate::psram_output::publish_bytes(line.as_bytes(), airhound::output_pool::Kind::Health)
        }
        Err(_) => {
            crate::serial_console::increment(&crate::SERIALIZE_ERRORS);
            crate::serial_console::increment(&crate::serial_console::FORMAT_ERRORS);
        }
    }
}

#[cfg(feature = "m5-retained-progress-selftest")]
pub fn selftest_ready() -> bool {
    ARMED.load(Ordering::Acquire)
}

#[cfg(feature = "m5-retained-progress-selftest")]
#[esp_hal::ram]
pub fn intentional_stall() -> ! {
    RECORD.0[15].store(model::SELFTEST, Ordering::SeqCst);
    fence(Ordering::SeqCst);
    // Independent hardware expiry must work even though no Embassy task runs.
    loop {
        core::hint::spin_loop();
    }
}

// Single-use handshake; the button task keeps polling normally while the
// display owns a request. No waiter can strand buttons on display failure.
#[cfg(feature = "m5-retained-progress-selftest")]
pub static REBOOT_NOTICE: model::RebootNotice = model::RebootNotice::new();
