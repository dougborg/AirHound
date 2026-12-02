# ESP32 bounded HCI ingress prototype

This experiment patches esp-radio at the exact esp-hal revision in `source-lock.json`. It bounds the ESP32 BTDM host receive queue; other chips retain their upstream queue implementation. It is not hardware qualified and is not evidence that queue growth caused the observed M5 freeze.

`queue.rs` is the dependency-free implementation and deterministic test harness. The matching upstream module is included in `esp-radio.patch`. `contract.json` records admission, failure, read-mode, allocation, and observability semantics.

The existing Rust CI job verifies the reviewed patch and queue-mirror hashes,
then runs all 11 deterministic queue tests. Run the same checks locally with a
host Rust toolchain:

```sh
python3 experiments/esp-radio-hci/check_source_lock.py
rustc --edition=2021 --test experiments/esp-radio-hci/queue.rs -o /tmp/airhound-hci-tests
/tmp/airhound-hci-tests
```

The current build uses the reviewed fork at immutable commit
`97de1f2e289c37f7318082b43311cebc4c479416`. All seven direct esp-hal
workspace dependencies share that revision, and the lockfile preserves the
same package versions and dependency graph. No local patch configuration is
needed:

```sh
cargo build --locked --no-default-features --features m5stickc --release \
  --target xtensa-esp32-none-elf -Z build-std=core,alloc
python3 scripts/check-firmware-memory.py target/xtensa-esp32-none-elf/release/airhound
```

Use the repository's ESP Rust toolchain/build environment. Existing CI builds
both M5 and XIAO with `--locked` and checks the unchanged M5 memory gate. Fork
publication and a successful compile do not establish hardware readiness.

For historical source reproduction only, `prepare.py` materializes the pinned
upstream archive, applies `esp-radio.patch`, and verifies all changed source
hashes:

```sh
python3 experiments/esp-radio-hci/prepare.py /path/to/esp-hal /tmp/airhound-esp-hal-prototype
```

The destination must not exist. The script never edits the supplied checkout
or a Cargo cache. Its generated `airhound-patch.toml` targets the original
upstream URL and belongs with the archived pre-fork experiment's manifest and
lockfile. Do not use that development overlay with the current fork-pinned
manifest. The complete materialized workspace preserves sibling HAL type
coherence; the current supported build route is the immutable fork above.

The queue reserves a fixed INTERNAL arena before controller callbacks are registered. It never grows or frees published storage. Retained arena resets and status reads use the same mutex. Unique controller ownership and completed teardown remain prerequisites for reinitialization. Allocation failure is explicit; no PSRAM allocator fallback, timeout policy, radio reset, or startup-stack reduction is introduced.

The 2048-byte ring and 16 packet descriptors reserve 1024 bytes and four descriptors for protected traffic. Only validated, complete legacy advertising reports may be rejected under host queue pressure. Extended reports are protected because a complete-status report can terminate an earlier fragment chain. Control/ACL admission failure terminates the transport explicitly. These host queue rejection counters do not measure RF loss.

A static arena failed the unchanged 7168-byte startup stack gate (5388 bytes remaining). Moving the arena into a fallible INTERNAL allocation restored the preliminary linked stack margin (7556 bytes), before application failure handling was integrated. The measured final integrated build reserves 7308 startup-stack bytes (140 bytes above the unchanged minimum). DWARF records a 2168-byte arena payload with four-byte alignment; malloc_internal requests 2172 bytes including its header, before allocator rounding. The queue payload reservation excludes allocator header and rounding. The preceding 20-minute diagnostic baseline had a sampled minimum of 3072 free internal bytes; 3448 bytes was an earlier brief sample. These periodic samples are not a true allocator low-water mark, so link success alone cannot establish runtime viability. Hardware acceptance must check minimum free internal heap, high-water occupancy, rejected advertising, terminal failures, UART responsiveness, and buttons while Wi-Fi and BLE run together.

The upstream transmit-side busy wait is unchanged. This prototype does not claim all blocking code is removed, loss-free capture, extended-advertisement support, or qualification of other boards.

## Failed integrated hardware candidate, 2026-12-02

The integrated ELF with SHA-256
`98fc687ce45b0120474a11fbed886e35a67036b02170a7d3870c7bf864877946`
passed the linked reservation gate but failed during BLE advertising startup,
at approximately four seconds of uptime. The decoded context-save instruction
wrote exactly onto the CPU stack guard. The main task's poll frame grew from
3248 bytes in the preceding diagnostic firmware to 4944 bytes; the GATT poll
frame grew from 1616 to 1632 bytes. These nested frames leave insufficient
room for the SDK and interrupt context-save path despite the 7308-byte linked
reservation. The reservation gate does not measure maximum runtime stack use.

No periodic health samples or valid radio observations arrived in this test.
It therefore establishes neither viable internal-heap headroom nor PSRAM
exhaustion, and does not explain the earlier intermittent button/UART freeze.
The queue arena had initialized before the failing outgoing HCI command.
This candidate is rejected for use; a replacement requires measured nested
stack reduction, independent review, and new hardware acceptance without
lowering the existing memory gate. Preserve the failed ELF, decoded trace,
source snapshot, and verified rollback image as private test evidence.

Two compile-only variants were rejected without flashing. A non-inlined
polling wrapper reduced the main frame to 4144 bytes but added a 1040-byte
frame before the unchanged 1632-byte GATT frame: 6816 bytes in total, worse
than the failed candidate's 6576 bytes. Moving startup MAC-index construction
into a separate function reduced the main frame by only 32 bytes and added
a 1232-byte startup call frame. Neither change established sufficient margin;
both were reverted. Compare complete nested paths, including initialization,
rather than treating a smaller individual function frame as a fix.

A measurement-only build removed terminal supervision to isolate its compiler
effect. The main frame remained 4944 bytes, ruling out the outer `Select` as
the source of that frame increase. This deliberately incomplete build is not
eligible for flashing; terminal supervision must remain in any usable fix.

## Startup-only stack boundary

The replacement isolates only `WifiController::start_async` polling in a
transparent, non-allocating future wrapper. Terminal BLE supervision remains
unchanged. The immutable-fork build measures a 3408-byte main frame and a
1648-byte GATT frame, totaling 5056 bytes before transmit/SDK/interrupt frames
(1520 bytes below the rejected candidate). The startup Wi-Fi poll adds 320
bytes to the main frame, totaling 3728 bytes before vendor calls. Linked
reservation remains 7308 bytes; the arena and heap sizes are unchanged.

These are measured selected call paths, not a whole-program worst-case stack
proof. Physical heap headroom, continued observations, UART responsiveness,
and buttons still require acceptance testing of the exact built artifact.

## Corrected path-based candidate checkpoint

A bounded 180-second hardware check of the corrected path-based build recorded
38,884 BLE observations, 666 Wi-Fi observations, and five BLE-running status
samples. Sampled free internal heap was 1532 bytes. The host ingress queue
reported 49 intentionally rejected advertising reports; one complete malformed
record was also observed. These figures describe that bounded check, not RF
loss or a proven relationship between the malformed record and queue rejection.
Manual button acceptance remains pending, and this is not an endurance result.
The immutable-fork build has matching measured stack frames.

The exact immutable-pin artifact then passed its own bounded 180-second check:
39,454 BLE observations, 676 Wi-Fi observations, and five BLE-running status
samples, each reporting 1532 free internal bytes. No complete malformed record
or fatal marker was observed in that check. A longer no-reset read is still
in progress, manual button acceptance is pending, and the historical freeze
remains unresolved. The clean short run does not close the earlier malformed
serial-output finding or establish an allocator low-water mark.
