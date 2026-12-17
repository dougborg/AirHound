//! AirHound — RF wardriving companion device
//!
//! A thin sensor/relay that scans WiFi and BLE, filters results against
//! known surveillance device signatures, and emits matches as NDJSON
//! over BLE GATT notifications and serial.
//!
//! The companion app (DeFlock or similar) handles analysis, scoring,
//! alerting, GPS tagging, and storage.

#![no_std]
#![no_main]

extern crate alloc;

use esp_backtrace as _;

esp_bootloader_esp_idf::esp_app_desc!();

// Hardware-specific modules (binary crate only)
#[cfg(any(feature = "m5stickc", feature = "xiao"))]
mod buzzer;
#[cfg(feature = "m5stickc")]
mod display;
mod memory;
#[cfg(feature = "m5stickc")]
mod psram_output;
#[cfg(feature = "m5stickc")]
mod serial_console;
#[cfg(all(feature = "m5-retained-progress", not(feature = "m5stickc")))]
compile_error!("m5-retained-progress requires m5stickc");
#[cfg(feature = "m5-retained-progress")]
mod progress_diagnostic;

// Re-export library modules so binary submodules (display, buzzer) can use crate::*
pub(crate) use airhound::{
    board, comm, defaults, filter, mac_index, odid, protocol, scanner, watchlist,
};

use core::cell::{Cell, RefCell};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use critical_section::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer};
use esp_hal::interrupt::software::SoftwareInterruptControl;
use esp_hal::timer::timg::TimerGroup;
use static_cell::StaticCell;

use trouble_host::prelude::*;

use airhound::rules::MatchCategory;
use comm::LineReader;
use filter::{
    filter_ble_with_rules, filter_wifi_with_rules, format_mac, BleScanInput, FilterConfig,
    WiFiScanInput,
};
use mac_index::MacIndex;
#[cfg(not(feature = "m5stickc"))]
use protocol::MAX_MSG_LEN;
use protocol::{DeviceMessage, HostCommand, MacString, MsgBuffer, VERSION};
use scanner::{BleEvent, ScanEvent, WiFiEvent};
use watchlist::Watchlist;

// BLE health is independent of the Wi-Fi scanning control. A failed radio
// cannot be relabeled running by a late completion from a cancelled startup.
static BLE_HEALTH: airhound::ble_health::Latch = airhound::ble_health::Latch::new();

fn report_ble_failure(failure: airhound::ble_health::Failure) {
    BLE_HEALTH.fail(failure);
    publish_health_record(airhound::health_output::Record::Status);
}

#[cfg(feature = "m5stickc")]
fn ingress_failure() -> Option<airhound::ble_health::Failure> {
    use airhound::ble_health::Failure;
    use esp_radio::ble::RxIngressFault;
    esp_radio::ble::ingress_status()
        .fault
        .map(|fault| match fault {
            RxIngressFault::Malformed => Failure::IngressMalformed,
            RxIngressFault::Oversized => Failure::IngressOversized,
            RxIngressFault::ProtectedOverflow => Failure::IngressProtectedOverflow,
            RxIngressFault::ReaderBufferTooSmall => Failure::IngressReaderBufferTooSmall,
            RxIngressFault::MixedReadMode => Failure::IngressMixedReadMode,
        })
}

fn ble_health() -> airhound::ble_health::BleHealth {
    #[cfg(feature = "m5stickc")]
    let ingress = {
        let status = esp_radio::ble::ingress_status();
        Some(airhound::ble_health::Ingress {
            reserved_bytes: status.reserved_bytes as u32,
            queued_bytes: status.bytes as u32,
            queued_packets: status.packets as u32,
            rejected_packets: status.counters.rejected_packets,
            rejected_reports: status.counters.rejected_reports,
            rejected_bytes: status.counters.rejected_bytes,
            high_bytes: status.counters.high_bytes as u32,
            high_packets: status.counters.high_packets as u32,
        })
    };
    #[cfg(not(feature = "m5stickc"))]
    let ingress = None;
    BLE_HEALTH.snapshot(ingress)
}

// ── BLE GATT server definition ──────────────────────────────────────
//
// Moved from comm.rs — proc macros depend on trouble-host which is
// firmware-only. The UUID constants in comm::ble_uuids are the canonical
// source; proc macros require string literals.

#[gatt_service(uuid = "4a690001-1c4a-4e3c-b5d8-f47b2e1c0a9d")]
struct AirHoundGattService {
    /// TX — observations, match metadata and status, notify-only.
    /// Messages are chunked into BLE_MAX_NOTIFY-sized pieces.
    /// The companion accumulates until it sees '\n' (NDJSON delimiter).
    #[characteristic(uuid = "4a690002-1c4a-4e3c-b5d8-f47b2e1c0a9d", notify)]
    tx: [u8; 20],

    /// RX — host commands, write-only.
    /// Companion sends NDJSON commands which are accumulated via LineReader.
    #[characteristic(uuid = "4a690003-1c4a-4e3c-b5d8-f47b2e1c0a9d", write)]
    rx: [u8; 20],
}

/// Top-level AirHound GATT server.
#[gatt_server]
struct AirHoundServer {
    airhound_service: AirHoundGattService,
}

// ── Channel type aliases ──────────────────────────────────────────────

// Favor compact scan events over 512-byte output slots in scarce internal RAM.
#[cfg(feature = "m5stickc")]
type ScanChannel = Channel<CriticalSectionRawMutex, ScanEvent, 20>;
#[cfg(all(feature = "esp32", not(feature = "m5stickc")))]
type ScanChannel = Channel<CriticalSectionRawMutex, ScanEvent, 8>;
// ESP32-S3 (XIAO): 16 slots — ample DRAM
#[cfg(not(feature = "esp32"))]
type ScanChannel = Channel<CriticalSectionRawMutex, ScanEvent, 16>;
#[cfg(not(feature = "m5stickc"))]
const OUTPUT_CAPACITY: usize = 8;
#[cfg(not(feature = "m5stickc"))]
type OutputChannel = Channel<CriticalSectionRawMutex, MsgBuffer, OUTPUT_CAPACITY>;
#[cfg(not(feature = "m5stickc"))]
type OutputSender<'a> =
    embassy_sync::channel::Sender<'a, CriticalSectionRawMutex, MsgBuffer, OUTPUT_CAPACITY>;
#[cfg(feature = "m5stickc")]
struct OutputSender<'a>(core::marker::PhantomData<&'a ()>);
// Keep the M5 stack reserve while adding live control. Only optional
// GATT notifications use this queue. UART and radio ingress are unchanged.
const GATT_OUTPUT_CAPACITY: usize = if cfg!(feature = "m5stickc") { 2 } else { 4 };
type BleOutputChannel = Channel<CriticalSectionRawMutex, MsgBuffer, GATT_OUTPUT_CAPACITY>;
type CommandChannel = Channel<CriticalSectionRawMutex, Option<HostCommand>, 4>;

// ── Static channels and shared state ─────────────────────────────────

// One-shot startup handshakes: no radio capture until consumers and the
// initial display transition have finished. Signals retain early completion.
static FILTER_READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static OUTPUT_READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();
#[cfg(feature = "m5stickc")]
pub(crate) static DISPLAY_READY: Signal<CriticalSectionRawMutex, bool> = Signal::new();

/// Static channel for scan events from WiFi sniffer ISR + BLE scan task
pub(crate) static SCAN_CHANNEL: ScanChannel = Channel::new();

/// Static channel for serialized output messages
#[cfg(not(feature = "m5stickc"))]
static OUTPUT_CHANNEL: OutputChannel = Channel::new();
#[cfg(feature = "m5stickc")]
static LOG_CHANNEL: Channel<CriticalSectionRawMutex, MsgBuffer, 4> = Channel::new();

