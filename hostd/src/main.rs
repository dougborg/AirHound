//! AirHound host daemon — WiFi + BLE surveillance detection and WiGLE CSV logger.
//!
//! Scans for BLE advertisements and WiFi networks, logs ALL observations to
//! WiGLE CSV v1.6 format, and outputs NDJSON matches to stdout for matched
//! surveillance devices.

#![cfg_attr(coverage_nightly, feature(coverage_attribute))]

#[cfg(all(target_os = "macos", feature = "macos-private-addresses"))]
mod address_macos;
mod ble;
mod ble_payload;
mod ble_remote_id;
mod capture_service;
mod control;
mod gpsd;
mod health;
mod receiver;
mod receiver_summary;
mod service_cli;
mod session_resources;
mod session_runtime;
use health::{Phase, Scanner};
mod adb_forward;
mod ble_packet;
mod ble_source;
mod external_scanner;
mod owned_child;
mod rayhunter_source;
mod serial_source;
#[cfg(test)]
mod test_directory;
#[cfg(test)]
mod test_support;
use airhound_hostd::external_wifi;
mod observation;
use control::ScanControl;
mod flipper_source;
#[cfg(target_os = "macos")]
mod location_macos;
mod marauder_replay;
mod radiotap;
#[cfg(target_os = "linux")]
mod wifi_linux;
#[cfg(target_os = "macos")]
mod wifi_macos;
mod wifi_pcap;
mod wigle;
mod wigle_export;

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod performance;

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use chrono::Local;
use clap::Parser;
use tokio::sync::mpsc;

use airhound::board::BOARD_NAME;
use airhound::comm;
use airhound::defaults;
use airhound::filter::{
    filter_ble_with_rules, filter_wifi_with_rules, BleScanInput, FilterConfig, WiFiScanInput,
};
use airhound::mac_index::MacIndex;
use airhound::protocol::{self, DeviceMessage, HostCommand};
use observation::ScanEvent;

use wigle::{Location, WigleWriter};

#[derive(Parser)]
#[command(
    name = "airhound-hostd",
    about = "AirHound host daemon — WiFi/BLE scanner with WiGLE CSV output",
    args_conflicts_with_subcommands = true
)]
#[cfg_attr(target_os = "linux", command(group(clap::ArgGroup::new("wifi_source").args(["wifi_interface", "external_scanner", "wifi_pcap"]))))]
struct Args {
    #[command(subcommand)]
    command: Option<DiscoveryCommand>,
    /// Concurrent receivers described by a versioned JSON session file
    #[arg(long, conflicts_with_all = ["list_ble_adapters", "ble_adapter", "ble_pcap", "wifi_pcap", "sniffle_port", "sniffle_helper", "sniffle_module_path", "sniffle_coded", "sniffle_python", "sniffle_channel", "external_channels", "external_dwell_ms", "external_scanner", "external_firmware", "external_usb_selector", "no_ble", "no_wifi"])]
    #[cfg_attr(target_os = "linux", arg(conflicts_with = "wifi_interface"))]
    session_config: Option<PathBuf>,
    /// Record session output durably in SQLite (requires --session-config or --wifi-pcap)
    #[arg(long, conflicts_with = "list_ble_adapters")]
    database: Option<PathBuf>,
    /// List BLE receivers and capability evidence as JSON, without starting a scan
    #[arg(long, conflicts_with_all = ["output", "overwrite", "no_ble", "ble_adapter"])]
    list_ble_adapters: bool,
    /// Select a listed Linux BlueZ adapter (e.g. hci0); CoreBluetooth is system-managed
    #[arg(long, conflicts_with = "no_ble")]
    ble_adapter: Option<String>,
    /// Replay classic DLT256 BLE PCAP through the shared observation pipeline
    #[arg(long, conflicts_with_all = ["sniffle_port", "ble_adapter", "no_ble", "list_ble_adapters"])]
    ble_pcap: Option<PathBuf>,
    /// Replay a saved classic radiotap PCAP (DLT127), without starting live radios
    #[arg(long, conflicts_with_all = ["ble_pcap", "ble_adapter", "sniffle_port", "external_scanner", "no_wifi", "list_ble_adapters", "gpsd"])]
    #[cfg_attr(target_os = "linux", arg(conflicts_with = "wifi_interface"))]
    wifi_pcap: Option<PathBuf>,
    /// Explicit serial port for a Sniffle 1.11.0 receiver (no automatic flashing)
    #[arg(long, requires = "sniffle_helper", conflicts_with_all = ["ble_adapter", "no_ble", "list_ble_adapters"])]
    sniffle_port: Option<String>,
    /// Path to scripts/sniffle-source.py, executed as a separate process
    #[arg(long, requires = "sniffle_port")]
    sniffle_helper: Option<PathBuf>,
    #[arg(long, default_value = "python3")]
    sniffle_python: PathBuf,
    /// Directory containing the user-installed Sniffle Python package
    #[arg(long, requires = "sniffle_port")]
    sniffle_module_path: Option<PathBuf>,
    /// Fixed primary advertising channel; extended secondary following is enabled
    #[arg(long, default_value_t = 37, value_parser = clap::value_parser!(u8).range(37..=39))]
    sniffle_channel: u8,
    /// Listen for Coded PHY primary advertisements instead of 1M
    #[arg(long, requires = "sniffle_port")]
    sniffle_coded: bool,
    /// Output WiGLE CSV file path [default: airhound-YYYYMMDD-HHMMSS.csv]
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Replace an existing output file (requires --output)
    #[arg(long, requires = "output")]
    overwrite: bool,
    /// Minimum RSSI for detection messages; CSV still records all observations
    #[arg(long, default_value_t = -90, allow_hyphen_values = true,
          value_parser = clap::value_parser!(i8).range(-128..=0))]
    rssi: i8,
    /// Signature alert policy at session start (default: rules_and_watchlist).
    #[arg(long)]
    alert_policy: Option<airhound::evidence::AlertPolicy>,
    /// Disable BLE scanning
    #[arg(long, conflicts_with = "no_wifi")]
    #[cfg_attr(target_os = "linux", arg(requires = "wifi_source"))]
    no_ble: bool,
    /// Linux monitor-mode interface (must be configured externally)
    #[cfg(target_os = "linux")]
    #[arg(long, conflicts_with = "no_wifi")]
    wifi_interface: Option<String>,
    /// Explicit companion executable (direct execution; no shell).
    #[arg(long, requires = "external_firmware", conflicts_with = "no_wifi")]
    external_scanner: Option<PathBuf>,
    /// Pinned firmware file supplied to the external receiver.
    #[arg(long, requires = "external_scanner")]
    external_firmware: Option<PathBuf>,
    /// USB attachment selector from the receiver helper list-devices command.
    #[arg(
        long,
        requires = "external_scanner",
        conflicts_with = "list_ble_adapters"
    )]
    external_usb_selector: Option<String>,
    /// External receiver channels; replaces the platform WiFi scanner.
    #[arg(long, value_delimiter = ',', default_value = "1")]
    external_channels: Vec<u8>,
    #[arg(long, default_value_t = 500, value_parser = clap::value_parser!(u16).range(100..=10000))]
    external_dwell_ms: u16,
    /// Read GNSS fixes from an already-running gpsd server (e.g. 127.0.0.1:2947).
    #[arg(long)]
    gpsd: Option<String>,
    /// gpsd device path; otherwise bind to the first reporting device for this session.
    #[arg(long, requires = "gpsd")]
    gpsd_device: Option<String>,
    /// Disable WiFi scanning
    #[arg(long)]
    no_wifi: bool,
    /// Increase diagnostic verbosity (-v debug, -vv trace); RUST_LOG overrides
    #[arg(short, long, action = clap::ArgAction::Count)]
    verbose: u8,
}

fn open_output(path: &std::path::Path, overwrite: bool) -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(overwrite)
        .truncate(overwrite)
        .create_new(!overwrite)
        .open(path)
}

/// Serialize and flush one NDJSON message, reporting serialization and I/O failures.
fn write_message(out: &mut impl Write, msg: &DeviceMessage<'_>) -> io::Result<()> {
    let mut buf = [0u8; protocol::MAX_MSG_LEN];
    let len = comm::serialize_message(msg, &mut buf)
        .ok_or_else(|| io::Error::other("NDJSON message exceeds output buffer"))?;
    out.write_all(&buf[..len])?;
    out.flush()
}

/// Generate default output filename with current timestamp.
fn default_output_path() -> PathBuf {
    let ts = Local::now().format("%Y%m%d-%H%M%S");
    PathBuf::from(format!("airhound-{ts}.csv"))
}

/// Get the current GPS location (macOS: CoreLocation, other: always None).
fn get_location(control: &ScanControl) -> Option<Location> {
    if let Some(location) = control.external_location() {
        return location;
    }
    #[cfg(target_os = "macos")]
    {
        location_macos::get_current_location()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

fn prepare_output(args: &Args) -> io::Result<WigleWriter<std::fs::File>> {
    let path = args.output.clone().unwrap_or_else(default_output_path);
    let writer = WigleWriter::new(open_output(&path, args.overwrite)?)?;
    log::info!("WiGLE CSV output: {}", path.display());
    Ok(writer)
}

#[derive(clap::Subcommand)]
enum DiscoveryCommand {
    /// Export one terminal live recording to a new local WiGLE CSV (no upload)
    ExportWigle {
        #[arg(long)]
        database: PathBuf,
        #[arg(long)]
        run_id: String,
        #[arg(long)]
        output: PathBuf,
    },
    /// Serve passive control operations over an owned private Unix socket
    Serve {
        #[arg(long)]
        socket: PathBuf,
        /// Expose read-only history from this recording database
        #[arg(long)]
        database: Option<PathBuf>,
        /// Enable explicit client requests to start recorded capture sessions
        #[arg(long, requires = "database")]
        capture: bool,
    },
    /// Attach to an existing service using the shared Rust client
    Client {
        #[arg(long)]
        socket: PathBuf,
        #[command(subcommand)]
        command: service_cli::ClientCommand,
    },
    /// Inspect supported receiver candidates without opening devices
    Devices {
        #[command(subcommand)]
        command: DeviceCommand,
    },
    /// Validate a receiver plan without starting scans or helper processes
    Session {
        #[command(subcommand)]
        command: SessionCommand,
    },
}
#[derive(clap::Subcommand)]
enum SessionCommand {
    /// Emit a JSON validation result and resolved requested assignments
    Validate {
        #[arg(long)]
        config: PathBuf,
    },
}
#[derive(clap::Subcommand)]
enum DeviceCommand {
    List {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        external_scanner: Option<PathBuf>,
        #[arg(long)]
        external_firmware: Option<PathBuf>,
        #[arg(long)]
        sniffle_python: Option<PathBuf>,
        #[arg(long)]
        sniffle_helper: Option<PathBuf>,
        #[arg(long)]
        sniffle_module_path: Option<PathBuf>,
    },
}

impl Args {
    fn filter_config(&self) -> FilterConfig {
        FilterConfig {
            min_rssi: self.rssi,
            alert_policy: self.alert_policy.unwrap_or_default(),
            ble_enabled: !self.no_ble,
            wifi_enabled: !self.no_wifi,
        }
    }
    fn session_filter_config(
        &self,
        plan: &airhound_hostd::session::SessionConfig,
    ) -> io::Result<FilterConfig> {
        let mut filter = self.filter_config();
        if let Some(policy) = plan.alert_policy {
            if self.alert_policy.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Specify alert policy either in the session file or --alert-policy, not both",
                ));
            }
            filter.alert_policy = policy;
        }
        Ok(filter)
    }
}

