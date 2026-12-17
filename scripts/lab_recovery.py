"""Validate saved diagnostic receipts without opening devices or emitting identities."""

import math
import re


def _require(condition, message):
    if not condition:
        raise ValueError(message)


def _object(value):
    _require(isinstance(value, dict), "missing or invalid receipt object")
    return value


def _count(value, minimum=1):
    _require(type(value) is int and value >= minimum, "invalid evidence count")
    return value


def _seconds(value):
    _require(type(value) in (int, float) and 0 <= value < math.inf, "invalid timestamp")
    return value


_BOOT = re.compile(
    r"INFO - Firmware evidence: revision=([0-9a-f]{40}) dirty=false "
    r"reset_pro=Some\((ChipPowerOn|CoreMwdt1)\) reset_app=Some\(Cpu1Cpu0\) prior_fatal_hook=false"
)
_PROGRESS = re.compile(
    r"INFO - Progress evidence: valid=true version=1 selftest=true revision=([0-9a-f]{40}) "
    r"dirty=0 mode=1 feeder=([0-9a-f]{8}) button=([0-9a-f]{8}) display=([0-9a-f]{8}) "
    r"uart=([0-9a-f]{8}) filter=([0-9a-f]{8})"
)
_FEED = re.compile(
    r"INFO - Watchdog diagnostic: configured=true selftest=true feed_progress=([0-9a-f]{6})03 "
    r"feed_ms=1000 timeout_ms=10000"
)


def watchdog(receipt: dict) -> dict:
    """Check the two boots and the retained selftest marker in a bounded M5 trial."""
    _object(receipt)
    _require(receipt.get("completed") is True and receipt.get("cleanup_ok") is True
             and receipt.get("no_flash") is True and receipt.get("errors") == []
             and _count(receipt.get("initial_host_reset_pulses")) == 1, "incomplete watchdog trial")
    duration = _seconds(receipt.get("observation_seconds"))
    events = receipt.get("events")
    _require(isinstance(events, list), "missing watchdog events")
    revision = receipt.get("revision")
    boots = []
    feeds = [[], []]
    banner_seen = False
    retained = False
    previous = -1
    for event in events:
        line = _object(event).get("line")
        when = _seconds(event.get("received_after_seconds"))
        _require(previous <= when <= duration and isinstance(line, str), "invalid watchdog event")
        previous = when
        if line.startswith("INFO - Firmware evidence:"):
            boot = _BOOT.fullmatch(line)
            _require(boot and boot[1] == revision and len(boots) < 2, "unexpected firmware boot")
            if boots:
                _require(len(feeds[0]) >= 2 and when > feeds[0][-1][0],
                         "missing pre-reset feed sequence")
            boots.append(boot[2])
            banner_seen = False
        elif line.startswith("INFO - Progress evidence:"):
            if len(boots) == 1 and line.startswith("INFO - Progress evidence: unavailable "):
                continue
            record = _PROGRESS.fullmatch(line)
            _require(len(boots) == 2 and not retained and record and record[1] == revision,
                     "missing or mismatched selftest marker")
            # A slot stores an update count above the low byte containing its phase.
            for slot in record.groups()[1:]:
                _require(int(slot[:6], 16) > 0 and slot[6:] in ("01", "02", "03"),
                         "invalid retained task slot")
            # The feeder first marks a completed feed, then marks before and
            # after each feed. A stalled executor cannot rewind its counter.
            feeder = int(record[2][:6], 16)
            _require(record[2][6:] == "03" and feeder % 2 == 1 and feeder >= feeds[0][-1][1],
                     "retained feeder contradicts pre-reset progress")
            retained = True
        elif line.startswith("INFO - Watchdog diagnostic:"):
            feed = _FEED.fullmatch(line)
            _require(feed and (len(boots) == 1 or retained), "unexpected watchdog diagnostic")
            samples = feeds[len(boots) - 1]
            counter = int(feed[1], 16)
            _require(counter % 2 == 1 and (not samples or
                     (when > samples[-1][0] and counter > samples[-1][1])),
                     "watchdog feeding did not advance")
            samples.append((when, counter))
        elif re.fullmatch(r"INFO - AirHound v[0-9.]+ starting on m5stickc_plus2", line):
            _require(boots and not banner_seen and not feeds[len(boots) - 1],
                     "unexpected startup banner")
            banner_seen = True
        else:
            raise ValueError("unrecognized watchdog event")

    _require(boots == ["ChipPowerOn", "CoreMwdt1"] and retained and min(map(len, feeds)) >= 2,
             "incomplete watchdog recovery evidence")
    return {"watchdog_resets": 1, "retained_selftest": True,
            "feeds_before": len(feeds[0]), "feeds_after": len(feeds[1]),
            "cleanup_reported": True}


