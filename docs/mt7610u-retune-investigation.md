# MT7610U retune failure investigation

## Saved evidence, 2026-12-01

An indexed read-only review of a stopped multi-receiver recording found 6,929
ALFA observations over 127.574 seconds. ALFA stopped producing observations early
in the recording; the recording's multi-day duration is not ALFA endurance.
There were 30 saved ALFA status records, including four with failure diagnostics.

The first failure was a receive-loop MCU command 31, sequence 13 timeout. The
USB write completed, followed by five read timeouts, zero replies and zero reply
bytes. Later recovery attempts failed at `initialize_channel`, command 12,
sequence 1, without uploading firmware in those failed preparations. The final
receiver state was failed with two reconnect attempts. Reported host/producer
drops were zero and no separate cleanup failure was retained; neither fact
proves physical cleanup or zero RF loss.

The retained source revision identifies command 31 in the receive-loop path as
retune calibration, but does not distinguish its VCO and RX DC-offset
suboperations. The final positive observation was on channel 11 at epoch 221.
The configured next channel was 1; the saved evidence does not directly attest
the failed command's requested channel. New typed calibration and retune context
is intended to remove those ambiguities on a future failure.

This resembles the earlier calibration-timeout followed by warm initialization
failures tracked in [#359](https://github.com/dougborg/AirHound/issues/359).
Similarity is not proof of the same root cause. No new capture, reset, reload or
firmware change was performed for this saved-record analysis.

## Comparison with the pinned Linux source

The driver cites Linux mt76 revision
`22f7ff9be59890cb10cde16cc25a30f78b504f23`:

- [`mt76x0/phy.c`](https://github.com/openwrt/mt76/blob/22f7ff9be59890cb10cde16cc25a30f78b504f23/mt76x0/phy.c#L913): channel setup triggers VCO through the RF register, then returns early when scanning. AirHound additionally awaits MCU VCO and RX DC-offset calibration on every hop. This is a real policy difference, not evidence that deleting those calls fixes the failure.
- [`mt76x02_mcu.c`](https://github.com/openwrt/mt76/blob/22f7ff9be59890cb10cde16cc25a30f78b504f23/mt76x02_mcu.c#L117): calibration sends a typed ID/value pair and waits for a response, consistent with AirHound's command layout.
- [`mt76x02_usb_mcu.c`](https://github.com/openwrt/mt76/blob/22f7ff9be59890cb10cde16cc25a30f78b504f23/mt76x02_usb_mcu.c#L37): the USB response path permits five 300 ms reads. AirHound retains its independently tested absolute response deadline; increasing it is not justified by the saved evidence.

Linux's full calibration path includes TX-related operations deliberately omitted
from this passive receiver. Copying that path wholesale would change the support
and safety contract. Calibration policy, USB reset and firmware reload remain
separate reviewed experiments; this diagnostic change alters none of them.

## Proposed next hardware comparison — not yet executed

1. Use a reviewed helper/backend pair in an isolated recording store. Record exact
   artifact/firmware identities and select one freshly verified adapter topology.
   Keep the existing failed recording and installed configuration unchanged.
2. Run fixed channel 1 for 300 seconds after readiness, then a separate run hopping
   1/6/11 at the existing 500 ms dwell for the same duration. If both succeed,
   repeat in the reverse order to expose ordering/warm-start effects. Each run
   has an outer 360-second safety watchdog and bounded diagnostic output; elapsed
   physical measurement is not a unit-test correctness mechanism.
3. Require positive observations and account for helper state, command stage,
   channel/epoch, reported losses/reconnects, stop acknowledgement, child exit and
   reaping. Preserve primary and cleanup evidence separately. Healthy runs alone
   do not validate the failure metadata path or establish lossless reception.
4. Stop the comparison at the first failure, retain the warm state and inspect the
   typed evidence before another run. Do not automatically reset/reload or move to
   another adapter. Any later physical power-cycle comparison is a separately
   coordinated operation, recorded as a different starting condition.
5. Interpret outcomes narrowly: failure only while hopping implicates that path
   under the tested conditions, not a specific calibration or USB root cause.
   Fixed-channel failures would require a broader investigation. Combined-rig,
   GUI, RF sensitivity and endurance acceptance remain separate under
   [#155](https://github.com/dougborg/AirHound/issues/155) and
   [#156](https://github.com/dougborg/AirHound/issues/156).

All raw captures, identifiers and full diagnostic logs remain private. Public
results should contain only bounded aggregate evidence and explicit limitations.
