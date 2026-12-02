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

This establishes neither a lossless whole stream nor a corruption fix. It cannot distinguish UART, USB bridge and host transport faults, and does not establish RF loss or endurance. The longer 20-minute observation and manual controls acceptance remain pending. The first launch attempt did not establish a usable capture/boot identity; its failed evidence was preserved separately rather than counted as a successful trial.

Run the deterministic checks locally:

```sh
cargo test --locked --lib --no-default-features --features uart-integrity-diagnostic
python3 -B -m unittest discover -s experiments/uart-integrity -p test_verify.py
```
