# Native macOS app

AirHound's SwiftUI preview controls the shared Rust capture service and browses
its durable recordings. The Rust backend owns discovery, scan-plan validation,
receiver management, detection, alert policy and SQLite storage. Swift presents
those results through native controls. Linux GUI work remains deferred.

Under **Recordings**, choose **Export WiGLE CSV…** beside a finished or failed
live recording to save eligible observations locally. The CSV contains device
identifiers and precise receiver locations. See the [export guide](../../docs/wigle-saved-export.md)
for eligibility rules and skip reasons. AirHound never uploads the file.

## Build and run

Use Xcode command-line tools with Swift 5.9 or later, Python 3.11 or later, and stable Rust. From the
repository root:

```sh
cargo +stable build --manifest-path hostd/Cargo.toml --release --locked --bin airhound-hostd
AIRHOUND_TEST_BACKEND="$PWD/hostd/target/release/airhound-hostd" \
  swift test --package-path apps/macos --enable-code-coverage
sh apps/macos/bundle.sh "$PWD/hostd/target/release/airhound-hostd"
open apps/macos/dist/AirHound.app
```

The bundle is ad-hoc signed for local testing, not Developer ID signed or
notarized. Its identifier is `tools.airhound.desktop`. The optional argument to
`bundle.sh` embeds that exact backend executable inside **AirHound Service.app**
(`tools.airhound.service`), with its own signed privacy usage descriptions.
The GUI starts this application through LaunchServices and waits for the shared
service to answer authenticated Hello and Status within one five-second startup
budget; socket existence alone is insufficient. Cancelling this readiness probe
leaves the service and any recording running. Short-lived client commands use
its executable directly.
Omitting the argument builds an app that
can browse NDJSON and lets you select a trusted backend manually. External radio
helpers, their runtimes and firmware are not bundled. The native UI targets
macOS 14; an embedded backend may require a newer version depending on its SDK
and deployment target. See the packaged backend's platform requirements.

For native radio testing, install the generated AirHound.app at a stable location
such as `~/Applications/AirHound.app`, then open that copy. Temporary worktree
paths can be excluded from application lookup by LaunchServices even when the
process launches. Keep the same installed copy while testing permissions; do not
overwrite a bundle whose service is still running. The standalone command-line
scanner retains its existing `com.airhound.hostd` identity.

Local ad-hoc signatures use a binary hash as their designated requirement.
Rebuilding the app or backend can invalidate a previous privacy grant even when
the identifier and install path stay the same. A stable developer signing
identity is needed for reliable permission continuity across builds; this
preview does not weaken signature requirements or reset privacy settings.

If a native scan requests access after an update, unlock the Mac and approve
**AirHound** for Bluetooth and **AirHound Service** for Location. The Bluetooth
prompt is attributed to the outer app; WiFi location access belongs to the
embedded service. Leave the installed copy unchanged while granting access, then
retry the recording. A locked screen or an unanswered prompt can leave WiFi
addresses redacted and Bluetooth unavailable. Do not reset privacy settings or
rebuild the app merely because a prompt is still pending.

The native **About AirHound** panel reports the project package version and GUI
source commit, exact tag when present, and tracked-source modification state.
These are stamped during bundling rather than inferred from the connected
backend. An unbundled/source-archive build reports unavailable provenance
explicitly. Package version and source tag do not imply a published release.

## Connect and capture

1. Open **Capture**, then click the service status at the bottom to open connection
   settings. Choose a trusted backend if one is not embedded.
2. Click **Start Local Service**, or **Connect** if a service already exists.
   Starting a service does not start scanning. An existing service keeps its
   current executable and permissions until it is explicitly stopped; installing
   a newer GUI does not replace the capture owner.
3. System Wi-Fi and Bluetooth form the initial suggested plan. Expand
   **Available devices** and a device row to see evidence, support links and
   **Add Receiver**. Adding a candidate does not open its radio or prove readiness.
4. Expand a configured receiver to edit its settings. ALFA needs its
   scanner executable, firmware and exact USB selector. CatSniffer needs compatible
   Sniffle firmware, its serial port, Python runtime and helper/module paths.