/// Static channel for host commands
static CMD_CHANNEL: CommandChannel = Channel::new();

/// Static channel for BLE output — serial task clones messages here
/// for the GATT server to send as notifications.
static BLE_OUTPUT_CHANNEL: BleOutputChannel = Channel::new();

/// Static filter config — shared between tasks via critical-section Mutex.
/// Safe on Embassy's single-threaded executor; the Mutex only guards against
/// ISR access (WiFi sniffer callback).
static FILTER_CONFIG: Mutex<Cell<FilterConfig>> = Mutex::new(Cell::new(FilterConfig::new()));

/// Whether scanning is active (toggled by host Start/Stop commands)
pub(crate) static SCANNING: AtomicBool = AtomicBool::new(true);

/// Number of connected BLE clients
static BLE_CLIENTS: AtomicU8 = AtomicU8::new(0);

/// Match counters for display
pub(crate) static WIFI_MATCH_COUNT: AtomicU32 = AtomicU32::new(0);
pub(crate) static BLE_MATCH_COUNT: AtomicU32 = AtomicU32::new(0);
pub(crate) static ODID_MATCH_COUNT: AtomicU32 = AtomicU32::new(0);

// Aggregate radio diagnostics: no identifiers or allocation in the callback.
static WIFI_RX_COUNT: AtomicU32 = AtomicU32::new(0);
static WIFI_PARSED_COUNT: AtomicU32 = AtomicU32::new(0);
static WIFI_QUEUE_DROPS: AtomicU32 = AtomicU32::new(0);
static WIFI_HOP_ERRORS: AtomicU32 = AtomicU32::new(0);

static SCAN_DROPS: AtomicU32 = AtomicU32::new(0);
// Diagnostic milliseconds since boot, wrapping after ~49 days. No callback logging.
static FIRST_SCAN_DROP_MS: AtomicU32 = AtomicU32::new(u32::MAX);
static LAST_SCAN_DROP_MS: AtomicU32 = AtomicU32::new(0);

fn record_scan_drop() {
    let now = Instant::now().as_millis() as u32;
    let _ =
        FIRST_SCAN_DROP_MS.compare_exchange(u32::MAX, now, Ordering::Relaxed, Ordering::Relaxed);
    LAST_SCAN_DROP_MS.store(now, Ordering::Relaxed);
    SCAN_DROPS.fetch_add(1, Ordering::Relaxed);
}
static OUTPUT_DROPS: AtomicU32 = AtomicU32::new(0);
static BLE_OUTPUT_DROPS: AtomicU32 = AtomicU32::new(0);
static SERIALIZE_ERRORS: AtomicU32 = AtomicU32::new(0);

/// Last match description for display
pub(crate) static LAST_MATCH: Mutex<RefCell<heapless::String<32>>> =
    Mutex::new(RefCell::new(heapless::String::new()));

/// Local display page; independent of scanning and companion connections.
#[cfg(feature = "m5stickc")]
pub(crate) static UI_DETAILS: AtomicBool = AtomicBool::new(false);

/// Whether the buzzer is enabled (also controlled by companion commands).
pub(crate) static BUZZER_ENABLED: AtomicBool = AtomicBool::new(true);

/// Signal channel for buzzer beeps
pub(crate) static BUZZER_SIGNAL: Channel<CriticalSectionRawMutex, (), 1> = Channel::new();

/// Accelerated MAC lookup table — populated from defaults at boot,
/// updated by AddWatchlist/RemoveWatchlist host commands.
static MAC_INDEX: Mutex<RefCell<MacIndex>> = Mutex::new(RefCell::new(MacIndex::new()));

#[cfg(not(feature = "m5stickc"))]
static WATCHLIST: Mutex<RefCell<Watchlist>> = Mutex::new(RefCell::new(Watchlist::new()));

/// Get a snapshot of the current filter config.
fn get_filter_config() -> FilterConfig {
    critical_section::with(|cs| FILTER_CONFIG.borrow(cs).get())
}

// ── WiFi sniffer (moved from scanner.rs — references SCAN_CHANNEL) ──

/// WiFi sniffer callback — called from ISR context by the esp-radio sniffer.
///
/// Parses raw 802.11 frames using `parse_wifi_frame()` (ieee80211 crate)
/// and pushes matching events to the scan channel via `try_send` (non-blocking).
fn wifi_sniffer_callback(pkt: esp_radio::wifi::sniffer::PromiscuousPkt<'_>) {
    WIFI_RX_COUNT.fetch_add(1, Ordering::Relaxed);
    let rssi = pkt.rx_cntl.rssi as i8;
    let channel = pkt.rx_cntl.channel as u8;

    // Check for WiFi Remote ID before the generic WiFi path (not on ESP32 — DRAM constrained)
    #[cfg(not(feature = "esp32"))]
    {
        if let Some(odid_event) = scanner::try_parse_odid_wifi(pkt.data, rssi, channel) {
            if SCAN_CHANNEL.try_send(ScanEvent::Odid(odid_event)).is_err() {
                record_scan_drop();
            }
            return;
        }
    }

    if let Some(event) = scanner::parse_wifi_frame(pkt.data, rssi, channel) {
        WIFI_PARSED_COUNT.fetch_add(1, Ordering::Relaxed);
        if SCAN_CHANNEL.try_send(ScanEvent::WiFi(event)).is_err() {
            WIFI_QUEUE_DROPS.fetch_add(1, Ordering::Relaxed);
            record_scan_drop();
        }
    }
}

// FFI binding for WiFi channel control.
// The symbol is linked via esp-radio's WiFi driver.
unsafe extern "C" {
    fn esp_wifi_set_channel(primary: u8, second: u32) -> i32;
}

/// WiFi channel hop task — cycles through 2.4 GHz channels to capture
/// traffic across all channels.
#[embassy_executor::task]
async fn wifi_channel_hop_task() {
    loop {
        for &ch in scanner::WIFI_CHANNELS {
            let result = unsafe { esp_wifi_set_channel(ch, 0) };
            if result != 0 {
                // Report the first failure, then use the periodic aggregate to
                // avoid flooding serial output if the radio stops responding.
                if WIFI_HOP_ERRORS.fetch_add(1, Ordering::Relaxed) == 0 {
                    log::warn!("WiFi channel {} failed: {}", ch, result);
                }
            }
            Timer::after(Duration::from_millis(scanner::DEFAULT_DWELL_MS)).await;
        }
    }
}

// ── BLE scan event handler (moved from scanner.rs) ──────────────────

/// EventHandler for BLE advertisement reports from trouble-host.
///
/// Receives advertisement reports from the BLE stack runner, parses them
/// using `BleAdvParser`, and pushes results to the scan channel.
/// Called synchronously from the runner — must not block.
#[cfg(feature = "m5stickc")]
mod ble_runtime;
static SCAN_SETTING: AtomicU8 = AtomicU8::new(0);
struct ScanEventHandler;

impl EventHandler for ScanEventHandler {
    fn on_adv_reports(&self, mut it: LeAdvReportsIter<'_>) {
        let setting =
            core::num::NonZeroU8::new(SCAN_SETTING.load(Ordering::Relaxed)).map(|ch| ch.get());
        while let Some(Ok(report)) = it.next() {
            let addr_bytes: &[u8; 6] = report.addr.raw().try_into().unwrap();
            let mut event = scanner::BleAdvParser::parse(addr_bytes, report.rssi, report.data);
            event.configured_scan_channel = setting;
            if SCAN_CHANNEL.try_send(ScanEvent::Ble(event)).is_err() {
                record_scan_drop();
            }
        }
    }
}

