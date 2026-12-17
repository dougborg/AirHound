# Firmware observation streaming

Both firmware variants now attempt to emit every parsed WiFi/BLE observation
while scanning is enabled. Repeated sightings remain repeated events; this is
not a deduplicated inventory or a raw packet capture. Parser/radio limitations
still apply (including the current short BLE advertising buffer).

Ordinary observations use the existing `wifi` and `ble` records with `match: []`
and no `rule`. Matched observations carry reasons and the first matched rule.
Only matching observations increment signature-hit counters or trigger alerts.
The configured RSSI threshold controls matching/alerts, not observation export.
Disabling a radio in configuration suppresses its observations; stopping scanning
suppresses processing of newly consumed scan events. Already queued output may
still drain. Decoded drone records supplement the original observation; consumers
must not count these two representations as two distinct devices.

This expands the v1 schema to allow empty match arrays and adds `stream_stats`.
Existing clients that assume every WiFi/BLE message is an alert must check match
metadata instead. Strict validators need the updated schema. Desktop hostd can ingest this stream through the explicit
[AirHound serial source](airhound-serial-source.md); BLE GATT subscriber ingestion
remains separate work. Examples are in `schemas/examples/*-observation.device.json`.

## Experimental M5 runtime BLE channels

One standard `m5stickc` image supports automatic scanning, fixed channel 37,
38 or 39, and ordered rotation. AirHound can divide those channels across
receivers. Set [ble_scan in the serial source](airhound-serial-source.md#optional-m5-ble-scan-plan)
before starting a session. The setting survives a host disconnect until the
next command or device reset. Choose automatic explicitly to undo a prior
selection. Without a plan the host only listens.

The default at power-up is controller-managed scanning. Legacy
`m5-ble-ch37`, `m5-ble-ch38` and `m5-ble-ch39` features set only the boot
default. Each runtime change stops the legacy scan, checks the original ESP32
[internal scan selector](https://github.com/espressif/esp-idf/issues/4705#issuecomment-705937243)
echo and resumes with duplicate filtering disabled. A timeout or rejection
ends BLE ingestion. Wi-Fi hopping is independent. Recheck this ABI when
updating `esp-wifi-sys-esp32` from 0.1.0.

To keep startup stack space, the M5 stores its 32-entry watchlist in PSRAM
and stages two outgoing GATT records. Slow GATT subscribers may see more
drops. UART and incoming scan queues retain their existing capacities.

`configured_scan_channel` records the selection when a batch reaches the
firmware. It is absent in automatic mode and during transitions. HCI provides
no per-packet receive channel. AirHound leaves measured channel and frequency
unset. Retuning can miss packets and the controller can buffer reports.
Update strict device-message validators before consuming this extension.
Older hostd builds may retain the field only in `producer_record`.

Pass `--expect-ble-channel 37` to `scripts/monitor-firmware.py` to check that
every BLE record reports the selected configuration. Use the matching value
for 38 or 39.

A fixed scanner can miss advertisers on other channels. For RF acceptance,
use a controlled advertiser with distinct payloads on 37, 38 and 39 and an
independent receiver to verify transmissions. Compare the automatic baseline
with each fixed setting. Require the expected payload, check for other-channel
leakage and repeat after reset. An echoed selector alone cannot verify RF
isolation.

## Delivery and loss

Radio callbacks and event processing never wait for a slow consumer. The
no_std M5 uses 20 compact scan-event slots and a [64-slot PSRAM UART
pool](m5-stream-performance.md). GATT forwarding has its own bounded queue. A `stream_stats` record is attempted every 30 seconds:

- `scan_drops`: parsed observations rejected by the scan queue.
- `output_drops`: serialized records rejected by the shared output queue.
- `ble_output_drops`: records rejected by the BLE output queue; no_std also
  counts records discarded at disconnect and records whose notification fails.
- `serialize_errors`: observation/drone records that could not fit the wire buffer.

Counters are cumulative wrapping u32 values since boot. Subtract successive
samples modulo 2^32 within one boot; reset the baseline after reboot. Stats are
also best-effort and may be lost during saturation. They do not count frames
missed by the radio, unsupported/malformed input rejected by parsers, or prove
that a remote client received a BLE notification. ESP-IDF notification delivery
errors are not measurable through these queue counters.

No connected client means BLE forwarding is inactive, not a reported drop.
The no_std M5 build emits serial records at **460800 baud**; other builds retain
115200. Boot-ROM/bootloader output still uses 115200, so early boot bytes may
look garbled when monitoring at the application rate. A newline separates the
application logs after the baud switch. Records have diagnostic log prefixes;
a USB reader must strip log framing and ignore non-JSON diagnostics. BLE records
are split into 20-byte notifications with newline padding at the end. Reassemble
through the terminating newline and ignore empty lines; discard partial records
when the connection ends. A slow BLE subscriber or busy RF environment can exceed
transport capacity. This is broader visibility, not lossless RF capture.

Raw observations include nearby identifiers. Keep captures private; publish
aggregate validation results only.

## Validation tooling

`scripts/monitor-firmware.py` reports `observation_counts` separately for ordinary
and matched WiFi/BLE records, and retains only numeric `stream_stats` samples.
It omits wireless identifiers from its summary. A passing monitor run establishes
startup/stability checks; inspect the loss counters separately before claiming
complete delivery. Serial validation does not validate BLE subscriber throughput.

## Detection evidence

Matched observations also produce a bounded `detection` companion record. This
adds one best-effort queue entry per match; it shares existing output-drop and
serialization-error counters. Counts and observations remain independent of
audible alert policy. See [evidence and alert policy](detection-evidence.md) for
record association, bounds, conservative defaults, and current limitations.