fn init_logging(verbose: u8) {
    let level = match verbose {
        0 => "info",
        1 => "debug",
        _ => "trace",
    };
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(level))
        .target(env_logger::Target::Stderr)
        .format_timestamp_millis()
        .init();
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let args = Args::parse();
    if let Some(DiscoveryCommand::ExportWigle {
        ref database,
        ref run_id,
        ref output,
    }) = args.command
    {
        let report = wigle_export::database(database, run_id, output)?;
        return observation::write_json(
            &mut io::stdout(),
            &serde_json::to_value(report).map_err(io::Error::other)?,
        );
    }
    if let Some(DiscoveryCommand::Serve {
        ref socket,
        ref database,
        capture,
    }) = args.command
    {
        init_logging(args.verbose);
        log::debug!("Starting AirHound control service (capture={capture})");
        return service_cli::serve(socket, database.clone(), capture).await;
    }
    if let Some(DiscoveryCommand::Client { socket, command }) = args.command {
        return service_cli::client(&socket, command).await;
    }
    if let Some(DiscoveryCommand::Session {
        command: SessionCommand::Validate { ref config },
    }) = args.command
    {
        return session_runtime::write_preview(config, &mut io::stdout()).await;
    }
    if let Some(DiscoveryCommand::Devices {
        command:
            DeviceCommand::List {
                json,
                all,
                external_scanner,
                external_firmware,
                sniffle_python,
                sniffle_helper,
                sniffle_module_path,
            },
    }) = args.command
    {
        let inventory = airhound_hostd::discovery::discover(&airhound_hostd::discovery::Options {
            all,
            external_scanner,
            external_firmware,
            sniffle_python,
            sniffle_helper,
            sniffle_module_path,
        })
        .await;
        return if json {
            observation::write_json(
                &mut io::stdout(),
                &serde_json::to_value(inventory).map_err(io::Error::other)?,
            )
        } else {
            airhound_hostd::discovery::write_text(&inventory, io::stdout().lock())
        };
    }

    init_logging(args.verbose);
    receiver::validate_selection(args.ble_adapter.as_deref(), cfg!(target_os = "macos"))
        .map_err(io::Error::other)?;
    if args.list_ble_adapters {
        let receivers =
            tokio::time::timeout(std::time::Duration::from_secs(10), receiver::discover())
                .await
                .map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::TimedOut,
                        "BLE adapter enumeration timed out; check permission and power",
                    )
                })?
                .map_err(io::Error::other)?;
        let mut descriptions: Vec<_> = receivers.into_iter().map(|(_, info)| info).collect();
        descriptions.sort_by(|a, b| a.adapter_id.cmp(&b.adapter_id));
        return observation::write_json(
            &mut io::stdout(),
            &serde_json::json!({
                "type":"ble_adapters", "schema_version":1, "backend":receiver::backend(), "adapters":descriptions
            }),
        );
    }
    let replay_plan = args
        .wifi_pcap
        .as_ref()
        .map(|path| {
            serde_json::from_value::<airhound_hostd::session::SessionConfig>(serde_json::json!({
            "version":1,"receivers":[{"id":"wifi-pcap","source":{"kind":"wifi_pcap","path":path}}]
        })).map_err(io::Error::other)
        })
        .transpose()?;
    if args.database.is_some() && args.session_config.is_none() && replay_plan.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--database requires --session-config or --wifi-pcap",
        ));
    }
    if args.session_config.is_some() || replay_plan.is_some() {
        let mut plan = match replay_plan {
            Some(plan) => plan.resolve()?,
            None => session_runtime::load(args.session_config.as_ref().expect("session path"))?,
        };
        let filter = args.session_filter_config(&plan)?;
        if plan.location.is_some() && args.gpsd.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "choose gpsd in the session plan or CLI flags, not both",
            ));
        }
        if let Some(endpoint) = args.gpsd.clone() {
            plan.location = Some(airhound_hostd::session::LocationConfig::Gpsd {
                endpoint,
                device: args.gpsd_device.clone(),
            });
            plan = plan.resolve()?;
        }
        let gps = plan.location.as_ref().map(gpsd::Options::from);
        let recording_config =
            serde_json::json!({"session":plan,"alert_policy":filter.alert_policy});
        let mut sources: Vec<_> = plan
            .receivers
            .iter()
            .map(|receiver| {
                (
                    receiver.id.clone(),
                    serde_json::json!({"requested_source":receiver.source}),
                )
            })
            .collect();
        let replay = plan.receivers.iter().all(|receiver| {
            matches!(
                receiver.source,
                airhound_hostd::session::Source::BlePcap { .. }
                    | airhound_hostd::session::Source::WifiPcap { .. }
                    | airhound_hostd::session::Source::MarauderCapture { .. }
            )
        });
        let receivers = session_runtime::prepare(plan).await?;
        let writer = prepare_output(&args)?;
        let (output, completion): (Box<dyn Write + Send>, _) =
            if let Some(path) = args.database.clone() {
                use airhound_hostd::storage::{output, writer::Writer, RecordingMode};
                sources.push((
                    output::SESSION_SOURCE.into(),
                    serde_json::json!({"kind":"session_control"}),
                ));
                let recorder = tokio::task::spawn_blocking(move || {
                    Writer::start(
                        path,
                        if replay {
                            RecordingMode::Replay
                        } else {
                            RecordingMode::Live
                        },
                        recording_config,
                        sources,
                    )
                })
                .await
                .map_err(io::Error::other)??;
                log::info!("recording run {}", recorder.run_id);
                let (output, completion) = output::attach(io::stdout(), recorder);
                (Box::new(output), Some(completion))
            } else {
                (Box::new(io::stdout()), None)
            };
        let command_recording = completion.clone();
        let result = session_runtime::run(
            receivers,
            filter,
            writer,
            output,
            gps,
            move |config, start, control| async move {
                if let Some(recording) = command_recording {
                    let (tx, rx) = mpsc::channel(8);
                    std::thread::spawn(move || {
                        if let Err(error) = read_commands(io::BufReader::new(io::stdin()), tx) {
                            log::error!("Command input failed: {error}");
                        }
                    });
                    let output = recording.output(io::stdout());
                    if let Err(error) =
                        command_loop_recording(rx, config, &control, start, output, Some(recording))
                            .await
                    {
                        log::error!("Recording command failed: {error}");
                        control.shutdown();
                    }
                } else {
                    stdin_command_loop(config, start, control).await;
                }
            },
            shutdown_signal(),
        )
        .await;
        if let Some(completion) = completion {
            let succeeded = result.is_ok();
            let recorded = tokio::task::spawn_blocking(move || completion.finish(succeeded))
                .await
                .map_err(io::Error::other)?;
            if let Err(error) = recorded {
                log::error!("recording could not finish successfully: {error}");
                return Err(error);
            }
        }
        return result;
    }
    if args
        .external_usb_selector
        .as_deref()
        .is_some_and(|s| !external_wifi::valid_usb_selector(s))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid canonical USB selector",
        ));
    }
    if args.external_scanner.is_some() {
        let channels = &args.external_channels;
        if channels.is_empty()
            || channels.len() > 38
            || channels
                .iter()
                .any(|c| !external_wifi::supported_receive_channel(*c))
            || channels
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != channels.len()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose unique supported external channels",
            ));
        }
    }
    let external = args
        .external_scanner
        .as_ref()
        .map(|path| external_scanner::Options {
            usb_selector: args.external_usb_selector.clone(),
            executable: path.clone(),
            firmware: args
                .external_firmware
                .clone()
                .expect("clap requires firmware"),
            channels: args.external_channels.clone(),
            dwell_ms: args.external_dwell_ms,
            #[cfg(test)]
            fixture_script: None,
        });
    let writer = prepare_output(&args)?;
    // An explicit missing selection is a startup error, not a fallback or a half-running session.
    let selected_ble = if let Some(id) = args.ble_adapter.as_deref() {
        Some(
            tokio::time::timeout(
                std::time::Duration::from_secs(10),
                receiver::selected(Some(id)),
            )
            .await
            .map_err(|_| {
                io::Error::new(io::ErrorKind::TimedOut, "BLE adapter selection timed out")
            })?
            .map_err(io::Error::other)?,
        )
    } else {
        None
    };
    let packet_source = if let Some(path) = args.ble_pcap.clone() {
        Some(ble_source::Source::Pcap(path))
    } else {
        args.sniffle_port
            .clone()
            .map(|port| ble_source::Source::Sniffle {
                port,
                python: args.sniffle_python.clone(),
                helper: args.sniffle_helper.clone().expect("required by clap"),
                module_path: args.sniffle_module_path.clone(),
                channel: args.sniffle_channel,
                coded: args.sniffle_coded,
            })
    };
    let fatal_ble_errors = packet_source.is_some();
    #[cfg(target_os = "macos")]
    location_macos::start();
    run_session(
        if external.is_some() {
            SessionPolicy::external()
        } else {
            SessionPolicy::native()
        }
        .with_fatal_ble(fatal_ble_errors)
        .with_gpsd(args.gpsd.clone().map(|endpoint| gpsd::Options {
            endpoint,
            device: args.gpsd_device.clone(),
            managed_executable: None,
        })),
        args.filter_config(),
        writer,
        io::stdout(),
        Scanners {
            ble: |tx, control| async move {
                if let Some(source) = packet_source {
                    return ble_source::scan(source, tx, control).await;
                }
                let selected = match selected_ble {
                    Some(selected) => Some(selected),
                    None => ble::initialize_selected(None, &control, &tx).await?,
                };
                let Some((adapter, receiver)) = selected else {
                    return Ok(());
                };
                control.set_receiver(receiver);
                log::info!(
                    "BLE receiver: {}",
                    control.receiver_id().as_deref().unwrap_or("unknown")
                );
                ble::scan_loop(adapter, tx, control)
                    .await
                    .map_err(io::Error::other)
            },
            wifi: |tx, control| async move {
                if let Some(options) = external {
                    return external_scanner::scan_loop(options, tx, control).await;
                }
                #[cfg(target_os = "macos")]
                {
                    wifi_macos::scan_loop(tx, control)
                        .await
                        .map_err(io::Error::other)
                }
                #[cfg(target_os = "linux")]
                {
                    match args.wifi_interface {
                        Some(interface) => wifi_linux::scan_loop(&interface, tx, control)
                            .await
                            .map_err(io::Error::other),
                        None => {
                            control.set_health(
                                Scanner::Wifi,
                                Phase::Disabled,
                                "monitor_interface_not_configured",
                            );
                            log::info!(
                                "WiFi disabled: select a monitor interface with --wifi-interface"
                            );
                            Ok(())
                        }
                    }
                }
                #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                {
                    drop(tx);
                    Ok(())
                }
            },
        },
        stdin_command_loop,
        shutdown_signal(),
    )
    .await
}

/// SIGTERM uses the same cooperative scanner shutdown as Ctrl-C.
async fn shutdown_signal() -> io::Result<()> {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! { result = tokio::signal::ctrl_c() => result, _ = terminate.recv() => Ok(()) }
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c().await
    }
}

#[derive(Clone)]
struct SessionPolicy {
    shutdown_budget: std::time::Duration,
    fatal_wifi_errors: bool,
    fatal_ble_errors: bool,
    gpsd: Option<gpsd::Options>,
}
impl SessionPolicy {
    fn with_fatal_ble(mut self, fatal: bool) -> Self {
        self.fatal_ble_errors = fatal;
        self
    }
    fn with_gpsd(mut self, options: Option<gpsd::Options>) -> Self {
        self.gpsd = options;
        self
    }
    fn native() -> Self {
        Self {
            shutdown_budget: std::time::Duration::from_secs(1),
            fatal_wifi_errors: false,
            fatal_ble_errors: false,
            gpsd: None,
        }
    }
    fn external() -> Self {
        Self {
            shutdown_budget: std::time::Duration::from_secs(40),
            fatal_wifi_errors: true,
            fatal_ble_errors: false,
            gpsd: None,
        }
    }
}

struct Scanners<B, W> {
    ble: B,
    wifi: W,
}

// Inject only the OS boundaries; startup, task ownership and shutdown are shared
// unchanged between the executable and in-memory integration tests.
async fn run_session<W, O, B, BF, F, FF, C, CF, S>(
    policy: SessionPolicy,
    config: FilterConfig,
    writer: WigleWriter<W>,
    output: O,
    scanners: Scanners<B, F>,
    commands: C,
    shutdown: S,
) -> io::Result<()>
where
    W: Write + Send + 'static,
    O: Write + Send + 'static,
    B: FnOnce(mpsc::Sender<ScanEvent>, ScanControl) -> BF + Send + 'static,
    BF: std::future::Future<Output = io::Result<()>> + Send,
    F: FnOnce(mpsc::Sender<ScanEvent>, ScanControl) -> FF + Send + 'static,
    FF: std::future::Future<Output = io::Result<()>> + Send,
    C: FnOnce(Arc<Mutex<FilterConfig>>, Instant, ScanControl) -> CF,
    CF: std::future::Future<Output = ()> + Send + 'static,
    S: std::future::Future<Output = io::Result<()>>,
{
    log::info!(
        "AirHound hostd v{} starting on {}",
        protocol::VERSION,
        BOARD_NAME
    );
    let control = ScanControl::new(true);
    let location_task = policy.gpsd.map(|options| {
        let source = gpsd::Source::new(options.device.clone());
        control.set_location_source(source.clone());
        tokio::spawn(gpsd::run(options, source, control.subscribe()))
    });
    let config = Arc::new(Mutex::new(config));
    let cfg = *config.lock().unwrap_or_else(|e| e.into_inner());
    let start = Instant::now();
    let (tx, rx) = mpsc::channel(32);
    let ble_tx = tx.clone();
    let (failure_tx, mut failures) = mpsc::channel(2);
    let ble_failure_tx = failure_tx.clone();
    let ble_control = control.clone();
    let ble = tokio::spawn(async move {
        if cfg.ble_enabled {
            ble_control.set_health(Scanner::Ble, Phase::Initializing, "adapter_initializing");
            if let Err(e) = (scanners.ble)(ble_tx, ble_control.clone()).await {
                ble_control.set_receiver_availability("unavailable");
                ble_control.set_health(
                    Scanner::Ble,
                    Phase::Unavailable,
                    "adapter_failed_check_permission_or_power",
                );
                log::error!("BLE scan error: {e}");
                if policy.fatal_ble_errors {
                    let _ = ble_failure_tx.send(e).await;
                }
            }
        } else {
            ble_control.set_health(Scanner::Ble, Phase::Disabled, "disabled_by_configuration");
        }
    });
    let wifi_control = control.clone();
    let wifi = tokio::spawn(async move {
        if cfg.wifi_enabled {
            wifi_control.set_health(Scanner::Wifi, Phase::Initializing, "adapter_initializing");
            if let Err(e) = (scanners.wifi)(tx, wifi_control.clone()).await {
                wifi_control.set_health(Scanner::Wifi, Phase::Unavailable, "adapter_failed");
                log::error!("WiFi scan error: {e}");
                if policy.fatal_wifi_errors {
                    let _ = failure_tx.send(e).await;
                }
            }
        } else {
            wifi_control.set_health(Scanner::Wifi, Phase::Disabled, "disabled_by_configuration");
        }
    });
    let mut filter = tokio::spawn(filter_task(
        rx,
        config.clone(),
        Arc::new(MacIndex::from_defaults()),
        start,
        writer,
        output,
        control.clone(),
    ));
    let command_task = tokio::spawn(commands(config, start, control.clone()));
    let result = tokio::select! {
        Some(error) = failures.recv() => {
            control.shutdown(); command_task.abort();
            let forced = stop_scanners(ble, wifi, policy.shutdown_budget).await;
            let _ = filter.await;
            if forced { log::error!("Scanner task cleanup exceeded shutdown budget"); }
            Err(error)
        }
        signal = shutdown => {
            control.shutdown();
            command_task.abort();
            let forced = stop_scanners(ble, wifi, policy.shutdown_budget).await;
            let drained = signal.and(filter.await.map_err(io::Error::other).and_then(|result| result));
            if forced && policy.fatal_wifi_errors { Err(io::Error::other("external scanner cleanup task aborted; radio state unverified")) } else { match failures.try_recv() { Ok(error) => Err(error), Err(_) => drained } }
        }
        result = &mut filter => {
            control.shutdown();
            command_task.abort();
            let forced = stop_scanners(ble, wifi, policy.shutdown_budget).await;
            let result = result.map_err(io::Error::other).and_then(|result| result);
            if forced && policy.fatal_wifi_errors { Err(io::Error::other("external scanner cleanup task aborted; radio state unverified")) } else { match failures.try_recv() { Ok(error) => Err(error), Err(_) => result } }
        }
    };
    let _ = command_task.await;
    if let Some(task) = location_task {
        let _ = task.await;
    }
    result
}

async fn stop_scanners(
    ble: tokio::task::JoinHandle<()>,
    wifi: tokio::task::JoinHandle<()>,
    budget: std::time::Duration,
) -> bool {
    stop_scanners_with_timers(
        ble,
        wifi,
        budget,
        #[cfg(test)]
        [None, None],
    )
    .await
}
async fn stop_scanners_with_timers(
    ble: tokio::task::JoinHandle<()>,
    wifi: tokio::task::JoinHandle<()>,
    budget: std::time::Duration,
    #[cfg(test)] witnesses: [Option<crate::test_support::TimerWitness>; 2],
) -> bool {
    async fn stop(
        mut task: tokio::task::JoinHandle<()>,
        budget: std::time::Duration,
        #[cfg(test)] witness: Option<crate::test_support::TimerWitness>,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + budget;
        let wait = tokio::time::timeout_at(deadline, &mut task);
        #[cfg(test)]
        let wait = async {
            match witness {
                Some(witness) => witness.observe(deadline, wait, Result::is_err).await,
                None => wait.await,
            }
        };
        match wait.await {
            Ok(result) => result.is_err(),
            Err(_) => {
                log::warn!("Scanner exceeded shutdown budget; canceling its task");
                task.abort();
                let _ = task.await;
                true
            }
        }
    }
    #[cfg(test)]
    let [ble_witness, wifi_witness] = witnesses;
    let (ble_forced, wifi_forced) = tokio::join!(
        stop(
            ble,
            budget,
            #[cfg(test)]
            ble_witness
        ),
        stop(
            wifi,
            budget,
            #[cfg(test)]
            wifi_witness
        )
    );
    ble_forced || wifi_forced
}