// ── Entry point ──────────────────────────────────────────────────────

#[esp_rtos::main]
async fn main(spawner: embassy_executor::Spawner) {
    #[cfg(feature = "m5stickc")]
    serial_console::init();
    #[cfg(not(feature = "m5stickc"))]
    esp_println::logger::init_logger_from_env();

    let config = esp_hal::Config::default();
    #[cfg(feature = "m5stickc")]
    let config = config.with_psram(esp_hal::psram::PsramConfig {
        size: esp_hal::psram::PsramSize::Size(2 * 1024 * 1024),
        ..Default::default()
    });
    let peripherals = esp_hal::init(config);
    #[cfg(feature = "m5stickc")]
    let (rx, serial) = {
        // Configure once; transfer the handle to the sole runtime writer.
        let serial = esp_hal::uart::Uart::new(
            peripherals.UART0,
            esp_hal::uart::Config::default().with_baudrate(460_800),
        )
        .expect("UART0 configuration failed")
        .with_tx(peripherals.GPIO1)
        .with_rx(peripherals.GPIO3)
        .split();
        // Separate any boot-ROM bytes sent at 115200 from application logs.
        esp_println::println!();
        serial
    };

    #[cfg(feature = "m5stickc")]
    serial_console::report_boot_evidence();
    #[cfg(feature = "m5-retained-progress")]
    let progress_ready = progress_diagnostic::boot();

    #[cfg(feature = "m5stickc")]
    memory::init(peripherals.PSRAM);
    #[cfg(not(feature = "m5stickc"))]
    memory::init();

    // Set up heap allocator (needed for BLE + WiFi coex stacks).
    // ESP32-S3 needs more heap for coex; ESP32 is tighter on DRAM.
    #[cfg(feature = "m5stickc")]
    {
        esp_alloc::heap_allocator!(size: 64 * 1024);
    }
    #[cfg(all(feature = "esp32", not(feature = "m5stickc")))]
    {
        esp_alloc::heap_allocator!(size: 64 * 1024);
    }
    #[cfg(not(feature = "esp32"))]
    {
        esp_alloc::heap_allocator!(size: 128 * 1024);
    }

    // Start the RTOS — requires timer + software interrupt
    let timg0 = TimerGroup::new(peripherals.TIMG0);
    let sw_int = SoftwareInterruptControl::new(peripherals.SW_INTERRUPT);
    esp_rtos::start(timg0.timer0, sw_int.software_interrupt0);

    log::info!("AirHound v{} starting on {}", VERSION, board::BOARD_NAME);

    log::info!(
        "Filter loaded: {} signatures, {} rules, {} MAC prefixes",
        defaults::SIG_COUNT,
        defaults::DEFAULT_RULE_DB.rules.len(),
        defaults::MAC_PREFIXES.len(),
    );

    // Build accelerated MAC lookup index from default signatures
    critical_section::with(|cs| {
        let mut idx = MAC_INDEX.borrow(cs).borrow_mut();
        *idx = MacIndex::from_defaults();
    });
    log::info!("MAC index initialized");

    // Spawn non-BLE tasks
    spawner.spawn(filter_task()).unwrap();
    #[cfg(feature = "m5stickc")]
    {
        spawner.spawn(diagnostic_pump()).unwrap();
        spawner.spawn(output_serial_task(serial)).unwrap();
    }
    #[cfg(not(feature = "m5stickc"))]
    spawner.spawn(output_serial_task()).unwrap();
    spawner.spawn(status_task()).unwrap();
    spawner.spawn(command_task()).unwrap();

    // Hold power on (M5StickC Plus2 needs GPIO4 HIGH to stay powered)
    #[cfg(feature = "m5stickc")]
    let _power_hold = esp_hal::gpio::Output::new(
        peripherals.GPIO4,
        esp_hal::gpio::Level::High,
        esp_hal::gpio::OutputConfig::default(),
    );

    // Display task (M5StickC only)
    #[cfg(feature = "m5stickc")]
    {
        spawner
            .spawn(display::display_task(
                peripherals.SPI2,
                peripherals.GPIO15,
                peripherals.GPIO13,
                peripherals.GPIO5,
                peripherals.GPIO14,
                peripherals.GPIO12,
                peripherals.GPIO27,
            ))
            .unwrap();
        log::info!("Display task spawned");
        spawner
            .spawn(button_task(peripherals.GPIO37, peripherals.GPIO39))
            .unwrap();
    }

    // Buzzer task
    #[cfg(any(feature = "m5stickc", feature = "xiao"))]
    {
        #[cfg(feature = "m5stickc")]
        let buzzer_pin = peripherals.GPIO2;
        #[cfg(feature = "xiao")]
        let buzzer_pin = peripherals.GPIO3;

        spawner
            .spawn(buzzer::buzzer_task(peripherals.LEDC, buzzer_pin))
            .unwrap();
        log::info!("Buzzer task spawned");
    }

    log::info!(
        "Build target: {}",
        if cfg!(feature = "xiao") {
            "xiao (ESP32-S3)"
        } else if cfg!(feature = "m5stickc") {
            "m5stickc (ESP32)"
        } else {
            "unknown"
        }
    );

    FILTER_READY.wait().await;
    OUTPUT_READY.wait().await;
    #[cfg(feature = "m5stickc")]
    if !DISPLAY_READY.wait().await {
        // A failed display has no remaining startup drawing to block capture.
        log::warn!("Display unavailable; continuing without UI");
    }
    log::info!("Capture consumers ready: ms={}", Instant::now().as_millis());
    #[cfg(feature = "m5-retained-progress")]
    if progress_ready {
        spawner
            .spawn(progress_diagnostic::feeder(
                TimerGroup::new(peripherals.TIMG1).wdt,
            ))
            .unwrap();
    }

    // ── BLE radio initialization ───────────────────────────────────────
    // BLE must be initialized BEFORE WiFi for coexistence to work
    // (especially on ESP32-S3).

    let connector =
        esp_radio::ble::controller::BleConnector::new(peripherals.BT, Default::default());

    // ── WiFi sniffer initialization ─────────────────────────────────────

    let (mut wifi_controller, wifi_interfaces) =
        esp_radio::wifi::new(peripherals.WIFI, Default::default()).expect("WiFi init failed");

    // esp-radio requires a started interface even for passive sniffing.
    // Station mode does not associate or scan unless explicitly requested.
    wifi_controller
        .set_mode(esp_radio::wifi::WifiMode::Station)
        .expect("WiFi station mode failed");
    airhound::ble_health::startup_poll(wifi_controller.start_async())
        .await
        .expect("WiFi start failed");

    let mut sniffer = wifi_interfaces.sniffer;
    sniffer.set_receive_cb(wifi_sniffer_callback);
    // Keep capture disabled through BLE host/GATT initialization. The scanner
    // future enables WiFi only after the BLE host accepts its scan request.

    let connector = match connector {
        Ok(connector) => connector,
        Err(error) => {
            let failure = match error {
                #[cfg(feature = "m5stickc")]
                esp_radio::ble::controller::BleInitError::IngressMemory => {
                    airhound::ble_health::Failure::IngressMemory
                }
                _ => airhound::ble_health::Failure::InitializationFailed,
            };
            report_ble_failure(failure);
            log::error!(
                "BLE initialization failed: {:?}; WiFi capture continues",
                error
            );
            match sniffer.set_promiscuous_mode(true) {
                Ok(()) => {
                    if let Err(error) = spawner.spawn(wifi_channel_hop_task()) {
                        log::error!("WiFi channel task unavailable: {:?}", error);
                    }
                }
                Err(error) => {
                    log::error!("WiFi capture unavailable: {:?}; UI/UART retained", error)
                }
            }
            // Retain Wi-Fi ownership and let the other executor tasks run.
            core::future::pending::<()>().await;
            drop(wifi_controller);
            return;
        }
    };
    log::info!("BLE connector initialized");
    let wifi_started = Cell::new(false);
    let ble_terminal = Signal::<CriticalSectionRawMutex, ()>::new();

    // An always-ready HCI backlog must not monopolize the executor and fill
    // SCAN_CHANNEL before filter_task gets a turn. No scan policy change.
    #[cfg(feature = "m5stickc")]
    let connector = airhound::ble_transport::CooperativeTransport::new(connector);
    let controller: ExternalController<_, 20> = ExternalController::new(connector);

    static HOST_RESOURCES: StaticCell<HostResources<DefaultPacketPool, 1, 2>> = StaticCell::new();
    let resources = HOST_RESOURCES.init(HostResources::new());

    let address = Address::random([0xff, 0x8f, 0x1a, 0x05, 0xe4, 0xab]);

    let stack = trouble_host::new(controller, resources).set_random_address(address);
    let Host {
        mut peripheral,
        central,
        mut runner,
        ..
    } = stack.build();

    log::info!("BLE radio initialized");

    // Create GATT server
    let server = AirHoundServer::new_with_config(GapConfig::Peripheral(PeripheralConfig {
        name: comm::BLE_ADV_NAME,
        appearance: &appearance::UNKNOWN,
    }))
    .expect("GATT server init failed");

    // Event handler for BLE advertisement reports
    let scan_handler = ScanEventHandler;

    // ── BLE orchestration ──────────────────────────────────────────────
    //
    // Three concurrent futures via join3:
    //   1. BLE stack runner (drives HCI, delivers scan reports to handler)
    //   2. BLE scanner (starts scan, keeps session alive)
    //   3. GATT server (advertise, accept connections, send notifications)

    airhound::ble_health::until_terminal(
        embassy_futures::join::join3(
            // ── Runner: drives the BLE stack ────────────────────────────────
            async {
                loop {
                    if let Err(e) = runner.run_with_handler(&scan_handler).await {
                        #[cfg(feature = "m5stickc")]
                        if let Some(failure) = ingress_failure() {
                            report_ble_failure(failure);
                            log::error!("BLE ingress failed: {:?}; no automatic retry", failure);
                            ble_terminal.signal(());
                            core::future::pending::<()>().await;
                        }
                        log::error!("BLE runner error: {:?}", e);
                        Timer::after(Duration::from_secs(1)).await;
                    }
                }
            },
            // ── Scanner: start BLE scan and keep session alive ──────────────
            async {
                let mut scanner = trouble_host::scan::Scanner::new(central);
                let config = ScanConfig::default();

                #[cfg(any(
                    feature = "m5-ble-ch37",
                    feature = "m5-ble-ch38",
                    feature = "m5-ble-ch39"
                ))]
                {
                    use airhound::ble_scan_control::{configure_channel, CONFIGURED_SCAN_CHANNEL};
                    use bt_hci::cmd::info::ReadLocalVersionInformation;

                    // The runner initializes concurrently. A read-only stack command
                    // waits for its HCI Reset to finish before touching the selector.
                    let ready = stack.command(ReadLocalVersionInformation::new()).await;
                    if ready.is_err()
                        || !configure_channel(CONFIGURED_SCAN_CHANNEL, ble_runtime::select_channel)
                    {
                        report_ble_failure(
                            ingress_failure()
                                .unwrap_or(airhound::ble_health::Failure::ScanStartFailed),
                        );
                        log::error!("BLE fixed channel setup failed; scan disabled");
                        ble_terminal.signal(());
                        return;
                    }
                    SCAN_SETTING.store(
                        airhound::ble_scan_control::CONFIGURED_SCAN_CHANNEL.unwrap_or(0),
                        Ordering::Relaxed,
                    );
                    log::info!(
                        "BLE configured scan channel: {}",
                        CONFIGURED_SCAN_CHANNEL.unwrap()
                    );
                }

                // The library's legacy scan enables controller duplicate filtering.
                // Keep reporting repeated advertisements for fresh RSSI/time evidence
                // across recordings without restarting the autonomous radio session.
                let session = match airhound::ble_scan_control::start_continuous_scan(
                    scanner.scan(&config).await,
                    |command| stack.command(command),
                )
                .await
                {
                    Ok(session) => session,
                    Err(e) => {
                        #[cfg(feature = "m5stickc")]
                        let failure = ingress_failure()
                            .unwrap_or(airhound::ble_health::Failure::ScanStartFailed);
                        #[cfg(not(feature = "m5stickc"))]
                        let failure = airhound::ble_health::Failure::ScanStartFailed;
                        report_ble_failure(failure);
                        log::error!("BLE continuous scan failed to start: {:?}", e);
                        ble_terminal.signal(());
                        return;
                    }
                };

                sniffer
                    .set_promiscuous_mode(true)
                    .expect("Promiscuous mode failed");
                spawner.spawn(wifi_channel_hop_task()).unwrap();
                wifi_started.set(true);
                BLE_HEALTH.running();
                log::info!("WiFi sniffer initialized in promiscuous mode");
                log::info!("BLE scan started (active, continuous, duplicate filtering disabled)");
                log::info!("Radio capture ready: ms={}", Instant::now().as_millis());
                #[cfg(not(feature = "m5stickc"))]
                airhound::ble_scan_control::retain_scan_session(session).await;
                #[cfg(feature = "m5stickc")]
                {
                    let (stage, status, attempt) =
                        ble_runtime::run(rx.into_async(), |cmd| stack.command(cmd)).await;
                    drop(session);
                    if let Some(failure) = ingress_failure() {
                        report_ble_failure(failure);
                    } else {
                        BLE_HEALTH.fail_retune(stage, status, attempt);
                        publish_health_record(airhound::health_output::Record::Status);
                    }
                    log::error!("BLE control stopped: {:?}, status {:?}", stage, status);
                    ble_terminal.signal(());
                }
            },
            // ── GATT server: advertise, connect, notify ─────────────────────
            async {
                loop {
                    // Build advertisement data
                    let mut adv_data = [0u8; 31];
                    let adv_len = match AdStructure::encode_slice(
                        &[
                            AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED),
                            AdStructure::CompleteLocalName(comm::BLE_ADV_NAME.as_bytes()),
                        ],
                        &mut adv_data[..],
                    ) {
                        Ok(len) => len,
                        Err(e) => {
                            log::error!("Ad encode error: {:?}", e);
                            Timer::after(Duration::from_secs(5)).await;
                            continue;
                        }
                    };

                    // Start advertising
                    let advertiser = match peripheral
                        .advertise(
                            &Default::default(),
                            Advertisement::ConnectableScannableUndirected {
                                adv_data: &adv_data[..adv_len],
                                scan_data: &[],
                            },
                        )
                        .await
                    {
                        Ok(adv) => adv,
                        Err(e) => {
                            log::error!("BLE advertise error: {:?}", e);
                            Timer::after(Duration::from_secs(5)).await;
                            continue;
                        }
                    };

                    log::info!("BLE advertising as '{}'", comm::BLE_ADV_NAME);

                    // Wait for a central to connect
                    let conn = match advertiser.accept().await {
                        Ok(c) => c,
                        Err(e) => {
                            log::error!("BLE accept error: {:?}", e);
                            continue;
                        }
                    };

                    let gatt_conn = match conn.with_attribute_server(&server) {
                        Ok(gc) => gc,
                        Err(e) => {
                            log::error!("GATT setup error: {:?}", e);
                            continue;
                        }
                    };

                    log::info!("BLE client connected");
                    BLE_CLIENTS.fetch_add(1, Ordering::Relaxed);

                    // Handle the connection until disconnect
                    handle_gatt_connection(&gatt_conn, &server).await;

                    BLE_CLIENTS.fetch_sub(1, Ordering::Relaxed);
                    while BLE_OUTPUT_CHANNEL.try_receive().is_ok() {
                        BLE_OUTPUT_DROPS.fetch_add(1, Ordering::Relaxed);
                    }
                    log::info!("BLE client disconnected, re-advertising");
                }
            },
        ),
        ble_terminal.wait(),
    )
    .await;
    // Cancelling BLE sibling futures does not tear down the SDK controller.
    // Keep stack/controller ownership alive: no automatic reset or retry.
    let drained = airhound::ble_health::clear_clients_and_drain(&BLE_CLIENTS, || {
        BLE_OUTPUT_CHANNEL.try_receive().is_ok()
    });
    let _ = BLE_OUTPUT_DROPS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
        Some(count.saturating_add(drained))
    });
    if !wifi_started.get() {
        match sniffer.set_promiscuous_mode(true) {
            Ok(()) => {
                if let Err(error) = spawner.spawn(wifi_channel_hop_task()) {
                    log::error!("WiFi channel task unavailable: {:?}", error);
                }
            }
            Err(error) => log::error!("WiFi capture unavailable: {:?}; UI/UART retained", error),
        }
    }
    core::future::pending::<()>().await;
    core::hint::black_box(&stack);
    drop(wifi_controller);
}

