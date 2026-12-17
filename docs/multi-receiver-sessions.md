# Multi-receiver sessions

`airhound-hostd --session-config session.json` runs explicitly selected receivers
concurrently through the shared observation and detection pipeline. Each receiver
has its own health state and ingress queue. NDJSON records retain the receiver
that supplied them, even when several receivers observe the same address.

This is source-build functionality. The published 0.2.0 preview archives do not
include it. Build with `just build-hostd`; on macOS rebuild the application bundle
with `just bundle-hostd` to retain permission attribution.

## Start a session

For the macOS native WiFi and system-managed BLE receivers, save this as
`session.json`:

```json
{
  "version": 1,
  "receivers": [
    { "id": "mac-wifi", "source": { "kind": "native_wifi" } },
    { "id": "mac-ble", "source": { "kind": "native_ble" } }
  ]
}
```

Then run from the repository root:

```sh
hostd/AirHound.app/Contents/MacOS/airhound-hostd \
  --session-config session.json \
  --output observations.csv > observations.ndjson
```

Use `hostd/target/release/airhound-hostd` on Linux, with Linux-compatible sources
in the file. The [Linux example](examples/session-linux.json) combines two
explicit BlueZ controllers with a monitor-mode WiFi interface. The
[macOS/CatSniffer example](examples/session-macos-sniffle.json) combines native
WiFi, native BLE, and a separate Sniffle receiver. **Edit adapter names, serial
ports and paths before running either example.** Sources are not auto-discovered
or flashed. Relative paths resolve from the process working directory, not the
configuration file's directory; shell `~` and environment variables are not
expanded inside JSON strings.

Session files are limited to 64 KiB, version `1`, and 1–16 receivers. Receiver IDs
must be unique, 1–64 ASCII letters, digits, hyphens, underscores or periods.
Unknown fields and unsupported source kinds are rejected. A configuration error
rejects the plan before starting radios; a later hardware or permission failure
is reported for the affected receiver.

Do not combine `--session-config` with individual source-selection flags such as
`--ble-adapter`, `--sniffle-port`, `--external-scanner`, `--wifi-interface`, `--wifi-pcap`,
`--no-ble` or `--no-wifi`. Select all sources in the file. Session-wide options
such as `--output`, `--rssi`, verbosity and `--gpsd` still apply. Existing files
remain protected unless `--output` and `--overwrite` are both supplied.

For service-controlled runs, an optional top-level `location` field selects an
already-running gpsd provider independently of capture receivers. For example,
`"location":{"kind":"gpsd","endpoint":"127.0.0.1:2947","device":"/dev/gps"}`.
Do not combine this with `--gpsd`. Live records retain receiver/rig coordinates
with explicit processing-time provenance, while replay records never acquire the
host's current location. See [GNSS session setup and evidence](gnss-wardriving.md).

## Receiver kinds

