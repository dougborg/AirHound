# AirHound firmware as a desktop receiver

The `airhound_serial` source records the existing firmware's WiFi and BLE
observation stream into the same durable session as other receivers. Select a
known AirHound device explicitly: a WCH/CP210x USB bridge alone does not identify
its attached firmware. Opening a UART may reset the board, even without a
bootloader handshake. Passive discovery does not open generic serial ports.

## Configure a receiver

Use the device's actual port and application baud rate. The no_std M5StickC Plus2
build uses 460800; other firmware commonly uses 115200. For example:

```json
{
  "version": 1,
  "alert_policy": "silent",
  "receivers": [
    {
      "id": "m5",
      "source": {
        "kind": "airhound_serial",
        "port": "/dev/cu.REPLACE_WITH_VERIFIED_PORT",
        "baud": 460800
      }
    }
  ]
}
```

Import the plan in the macOS app, or pass it to `airhound-hostd client start
--session-config PLAN --request-id UNIQUE_ID` with the configured service socket.
The same source works in standalone `--session-config` capture. Validation checks
configuration and duplicate serial resources; it does not open the board or
establish RF readiness. A Sniffle source and an AirHound source cannot claim the
same port, including macOS `cu`/`tty` aliases.

The source uses 8N1 without hardware flow control. With `ble_scan` omitted, the
host sends no commands. It leaves DTR/RTS alone, though the OS or USB bridge
can still change those lines on open.
Close other serial monitors first. Port ownership stays exclusive until finish.

## Optional M5 BLE scan plan

For compatible M5StickC Plus2 firmware, add a `ble_scan` object inside `source`
beside `baud`. Leave it out for older firmware or to listen without changing
the device's current scan policy.

| Value of `ble_scan` | Requested behavior |
| --- | --- |
| `{"mode":"automatic"}` | Explicitly return BLE channel selection to the device. |
| `{"mode":"fixed","channel":37}` | Select one primary advertising channel, 37, 38 or 39. |
| `{"mode":"rotating","channels":[37,38,39],"dwell_ms":1000}` | Cycle through two or three distinct primary channels in list order. Dwell per channel is 250–60000 ms inclusive. |
| `{"mode":"coordinated"}` | Split unassigned primary channels across participating M5 receivers at session resolution. |

The resolver reserves fixed channels and every channel in explicit rotations,
then assigns unpinned Sniffle receivers. It distributes remaining channels in
ascending order, round-robin across coordinated M5s in session order. With two
M5s and no reservations the first rotates between 37 and 39 at 1000 ms per
channel and the second stays on 38. A receiver assigned one channel stays fixed.
If fewer channels remain than coordinated receivers, validation fails.
Automatic and listen-only M5s reserve no channels and can overlap these plans.

Use `airhound-hostd session validate --config PLAN` to inspect
`resolved_config` and `requested_assignment.ble_scan` without opening ports.
When a plan is present, the host waits up to 10 seconds after opening the port
or detecting a reboot for `INFO - AirHound BLE control v1`. It then sends one
request with a fresh token and waits up to 10 seconds for an acknowledgement
matching both the token and plan. The host discards producer records until
confirmation and repeats the handshake on reconnect. A timeout leaves the
receiver unavailable. An acknowledgement confirms the request was accepted.
It cannot establish which channel carried a packet or whether retuning lost
observations.

### Preview the same plan in three clients

The [two-M5 example](../clients/examples/m5-coordinated.json) uses placeholder
ports. You can validate it unchanged. Replace both ports with verified endpoints
before using it for capture.

From the repository root, run the standalone CLI preview with

```sh
PLAN=clients/examples/m5-coordinated.json
airhound-hostd session validate --config "$PLAN"
```

For an existing [local service](shared-backend-api.md), set `SOCKET` to the
absolute path of its Unix socket. These commands use the same session file.

```sh
airhound-hostd client --socket "$SOCKET" validate --session-config "$PLAN"
airhound-tui --socket "$SOCKET" --session "$PLAN"
```

In the [TUI](../clients/tui/README.md), press **v** to read and validate the
file, then **Page Down** to inspect assignments. Edit the file and press **v**
again to check a different selection.

For [MCP](../clients/mcp/README.md), configure `airhound-mcp --socket "$SOCKET"`
as a stdio server. Call `validate_session` with the session **object** under
`config`. Generate the arguments from the same file with `jq '{config: .}' "$PLAN"`.

Check `receivers[].requested_assignment.ble_scan` in each result. Expect
`first` to rotate through 37 and 39 with 1000 ms dwell and `second` to stay
on 38. Readiness remains `unverified`. MCP and TUI can preview the plan only.
Applying it requires starting a session with a capture-capable client.

## What the recording means

- `wifi_observation` and `ble_observation` contain host evaluation using the
  current signature rules. `producer_record` retains the original firmware
  record, including its own match hints, separately.
- Producer `detection` events remain `airhound_device_detection` with an explicit
  unassociated-evidence label. An address and uptime pair is not a unique event
  identifier, so the host does not guess which observation they annotate.
- `ts` remains device uptime milliseconds, **not UTC or host capture time**.
  Connection and boot generations delimit reconnects and observed uptime resets.
  These generations are host boundaries, not hardware boot IDs. Reset detection
  uses periodic status uptime (normally every 30 seconds), so observations after
  an unexpected reboot can retain the preceding generation until the next status
  arrives. `boot_generation_basis` states that sampled limitation; it is not exact
  event-to-boot attribution. Status `uptime`
  is seconds. Original producer records are not changed.
- `airhound_device_status` retains the reported board, version, uptime and memory
  values. Active receiver identity is populated only after that status arrives;
  disconnect clears the current identity. WiFi/BLE health becomes running
  independently as records from each medium arrive.
- Firmware summaries do not contain full BLE advertising payloads/address types
  or WiFi security/frequency data. Missing fields remain unknown. Serial reception
  does not establish extended advertising or Coded PHY support. This initial path
  does not export these observations to WiGLE or attach host GPS to them.

The reader bounds each line to 4096 bytes, strips diagnostic/ANSI framing and
recovers at the next newline after malformed or oversized input. It reports
`host_dropped_records`, malformed/oversized counts, paused discards and reconnect
attempts separately from the device's `stream_stats`. Device counters cover their
reported queues, not all RF loss. Both output and device counters remain
best-effort; zero counters do not prove lossless scanning.

## Pause, finish and disconnection

Pause **pauses host observation ingestion**. The source keeps its port open and
drains/discards observations, avoiding an open/close reset cycle on resume. Health,
producer status and independently reported producer detection evidence remain
available. Already received records keep their original generation; paused
observations are not replayed as new sightings on resume.

Finish closes the serial transport. Neither action stops the device's autonomous
radios or changes its buzzer. Finish sends no reset to automatic scanning.
The optional BLE scan request is separate from the [GATT command protocol](protocol.md).

After a link/read failure the source reports unavailable and retries at two-second
intervals, at most ten consecutive unsuccessful attempts. The configured endpoint
must still identify the intended device; a newly named port requires a new plan.
No recognized record for 60 seconds is a transport timeout. The scanner has a
five-second shutdown budget. Physical unplug/replug acceptance is separate from
the synthetic EOF and framing tests.

See [firmware streaming](firmware-streaming.md) for producer limitations and the
[attached hardware matrix](attached-hardware-validation.md) for bounded live evidence.
