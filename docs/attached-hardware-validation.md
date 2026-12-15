# Attached hardware validation — 2026-12-15

This is bounded acceptance evidence for the local macOS setup, not a release-wide
hardware certification. Supported sources still need permissions and correct
firmware. USB product names alone establish neither firmware nor working reception.
The remaining integration work is tracked in [#269](https://github.com/dougborg/AirHound/issues/269).

## December 15 installed GUI and hardware acceptance

These results close the two-run GUI, physical ALFA reconnect and diagnostic
checks listed below. Endurance and the recurring M5 freeze remain open.

Installed macOS **build 572, clean `c957ebe`**, completed two distinct manual GUI
recordings under one service instance. Both passed Start, Pause, Resume, the
Finish confirmation, resource release, reopening and responsive scrolling and
selection. Settled pauses added no observations; every receiver contributed
again after Resume. The operator reported steady controls and responsive M5
buttons. Native Wi-Fi/Bluetooth, M5 Wi-Fi/BLE, CatSniffer and the original MT7610U
ALFA contributed actual records. Managed GPS, serial ports and the ALFA helper
were released, storage recovery was clear, and the saved setup was unchanged.

| GUI run | Saved records | Observations | Initial observations without GNSS |
| --- | ---: | ---: | ---: |
| First | 122,099 | 121,573 | 629 |
| Second | 49,165 | 48,904 | 311 |

No invalid or later missing fixes were found in the retained readback. Location
is receiver-rig attribution at host processing time, not synchronized RF time.
Duplicate readback pages were counted once. CatSniffer was separately identified
as Sniffle 1.11.0/API 0; protocol identification is not physical authentication.

On **build 561**, a separate ALFA unplug test retained 98 readable observations
and reported USB failure with unconfirmed hardware cleanup; the helper required
forced reaping. After manual replug, a new run received 1,716 observations and
finished cleanly. This verifies fault reporting, saved-data retention and fresh
acquisition, **not recovery within the interrupted run** or sleep recovery.

M5 diagnostic trial 006 used clean `e12b074`: the operator saw the watchdog
notice and reboot, and the bounded reader verified CoreMwdt1 plus the known
retained marker. A separate normal, non-selftest diagnostic image was then
written and verified. Its startup check received 12,914 BLE and 223 Wi-Fi
observations with advancing diagnostic reports; the operator confirmed advancing
uptime, both buttons and quiet sound when muted. The deliberate test does not
explain the spontaneous freeze. These diagnostic images are separate from the
standard release firmware; they do not certify a newly downloaded image.

## December 15 export with numeric ALFA estimates

The exporter from [#415](https://github.com/dougborg/AirHound/pull/415) at
`8a59463` read the second build 572 recording locally. It reported
**49,165 records examined, 8,503 Wi-Fi rows (including 5,448 estimated ALFA
rows), 35,674 BLE rows and 4,988 skips**. Skips were 298 missing locations,
127 missing/invalid addresses, 4,255 packets without decoded advertisements,
261 other record types and 47 native Bluetooth observations with unavailable signal. No upload was performed.

The installed `c957ebe` exporter had produced 3,055 Wi-Fi and 35,674 BLE rows
from the same run, excluding all ALFA estimates. The later numeric presentation
and export policy must not be attributed to that installed build. The new policy
keeps calibration and formula provenance in saved observations and counts exported
estimates separately; historical recordings are not rewritten. The fixed WiGLE
CSV format does not carry all that provenance. WiGLE server acceptance remains
untested. See the [export policy](wigle-saved-export.md).

## Earlier December 15 saved-recording export

The [local WiGLE exporter](wigle-saved-export.md) read two terminal recordings
through the installed service. Each exported row matched an observation in
recording order by address, measured signal, UTC association time and receiver
coordinates. Retained fix and host-fix ages were within five seconds.
Run metadata and outcomes were unchanged after export.

| Outcome | Stored records | Wi-Fi rows | BLE rows | Skipped |
| --- | ---: | ---: | ---: | ---: |
| Finished | 28,774 | 1,764 | 20,778 | 6,232 |
| Failed | 12,894 | 1,255 | 4,500 | 7,139 |

The finished run included eligible observations from the M5, CatSniffer and
both native Mac receivers. Its 3,636 ALFA observations lacked validated signal
strength. The exporter skipped those and reported missing GPS, unavailable
addresses, packets without decoded advertisements and other record types
separately. No file was uploaded. WiGLE server acceptance remains untested.

## December 13 follow-up

Build 561 started a five-source recording through the GUI. On the first attempt,
Wi-Fi addresses were redacted, Bluetooth initialization timed out and the M5
produced no records while its display was frozen. The operator approved both
macOS permissions. The M5 restarted during a separate passive serial check.
The reader did not deliberately reset the device, but opening the port can
affect control lines. The reset cause is unknown.

On retry, all five sources contributed before Pause and after Resume. The
settled pause yielded zero observations. Of 13,399 observations before Pause,
276 lacked a GPS fix during startup. All 15,224 after Resume had fresh fixes.
The GUI showed the Finish confirmation but automation could not activate it.
The service API finished the run and released the receivers. Manual confirmation
and a repeat GUI recording were still open at this checkpoint; the December 15
build 572 runs above subsequently passed them.

A separate [watchdog trial](m5-retained-progress-diagnostic.md) recovered the
known marker after an intentional stall. The recurring freeze remains open.

## Hardware checkpoint — 2026-12-12

This historical checkpoint superseded earlier installation/readiness claims.
The December 15 results above supersede its open gates where explicitly stated.
Each result applies to its stated build and test scope.

- **Installed build 561:** both GUI and nested backend now report clean merged
  `0aaa8f0`, including [#404](https://github.com/dougborg/AirHound/pull/404),
  [#405](https://github.com/dougborg/AirHound/pull/405) and
  [#407](https://github.com/dougborg/AirHound/pull/407). The reviewed atomic exchange
  preserved the previous app and receiver helpers. Signature, bundle and helper
  checks passed. The GUI's **Start Local Service** launched this backend; the
  reviewed five-source setup loaded and configuration validation passed. Capture
  was idle with storage recovery clear. Ad-hoc signing can require renewed radio
  permissions; configuration validation does not establish reception.
- **Actual GUI capture remains open:** the subsequent lifecycle attempt found
  one enabled Start button. The accessibility guard rejected an incomplete scan
  **before dispatching Start**. No recording began; idle state, unchanged setup
  and released receiver resources were verified. The build 561 GUI still needs a
  successful Start/Pause/Resume/Finish sequence.
- **Earlier five-source reception passed on backend `2bb7335`:** native Wi-Fi,
  native Bluetooth, M5 Wi-Fi/BLE, CatSniffer and the original MT7610U ALFA ran
  together with managed GPS. Two recordings passed Pause/Resume/Finish and
  reacquisition, retaining 26,728 and 27,239 observations. Of 53,967 observations,
  901 lacked a fix at startup; all 27,351 observations after Resume had fresh
  receiver-location attribution. No observations arrived during the checked
  settled pauses. Both runs released helpers, serial ports and GPS resources,
  ended idle/recovery-clear and preserved the saved setup. These were installed
  **service-controlled** runs, not acceptance of GUI recording controls or the
  subsequently installed backend. RF loss remains unknown.
- **ALFA and CatSniffer:** the original ALFA also passed a separate 900-second run
  and 60-second reopen without a reset. Physical fault recovery and endurance
  remain open. CatSniffer reported Sniffle 1.11.0/API 0 during bounded identification
  and produced observations in the combined runs. Refreshed binding metadata
  preserves the original profile; protocol compatibility and USB metadata are
  not physical authentication. The AWUS036AXML is a research candidate and lacks a live
  AirHound backend (see [#235](https://github.com/dougborg/AirHound/issues/235)).
- **Native Bluetooth permissions:** the first isolated run timed out before macOS
  completed its permission grant. A retry on the unchanged installation succeeded,
  followed by combined reception. Build 561 adds startup-stage diagnostics; the
  older permission result does not prove permissions for the newly signed build.
- **M5 freeze remains unresolved:** December 11 frozen buttons/uptime coincided
  with 30 seconds of silent passive UART observation; one reset restored output
  and user-confirmed buttons. That dirty firmware binary was not independently
  verified. ChipPowerOn clears the pinned HAL's persistent RTC section, so a false
  post-reset fatal marker cannot exclude an earlier fatal hook. Healthy combined
  runs and a later 60-second passive reopen showed advancing output, 1,532 bytes
  of sampled internal free heap and intermittent HCI admission rejections. They
  did not capture a healthy-to-frozen transition or establish the cause.
- **M5 diagnostic trials 001–004 remain unqualified:** trial 001 lacked its
  one-time readiness warning; no gesture was requested. Trial 002 continued
  feeding after attempted gestures. Trials 003 and 004 had no confirmed gesture
  within their observation windows. Trial 004 completed 600 seconds with one
  boot and advancing readiness reports, then restored the known normal
  `a8a113b` image with digest verification and 180 seconds of normal streaming.
  No manual button result is recorded for that final boot. Watchdog expiry,
  retained-marker recovery and durable freeze resolution are not established.
  The diagnostics from
  [#381](https://github.com/dougborg/AirHound/pull/381) and
  [#397](https://github.com/dougborg/AirHound/pull/397) remain experimental and
  default off; see the [diagnostic runbook](m5-retained-progress-diagnostic.md).
- **Build 561 diagnostics passed a synthetic integration check:** the actual
  installed executable ran in a separate private service/database with a fake
  ALFA helper. Exit 7 kept the recording failed despite a qualified cleanup
  acknowledgment, and retained the primary failure diagnostics. A second clean
  recording with the same source ID finished without stale diagnostics; each
  retained six records and both helpers/service exited. Production Swift models
  decoded all four active/terminal snapshots without history paging, displayed
  primary failure separately and cleared it on the clean run. The first harness
  attempt timed out waiting for a filesystem event. The rerun passed after
  adding support for replacement of the SQLite write-ahead log. This tests the backend/model path,
  not a physical ALFA fault or visible GUI rendering.
- **Saved history and presentation:** build 561 read-only queries confirmed the
  existing failed run's 24,905,324-record count. Four bounded eight-record pages
  matched the earlier decoded results, with the same empty tail. No full scan,
  copy or direct database access was used. Earlier visible GUI paging on the
  previous installation showed pages 1–360, 361–603 and 1–360. Separately, offscreen
  AppKit replay using exact `0aaa8f0` sources and 12 saved pages (2,947 records)
  preserved selection, displayed IDs and viewport across window eviction;
  explicit Follow advanced to the latest IDs and cleared an expired selection.
  This does not establish build 561 visible-window browsing, live-update selection
  behavior or full-dataset integrity.

Direct receiver summaries in build 561 avoid replaying observation pages for
status. The previous poll could consume at most 250 records/second while the two
combined runs averaged 387–393 observations/second, including pauses. Terminal
summaries are service-memory snapshots of the last run; opening an arbitrary
archived recording does not switch the Capture panel to its receiver history.

Full-rig GUI recording, M5 freeze diagnosis, physical recovery/endurance and WiGLE
acceptance remain open. Supporting receipts are retained locally; raw captures,
device identifiers and recording identifiers are not published here. Historical
sections below describe only their stated dates and builds.

## Historical hardware checkpoint — 2026-12-10

Installed GUI `0ba7294` and backend `d75c639` are unchanged. The security and
storage writer-lock changes in [#391](https://github.com/dougborg/AirHound/pull/391)
are merged in source but are not installed in the backend. Only the reviewed
ALFA diagnostics helper bundle (`f1c0ee7e…`) was installed; its staged driver
`37fe2f0` subtree matches the merged source. Existing profiles and non-ALFA helper
files were preserved. Retaining the helper’s optional `retune_stage`,
`register_poll` and `drain_failure` diagnostics in recordings requires a backend
update; installed backend `d75c639` lacks those fields from #379. The separate
diagnostics profile passed configuration validation, which does not establish
receiver readiness.

The bounded receiver evidence is recorded in the updated
[M5 checkpoint](https://github.com/dougborg/AirHound/issues/175#issuecomment-7353663542)
and [rig checkpoint](https://github.com/dougborg/AirHound/issues/359#issuecomment-7355736378):

- **ALFA:** one 60-second warm trial retained 3,851 beacons, with 105 malformed
  transfers out of 9,590 and zero reported MCU timeouts, reconnects or output drops.
  Cleanup was verified and the child exited successfully. The existing MCU image
  was reused without verifying its identity. This establishes bounded warm
  reception, not cold initialization, recovery or endurance.
- **M5:** passive attachments first produced leading NUL bytes and then silence;
  one explicit reset restored output. A subsequent 20-minute observation without
  another reset retained 231,053 BLE and 4,878 WiFi records and verified 3,693
  matching complete CRC blocks, with 40 periodic sample sets and sampled internal
  free heap of 1,532 bytes. Record counts include complete records in the
  CRC-unverified tail. Independent strict replay found no UTF-8/JSON or targeted
  BLE-field errors in the complete framed suffix; this is not comprehensive
  schema validation. Sampled UART/output error counters stayed zero, but HCI
  admission rejections increased by 326 reports/packets. Attachment boundaries
  and the inter-capture gap remain unverified, so whole-stream and global
  zero-loss acceptance remain false. Exact binary identity, manual buttons,
  broader endurance and the earlier silence/freeze cause remain unresolved.
- **CatSniffer:** it is currently not enumerated, and the newly saved diagnostics
  profile has no current device binding. Historical reception and successful
  configuration validation do not establish current readiness.

Post-check evidence found the tested readers/helpers exited, the M5 port and
cooperative lease released, and no active capture or pending storage recovery. The locked Mac still blocks actual-window acceptance of the
large-recording GUI; the existing approximately 24.9-million-record dataset was
left untouched. [#378](https://github.com/dougborg/AirHound/pull/378) is merged
as `f9c0426`; this source merge does not update the installed GUI or backend.
[#374](https://github.com/dougborg/AirHound/pull/374) is merged as `2bb7335`.
[#381](https://github.com/dougborg/AirHound/pull/381) remains an experimental draft
based on that merged source; its instrumentation and observer are not merged.

Full-rig GUI operation, lifecycle/repeat recording, recovery and manual M5 checks
remain gates before WiGLE acceptance. Raw captures and private identifiers stay
in the retained local evidence. The sections below are historical observations
on their stated builds and dates; their present-tense wording does not supersede
this checkpoint.

## Historical preview delivery checkpoint — 2026-11-26

GUI and nested backend from `17a279162517bde46e431f0b2910ceddefa79e2c` are now
installed at the stable application path. Their modified-source metadata records
the three documentation-only changes subsequently committed as `7b157fe`.
Independent binary hashes and strict deep signatures passed. A private
authenticated Hello/Status check verified that backend identity, idle capture,
successful owned shutdown and socket removal without forced termination.

The reviewed rollout preserved 26 recordings (19 finished, 7 failed) containing
1,186,297 records, along with saved setups and desktop preferences. SQLite's
backup API retained committed WAL contents; the previous app and verified data
and settings backups remain available. The experimental Rayhunter decoder and
its source/license resources were preserved exactly. Managed receiver helpers
were unchanged, so source-level driver improvements are not new hardware evidence.

One GUI was launched, with no capture started. The Mac was locked during the
window check; app controls and recordings were not manually accepted. The
post-rollout process check found no backend or capture helpers running. Native
permissions, app-launched startup, individual and combined reception, live/saved
observations, Pause/Resume, repeat recording and recovery remain to be validated
on this installation. See [the app checklist](../apps/macos/ACCEPTANCE.md).

## Historical receiver evidence — 2026-11-24

The latest backend-only checks used installed backend `b2e2a42`; the preview also
contains the saved-recording paging correction from `c3cbcd6`. These checks did
not exercise GUI capture controls or change the user's saved-recording selection.
Current manual paging, live selection and capture-control acceptance remain open.
Earlier user confirmation of connection and saved-recording opening remains
separate evidence.

| Receiver | Verified individual scope | Remaining qualification |
| --- | --- | --- |
| CatSniffer | Reported Sniffle 1.11.0/API 0 identity; 1,587 BLE packet observations, retained raw PDU and available receive metadata; final stopped status and zero reported host drops | RF loss unknown; coded/extended capabilities and reception remain unvalidated |
| ALFA | 1,378 WiFi observations with available identity/channel metadata; final stopped status, zero reported host/producer drops and no reconnects | Measured RSSI, RX PHY and raw frame/IE enrichment remain unavailable; subsequent combined lifecycle failed |
| Flipper/AWOK | 949 WiFi packet observations with retained frame bytes and attributed bridge identity; final producer stop acknowledgement and zero reported host/UART/RPC errors or drops | Stop acknowledgement does not prove RF silence; physical USB recovery remains untested |
| Experimental Orbic + GNSS | A 120-second, single-generation Start/Finish retained 577 LTE observations, 331 complete-identity observations and 513 hash-verified reconstructed raw frames; all cells had qualified receiver-location snapshots, maximum age 1,040 ms | Complete-identity observations are not unique cell or tower counts; this individual check did not exercise Pause/Resume |

Separate offline reviews qualified the CatSniffer and ALFA reception evidence
while preserving their original failed receipts. Orbic Finish released its owned
forward, decoder and GNSS resources.

A subsequent combined CatSniffer/ALFA/Flipper/Orbic session retained 10,820 records.
Every source had positive reception and qualified receiver-location associations
before and after Pause/Resume. All four source pause acknowledgements and Orbic
forward release were observed; saved phase records matched final history. Orbic
retained 214 reconstructed raw frames and an explicit subscription gap between
its two generations. However, ALFA entered recovery twice and failed before
Finish; the recording ended **failed**, and the planned repeat was skipped.
The host's shutdown wording conflated a nonzero child exit with forced termination,
so that wording alone does not prove a kill or establish radio-cleanup failure.
The backend returned idle; Orbic/GNSS cleanup and Flipper stop evidence passed.
This is partial combined reception evidence, not successful combined lifecycle or
repeat acceptance. A subsequent direct-helper diagnostic, outside the host
recording pipeline, failed before reaching running state or Pause/Resume. Its
protocol reported MCU timeout counts 1, 2 and 3, two reconnect attempts, and a
final cleanup acknowledgement; the child exited with code 1 and was reaped
without a termination request. No observations were received. This reproduces a
receiver startup failure without the host pipeline, but does not identify the
firmware, USB or driver root cause or prove the earlier combined failure had the
same cause.

Private experimental helpers then tested bounded firmware reload and more precise
failure reporting. The retained evidence located the timeout at MCU command 12,
sequence 1, during radio initialization: first with the existing firmware image,
then after completed reloads. A separate upstream-backed USB DMA initialization
pulse did not resolve that failure. That candidate also contained the experimental
reload policy, so its result does not isolate the DMA change alone. These helpers
received no observations, exited with code 1 and were reaped without forced
termination. Their qualified producer cleanup acknowledgements are not independent
physical verification. The installed helper remains unchanged; neither recovery
nor combined acceptance is established, and the speculative reload policy is not
justified for integration by these results. A user-confirmed power cycle followed
by a fresh-topology check with the original helper is the next comparison; it has
not yet been performed.

Native WiFi address redaction and native BLE initialization timeout remain
unresolved; current permission approval and diagnosis are incomplete. The M5
transport opened at the configured baud but accepted no firmware records during
its 30-second check. That does not establish zero raw UART bytes or current
firmware identity. Its production serial path and dependencies match an earlier
successful run; no reset, flash or firmware conclusion follows from this result.

RF loss remains unknown beyond reported counters, and capture clocks remain
unvalidated. GNSS describes the receiver rig: Orbic associates it at host-source
ingress, other sources at host processing time. Neither association establishes
synchronized RF capture time or transmitter position. These bounded checks do not
complete full-rig GUI, recovery, endurance, metadata-completeness or export
acceptance.

## Earlier preview and firmware checkpoints

The following artifact-specific results are historical; they do not supersede
the unresolved current checks above.

The earlier canonical preview contained reviewed backend `041c215` and GUI `b7a7c7a`.
The completed rollout preserved existing recordings and settings, retained the
previous applications and database backup, and launched one GUI with an idle
backend. No capture was started during installation. The user subsequently
confirmed that the new preview connected and opened a saved recording. Live
selection and native/cellular recording controls on this build remain pending.

Earlier, two consecutive native WiFi/BLE recordings on backend `d8ad552` and GUI
`946d3c0` established actual GUI-control evidence:
user validation/first Start, accessibility-driven Pause/Resume and second Start,
and user-confirmed Finish actions. Both runs finished and the second saved view
was manually confirmed visible and responsive. The original duration targets
were exceeded and an automated Finish-confirmation attempt failed; those limits
remain explicit below. This is native-only GUI evidence, not full-rig GUI acceptance.

The live-selection correction is merged in
[#326](https://github.com/dougborg/AirHound/pull/326). Merging that source does not
install a new preview or establish actual-window acceptance. A separately reviewed
matched preview combines the selection correction with the experimental cellular
backend and thin source controls. Isolated packaged startup and regression checks
passed before installation; actual-window checks remain separate.
Storage recovery source is tracked in
[#327](https://github.com/dougborg/AirHound/pull/327), and the cellular integration
in [#328](https://github.com/dougborg/AirHound/pull/328); neither source PR is merged
at this checkpoint.

After renewed user permission approval, the then-installed `07c7142` backend received
321 WiFi and 1,273 BLE observations in a finished 20.135618-second native check.
All prior recordings and saved setups were preserved. This verifies reception on
that signed backend, not native GUI capture controls; the earlier failed
attempt remains retained.

The completion-capable Flipper producer `c7e72ae` passed a private normal
Pause/Resume/Finish run with host `306d24a` (129 packets), then a paused-host
watchdog test with corrected host `58239fa`. The latter correctly left the
recording failed while retaining backend-validated stop completion. A subsequent
CatSniffer/ALFA/Flipper session with managed GPS finished with 3,106 observations
and 2,957 fresh receiver-location associations. Its original harness rejected a
valid Cat packet classification; independent saved-evidence revalidation passed
without recapturing. A later active-host suspension with host `07c7142` retained
147 packets and backend-validated producer stop completion, but strict fault
acceptance failed because the host reported eight output drops. Physical USB
loss/reconnect remains untested, and producer completion does not prove physical
RF silence. Earlier acquisition, drain and watchdog failures remain below.
The Flipper live-source support remains included in the newer `d8ad552` backend
described below. The native-only GUI evidence above does not establish Flipper
or full-rig GUI acceptance.

The M5 now runs verified `3597e59` / `0.2.0`, application `933fac`, with
the reviewed HCI read-fairness change in
[#321](https://github.com/dougborg/AirHound/pull/321). Its ten-minute observer
retained 131,291 BLE and 2,853 WiFi reports, complete periodic health, and zero
sampled scan/output losses, UART timeouts or completed overruns. The original
strict verdict remains failed: a 22,703µs writer poll gap exceeded the historical
20ms target, and recovered memory minima crossed earlier-revision references.
A separate engineering review supports bounded experimental follow-up: the
current service budgets were met, and both memory samplers repeatedly returned
to 3,448 bytes after minima of 3,348 and 3,316 bytes. This resolves those specific
comparisons for further testing; it does not rewrite the failed receipt, establish
a safe heap reserve, rule out a leak, or prove arbitrary-density endurance. The
uncapped upstream HCI queue remains a resource risk. A subsequent 32.93-second
same-boot production-backend lifecycle passed under that bounded experimental
contract, retaining both media through Pause/Resume/Finish with reported counters
unchanged. Intentional paused discards are separate from loss; Pause controls host
ingestion and does not establish physical RF silence.

The prior `5c3d9eb` image remains available for rollback. Its fresh ten-minute observer
received 93,127 BLE and 2,585 WiFi reports, with 19 complete periodic-health
samples, no printed fault and zero sampled scan/output/timeout/overrun counters.
Strict acceptance nevertheless remained **review required**: internal free-memory
samples moved from 3,640 to a recurring 3,576-byte plateau without recovering the
initial baseline. That observation is neither leak proof nor safe-headroom proof.

A separate ten-minute continuation without a reset received 129,829 BLE and
2,934 WiFi reports, 20 periodic-health samples and repeated recovery to 3,576
bytes. External free memory stayed constant. Output/timeout/overrun counters
remained zero, but 16 scan drops and a maximum writer poll gap of 23,006µs failed
its runtime checks. Both receipts remain failed/nonaccepted; cleanup and default
data preservation passed. These older failures are not superseded by the newer
bounded lifecycle result. Earlier `96b19ae`, `3fbc1a0`, `34678ec`
and `e3de1ad` failures remain historical evidence, not overwritten successes.
Earlier BLE-only and zero-input failures remain below,
tracked with the current runtime work in
[#317](https://github.com/dougborg/AirHound/issues/317),
[#320](https://github.com/dougborg/AirHound/issues/320) and
[#175](https://github.com/dougborg/AirHound/issues/175).
Physical CatSniffer unplug/replug, physical USB transport loss, full-rig GUI
controls and longer-duration recovery checks remain open. Bounded host burst handling after
the eight output drops is tracked in
[#312](https://github.com/dougborg/AirHound/issues/312), separately from the
validated watchdog stop completion and original strict acceptance failure.
A later approximately 62-second backend-controlled check included native WiFi/BLE, M5,
CatSniffer, ALFA and Flipper/AWOK with managed GNSS. It completed Start/Pause/
Resume/Pause/Finish and retained attributed observations from every receiver.
The original receipt remains failed because its saved-data validator compared a
runtime session identifier with a storage UUID. A separate source-backed offline
correction passed the retained evidence without another capture: durable/shared
history matched, prior records were preserved and cleanup was verified. This is
bounded experimental integration evidence, not actual full-rig GUI, physical
USB recovery, RF-losslessness or endurance acceptance. Native/M5 pause remains
host-ingestion scope, and receiver-location association does not synchronize
capture clocks. The merged
[#316](https://github.com/dougborg/AirHound/pull/316) regression verifies consecutive
recordings and live/saved history through the model and a private real backend;
it is separate from the native-only actual GUI evidence above.

The Orbic now has the reviewed experimental `7de225d` Rayhunter `0.13.0`
prototype installed, using the standard symbol-stripped `872ae292` artifact.
A post-reboot read-only probe found the expected executable/config/init and a
running daemon. The deployment receipt nevertheless remains **failed**: its boot
readiness parser encountered a transient process-file error after the swap and
single reboot. A separate read-only postboot verification subsequently passed:
expected full credentials, installed metadata, original recording preservation and resumed
recording growth were verified, along with the loopback-only raw listener and
owned-forward cleanup. The original failed receipt remains unchanged.
A separate private AirHound source lifecycle subsequently passed.
That 5.99-second private test retained two raw frames and six partial LTE
observations, three on each side of Pause/Resume, with an explicit unknown-size
subscription gap. All 19 records were available through the shared history client;
Finish, decoder cleanup, forward cleanup and default-data preservation passed.
No complete cellular identity was observed. GNSS was not configured, capture
clocks remain unvalidated, and this is not installed-GUI or endurance acceptance.
A separate 98.72-second private source check with managed GNSS then passed:
423 LTE observations retained fresh receiver-location snapshots across both
connection generations (183 before Pause, 240 after Resume), with maximum fix or
host age of 1,049ms. It preserved 328 raw frames and all 948 shared-client/durable
records. There were 216 complete-identity observations across 39 EARFCN/PCI pairs;
these are neither unique-identity counts nor physical tower counts. Association
is at host-source ingress, not synchronized RF capture time or transmitter
position. The explicit subscription gap, owned-process/forward/GNSS cleanup and
default preservation passed. No upload, installed-GUI or endurance acceptance is
implied. A later private check using backend-owned ADB forwarding also passed
Start/Pause/Resume/Finish with fresh GNSS associations, retained raw-parent
provenance and matching live/saved history. Independent audit verified exact
owned-forward cleanup and preservation of existing data. A separate intentional
termination of one owned decoder exercised a new helper/subscription generation,
an explicit unknown-size transport gap and clean Finish. This establishes bounded
helper/subscription recovery, not physical USB reconnection or installed-GUI
acceptance. The preceding official-version runtime evidence remains below.

The separate
[raw-feed fork](https://github.com/dougborg/rayhunter/pull/1) now has a bounded
live transport pass: both raw-disabled and raw-enabled phases completed, their
recordings grew by 15,428 and 43,364 bytes respectively, and both finalized gzip
files passed integrity checks. A 27.05-second stream probe received 73 frames /
63,699 bytes with no observed sequence gaps; third-client HTTP 429 limiting and
reconnection checks passed. The runtime lasted 116.84 seconds, followed by 0.32
seconds of diagnostic cleanup. Official full-capability recording was restored,
all 62 original immutable files were preserved, and resumed official recording
growth was verified. No installed files were replaced; the probe did not save
raw stream payloads.

A later bounded sample was retained for local offline analysis. It contained 63
frames and 557 valid HDLC units with no observed sequence discontinuity. Decoding
found 23 complete operator-specific PLMN/TAC/ECI identities across 17 radio pairs;
these are not 23 proven physical towers. There was no contemporaneous observer
GNSS position, modem timestamps did not provide valid collection UTC, and no
time-qualified identity/measurement join was established. Consequently **zero
rows were upload-eligible**. No upload or Kismet replay occurred. Official
recording was restored and original files preserved after this sample as well.

The earlier failed attempt remains historical: only its raw-disabled phase ran,
with 25,306 bytes of observed growth and a valid finalized 25,592-byte gzip. Its
harness failed on a retained ADB output pipe and BusyBox `wget` handling of a
legitimate HTTP 202 response. Subsequent cleanup removed only two exact obsolete
executable copies, preserving the other 43 staged files. The later pass does not
rewrite that failure. Bounded raw-feed transport validation does not establish
RF completeness, endurance, fault recovery or AirHound cellular-source integration.
RF loss remains unknown. Those experimental limits remain in
[#293](https://github.com/dougborg/AirHound/issues/293), outside current rig acceptance.

The matrices below retain earlier successes and failures with their build and
test scope; they do not imply that every tested device is currently attached or
enabled.

On 2026-11-23 UTC, clean candidate `fc3a556` passed one explicit u-blox
`IdentifyDevice` request through the production Rust backend in a private service.
The receiver reported firmware `SPG 3.01`, software `ROM CORE 3.01 (107888)`,
hardware `00080000` and protocol `18.00`, with a timestamp inside the actual
request. No `MOD` field was reported, so model remained unknown; compatibility
also remained unknown and reception remained `not_tested`. No capture started; the private service
exited cleanly, the serial port and shared lease were released, and the installed
service, saved data and setups were preserved. This establishes the macOS backend
identification path for [#309](https://github.com/dougborg/AirHound/issues/309),
not GPS reception or native button acceptance. The explicit identification action
introduced in `07c7142` remains included in the newer desktop delivery; its native
button remains unaccepted on the installed build.

## Current preview delivery

The installed backend is now clean source `d8ad552`, including the reviewed
storage-full recovery correction. The canonical outer GUI remains `07c7142`,
and the running Counter Preview GUI remains `946d3c0`; neither GUI was rebuilt
for this backend rollout. After disk exhaustion left a recording without
its durable terminal update, an authorized maintenance rollout retained the old
application and backups, preserved all existing observation rows, sources, saved
requests and setups, and repaired the affected run's terminal state and transition.
Independent audit verified the signed installed artifact, database integrity,
preserved profiles/preferences/helper bundle, and an idle new service with no
pending storage recovery. Subsequent actual GUI tests used this same backend and one unchanged native plan.
The first run exercised Start, settled Pause, Resume with both media progressing,
and Finish; the second Start created a distinct recording and both media were
retained again. Live second-run rows were inspected, and the user explicitly
confirmed the saved second-run rows were visible and responsive. Independent
read-only audit verified every prior row and saved setup remained unchanged.

The first/second runs lasted 668.302444/76.407912 seconds, exceeding their prepared
60/30-second targets. Automated Finish opened the confirmation but did not complete
it; the user's later confirmation was independently corroborated in durable state.
No capture-control API substituted for these GUI actions. First saved-view visual
proof, complete accessibility coverage and full-rig GUI acceptance remain open.
The live-selection change originating at `8ba1e90` is merged in #326 and included
in the subsequently installed `b7a7c7a` preview. Its actual-window acceptance
remains pending. Earlier failed window-acquisition attempts did not change the app.

### Earlier preview and native reception evidence

The earlier reviewed desktop preview was built from clean source `07c7142`, whose
full source tree matches merged main `e36c5b8`. It includes the macOS-only explicit
u-blox identification action and queried-version snapshot UI from
[#310](https://github.com/dougborg/AirHound/pull/310). Identification does not
establish a GPS fix, reception or receiver compatibility; an unreported module
model remains unknown.

This delivery retains the host integration from
[#299](https://github.com/dougborg/AirHound/pull/299), compatible with the separately
installed companion from [#298](https://github.com/dougborg/AirHound/pull/298),
and the native integration tests from
[#306](https://github.com/dougborg/AirHound/pull/306). The prior `aa472a0` rollout
and its narrower acceptance evidence remain historical results.

The preview rollout preserved existing recordings, saved setups and settings.
Reviewed checks covered signed application startup, saved-data compatibility and
restoration preparation. These checks establish delivery and preservation, not
new hardware reception or a live downgrade. The rollout did not flash device
firmware or start capture.

A subsequent bounded native-only check on installed `07c7142` failed after
20.129466 seconds with no observations. WiFi reported
`addresses_redacted_check_location_permission`, pointing to a Location-access
check; Bluetooth adapter initialization timed out, with the underlying cause still
unknown. The failed recording was retained, existing recordings and saved setups
were preserved, and the same service returned to idle. This failed result remains
unchanged; it is not permission or reception acceptance.

On 2026-11-23 UTC, after the user approved more permissions, one separately
reviewed retry on the same signed `07c7142` backend finished in 20.135618 seconds:
321 WiFi and 1,273 BLE observations, 1,599 total records, and zero invalid source
associations. Independent checks verified database integrity and exact preservation
of every prior row across all six tables and all saved profile-store files. The
same service returned to idle; the earlier failed recording was retained.

A separate runnable GUI built from `946d3c0` was delivered with the exact existing
signed `07c7142` backend preserved byte-for-byte. It includes the reported Flipper
loss-counter presentation fix. The backend stayed running, and the older GUI was
left running to retain any RAM-only draft. The user subsequently confirmed that
GUI windows were visible; an empty
accessibility-window inventory was not proof that no window existed. Launch and
visible-window confirmation do not establish capture-control acceptance.

At that earlier delivery checkpoint, actual GUI controls remained unaccepted.
The later native-only control and saved-view evidence is described above;
Identify/Load and external-rig controls retain separate acceptance gaps. Earlier
`33a5e93` reception and private Flipper/combined results retain their artifact scope.

### M5 revalidation before the firmware update

On 2026-11-23 UTC, the reconnected M5 was tested through a private `07c7142`
backend at 460800 baud. The first attempt retained 67 WiFi observations but no
BLE observations or device-status report in 12.225539 seconds; its acceptance
failed before Pause/Resume. The 12-second identity gate was shorter than the
firmware's documented 30-second reporting interval, so absent identity in that
window was inconclusive. The zero BLE count remains actual and unexplained.
The original failed acceptance and its cleanly finished recording were retained.

A reviewed correction allowed 35 seconds for the unchanged identity/both-media
gate and a 70-second independent private-process deadline. The single corrected
attempt finished in 18.683479 seconds with 86 WiFi and 24 BLE observations in
130 records. Actual device status reported AirHound `0.1.1` on `m5stickc_plus2`.
Host Pause stayed quiet for 2.0357155 seconds; both media advanced after Resume,
with the same connection and sampled boot generation, then Finish released the
port and shared lease. Twelve observations were deliberately discarded while
host ingestion was paused; the autonomous device radios were not commanded off.

Reported host drops, malformed/oversized records and reconnects were zero. One
producer sample reported nine cumulative scan drops since boot, with unknown
timing; output drops, BLE output drops and serialization errors were zero.
These counters do not establish zero RF loss. Independent checks verified source,
clock and identity provenance, database integrity, clean private-service exit and
unchanged default-service data and saved setups. This is individual M5 acceptance,
not the complete current rig, physical recovery, endurance or GUI acceptance.

### M5 firmware update and continuity gap — 2026-11-23 UTC

A complete 8 MiB flash backup was read and checked against a same-session device
digest, with a second verified copy and an application-sector rollback image
preserved. The old application, bootloader and partition bytes matched the
historical `7739926` artifact, closing the old build-provenance gap. The first
backup attempt had failed before reading or writing flash because the procedure
omitted the tool's required flash-attach step; that failure was retained and the
corrected procedure was independently reviewed before the successful read.

The selected `0.2.0` application came from official CI source `07c7142`, with
firmware inputs equivalent to the reviewed current source. Its 943,728-byte
application image was written only at the existing application offset. Full-flash
device digest verification matched the reconstructed expected image, including
the erased-sector tail, unchanged bootloader, partition table, NVS and PHY data.
The linked stack reservation was 7,292 bytes, above the 7,168-byte build gate;
this is not a runtime stack high-water measurement. Rollback artifacts and a
reviewed restore procedure are prepared; an actual rollback was not exercised.

One 180.170-second boot observation reported `0.2.0` / `m5stickc_plus2`, one boot,
1,395 WiFi and 90 BLE observations, successful 2 MiB PSRAM initialization, and five
periodic samples with stable internal free heap (3,672 bytes) and external free
memory (2,068,472 bytes). All four sampled producer drop/error counters were zero;
no panic or error was observed. These are bounded samples, not an endurance or
zero-RF-loss claim. This earlier boot receipt did not establish physical
button/display behavior or audible buzzer output.

The subsequent private recording on the same boot retained 234 WiFi observations
and no BLE observations in 251 records over 35.262374 seconds. Actual status at
uptime 301 seconds confirmed the expected version and board, with zero reported
producer and host loss/error counters. The strict both-media gate failed; Pause
and Resume were not attempted. Receipt-owned Finish, private-service exit,
database integrity, port/lease release and default-data preservation passed. The
failed acceptance remains unchanged.

The retained boot stream's last BLE report was at device time 109.260 seconds,
while WiFi continued through 179.606 seconds. The pinned legacy BLE library enables
controller duplicate filtering, and firmware retains that scan session indefinitely;
the same configuration was present in the old image. This is a concrete source
finding consistent with the observed pattern, not proof that the controller
stalled or that ambient RF was quiet. The correction and continued-report/lifecycle
validation are tracked in [#317](https://github.com/dougborg/AirHound/issues/317).
The reviewed fix in [#318](https://github.com/dougborg/AirHound/pull/318) explicitly
disables controller duplicate filtering after scan startup and requires command
acknowledgment. Its first target build failed the unchanged stack-reservation
gate. Follow-up `3baaacc` reuses async storage across startup/configuration. Its
M5 and XIAO target builds passed; the M5 linked stack reservation is 7,316 bytes,
above the unchanged 7,168-byte threshold. This is not a runtime stack high-water
measurement. The audited application was subsequently installed and verified;
the bootloader, partition table, NVS, PHY and all other flash bytes were preserved.
The preceding application and rollback material remain available; no rollback was
needed for this installation.

The corrected image passed a 240.097-second serial observation: 37,244 BLE and
1,430 WiFi reports, with 56 advertisers present in both early and late intervals.
Both final 30-second intervals contained both media. Seven dedicated memory
samples reported 3,448 bytes internal and 2,068,472 bytes external free; separate
status samples reported 3,348–3,448 internal free bytes. All seven stream-statistics
samples had zero scan/output/BLE-output drops and serialization errors. These
sampled counters do not establish RF losslessness. Button events were logged
while the observer was running, and the user temporarily reported working buttons;
that does not establish reliable operation after the observer closes.

After close, the user reported unresponsive buttons again. The subsequent
production-reader attempt failed after 35.220412 seconds with no device input:
no status, uptime, WiFi or BLE. Its 13 durable records were host-side records only.
Pause/Resume were not attempted. Owned Finish, private-service exit, port release
and preservation checks passed. This is a distinct failure from the earlier
BLE-only result, not evidence of quiet RF.

A separate 35.072-second diagnostic deasserted DTR/RTS before opening, without a
deliberate reset pulse or UART writes. It produced a fresh boot, 6,098 BLE and 159
WiFi reports, and status uptime 31 seconds. Its one stream-statistics sample had
four scan drops and zero output/BLE-output drops or serialization errors. Owned-fd
snapshots showed deasserted DTR/RTS and enabled `HUPCL` after open and before close.
The user did not confirm button recovery and reported continued unresponsiveness.
These results motivate a control-line investigation; they do not prove the
physical reset-line state or a fixed firmware/UI fault.

The scoped host candidate `14d6085` clears and verifies Unix close-time hangup,
restores the configured baud through the platform serial API, and atomically
deasserts/verifies DTR/RTS before ingestion. Fourteen focused tests and independent
review passed, including macOS custom-baud handling, unsupported-control refusal,
and close-before-lease cleanup. Its first hardware opening test then failed:
35.099607 seconds, 13 host-side records and no device input, status, uptime, WiFi
or BLE. Pause/Resume and the second stage were not attempted; no reset or retry
followed. Owned Finish, private exit, port/lease release, database integrity and
default-data preservation passed. The recording was finished cleanly, but the
acceptance verdict remains failed. This policy is not a proven reception or
button fix and has not replaced the installed backend. Passive discovery and
other receiver transports are unchanged. Opening may still reset the board;
Pause/Resume must not toggle lines. At that stage, lifecycle, physical buttons and
full-rig acceptance remained pending under
[#175](https://github.com/dougborg/AirHound/issues/175) and
[#269](https://github.com/dougborg/AirHound/issues/269).

<a id="current-m5-uart-correction--2026-11-23-utc"></a>

### M5 UART correction history — 2026-11-23 UTC

A subsequent controlled-reset diagnostic on `3baaacc` received both media, then
captured an explicit controller assertion and CPU exception while the reader
remained open. Completion of that diagnostic was not runtime acceptance; the
original raw panic and failed lifecycle evidence remain retained under
[#320](https://github.com/dougborg/AirHound/issues/320).

The reviewed `96b19ae` UART-output correction was then installed from official
M5 target CI. The 950,032-byte application (SHA-256 prefix `d7e383a0`) was written
only at the existing application offset. Full-device digest verification matched
the expected image and preserved all bytes outside the 950,272-byte erase span.
Two verified copies of the previous complete image and its exact application
sectors remain available for rollback. The linked stack reservation is 7,276
bytes against the unchanged 7,168-byte gate; runtime stack high-water is unknown.

| Earlier `96b19ae` observation | Actual result |
| --- | --- |
| Duration / boot / faults | 600.038997 seconds; one boot; no printed panic or assertion |
| Reception | 118,135 BLE and 2,569 WiFi reports; both media in 540–570 and 570–600 second windows; 42 advertisers seen both early and late |
| Periodic evidence | 14 Status and nine StreamStats reports instead of at least 19 each; 19 memory and 19 serial-output samples |
| Latest sampled counters | 30 output drops, including four diagnostic-log drops; 26 scan drops; BLE-output drops, serialization, formatting and UART-write errors zero |
| Memory | Dedicated internal samples 3,396–3,448 bytes; Status minimum 3,368; external samples constant at 2,068,472 bytes |
| Physical controls | User confirmed both buttons and quiet buzzer during capture, then both buttons still working after close without reset/unplug |

The original acceptance verdict remains **failed** for incomplete periodic
reports, reported output/log loss and nonconstant internal-memory samples. The
52-byte fluctuation is not by itself evidence of a leak. Diagnostic-log drops
are included in output drops, not an additional loss count; cumulative samples
do not establish unsampled final totals or RF loss. Reader cleanup and default
data preservation passed. No current-image host lifecycle or full-rig run followed.
The `3fbc1a0` follow-up was subsequently installed with full-device digest and
rollback verification. Its actual 600.061729-second observation remained **failed**:

| Installed `3fbc1a0` observation | Actual result |
| --- | --- |
| Reception / faults | 107,168 BLE and 2,613 WiFi reports; one boot; no printed panic/assertion; both final 30-second windows received both media; 25 advertisers seen early and late |
| Periodic evidence | 17 Status reports; 19 each of StreamStats, dedicated memory, serial-output and observed-address reports; 16 WiFi diagnostic reports |
| Latest sampled counters | Seven output drops including two log drops; six scan drops; other reported producer error/drop counters zero |
| Memory | Dedicated internal minimum 3,364 bytes, below the immutable prior 3,396-byte reference; sampled recovery criterion unmet; Status minimum 3,368 with insufficient coverage; external free constant at 2,068,472 bytes |
| Preservation / scope | Default data unchanged, owned reader exited and port unowned; no current-image host lifecycle/full-rig acceptance |

The final raw line was an incomplete BLE JSON record at the observation cutoff;
it was not counted, and independent review found no malformed interior JSON.
The original failed receipt remains unchanged. Output/log counts are overlapping
aggregate/subset counters, not additive loss totals, and RF loss is unknown.
At that checkpoint, `34678ec` had passed source, portable tests, target builds
and image review only, including an 8,012-byte linked stack reservation against
the unchanged 7,168-byte gate and a 957,424-byte application. Its enlarged
958,464-byte rollback span was preserved. It was subsequently installed, but its observer stalled
after 218 BLE and one WiFi report and failed the ten-minute acceptance. Its cause
was not proven by silence alone. The subsequent `e3de1ad` recovery/display image
ran continuously for ten minutes with 142,470 BLE and 3,113 WiFi reports, but four
UART timeouts (three detection records and one BLE record) failed strict loss
acceptance. The later `5c3d9eb` results and current `3597e59` reviewed disposition are
scoped above; none of these follow-ups rewrites the earlier failures.

## Provenance and privacy

Baseline desktop code: `67eab20`; executable was the embedded helper in the local
macOS app build. M5 ingestion used the accompanying `airhound_serial` change,
built with stable Rust. ALFA testing used the multi-adapter `mt7610u-lab` build
with canonical selector support and firmware SHA-256
`538d08c08f8fb5aa05cacf34e49aeb307e8b2dc094407fc655fbf3580c893953`.
The repository's older local ALFA executable lacked those commands and was not
used. CatSniffer used the documented Python Sniffle helper and Sniffle module.
The later GNSS/session integration tests used production source `018eea9` from
[#276](https://github.com/dougborg/AirHound/pull/276); private summaries record the
binary SHA-256, service configuration and database checks.

The later 20-second ALFA metadata test used host source `8180cabc` and helper
source `f292753` (the difference between those source snapshots is documentation).
The tested helper reported package 0.1.0 and clean source revision `f292753`;
its executable SHA-256 was
`84a8d071145d46c8d5a3ad13a45a3cfd150d3b9e67ef3a9bd78ba8e4ce1e8561`.
The supplied firmware hash remained the pinned value above. That run reused an
already running MCU, so its firmware load state was `running_image_unverified`:
the supplied file's header/hash is not proof of the running MCU image.
The host executable hash was
`dd5dfd6f601bec4d9d79ea1cc7fcfb67a7a097208a5f6cf8c35e6b9c1ea6b1f0`.

Managed GPS acceptance used the session-owned, foreground `gpsd -N -b -n`
lifecycle: this is a read-only host daemon, not firmware flashed onto the GPS.
The earlier individual RF tests predate shared-serial-lease hardening. The later
external combined acceptance below used clean assembled source `d7be542`, backend
SHA-256 `97e144c1d98f84dda6cfc1913d6fc63193327f860c0cff80a4772ec1aac507bf`,
and immutable helper bundle
`63df7145713d571b77cd8e6de60f5b5124ae452eb3829f766b26ae40e2524189`.
The bundle retains the ALFA executable above and the shared-lease Sniffle helper.
This was a private external-only service, not the installed GUI or native radios.

Raw observations, SQLite recordings, exact local endpoints, test plans, tool logs
and permission screenshots remain private. This report contains aggregate counts
and owned-device identities only. An example USB/serial path is not a portable
configuration; rediscover the current endpoint and select it explicitly.

## Individual devices

| Device / role | Observed identity and endpoint | Recorded evidence | Limit / next check |
| --- | --- | --- | --- |
| Native Bluetooth | CoreBluetooth, OS-managed | Two finished native GUI recordings on `d8ad552` backend / `946d3c0` GUI retained BLE; first run also exercised Pause/Resume. Earlier `07c7142`/`33a5e93` evidence remains below | Mixed user/accessibility controls, duration-target overruns retained; no full-rig or RF-losslessness claim. OS determines adapter/PHY; USB dongles do not become separate CoreBluetooth receivers |
| Native WiFi | CoreWLAN, OS interface | Both consecutive native GUI recordings on `d8ad552` / `946d3c0` retained WiFi; second saved view manually confirmed responsive | Earlier redacted-address failures retained. Permissions remain specific to running identity; actual native control evidence does not establish full-rig acceptance |
| CatSniffer 3.2 | RP2040 `2e8a:00c0`, USB CDC; reported Sniffle 1.11.0/API 0 | 30-second run: 2,563 packet observations; clean finish, zero reported host drops/reconnects | Channel 37/1M test; no new Coded/extended acceptance claim. A later explicit identity probe and reuse of active-owner metadata also passed |
| M5StickC Plus2 | WCH `1a86:55d4`, UART460800; installed `3597e59` / AirHound `0.2.0`, application `933fac` | Ten-minute observation retained 131,291 BLE + 2,853 WiFi, full health and zero sampled scan/output/timeouts; original strict failure preserved | Separate review supports bounded follow-up despite recovered cross-revision memory minima and obsolete 20ms poll-gap target; not safe-reserve/leak-free/endurance proof. Same-boot backend lifecycle and bounded combined saved-evidence checks passed under the reviewed experimental contract; actual full-rig GUI, physical recovery and endurance remain open. Prior failures remain under [#320](https://github.com/dougborg/AirHound/issues/320), [#317](https://github.com/dougborg/AirHound/issues/317), [#175](https://github.com/dougborg/AirHound/issues/175); RF loss unknown |
| ALFA AWUS036ACHM | MT7610U `0e8d:7610`; explicit USB topology selector; ASIC `0x76100002` | First capture hit MCU command 12 timeout. After physical reconnect: 10 seconds on channel 1, 740 beacons, 1,600 frames/1,607 transfers, 7 malformed, cleanup verified. Later 20-second metadata run retained 1,259 observations, all attributed to its configured source; clean finish and zero reported host/producer drops or reconnects | Actual helper build reported; supplied image retained separately. Five running statuses correctly said running image unverified because the MCU was reused; stopped status cleared firmware. Short success is not an endurance claim; signal calibration remains limited |
| u-blox GNSS | `1546:01a8`, USB CDC; explicit MON-VER query reported firmware SPG 3.01, software ROM CORE 3.01 (107888), hardware 00080000 and protocol 18.00 | Candidate `fc3a556` passed one production Rust identification request with preservation and cleanup verified. Earlier 60-second CatSniffer/GPSD session: all 4,520 BLE packets carried durable GPS associations; fix age 16–1,020ms, host age 0–1,004ms | Module model unknown: no MOD field. Query does not establish compatibility or reception. gpsd 3.27.5/protocol 16.1 is host software, separate from receiver firmware. Identification is macOS-only and retained in the current desktop delivery; native button acceptance remains open |
| Flipper Zero | STM32 `0483:5740`, USB CDC; Momentum `mntm-012`, commit `e1784e74`, API 87.1 | Completion-capable producer passed UART-free startup, normal Pause/Resume, one paused-host watchdog case, and concurrent Cat/ALFA/GPS reception | FAP build identity is separate from Flipper firmware and AWOK identity. Active-host suspension retained producer stop completion but failed strict acceptance with eight host output drops; physical USB loss/reconnect, endurance and actual GUI controls remain open. Earlier failures remain scoped to their artifacts |
| AWOK Dual Touch v3 | No directly attached CP2102 endpoint; Flipper GPIO USART route | Independent GPIO `info` reported Marauder 1.21.0/Dev Board Pro; diagnostic import retained 85 packets. Latest external combined run retained 728 live packets across two Flipper capture generations | Prior 63- and 65-packet attempts failed before Resume. The bridge Hello does not establish downstream firmware, assigned channel, RSSI or RF loss; literal stop acknowledgments do not prove physical RF silence |
| Orbic / Rayhunter | Experimental Rayhunter `0.13.0` source `7de225d`, stripped artifact `872ae292`, installed; separate postboot verification passed, original deployment readiness failure retained | Private source lifecycle passed without GPS, followed by a 98.72-second managed-GNSS check: 423 located LTE observations, 328 retained raw frames, 948 durable/shared-client records, explicit Pause/Resume gap and clean cleanup | Host-ingress receiver location only; no RF-clock synchronization, transmitter position, upload, installed-GUI or endurance acceptance. 216 complete-identity observations across 39 EARFCN/PCI pairs are not unique-tower counts. RF completeness unknown; [#293](https://github.com/dougborg/AirHound/issues/293) tracks integration |
| Nordic BLE sniffer | `1915:522a`, USB CDC, nRF Sniffer product descriptor; historical explicit REQ_VERSION on 2026-11-21 reported firmware 4.1.1 / UART protocol 3 | A bounded query and subsequent read-only window observed an already-streaming advertising feed; prior scan configuration and queued reports were unknown ([#188](https://github.com/dougborg/AirHound/issues/188)) | Current discovery is descriptor-only; current firmware remains unverified. No live AirHound source integration; historical reads do not establish capture rate, RF loss, extended/Coded support or a verified board model |
| CSR-compatible Bluetooth dongle | `0a12:0001`, CSR8510A10 product descriptor | Recognized prototype/research target only | No verified macOS live USB-HCI path; product name does not establish genuine silicon or capabilities |

In the earlier `0.1.1` tests, M5 internal free heap was about 3.6 KiB; its startup diagnostic confirmed
2 MiB PSRAM with about 2 MiB free external memory. Neither value describes total free
memory by itself. The serial test's reported uptime progressed 61→91→121 seconds
through pause/resume, with one connection and one boot generation. Earlier Python
monitor opens reset the device despite DTR/RTS being held false; do not promise
that opening the port is nondisruptive. In the earlier 66-second M5 run, the
512 stored records included 407 WiFi and 71 BLE observations. Its eight-second
host Pause discarded 47 observations with none recorded during Pause; reported
host errors/drops and producer counters were zero in that historical run. Those
values do not replace the newer cumulative producer-drop report above.

## Combined sessions

| Configuration | Result | Interpretation |
| --- | --- | --- |
| CatSniffer + GPSD, 60 seconds | 4,520 BLE packets, all 4,520 geotagged, finished; host drops/reconnects 0 | Explicit receiver-location association persisted; Sniffle 1.11.0/API 0 and gpsd 3.27.5/API 16.1 reported by their actual producers |
| CatSniffer + GPSD provider loss, 30 seconds | 2,441 BLE packets, 842 geotagged; 1,476 packets retained after the one-second disconnect guard, none geotagged | Health changed fix → disconnected and daemon identity cleared; no stale coordinate association after the guard, no invalid associations, clean finish |
| CatSniffer + managed GPSD, 20 seconds | 1,356 BLE packets; 1,346 had fresh receiver/rig location, ten startup packets correctly unlocated; finished | Setup save/load and owned daemon startup/finish passed. gpsd 3.27.5/protocol 16.1 and Sniffle 1.11.0/API 0 reported; daemon/private service exited and endpoints released. Native form remains to be checked in the actual final GUI |
| Assembled M5 + CatSniffer + ALFA + managed GPS, 65.72 seconds | 6,191 observations: M5 467 WiFi + 26 BLE, Cat 2,693, ALFA 3,005; 6,062 fresh receiver-location associations | Pause/resume, M5 connection/boot continuity, one owned Cat helper failure and bounded recovery, and clean finish passed. All configured ALFA channels 1/6/11 received observations |
| Same saved setup after backend restart, 30.09 seconds | 3,475 observations: M5 263 WiFi + 15 BLE, Cat 1,646, ALFA 1,551; 3,326 fresh receiver-location associations | Saved plan reloaded unchanged, actual producer identities verified again, all three ALFA channels received observations, clean finish |
| Actual GUI-launched service, bounded native WiFi + BLE attempt | Zero observations; **failed** terminal state | GUI Start Local Service launch and authenticated connection were verified. CoreWLAN reported redacted addresses; CoreBluetooth initialization timed out. The test recording was stopped, the service stayed running, and existing recordings/profiles were preserved |
| Same installed service after permission approval, native WiFi + BLE | 944 WiFi + 1,962 BLE observations; finished | Original harness rejected valid native metadata shapes; source-specific offline revalidation passed without rescanning |
| Same installed service, native WiFi + BLE + M5 + CatSniffer + ALFA + managed GPS, 45.27 seconds | 9,857 observations; 9,655 fresh receiver-location associations; finished | All five sources received; ALFA channels 1/6/11; zero invalid source/location associations. Backend-controlled acceptance; existing recordings/profiles preserved, external ports released, service remained running |
| Updated installed `33a5e93` service after permission approval, native WiFi + BLE, 20.196328 seconds | 483 WiFi + 1,233 BLE observations; 1,721 total records; finished | Both native scanners running, zero invalid source associations; nine prior recordings and saved setups preserved. Same signed backend and service throughout; no GUI capture-control claim |
| Then-installed `07c7142`, native WiFi + BLE after renewed permission approval, 20.135618 seconds | 321 WiFi + 1,273 BLE observations; 1,599 total records; finished | Zero invalid source associations; every prior database row and saved profile-store file preserved. Earlier failed attempt retained; same signed service stayed running. No GUI control or combined external-rig claim |
| Private Flipper `c7e72ae` / host `306d24a`, normal lifecycle, 8.984887 seconds | 129 packets: 65 in generation 1, 64 in generation 2; 377 records; finished | Quiet Pause for 1.207 seconds, explicit Resume, fresh Finish evidence 15 → 3 → 15; cleanup and default-service preservation passed |
| Same Flipper / host `58239fa`, paused-host watchdog | 67 packets, 212 records; recording correctly **failed**; fault acceptance passed | Exact private host suspended for 6.559710 seconds after quiet Pause. No later packets; final cause 3, evidence 15 and backend-derived completion true, zero known loss/unread input. This covers paused-host heartbeat expiry only |
| Same Flipper producer `c7e72ae` / host `07c7142`, active-host suspension | 147 durable packets, 303 records over 9.660146 seconds; recording **failed** and strict fault acceptance **failed** | Exact private host was suspended with SIGSTOP for 6.523048875 seconds while capture was active. Final cause 3, evidence 15 and backend-derived `stop_complete: true`; reported producer UART/RPC losses and unread input were zero, but eight host output drops failed the loss gate. Cleanup and default data preservation passed. Physical RF silence remains unverified; this was not physical USB loss/reconnect |
| Private CatSniffer + ALFA + Flipper + managed GPS, host `58239fa`, 27.544530 seconds | 3,106 observations: Cat 945, ALFA 1,433, Flipper 728; 4,183 records; 2,957 fresh receiver-location associations; finished | All sources quiet during Pause and received after Resume; ALFA 1/6/11; Flipper generations 370 + 358 with fresh Finish. Original harness false result retained; corrected offline validation and all-record shared-client pagination passed without recapture |
| Native BLE + CatSniffer, 45 seconds | 2,536 native BLE  + 2,961 Cat observations; 5,513 total records, finished | Concurrent BLE sources, attribution and orderly finish worked; Cat host drops/reconnects 0 |
| Native WiFi + native BLE + CatSniffer + ALFA, 45 seconds, separately permitted backend app | 987 native WiFi  + 3,193 Cat  + 2,497 ALFA observations; 6,706 total records; **failed** terminal state | The three receiving sources worked concurrently, but native BLE initialization timed out. Do not call this four-receiver acceptance |

ALFA's combined assignment was channels 1/6/11 with 500 ms dwell. Its reported
producer drops, host drops and reconnects were 0; Cat host drops/reconnects were 0.
Those counters do not measure all missed RF traffic. Original source IDs and
per-source ingress order are retained in each durable observation.

The two assembled external runs retained 9,666 observations in total. Every
observation had the expected configured receiver attribution; receiver-location
associations had zero invalid source/device/freshness relationships. SQLite
integrity checks passed. Startup observations without a fresh GPS fix remained
unlocated instead of inheriting a guessed location.

During the eight-second pause, no observations were stored after the two-second
drain guard. M5 retained its connection and boot generation and counted 70
intentionally discarded host-ingestion records. The device's radios continued.
The deliberately terminated Cat helper recovered through one supervised reconnect;
the other sources continued. Host-drop counters were zero for all three receivers;
ALFA's reported producer-drop counter was zero. M5 reported 40 cumulative scan
drops, unchanged across its three sampled producer reports; output drops and
serialization errors were zero. This does not establish zero RF loss or exclude
loss before the first producer report.

Both recordings finished, both private service processes exited zero without
forced cleanup, the GPS/helper children were gone, and all selected serial ports
were released. Actual identities were AirHound 0.1.1 on M5StickC Plus2,
Sniffle 1.11.0/API 0, ALFA helper `f292753`, and the reported gpsd host software.
The ALFA supplied-versus-running-image distinction was checked in both runs.

A preliminary 36-second attempt stopped on an overly strict harness expectation:
ALFA uses the healthy availability value `running`, while BLE/serial use
`available`. It finished and cleaned up normally. That failed-harness result is
retained separately and excluded from the accepted totals above; the corrected
check still requires every enabled scanner phase to be running.

The CoreBluetooth failure and CoreWLAN redaction occurred under different
permission identities. The user's permission panel showed the standalone test
backend enabled and three AirHound entries disabled; subsequent GUI permission
work must be evaluated using the actual running binary, not inferred from that
first matrix. Keep the active user's recording intact while validating fixes.

## Adversarial review and fault evidence

These are isolated software/PTY checks, not additional RF reception claims. No
physical receiver, installed preview or default recording was altered for them.

| Area | Reviewed source / evidence | Result |
| --- | --- | --- |
| GPS session rebase | #276 `e7cd268`, independently reviewed after merged M5 source | GPS feature/docs remain patch-equivalent. The final integration removes one duplicate CoreLocation initializer from a clean Git merge; only native Wi-Fi requests Location. Build and GPS capability fields are retained; all test targets compile |
| Managed helper installation | #280 `08f5a67` | Independent installer replay rejects unlisted Python files, symlinks, FIFOs and reuse of altered bundles. Clean bundle verifies. Dangling current pointer requires explicit replacement. Source review confirms manifest directory sync before atomic publication |
| Managed GPS daemon ownership | `ea145e9` | Original fake-child test reproduced adoption of an unrelated replacement listener. Fixed service sends no WATCH to it, clears daemon identity/fix and reports endpoint busy; clean finish |
| Shared serial ownership | #281 `77d01e3`, bounded test harness `46ec9b6` | One canonical endpoint/cu–tty alias namespace is shared by Rust and Python. Lease precedes upstream Sniffle construction, M5 UART open and managed GPS child spawn; stale lock files are retained safely rather than unlinked |
| M5 ownership wiring | `98b56fb`, on M5 source `f61f8a1` | Actual private M5 source is denied by a Sniffle-held PTY lease before UART open; original Sniffle owner remains alive. Six reader regressions include pre-open denial and already-paused reconnect health. The macOS PTY does not support this driver's baud ioctl; the subsequent assembled physical-device runs above verify successful M5 reception, pause continuity and restart under the new guard |
| GPS/Sniffle ownership wiring | `e8a972f` | Actual managed service tested both orders on a PTY. Sniffle-first prevents GPS child spawn. GPS-first denies Sniffle before its constructor writes, including a symlink alias. Finish reaps the GPS child, releases ownership and permits a subsequent identification query |
| Native setup actions and identity | #277 `480449a` | Save/Delete intent survives background polling and retains submitted plan/ID; real private-backend persistence regression passes. Source identity must match the stored active run as well as receiver ID; disconnected cached identity is hidden |
| GPS status presentation | `8f52ff8` | Disconnected cached status is explicitly historical and says current fix unknown; it cannot continue claiming a current fix |

The shared lease coordinates updated AirHound sources for the same user. It does
not retroactively change old helper binaries or establish ownership over unrelated
software. Install the reviewed helper revision when testing the assembled build.
OS serial exclusivity remains an additional transport safeguard, not the shared
ownership contract by itself.

## Installed GUI service launch

The reviewed `d7be542` preview was installed at `~/Applications/AirHound.app`
after confirming the default service was absent. The previous authorized app was
archived for rollback; the recording database and saved profiles were preserved.
The installed backend retained SHA-256
`97e144c1d98f84dda6cfc1913d6fc63193327f860c0cff80a4772ec1aac507bf`
and service CDHash `6dda3e160b2745abfc5756d5940f32e655a9a131`.

The actual visible bottom status control opened the connection popover, and
**Start Local Service** started the installed nested `tools.airhound.service`
application. The authenticated default socket reported clean source `d7be542`,
managed helper bundle `63df7145713d571b77cd8e6de60f5b5124ae452eb3829f766b26ae40e2524189`,
and both GPS modes. The GUI displayed **Service connected**, its backend source
version and existing recording history. One restored duplicate window was closed;
one GUI window and one idle service remained.

This used bounded visual interaction after confirming the exact frontmost process
and window frame; accessibility enumeration returned no windows. No capture was
started and no operating-system permission prompt was approved. This verifies the
installed GUI launch/connection path, not native-radio permission or reception.

The subsequent bounded native attempt failed while Bluetooth and Location
authorization prompts were still outstanding. Read-only diagnostics confirmed
both prompts existed for the installed launch. A prior successful service run
reported the same `FailedUnavailable` registration state before user approval,
then changed to `AllowedAlways` without an application lifecycle change. The
current evidence did not establish an AppKit lifecycle defect. The user approved
Bluetooth at 12:08:15 and Location at 12:08:16. The same installed binary and
service then received both native protocols, followed by the successful combined
run above; no runtime lifecycle change or service restart was needed.

After that run, **Attached receiver rig** was saved as a new setup with readable
source IDs, explicit attached endpoints and the immutable helper bundle. Saving
did not replace an existing setup. Loading reproduced the exact configuration
and validated local resources without applying it or starting capture. Endpoint
identity review remains necessary after moving or replacing hardware.

The GUI-only update in [#289](https://github.com/dougborg/AirHound/pull/289)
was then installed to preserve capture actions submitted during background polling
and explain disabled Start controls. The installed backend and its recording store
were preserved. Private synthetic-backend tests covered queued controls, duplicate
Start rejection and stale Finish confirmation targets; user retry of the installed
GUI controls remains pending. These tests do not replace an actual GUI-driven
hardware recording.

## Earlier installed recovery update

[#292](https://github.com/dougborg/AirHound/pull/292) and
[#294](https://github.com/dougborg/AirHound/pull/294) are merged. That earlier installed
application combined GUI source `41f704a` (including the reviewed capture
controls) with backend source `33a5e93`. These are the actual component builds,
not a claim that an earlier artifact was rebuilt from the merge commit. The #294
merged tree differs from this composition only in a test-only GPS fixture fix.
That signed backend SHA-256 was
`20cf48cfb1930b7c3e7b889dd7d2091c257420b08f6699d9fa1d2e7bdb5e4365`;
its unsigned input was separately recorded. All 14 file-backed Mach-O sections
matched before and after signing. Strict signatures and private LaunchServices
startup checks passed independently.

The compatible immutable helper bundle is
`848dad314647df61667eff49b4e4e613f97442fcb16231a08fd8edfcc6689925`.
Its Sniffle helper advertises the supervised borrowed-lease contract. A real,
private CatSniffer-only run using these exact artifacts lasted 21.34 seconds and
persisted 1,069 channel-37 BLE packets with Sniffle 1.11.0/API 0 identity and zero
reported host drops. This used actual 921600-baud serial transport, without the
PTY baud shim used by the earlier synthetic test. Pause reaped the owned helper,
cleared its firmware identity and retained the serial lease; no observations
were stored during the settled pause. Resume used a new helper/generation and received
more packets. Finish released the port and lease, and the private service exited
zero. SQLite integrity and per-source attribution passed independent checks.
There was **no physical unplug/replug** in this test.

Installation occurred only after verifying that the default service was idle.
The complete previous signed application, helper pointer, original profiles and a
consistent recording database backup were preserved. A private restoration
rehearsal verified the old signed application and original pointer bytes; no live
downgrade was performed. The initial installer invocation refused to replace an
existing pointer; the transition stopped before launching the new service. The
explicitly reviewed helper-only replacement then activated the new pointer while
retaining both immutable bundles. No profile replacement option was used.

Independent before/after checks found exact equality across all six recording
database tables: 38,813 records, eight runs and their source/receipt/transition
rows were preserved. The original **Attached receiver rig** setup remained
unchanged. A create-only sibling, **Attached receiver rig (USB recovery)**,
changes only CatSniffer's Python, helper and module paths. Loading it validates
configuration and local resources without applying it or starting capture. The
M5 endpoint is currently missing; CatSniffer endpoint and ALFA topology checks
still require identity review. Earlier successful M5 reception does not prove
that it is attached now. The updated GUI was reopened with the service idle.

A separate, receipt-owned 20-second native WiFi/BLE check on the updated service
then produced zero observations and ended in a **failed** terminal state. The
screen was locked. OS diagnostics recorded a Bluetooth prompt for
`tools.airhound.desktop`, requested by the installed `tools.airhound.service`,
and a Location prompt for that same nested service. Location remained
`NotDetermined`; WiFi reported redacted addresses and Bluetooth initialization
failed. Only the test run was finished; the service stayed running and all prior
recordings/profiles were preserved. No privacy setting was reset and no prompt
was approved automatically.

After the user approved the outstanding permissions, the same signed binary and
service passed the bounded retry: 483 WiFi and 1,233 BLE observations over
20.196328 seconds, with 1,721 total durable records and a finished live run.
Both native scanners reported running; CoreBluetooth reported powered on. All
1,716 observations retained their exact configured source attribution. SQLite
integrity and foreign-key checks passed. Nine pre-existing run metadata sets and
saved profiles remained unchanged, and the service stayed running. This closes
native reception acceptance for this installed binary without a rebuild,
restart or privacy reset; it does not establish native GUI Start/Finish acceptance.

At the reviewed #294 head, all 19 required checks and the relevant native,
packaging, performance, website and CodeQL workflows passed. Desktop line
coverage was 84.54% on macOS and 84.38% on Linux; function coverage was 81.98% and
81.95%, respectively. Test bodies were excluded and no physical hardware was
exercised by coverage. Linux region coverage was 79.98%, so these results do not
mean every coverage metric exceeds 80%.

Physical CatSniffer reconnect remains tracked in
[#290](https://github.com/dougborg/AirHound/issues/290). The full hardware milestone
[#269](https://github.com/dougborg/AirHound/issues/269), native GUI Start/Finish
acceptance and reattached M5 verification remain open.

## Flipper and AWOK follow-up

The following sequence preserves failures from earlier acquisition paths. The
latest live-source evidence and remaining limits appear at the end of this section.

After USB reconnect, the Flipper's fresh identity and GPIO `info` exchange succeeded.
A bounded settings-only binary transfer returned 681 bytes with a matching device
hash. The following mJS passive beacon capture lost USB connectivity and produced
a zero-byte file. Its first cleanup had no acknowledgment; a later stop recovery
returned two stop acknowledgments, fresh Marauder information and a prompt. The
372-byte recovery result matched the device hash. A subsequent read-only screen
snapshot displayed **out of memory**. Pinned Momentum mJS retains `readBytes`
ArrayBuffers in an arena until interpreter destruction, so this accumulating
binary-capture approach was abandoned. The displayed reason is confirmed; it does
not provide a stack trace or establish an exact allocation that failed.

The installed third-party companion is app version 7.6 (display `v0.7.6`), API87.1,
108,256 bytes, SHA-256
`fc9f2ae606722ac63866c120fe108e62a6e1c85df0e45a1708867a591376d680`.
Its downloaded backup matches the device hash and remains preserved; save-PCAP and
save-log were enabled. Official v0.7.6 source at
`e77f2754b3ca97c14dcc27b5d8a19091b7bbfa62` was audited, but matching version does
**not** establish byte-equivalent source provenance for this installed artifact.

Screen-verified navigation reached the actual **Sniff / beacon** selection before
each of two native attempts. The first returned to the menu without rebooting but
saved a zero-byte PCAP and a 62-byte log containing the command echo and stop
acknowledgment, without the mandatory start message. Source inspection of official
Marauder 1.21.0 (`d9197cf063cede379104ca8673c2d952d66575a3`) found that `info`
leaves `SHOW_INFO` active (`CommandLine.cpp:1860`); `scanning()` treats it as active
(`WiFiScan.cpp:2780`) and the sniff-command guard then declines to start
(`CommandLine.cpp:844`). The earlier recovery ended in `info`. This is a supported
causal explanation, not direct telemetry of that attempt's internal state.

A corrected stop-only preflight ended in two observed stop acknowledgments and
**no subsequent AWOK `info`**. The second native attempt displayed received beacon
text, but the host stop path timed out and the companion disappeared. A subsequent
screen showed **NULL pointer dereference**, a different crash from the mJS OOM.
The planned three-second stop budget was not met; actual RF duration is unknown.
Both new PCAP and log files were zero bytes and matched their device hashes.
No attempt was repaired, trimmed or counted as successful capture/import.

Final recovery (`stop-v4`) ran only after fresh identity and idle-loader checks.
It sent two `stopscan` commands, retained a hash-verified 3,691-byte result with two
firmware-text stop acknowledgments, ended with `stopscan`, and closed transport.
The NULL fault screen was preserved. The native fault's precise instruction,
thread and cause remain unknown: this Momentum build prints registers to the live
log, retains the reason through reboot, and clears the register buffer at startup.
A sequential 100,000-chunk ASan/UBSan replay of the matched-source text callback
found no bounds failure; it does not emulate concurrent GUI/RX behavior or prove
that the installed companion is safe.

The subsequent isolated implementation was the [AirHound UART diagnostic](../companions/flipper/README.md#bounded-uart-diagnostic):
fixed memory, one UART command owner, device-local stop timing, immutable UI text,
and storage only after RX shutdown. It is not a fix for the unknown native fault and
does not replace or flash either firmware.
Its default launch is UART-free. The unique `de00984` build passed actual synthetic
load/selftest/exit with 53,048 bytes free heap while loaded and 127,752 after exit;
its original companion hash stayed unchanged. One capture-mode attempt then
aborted in preflight: `start_sent: false`, no scan command issued, closed empty raw
file, zero reported UART drops/errors/unread bytes. Because that build did not
retain preflight bytes, silence versus line mismatch remains unknown. A subsequent
stop-only recovery returned two stop acknowledgments in 85 hash-verified bytes,
ending in `stopscan` with idle loader and released transport. No RF retry occurred.
The `aace44e` follow-up passed UART-free synthetic load/exit (52,392 bytes free
heap loaded; 127,824 after exit). Its explicit stop-only mode cannot emit Start.
That mode timed out after 1,500 ms with 18 hash-verified bytes: five `0xf3` bytes
preceded the echoed `stopscan` on the same line, followed by a prompt, without
the required acknowledgment. It reported zero drops/errors/unread bytes and
OTG disabled; the owned dialog closed and loader returned idle. This establishes
received console data, not the cause of the prefix bytes. The following narrow change
added the same leading CRLF as the working JS stop path to terminate stale input,
while retaining exact acknowledgment matching. No baud, power, firmware, or
capture-duration change was made.

Revision `b0c26fa` (FAP SHA-256
`5bc5d4778cfaa195d27edee4b485b2eb8c8e9fc2aab0fdb466e6c1715afe4045`)
passed UART-free load/exit and the stop-only gate: 48 hash-verified bytes contained
the exact acknowledgment, UART ownership lasted 117 ms, and no scan started.
One subsequent bounded passive acquisition produced 28,990 hash-verified bytes
and 85 complete packets. Its local stop command occurred at 2,002 ms; UART
ownership lasted 2,989 ms. Preflight/start/stop text acknowledgments were observed;
all reported UART drop/error/unread and framing-error counters were zero. Files
closed, the loader returned idle, USB was released and the original companion
hash remained unchanged. No reset or crash was observed in this attempt.

Strict import accepted 85 packets without repair. Private service/SQLite/shared
client replay returned 85 Wi-Fi packet observations with correct source identity,
replay and producer boot-clock provenance, and unknown RSSI/channel/GPS/wall time.
SQLite `quick_check` passed; the private service exited 0 and removed its socket.
This accepts the bounded diagnostic acquisition/import path only. RF loss,
endurance and concurrent live-receiver operation are not established by that test.

### Private live receiver acceptance and failed follow-up

The reviewed host source `b2db65a` and live FAP source `f457474` then passed one
private shared-backend capture/Pause/Finish run. The backend artifact SHA-256 was
`38f8b3b61c253b0b38193b6127157b43341ec4b3d7c6b7754bf03de551b16ad2`;
the FAP SHA-256 was
`40652e454a05d28a63dec7f94d77b8bb10d9095a4c12d317abb466dbfd63d976`.
SQLite retained 187 records, including 65 real WiFi packet observations, with the
configured source, bound app-instance token and capture generation 1. Original
device boot-relative timestamps remained distinct from host receipt time;
channel, RSSI and receiver location were unreported. The bound Hello identifies
the FAP build and its compiled firmware ABI, not AWOK firmware or hardware boot.

Pause was requested 2.002654 seconds after the host observed Capturing. The device
Capturing-to-Paused report span was 3.016 seconds; neither number is an exact RF
duration or a hard two-second device limit. Durable evidence showed Paused
(cause 1/evidence 7), a fresh Finish Stopping boundary (cause 2/evidence 3), then
Stopped (cause 2/evidence 7). Known UART/RPC/host loss counters were zero; RF loss
remained unknown. The recording finished, the private service exited zero,
CLI/idle-loader and original companion hashes were verified, and the serial port
and lease were released. The installed AirHound service and its data were preserved.

The next bounded test intended to exercise quiet Pause and one explicit Resume,
but failed during the first Pause. It retained 63 packets in 176 records and ended
failed; **Resume was never dispatched**. A fresh stop-text acknowledgment was
observed while UART bytes continued arriving, but the final report did not prove
clean drain completion. The earlier failure DTO omitted its app uptime and did
not distinguish deadline expiry from malformed/incomplete framing, so the exact
terminal condition is not established. Cleanup restored CLI/idle-loader access,
preserved the original companion and default service, and released the port;
radio-stop completion remained unverified. This attempt does not negate the
earlier bounded pass or count as successful Resume.

Pinned producer source shows that Marauder can acknowledge Stop before draining
queued packet buffers. The reviewed follow-up retains a one-second acknowledgment
budget, adds a finite two-second first-ack drain budget and an absolute three-second
stop ceiling; repeated acknowledgments, heartbeats and escalation cannot extend
that ceiling. Host diagnostics retain the failed report's app uptime/counters and
specific stop-failure reason without promoting it to an accepted lifecycle state.
Producer `1a5ce78` and host composition `c7f890d` passed independent source review
and eight paired tests, including a finite approximately 16 KiB tail beyond the
old one-second deadline. The new FAP was installed with its previous image parked
and hash-verified; the original third-party companion remained unchanged. The
actual Rust engine then passed UART-free Hello/Ready/Stop in 0.915901 seconds,
with generation zero, all UART counters zero and independent CLI/idle-loader,
hash and lease cleanup checks.

The new FAP SHA-256 is
`3e0143e50f302e784919b3e6dffaac79b8acb631a2f37af939d4149c0a170d68`;
the private `c7f890d` backend SHA-256 is
`522d95560e13ab90bec41679f6eb3cb22953c65ec56efa0d4be06c038de9ada0`.
One bounded test of these artifacts retained 65 packets in 183 records and ended
failed after 4.211190 seconds. Pause was requested 2.000815 seconds after observed
Capturing. The producer observed the fresh stop acknowledgment at app uptime
3,036 ms and reached Paused at 3,486 ms with 33,053 UART bytes and evidence 7.
Six milliseconds later it received 30 more bytes and emitted failure-related
Stopping status with cause 6, evidence 3 and 33,083 UART bytes. The host retained
that exact diagnostic clock/counters without accepting the transition. The bytes
are not identified by this telemetry; malformed framing is not established.
The bridge briefly reported a completed drain, but quiet Pause was not sustained and **Resume was never
dispatched**. All reported UART/RPC/host loss counters were zero; RF loss and final
radio-stop completion remained unknown. The private process exited 1; after the
bounded 6.2-second failure-settle interval, CLI/idle-loader, hashes, port/lease
release and unchanged default-service state were verified. No automatic retry
occurred. The earlier 65-packet finished run remains a separate result on the old
artifacts, not successful Resume evidence for this replacement.

### Stop-reply accounting and Resume acceptance

The next producer, `4ab3c66`, tracks replies to all issued Stop commands, including
its bounded retry. It retains the existing one-second first-acknowledgment,
two-second drain and three-second absolute stop limits. This corrects a
reproduced premature-Pause path; it does not identify the previous run's 30 bytes.
The host distinguishes late paused input (cause 13) from missing outstanding
acknowledgments at the deadline (cause 14). Eleven paired tests passed.

The new FAP SHA-256 is
`780436ec7082c147e33bc50d0460b49873d1f7bec11647bb6aab781dda6a6431`;
its private `a239454` backend SHA-256 is
`c74737918a1c8e5e7bc70b27c6ababb382b6a5f2ad84f717f8173fe4a7a9e385`.
Installation preserved both earlier bridge images and the original third-party
companion. Actual Rust UART-free acceptance passed in 0.930901 seconds with
bound Hello, generation-zero Ready/Stop, zero UART bytes and verified cleanup.

One subsequent live run **finished after 8.733094 seconds**, retaining 373 records
and **130 WiFi packets: 65 in generation 1 and 65 in generation 2**, with one app
instance and correct source attribution. Pause was requested 2.010049 seconds
and 2.000162 seconds after the two host-observed Capturing states. These are host
control timings, not hard RF-duration limits. During the settled first Pause,
fresh producer reports were 1.207 seconds apart with unchanged UART count
(28,872 bytes), unchanged 65-packet count and a held serial lease. No packet was
stored between the durable Paused boundary and the next Preflight.

One explicit Resume established generation 2. Finish retained fresh evidence:
Paused/cause 1/evidence 7, then Stopping/cause 2/evidence 3, then
Stopped/cause 2/evidence 7. All reported UART/RPC/host loss counters were zero;
RF loss remains unknown. SQLite integrity and foreign-key checks passed. The
private service exited 0, CLI/idle-loader and artifact hashes were verified,
the serial port and lease were released, and the installed default service,
recordings and profiles were unchanged. This closes this build's bounded quiet
Pause/Resume check; later completion-capable results are scoped separately below.

### Completion-capable fault and external combined acceptance

Producer `c7e72ae` (FAP SHA-256
`82a9777c1cc96048e2ae2752cfe8a18ae995871e558349639c40c4a22cbac1e3`)
adds a distinct bounded-completion bit; older evidence 7 alone is not that proof.
The normal `306d24a` lifecycle and corrected `58239fa` watchdog results appear in
the matrix. The first watchdog attempt on `306d24a` retained 66 packets in 210
records but lost validated completion and remains a failed acceptance. An offline
regression reproduced terminal-before-pending-heartbeat-ACK cleanup invalidation;
the failed hardware run's exact wire ordering was not retained. The corrected
host drains only already-submitted replies within the original deadline and logs
secondary cleanup failures without repairing failed session health.

The successful watchdog's derived completion validates the bound backend failure
context, not separately persisted intermediate wire transitions. Its generic
failed-source `radio_stop` remains `unverified`. The run stayed failed, the private
service exited 1 as expected, and device/default-service preservation passed.

The external combined run used the same producer and host `58239fa` (backend
SHA-256 `9675ea5e6d2095ec5d2e31db095569967f3f4122ffce07c399c920e02a65d8c5`).
Fresh reports advanced 1.610 seconds during quiet Pause with unchanged counts
from all three receivers; Cat resumed with a new owned helper. All 945 Cat packets
were CRC-valid `complete_advertisement` records. The original harness incorrectly
required `complete_packet`, so its false verdict is preserved. A corrected
allowlist, negative tests and independent read-only validation checked every
remaining gate. A history-only service returned all 4,183 records in 21 pages,
matching SQLite cursors, sources, kinds and payloads; original and copied DB hashes
were unchanged. No additional capture was performed.

GPS associations numbered 925 Cat, 1,332 ALFA and 700 Flipper, with zero invalid
source/device/age relationships. They describe receiver-rig position at host
processing time, not transmitter position or synchronized RF capture time.
Known UART/RPC/host/producer drop counters were zero; RF loss remains unknown.
SQLite integrity/foreign-key checks, fresh Finish, helper/port/lease cleanup and
preservation of default recordings, profiles and helper pointer all passed.
This is external-only acceptance; native radios, missing M5 and actual GUI capture
controls were not exercised by this run.

PR #295 also corrects helper-supervisor cleanup ordering: completion is published
only after child reaping and lease release. That fix was newer than the
then-installed `33a5e93` backend; the app/service were not replaced during those
tests. It remains included in the delivered `07c7142` preview above. The accompanying
GPS fixture interpreter changes affect tests only. Earlier CI interpreter startup stalls remain
internally unexplained; production readiness timeouts are unchanged.

## Remaining acceptance

- Complete the actual build 561 GUI workflow with the reviewed five-source setup:
  Start, incoming observations, Pause/Resume, Finish, another recording and saved
  browsing. Recheck permissions and receiver identity before capture. Preserve
  the earlier `2bb7335` service-controlled passes and the latest pre-dispatch GUI
  refusal as separate evidence; do not count them as this GUI acceptance.
- Diagnose the recurring M5 freeze with a verified retained-evidence path and
  exact binary provenance. Verify the new reboot notice on hardware and capture
  a real freeze using the non-selftest diagnostic build. Sampled heap, successful short runs and restored
  buttons do not close [#175](https://github.com/dougborg/AirHound/issues/175),
  [#317](https://github.com/dougborg/AirHound/issues/317) or
  [#320](https://github.com/dougborg/AirHound/issues/320).
- Verify physical unplug/replug, sleep/wake and prolonged combined load. ALFA's
  bounded reception/reopen and synthetic failure-retention checks do not establish
  physical fault recovery. Reported host/producer counters do not measure RF loss.
- Check visible saved-recording navigation and selection during live updates on
  the installed GUI. Bounded API pages and offscreen AppKit replay cover narrower
  paths and do not establish whole-dataset integrity.
- Retain the earlier Flipper/AWOK results under their specific private builds.
  The latest five-source rig did not include Flipper; combining it with the current
  installed rig remains separate work. Preserve [#312](https://github.com/dougborg/AirHound/issues/312)
  loss/failure evidence and do not retry the crashing third-party acquisition path
  without a reviewed mitigation. Producer stop completion is not proof of RF silence.
  The earlier bounded BLE check did not see the known Flipper advertisement.
  It made no connection, authenticated read, pairing request or write. A cached
  paired name cannot confirm current management access or firmware.
- Exercise saved GPS/provider controls through the full native workflow. Receiver
  location is an explicit association, not transmitter position or synchronized
  RF time. Keep Orbic experimental. The AWUS036AXML, Nordic and CSR devices
  lack live integrations. Recognition alone must not enable capture or imply a
  firmware version. WiGLE acceptance follows rig acceptance.

History-only connection to an absent recording store is tracked separately in
[#283](https://github.com/dougborg/AirHound/issues/283). Capture-enabled startup
initializes the store; the follow-up must preserve read-only history semantics and
not hide corruption or permission errors.

See [serial source semantics](airhound-serial-source.md),
[Flipper/AWOK setup](flipper-marauder.md), [GNSS setup](gnss-wardriving.md), and
[receiver release gates](receiver-release-gates.md) for repeatable procedures.