5. For GPS tagging, enable **Use a GPSD location provider** and enter the server
   endpoint and optional device path. **Use for Location** on a discovered GPS
   fills the plan; it does not start gpsd or open the USB device. The backend must
   advertise GPSD support and an existing gpsd server must supply fixes.
6. **Validate Plan**, then **Start Recording**. **Advanced JSON** also accepts a
   complete JSON plan or a plan file, including replay sources.
7. Use **Pause**, **Resume**, and **Finish Recording** to control the service.

**Add Saved Marauder Capture** appears when the connected backend advertises
Marauder replay support. Choose **PCAP…** or **Serial capture…**, then select the
saved file. This adds a replay source to the plan; it does not connect to the
board or start recording. Expand its row to change the file or explicit format,
then validate and start the plan. The backend must be able to read that path.
Missing signal strength, channel and location remain unknown; boot-relative
packet times are not treated as wall-clock timestamps.

**Saved setups** stores profiles on the connected backend. **Save Setup…** saves
the current plan; replacement requires an explicit choice. **Load** first shows
the backend's current binding and helper-resource checks. **Use Setup** applies
the plan to the editor, without starting capture or silently rebinding hardware.
Missing paths and ambiguous identities still need attention. **Manage** refreshes
or deletes saved profiles; deletion keeps the current plan and recordings.

Receiver edits preserve custom IDs, alert policy, location and other plan fields.
Configuration stays locked while a recording or uncertain start is active.
An unidentified UART can be explicitly configured with **Use AirHound Firmware…**;
select the actual baud rate (460800 for the tested M5 no_std firmware). Opening
that port at capture start may reset the board. Its pause controls host ingestion,
while autonomous scanning continues on the device.

Actual reported firmware/software identity appears inside device rows. The
service popover shows the connected backend's build, separately from the GUI
version. Older backends that omit that metadata show **Version unreported**.

Receiver/channel fields serialize configuration; the Rust backend validates it.
A successful validation is not a radio probe. The recording state describes the
requested lifecycle; per-receiver readiness can lag or fail independently.
Reported recovery/drop counters are displayed separately. Missing counters are
**Not reported**, never zero. Radio loss is generally unknown. Metrics are read
from retained source events, with a visible catch-up indicator when behind.

**Closing the window or quitting the app leaves the service and capture running.**
Reopen and Connect to regain control. Finish Recording explicitly stops the run
and drains its retained data. Pause may stop ingestion without turning off the
radio firmware. A failed finish remains a failed recording and is not labeled a
successful capture. A pending start ID/config is flushed to a private file beside the service socket before dispatch;
**Resolve Pending Start** retries that same request so a lost response cannot
silently create another recording. Do not change the plan while resolving it.

The default service socket and database live in
`~/Library/Application Support/AirHound/`. The directory must be private (0700),
owned by you and not a symlink. The service validates local socket ownership;
the app never removes an existing socket to force startup. Advanced connection
settings can attach to another local socket. No network listener is enabled.
The preview does not install a login agent or automatically restart a crashed
service. After a service restart, unfinished recordings become interrupted and
are not automatically resumed.

## Observations and history

Open a recording from Capture to inspect it in **Observations**. Follow new
records for a live run or use **Load Next Page** to browse forward and **From Beginning** to return to the start. The view keeps
up to 1,000 records and 4 MiB of serialized payloads; older records leave the
presentation window, with an explicit omitted count. This does not remove them
from SQLite. Refresh the history list for updated run counts and use **Older
Recordings** for further history pages.

Sort/filter observations by receiver, protocol, text or match. The inspector
retains the backend's signature/evidence object and original JSON. Native Wi-Fi,
BLE advertisements, CatSniffer BLE packets and ALFA observations are supported.
Unknown events and lifecycle records are not presented as duplicate observations.
The signal column sorts measured and estimated dBm together. Calibration is shown
separately. Missing values stay unknown. Saved WiGLE export counts included
MT7610U estimates separately in the summary. BLE platform identifiers
are not converted to MAC addresses. A match is evidence, not confirmed identity.

**Export Archive** writes a consistent standalone SQLite snapshot of all stored
runs to a new filename. It does not overwrite files. An active run in an export
reflects its state at snapshot time. Backend size/time limits apply; this is not
a CSV export or a retention operation.