/// Handle a GATT connection: forward output messages as notifications
/// and process incoming writes as host commands.
async fn handle_gatt_connection<'s, P: PacketPool>(
    conn: &GattConnection<'_, 's, P>,
    server: &'s AirHoundServer<'_>,
) {
    let ble_rx = BLE_OUTPUT_CHANNEL.receiver();
    let mut line_reader = LineReader::new();

    loop {
        match embassy_futures::select::select(ble_rx.receive(), conn.next()).await {
            embassy_futures::select::Either::First(msg) => {
                // Chunk the NDJSON message into BLE_MAX_NOTIFY-sized pieces.
                // Pad with newlines so the companion NDJSON parser sees
                // harmless empty lines instead of null bytes.
                for chunk in msg.chunks(comm::BLE_MAX_NOTIFY) {
                    let mut padded = [b'\n'; 20];
                    padded[..chunk.len()].copy_from_slice(chunk);
                    if server
                        .airhound_service
                        .tx
                        .notify(conn, &padded)
                        .await
                        .is_err()
                    {
                        BLE_OUTPUT_DROPS.fetch_add(1, Ordering::Relaxed);
                        return;
                    }
                }
            }
            embassy_futures::select::Either::Second(event) => {
                match event {
                    GattConnectionEvent::Disconnected { .. } => return,
                    GattConnectionEvent::Gatt { event } => {
                        // Check if this is a write to our RX characteristic
                        if let GattEvent::Write(ref write_event) = event {
                            if write_event.handle() == server.airhound_service.rx.handle {
                                for &byte in write_event.data() {
                                    if let Some(line) = line_reader.feed(byte) {
                                        let _ = CMD_CHANNEL.try_send(comm::parse_command(line));
                                    }
                                }
                            }
                        }
                        // Must accept/reply to all GATT events
                        match event.accept() {
                            Ok(reply) => reply.send().await,
                            Err(_) => {}
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Filter task — receives raw scan events, applies filters, and serializes
/// all observations with match metadata to the output channel.
#[embassy_executor::task]
async fn filter_task() {
    log::info!("Filter task started");

    let scan_rx = SCAN_CHANNEL.receiver();
    let output_tx = output_sender();
    FILTER_READY.signal(());

    loop {
        // Yield before acquiring an event: buffers must not live across this await.
        embassy_futures::yield_now().await;
        #[cfg(feature = "m5-retained-progress")]
        progress_diagnostic::mark(airhound::retained_progress::Task::Filter, 1);
        let event = scan_rx.receive().await;
        #[cfg(feature = "m5-retained-progress")]
        progress_diagnostic::mark(airhound::retained_progress::Task::Filter, 2);

        if !SCANNING.load(Ordering::Relaxed) {
            #[cfg(feature = "m5-retained-progress")]
            progress_diagnostic::mark(airhound::retained_progress::Task::Filter, 3);
            continue;
        }

        let config = get_filter_config();

        match event {
            ScanEvent::WiFi(ref wifi) => {
                handle_wifi_event(wifi, &config, &output_tx);
            }
            ScanEvent::Ble(ref ble) => {
                handle_ble_event(ble, &config, &output_tx);
            }
            #[cfg(not(feature = "esp32"))]
            ScanEvent::Odid(ref odid_event) => {
                if !config.wifi_enabled || odid_event.rssi < config.min_rssi {
                    continue;
                }
                // WiFi ODID events bypass normal filter path — category-based
                // runtime toggling is not yet implemented (DEFAULT_RULE_DB is
                // immutable static; enable_category is parsed but has no effect).

                // Parse raw ODID bytes deferred from scan time
                let frame = match odid::parse_odid_service_info(&odid_event.raw_data) {
                    Some(f) if f.has_data() => f,
                    _ => continue,
                };

                let source = odid_event.source.as_str();

                // Update last match for display
                critical_section::with(|cs| {
                    let mut s = LAST_MATCH.borrow(cs).borrow_mut();
                    s.clear();
                    let _ = s.push_str("Open Drone ID");
                });
                let _ = BUZZER_SIGNAL.try_send(());

                emit_drone_sighting(
                    &frame,
                    &odid_event.mac,
                    odid_event.rssi,
                    source,
                    Some("Open Drone ID"),
                    &output_tx,
                );
            }
        }
        #[cfg(feature = "m5-retained-progress")]
        progress_diagnostic::mark(airhound::retained_progress::Task::Filter, 3);
    }
}

/// Update the last match display and trigger buzzer.
fn update_last_match_and_buzz(result: &filter::FilterResult) {
    if let Some(&rule_name) = result.rule_names.first() {
        critical_section::with(|cs| {
            let mut s = LAST_MATCH.borrow(cs).borrow_mut();
            s.clear();
            let _ = s.push_str(rule_name);
        });
    } else if let Some(first) = result.matches.first() {
        critical_section::with(|cs| {
            let mut s = LAST_MATCH.borrow(cs).borrow_mut();
            s.clear();
            let _ = s.push_str(&first.detail);
        });
    }

    if result.should_alert() {
        let _ = BUZZER_SIGNAL.try_send(());
    }
}

#[cfg(feature = "m5stickc")]
fn output_sender() -> OutputSender<'static> {
    OutputSender(core::marker::PhantomData)
}
#[cfg(not(feature = "m5stickc"))]
fn output_sender() -> OutputSender<'static> {
    OUTPUT_CHANNEL.sender()
}

fn publish_device(
    msg: &DeviceMessage<'_>,
    output_tx: &OutputSender<'_>,
    kind: airhound::output_pool::Kind,
) {
    #[cfg(feature = "m5stickc")]
    {
        let _ = output_tx;
        psram_output::publish(msg, kind);
    }
    #[cfg(not(feature = "m5stickc"))]
    {
        let _ = kind;
        let mut buf = MsgBuffer::new();
        buf.resize_default(MAX_MSG_LEN).ok();
        if let Some(len) = comm::serialize_message(msg, &mut buf) {
            buf.truncate(len);
            if output_tx.try_send(buf).is_err() {
                OUTPUT_DROPS.fetch_add(1, Ordering::Relaxed);
            }
        } else {
            SERIALIZE_ERRORS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Emit a DroneSighting message from parsed ODID data.
fn emit_drone_sighting(
    frame: &odid::OdidFrame,
    mac: &[u8; 6],
    rssi: i8,
    source: &'static str,
    rule_name: Option<&'static str>,
    output_tx: &OutputSender<'_>,
) {
    ODID_MATCH_COUNT.fetch_add(1, Ordering::Relaxed);

    let mut mac_str = MacString::new();
    format_mac(mac, &mut mac_str);

    let ts = (Instant::now().as_millis() & 0xFFFF_FFFF) as u32;

    let uas_id_str = frame.basic_id.as_ref().map(|bid| {
        let mut s = protocol::NameString::new();
        let _ = s.push_str(&bid.uas_id);
        s
    });

    let operator_id_str = frame.operator_id.as_ref().map(|oid| {
        let mut s = protocol::NameString::new();
        let _ = s.push_str(&oid.operator_id);
        s
    });

    let msg = DeviceMessage::DroneSighting {
        mac: &mac_str,
        rssi,
        source,
        uas_id: uas_id_str.as_ref(),
        ua_type: frame.basic_id.as_ref().map(|bid| bid.ua_type as u8),
        lat: frame.location.as_ref().map(|loc| loc.latitude),
        lon: frame.location.as_ref().map(|loc| loc.longitude),
        alt: frame.location.as_ref().map(|loc| loc.altitude_geo),
        speed: frame.location.as_ref().map(|loc| loc.speed_horizontal),
        operator_id: operator_id_str.as_ref(),
        rule: rule_name,
        category: Some("drone"),
        ts,
    };

    publish_device(&msg, output_tx, airhound::output_pool::Kind::Detection);
}

fn handle_wifi_event(wifi: &WiFiEvent, config: &FilterConfig, output_tx: &OutputSender<'_>) {
    if !config.wifi_enabled {
        return;
    }
    let input = WiFiScanInput {
        mac: &wifi.mac,
        ssid: wifi.ssid.as_str(),
        rssi: wifi.rssi,
    };

    let result = critical_section::with(|cs| {
        let idx = MAC_INDEX.borrow(cs).borrow();
        filter_wifi_with_rules(&input, config, &defaults::DEFAULT_RULE_DB, &idx)
    });
    memory::wifi(wifi.mac, wifi.frame_type, result.matched);

    // Check if this is a drone detection — emit supplemental DroneSighting
    // ODID beacon IE parsing requires raw_ies which is only present on ESP32-S3
    #[cfg(not(feature = "esp32"))]
    if result
        .rule_categories
        .iter()
        .any(|c| matches!(c, MatchCategory::Drone))
    {
        if let Some(frame) = odid::parse_odid_wifi_beacon(&wifi.raw_ies) {
            if frame.has_data() {
                let rule_name = result.rule_names.first().copied();
                emit_drone_sighting(
                    &frame,
                    &wifi.mac,
                    wifi.rssi,
                    "wifi_beacon",
                    rule_name,
                    output_tx,
                );
            }
        }
    }

    if result.matched {
        WIFI_MATCH_COUNT.fetch_add(1, Ordering::Relaxed);
        update_last_match_and_buzz(&result);
    }

    let mut mac_str = MacString::new();
    format_mac(&wifi.mac, &mut mac_str);

    let ts = (Instant::now().as_millis() & 0xFFFF_FFFF) as u32;

    let msg = DeviceMessage::WiFiScan {
        mac: &mac_str,
        ssid: &wifi.ssid,
        rssi: wifi.rssi,
        ch: wifi.channel,
        frame: wifi.frame_type.as_str(),
        matches: &result.matches,
        rule: result.rule_names.first().copied(),
        ts,
    };

    publish_device(&msg, output_tx, airhound::output_pool::Kind::Observation);
    if result.matched {
        let msg = DeviceMessage::Detection {
            id: mac_str.as_str(),
            scope: "wifi_address",
            ts,
            detection: result.detection(airhound::evidence::AlertPolicy::RulesAndWatchlist),
        };
        publish_device(&msg, output_tx, airhound::output_pool::Kind::Detection);
    }
}

fn handle_ble_event(ble: &BleEvent, config: &FilterConfig, output_tx: &OutputSender<'_>) {
    if !config.ble_enabled {
        return;
    }
    let input = BleScanInput {
        address_type: airhound::filter::BleAddressType::Unknown,
        mac: &ble.mac,
        name: ble.name.as_str(),
        rssi: ble.rssi,
        service_uuids_16: &ble.service_uuids_16,
        manufacturer_id: ble.manufacturer_id,
        raw_ad: ble.raw_ad.as_slice(),
    };

    let result = critical_section::with(|cs| {
        let idx = MAC_INDEX.borrow(cs).borrow();
        filter_ble_with_rules(&input, config, &defaults::DEFAULT_RULE_DB, &idx)
    });
    memory::ble(ble.mac, result.matched);

    // Check if this is a drone detection — emit supplemental DroneSighting
    if result
        .rule_categories
        .iter()
        .any(|c| matches!(c, MatchCategory::Drone))
    {
        if let Some(frame) = odid::parse_odid_ble(&ble.raw_ad) {
            if frame.has_data() {
                let rule_name = result.rule_names.first().copied();
                emit_drone_sighting(&frame, &ble.mac, ble.rssi, "ble", rule_name, output_tx);
            }
        }
    }

    if result.matched {
        BLE_MATCH_COUNT.fetch_add(1, Ordering::Relaxed);
        update_last_match_and_buzz(&result);
    }

    let mut mac_str = MacString::new();
    format_mac(&ble.mac, &mut mac_str);

    let ts = (Instant::now().as_millis() & 0xFFFF_FFFF) as u32;

    let msg = DeviceMessage::BleScan {
        mac: &mac_str,
        name: &ble.name,
        rssi: ble.rssi,
        configured_scan_channel: ble.configured_scan_channel,
        uuid: None, // TODO: format primary UUID if present
        mfr: ble.manufacturer_id,
        matches: &result.matches,
        rule: result.rule_names.first().copied(),
        ts,
    };

    publish_device(&msg, output_tx, airhound::output_pool::Kind::Observation);
    if result.matched {
        let msg = DeviceMessage::Detection {
            id: mac_str.as_str(),
            scope: "ble_address",
            ts,
            detection: result.detection(airhound::evidence::AlertPolicy::RulesAndWatchlist),
        };
        publish_device(&msg, output_tx, airhound::output_pool::Kind::Detection);
    }
}

/// Serial output task — reads from output channel, logs to serial,
/// and forwards a clone to the BLE output channel.
#[cfg(not(feature = "m5stickc"))]
#[embassy_executor::task]
async fn output_serial_task() {
    log::info!("Serial output task started");

    let output_rx = OUTPUT_CHANNEL.receiver();
    OUTPUT_READY.signal(());

    loop {
        // Keep the previous 512-byte message out of the suspended task state.
        embassy_futures::yield_now().await;
        let msg = output_rx.receive().await;

        // Forward to BLE output channel (non-blocking, drops if full or no client)
        if BLE_CLIENTS.load(Ordering::Relaxed) > 0
            && BLE_OUTPUT_CHANNEL.try_send(msg.clone()).is_err()
        {
            BLE_OUTPUT_DROPS.fetch_add(1, Ordering::Relaxed);
        }

        // Log to serial via esp-println
        if let Ok(s) = core::str::from_utf8(&msg) {
            log::info!("{}", s.trim_end());
        }
    }
}

/// Global logging is staged only in DRAM. This normal task transfers complete
/// diagnostics to PSRAM without retaining a MsgBuffer across an await.
#[cfg(feature = "m5stickc")]
#[embassy_executor::task]
async fn diagnostic_pump() {
    loop {
        embassy_futures::yield_now().await;
        let line = LOG_CHANNEL.receive().await;
        psram_output::publish_bytes(&line, airhound::output_pool::Kind::Diagnostic);
    }
}

#[cfg(feature = "m5stickc")]
fn forward_ble(line: &[u8]) -> airhound::output_pool::BleAdmission {
    if !airhound::serial_output::is_observation(line) || BLE_CLIENTS.load(Ordering::Relaxed) == 0 {
        return airhound::output_pool::BleAdmission::NoClient;
    }
    let mut copy = MsgBuffer::new();
    if copy.extend_from_slice(line).is_err() || BLE_OUTPUT_CHANNEL.try_send(copy).is_err() {
        serial_console::increment(&BLE_OUTPUT_DROPS);
        return airhound::output_pool::BleAdmission::Full;
    }
    airhound::output_pool::BleAdmission::Enqueued
}

/// Sole runtime writer. The PSRAM lease, cursor and small scratch survive yields;
/// no full line is stored in the future. Ordinary display work counts against
/// the fixed length-aware service budget and 40ms no-acceptance watchdog.
#[cfg(feature = "m5stickc")]
#[embassy_executor::task]
async fn output_serial_task(mut uart: esp_hal::uart::UartTx<'static, esp_hal::Blocking>) {
    use airhound::output_pool::{Reason, UartOutcome};
    let pool = psram_output::pool();
    #[cfg(not(feature = "uart-integrity-diagnostic"))]
    let _owner = pool.writer_owner().expect("output task already owned");
    #[cfg(feature = "uart-integrity-diagnostic")]
    let mut owner = pool.writer_owner().expect("output task already owned");
    #[cfg(feature = "uart-integrity-diagnostic")]
    let mut integrity = airhound::uart_integrity::Block::new(Instant::now().as_micros());
    #[cfg(feature = "uart-integrity-diagnostic")]
    let mut checkpoint_due = true;
    serial_console::take_runtime_ownership();
    OUTPUT_READY.signal(());
    loop {
        #[cfg(feature = "uart-integrity-diagnostic")]
        if checkpoint_due {
            let marker = owner.integrity_marker_buffer();
            let Ok(length) = integrity.checkpoint(pool.stats().integrity).encode(marker) else {
                pool.close();
                break;
            };
            // A marker is direct sole-writer output, excluded from payload CRC.
            // Any partial marker failure ends this diagnostic epoch; never retry.
            if airhound::serial_output::drain_cooperative(
                &marker[..length],
                |chunk, offset| serial_console::step(&mut uart, chunk, offset),
                || Instant::now().as_micros(),
                |gap| pool.poll_gap(gap),
            )
            .await
            .is_err()
                || !integrity.checkpoint_accepted()
            {
                pool.close();
                break;
            }
            checkpoint_due = false;
        }
        #[cfg(feature = "m5-retained-progress")]
        progress_diagnostic::mark(airhound::retained_progress::Task::Uart, 1);
        let Some(mut line) = pool.receive(|| Instant::now().as_micros()).await else {
            break;
        };
        if forward_ble(line.bytes()) == airhound::output_pool::BleAdmission::Enqueued {
            line.mark_ble_enqueued();
        }
        if pool.stats().closed {
            line.fail(Reason::Disabled);
            embassy_futures::yield_now().await;
            continue;
        }
        #[cfg(feature = "m5-retained-progress")]
        progress_diagnostic::mark(airhound::retained_progress::Task::Uart, 2);
        let result = line
            .write_cooperative(
                |chunk, offset| {
                    let result = serial_console::step(&mut uart, chunk, offset);
                    #[cfg(feature = "uart-integrity-diagnostic")]
                    if !integrity.accept(chunk, *offset) {
                        pool.close();
                        return Err(());
                    }
                    result
                },
                || Instant::now().as_micros(),
                |gap| pool.poll_gap(gap),
            )
            .await;
        #[cfg(feature = "m5-retained-progress")]
        progress_diagnostic::mark(airhound::retained_progress::Task::Uart, 3);
        if result != UartOutcome::Sent {
            serial_console::increment(&serial_console::WRITE_ERRORS);
        }
        #[cfg(feature = "uart-integrity-diagnostic")]
        {
            if result == UartOutcome::Closed {
                pool.close();
                break;
            }
            let checkpoint = integrity.checkpoint(pool.stats().integrity);
            checkpoint_due = checkpoint.records >= 64 || checkpoint.counters != Default::default();
        }
        embassy_futures::yield_now().await;
    }
}

fn output_drop_count() -> u32 {
    let base = OUTPUT_DROPS.load(Ordering::Relaxed);
    #[cfg(feature = "m5stickc")]
    {
        base.saturating_add(psram_output::pool().stats().drops)
    }
    #[cfg(not(feature = "m5stickc"))]
    {
        base
    }
}

/// Periodic status reporting task
#[embassy_executor::task]
async fn status_task() {
    loop {
        Timer::after(Duration::from_secs(30)).await;

        #[cfg(feature = "m5stickc")]
        log::info!(
            "Serial output stats: log_drops={} format_errors={} write_errors={}",
            serial_console::LOG_DROPS
                .load(Ordering::Relaxed)
                .saturating_add(
                    psram_output::pool().stats().by_kind
                        [airhound::output_pool::Kind::Diagnostic as usize]
                ),
            serial_console::FORMAT_ERRORS.load(Ordering::Relaxed),
            serial_console::WRITE_ERRORS.load(Ordering::Relaxed),
        );
        #[cfg(feature = "m5stickc")]
        embassy_futures::yield_now().await;

        log::info!(
            "Memory stats: internal_free={} external_free={}",
            memory::internal_free(),
            memory::external_free()
        );
        #[cfg(feature = "m5stickc")]
        embassy_futures::yield_now().await;
        let counts = memory::counts();
        log::info!(
            "Observed addresses: aps={} wifi_other={} ble={} wifi_hits={} ble_hits={} limited={}",
            counts.aps,
            counts.wifi_other,
            counts.ble,
            counts.wifi_hits,
            counts.ble_hits,
            counts.limited
        );
        #[cfg(feature = "m5stickc")]
        embassy_futures::yield_now().await;
        log::info!(
            "WiFi stats: rx={} parsed={} queue_drops={} hop_errors={} matches={}",
            WIFI_RX_COUNT.load(Ordering::Relaxed),
            WIFI_PARSED_COUNT.load(Ordering::Relaxed),
            WIFI_QUEUE_DROPS.load(Ordering::Relaxed),
            WIFI_HOP_ERRORS.load(Ordering::Relaxed),
            WIFI_MATCH_COUNT.load(Ordering::Relaxed),
        );
        #[cfg(feature = "m5stickc")]
        embassy_futures::yield_now().await;

        if SCAN_DROPS.load(Ordering::Relaxed) != 0 {
            log::info!(
                "Scan loss timing: first_ms={} last_ms={}",
                FIRST_SCAN_DROP_MS.load(Ordering::Relaxed),
                LAST_SCAN_DROP_MS.load(Ordering::Relaxed),
            );
        }

        #[cfg(feature = "m5stickc")]
        {
            #[cfg(feature = "m5-retained-progress")]
            {
                progress_diagnostic::report();
                embassy_futures::yield_now().await;
            }
            psram_output::report();
            embassy_futures::yield_now().await;
            psram_output::report_timing();
            embassy_futures::yield_now().await;
        }

        #[cfg(feature = "m5stickc")]
        airhound::health_output::publish_pair(publish_health_record).await;
        #[cfg(not(feature = "m5stickc"))]
        {
            publish_health_record(airhound::health_output::Record::Status);
            publish_health_record(airhound::health_output::Record::StreamStats);
        }
    }
}

/// Serialize and try-enqueue one health record synchronously. The caller may
/// yield between records, but never retains MsgBuffer across that yield.
fn publish_health_record(record: airhound::health_output::Record) {
    use airhound::health_output::Record;
    let msg = match record {
        Record::Status => DeviceMessage::Status {
            ble: Some(ble_health()),
            scanning: SCANNING.load(Ordering::Relaxed),
            // Sample after periodic diagnostic yields so a terminal status
            // emitted meanwhile cannot make this record look like a reboot.
            uptime: (Instant::now().as_millis() / 1000) as u32,
            heap_free: memory::internal_free() as u32,
            ble_clients: BLE_CLIENTS.load(Ordering::Relaxed),
            board: board::BOARD_NAME,
            version: VERSION,
        },
        Record::StreamStats => DeviceMessage::StreamStats {
            scan_drops: SCAN_DROPS.load(Ordering::Relaxed),
            output_drops: output_drop_count(),
            ble_output_drops: BLE_OUTPUT_DROPS.load(Ordering::Relaxed),
            serialize_errors: SERIALIZE_ERRORS.load(Ordering::Relaxed),
        },
    };
    #[cfg(feature = "m5stickc")]
    psram_output::publish(&msg, airhound::output_pool::Kind::Health);
    #[cfg(not(feature = "m5stickc"))]
    {
        let mut buf = MsgBuffer::new();
        buf.resize_default(MAX_MSG_LEN).ok();
        if let Some(len) = comm::serialize_message(&msg, &mut buf) {
            buf.truncate(len);
            if OUTPUT_CHANNEL.try_send(buf).is_err() {
                OUTPUT_DROPS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

async fn publish_command(msg: &DeviceMessage<'_>, output_tx: &OutputSender<'_>) {
    #[cfg(feature = "m5stickc")]
    {
        let _ = output_tx;
        psram_output::command(msg).await;
    }
    #[cfg(not(feature = "m5stickc"))]
    {
        let mut buf = MsgBuffer::new();
        buf.resize_default(MAX_MSG_LEN).ok();
        if let Some(len) = comm::serialize_message(msg, &mut buf) {
            buf.truncate(len);
            output_tx.send(buf).await;
        }
    }
}

/// Host command processing task — drains CMD_CHANNEL, updates filter config
/// and scanning state, responds to status requests.
#[embassy_executor::task]
async fn command_task() {
    #[cfg(feature = "m5stickc")]
    let watchlist = memory::allocate_watchlist();
    let cmd_rx = CMD_CHANNEL.receiver();
    let output_tx = output_sender();

    loop {
        let cmd = cmd_rx.receive().await;
        let Some(cmd) = cmd else {
            let msg = comm::command_response(None, Err(protocol::CommandError::InvalidCommand));
            publish_command(&msg, &output_tx).await;
            continue;
        };
        let is_status_request = matches!(cmd, HostCommand::GetStatus);
        let mut config = get_filter_config();
        let mut scanning = SCANNING.load(Ordering::Relaxed);
        let result = critical_section::with(|cs| {
            comm::execute_command(
                &cmd,
                &mut config,
                &mut scanning,
                board::HAS_BUZZER,
                Some((
                    #[cfg(feature = "m5stickc")]
                    &mut *watchlist,
                    #[cfg(not(feature = "m5stickc"))]
                    &mut WATCHLIST.borrow(cs).borrow_mut(),
                    &mut MAC_INDEX.borrow(cs).borrow_mut(),
                )),
            )
        });
        if let Ok(Some(enabled)) = result {
            BUZZER_ENABLED.store(enabled, Ordering::Relaxed);
        }
        // Write back updated state
        critical_section::with(|cs| FILTER_CONFIG.borrow(cs).set(config));
        SCANNING.store(scanning, Ordering::Relaxed);

        let msg = comm::command_response(Some(&cmd), result.map(|_| ()));
        publish_command(&msg, &output_tx).await;

        // GetStatus: build and send a live status response
        if is_status_request {
            let uptime_secs = (Instant::now().as_millis() / 1000) as u32;
            let msg = DeviceMessage::Status {
                ble: Some(ble_health()),
                scanning: SCANNING.load(Ordering::Relaxed),
                uptime: uptime_secs,
                heap_free: memory::internal_free() as u32,
                ble_clients: BLE_CLIENTS.load(Ordering::Relaxed),
                board: board::BOARD_NAME,
                version: VERSION,
            };

            #[cfg(feature = "m5stickc")]
            psram_output::publish(&msg, airhound::output_pool::Kind::Health);
            #[cfg(not(feature = "m5stickc"))]
            {
                let mut buf = MsgBuffer::new();
                buf.resize_default(MAX_MSG_LEN).ok();
                if let Some(len) = comm::serialize_message(&msg, &mut buf) {
                    buf.truncate(len);
                    if output_tx.try_send(buf).is_err() {
                        OUTPUT_DROPS.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }
    }
}

/// GPIO37/39 are input-only; the Plus2 supplies external pull-ups.
#[cfg(feature = "m5stickc")]
#[embassy_executor::task]
async fn button_task(
    a: esp_hal::peripherals::GPIO37<'static>,
    b: esp_hal::peripherals::GPIO39<'static>,
) {
    use esp_hal::gpio::{Input, InputConfig};
    let a = Input::new(a, InputConfig::default());
    let b = Input::new(b, InputConfig::default());
    let now = embassy_time::Instant::now().as_millis();
    let mut front = airhound::buttons::Button::new(a.is_low(), now);
    let mut side = airhound::buttons::Button::new(b.is_low(), now);
    log::info!("Buttons ready: A=overview/details B=sound");
    #[cfg(feature = "m5-retained-progress-selftest")]
    let mut selftest = airhound::retained_progress::Gesture::default();
    loop {
        let now = embassy_time::Instant::now().as_millis();
        #[cfg(feature = "m5-retained-progress")]
        progress_diagnostic::mark(airhound::retained_progress::Task::Button, 2);
        #[cfg(feature = "m5-retained-progress-selftest")]
        {
            if progress_diagnostic::REBOOT_NOTICE.rendered() {
                progress_diagnostic::intentional_stall();
            }
            if progress_diagnostic::selftest_ready() && selftest.update(a.is_low(), b.is_low(), now)
            {
                // Display owns SPI. Keep normal button polling until its
                // checked write completes; errors never commit the marker.
                progress_diagnostic::REBOOT_NOTICE.request();
            }
        }
        if front.update(a.is_low(), now) {
            let details = !UI_DETAILS.fetch_xor(true, Ordering::Relaxed);
            log::info!(
                "Button A: page={}",
                if details { "details" } else { "overview" }
            );
        }
        if side.update(b.is_low(), now) {
            let sound = !BUZZER_ENABLED.fetch_xor(true, Ordering::Relaxed);
            log::info!("Button B: sound={}", sound);
        }
        #[cfg(feature = "m5-retained-progress")]
        progress_diagnostic::mark(airhound::retained_progress::Task::Button, 3);
        embassy_time::Timer::after(embassy_time::Duration::from_millis(20)).await;
    }
}
