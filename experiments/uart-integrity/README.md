# Diagnostic UART integrity experiment (not a transport fix)

The optional `uart-integrity-diagnostic` feature is off by default. It adds diagnostic checkpoints to the existing serial writer without changing the default protocol. This experiment helps compare producer-accepted bytes with host-received bytes; it does not fix or identify the cause of the intermittent serial corruption. The shared golden wire fixture is emitted by the actual Rust encoder and checked by both Rust and Python tests.

A pool reservation records committed length and CRC-32/ISO-HDLC in slot metadata before publication. The draining lease checks these before output, and independently accounts the exact byte prefixes accepted by the FIFO adapter. Full record completion compares the accepted-byte CRC and length with the committed values. A timeout/cancellation is incomplete, not a full-record comparison success. Any recovered LF enters the writer-wide block CRC.

The sole writer emits canonical `INFO - UARTCHK1` lines directly at record boundaries, initially and after 64 accepted LF delimiters (at the next record boundary); it does not enqueue them through a droppable log channel. The initial marker anchors an epoch. Each later marker describes exact bytes since the preceding marker, including observation/log delimiters and timeout LF recovery. Marker bytes are excluded from their own data CRC and protected by a separate header CRC. Legacy host parsers ignore these lines because they contain no JSON opening brace. No record payload or identifier appears in a marker.

Fields are fixed-width lowercase hex: `e` epoch/startup token (not a globally unique identity), `s` block sequence, `b` accepted byte count, `r` exact accepted LF delimiter count, `c` block CRC, `p` pre-drain mismatch counter, `a` completed accepted-byte mismatch counter, `i` incomplete record counter, and `h` CRC of exact marker bytes preceding ` h=`. Sequence/count exhaustion disables the diagnostic epoch rather than wrapping. Unexpected epoch/sequence changes invalidate continuity. A partially written checkpoint terminates the diagnostic epoch and must not be treated as a trusted anchor.

The offline verifier consumes untouched received bytes. It never normalizes JSON, ANSI, whitespace, line endings, or read-chunk boundaries. Attach fragments and trailing blocks are excluded/unverified; missing/corrupt markers, CRC/count mismatches and producer mismatch/incomplete counters prevent a pass. Valid block CRC localizes only relative to the producer accepted-byte checkpoint; it cannot distinguish UART, USB bridge, or OS transport damage and is not cryptographic authentication.

Resource plan: tableless CRC, no heap allocation or full-record copy. Store added per-slot metadata and marker storage in existing PSRAM allocation; keep fixed writer counters only. Do not add an outer async wrapper. Measure enabled/disabled static layout and selected nested stack frames before any flash, preserving existing stack/heap gates. Current baseline has only 140 bytes above the startup reservation minimum and sampled 1532 bytes free internal heap; those are not a safety margin proof.

Deterministic tests cover mutation, partial acceptance, cancellation, resynchronization, marker loss and arbitrary chunk boundaries. The existing Rust CI job tests both the default feature set and the diagnostic feature, and runs the Python raw-byte verifier tests. Hardware checks use separately reviewed controllers with bounded output, explicit ownership and stop-on-failure handling; elapsed hardware observation is not a unit-test correctness gate.

No final checkpoint is promised on writer closure. Capture ending between markers has trailing unverified bytes and is inconclusive, not a successful integrity verdict. Counts include embedded LFs without flattening or normalizing bytes.

## Offline resource measurements

Pinned ESP Rust 1.90 offline builds pass the unchanged 7168-byte reservation gate. Feature-enabled reservation is 7260; the same source with feature disabled is 7324 (64-byte feature cost). Historical frozen5d02 candidate reserved 7308; that is a different source layout, so its 48-byte difference is not the isolated feature cost. Enabled output-task storage is 392 bytes versus 328 disabled and 344 historical. The explicitly External-allocated PSRAM pool grows from 33744 to 34424 bytes (+680); no additional internal-heap allocation was introduced. The subsequent bounded hardware check below also sampled 1532 bytes of free internal heap; neither sample measures the transient minimum.

Selected measured frames: main 3408, GATT 1648 and Wi-Fi startup boundary 320 unchanged; output-task poll 1312 versus historical 1200. The measured marker-formatting chain adds encode 144, fmt 64, u64hex 176, pad 64 and buffer 32, totaling 1792 with the output poll, plus a possible 32-byte write-prefix path. These figures exclude executor/interrupt frames and unexamined branches; they are not a whole-program stack bound. The enabled reservation has only 92 bytes above the minimum. Long-run acceptance remains pending, and no gate was reduced.