/// Report selected policy without implying it overrides forced-silent import paths.
fn configured_health(control: &ScanControl, config: &FilterConfig) -> serde_json::Value {
    let mut health = control.health_message();
    health["alert_policy"] = serde_json::json!(config.alert_policy);
    health["alert_policy_scope"] = serde_json::json!("signature_evidence");
    health["forced_silent_sources"] = serde_json::json!(["external_wifi", "marauder_import"]);
    health
}

/// Export address-bearing observations to CSV, matches and peripheral identities to NDJSON.
async fn filter_task<W: Write, O: Write>(
    mut rx: mpsc::Receiver<ScanEvent>,
    config: Arc<Mutex<FilterConfig>>,
    mac_index: Arc<MacIndex>,
    start_time: Instant,
    mut wigle: WigleWriter<W>,
    mut output: O,
    control: ScanControl,
) -> io::Result<()> {
    let mut mac_buf = protocol::MacString::new();
    let anonymous_mac_index = MacIndex::new();
    let mut flush_tick = tokio::time::interval(std::time::Duration::from_secs(5));
    flush_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let mut last_health = None;
    loop {
        let health = configured_health(&control, &config.lock().unwrap_or_else(|e| e.into_inner()));
        if last_health.as_ref() != Some(&health) {
            observation::write_json(&mut output, &health)?;
            last_health = Some(health);
        }
        let event = tokio::select! {
            event = rx.recv() => match event {
                Some(event) => event,
                None => {
                    let health = configured_health(&control, &config.lock().unwrap_or_else(|e| e.into_inner()));
                    if last_health.as_ref() != Some(&health) { observation::write_json(&mut output, &health)?; }
                    break;
                },
            },
            _ = flush_tick.tick() => {
                wigle.flush()?;
                continue;
            }
        };
        let (event, source, event_control) = match event {
            ScanEvent::Sourced {
                identity,
                control,
                event,
            } => (*event, Some(identity), control),
            event => (event, None, control.clone()),
        };
        let control = event_control;
        let (event, replay) = match event {
            ScanEvent::Replay { event, metadata } => (*event, Some(metadata)),
            event => (event, None),
        };
        let (event, wifi_metadata) = match event {
            ScanEvent::WiFiDetailed { event, metadata } => (ScanEvent::WiFi(event), Some(metadata)),
            event => (event, None),
        };
        let mut output = session_runtime::SourceWriter::new(&mut output, source.as_ref());
        output.replay = replay.as_ref();
        if let ScanEvent::ExternalStatus {
            ref diagnostics,
            diagnostics_invalid,
            ref identity,
            ref state,
            dropped,
            producer_dropped,
            reconnect_attempts,
            ref usb_selector,
        } = event
        {
            control.set_health(
                Scanner::Wifi,
                match state.as_str() {
                    "running" => Phase::Running,
                    "paused" => Phase::Paused,
                    _ => Phase::Unavailable,
                },
                "external_receiver_state",
            );
            let mut value = serde_json::json!({"type":"external_scanner_status","source":"mt7610u-lab","state":state,"host_dropped_observations":dropped,"producer_dropped_observations":producer_dropped,"reconnect_attempts":reconnect_attempts,"usb_selector":usb_selector,"identity":identity});
            if let Some(diagnostics) = diagnostics {
                value["diagnostics_v1"] = serde_json::json!(diagnostics);
            }
            if diagnostics_invalid {
                value["diagnostics_invalid"] = serde_json::json!(true);
            }
            control.set_receiver_summary(&value, diagnostics.as_deref());
            observation::write_json(&mut output, &value)?;
            continue;
        }
        if let ScanEvent::BleSourceStatus(ref value) = event {
            control.set_receiver_summary(value, None);
        }
        if let ScanEvent::BleSourceStatus(ref value)
        | ScanEvent::WifiReplayStatus(ref value)
        | ScanEvent::FirmwareStatus(ref value) = event
        {
            observation::write_json(&mut output, value)?;
            continue;
        }
        if !control.load(Ordering::Relaxed) {
            if replay.is_some()
                || matches!(&event, ScanEvent::MarauderReplay { .. })
                || matches!(&event, ScanEvent::BlePacket(packet) if packet.replay)
            {
                let mut state = control.subscribe();
                while !state.borrow().enabled && !state.borrow().shutdown {
                    if state.changed().await.is_err() {
                        break;
                    }
                }
                if state.borrow().shutdown {
                    break;
                }
            } else {
                continue;
            }
        }

        let cfg = *config.lock().unwrap_or_else(|e| e.into_inner());
        let now = replay
            .as_ref()
            .map(|record| record.csv_time())
            .unwrap_or_else(|| Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
        // A saved capture must never acquire the replay host's present-day location.
        let location = if replay.is_some() {
            None
        } else {
            get_location(&control)
        };
        if replay.is_none()
            && !matches!(&event, ScanEvent::Cellular { .. })
            && !matches!(&event, ScanEvent::MarauderReplay { .. })
            && !matches!(&event, ScanEvent::BlePacket(packet) if packet.replay)
        {
            output.receiver_location = control.external_location_evidence();
        }

        match event {
            ScanEvent::Cellular { record, generation } => {
                if generation == control.subscribe().borrow().generation {
                    output.preserve_ingress_location = true;
                    observation::write_json(&mut output, &record)?;
                }
            }
            ScanEvent::Sourced { .. } => return Err(io::Error::other("nested receiver envelope")),
            ScanEvent::BleSourceStatus(_)
            | ScanEvent::WifiReplayStatus(_)
            | ScanEvent::FirmwareStatus(_) => unreachable!(),
            ScanEvent::MarauderLive {
                packet,
                app_instance,
                ingestion_generation,
                received_at,
            } => {
                let state = *control.subscribe().borrow();
                let accepted = if state.shutdown {
                    state.generation.wrapping_sub(1)
                } else {
                    state.generation
                };
                if ingestion_generation != accepted {
                    continue;
                }
                let mut value = airhound_hostd::marauder::normalized_live_observation(
                    airhound_hostd::marauder::Record {
                        timestamp_micros32: packet.device_micros32,
                        frame: &packet.frame,
                    },
                    source
                        .as_ref()
                        .map(|s| s.receiver_id.as_str())
                        .unwrap_or("flipper-marauder"),
                    &mac_index,
                    cfg.alert_policy,
                );
                value["replay"] = false.into();
                value["source"] = "flipper_marauder".into();
                value["bridge"] = serde_json::json!({"protocol_version":1,"app_instance":format!("{app_instance:016x}"),"capture_generation":packet.generation,"app_uart_receive_uptime_ms":packet.app_uptime_ms,"device_clock_discontinuity":packet.clock_discontinuity,"host_received_at":received_at,"radio_loss":"unknown"});
                observation::write_json(&mut output, &value)?;
            }
            ScanEvent::MarauderReplay {
                timestamp_micros32,
                frame,
            } => {
                let value = airhound_hostd::marauder::normalized_observation(
                    airhound_hostd::marauder::Record {
                        timestamp_micros32,
                        frame: &frame,
                    },
                    source
                        .as_ref()
                        .map(|s| s.receiver_id.as_str())
                        .unwrap_or("marauder"),
                    &mac_index,
                );
                observation::write_json(&mut output, &value)?;
            }
            ScanEvent::Firmware { record, generation } => {
                let state = *control.subscribe().borrow();
                let accepted = if state.shutdown {
                    state.generation.wrapping_sub(1)
                } else {
                    state.generation
                };
                if generation == accepted {
                    observation::write_json(&mut output, &record.output(&cfg, &mac_index))?;
                }
            }
            ScanEvent::Replay { .. } => return Err(io::Error::other("nested replay envelope")),
            ScanEvent::BlePacket(ref packet) => {
                let state = *control.subscribe().borrow();
                let accepted_generation = if state.shutdown {
                    state.generation.wrapping_sub(1)
                } else {
                    state.generation
                };
                if !packet.replay && packet.ingestion_generation != accepted_generation {
                    continue;
                }
                let result = packet
                    .advertisement
                    .as_ref()
                    .filter(|_| packet.matchable())
                    .map(|snapshot| {
                        let input = BleScanInput {
                            address_type: if packet.address_type == "public" {
                                airhound::filter::BleAddressType::Public
                            } else {
                                airhound::filter::BleAddressType::Random
                            },
                            mac: packet.mac.as_ref().expect("addressed advertisement"),
                            name: &packet.name,
                            rssi: packet.rssi.expect("matchable RSSI"),
                            service_uuids_16: &[],
                            manufacturer_id: 0,
                            raw_ad: &[],
                        };
                        snapshot.with_view(|data| {
                            airhound::filter::filter_ble_packet_with_rules(
                                &input,
                                data,
                                &cfg,
                                &airhound::defaults::DEFAULT_RULE_DB,
                                &mac_index,
                            )
                        })
                    });
                let mut value = serde_json::to_value(packet).map_err(io::Error::other)?;
                value["type"] = serde_json::json!("ble_packet_observation");
                value["schema_version"] = serde_json::json!(1);
                value["identity_scope"] = serde_json::json!("ble_air_address");
                value["detection"] =
                    serde_json::to_value(result.as_ref().map(|r| r.detection(cfg.alert_policy)))
                        .map_err(io::Error::other)?;
                observation::write_json(&mut output, &value)?;
                if packet.matchable()
                    && cfg.ble_enabled
                    && packet.rssi.is_some_and(|rssi| rssi >= cfg.min_rssi)
                {
                    let context = ble_remote_id::Context {
                        peripheral_id: packet.address.as_deref().expect("address"),
                        identity_scope: "ble_air_address",
                        address: packet.address.as_deref(),
                        address_type: packet.address_type,
                        receiver_id: Some(&packet.source_id),
                        rssi: packet.rssi,
                        ts: start_time.elapsed().as_millis() as u32,
                    };
                    for record in &packet
                        .advertisement
                        .as_ref()
                        .expect("advertisement")
                        .service_data
                    {
                        ble_remote_id::emit_packet(
                            &mut output,
                            &context,
                            &record.uuid.0,
                            &record.payload,
                        )?;
                    }
                }
                if packet.matchable() {
                    let stamp =
                        chrono::DateTime::from_timestamp_micros(packet.captured_at_us as i64)
                            .ok_or_else(|| io::Error::other("invalid capture timestamp"))?
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string();
                    let manufacturer = packet
                        .advertisement
                        .as_ref()
                        .and_then(|s| s.manufacturer_data.first())
                        .map_or(0, |m| m.company_id);
                    wigle.write_ble(
                        packet.address.as_deref().expect("addressed advertisement"),
                        &packet.name,
                        &stamp,
                        packet.rssi.expect("matchable RSSI"),
                        manufacturer,
                        if packet.replay {
                            None
                        } else {
                            location.as_ref()
                        },
                    )?;
                }
            }
            ScanEvent::Ble(ref ble_event) => {
                // Write observation to WiGLE CSV (all networks, not just matches)
                mac_buf.clear();
                protocol::format_mac(&ble_event.mac, &mut mac_buf);
                wigle.write_ble(
                    &mac_buf,
                    ble_event.name.as_str(),
                    &now,
                    ble_event.rssi,
                    ble_event.manufacturer_id,
                    location.as_ref(),
                )?;

                // Retain observations and attach evidence; legacy match records remain additive.
                handle_ble_event(ble_event, &cfg, &mac_index, start_time, &mut output)?;
            }
            ScanEvent::BleSnapshot {
                ref event,
                ref id,
                address,
                ref snapshot,
            } => {
                let observed_mac = address.map(|mac| {
                    let mut text = protocol::MacString::new();
                    protocol::format_mac(&mac, &mut text);
                    text
                });
                if let Some(mac) = observed_mac.as_ref().filter(|_| snapshot.rssi_available) {
                    wigle.write_ble(
                        mac,
                        event.name.as_str(),
                        &now,
                        event.rssi,
                        event.manufacturer_id,
                        location.as_ref(),
                    )?;
                }
                let input = BleScanInput {
                    address_type: if snapshot.address_type == "public" {
                        airhound::filter::BleAddressType::Public
                    } else {
                        airhound::filter::BleAddressType::Unknown
                    },
                    mac: if address.is_some() {
                        &event.mac
                    } else {
                        &[0; 6]
                    },
                    name: event.name.as_str(),
                    rssi: event.rssi,
                    service_uuids_16: &[],
                    manufacturer_id: 0,
                    raw_ad: &[],
                };
                let index = if address.is_some() {
                    &mac_index
                } else {
                    &anonymous_mac_index
                };
                let mut snapshot_cfg = cfg;
                snapshot_cfg.ble_enabled &= snapshot.rssi_available;
                let result = snapshot.with_view(|data| {
                    airhound::filter::filter_ble_snapshot(&input, data, &snapshot_cfg, index)
                });
                // Linux consumers keep the legacy matched-record stream during migration.
                if !cfg!(target_os = "macos") && address.is_some() && snapshot.rssi_available {
                    emit_ble_match(event, &result, cfg.alert_policy, start_time, &mut output)?;
                }
                observation::write(
                    &mut output,
                    &observation::BleObservation {
                        kind: "ble_observation",
                        detection: result.detection(cfg.alert_policy),
                        peripheral_id: id,
                        address: observed_mac.as_ref().map(|s| s.as_str()),
                        address_source: observed_mac.as_ref().map(|_| {
                            if cfg!(target_os = "macos") {
                                "corebluetooth_private"
                            } else {
                                "btleplug"
                            }
                        }),
                        address_type: snapshot.address_type,
                        identity_scope: if cfg!(target_os = "macos") {
                            "corebluetooth"
                        } else {
                            "btleplug"
                        },
                        name: event.name.as_str(),
                        rssi: event.rssi,
                        service_uuids: &event.service_uuids_16,
                        manufacturer_id: event.manufacturer_id,
                        matches: &result.matches,
                        ts: start_time.elapsed().as_millis() as u32,
                        advertisement: Some(snapshot),
                    },
                )?;
                if cfg.ble_enabled && (!snapshot.rssi_available || event.rssi >= cfg.min_rssi) {
                    let context = ble_remote_id::Context {
                        peripheral_id: id,
                        identity_scope: if cfg!(target_os = "macos") {
                            "corebluetooth"
                        } else {
                            "btleplug"
                        },
                        address: observed_mac.as_ref().map(|s| s.as_str()),
                        address_type: snapshot.address_type,
                        receiver_id: snapshot.receiver_id.as_deref(),
                        rssi: snapshot.rssi_available.then_some(event.rssi),
                        ts: start_time.elapsed().as_millis() as u32,
                    };
                    for record in &snapshot.service_data {
                        ble_remote_id::emit(
                            &mut output,
                            &context,
                            &record.uuid.0,
                            &record.payload,
                            record.truncated,
                        )?;
                    }
                }
            }
            ScanEvent::BlePeripheral {
                ref event,
                ref id,
                address,
            } => {
                let input = BleScanInput {
                    address_type: airhound::filter::BleAddressType::Unknown,
                    mac: &[0; 6],
                    name: event.name.as_str(),
                    rssi: event.rssi,
                    service_uuids_16: &event.service_uuids_16,
                    manufacturer_id: event.manufacturer_id,
                    raw_ad: &event.raw_ad,
                };
                // Address type is unknown; do not treat rotating addresses as hardware identity.
                let mut result = airhound::filter::filter_ble(&input, &cfg, &anonymous_mac_index);
                result.basis = "possibly_cached";
                let observed_mac = address.map(|mac| {
                    let mut text = protocol::MacString::new();
                    protocol::format_mac(&mac, &mut text);
                    text
                });
                if let Some(mac) = &observed_mac {
                    wigle.write_ble(
                        mac,
                        event.name.as_str(),
                        &now,
                        event.rssi,
                        event.manufacturer_id,
                        location.as_ref(),
                    )?;
                }
                observation::write(
                    &mut output,
                    &observation::BleObservation {
                        kind: "ble_observation",
                        detection: result.detection(cfg.alert_policy),
                        advertisement: None,
                        peripheral_id: id,
                        address: observed_mac.as_ref().map(|s| s.as_str()),
                        address_source: observed_mac.as_ref().map(|_| "corebluetooth_private"),
                        address_type: "unknown",
                        identity_scope: if cfg!(target_os = "macos") {
                            "corebluetooth"
                        } else {
                            "btleplug"
                        },
                        name: event.name.as_str(),
                        rssi: event.rssi,
                        service_uuids: &event.service_uuids_16,
                        manufacturer_id: event.manufacturer_id,
                        matches: &result.matches,
                        ts: start_time.elapsed().as_millis() as u32,
                    },
                )?;
            }
            ScanEvent::ExternalWiFi {
                ref event,
                generation,
            } => {
                if cfg.wifi_enabled && control.subscribe().borrow().generation == generation {
                    observation::write_external(&mut output, event, &mac_index)?;
                }
            }
            ScanEvent::ExternalStatus { .. } => unreachable!("status handled before pause gate"),
            ScanEvent::WiFiDetailed { .. } => unreachable!("unwrapped WiFi metadata"),
            ScanEvent::WiFi(ref wifi_event) => {
                // Write observation to WiGLE CSV (all networks, not just matches)
                mac_buf.clear();
                protocol::format_mac(&wifi_event.mac, &mut mac_buf);
                let freq = wifi_event.frequency_mhz.map(u32::from).unwrap_or(0);
                wigle.write_wifi(
                    &mac_buf,
                    wifi_event.ssid.as_str(),
                    wifi_event.security.as_str(),
                    &now,
                    wifi_event.channel,
                    freq,
                    wifi_event.rssi,
                    location.as_ref(),
                )?;

                // Retain observations and attach evidence; legacy match records remain additive.
                handle_wifi_event_metadata(
                    wifi_event,
                    wifi_metadata.as_deref(),
                    &cfg,
                    &mac_index,
                    start_time,
                    &mut output,
                )?;
            }
            ScanEvent::Odid(ref event) => {
                if cfg.wifi_enabled && event.rssi >= cfg.min_rssi {
                    if let Some(frame) = airhound::odid::parse_odid_service_info(&event.raw_data) {
                        emit_odid(&frame, event, start_time, &mut output)?;
                    }
                }
            }
        }
    }

    // Flush remaining buffered writes on shutdown
    wigle.flush()
}

/// Filter and emit a BLE scan event (NDJSON on stdout if matched).
fn handle_ble_event(
    event: &airhound::scanner::BleEvent,
    cfg: &FilterConfig,
    mac_index: &MacIndex,
    start_time: Instant,
    output: &mut impl Write,
) -> io::Result<()> {
    let input = BleScanInput {
        address_type: airhound::filter::BleAddressType::Unknown,
        mac: &event.mac,
        name: event.name.as_str(),
        rssi: event.rssi,
        service_uuids_16: &event.service_uuids_16,
        manufacturer_id: event.manufacturer_id,
        raw_ad: &event.raw_ad,
    };

    let result = filter_ble_with_rules(&input, cfg, &defaults::DEFAULT_RULE_DB, mac_index);
    emit_ble_match(event, &result, cfg.alert_policy, start_time, output)
}

fn emit_ble_match(
    event: &airhound::scanner::BleEvent,
    result: &airhound::filter::FilterResult,
    policy: airhound::evidence::AlertPolicy,
    start_time: Instant,
    output: &mut impl Write,
) -> io::Result<()> {
    if !result.matched {
        return Ok(());
    }

    let mut mac_str = protocol::MacString::new();
    protocol::format_mac(&event.mac, &mut mac_str);

    let first_uuid = if !event.service_uuids_16.is_empty() {
        let mut s = protocol::UuidString::new();
        let _ = core::fmt::Write::write_fmt(
            &mut s,
            format_args!("0x{:04X}", event.service_uuids_16[0]),
        );
        Some(s)
    } else {
        None
    };

    let ts = start_time.elapsed().as_millis() as u32;

    let msg = DeviceMessage::BleScan {
        mac: &mac_str,
        name: &event.name,
        rssi: event.rssi,
        uuid: first_uuid.as_ref(),
        mfr: event.manufacturer_id,
        matches: &result.matches,
        rule: result.rule_names.first().copied(),
        ts,
    };

    write_message(output, &msg)?;
    write_message(
        output,
        &DeviceMessage::Detection {
            id: mac_str.as_str(),
            scope: "ble_address",
            ts,
            detection: result.detection(policy),
        },
    )
}

/// Filter and emit a WiFi scan event (NDJSON on stdout if matched).
#[cfg(test)]
fn handle_wifi_event(
    event: &airhound::scanner::WiFiEvent,
    cfg: &FilterConfig,
    mac_index: &MacIndex,
    start_time: Instant,
    output: &mut impl Write,
) -> io::Result<()> {
    handle_wifi_event_metadata(event, None, cfg, mac_index, start_time, output)
}

fn handle_wifi_event_metadata(
    event: &airhound::scanner::WiFiEvent,
    metadata: Option<&airhound_hostd::wifi_metadata::Metadata>,
    cfg: &FilterConfig,
    mac_index: &MacIndex,
    start_time: Instant,
    output: &mut impl Write,
) -> io::Result<()> {
    let input = WiFiScanInput {
        mac: &event.mac,
        ssid: event.ssid.as_str(),
        rssi: event.rssi,
    };

    let result = filter_wifi_with_rules(&input, cfg, &defaults::DEFAULT_RULE_DB, mac_index);

    let mut mac_str = protocol::MacString::new();
    protocol::format_mac(&event.mac, &mut mac_str);

    let ts = start_time.elapsed().as_millis() as u32;

    observation::write_json(
        output,
        &serde_json::json!({
            "type":"wifi_observation", "mac":mac_str.as_str(), "ssid":event.ssid.as_str(),
            "rssi":event.rssi, "ch":event.channel, "frame":event.frame_type.as_str(),
            "security":event.security.as_str(), "ts":ts,
            "frequency_mhz":event.frequency_mhz,
            "wifi_metadata":metadata.map(|value|value.projection()),
            "band":event.frequency_mhz.and_then(airhound::wifi_frequency::channel).map(|(band, _)| band.as_str()),
            "detection":result.detection(cfg.alert_policy)
        }),
    )?;
    if !result.matched {
        return Ok(());
    }
    let msg = DeviceMessage::WiFiScan {
        mac: &mac_str,
        ssid: &event.ssid,
        rssi: event.rssi,
        ch: event.channel,
        frame: event.frame_type.as_str(),
        matches: &result.matches,
        rule: result.rule_names.first().copied(),
        ts,
    };

    let mut legacy = serde_json::to_value(&msg).map_err(io::Error::other)?;
    legacy["frequency_mhz"] = serde_json::json!(event.frequency_mhz);
    legacy["band"] = serde_json::json!(event
        .frequency_mhz
        .and_then(airhound::wifi_frequency::channel)
        .map(|(band, _)| band.as_str()));
    observation::write_json(output, &legacy)?;
    write_message(
        output,
        &DeviceMessage::Detection {
            id: mac_str.as_str(),
            scope: "wifi_address",
            ts,
            detection: result.detection(cfg.alert_policy),
        },
    )
}

/// Read bounded command lines, preserving framing across arbitrary read chunks.
fn read_commands(
    mut reader: impl BufRead,
    tx: mpsc::Sender<Option<HostCommand>>,
) -> io::Result<()> {
    let mut framing = comm::LineReader::new();
    let mut bytes = [0u8; 256];
    loop {
        let count = reader.read(&mut bytes)?;
        let input = if count == 0 {
            &b"\n"[..]
        } else {
            &bytes[..count]
        };
        for &byte in input {
            if let Some(line) = framing.feed(byte) {
                if tx.blocking_send(comm::parse_command(line)).is_err() {
                    return Ok(());
                }
            }
        }
        if count == 0 {
            return Ok(());
        }
    }
}

async fn command_loop(
    commands: mpsc::Receiver<Option<HostCommand>>,
    config: Arc<Mutex<FilterConfig>>,
    scanning_state: &ScanControl,
    start_time: Instant,
    output: impl Write,
) -> io::Result<()> {
    command_loop_recording(commands, config, scanning_state, start_time, output, None).await
}

async fn command_loop_recording(
    mut commands: mpsc::Receiver<Option<HostCommand>>,
    config: Arc<Mutex<FilterConfig>>,
    scanning_state: &ScanControl,
    start_time: Instant,
    mut output: impl Write,
    recording: Option<airhound_hostd::storage::output::Completion>,
) -> io::Result<()> {
    while let Some(cmd) = commands.recv().await {
        let was_scanning = scanning_state.load(Ordering::Relaxed);
        let (cfg, scanning, result) = {
            let mut cfg = config.lock().unwrap_or_else(|e| e.into_inner());
            let mut scanning = was_scanning;
            let result = match cmd.as_ref() {
                Some(cmd) => {
                    comm::execute_command(cmd, &mut cfg, &mut scanning, false, None).map(|_| ())
                }
                None => Err(protocol::CommandError::InvalidCommand),
            };
            (*cfg, scanning, result)
        };
        if scanning != was_scanning {
            // Stop requests reach receivers before the durable pause barrier;
            // resume requests reach receivers only after its commit succeeds.
            if !scanning {
                scanning_state.store(false, Ordering::Relaxed);
            }
            if let Some(recording) = &recording {
                recording.transition(!scanning).await?;
            }
        }
        scanning_state.store(scanning, Ordering::Relaxed);
        write_message(&mut output, &comm::command_response(cmd.as_ref(), result))?;
        if matches!(cmd, Some(HostCommand::GetStatus)) {
            observation::write_json(&mut output, &configured_health(scanning_state, &cfg))?;
            write_message(
                &mut output,
                &DeviceMessage::Status {
                    scanning,
                    uptime: start_time.elapsed().as_secs() as u32,
                    heap_free: 0,
                    ble_clients: 0,
                    ble: None,
                    board: BOARD_NAME,
                    version: protocol::VERSION,
                },
            )?;
        }
    }
    Ok(())
}

/// Read NDJSON commands from stdin and dispatch them.
async fn stdin_command_loop(
    config: Arc<Mutex<FilterConfig>>,
    start_time: Instant,
    control: ScanControl,
) {
    input_command_loop(
        io::BufReader::new(io::stdin()),
        io::stdout(),
        config,
        start_time,
        &control,
    )
    .await;
}

async fn input_command_loop(
    input: impl BufRead + Send + 'static,
    output: impl Write,
    config: Arc<Mutex<FilterConfig>>,
    start_time: Instant,
    scanning: &ScanControl,
) {
    let (cmd_tx, cmd_rx) = mpsc::channel(8);
    std::thread::spawn(move || {
        if let Err(e) = read_commands(input, cmd_tx) {
            log::error!("Command input failed: {e}");
        }
    });
    if let Err(e) = command_loop(cmd_rx, config, scanning, start_time, output).await {
        log::error!("Command output failed: {e}");
    }
}

fn emit_odid(
    frame: &airhound::odid::OdidFrame,
    event: &airhound::scanner::OdidEvent,
    start: Instant,
    output: &mut impl Write,
) -> io::Result<()> {
    let mut mac = protocol::MacString::new();
    protocol::format_mac(&event.mac, &mut mac);
    let uas_id = frame.basic_id.as_ref().map(|id| {
        let mut s = protocol::NameString::new();
        let _ = s.push_str(&id.uas_id);
        s
    });
    let operator_id = frame.operator_id.as_ref().map(|id| {
        let mut s = protocol::NameString::new();
        let _ = s.push_str(&id.operator_id);
        s
    });
    write_message(
        output,
        &DeviceMessage::DroneSighting {
            mac: &mac,
            rssi: event.rssi,
            source: event.source.as_str(),
            uas_id: uas_id.as_ref(),
            ua_type: frame.basic_id.as_ref().map(|id| id.ua_type as u8),
            lat: frame.location.as_ref().map(|l| l.latitude),
            lon: frame.location.as_ref().map(|l| l.longitude),
            alt: frame.location.as_ref().map(|l| l.altitude_geo),
            speed: frame.location.as_ref().map(|l| l.speed_horizontal),
            operator_id: operator_id.as_ref(),
            rule: Some("Open Drone ID"),
            category: Some("drone"),
            ts: start.elapsed().as_millis() as u32,
        },
    )
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    #[test]
    fn cli_validates_configuration() {
        use clap::Parser;
        let args =
            super::Args::try_parse_from(["hostd", "--rssi", "-128", "--no-wifi", "-vv"]).unwrap();
        assert_eq!(args.rssi, -128);
        assert!(args.no_wifi);
        assert_eq!(args.verbose, 2);
        assert!(super::Args::try_parse_from(["hostd", "--session-config", "session.json"]).is_ok());
        for option in [
            "--sniffle-python",
            "--sniffle-channel",
            "--external-channels",
            "--external-dwell-ms",
            "--ble-adapter",
            "--ble-pcap",
        ] {
            assert!(
                super::Args::try_parse_from([
                    "hostd",
                    "--session-config",
                    "session.json",
                    option,
                    "37"
                ])
                .is_err(),
                "{option}"
            );
        }

        for flags in [
            vec!["--rssi", "1"],
            vec!["--rssi", "-129"],
            vec!["--no-ble", "--no-wifi"],
            vec!["--overwrite"],
        ] {
            assert!(super::Args::try_parse_from(std::iter::once("hostd").chain(flags)).is_err());
        }
    }

    #[test]
    fn policy_configuration_is_explicit_and_validated_before_scanning() {
        use airhound::evidence::AlertPolicy;
        let mut plan: airhound_hostd::session::SessionConfig = serde_json::from_str(
            r#"{"version":1,"receivers":[{"id":"ble","source":{"kind":"native_ble"}}]}"#,
        )
        .unwrap();
        let defaults = Args::try_parse_from(["hostd"]).unwrap();
        assert_eq!(
            defaults.session_filter_config(&plan).unwrap().alert_policy,
            AlertPolicy::RulesAndWatchlist
        );
        for policy in [
            "rules_and_watchlist",
            "watchlist_only",
            "all_matches",
            "silent",
        ] {
            let args = Args::try_parse_from(["hostd", "--alert-policy", policy]).unwrap();
            let expected: AlertPolicy = policy.parse().unwrap();
            assert_eq!(
                args.session_filter_config(&plan).unwrap().alert_policy,
                expected
            );
            plan.alert_policy = Some(expected);
            assert_eq!(
                defaults.session_filter_config(&plan).unwrap().alert_policy,
                expected
            );
            assert!(args.session_filter_config(&plan).is_err());
            plan.alert_policy = None;
        }
        assert!(Args::try_parse_from(["hostd", "--alert-policy", "loud"]).is_err());
        assert!(
            serde_json::from_str::<airhound_hostd::session::SessionConfig>(
                r#"{"version":1,"alert_policy":"loud","receivers":[]}"#
            )
            .is_err()
        );
    }

    #[test]
    fn existing_output_requires_explicit_overwrite() {
        use std::io::Write;
        let directory = crate::test_directory::create("airhound-output").unwrap();
        let path = directory.join("output.csv");
        super::open_output(&path, false)
            .unwrap()
            .write_all(b"keep me")
            .unwrap();
        assert_eq!(
            super::open_output(&path, false).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
        drop(super::open_output(&path, true).unwrap());
        assert!(std::fs::read(&path).unwrap().is_empty());
        std::fs::remove_dir_all(directory).unwrap();
    }

    use super::*;
    use std::sync::atomic::AtomicUsize;

    async fn pending_once<F: std::future::Future>(mut future: std::pin::Pin<&mut F>) {
        assert!(matches!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(future.as_mut().poll(cx))).await,
            std::task::Poll::Pending
        ));
    }
    async fn wait_shutdown(control: ScanControl) -> io::Result<()> {
        let mut state = control.subscribe();
        while !state.borrow().shutdown {
            state.changed().await.map_err(io::Error::other)?;
        }
        Ok(())
    }

    #[derive(Clone, Default)]
    struct RecordingWriter {
        bytes: Arc<Mutex<Vec<u8>>>,
        flushes: Arc<AtomicUsize>,
    }

    impl Write for RecordingWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.bytes.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.flushes.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    // Existing observation/command assertions exclude additive health/evidence streams.
    fn data_output(output: &RecordingWriter) -> String {
        recorded(output)
            .lines()
            .filter(|line| {
                !matches!(
                    serde_json::from_str::<serde_json::Value>(line).unwrap()["type"].as_str(),
                    Some("scanner_health" | "detection" | "wifi_observation")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[tokio::test]
    async fn failed_adapter_is_reported_even_without_observations() {
        crate::test_support::manual_time(async {
            let output = RecordingWriter::default();
            run_session(
                SessionPolicy::native(),
                FilterConfig {
                    wifi_enabled: false,
                    ..FilterConfig::new()
                },
                WigleWriter::new(Vec::new()).unwrap(),
                output.clone(),
                Scanners {
                    ble: |_, _| async { Err(io::Error::other("denied")) },
                    wifi: |_, _| async { panic!("disabled") },
                },
                |_, _, _| std::future::pending(),
                std::future::pending(),
            )
            .await
            .unwrap();
            let messages: Vec<serde_json::Value> = recorded(&output)
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            let health = messages.last().unwrap();
            assert_eq!(health["type"], "scanner_health");
            assert_eq!(health["scanners"]["ble"]["state"], "unavailable");
            assert_eq!(health["scanners"]["wifi"]["state"], "disabled");
            assert_eq!(health["scan_requested"], true);
        })
        .await;
    }

    #[tokio::test]
    async fn recording_commands_commit_pause_resume_and_retain_replies() {
        crate::test_support::manual_time(async {
            use airhound_hostd::storage::{
                self, output::SESSION_SOURCE, writer::Writer, RecordingMode,
            };
            let root = std::env::temp_dir().join(format!(
                "airhound-command-storage-{}-{}",
                std::process::id(),
                storage::now_us().unwrap()
            ));
            std::fs::create_dir(&root).unwrap();
            let path = root.join("recording.sqlite");
            let writer = Writer::start(
                path.clone(),
                RecordingMode::Replay,
                serde_json::json!({}),
                vec![(SESSION_SOURCE.into(), serde_json::json!({}))],
            )
            .unwrap();
            let run = writer.run_id.clone();
            let (output, completion) = storage::output::attach(Vec::new(), writer);
            let (tx, rx) = mpsc::channel(8);
            std::thread::spawn(move || {
                read_commands(
                    io::Cursor::new(
                        b"{\"cmd\":\"stop\"}\n{\"cmd\":\"stop\"}\n{\"cmd\":\"start\"}\n",
                    ),
                    tx,
                )
            })
            .join()
            .unwrap()
            .unwrap();
            let control = ScanControl::new(true);
            command_loop_recording(
                rx,
                Arc::new(Mutex::new(FilterConfig::new())),
                &control,
                Instant::now(),
                output,
                Some(completion.clone()),
            )
            .await
            .unwrap();
            assert!(control.load(Ordering::Relaxed));
            tokio::task::spawn_blocking(move || completion.finish(true))
                .await
                .unwrap()
                .unwrap();
            let reader = storage::Reader::open(&path).unwrap();
            let records = reader.records(&run, 0, 10).unwrap();
            assert_eq!(records.records.len(), 3);
            assert!(records
                .records
                .iter()
                .all(|record| record.kind == "command_result"));
            let connection = rusqlite::Connection::open_with_flags(
                &path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            let states: Vec<String> = connection
                .prepare("SELECT state FROM transitions ORDER BY id")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert_eq!(states, ["recording", "paused", "recording", "finished"]);
            drop(connection);
            drop(reader);
            std::fs::remove_dir_all(root).unwrap();
        })
        .await;
    }

    #[tokio::test]
    async fn command_input_changes_state_and_returns_status_in_order() {
        crate::test_support::manual_time(async {
        let (tx, rx) = mpsc::channel(1);
        let input = b"{\"cmd\":\"stop\"}\n{\"cmd\":\"status\"}\n{\"cmd\":\"set_rssi\",\"min_rssi\":-65}\n{\"cmd\":\"start\"}\n{\"cmd\":\"status\"}";
        // BufReader may bypass its buffer for large reads, so constrain the
        // underlying stream itself to one byte per read.
        struct Bytewise(&'static [u8]);
        impl io::Read for Bytewise {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                if out.is_empty() || self.0.is_empty() {
                    return Ok(0);
                }
                out[0] = self.0[0];
                self.0 = &self.0[1..];
                Ok(1)
            }
        }
        let producer = std::thread::spawn(move || {
            read_commands(io::BufReader::with_capacity(1, Bytewise(input)), tx)
        });
        let config = Arc::new(Mutex::new(FilterConfig::new()));
        let scanning = ScanControl::new(true);
        let output = RecordingWriter::default();
        command_loop(
            rx,
            config.clone(),
            &scanning,
            Instant::now(),
            output.clone(),
        )
        .await
        .unwrap();
        producer.join().unwrap().unwrap();
        assert!(scanning.load(Ordering::Relaxed));
        assert_eq!(config.lock().unwrap().min_rssi, -65);
        let bytes = output.bytes.lock().unwrap().clone();
        let text = String::from_utf8(bytes).unwrap();
        let lines: Vec<_> = text
            .lines()
            .filter(|line| line.contains("\"type\":\"status\""))
            .collect();
        assert_eq!(
            text.lines()
                .filter(|line| line.contains("\"type\":\"command_result\""))
                .count(),
            5
        );
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("\"scanning\":false"));
        assert!(lines[1].contains("\"scanning\":true"));
        assert_eq!(output.flushes.load(Ordering::Relaxed), 9);
        }).await;
    }

    #[tokio::test]
    async fn oversized_command_cannot_execute_its_suffix() {
        crate::test_support::manual_time(async {
            let (tx, mut rx) = mpsc::channel(2);
            let producer = std::thread::spawn(move || {
                let mut input = vec![b'x'; protocol::MAX_MSG_LEN + 1];
                input.extend_from_slice(b"{\"cmd\":\"stop\"}\n{\"cmd\":\"status\"}\n");
                read_commands(io::Cursor::new(input), tx)
            });
            assert!(matches!(
                rx.recv().await,
                Some(Some(HostCommand::GetStatus))
            ));
            assert!(rx.recv().await.is_none());
            producer.join().unwrap().unwrap();
        })
        .await;
    }

    #[tokio::test]
    async fn command_errors_are_observable_without_state_changes() {
        crate::test_support::manual_time(async {
        let (tx, rx) = mpsc::channel(1);
        let producer = std::thread::spawn(move || {
            read_commands(io::Cursor::new(b"oops\n{\"cmd\":\"set_rssi\",\"min_rssi\":1}\n{\"cmd\":\"set_mode\",\"mode\":\"ap\"}\n"), tx)
        });
        let config = Arc::new(Mutex::new(FilterConfig::new()));
        let scanning = ScanControl::new(true);
        let mut output = Vec::new();
        command_loop(rx, config.clone(), &scanning, Instant::now(), &mut output)
            .await
            .unwrap();
        producer.join().unwrap().unwrap();
        let output = String::from_utf8(output).unwrap();
        for error in ["invalid_command", "invalid_argument", "unsupported"] {
            assert!(output.contains(error));
        }
        assert_eq!(output.lines().count(), 3);
        assert_eq!(config.lock().unwrap().min_rssi, -90);
        assert!(scanning.load(Ordering::Relaxed));
        }).await;
    }

    struct FailingWriter;
    impl Write for FailingWriter {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }

    #[tokio::test]
    async fn command_output_failure_is_returned() {
        crate::test_support::manual_time(async {
            let (tx, rx) = mpsc::channel(1);
            tx.send(Some(HostCommand::GetStatus)).await.unwrap();
            drop(tx);
            let err = command_loop(
                rx,
                Arc::new(Mutex::new(FilterConfig::new())),
                &ScanControl::new(true),
                Instant::now(),
                FailingWriter,
            )
            .await
            .unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
        })
        .await;
    }

    #[tokio::test]
    async fn shutdown_cancels_idle_and_backpressured_scanners_and_drains_output() {
        crate::test_support::manual_time(async {
            for busy in [false, true] {
                let recording = RecordingWriter::default();
                let writer = WigleWriter::new(recording.clone()).unwrap();
                let (tx, rx) = mpsc::channel(1);
                let event = airhound::scanner::BleAdvParser::parse(&[0x56; 6], -55, &[]);
                tx.send(ScanEvent::Ble(event.clone())).await.unwrap();
                let (entered, ready) = tokio::sync::oneshot::channel();
                let scanner = tokio::spawn(async move {
                    let work = async move {
                        if busy {
                            while tx.send(ScanEvent::Ble(event.clone())).await.is_ok() {}
                        } else {
                            let _hold = tx;
                            std::future::pending::<()>().await;
                        }
                    };
                    tokio::pin!(work);
                    pending_once(work.as_mut()).await;
                    entered.send(()).unwrap();
                    work.await;
                });
                ready.await.unwrap();
                let output = tokio::spawn(filter_task(
                    rx,
                    Arc::new(Mutex::new(FilterConfig::new())),
                    Arc::new(MacIndex::from_defaults()),
                    Instant::now(),
                    writer,
                    Vec::new(),
                    ScanControl::new(true),
                ));
                let (witness, mut events) = crate::test_support::TimerWitness::channel();
                let stopped = tokio::spawn(stop_scanners_with_timers(
                    scanner,
                    tokio::spawn(async {}),
                    std::time::Duration::from_secs(1),
                    [Some(witness), None],
                ));
                crate::test_support::advance_registered_timer(&mut events).await;
                assert!(
                    stopped.await.unwrap(),
                    "uncooperative scanner required owned cancellation"
                );
                output.await.unwrap().unwrap();
                assert!(String::from_utf8(recording.bytes.lock().unwrap().clone())
                    .unwrap()
                    .contains("56:56:56:56:56:56"));
            }
        })
        .await;
    }

    #[tokio::test]
    async fn csv_failure_terminates_output_and_closes_scan_channel() {
        crate::test_support::manual_time(async {
            struct FailAfterHeader {
                fail: Arc<AtomicBool>,
            }
            impl Write for FailAfterHeader {
                fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                    if self.fail.load(Ordering::Relaxed) {
                        Err(io::ErrorKind::StorageFull.into())
                    } else {
                        Ok(bytes.len())
                    }
                }
                fn flush(&mut self) -> io::Result<()> {
                    if self.fail.load(Ordering::Relaxed) {
                        Err(io::ErrorKind::StorageFull.into())
                    } else {
                        Ok(())
                    }
                }
            }
            let fail = Arc::new(AtomicBool::new(false));
            let writer = WigleWriter::new(FailAfterHeader { fail: fail.clone() }).unwrap();
            let (tx, rx) = mpsc::channel(1);
            let output = filter_task(
                rx,
                Arc::new(Mutex::new(FilterConfig::new())),
                Arc::new(MacIndex::from_defaults()),
                Instant::now(),
                writer,
                Vec::new(),
                ScanControl::new(true),
            );
            tokio::pin!(output);
            // Poll the real filter to register its periodic flush before injecting failure.
            pending_once(output.as_mut()).await;
            fail.store(true, Ordering::Relaxed);
            tokio::time::advance(std::time::Duration::from_secs(5)).await;
            let result = output.await;
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::StorageFull);
            assert!(tx.is_closed());
        })
        .await;
    }

    #[tokio::test]
    async fn output_flushes_while_scanners_are_idle_and_on_channel_close() {
        crate::test_support::manual_time(async {
            let recording = RecordingWriter::default();
            let writer = WigleWriter::new(recording.clone()).unwrap();
            let (tx, rx) = mpsc::channel(2);
            let output = filter_task(
                rx,
                Arc::new(Mutex::new(FilterConfig::new())),
                Arc::new(MacIndex::from_defaults()),
                Instant::now(),
                writer,
                Vec::new(),
                ScanControl::new(true),
            );
            tokio::pin!(output);
            // Observe the initial interval tick finish before queuing an observation.
            pending_once(output.as_mut()).await;
            let initial_flushes = recording.flushes.load(Ordering::Relaxed);
            let event = airhound::scanner::BleAdvParser::parse(&[0x12; 6], -55, &[]);
            tx.send(ScanEvent::Ble(event)).await.unwrap();
            pending_once(output.as_mut()).await;
            tokio::time::advance(std::time::Duration::from_secs(5)).await;
            pending_once(output.as_mut()).await;
            assert!(recording.flushes.load(Ordering::Relaxed) > initial_flushes);
            let bytes = recording.bytes.lock().unwrap().clone();
            assert!(String::from_utf8(bytes)
                .unwrap()
                .contains("12:12:12:12:12:12"));

            let event = airhound::scanner::BleAdvParser::parse(&[0x34; 6], -55, &[]);
            tx.send(ScanEvent::Ble(event)).await.unwrap();
            drop(tx);
            output.await.unwrap();
            let bytes = recording.bytes.lock().unwrap().clone();
            assert!(String::from_utf8(bytes)
                .unwrap()
                .contains("34:34:34:34:34:34"));
        })
        .await;
    }
    fn ble_match() -> ScanEvent {
        let mut event = airhound::scanner::BleAdvParser::parse(&[0x12; 6], -45, &[]);
        event.name.push_str("FS Ext Battery").unwrap();
        event.service_uuids_16.push(0x180a).unwrap();
        ScanEvent::Ble(event)
    }

    fn wifi_match() -> ScanEvent {
        ScanEvent::WiFi(airhound::scanner::WiFiEvent {
            mac: [0x34; 6],
            ssid: "Flock-123456".try_into().unwrap(),
            rssi: -50,
            channel: 6,
            frequency_mhz: None,
            frame_type: airhound::scanner::FrameType::Beacon,
            raw_ies: Default::default(),
            security: "[WPA2-PSK]".try_into().unwrap(),
        })
    }

    #[tokio::test]
    async fn policies_apply_across_ble_wifi_without_changing_evidence_or_retention() {
        crate::test_support::manual_time(async {
            use airhound::evidence::AlertPolicy;
            let mut baseline = None;
            for policy in [
                AlertPolicy::RulesAndWatchlist,
                AlertPolicy::WatchlistOnly,
                AlertPolicy::AllMatches,
                AlertPolicy::Silent,
            ] {
                let output = RecordingWriter::default();
                let csv = RecordingWriter::default();
                run_session(
                    SessionPolicy::native(),
                    FilterConfig {
                        alert_policy: policy,
                        ..FilterConfig::new()
                    },
                    WigleWriter::new(csv.clone()).unwrap(),
                    output.clone(),
                    Scanners {
                        ble: |tx: mpsc::Sender<ScanEvent>, _| async move {
                            tx.send(ble_match()).await.unwrap();
                            Ok(())
                        },
                        wifi: |tx: mpsc::Sender<ScanEvent>, _| async move {
                            tx.send(wifi_match()).await.unwrap();
                            Ok(())
                        },
                    },
                    |_, _, _| std::future::pending(),
                    std::future::pending(),
                )
                .await
                .unwrap();
                assert_eq!(recorded(&csv).lines().count(), 4);
                let rows: Vec<serde_json::Value> = recorded(&output)
                    .lines()
                    .map(|s| serde_json::from_str(s).unwrap())
                    .collect();
                let health = rows.iter().find(|r| r["type"] == "scanner_health").unwrap();
                assert_eq!(health["alert_policy"], serde_json::json!(policy));
                assert_eq!(health["alert_policy_scope"], "signature_evidence");
                let mut evidence: Vec<_> = rows
                    .iter()
                    .filter(|r| r["type"] == "detection")
                    .cloned()
                    .collect();
                assert_eq!(evidence.len(), 2);
                evidence.sort_by_key(|r| r["scope"].as_str().unwrap().to_owned());
                for row in &mut evidence {
                    assert_eq!(row["detection"]["policy"], serde_json::json!(policy));
                    assert_eq!(
                        row["detection"]["alert"],
                        if policy == AlertPolicy::AllMatches {
                            "match"
                        } else {
                            "suppressed"
                        }
                    );
                    row.as_object_mut().unwrap().remove("ts");
                    row["detection"].as_object_mut().unwrap().remove("policy");
                    row["detection"].as_object_mut().unwrap().remove("alert");
                }
                if let Some(ref baseline) = baseline {
                    assert_eq!(&evidence, baseline);
                } else {
                    baseline = Some(evidence);
                }
            }
        })
        .await;
    }

    #[tokio::test]
    async fn detailed_wifi_metadata_survives_the_actual_event_pipeline() {
        crate::test_support::manual_time(async {
            use airhound_hostd::wifi_metadata::{BoundedBytes, Metadata, MAX_IE_BYTES};
            let ScanEvent::WiFi(mut event) = wifi_match() else {
                unreachable!()
            };
            event.frequency_mhz = Some(5955);
            let raw = vec![0, 2, 255, 128, 222, 2, 1, 2];
            let metadata = Metadata {
                source: "corewlan_scan_snapshot",
                ssid_bytes: Some(BoundedBytes::new(&[255, 128], 32)),
                information_elements: Some(BoundedBytes::new(&raw, MAX_IE_BYTES)),
                frequency_provenance: Some("derived_from_corewlan_band_channel"),
                ..Metadata::default()
            };
            let (tx, rx) = mpsc::channel(2);
            tx.send(ScanEvent::WiFiDetailed {
                event,
                metadata: Box::new(metadata),
            })
            .await
            .unwrap();
            drop(tx);
            let output = RecordingWriter::default();
            filter_task(
                rx,
                Arc::new(Mutex::new(FilterConfig::new())),
                Arc::new(MacIndex::from_defaults()),
                Instant::now(),
                WigleWriter::new(RecordingWriter::default()).unwrap(),
                output.clone(),
                ScanControl::new(true),
            )
            .await
            .unwrap();
            let rows: Vec<serde_json::Value> = recorded(&output)
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            let row = rows
                .iter()
                .find(|row| row["type"] == "wifi_observation")
                .unwrap();
            assert_eq!(
                row["wifi_metadata"]["information_elements"]["bytes"],
                serde_json::json!(raw)
            );
            assert_eq!(
                row["wifi_metadata"]["ssid"]["bytes"],
                serde_json::json!([255, 128])
            );
            let projected = airhound_hostd::receiver_metadata::project(row).unwrap();
            assert_eq!(projected["frequency_mhz"], 5955);
            assert_eq!(
                projected["frequency_basis"],
                "derived_from_corewlan_band_channel"
            );
            assert_eq!(
                projected["wifi"]["frame_basis"],
                "os_scan_snapshot_subtype_unknown"
            );
            assert!(projected["phy"].is_null());
        })
        .await;
    }

    #[test]
    fn wifi_output_keeps_overlapping_channel_bands_and_unknown_metadata() {
        for (frequency, expected_band) in [
            (Some(2412), Some("2.4GHz")),
            (Some(5955), Some("6GHz")),
            (None, None),
        ] {
            let ScanEvent::WiFi(mut event) = wifi_match() else {
                unreachable!()
            };
            event.channel = 1;
            event.frequency_mhz = frequency;
            let mut output = Vec::new();
            handle_wifi_event(
                &event,
                &FilterConfig::new(),
                &MacIndex::from_defaults(),
                Instant::now(),
                &mut output,
            )
            .unwrap();
            let rows: Vec<serde_json::Value> = String::from_utf8(output)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            let wifi: Vec<_> = rows
                .iter()
                .filter(|r| r["type"] == "wifi_observation" || r["type"] == "wifi")
                .collect();
            assert_eq!(wifi.len(), 2);
            for row in wifi {
                assert_eq!(row["ch"], 1);
                assert_eq!(row["frequency_mhz"], serde_json::json!(frequency));
                assert_eq!(row["band"], serde_json::json!(expected_band));
            }
        }
    }

    #[test]
    fn weak_wifi_is_retained_without_legacy_match_or_alert() {
        let ScanEvent::WiFi(mut event) = wifi_match() else {
            unreachable!()
        };
        event.rssi = -110;
        let mut output = Vec::new();
        handle_wifi_event(
            &event,
            &FilterConfig::new(),
            &MacIndex::from_defaults(),
            Instant::now(),
            &mut output,
        )
        .unwrap();
        let text = String::from_utf8(output).unwrap();
        let rows: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["type"], "wifi_observation");
        assert_eq!(rows[0]["rssi"], -110);
        assert_eq!(rows[0]["ssid"], "Flock-123456");
        assert_eq!(rows[0]["detection"]["alert"], "none");
    }

    fn recorded(writer: &RecordingWriter) -> String {
        String::from_utf8(writer.bytes.lock().unwrap().clone()).unwrap()
    }

    #[tokio::test]
    async fn session_records_all_observations_but_only_emits_matches() {
        crate::test_support::manual_time(async {
            let csv = RecordingWriter::default();
            let output = RecordingWriter::default();
            run_session(
                SessionPolicy::native(),
                FilterConfig::new(),
                WigleWriter::new(csv.clone()).unwrap(),
                output.clone(),
                Scanners {
                    ble: |tx: mpsc::Sender<ScanEvent>, _control| async move {
                        tx.send(ble_match()).await.unwrap();
                        tx.send(ScanEvent::Ble(airhound::scanner::BleAdvParser::parse(
                            &[0x56; 6],
                            -55,
                            &[],
                        )))
                        .await
                        .unwrap();
                        let ScanEvent::Ble(mut weak) = ble_match() else {
                            unreachable!()
                        };
                        weak.rssi = -110;
                        tx.send(ScanEvent::Ble(weak)).await.unwrap();
                        Ok(())
                    },
                    wifi: |tx: mpsc::Sender<ScanEvent>, _control| async move {
                        tx.send(wifi_match()).await.unwrap();
                        let ScanEvent::WiFi(mut other) = wifi_match() else {
                            unreachable!()
                        };
                        other.ssid = "Home".try_into().unwrap();
                        tx.send(ScanEvent::WiFi(other)).await.unwrap();
                        Ok(())
                    },
                },
                |_, _, _| std::future::pending(),
                std::future::pending(),
            )
            .await
            .unwrap();
            let csv = recorded(&csv);
            assert_eq!(csv.lines().count(), 7, "{csv}");
            assert!(csv.contains("56:56:56:56:56:56"));
            assert!(csv.contains("-110"));
            let all: Vec<serde_json::Value> = recorded(&output)
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            let observations: Vec<_> = all
                .iter()
                .filter(|r| r["type"] == "wifi_observation")
                .collect();
            assert_eq!(observations.len(), 2);
            assert!(observations.iter().any(|r| r["ssid"] == "Home"));
            let evidence: Vec<_> = all.iter().filter(|r| r["type"] == "detection").collect();
            assert_eq!(evidence.len(), 2);
            for e in evidence {
                assert_eq!(e["detection"]["alert"], "suppressed");
                assert!(all
                    .iter()
                    .any(|r| r["mac"] == e["id"] && r["ts"] == e["ts"]));
            }
            let messages = data_output(&output);
            assert_eq!(messages.lines().count(), 2, "{messages}");
            assert!(messages.contains("Flock-123456"));
            assert!(messages.contains("FS Ext Battery"));
            assert!(messages.contains("0x180A"));
            assert!(!messages.contains("Home"));
        })
        .await;
    }

    #[tokio::test]
    async fn disabled_adapters_are_not_opened_and_backend_failure_is_isolated() {
        crate::test_support::manual_time(async {
            for ble_enabled in [true, false] {
                let output = RecordingWriter::default();
                let config = FilterConfig {
                    ble_enabled,
                    wifi_enabled: !ble_enabled,
                    ..FilterConfig::new()
                };
                run_session(
                    SessionPolicy::native(),
                    config,
                    WigleWriter::new(Vec::new()).unwrap(),
                    output.clone(),
                    Scanners {
                        ble: move |_: mpsc::Sender<ScanEvent>, _control| async move {
                            assert!(ble_enabled, "disabled BLE adapter opened");
                            Err(io::Error::other("adapter unavailable"))
                        },
                        wifi: move |tx: mpsc::Sender<ScanEvent>, _control| async move {
                            assert!(!ble_enabled, "disabled WiFi adapter opened");
                            tx.send(wifi_match()).await.unwrap();
                            Err(io::Error::other("adapter disconnected"))
                        },
                    },
                    |_, _, _| std::future::pending(),
                    std::future::pending(),
                )
                .await
                .unwrap();
                assert_eq!(
                    data_output(&output).lines().count(),
                    usize::from(!ble_enabled)
                );
            }
            let output = RecordingWriter::default();
            run_session(
                SessionPolicy::native(),
                FilterConfig::new(),
                WigleWriter::new(Vec::new()).unwrap(),
                output.clone(),
                Scanners {
                    ble: |_, _| async { Err(io::Error::other("permission denied")) },
                    wifi: |tx: mpsc::Sender<ScanEvent>, _control| async move {
                        tx.send(wifi_match()).await.unwrap();
                        Ok(())
                    },
                },
                |_, _, _| std::future::pending(),
                std::future::pending(),
            )
            .await
            .unwrap();
            assert_eq!(data_output(&output).lines().count(), 1);
        })
        .await;
    }

    #[tokio::test]
    async fn session_shutdown_drains_queued_events_and_reports_signal_failure() {
        crate::test_support::manual_time(async {
            for signal_fails in [false, true] {
                let output = RecordingWriter::default();
                let (ready, wait) = tokio::sync::oneshot::channel();
                let result = run_session(
                    SessionPolicy::native(),
                    FilterConfig::new(),
                    WigleWriter::new(Vec::new()).unwrap(),
                    output.clone(),
                    Scanners {
                        ble: move |tx: mpsc::Sender<ScanEvent>, control| async move {
                            tx.send(ble_match()).await.unwrap();
                            ready.send(()).unwrap();
                            let _hold_sender = tx;
                            wait_shutdown(control).await
                        },
                        wifi: |_, _| async { Ok(()) },
                    },
                    |_, _, _| std::future::pending(),
                    async move {
                        wait.await.unwrap();
                        if signal_fails {
                            Err(io::ErrorKind::Interrupted.into())
                        } else {
                            Ok(())
                        }
                    },
                )
                .await;
                assert_eq!(result.is_err(), signal_fails);
                if let Err(error) = result {
                    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
                }
                assert_eq!(data_output(&output).lines().count(), 1);
            }
        })
        .await;
    }

    #[tokio::test]
    async fn broken_event_output_stops_session_and_drops_scanners() {
        crate::test_support::manual_time(async {
            let (tx, mut dropped) = tokio::sync::mpsc::unbounded_channel();
            struct OnDrop(tokio::sync::mpsc::UnboundedSender<()>);
            impl Drop for OnDrop {
                fn drop(&mut self) {
                    let _ = self.0.send(());
                }
            }
            let result = run_session(
                SessionPolicy::native(),
                FilterConfig::new(),
                WigleWriter::new(Vec::new()).unwrap(),
                FailingWriter,
                Scanners {
                    ble: move |events: mpsc::Sender<ScanEvent>, control| async move {
                        let _drop = OnDrop(tx);
                        let _ = events.send(ble_match()).await;
                        let _hold_sender = events;
                        wait_shutdown(control).await
                    },
                    wifi: |_, _| async { Ok(()) },
                },
                |_, _, _| std::future::pending(),
                std::future::pending(),
            )
            .await;
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
            assert_eq!(dropped.recv().await, Some(()));
        })
        .await;
    }

    #[test]
    fn output_preparation_writes_header_and_protects_existing_session() {
        let default = default_output_path();
        let name = default.to_str().unwrap();
        assert!(name.starts_with("airhound-") && name.ends_with(".csv"));
        assert!(chrono::NaiveDateTime::parse_from_str(&name[9..24], "%Y%m%d-%H%M%S").is_ok());
        let directory = crate::test_directory::create("airhound-prepared").unwrap();
        let path = directory.join("output.csv");
        let mut args = Args::try_parse_from([
            "hostd",
            "--output",
            path.to_str().unwrap(),
            "--rssi",
            "-70",
            "--no-wifi",
        ])
        .unwrap();
        let config = args.filter_config();
        assert_eq!(config.min_rssi, -70);
        assert!(config.ble_enabled && !config.wifi_enabled);
        prepare_output(&args).unwrap().flush().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"WigleWifi-1.6"));
        assert!(prepare_output(&args).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        args.overwrite = true;
        prepare_output(&args).unwrap().flush().unwrap();
        std::fs::remove_file(&path).unwrap();
        args.output = Some(path.join("missing/observations.csv"));
        assert!(prepare_output(&args).is_err());
        std::fs::remove_dir_all(directory).unwrap();
    }
    #[tokio::test]
    async fn remote_id_pipeline_filters_invalid_weak_and_disabled_events() {
        crate::test_support::manual_time(async {
            use airhound::scanner::{OdidEvent, OdidSource};
            // ASTM operator-ID message, preceded by transport counter.
            let mut raw = vec![0, 0x52, 0];
            raw.extend_from_slice(b"GBR-OP-123ABCD");
            raw.resize(26, 0);
            let valid = OdidEvent {
                source: OdidSource::WiFiNan,
                mac: [0x78; 6],
                rssi: -50,
                raw_data: heapless::Vec::from_slice(&raw).unwrap(),
            };
            for enabled in [true, false] {
                let output = RecordingWriter::default();
                let (tx, rx) = mpsc::channel(4);
                tx.send(ScanEvent::Odid(valid.clone())).await.unwrap();
                let mut weak = valid.clone();
                weak.rssi = -120;
                tx.send(ScanEvent::Odid(weak)).await.unwrap();
                let mut invalid = valid.clone();
                invalid.raw_data.clear();
                tx.send(ScanEvent::Odid(invalid)).await.unwrap();
                drop(tx);
                filter_task(
                    rx,
                    Arc::new(Mutex::new(FilterConfig {
                        wifi_enabled: enabled,
                        ..FilterConfig::new()
                    })),
                    Arc::new(MacIndex::from_defaults()),
                    Instant::now(),
                    WigleWriter::new(Vec::new()).unwrap(),
                    output.clone(),
                    ScanControl::new(true),
                )
                .await
                .unwrap();
                let text = data_output(&output);
                assert_eq!(text.lines().count(), usize::from(enabled), "{text}");
                if enabled {
                    assert!(text.contains("GBR-OP-123ABCD"));
                    assert!(text.contains("wifi_nan"));
                }
            }
            let mut frame = airhound::odid::parse_odid_service_info(&raw).unwrap();
            frame.basic_id = Some(airhound::odid::BasicId {
                ua_type: airhound::odid::UaType::HelicopterOrMultirotor,
                id_type: airhound::odid::IdType::SerialNumber,
                uas_id: "DRONE-123".try_into().unwrap(),
            });
            frame.location = Some(airhound::odid::Location {
                status: airhound::odid::Status::Airborne,
                direction: 90.,
                speed_horizontal: 12.,
                speed_vertical: 0.,
                latitude: 40.,
                longitude: -105.,
                altitude_baro: 1600.,
                altitude_geo: 1610.,
                height_type: airhound::odid::HeightRef::OverTakeoff,
                height: 10.,
                horiz_accuracy: 1,
                vert_accuracy: 1,
                baro_accuracy: 1,
                speed_accuracy: 1,
                ts_accuracy: 1,
                timestamp: Some(10.),
            });
            let mut output = Vec::new();
            emit_odid(&frame, &valid, Instant::now(), &mut output).unwrap();
            let text = String::from_utf8(output).unwrap();
            for field in [
                "DRONE-123",
                "GBR-OP-123ABCD",
                "\"lat\":40",
                "\"lon\":-105",
                "\"alt\":1610",
                "\"speed\":12",
            ] {
                assert!(text.contains(field), "missing {field}: {text}");
            }
            assert_eq!(
                emit_odid(&frame, &valid, Instant::now(), &mut FailingWriter)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::BrokenPipe
            );
        })
        .await;
    }
    #[tokio::test]
    async fn input_worker_handles_eof_and_failed_streams() {
        crate::test_support::manual_time(async {
            let config = Arc::new(Mutex::new(FilterConfig::new()));
            let scanning = ScanControl::new(true);
            let output = RecordingWriter::default();
            input_command_loop(
                io::Cursor::new(b"{\"cmd\":\"stop\"}\n{\"cmd\":\"status\"}"),
                output.clone(),
                config.clone(),
                Instant::now(),
                &scanning,
            )
            .await;
            assert!(!scanning.load(Ordering::Relaxed));
            assert_eq!(data_output(&output).lines().count(), 3);
            struct BrokenInput;
            impl io::Read for BrokenInput {
                fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                    Err(io::ErrorKind::ConnectionReset.into())
                }
            }
            input_command_loop(
                io::BufReader::new(BrokenInput),
                Vec::new(),
                config.clone(),
                Instant::now(),
                &scanning,
            )
            .await;
            input_command_loop(
                io::Cursor::new(b"{\"cmd\":\"status\"}\n"),
                FailingWriter,
                config,
                Instant::now(),
                &scanning,
            )
            .await;
            let (tx, rx) = mpsc::channel(1);
            drop(rx);
            tokio::task::spawn_blocking(move || {
                read_commands(io::Cursor::new(b"{\"cmd\":\"start\"}\n"), tx)
            })
            .await
            .unwrap()
            .unwrap();
        })
        .await;
    }

    #[test]
    fn oversized_message_fails_without_writing_partial_json() {
        static BOARD: [u8; protocol::MAX_MSG_LEN] = [b'x'; protocol::MAX_MSG_LEN];
        let board = std::str::from_utf8(&BOARD).unwrap();
        let message = DeviceMessage::Status {
            scanning: true,
            uptime: 0,
            heap_free: 0,
            ble_clients: 0,
            ble: None,
            board,
            version: "test",
        };
        let mut output = Vec::new();
        assert!(write_message(&mut output, &message).is_err());
        assert!(output.is_empty());
        let ScanEvent::Ble(mut event) = ble_match() else {
            unreachable!()
        };
        event.service_uuids_16.clear();
        handle_ble_event(
            &event,
            &FilterConfig::new(),
            &MacIndex::from_defaults(),
            Instant::now(),
            &mut output,
        )
        .unwrap();
        assert!(!output.is_empty());
        assert!(!String::from_utf8(output).unwrap().contains("0x180A"));
    }
    #[tokio::test]
    async fn remote_id_flows_from_backend_properties_without_mac_or_signature_gate() {
        crate::test_support::manual_time(async {
            let rid_uuid = uuid::Uuid::parse_str("0000fffa-0000-1000-8000-00805f9b34fb").unwrap();
            let custom_uuid =
                uuid::Uuid::parse_str("1234fffa-1122-3344-5566-778899aabbcc").unwrap();
            let basic = |counter: u8| {
                let mut payload = vec![0; 27];
                payload[..4].copy_from_slice(&[0x0d, counter, 0x02, 0x12]);
                payload[4..8].copy_from_slice(b"TEST");
                payload
            };
            let hex = include_str!("../tests/fixtures/remote-id-service-data.hex").trim();
            let long: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            let mut wrong_app = basic(1);
            wrong_app[0] = 0;
            let mut oversized = basic(1);
            oversized.resize(ble_payload::MAX_RECORD_BYTES + 1, 0);
            for enabled in [true, false] {
                let cases = [
                    ("legacy1", rid_uuid, basic(1), Some(-45)),
                    ("legacy2", rid_uuid, basic(2), Some(-45)),
                    ("long", rid_uuid, long.clone(), Some(-45)),
                    ("wrong_uuid", custom_uuid, basic(1), Some(-45)),
                    ("wrong_app", rid_uuid, wrong_app.clone(), Some(-45)),
                    ("short", rid_uuid, vec![0x0d, 1, 0], Some(-45)),
                    ("truncated", rid_uuid, oversized.clone(), Some(-45)),
                    ("unknown_rssi", rid_uuid, basic(3), None),
                    ("weak", rid_uuid, basic(4), Some(-100)),
                ];
                let (tx, rx) = mpsc::channel(cases.len());
                for (id, uuid, payload, rssi) in cases {
                    let mut props = btleplug::api::PeripheralProperties {
                        rssi,
                        ..Default::default()
                    };
                    props.service_data.insert(uuid, payload);
                    let mut event = ble::observation(id, &props, None);
                    if let ScanEvent::BleSnapshot { snapshot, .. } = &mut event {
                        snapshot.receiver_id = Some("test-receiver".into());
                    }
                    tx.send(event).await.unwrap();
                }
                drop(tx);
                let csv = RecordingWriter::default();
                let output = RecordingWriter::default();
                let mut config = FilterConfig::new();
                config.ble_enabled = enabled;
                filter_task(
                    rx,
                    Arc::new(Mutex::new(config)),
                    Arc::new(MacIndex::from_defaults()),
                    Instant::now(),
                    WigleWriter::new(csv.clone()).unwrap(),
                    output.clone(),
                    ScanControl::new(true),
                )
                .await
                .unwrap();
                let messages: Vec<serde_json::Value> = data_output(&output)
                    .lines()
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect();
                let decoded: Vec<_> = messages
                    .iter()
                    .filter(|m| m["type"] == "ble_remote_id")
                    .collect();
                assert_eq!(decoded.len(), if enabled { 4 } else { 0 });
                if enabled {
                    assert_eq!(decoded[0]["message_counter"], 1);
                    assert_eq!(decoded[1]["message_counter"], 2);
                    assert_eq!(decoded[2]["uas_id"], "SSEVTFG93700070");
                    assert_eq!(decoded[3]["peripheral_id"], "unknown_rssi");
                    assert!(decoded[3].get("rssi").is_none());
                    let ordinary = messages
                        .iter()
                        .find(|m| {
                            m["type"] == "ble_observation" && m["peripheral_id"] == "unknown_rssi"
                        })
                        .unwrap();
                    assert!(ordinary["match"].as_array().unwrap().is_empty());
                    for value in decoded {
                        assert!(value.get("address").is_none());
                        assert!(value.get("mac").is_none());
                        assert_eq!(value["receiver_id"], "test-receiver");
                        assert_eq!(value["packet_completeness"], "unknown");
                    }
                }
                assert_eq!(
                    recorded(&csv).lines().count(),
                    2,
                    "UUID identity must not fabricate CSV addresses"
                );
            }
        })
        .await;
    }

    #[tokio::test]
    async fn backend_payloads_survive_conversion_filtering_and_output() {
        crate::test_support::manual_time(async {
            let mut props = btleplug::api::PeripheralProperties {
                rssi: Some(-45),
                ..Default::default()
            };
            let custom = uuid::Uuid::parse_str("1234fffa-1122-3344-5566-778899aabbcc").unwrap();
            props.services = vec![custom];
            props.manufacturer_data.insert(0, vec![]);
            let mut find_my = vec![0; 27];
            find_my[..2].copy_from_slice(&[0x12, 0x19]);
            props.manufacturer_data.insert(0x4c, find_my);
            props.service_data.insert(custom, vec![0x12, 0x19]);
            let (tx, rx) = mpsc::channel(2);
            tx.send(ble::observation("known-platform-id", &props, None))
                .await
                .unwrap();
            props.manufacturer_data.remove(&0x4c);
            // Identical bytes in the wrong service/company context must not match.
            props.manufacturer_data.insert(1, vec![0x12, 0x19, 0xaa]);
            tx.send(ble::observation("negative-platform-id", &props, None))
                .await
                .unwrap();
            drop(tx);
            let csv = RecordingWriter::default();
            let output = RecordingWriter::default();
            filter_task(
                rx,
                Arc::new(Mutex::new(FilterConfig::new())),
                Arc::new(MacIndex::from_defaults()),
                Instant::now(),
                WigleWriter::new(csv.clone()).unwrap(),
                output.clone(),
                ScanControl::new(true),
            )
            .await
            .unwrap();
            let messages: Vec<serde_json::Value> = data_output(&output)
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert_eq!(messages.len(), 2);
            assert_eq!(messages[0]["peripheral_id"], "known-platform-id");
            assert!(messages[0]["address"].is_null());
            assert_eq!(
                messages[0]["advertisement"]["advertised_services"][0],
                custom.to_string()
            );
            assert_eq!(
                messages[0]["advertisement"]["manufacturer_data"][0]["company_id"],
                0
            );
            assert_eq!(
                messages[0]["advertisement"]["service_data"][0]["payload"],
                serde_json::json!([0x12, 0x19])
            );
            assert_eq!(messages[0]["advertisement"]["freshness"], "possibly_cached");
            assert!(messages[0]["match"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["type"] == "ble_ad_bytes"));
            assert!(messages[1]["match"].as_array().unwrap().is_empty());
            assert_eq!(recorded(&csv).lines().count(), 2);
        })
        .await;
    }

    #[tokio::test]
    async fn peripheral_ids_are_preserved_without_fake_mac_exports() {
        crate::test_support::manual_time(async {
            let (tx, rx) = mpsc::channel(3);
            let ScanEvent::Ble(mut event) = ble_match() else {
                unreachable!()
            };
            event.mac = [0; 6];
            for id in [
                "11111111-1111-1111-1111-111111111111",
                "22222222-2222-2222-2222-222222222222",
            ] {
                tx.send(ScanEvent::BlePeripheral {
                    event: event.clone(),
                    id: id.into(),
                    address: None,
                })
                .await
                .unwrap();
                event.name.clear();
                event.service_uuids_16.clear();
            }
            tx.send(ScanEvent::BlePeripheral {
                event,
                id: "33333333-3333-3333-3333-333333333333".into(),
                address: Some([0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc]),
            })
            .await
            .unwrap();
            drop(tx);
            let csv = RecordingWriter::default();
            let output = RecordingWriter::default();
            filter_task(
                rx,
                Arc::new(Mutex::new(FilterConfig::new())),
                Arc::new(MacIndex::from_defaults()),
                Instant::now(),
                WigleWriter::new(csv.clone()).unwrap(),
                output.clone(),
                ScanControl::new(true),
            )
            .await
            .unwrap();
            assert_eq!(
                recorded(&csv).lines().count(),
                3,
                "UUID-only observations must not become WiGLE MAC rows"
            );
            let messages: Vec<serde_json::Value> = data_output(&output)
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(messages.len(), 3);
            assert_eq!(messages[2]["address"], "12:34:56:78:9A:BC");
            assert_eq!(messages[2]["address_type"], "unknown");
            assert!(!recorded(&csv).contains("00:00:00:00:00:00"));
            assert!(recorded(&csv).contains("12:34:56:78:9A:BC"));
            assert_ne!(messages[0]["peripheral_id"], messages[1]["peripheral_id"]);
            assert!(messages
                .iter()
                .all(|m| m["type"] == "ble_observation" && m.get("mac").is_none()));
            assert!(!messages[0]["match"].as_array().unwrap().is_empty());
            assert!(messages[1]["match"].as_array().unwrap().is_empty());
        })
        .await;
    }

    #[tokio::test]
    async fn shutdown_allows_cooperative_scanner_cleanup() {
        crate::test_support::manual_time(async {
            let (started, ready) = tokio::sync::oneshot::channel();
            let (cleaned, cleanup) = tokio::sync::oneshot::channel();
            run_session(
                SessionPolicy::native(),
                FilterConfig::new(),
                WigleWriter::new(Vec::new()).unwrap(),
                Vec::new(),
                Scanners {
                    ble: move |_tx, control: ScanControl| async move {
                        let mut state = control.subscribe();
                        started.send(()).unwrap();
                        state.changed().await.unwrap();
                        assert!(state.borrow().shutdown);
                        cleaned.send(()).unwrap();
                        Ok(())
                    },
                    wifi: |_, _| async { Ok(()) },
                },
                |_, _, _| std::future::pending(),
                async {
                    ready.await.unwrap();
                    Ok(())
                },
            )
            .await
            .unwrap();
            cleanup.await.unwrap();
        })
        .await;
    }
    #[tokio::test]
    async fn capture_summary_tracks_processed_source_without_changing_records() {
        crate::test_support::manual_time(async {
            let root = ScanControl::new(true);
            let child = root.fork_receiver("fixture".into(), serde_json::json!({}));
            let (tx, rx) = mpsc::channel(32);
            let producer = tokio::spawn(async move {
                for sequence in 0..600 {
                    tx.send(ScanEvent::Sourced {
                        identity: session_runtime::EventSource::fixture("fixture", sequence),
                        control: child.clone(),
                        event: Box::new(ScanEvent::BleSourceStatus(serde_json::json!({
                            "type":"ble_source_status", "state":"running", "packets":sequence,
                            "host_dropped_packets":0, "generation":0, "reconnect_attempts":0,
                        }))),
                    })
                    .await
                    .unwrap();
                }
                // External serial/replay payloads cannot impersonate trusted source metrics.
                let spoof = serde_json::json!({"type":"ble_source_status","packets":9999});
                for event in [
                    ScanEvent::FirmwareStatus(spoof.clone()),
                    ScanEvent::WifiReplayStatus(spoof),
                ] {
                    tx.send(ScanEvent::Sourced {
                        identity: session_runtime::EventSource::fixture("fixture", 600),
                        control: child.clone(),
                        event: Box::new(event),
                    })
                    .await
                    .unwrap();
                }
            });
            let output = RecordingWriter::default();
            filter_task(
                rx,
                Arc::new(Mutex::new(FilterConfig::new())),
                Arc::new(MacIndex::from_defaults()),
                tokio::time::Instant::now().into_std(),
                WigleWriter::new(io::sink()).unwrap(),
                output.clone(),
                root.clone(),
            )
            .await
            .unwrap();
            producer.await.unwrap();
            assert_eq!(root.receiver_summaries()["fixture"]["packets"], 599);
            let bytes = output.bytes.lock().unwrap().clone();
            let records: Vec<serde_json::Value> = String::from_utf8(bytes)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(
                records
                    .iter()
                    .filter(|v| v["type"] == "ble_source_status")
                    .count(),
                602
            );
            assert_eq!(
                records
                    .iter()
                    .filter(|v| v["type"] == "scanner_health")
                    .count(),
                1
            );
            assert!(records
                .iter()
                .all(|v| v.get("receiver_summaries").is_none()));
        })
        .await;
    }

    #[tokio::test]
    async fn external_signal_estimates_preserve_provenance_and_never_enter_csv() {
        crate::test_support::manual_time(async {
        let record = serde_json::json!({"schema_version":1,"type":"beacon","source":"mt7610u-lab","session_id":"synthetic","sequence":0,"bssid":"02:00:00:00:00:01","ssid_bytes":b"Flock-123456".to_vec(),"advertised_channel":6,"receive_channel":1,"elapsed_ms":22,"observed_at_unix_ms":1700000000022u64,"dwell_elapsed_ms":22,"channel_epoch":0,"rssi_dbm":null,"estimated_rssi_dbm":-121,"rssi_validated":false,"rssi_estimate_basis":"mt76_eeprom_formula","raw_rssi":[146,0,0,0],"full_calibration":false});
        let event = external_wifi::SessionValidator::default()
            .accept(&serde_json::to_vec(&record).unwrap())
            .unwrap();
        let csv = RecordingWriter::default();
        let output = RecordingWriter::default();
        let (tx, rx) = mpsc::channel(2);
        tx.send(ScanEvent::ExternalWiFi {
            event: event.clone(),
            generation: 0,
        })
        .await
        .unwrap();
        tx.send(ScanEvent::ExternalWiFi {
            event,
            generation: 2,
        })
        .await
        .unwrap();
        drop(tx);
        let control = ScanControl::new(true);
        control.store(false, Ordering::Relaxed);
        control.store(true, Ordering::Relaxed);
        filter_task(
            rx,
            Arc::new(Mutex::new(FilterConfig {
                alert_policy: airhound::evidence::AlertPolicy::AllMatches,
                ..FilterConfig::new()
            })),
            Arc::new(MacIndex::from_defaults()),
            Instant::now(),
            WigleWriter::new(csv.clone()).unwrap(),
            output.clone(),
            control,
        )
        .await
        .unwrap();
        let value: serde_json::Value = serde_json::from_str(&data_output(&output)).unwrap();
        assert_eq!(value["type"], "external_wifi_observation");
        assert_eq!(value["detection"]["policy"], "silent");
        assert_eq!(value["detection"]["alert"], "suppressed");
        assert!(value["rssi_dbm"].is_null());
        assert_eq!(value["estimated_rssi_dbm"], -121);
        assert_eq!(value["signal_strength_dbm"], -121);
        assert_eq!(value["signal_strength_validation"], "unvalidated");
        assert_eq!(value["signal_strength_calibration"], "not_fully_calibrated");
        assert_eq!(value["signal_strength_basis"], "mt76_eeprom_formula");

        assert_eq!(value["rssi_validated"], false);
        assert_eq!(value["observed_at_unix_ms"], 1700000000022u64);
        assert_eq!(value["filter_policy"], "identity_only_unvalidated");
        assert!(!value["match"].as_array().unwrap().is_empty());
        assert!(!recorded(&csv).contains("02:00:00:00:00:01"));
        assert!(!recorded(&csv).contains("Flock-123456"));
        }).await;
    }

    #[tokio::test]
    async fn external_backend_failure_is_fatal_and_reports_shutdown_failure() {
        crate::test_support::manual_time(async {
            let result = run_session(
                SessionPolicy::external(),
                FilterConfig::new(),
                WigleWriter::new(Vec::new()).unwrap(),
                Vec::new(),
                Scanners {
                    ble: |_, _| async { Ok(()) },
                    wifi: |_, _| async { Err(io::Error::other("companion cleanup unverified")) },
                },
                |_, _, _| std::future::pending(),
                std::future::pending(),
            )
            .await;
            assert!(result
                .unwrap_err()
                .to_string()
                .contains("companion cleanup unverified"));
        })
        .await;
    }
    #[test]
    fn packet_source_cli_constraints() {
        assert!(
            Args::try_parse_from(["airhound", "--ble-pcap", "capture.pcap", "--no-wifi"]).is_ok()
        );
        for flags in [
            vec!["--ble-pcap", "x", "--no-ble"],
            vec!["--sniffle-port", "x"],
            vec![
                "--sniffle-port",
                "x",
                "--sniffle-helper",
                "helper",
                "--ble-adapter",
                "hci0",
            ],
            vec!["--sniffle-helper", "helper"],
            vec!["--sniffle-channel", "40"],
        ] {
            let mut args = vec!["airhound"];
            args.extend(flags);
            assert!(Args::try_parse_from(args).is_err());
        }
    }
    #[tokio::test]
    async fn raw_packet_pipeline_attaches_rule_local_evidence_and_preserves_capture_context() {
        crate::test_support::manual_time(async {
            let (tx, rx) = mpsc::channel(8);
            let ad = [6, 9, b'F', b'l', b'o', b'c', b'k', 3, 0xff, 0xc8, 0x09];
            let mut packet = ble_packet::tests::packet(&ad);
            packet.replay = true;
            packet.source_id = "fixture".into();
            packet.generation = 2;
            packet.sequence = 7;
            tx.send(ScanEvent::BlePacket(Box::new(packet.clone())))
                .await
                .unwrap();
            let mut incomplete = packet.clone();
            incomplete.packet_completeness = "extended_chain_incomplete";
            tx.send(ScanEvent::BlePacket(Box::new(incomplete)))
                .await
                .unwrap();
            let mut unknown = packet.clone();
            unknown.rssi = None;
            tx.send(ScanEvent::BlePacket(Box::new(unknown)))
                .await
                .unwrap();
            drop(tx);
            let csv = RecordingWriter::default();
            let output = RecordingWriter::default();
            filter_task(
                rx,
                Arc::new(Mutex::new(FilterConfig::new())),
                Arc::new(MacIndex::from_defaults()),
                Instant::now(),
                WigleWriter::new(csv.clone()).unwrap(),
                output.clone(),
                ScanControl::new(true),
            )
            .await
            .unwrap();
            let messages: Vec<serde_json::Value> = data_output(&output)
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert_eq!(messages.len(), 3);
            let m = &messages[0];
            assert_eq!(m["type"], "ble_packet_observation");
            assert_eq!(m["source_id"], "fixture");
            assert_eq!(m["rf_channel_aliased"], false);
            assert_eq!(
                airhound_hostd::receiver_metadata::project(m).unwrap()["frequency_mhz"],
                2402
            );
            assert_eq!(m["captured_at_us"], 1_700_000_000_123_456u64);
            assert_eq!(m["generation"], 2);
            assert_eq!(m["sequence"], 7);
            assert_eq!(m["detection"]["basis"], "observed_fields");
            assert!(!m["detection"]["rules"].as_array().unwrap().is_empty());
            assert!(messages[1]["detection"].is_null());
            assert!(messages[2]["detection"].is_null());
            let rows = recorded(&csv);
            assert_eq!(rows.lines().count(), 3);
            assert!(rows.contains("2023-11-14 22:13:20"));
        })
        .await;
    }
    #[tokio::test]
    async fn explicit_ble_source_failure_is_fatal() {
        crate::test_support::manual_time(async {
            let result = run_session(
                SessionPolicy::native().with_fatal_ble(true),
                FilterConfig::new(),
                WigleWriter::new(Vec::new()).unwrap(),
                Vec::new(),
                Scanners {
                    ble: |_tx, _control| async { Err(io::Error::other("fixture source failure")) },
                    wifi: |_tx, control| async { wait_shutdown(control).await },
                },
                |_, _, _| async {},
                std::future::pending(),
            )
            .await;
            assert!(result
                .unwrap_err()
                .to_string()
                .contains("fixture source failure"));
        })
        .await;
    }
    #[tokio::test]
    async fn queued_replay_survives_pause_and_live_queue_drains_on_shutdown() {
        crate::test_support::manual_time(async {
            for replay in [false, true] {
                let control = ScanControl::new(true);
                let mut packet = ble_packet::tests::packet(&[]);
                packet.replay = replay;
                let (tx, rx) = mpsc::channel(2);
                tx.send(ScanEvent::BlePacket(Box::new(packet)))
                    .await
                    .unwrap();
                drop(tx);
                if replay {
                    control.store(false, Ordering::Relaxed);
                } else {
                    control.shutdown();
                }
                let output = RecordingWriter::default();
                let consume = filter_task(
                    rx,
                    Arc::new(Mutex::new(FilterConfig::new())),
                    Arc::new(MacIndex::from_defaults()),
                    Instant::now(),
                    WigleWriter::new(Vec::new()).unwrap(),
                    output.clone(),
                    control.clone(),
                );
                tokio::pin!(consume);
                if replay {
                    pending_once(consume.as_mut()).await;
                    assert!(!data_output(&output).contains("ble_packet_observation"));
                    control.store(true, Ordering::Relaxed);
                }
                consume.await.unwrap();
                assert!(data_output(&output).contains("ble_packet_observation"));
            }
        })
        .await;
    }
}