| `source.kind` | Configuration | Scope |
| --- | --- | --- |
| `native_ble` | Optional `adapter` | Linux BlueZ adapter ID such as `hci0`; omit on macOS, where CoreBluetooth manages selection |
| `native_wifi` | No additional fields | macOS CoreWLAN scans; OS controls channels and scan timing |
| `linux_wifi` | `interface` | Existing Linux monitor-mode interface; configure mode and channel externally |
| `airhound_serial` | `port`, `baud`, optional `ble_scan` | [AirHound WiFi and BLE over serial](airhound-serial-source.md) |
| `sniffle` | `port`, `python`, `helper`; optional `module_path`, `channel`, `coded` | Separate Sniffle process and serial receiver; see [firmware/host prerequisites](sniffle-source.md) |
| `external_wifi` | `executable`, `firmware`, `channels`, `dwell_ms`; optional `usb_selector` | Standalone MT7610U receiver process; see [protocol and limitations](external-scanner-stream-v1.md) |
| `ble_pcap` | `path` | Finite classic DLT256 BLE PCAP replay; see [supported framing](sniffle-source.md#replay) |
| `wifi_pcap` | `path` | Finite classic DLT127 radiotap replay; [offline WiFi replay](wifi-pcap-replay.md) |

For Sniffle, `python` and `helper` are required in a session file, even though the
single-source CLI provides a default Python executable. `coded` defaults to false.
An omitted `module_path` uses the Python environment's normal package lookup.

Multiple native BLE receivers require explicit distinct adapter IDs. The macOS
system-managed receiver cannot be selected multiple times. Duplicate native WiFi,
monitor-interface, BLE-selector and Sniffle-port selections are rejected; existing
serial symlinks resolve to a common path for this check. macOS `/dev/cu.*` and
`/dev/tty.*` names for the same serial device are also treated as aliases rather
than separate receivers.

Before starting Linux sources, AirHound resolves each monitor interface's
`/sys/class/net/<interface>/phy80211` link to identify its physical WiFi radio.
The plan is rejected if two interfaces resolve to the same radio or if the
physical identity cannot be established. Interface names are limited to 15 ASCII
letters, digits, hyphens, underscores or periods; `.` and `..` are rejected.
These checks do not inventory shared antennas, composite-device RF constraints,
or every possible USB/serial alias. Check hardware topology before treating two
entries as independent radios.

Multiple `external_wifi` entries require distinct explicit `usb_selector` values
from `mt7610u-lab list-devices`, such as `usb:1:1.2`. A single entry may omit the
selector; then exactly one matching adapter must be attached. Mixing an implicit
selection with any other external receiver is rejected, as are duplicate selectors
and alternate spellings with leading zeros. Each source has an independent channel
list and dwell. See the [two-ALFA example](examples/session-alfa-multi.json); replace
its example paths and selectors with your own. This is explicit channel allocation,
not automatic scheduling or measured gap-free coverage.

Selectors identify a USB attachment topology, not an authenticated unit. They may
change after moving ports or rebooting; replacing a device in the same port can
satisfy the selector. USB address changes do not change selection. Reconnects stay
pinned to the selected port and never fall back to another adapter. Passive
inventory IDs are not interchangeable with helper selectors.

Each channel list must contain distinct supported receive channels, with
`dwell_ms` between 100 and 10000. Existing regulatory and hardware validation
limits remain in the [MT7610U channel guide](mt7610u-channels.md).

## Channel assignments

Compatible M5 serial receivers support [optional BLE scan plans](airhound-serial-source.md#optional-m5-ble-scan-plan).
Explicit fixed and rotating plans reserve channels before automatic Sniffle
allocation. Coordinated M5s divide the remaining channels after that allocation.

Sniffle receivers can pin primary advertising channel `37`, `38` or `39`. With
`channel` omitted, the plan distributes automatic assignments among those three
channels, accounting for pinned assignments. Overlap is possible once all three
channels are assigned; intentional manual overlap is also accepted.

Each Sniffle receiver listens to either 1M or Coded primary advertisements, not
both at once. Secondary following remains enabled and can take that receiver
away from its primary channel. Live Coded-PHY acceptance and extended-chain
reassembly remain separate follow-ups. Three receivers therefore do not establish
gap-free coverage of every BLE transmission.

Health reports expose `requested_assignment`. It is a requested plan, not an
acknowledged measurement of the current RF channel. OS-managed sources remain
OS-managed, and Linux monitor channels remain externally configured. This first
implementation does not redistribute WiFi channels, retune receivers after a
failure, or schedule shared antennas. Capability-aware scheduling is tracked in
[#229](https://github.com/dougborg/AirHound/issues/229).

## Observation identity and output

The stream begins with `session_started`, including `schema_version: 1`, a
`session_id` and receiver count. Receiver-derived NDJSON objects retain their
existing type and payload, with an additive field:

```json
{
  "session_source": {
    "session_id": "1234-1795310000000000000",
    "receiver_id": "catsniffer",
    "ingress_sequence": 42
  }
}
```

`ingress_sequence` starts at zero for each configured receiver. It orders host
ingress events, not RF transmissions. One ingress event may produce multiple
records, including an observation and detection evidence; those share the same
sequence. Some ingress events produce no output, so gaps alone do not measure
packet loss. Existing backend sequence, generation, capture timestamps and source
fields remain intact. Cross-receiver delivery order is not a synchronized clock.

Repeated and cross-receiver observations are retained. Matching an address across
receivers does not establish permanent physical-device identity, triangulation,
or independent evidence. Address rotation and backend cache behavior still apply.
The shared filter configuration applies to all receivers; matching policy does
not upgrade incomplete payloads or unvalidated radio metadata. Native WiFi emits
`wifi_observation` for ordinary observations as well as matches; existing matched
`wifi` and detection-evidence records remain additional outputs for compatibility.
Do not count an observation and its associated match records as separate captures.

WiGLE CSV remains the existing combined address-bearing export, without a receiver
column. Keep NDJSON alongside it when source attribution matters. Saved export
excludes UUID-only BLE and counts eligible MT7610U signal estimates separately.
Replay preserves historical capture time and never receives a current GPS fix.
Live receivers share the session location provider; use that only for receivers
co-located with that provider.

## Health, pause and failure

The existing stdin `status`, `stop` and `start` commands apply to the whole
session. `scanner_health.receivers` exposes each receiver's scanner state,
receiver metadata when available, requested assignment and queue policy.
`receivers[].scanners` is authoritative; multi-receiver health omits the old
top-level `scanners` aggregate rather than collapsing different radio states. A
start/stop acknowledgment reports the request, not proof that every radio has
completed the transition. Backend-specific pause behavior remains documented in
the [desktop guide](../hostd/README.md#scan-cadence-and-lifecycle).

Each receiver has a 32-event ingress queue, followed by a shared 32-event queue.
The relay backpressures on the shared queue. Backend ingestion policies differ:
some await capacity, while others report drops or retain only available events.
That does not make RF acquisition lossless: native capture callbacks, OS buffers,
USB/serial transport and helper processes can lose observations while downstream
output is slow. Backend loss counters remain separate; unknown radio loss remains
unknown. A slow output sink can eventually backpressure every receiver.

A source error is retained and reported while the other sources continue.
Replay EOF finishes that source without restarting the file. When every source
finishes, the session drains output and exits. Reconnection remains each backend's
existing behavior; the supervisor does not universally restart failed receivers.
Output failure ends the session and requests cleanup of all receivers. A session
with a recorded source error returns failure when it finishes, even if other
receivers produced useful observations.

Ctrl-C requests cooperative shutdown. The session permits up to five seconds for
receiver cleanup, or forty seconds when an external MT7610U receiver is present.
An expired cleanup deadline is an error and explicitly leaves radio cleanup
unverified; it is not reported as a successful stop.

## Application integration

The public Rust library exposes `airhound_hostd::session` configuration types and
plan validation. Receiver execution, supervision and observation processing still
live in the daemon executable; they are not an embeddable GUI engine API. A client
can launch the daemon with a session file, read NDJSON stdout and send protocol
commands on stdin. Extracting a reusable execution API remains future work.

## Remaining source integrations

This mode does not yet ingest M5/XIAO firmware serial or GATT streams, control the
Flipper/Marauder companion, or add Classic Bluetooth and sub-GHz reception.
Saved Marauder capture import remains a separate tool. Consult the
[Flipper prototype](../companions/flipper/README.md),
[firmware streaming contract](firmware-streaming.md) and
[Marauder importer](marauder-import.md) for their current boundaries.

## Signature alert policy

An optional top-level field configures signature decisions for every receiver in
this session:

```json
{
  "version": 1,
  "alert_policy": "rules_and_watchlist",
  "receivers": [{"id": "ble", "source": {"kind": "native_ble"}}]
}
```

| Value | Signature alert decisions |
| --- | --- |
| `rules_and_watchlist` | Default: eligible rule evidence or explicit watchlist match |
| `watchlist_only` | Explicit watchlist matches only |
| `all_matches` | Every signature/watchlist match, including weak clues |
| `silent` | Suppress signature alerts while preserving observations and evidence |

The CLI `--alert-policy` offers the same values when the file omits the field.
Setting both is rejected before any receiver starts. This choice applies at
session start only; there is no live policy command or automatic persistence.
Changing policy does not change evidence strength or confirm a device identity.
Existing watchlist membership rules remain unchanged; this setting does not add
watchlist entries. `silent` is not a global sound mute: firmware buzzers and the
separate Remote ID sighting path are outside this desktop configuration.

`session_started.alert_policy` and `scanner_health.alert_policy` report the
selected signature policy. Health also reports `alert_policy_scope` as
`signature_evidence` and `forced_silent_sources`. External MT7610U observations
and Marauder imports remain forced silent; use each observation's
`detection.policy`/`detection.alert` as the effective result rather than assuming
the selected policy overrides those restrictions. No OS notification delivery is
implemented by this setting.

## Preview a session without scanning

Use the backend's preflight before starting a session from a CLI or frontend:

```sh
airhound-hostd session validate --config session.json
```

This emits one `session_validation` JSON record with `schema_version: 1`.
Successful validation exits zero and includes `resolved_config` plus per-receiver
`requested_assignment` and shutdown budgets. It runs the same plan resolution,
platform checks and local resource metadata checks as session startup, including
Sniffle and coordinated M5 primary-channel allocation. It does not initialize radios,
execute helpers, request scanner permissions or create capture files.

For live BLE plans, `planned_ble_coverage.channels` lists fixed and rotating
receiver IDs for each primary channel (37–39). A gap means no assignment and
an overlap means multiple assignments, which may occur at different times.
Explicit device-managed scans appear under `automatic`. Native BLE and
listen-only serial attachments appear under `unknown`. Neither group counts
toward channel assignments. Replay files contribute no live coverage. The
summary is null without live BLE sources and may be absent on older backends.
These assignments cannot establish actual reception or continuous listening.

`valid: true` means the configuration passed these checks; `readiness` remains
`unverified`. Hardware, firmware, helper executability and permissions can still
fail at startup. The preview is not a reservation: validate again when starting.
Invalid configuration emits `valid: false` and a structured `error` with code
`invalid_session`, then exits nonzero. Invalid CLI syntax uses the usual CLI
usage error. The input must be a regular file of at most 64 KiB.

This command is an initial shared-backend interface for SwiftUI, the planned TUI
and MCP adapter. It does not attach to a running backend; persistent service and
client ownership semantics are tracked in
[#238](https://github.com/dougborg/AirHound/issues/238).