## Bounded hardware checkpoint

The frozen feature-enabled ELF (`f5a003f8d1b3b555b5e693d0620728d23f1f7546493890bd80b375247ca1f0fe`) was built from the reviewed uncommitted source snapshot on base `e4808dc`. Committing this code and adding CI/docs does not mean the firmware was rebuilt; the historical artifact and source receipt remain separate.

A reviewed two-minute read (120.104 seconds, 2,196,216 received bytes) verified **347 complete blocks** after the initial sequence-zero checkpoint, with no detected block errors. It observed 21,677 BLE and 491 Wi-Fi records and three status samples reporting 1532 free internal bytes. The 4,233-byte startup prefix and 4,757-byte final tail remain unverified. The whole-stream verifier therefore correctly reports `passed=false`; only the complete anchored blocks met the bounded check.

This establishes neither a lossless whole stream nor a corruption fix. It cannot distinguish UART, USB bridge and host transport faults, and does not establish RF loss or endurance. The later 20-minute observation is recorded below; manual controls acceptance remains pending. The first launch attempt did not establish a usable capture/boot identity; its failed evidence was preserved separately rather than counted as a successful trial.

Run the deterministic checks locally:

```sh
cargo test --locked --lib --no-default-features --features uart-integrity-diagnostic
python3 -B -m unittest discover -s experiments/uart-integrity -p test_verify.py
```

## 2026-12-10 reset comparison and bounded continuity observation

Before the explicit reset comparison, passive attachment produced NUL bytes and
then silence without a usable checkpoint. The cause of that condition remains
unknown. One requested reset restored a readable stream. The subsequent
60.022-second comparison observed one startup and 171 complete verified blocks;
its 4,209-byte prefix and 5,047-byte tail remained unverified. It contained only
one periodic status sample, so the general monitor correctly did not grant its
two-sample pass. This was a bounded reset comparison, not acceptance of the
pre-reset state or proof that the apparent freeze was fixed.

A later observation requested no reset and completed 1,200.083 seconds, receiving
23,499,992 bytes. Its terminal receipt reports **3,693 complete anchored blocks**,
231,053 BLE records, 4,878 Wi-Fi records and 40 status samples. Sampled free
internal heap remained 1,532 bytes; this is not a transient-minimum measurement.
The acquired checkpoint continued the preceding reported epoch and advanced its
sequence, and reported uptime advanced. The gap between the separate captures
was not observed. The 4,088-byte attachment prefix and 6,104-byte final tail remain
unverified, and the strict verifier retains `missing_initial_checkpoint` and
`passed=false`. The top-level receipt also retains `passed=false`.

Independent replay of the retained suffix confirmed the 3,693 complete blocks
without detected CRC corruption; the expected missing initial checkpoint remains.
The strict monitor from revision `76c5ece` accepted the same 231,053 BLE and 4,878
Wi-Fi records with zero targeted BLE-field, UTF-8 or protocol-JSON errors among
complete LF-framed records. Its record check excludes the incomplete final
48-byte line; CRC coverage still excludes the entire 6,104-byte tail. All six
periodic diagnostic/status series had 40 samples, with a largest observed gap of
30.207 seconds. This offline replay supplements the earlier live monitor without
changing its original receipt.

Sampled output-loss, serial-write, timeout and completed-overrun counters were
zero. Separately, intentional HCI advertising admission rejections increased
from 21 to 347 reports (+326), with rejected bytes increasing from 657 to 10,706
(+10,049). These rejections preserve reserved queue capacity and are distinct
from UART/output corruption. The increases span the first through last periodic
samples, exclude unsampled edges and do not measure total RF loss.

Binary identity is unknown beyond firmware-reported identity, and manual button
behavior was not verified. Neither this reset recovery nor the 20-minute
observation establishes a lossless whole stream, a corruption or freeze fix,
RF-loss performance, long-term endurance, or full device acceptance. Raw captures
and local receipts remain private and are not included here.

## Bounded M5 observer

`observe.py` reuses `scripts/sniffle-source.py`'s cooperative serial lease,
`scripts/monitor-firmware.py`, and the strict verifier above. It is an experimental
physical diagnostic for `m5stickc_plus2` at 460800 baud, not a general capture
service. Review device ownership and firmware provenance separately before using
it. It does not build or flash firmware or stop a running capture service.

