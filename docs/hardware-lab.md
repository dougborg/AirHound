# Hardware acceptance

Use `python3 scripts/hardware-lab.py` from the repo root with Python 3.12.
It reads the selected service or checks local JSON. It never starts or stops a
run, flashes firmware or changes device settings. Use [the hardware checklist](attached-hardware-validation.md)
for the physical checks and [receiver testing](../drivers/mt7610u/TESTING.md)
for a dedicated soak. Use a private directory outside the checkout for receipts.

## Five receivers and GPS

Set HOSTD to the trusted backend executable and SOCKET to the intended service
socket. Save this example as expected.json in your private directory. Match
the source IDs to your actual plan, including both radios on the M5.

```json
{
  "macos-wifi": ["wifi_observation"],
  "macos-bluetooth": ["ble_observation"],
  "m5stickc-plus2": ["wifi_observation", "ble_observation"],
  "catsniffer": ["ble_packet_observation"],
  "alfa-mt7610u": ["external_wifi_observation"]
}
```

```sh
lab() { python3 scripts/hardware-lab.py "$@"; }
rig() { lab "$1" --hostd "$HOSTD" --socket "$SOCKET" "${@:2}"; }
rig doctor
# Confirm idle_and_recovery_clear and verify the selected bindings in the GUI.
# Start, verify live observations and a GPS fix, then Pause and let buffers drain.
rig sample --out "$DIR/before.json"
# Leave paused. Check the controls, uptime and buttons before sampling again.
rig sample --previous "$DIR/before.json" --out "$DIR/paused.json"
# Resume, check each source, then Finish and confirm in the sheet.
rig sample --previous "$DIR/paused.json" --out "$DIR/end.json"
lab lifecycle --expected "$DIR/expected.json" "$DIR/before.json" "$DIR/paused.json" "$DIR/end.json"
rig doctor
```

Use bash or zsh and set DIR first. Each sample reads at most 500 pages and
100,000 records since the previous sample. Each client invocation has a ten
second timeout. Keep trials short. Receipts are create-only and include local
run, instance and source IDs, cursors and counts. Keep them private. If a
sample fails, check the service instance, phase, volume and output path before
retrying. Never splice runs.

A pass means the supplied snapshots show observations for every required kind
before and after the measured pause, none during that interval, and fresh GPSD
attribution (up to five seconds old). Each source can acquire its first fix
during the first phase. Legacy wifi, ble and drone sightings also fail the
pause check. Status updates and unassociated device evidence can continue.
The operator confirms the actual Resume gesture,
resource release, unchanged setup, and reopening and browsing the saved run.
Candidate counts alone cannot establish readiness. M5 Wi-Fi reports channel
in `ch`. The M5 BLE advertising report has no receive channel.

## Offline recovery checks

```sh
lab watchdog "$DIR/receipt.json"
lab disconnect "$DIR/fault.json" "$DIR/reacquire.json"
```

These accept existing diagnostic receipts. The [synthetic examples](../scripts/tests/test_lab_recovery.py)
show the JSON layout. Record the diagnostic build revision and ordered
firmware evidence lines with relative offsets, including both boots and
watchdog feed samples. Record the reset count and actual cleanup result.
The watchdog check requires a clean self-test build, retained progress for
five tasks and renewed feeding. Normal production logs cannot prove this.

For the original MT7610U fault trial, retain the baseline cursor sample,
first failure, terminal service status, verified cleanup and saved sample
count. Collect the same evidence from a distinct reacquisition run on the
same service after reconnection. The check distinguishes host release from
unconfirmed radio cleanup. These checks trust operator-supplied receipts.
They cannot witness a button press or a physical disconnect.

Run the synthetic suite without hardware with
`python3 -B -m unittest discover -s scripts/tests -p 'test_*lab*.py'`.
