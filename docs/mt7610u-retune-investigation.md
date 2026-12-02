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

- [`mt76x0/phy.c`](https://github.com/openwrt/mt76/blob/22f7ff9be59890cb10cde16cc25a30f78b504f23/mt76x0/phy.c#L913): channel setup triggers VCO through the RF register, then returns early when scanning. Before the scan-retune correction, AirHound additionally awaited MCU VCO and RX DC-offset calibration on every hop. This policy difference motivated the correction below; its removal still requires hardware validation.
- [`mt76x02_mcu.c`](https://github.com/openwrt/mt76/blob/22f7ff9be59890cb10cde16cc25a30f78b504f23/mt76x02_mcu.c#L117): calibration sends a typed ID/value pair and waits for a response, consistent with AirHound's command layout.
- [`mt76x02_usb_mcu.c`](https://github.com/openwrt/mt76/blob/22f7ff9be59890cb10cde16cc25a30f78b504f23/mt76x02_usb_mcu.c#L37): the USB response path permits five 300 ms reads. AirHound retains its independently tested absolute response deadline; increasing it is not justified by the saved evidence.

Linux's full calibration path includes TX-related operations deliberately omitted
from this passive receiver. Copying that path wholesale would change the support
and safety contract. Calibration policy, USB reset and firmware reload remain
separate reviewed experiments; this diagnostic change alters none of them.

## Original hardware comparison plan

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


## Follow-up: typed full-rig failure and scan-retune correction

After physical reconnect, the unchanged diagnostic helper passed separate
five-minute fixed-channel and hopping trials (18,910 and 18,154 beacons).
Parser rejections were approximately 1.25% in each; their causes remain under
[#361](https://github.com/dougborg/AirHound/issues/361). These were bounded
standalone checks, not endurance or combined-rig acceptance.

A subsequent actual-app combined run retained 6,080 ALFA observations over
100.809 seconds before the typed evidence identified **RX DC-offset calibration**
on a retune from channel 11, epoch 182, to channel 1. Command 31 / sequence 10
completed its write but received no replies in five timed-out reads. Later
initialization attempts failed command 12 / sequence 1; those are secondary
failures. The durable history contains no Pause/Resume transition. This narrows
the failing operation without proving the internal firmware or USB root cause.

The correction follows the pinned Linux scanning branch: retain complete
band/channel RF and BBP programming and the register-triggered VCO operation,
then enable passive reception, without awaited per-hop MCU VCO or RXDC calls.
Initial resistance, VCO and RXDC calibration still run. Linux's scan branch
returns after the RF VCO trigger irrespective of band; it does not add a
cross-band MCU calibration exception. Our tests retain per-band register/gain
checks across every supported channel and verify the VCO write on each hop.
The firmware-response deadline, channel dwell, drain ordering, receive-only
gates, cleanup, typed failure format and recovery/reset policy are unchanged.

Linux's non-scanning path additionally schedules temperature-sensitive periodic
calibration. AirHound does not claim that removing repeated hop calibration
qualifies indefinite operation, temperature drift, or 5 GHz sensitivity. Those
remain RF/endurance gates in #155/#156. Fixed-channel startup and resume retain
initial calibration. No new calibration timers or arbitrary sleeps are added.

The correction has **not yet been validated on hardware**. Review and causal
command-sequence/error-cleanup tests precede a bounded repeat using the corrected
helper. Successful reception must not erase the earlier failures or become a
claim that the root cause or automatic recovery is solved.

## December 2: generic retune failure after positive reception

An installed helper built from `52a515bfb1e697f672b42c3e7e668a1a88d2a7d3`
produced 31,759 Wi-Fi observations across channels 1, 6, and 11 before failing
approximately 9 minutes 42 seconds after starting. The last observation was on
channel 11 at epoch 1061; the retained failure identifies the attempted move
from channel 11 to channel 1. The saved diagnostic reports `operation=receive`,
`kind=other`, no MCU exchange or USB error, and no cleanup failure. The process
exited with failure and was reaped; reported cleanup was qualified as verified.
Other receivers continued, so the recording's later finish time is not the
ALFA failure time.

This is not evidence that the earlier MCU calibration timeout returned. The
retained fields do not identify the failing operation within the retune. The
host deliberately drains and discards arbitrary helper stderr rather than
retaining potentially sensitive, unbounded text. Reading indexed saved status
records cannot recover that discarded cause.

The diagnostic follow-up adds a fixed retune-stage vocabulary, typed register
poll failures (register, mask, and final busy value), and separate elapsed-time
and transfer-count drain-budget failures. Existing MCU and USB causes remain
available through the error chain. These optional fields contain no received
packet bytes or arbitrary error text. The change does not alter channel
programming, waits, retry policy, reset behavior, or cleanup requirements.

A future bounded reproduction can distinguish a busy register, unavailable
register, drain-budget failure, channel-configuration failure, or passive-RX
verification failure. A stage alone may still require a narrower follow-up;
these diagnostics are not a demonstrated hardware fix. Preserve the saved
failure and review the new helper and host decoder before another hardware
trial.