The current physical ownership check uses macOS `/usr/sbin/lsof -X -t` and checks
both `/dev/cu.*` and `/dev/tty.*` aliases. Linux hardware operation has not been
verified. A successful cooperative lease does not exclude unrelated programs;
the descriptor query is an additional point-in-time gate, not an exclusive
system-wide ownership guarantee. The service must report `active=false` and
`storage_recovery.pending=false`; any ownership-query output, warning, or
unexpected exit status prevents opening the port.

Use Python 3 with `pyserial` installed. Supply the reviewed repository checkout,
existing service executable and socket, expected firmware version, and an unused
output directory explicitly. For example, from that checkout (substitute your
reviewed service, socket, and device):

```sh
python3 experiments/uart-integrity/observe.py \
  --source "$PWD" --output target/hardware/uart-observation \
  --service /path/to/airhound --socket /path/to/service.sock \
  --port /dev/cu.YOUR_DEVICE --version 0.2.0 --seconds 60
```

The default attaches without requesting a reset; DTR and RTS are set false before
opening. `--reset` explicitly requests one RTS pulse and a fresh-boot comparison
(minimum 60 seconds), requiring a sequence-zero first valid checkpoint and boot
identity, firmware evidence and PSRAM evidence. Reset changes device state and
cannot establish what happened before the reset. Serial adapters may have their
own open-time line behavior; the software's absence of a requested pulse is not
a physical guarantee against a reset.

`--provenance FILE` copies a separately reviewed JSON provenance record into the
receipt; without it, binary identity is explicitly unknown. `--continuity-from
FILE` accepts a separately reviewed preceding replay JSON containing
`raw_sha256`, `receipt_sha256`, `last_epoch` (16 lowercase hex digits),
`last_sequence` (integer), and `last_reported_uptime` (nonnegative integer).
The replay JSON must sit alongside its original `serial.raw` and `result.json`;
the observer verifies both hashes before acquiring the lease. This script does
not produce or independently authenticate that replay JSON. Continuity forbids
reset, requires the next acquired checkpoint to have the same reported epoch and
an advancing sequence, checks advancing uptime, and rejects coverage gaps over
45 seconds. The interval between captures remains unobserved and an epoch is not
a globally unique identity.

The output contains untouched `serial.raw`, extracted `diagnostics.txt` when
present, and atomically replaced `result.json`. Keep these local: raw captures
and receipts can contain nearby device identifiers, private paths and provenance.
The observation has a logical duration of 30–1200 seconds and a 64 MiB
raw-byte limit. A host read can cross the requested duration; the loop deadline
is not a hard real-time guarantee. Acceptance trials require a separately
reviewed independent external watchdog to enforce their physical time bound;
this observer does not provide that watchdog. Failed reads and interruptions retain a terminal receipt
when the process can execute cleanup; hard termination cannot guarantee one.

Checkpoint acquisition uses a 64 KiB cutoff for acquiring a complete valid
marker, then supplies only the suffix beginning with that header-CRC-valid marker
to the unchanged strict verifier. The incoming read is retained before checking
the cutoff: if acquisition fails, its retained unknown prefix can exceed 64 KiB
by up to 4095 bytes from the final 4096-byte read. Markers ending beyond the
cutoff cannot establish an anchor. The prefix remains unverified in `serial.raw`.
The final tail remains unverified unless closed by a valid checkpoint. In passive
mode the expected `missing_initial_checkpoint` is excluded only from the separate
`anchored_blocks_passed` assessment; the verifier's own errors and strict verdict
are retained. `whole_stream_passed` additionally requires no excluded prefix.
`bounded_observation_completed` describes completion of the selected mode, and
exit zero reports that completion; neither means whole-stream integrity passed.
The top-level `passed` always remains false because this diagnostic grants no
endurance or whole-device acceptance. RF loss, manual controls and transport-fault
localization remain outside its scope.

All observer correctness tests use an injected clock, synthetic serial events,
and mocked ownership/service operations. They open no device, wait for no wall
clock deadline, and require no installed serial package. Physical observation
durations are separate from these causal tests. Run the verifier and observer
checks together:

```sh
python3 -B -m unittest discover -s experiments/uart-integrity -p 'test_*.py'
```
