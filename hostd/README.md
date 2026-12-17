# AirHound desktop scanner

[Project home](../README.md) · [Documentation index](../docs/README.md) · [Command protocol](../docs/protocol.md)

`airhound-hostd` runs as a command-line scanner or a local recording service.
The [native macOS app](../apps/macos/README.md) controls the service.
Both the app and CLI can [export saved recordings to WiGLE CSV](../docs/wigle-saved-export.md).

Preview downloads include macOS Apple Silicon and Linux x86-64 archives. Check
the [release asset inventory](../docs/release-status.md) for OS/runtime requirements,
checksum verification, signing limitations, and separate receiver/source packages.
After extraction, use the command for your archive.

| Archive | How to start |
| --- | --- |
| macOS with both apps | Open `AirHound.app` for the GUI or run `./AirHoundCLI.app/Contents/MacOS/airhound-hostd --help` in Terminal |
| macOS 0.2.0 | CLI only. Run `./AirHound.app/Contents/MacOS/airhound-hostd --help` |
| Linux | Run `./bin/airhound-hostd --help` |

The 0.2.0 release predates saved-recording export. The source build below uses
the standalone CLI bundle name `hostd/AirHound.app`.

## Embedded AirHound receivers

Use an explicit [`airhound_serial` receiver](../docs/airhound-serial-source.md) to
record WiFi/BLE observations from existing M5 firmware alongside other sources.
Firmware version and board identity come from received status, not USB descriptors.
Pause retains the serial port and pauses host ingestion; it does not stop the
board's autonomous radios.

## Build and run

Run the recipes below from the repository root with stable Rust and `just` installed.
The recipes enter `hostd/`, which selects its own stable toolchain:

```sh
just build-hostd             # macOS or Linux
just bundle-hostd            # macOS only
hostd/AirHound.app/Contents/MacOS/airhound-hostd --output observations.csv
```

On macOS, allow Bluetooth and Location Services. If permission attribution fails
when launching from a terminal, launch the actual app through Launch Services:

```sh
open -n hostd/AirHound.app --stdout /tmp/airhound-events.ndjson \
  --stderr /tmp/airhound.log --args --output /tmp/airhound-observations.csv
```

The bundle contains a copied executable, not a symlink. Rebuild it after changing
code. Check System Settings → Privacy & Security → Location Services if WiFi
addresses are redacted. Location fields are empty when no valid recent fix exists.

Linux needs BlueZ, D-Bus development headers and libpcap headers (Ubuntu:
`libdbus-1-dev libpcap-dev pkg-config`). WiFi is opt-in with `--wifi-interface wlan0mon` on an
externally configured monitor-mode interface with capture permission. Linux
location is available through the optional gpsd provider. The default Linux configuration scans BLE only.

## Discover attached devices

Run `airhound-hostd devices list` for a passive hardware inventory, or add
`--json` for structured output. Discovery groups OS-visible endpoints and identifies
candidate backends without opening serial ports or starting scans. A candidate
is not proof of compatible firmware, permissions or working reception. See the
[discovery guide](../docs/device-discovery.md) for identities, requirements and
how to turn an inventory entry into an explicit receiver configuration.

## Multiple receivers

Use `--session-config session.json` to run several explicitly selected native,
Sniffle, Linux monitor, external MT7610U, or replay sources together. Each has its
own health and bounded ingress queue; NDJSON records retain source identity.
The [multi-receiver guide](../docs/multi-receiver-sessions.md) includes configuration
examples, channel-assignment behavior, lifecycle and loss limits. This mode is
source-build functionality and is not in the published 0.2.0 preview archives.

## Signature alert policy

Choose `--alert-policy rules_and_watchlist` (default), `watchlist_only`,
`all_matches`, or `silent` before starting a desktop session. This controls
signature alert decisions in detection metadata; it never changes evidence,
matching, or observation retention. It does not enable OS notifications or mute
an attached device's buzzer. Remote ID sightings are a separate path.

Session files may instead contain top-level `"alert_policy":"silent"`.
Supplying both an explicit CLI policy and a session-file policy is an error,
even if they agree. Unknown policy values fail before radio startup. The selected
policy appears in `scanner_health` and multi-receiver `session_started`; each
observation's `detection.policy` and `detection.alert` describe its effective
signature decision. External MT7610U observations and Marauder imports retain
their forced `silent` policy because their matching is identity-only/unvalidated.

