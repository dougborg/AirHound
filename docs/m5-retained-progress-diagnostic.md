# M5 retained progress diagnostic (experimental, default off)

This is an evidence experiment, not a freeze fix or RF-safety claim. Build with
`--no-default-features --features m5stickc,m5-retained-progress`. The separate
`m5-retained-progress-selftest` feature includes the diagnostic and enables an
explicit physical intentional-stall gesture. Neither feature belongs in board
defaults. No hardware has been validated by the source/model tests.

## Mechanism and limits

After filter/output/display startup, a separate Embassy task owns TIMG1's MWDT.
It feeds every 1 second; hardware stage 0 expires after 10 seconds without a
feed and resets the digital main system without requiring an interrupt handler
or further executor polls. Startup before this task runs is not covered.
Unknown build revision or malformed/unknown dirty flag disables watchdog
acquisition/arming. A known `dirty=true` flag is recorded but does not disable the
experiment; hardware artifacts must separately satisfy the clean-build gate.
The pinned HAL disables all watchdogs during init. Source inspection finds only
TIMG0.timer0 assigned to esp-rtos, with no TIMG1 use in application, esp-radio or
esp-rtos Rust source; opaque vendor behavior still requires hardware validation.

The exact ESP32 [TRM](https://documentation.espressif.com/esp32_technical_reference_manual_en.pdf)
§11.3.2 describes MWDT action 3 as main-system reset **excluding RTC**, despite
the HAL enum's broader `ResetSystem` documentation. Do not substitute CPU-only
reset: MWDT1's CPU action resets APP_CPU only. The pinned HAL's `enable()` sets
stage 0 to action 3 and other stages off. The 97de1f2 HAL source references are
`src/lib.rs:774`, `src/timer/timg.rs:630`, and `src/timer/timg.rs:714`.

RTC persistent storage is 17 aligned u32 words (68 bytes), plus the existing
16-byte fatal marker. It contains a committed/versioned header, full git revision,
dirty/selftest flags, static-header checksum, five task counters/phases and a
selftest marker. Header checksum guards accidental metadata corruption, not
authentication or mutable slot integrity. A slot's low byte is phase: 0 unvisited,
1 waiting, 2 entered, 3 completed; upper 24 bits count updates with wrap. Filter
brackets processing (including scanning-disabled returns). Display brackets its snapshot/draw;
UART brackets line drain, not every FIFO chunk. Entered phases span cooperative
awaits where present; none prove a blocked FIFO or another specific cause. Button and feeder bracket work.
There is no global coherent snapshot, timestamp, age or unique boot identity.

Boot consumes the previous commit before logging, reports validated prior
metadata, then initializes the next header with commit last and ordered stores.
The boot snapshot is another 68 bytes of transient stack; compiler stack and
link-map growth must be reviewed, not inferred from RTC size alone. Each slot
has exactly one writer using aligned atomic load/store, no lock/RMW/PSRAM/logging.

Pinned HAL `soc/mod.rs:94` and `:145` explicitly zero persistent RTC data when
reset cause is unknown or `ChipPowerOn`. The observed RTS reset reports
`ChipPowerOn`: it destroys this evidence before application boot. A false fatal
marker after that path says nothing about the previous freeze. Evidence retrieval
therefore requires the hardware watchdog retention trial below.

## December 13 hardware result

On the USB-powered M5StickC Plus2, a single A+B gesture on clean selftest
firmware `e9957af` produced a `CoreMwdt1` reset. The 600-second observation
captured the baseline boot, advancing feeds, then the recovery boot at 97.6
seconds from reader start. The retained record matched the firmware revision,
selftest marker and five populated task slots. Feeding resumed and the operator
confirmed normal display, advancing uptime and working buttons. The reader
issued only the initial baseline reset. At 460800 baud it cannot reliably
observe the 115200-baud ROM log or exclude other power or reset events.

This trial verified recovery from the deliberate stall on that setup. It
did not identify the intermittent freeze, measure the GPIO4 waveform or
exercise the new screen notice. The operator initially missed the reboot.
Record visible acknowledgment separately when testing the updated build.

## Required isolated hardware acceptance

Use a clean committed selftest artifact; record full source revision, feature
set, compiler, ELF/image SHA256 and exact board/USB power topology. Capture boot
at 460800 baud without automatic serial reset. Do not initiate this test without
hardware authorization.

1. Confirm normal buttons/display/UART and two `Watchdog diagnostic:` health
   receipts with `configured=true selftest=true` and changing `feed_progress`,
   associated with this boot's exact clean firmware revision. The first is
   attempted after HAL enable and first feed return; subsequent receipts use the
   existing 30-second status cadence. Reserved health admission bypasses the
   four-entry log queue but remains bounded/best-effort, with existing drop
   accounting. Missing receipts do not prove unarmed state and must not authorize
   the gesture. `configured` proves only those HAL calls returned, not physical
   expiry. Every boot starts gesture state unarmed, regardless of RTC contents.
2. Release both buttons for at least 100ms, press A+B (normal press skew is
   allowed), hold both continuously at least 1 second, then release both for at
   least 100ms. Contact bounce restarts the applicable hold/release interval,
   rather than discarding the entire gesture. Sequential release after the
   qualified hold is allowed. No held-at-boot input can trigger without a fresh
   stable full release first. Single-button presses and brief chords cannot
   qualify the gesture.
3. After accepting the gesture, the display owner paints centered ASCII
   `Watchdog test` / `Rebooting...`. Checked writes yield between bounded bands;
   the normal button poll loop and feeder continue during this handoff. Only
   after every write succeeds does the button task write the known `SELFTEST`
   marker and spin without yielding. The display then preserves the notice.
   Display initialization or write failure consumes the attempt without a
   deliberate stall; no acknowledgment also cannot authorize a deliberate stall.
   Do not retry the gesture. Driver completion is not proof the physical panel
   displayed the pixels. Record whether the notice was actually visible, then
   require the independent reset/retention evidence below. Expect hardware
   recovery within the configured timeout from the last feed, not from the
   original button press. This notice is selftest-only: default and ordinary
   diagnostic builds do not display it or accept a stall gesture. Historical
   `e9957af` artifacts have no visible acknowledgment and must not be evaluated
   against this new requirement.
4. Require a complete boot log with MWDT1 global/core reset (ESP32 cause 0x08),
   `Progress evidence: valid=true selftest=true`, same full clean revision and
   selftest mode, plausible slots, and no further reset without another fresh
   gesture. Erased/torn evidence, wrong cause, unknown identity, or a power cycle
   fails the retrieval gate even if output recovers.
5. Specifically observe GPIO4 power hold: digital reset may drop it. Prove the
   same USB/power arrangement sustains the board and RTC through reset. Do not
   change pin order or assert retention solely from the chip manual.
6. Only after passing, use a clean non-selftest diagnostic artifact for a real
   capture. Confirm the normal build cannot intentionally stall by gesture.

Fatal marker true positively identifies hook entry. A false marker never excludes
hook entry: reset can interrupt that separate marker write even when the progress
header remains valid. A watchdog reset means feeding missed its deadline. It does not prove
all tasks stopped, distinguish IRQ masking from executor starvation, establish
the root cause, or detect a stopped button/display task while the feeder still
runs. An independent ISR heartbeat would be a separate scoped experiment.

## Deterministic validation and build gates

`retained_progress` tests use injected button states/timestamps, no real sleeps:
publication cuts/consume-once, malformed/corrupt static metadata, full revision
parsing, disabled readiness for unknown metadata, counter wrap, held-at-boot,
partial chord, bounce, sequential release and once-only gesture. They do not
prove hardware expiry, physical retention or RF behavior. The notice handshake
has injected state-transition tests for unrequested completion, single use, and
initialization/render failure. Pixel tests compare the centered notice, check
in-bounds drawing and cooperative pending points, and inject failure at every
draw operation; none use elapsed clock time. The notice makes no recovery-success
claim on restart: reset cause and retained evidence still determine acceptance.

Build default M5, diagnostic, and selftest from the same clean source. Compare
ELF section sizes/symbols/link maps with default off; disabled builds must contain
no diagnostic record/feeder/gesture symbols. Retain all three ELFs separately.
Measure additional internal RAM/task storage and inspect boot stack allocation
before scheduling hardware. Do not accept a compilation alone as this budget
check. Existing tight historical DRAM margin makes this a release gate.


## Trial interpretation before the practical gesture update

The initial `a8a113b` trial streamed normally but its one-time readiness warning
was absent with one recorded log drop, so no gesture/expiry proof was attempted.
The `10aacb7` trial produced the revised readiness receipts. After the user's
attempted gesture, same-boot feeder progress and uptime continued (91 to 121
seconds), proving the intentional executor stall was not entered in that interval.
That was a gesture-recognition failure, not evidence that hardware watchdog expiry
failed. Its raw-GPIO state machine discarded a press upon any sampled one-button
state or bounce. The updated gesture tolerates skew and restarts qualification
intervals on bounce; hardware acceptance still requires a new reviewed artifact
and explicitly authorized trial. Previous trial evidence must remain unchanged.