Command-O opens bounded NDJSON files (8 MiB / 10,000 observations), and the
example is explicitly illustrative. Opening a file stops following a service
recording in the view; it does not stop capture.

## Architecture and verification

- `AirHoundCore`: bounded process adapter, shared-client presentation models,
  evidence/history decoding, bounded record window and file import.
- `AirHoundApp`: native views and presentation state. Every service operation uses
  `airhound-hostd client`, which uses the shared Rust API/client and Unix socket.
- `Tests`: model/bounds tests and optional real-service replay/lifecycle tests.
  Set `AIRHOUND_TEST_BACKEND` to enable the latter; CI builds and supplies it.

Each client subprocess has a 25-second deadline and bounded output. Cancelling
that subprocess does not cancel an already accepted service command. Reconnect
and query state after uncertain outcomes. The service process has no pipes tied
to the app and is not terminated on app disconnect.

Hardware and visual acceptance are separate from compiler/unit tests. Packaged
CatSniffer capture, GUI pause/resume/finish, actual window close/reopen, retained
observation browsing, synthetic replay/failure display and SQLite archive export
have been exercised locally. ALFA MCU recovery and combined ALFA/CatSniffer
acceptance remain separate hardware follow-ups. Dark-mode rendering was checked;
full VoiceOver and light-appearance review are not claimed. See ACCEPTANCE.md for
the evidence and limits.

When no recording is open, switching to Observations selects the service’s active
run or most recently completed run. Active runs enable Follow Live; an explicitly
opened recording or example is preserved. Missing helper paths are setup errors,
not evidence that the service has disconnected.

## Observation performance

The native AppKit table reuses fixed-height cells inside the SwiftUI shell. It
caches its filtered/sorted rows until the recording or query
changes. Scrolling, selection and inspector visibility do not rerun the query.
Live pages decode off the main actor; retained rows keep their database cursor
IDs and are decoded once. Empty polls do not publish a replacement table. The
presentation window remains limited to 1,000 records / 4 MiB of source JSON;
the Rust database retains the complete recording.

Run the synthetic presentation microbenchmark without touching radios:

```sh
sh apps/macos/benchmark-observations.sh
sh apps/macos/benchmark-table.sh
```

On the development Apple Silicon Mac, reading a representative 1,000-record
window previously serialized, decoded and formatted the entire window in about
48 ms. Cached reads took about 0.001 ms after the change. New-page parsing still
has a cost and now runs off the UI thread. Five redundant filter/sort passes
measured about 9.7 ms; rendering no longer performs those passes. These are
optimized-build CPU measurements, not a claim of a measured scrolling frame rate.
The script reports the uncached sort baseline as a comparison and does not gate
CI on machine-dependent timing.

The table benchmark compares the previous SwiftUI table with the AppKit table
using 1,000 synthetic observations, a 1,000 × 600 viewport and 300 scroll,
layout and display steps in an off-screen window. A local optimized run took
4.22 s for SwiftUI versus 1.43 s for AppKit, with 7,341 versus 469 instantiated
views after the traversal. This reproduces the row-hosting/layout cost seen in
the running app's main-thread profile. It includes run-loop waits, is not an FPS
measurement, and does not replace checking trackpad scrolling in the real app.

GPS setups can optionally start an installed gpsd for each recording. Select the
GPS under Available devices, enable **Start GPSD with this recording**, choose
its executable, and save the setup. The Rust service owns the read-only helper
and stops it on Finish; the external-server mode remains available. See the
[GPS lifecycle and ownership details](../../docs/gnss-wardriving.md).

### Flipper / AWOK prototype presentation

When the selected service advertises `flipper_marauder`, Capture offers **Add
Flipper / AWOK…** with an explicit USB serial port and the required AirHound Live
Bridge installation path. Discovered choices are Flipper candidates; their USB
descriptors do not verify an attached AWOK radio. The current bridge requires
Flipper firmware API 87.1. Adding or editing this source changes only the plan;
Rust remains responsible for validation, ownership, handshake and recording.

An active matching receiver can report Flipper firmware and the AirHound bridge
build separately. The bridge launch token is not a boot identity, and the bridge
version does not establish AWOK radio firmware. This UI slice does not claim live
hardware acceptance or install the FAP automatically.