This is session-start configuration, not a live policy command. Restart with a
new selection to change it; nothing persists unless saved in a session file.
Firmware configuration and its conservative defaults are unchanged. See the
[multi-receiver guide](../docs/multi-receiver-sessions.md#signature-alert-policy).

## Receiving detector-device data

An explicit session source `{"kind":"airhound_serial","port":"/dev/cu.example","baud":460800}`
receives AirHound firmware observations and actual producer status through USB
serial. The tested M5 no_std firmware uses 460800 baud; other firmware may use
115200. Omitting `ble_scan` keeps the connection listen-only. Compatible M5
firmware supports [automatic, fixed, rotating and coordinated BLE plans](../docs/airhound-serial-source.md#optional-m5-ble-scan-plan).
Opening some USB UART bridges resets the board. Passive discovery never
opens these ports; select the firmware source explicitly. Pause suspends host
ingestion while the device continues autonomous scanning. BLE GATT host reception
is still separate follow-up work. See the [firmware streaming contract](../docs/firmware-streaming.md).

## Saved Marauder / AWOK Wi-Fi captures

The explicit `marauder_capture` session source sends saved v1.21.0-profile DLT105
PCAP or binary serial captures through shared identity matching, durable recording
and observation queries. Choose `format: "pcap"` or `format: "serial"`; this source
never opens a UART or starts a device scan. Boot-relative timestamps remain boot
relative, and missing receive RSSI/channel/GPS remain unknown.

The standalone `airhound-marauder-import` tool remains available for its original
NDJSON export. Real capture-file acceptance and live USB ingestion are still
pending. See [usage, framing and limits](../docs/marauder-import.md).

## CatSniffer / Sniffle packet source

Use `--sniffle-port` with the separate `scripts/sniffle-source.py` helper for live
passive BLE capture, or `--ble-pcap` to replay classic DLT256 captures. These
single-source flags replace native BLE in the session and feed typed observations and the
shared signature/evidence engine. See [setup, output and limits](../docs/sniffle-source.md).
With `--session-config`, Sniffle and native BLE can run as separate receivers.
Complete advertiser packets enter CSV; all captured packets remain in NDJSON.
Extended-chain reassembly and live Coded-PHY validation remain follow-ups.

## Offline WiFi replay

Saved WiFi radiotap captures can be replayed with `--wifi-pcap capture.pcap`
(with no live radio initialization), or combined as `wifi_pcap` session receivers.
See [offline WiFi replay](../docs/wifi-pcap-replay.md) for timestamp, location,
format limits and rejection accounting.

## External GNSS location

Saved terminal recordings can also be exported locally through the service:
`airhound-hostd client --socket PATH export-wigle --run-id ID --output NEW.csv`.
The export reports eligibility and skip counts, requires retained fresh GPS and
reported signal evidence, and never uploads. See [saved WiGLE export](../docs/wigle-saved-export.md).

Use `--gpsd 127.0.0.1:2947` to geotag WiGLE rows from an external receiver on
macOS or Linux. Optional `--gpsd-device` selects one gpsd device. Fresh valid fixes
are required; unavailable positions remain blank without CoreLocation fallback.
See [GNSS setup, validity, and wardriving limits](../docs/gnss-wardriving.md).

## Observation identity and export

[WiFi receive frequency and band](../docs/wifi-observation-contract.md) documents desktop metadata, unknown bands and new receiver preparation.

CoreBluetooth supplies a host-scoped peripheral UUID, not a public MAC API.
The standard macOS build additionally attempts address lookup through
`corebluetooth-address` and Apple's private `retrieveAddressForPeripheral:`
selector. Discovery ingestion runs independently of address enrichment. If the
bounded enrichment queue fills, observations are emitted immediately with their
UUIDs instead of waiting for an address. A single native worker uses a per-call
autorelease pool and a 25 ms response budget. Missing addresses, unsupported
selectors, errors and timeouts also retain UUID-only records. Addresses are
looked up again on subsequent observations rather than cached indefinitely.
Enrichment can change delivery order; resolving an address does not emit a
second copy of an observation.

Every such desktop BLE observation is emitted as `type: "ble_observation"`, with
`peripheral_id`, `identity_scope`, name, RSSI, service UUIDs, manufacturer ID,
match reasons and uptime. Successful lookups add `address` and `address_source`.
See [the schema](../schemas/desktop-ble.v1.schema.json) and
[example](../schemas/examples/ble-address.desktop.json).

The observed address may rotate. Its public/random type is unknown, so these
records explicitly report `address_type: "unknown"`; they are not used for MAC/OUI
matching. Name, service and manufacturer signatures still apply. The peripheral
UUID itself is not a permanent cross-machine device identity.

WiGLE CSV receives only observations with an actual address. UUID-only BLE records
remain in NDJSON; no all-zero or fabricated MAC is exported. Thus, capture stdout
as well as CSV when complete desktop BLE history is required. Existing `wifi`,
`ble`, `drone`, `status` and `command_result` protocol messages retain their schema.
Native address-bearing BLE observations on Linux retain the existing `ble` match
messages and CSV behavior.

Private API use can break on OS updates and is unsuitable for a Mac App Store
build. Exclude it with:

```sh
just bundle-hostd-public-api
# Equivalent build: cargo +stable build --manifest-path hostd/Cargo.toml --release --locked --no-default-features
```

That build keeps UUID-based BLE records and WiFi scanning. It omits the resolver
dependency; this switch alone does not establish App Store readiness.

## Structured BLE observations and receiver selection

`--list-ble-adapters` lists receiver diagnostics without scanning or creating a
CSV. On Linux, `--ble-adapter hciN` selects a listed controller and fails if it is
absent; CoreBluetooth selection is system-managed. See the
[receiver guide](../docs/ble-receivers.md) for capability evidence and limits.

Every production BLE snapshot now carries bounded full service UUIDs and
company/service-keyed payload records in the additive `advertisement` object.
Records expose capacity truncation, `possibly_cached` freshness and unknown
packet completeness. Existing numeric `service_uuids` and legacy Linux matched
`ble` messages remain compatible. When an update arrives without available
RSSI, `advertisement.rssi_available` is false; the legacy outer zero is a
placeholder, not a measured signal, and no CSV or signature hit is generated.

Available Remote ID service data is independently decoded into `ble_remote_id`,
including UUID-only peripherals and update-only records without measured RSSI.
These records omit unavailable addresses/RSSI. See the
[Remote ID guide](../docs/desktop-remote-id.md) and
[shared contract](../docs/ble-observation-contract.md). These software paths do
not enable extended or Coded-PHY reception on unsupported hardware/APIs.

## Scan cadence and lifecycle

BLE discovery is continuous, with duplicate advertisements delivered by the OS.
On macOS, WiFi scan requests are sequential with a one-second wait after each
result. CoreWLAN controls scan duration and may return repeated snapshots; CSV
rows do not prove fresh RF sweeps. Linux capture listens continuously on the
externally selected channel and drops events if its bounded queue fills.

NDJSON commands are accepted on stdin: `{"cmd":"stop"}`, `{"cmd":"start"}`,
`{"cmd":"status"}` and the configuration commands in the [protocol guide](../docs/protocol.md#command-results-and-runtime-support).
`stop` pauses processing, stops BLE discovery and prevents new WiFi scan requests.
An already-running macOS WiFi call cannot be canceled; its results are discarded
across pause/resume. Start/stop acknowledgments report the requested state, not
hardware completion. Ctrl-C requests cooperative scanner cleanup, allows up to
one second for scanner tasks, then cancels any task that has not finished and
drains/flushes queued output. Native WiFi/address workers do not hold runtime
shutdown open.

Use `--rssi`, `--no-ble`, `--no-wifi`, and `-v`/`-vv` to configure scanning and
logging. `RUST_LOG` overrides verbosity. Existing CSV files are protected unless
both `--output` and `--overwrite` are supplied. CSV flushes every five seconds and
on shutdown; repeated observations are retained. CoreWLAN and btleplug do not
expose complete radio frames. Linux monitor capture feeds raw WiFi and Remote ID
through the shared parsers. WiFi channel conversion covers 2.4/5 GHz, not 6 GHz.

## Tests and performance

Both desktop platforms enforce 81% production-line coverage. Tests cover session
lifecycle, command handling, output failures, adapter conversion and Linux offline
PCAP capture. The default macOS build and public-API-only build are tested in CI.
Live permissions, radio capture and location delivery require hardware checks.
Profiler regressions use a simulated process and clock; run them with
`python3 -B -m unittest discover -s scripts/tests -v`. CI runs the same suite.

```sh
just bench-hostd
# Alternate build:
python3 scripts/benchmark-hostd.py --no-default-features
```

The opt-in release benchmark writes `hostd/target/performance/benchmark.json`,
including commit, dirty-tree status, toolchain, OS, architecture, samples and
summary statistics. It runs three 100,000-event batches for each identity mode:
hardware MAC and platform UUID. Each batch contains 20% matching BLE and 80%
unmatched WiFi. It exercises the production bounded channel, filtering, timestamp
conversion, CSV and NDJSON output, then validates row counts and classification
outside the timer. Report schema v2 counts BLE/WiFi observations, matched
observations, legacy BLE/detection records, health records and total NDJSON records
separately. This replaces the ambiguous v1 `matches` record count; the additive
unmatched WiFi observation stream increases output volume, so timings are not
directly comparable to older reports.
Temporary observation files are removed. Writes are buffered/cached, without
`fsync`; results exclude live radio acquisition, private address lookup and GUI
work. Compare repeated runs on the same hardware; do not treat events/s as scan
frequency or a battery measurement.

The Desktop performance workflow runs on relevant PRs, weekly and manually on
Linux/macOS, publishes job summaries, uploads JSON artifacts and verifies macOS
packaging. Timing is informational: there is no performance threshold on shared
runners. Benchmark failures and incorrect output counts still fail the job.
Raw live observations and local measurement artifacts belong under the ignored
`hostd/target/performance/` directory and must not be committed or uploaded to CI.

For a bounded live macOS run after granting permissions:

```sh
just profile-hostd
# Already built: python3 scripts/profile-macos.py --seconds 45 --mode all
# In-flight shutdown check: python3 scripts/profile-macos.py --seconds 1 --mode wifi
```

The profiler launches the bundle through Launch Services, samples process CPU/RSS,
sends status/stop/start commands at 0/15/25 seconds, then requests SIGINT shutdown.
It verifies the process identity before signaling it. Early process exit, missing
or failed scheduled command acknowledgments, and forced termination fail the
profile. Short runs validate only commands scheduled within their duration; a
quiet radio alone does not cause failure. If the process exits before SIGINT,
shutdown time is reported as unavailable rather than zero. The report includes
address-lookup success counts, location availability and shutdown time. Reply timing includes up to 5 ms of file
polling latency. Raw CSV, NDJSON and diagnostic logs stay in a private local run
directory under `hostd/target/performance`; the script prints aggregate results.
Permission prompts may affect startup. CPU is sampled process CPU, not system
power consumption. Do not profile concurrently with compilation for comparisons.

## External receiver capture validation

The independent [MT7610U receiver experiment](../drivers/mt7610u/README.md)
exports [version 1 Wi-Fi observation files](../docs/external-wifi-v1.md).
Validate a completed file without opening a radio or requesting location:

```sh
cd hostd
cargo run --locked --bin airhound-capture-check -- /path/to/beacons.ndjson
```

This MIT utility validates bounded records, session/sequence consistency and
signal provenance, then prints aggregate counts without network identifiers.
It does not link the GPL driver, launch a scanner, ingest observations into the
normal hostd pipeline, run detection matching or export WiGLE CSV. The receiver's
signal estimates remain unvalidated; the live receiver integration below preserves this distinction with its own
observation type. This file-checking utility remains a separate offline path. Ordinary `cargo run` still selects
`airhound-hostd`.

## Live external receiver

Use `--external-scanner /absolute/path/to/mt7610u-lab` with
`--external-firmware /absolute/path/to/mt7610e.bin` to replace native WiFi with
the standalone receiver. `--external-channels 1,6,11,48` and
`--external-dwell-ms 500` select its channel plan. Use
`--external-usb-selector usb:1:1.2` to select the attachment reported by
`mt7610u-lab list-devices`. Without a selector the helper requires exactly one
matching adapter. [Multi-receiver sessions](../docs/multi-receiver-sessions.md)
allow independent channel plans on distinct explicitly selected ALFAs. The daemon supervises the
child directly, validates its bounded stream, and propagates stop/start and
shutdown through correlated acknowledgments and verified cleanup.

External observations retain their capture timestamp, binary SSID, nullable
RSSI and unvalidated estimate. They appear on stdout as
`external_wifi_observation` with `filter_policy: identity_only_unvalidated`,
MAC/SSID matches and explicit `wigle_exported: false`. The normal RSSI threshold
does not apply to this labeled identity-only path. Live scanning does not insert
these estimates into its CSV or the firmware protocol. Saved-recording export
can include them under the policy below. See the
[stream protocol and example](../docs/external-scanner-stream-v1.md).

New host-generated `external_wifi_observation` records also persist
`signal_strength_dbm` as the numeric estimate (or null when unavailable), with
`signal_strength_validation: "unvalidated"`,
`signal_strength_calibration: "not_fully_calibrated"`, and
`signal_strength_basis: "mt76_eeprom_formula"`. These additive fields support a
common numeric display and sort without claiming calibrated signal. The original
`estimated_rssi_dbm`, `raw_rssi`, `rssi_validated`, `full_calibration` and
`rssi_estimate_basis` remain intact. Measured-only `rssi_dbm` stays null.
Saved WiGLE export includes valid negative estimates with fresh retained GPS and
reports them separately as `exported_estimated_wifi`, a subset of `exported_wifi`.
Missing, zero, positive and -128 sentinel values remain ineligible. Export uses
the retained BSSID and SSID bytes. It prefers a valid advertised AP channel,
falling back to the receive channel only when absent, and derives Wi-Fi frequency
(including channel 14 at 2484 MHz); it does not invent an authentication mode. This does not validate or
calibrate the estimate. Historical recordings are not rewritten; their existing
estimate/provenance fields remain eligible. Older export reports lack the
additive estimate count, which clients should treat as zero.


## Linux WiFi capture

Supply an existing monitor-mode interface, with capture permission:

```sh
cargo +stable run --manifest-path hostd/Cargo.toml -- \
  --wifi-interface mon0 --no-ble --output capture.csv
```

Configure interface mode and channel externally. AirHound does not disconnect
NetworkManager, change interface mode, hop this interface's channel or transmit
WiFi packets. Without `--wifi-interface`, Linux runs BLE only.

The adapter requires radiotap channel and dBm signal fields. It supports 2.4 GHz
and 5/6 GHz frequency metadata, including overlapping channel numbers. This does
not establish radio support for those bands. Truncated packets,
failed CRCs, padded payloads and missing/unsupported metadata are discarded.
Capture and the bounded event queue are best effort under load. Parsed WiFi
observations use the shared filter and WiGLE writer; Remote ID
NAN/beacon/probe-response payloads also emit `drone` messages. Security fields
remain unknown; optional gpsd supplies valid location when configured.
Hardware/driver compatibility and RF loss still need live validation.

## Shared local control API

The shared service also provides [saved receiver setups](../docs/device-profiles.md)
through `client --socket PATH profiles list|save|load|delete`. Profiles retain
complete plans and helper paths; loading rechecks resources without starting capture.

The source-built `serve --socket PATH` and `client --socket PATH` commands expose
passive device inventory, status and session validation through a shared Rust
client. By default they do not start scans. See the [control API guide](../docs/shared-backend-api.md)
for private socket setup, framing, bounds and planned multi-client capture control.

## Durable recording

Add `--database PATH` to a `--session-config` or `--wifi-pcap` run to retain its
complete structured output in SQLite alongside the usual JSON and CSV output:

```sh
airhound-hostd --session-config session.json --database captures.sqlite --output observations.csv
airhound-hostd serve --socket "$PWD/private/control.sock" --database "$PWD/captures.sqlite"
airhound-hostd client --socket "$PWD/private/control.sock" recordings --limit 20
airhound-hostd client --socket "$PWD/private/control.sock" records --run-id RUN_ID --limit 100
```

The service exposes read-only history from its configured database. Use the
returned `next_before` with `recordings --before` and `next_after` with
`records --after` to continue while `has_more` is true. It does not recover or
change a running recording.

Launch the service with `--capture --database PATH` to enable explicit capture
requests through the same client. The service owns one active run at a time;
disconnecting a client leaves it running. Capture records go to SQLite, with
history accessible through the commands above; this service path does not also
create a CSV file or print the live observation stream.

```sh
airhound-hostd serve --capture --socket "$PWD/private/control.sock" --database "$PWD/captures.sqlite"
airhound-hostd client --socket "$PWD/private/control.sock" start --request-id my-first-run --session-config session.json
airhound-hostd client --socket "$PWD/private/control.sock" capture-status
airhound-hostd client --socket "$PWD/private/control.sock" pause --run-id RUN_ID
airhound-hostd client --socket "$PWD/private/control.sock" resume --run-id RUN_ID
airhound-hostd client --socket "$PWD/private/control.sock" finish --run-id RUN_ID
```

Finish stops receivers and drains their accepted output before its recording
commit barrier. Inspect the returned `state`: a failed run is reported explicitly.
Reuse the same `--request-id` and configuration when retrying a start whose reply
was lost. The durable receipt returns the original run, even after a service
restart; a different configuration with the same ID is rejected. Use a new ID
for a new run. Capture-enabled service startup recovers interrupted recordings
without restarting their receivers. History-only service startup never recovers.
Service-owned replay, cross-connection finish and restart retries are tested;
live service pause/resume and hardware cleanup still need acceptance checks.

One writer owns a database at a time. Records include original source tags,
capture timestamps, replay markers and detection evidence; missing identities
remain missing. Session-level status records use a separate logical source.
The writer accepts bursts up to 4,096 queue entries or 16 MiB of encoded
record payloads, whichever fills first. Pause and resume barriers share the
same FIFO. The SQLite worker can hold one additional batch of up to 128
records (128 KiB per payload). The byte limits exclude metadata and allocator
overhead. At 400 records per second, the entry limit provides about ten
seconds of buffering when payloads average at most 4 KiB. Sustained overload
still fails the capture explicitly. Only committed records are durable.
A successful capture exit waits for accepted records to commit before
marking the run finished. Failed capture preserves committed records with a
failed state. If full storage also prevents the terminal transaction, the
capture service keeps that run failed in its API, exposes `storage_recovery`
with its pending/error state, and retries the exact run's failure transaction
while idle. New recordings are refused until pending recovery commits. Status
and history requests remain read-only; recovery is background maintenance under
the exclusive writer lock. Free disk space when the service reports storage
full. Already committed records remain available; uncommitted observations are
not claimed as saved. A service restart cannot recover an in-memory failure
reason, so it marks remaining unclosed runs interrupted, never finished.
A recovered end timestamp records reconciliation, not a precise receiver-stop
instant; do not infer an exact capture duration from it.
Startup's metadata commit is a write-readiness check, not a promise of enough
space for the entire capture. No synthetic reserve or automatic deletion is used.
Stdin `stop`/`start` commands retain their replies and commit pause/resume
transitions before acknowledgement. Those transitions describe requested scan
state; per-receiver health remains the evidence for actual radio readiness.

Schema migrations run in transactions and verify immutable migration checksums.
Unknown databases and newer schema versions are rejected. There is no automatic downgrade. Export a consistent standalone snapshot through
the backend, including while a writer is active:

```sh
airhound-hostd client --socket "$PWD/private/control.sock" export --output "$PWD/snapshot.sqlite"
```

The destination must be absolute and absent. Export is limited to 512 MiB with a
ten-second copy/verification budget, checks integrity, and publishes without
overwriting an existing file. Snapshots use DELETE journaling and need no WAL
sidecars. Run states reflect the snapshot instant; exporting does not pause or
finish the source. A client timeout may leave an export completing; inspect the
destination before retrying. Do not copy only the live database file:
SQLite WAL sidecars may contain committed data. This implementation has offline
single- and dual-source replay coverage; live receiver and sustained-throughput
acceptance remain outstanding.