def _phase(result, phase):
    _object(result)
    _require(result.get("phase") == phase and result.get("errors") == []
             and all(result.get(key) is True for key in
                     ("start_attempted", "accepted", "phase_passed", "cleanup_verified")),
             "incomplete capture phase")
    for key in ("run_id", "service_instance", "request_id"):
        _require(isinstance(result.get(key), str) and result[key].strip(), "missing capture identity")
    cleanup = _object(result.get("cleanup"))
    terminal = _object(cleanup.get("terminal"))
    success = phase == "reacquire"
    _require(cleanup.get("verified") is True and cleanup.get("terminal_success") is success
             and cleanup.get("finish_request_error") is None and cleanup.get("last_status_error") is None
             and (not success or terminal.get("error") is None)
             and terminal.get("active") is False and terminal.get("run_id") == result["run_id"]
             and terminal.get("state") == ("finished" if success else "failed"),
             "capture release not established")
    summaries = _object(terminal.get("receiver_summaries"))
    receiver = _object(summaries.get("alfa-mt7610u"))
    _require(receiver.get("state") == ("stopped" if success else "failed"),
             "unexpected receiver state")
    cursors = result.get("baseline_cursors")
    after = _count(result.get("baseline_after"), 0)
    _require(isinstance(cursors, list) and cursors and
             all(_count(cursor) > after for cursor in cursors) and cursors == sorted(set(cursors)),
             "missing or invalid baseline")
    saved = _count(result.get("saved_sample_observations"))
    _require(saved <= 100, "saved sample exceeds page size")
    return terminal, receiver, saved


def disconnect(fault: dict, reacquire: dict) -> dict:
    """Distinguish host release after USB failure from hardware cleanup."""
    terminal, receiver, fault_saved = _phase(fault, "disconnect")
    _, _, fresh_saved = _phase(reacquire, "reacquire")
    _require(fault["service_instance"] == reacquire["service_instance"]
             and fault["run_id"] != reacquire["run_id"]
             and fault["request_id"] != reacquire["request_id"]
             and fault["baseline_cursors"][-1] < reacquire["baseline_after"],
             "unrelated or reused capture")
    diagnostics = _object(receiver.get("diagnostics_v1"))
    error = terminal.get("error")
    first = _object(fault.get("first_failure"))
    _require(first.get("active") is False and first.get("last") == terminal
             and first.get("storage_recovery") == {"pending": False, "error": None}
             and fault.get("fault_terminal") == terminal
             and _object(diagnostics.get("last_failure")).get("kind") == "usb"
             and isinstance(error, str) and "radio cleanup unconfirmed" in error.split("; ")
             and "reaped=true" in error.split("; ")
             and "reported_cleanup=Some(false)" in error.split("; ")
             and "cleanup_acknowledgement_qualified=false" in error.split("; "),
             "missing USB failure or ambiguous cleanup evidence")
    observed = _count(reacquire.get("reacquire_observations"))
    _require(observed > len(reacquire["baseline_cursors"]) and observed >= fresh_saved,
             "no fresh observations")
    return {"fault_saved": fault_saved, "reacquire_saved": fresh_saved,
            "reacquire_observations": observed, "host_release_reported": True,
            "fault_radio_cleanup_confirmed": False}
