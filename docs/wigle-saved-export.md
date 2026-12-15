# Export a saved recording to WiGLE CSV

Export creates a local CSV only. It does not upload, connect to WiGLE, start a
receiver, modify a recording, or acquire a new location. Use the existing
service to avoid copying its entire recording database.

## macOS

Connect to the service and find a finished or failed live run under **Recordings**.
Choose **Export WiGLE CSV…** on that row. Review the privacy notice and select a
new filename. The app shows how many Wi-Fi and Bluetooth rows it saved and why
it skipped other records. **Cancel Export** leaves capture controls available.
Check the destination before retrying if cancellation coincided with completion.

## Command line

```sh
airhound-hostd client --socket /path/to/control.sock recordings --limit 20
airhound-hostd client --socket /path/to/control.sock export-wigle \
  --run-id RUN_ID --output /path/to/new.csv
```

The file is written on the client machine. The service supplies existing bounded
metadata and record pages, scoped to the selected run. No new service API is
required. The client retains one page (100 records, subject to the existing
512 KiB page bound), not the whole run. Exporting a large run can take time.

For an explicit local saved database or snapshot, without a service:

```sh
airhound-hostd export-wigle --database /path/to/saved.sqlite \
  --run-id RUN_ID --output /path/to/new.csv
```

Only terminal `finished` or `failed` live recordings are accepted. Failed runs
can contain useful committed observations; successful export does not change
or certify their capture outcome. Replay/import runs and active/paused runs are
rejected. Select a different output name for each export. Existing files and
symlinks are never overwritten. A private temporary sibling is streamed and
published only after the complete run count and cursor sequence validate;
normal errors remove that temporary and leave no completed CSV. A process crash
or forced termination can leave a private `.partial` file; it is not a completed
export and can be removed manually.

The command prints JSON with `records_examined`, `exported_wifi`, `exported_ble`
and a `skipped` reason/count map. Counts cover every retained record, including
health and detection records. Each skipped record receives the first failing
eligibility reason. A zero-row export still contains the two format headers and
reports its skips. It is not ready for upload simply because a file exists.

## Eligibility

This path exports `wifi_observation`, address-bearing `ble_observation`, and
strictly qualified live `ble_packet_observation` records. It requires a valid six-byte hardware
address (unicast for Wi-Fi; BLE random-address bits are preserved), a reported negative numeric RSSI (excluding the unavailable sentinel),
and available signal. CoreBluetooth UUID-only records are skipped.

For MT7610U observations, saved export also accepts a negative signal estimate
from the receiver's EEPROM formula when the retained provenance is consistent.
The report counts those rows in `exported_wifi` and separately in
`exported_estimated_wifi`. The latter is a subset. The standard CSV has no
calibration column, so keep the recording to distinguish estimates from
measurements. The same rules apply to older recordings with the original
estimate fields. Missing estimates stay missing.
Unqualified packet-only, raw firmware-protocol, cellular, imported, legacy duplicate match and
non-observation records are skipped explicitly. It never synthesizes a MAC,
RSSI, security mode, frequency, or transmitter location.

Host-normalized AirHound serial BLE observations use `mac` and `mfr`, rather
than the native adapter's `address` and `manufacturer_id`. These aliases are
accepted only with the normalizer's transport, identity, summary-completeness,
device-uptime timestamp and generation metadata. The retained producer record
is reparsed by the production firmware validator and its validated fields must
match the normalized summary. Arbitrary `mac` aliases on native/unknown BLE
records are not accepted. The serial device uptime is never treated as UTC;
these rows still require the same retained GPS association. Raw firmware
`ble`/`wifi` records and legacy duplicate match rows remain excluded.

CatSniffer/Sniffle packet rows require schema 1, explicit `replay=false`, matching
record/session identity and matching transport/snapshot identity, a complete CRC-valid advertising packet, a public or
random air address, and a complete single-packet `raw_ble_packet` advertisement
with available RSSI and no omitted/truncated payload fields. Missing addresses,
CRC uncertainty, requests/data packets, malformed advertisements and unfinished
extended chains are skipped. Manufacturer ID comes from the first retained
manufacturer record, matching the live writer. The raw packet timestamp is not
assumed synchronized with GPS: the same stored host-processing association and
freshness checks determine the exported time and location.

Location must already be retained on that observation as version 1 gpsd
`receiver_location`: receiver-rig position, WGS84 degrees, associated at host
processing time. Fix and host-fix ages must be within 5 seconds; future fixes,
inconsistent ages, invalid coordinates and storage receipt times more than
5 seconds after association are skipped. This is a conservative export policy,
not proof that radio capture and GNSS clocks were synchronized. No GPS stream
is replayed or joined to records after the fact. Historical CoreLocation-only
rows without this retained evidence are skipped, even if the original live
CSV had a position.

`FirstSeen` is the stored location association timestamp in UTC, not export
time or a claimed RF timestamp. Optional altitude remains mean-sea-level meters;
missing altitude/accuracy remain blank. For MT7610U rows the exporter uses the AP's advertised channel when
available, falls back to the receive channel, and derives the corresponding
center frequency. Other Wi-Fi rows retain the reported frequency or leave it
blank when unknown. Unknown security stays blank, never `[OPEN]`.

The [primary WiGLE v1.6 specification](https://api.wigle.net/csvFormat-1_6.html)
and [WiGLE's own CSV writer](https://github.com/wiglenet/wigle-wifi-wardriving/blob/main/wiglewifiwardriving/src/main/java/net/wigle/wigleandroid/background/ObservationUploader.java)
define the metadata pre-header, 14-column order, UTC timestamp and decimal
Bluetooth manufacturer ID. AirHound reuses its CSV escaping/writer and now writes
known manufacturer IDs as decimal (also correcting the live CSV writer's prior
hexadecimal output). No server import acceptance has been claimed or tested.

Export currently writes one row per eligible observation. Several receivers
can hear the same device at one location. The CSV has no receiver column, and
time is recorded to the second, so different observations can produce identical
rows. Keep the original recording for per-receiver comparisons.

The CSV contains wireless identifiers and precise receiver positions. Review
its contents and the skip report before any separate manual upload.

The configured session receiver ID is separate from the Sniffle transport ID.
Storage `source_id` must match `session_source.receiver_id`; packet `source_id`
(`sniffle:<port>`) must match `advertisement.receiver_id`. They are not required
to equal each other. Tests use the production packet decoder and source-envelope
writer with distinct identities.

For Bluetooth, the WiGLE specification defines `Channel` as 0 and `Frequency`
as a Bluetooth device-type code, not receive frequency in MHz. Consequently this
export does not place CatSniffer's RF channel or derived MHz into that column.
The original recording and existing alias-aware receiver metadata projection
retain those values; aliased/unknown RF channels are never guessed. BLE CSV
channel/frequency retain the existing writer's 0/unknown-device-type convention.
