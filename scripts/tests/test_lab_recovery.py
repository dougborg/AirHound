import importlib.util
import json
from pathlib import Path
import unittest

SPEC = importlib.util.spec_from_file_location("lab_recovery", Path(__file__).parents[1] / "lab_recovery.py")
lab = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lab)


def trial():
    revision = "a" * 40
    boot = (f"INFO - Firmware evidence: revision={revision} dirty=false "
            "reset_pro=Some(ChipPowerOn) reset_app=Some(Cpu1Cpu0) prior_fatal_hook=false")
    feed = ("INFO - Watchdog diagnostic: configured=true selftest=true "
            "feed_progress=00000103 feed_ms=1000 timeout_ms=10000")
    record = (f"INFO - Progress evidence: valid=true version=1 selftest=true revision={revision} "
              "dirty=0 mode=1 feeder=00000303 button=00000102 display=00000203 "
              "uart=00000a01 filter=00000b03")
    lines = [boot, feed, feed.replace("0103", "0303"), boot.replace("ChipPowerOn", "CoreMwdt1"),
             record, feed, feed.replace("0103", "0303")]
    return dict(completed=True, cleanup_ok=True, errors=[], no_flash=True, revision=revision,
                initial_host_reset_pulses=1, observation_seconds=600,
                events=[dict(received_after_seconds=i * 30, line=line) for i, line in enumerate(lines)])


def phase(fresh):
    run = "private-new" if fresh else "private-old"
    receiver = {"state": "stopped" if fresh else "failed"}
    terminal = dict(run_id=run, active=False, state="finished" if fresh else "failed",
                    receiver_summaries={"alfa-mt7610u": receiver})
    after = 20 if fresh else 10
    result = dict(phase="reacquire" if fresh else "disconnect", run_id=run,
                  service_instance="private-service", request_id="request-" + run,
                  start_attempted=True, phase_passed=True, accepted=True, errors=[],
                  cleanup_verified=True, baseline_after=after, baseline_cursors=[after + 1],
                  saved_sample_observations=2,
                  cleanup=dict(verified=True, terminal_success=fresh, terminal=terminal))
    if fresh:
        result["reacquire_observations"] = 4
    else:
        receiver["diagnostics_v1"] = {"last_failure": {"kind": "usb"}}
        terminal["error"] = ("radio cleanup unconfirmed; reaped=true; reported_cleanup=Some(false); "
                             "cleanup_acknowledgement_qualified=false")
        result["fault_terminal"] = terminal
        result["first_failure"] = dict(active=False, last=terminal,
                                       storage_recovery={"pending": False, "error": None})
    return result


class Recovery(unittest.TestCase):
    def test_bounded_reports(self):
        receipt = trial()
        stats = lab.watchdog(receipt)
        self.assertEqual((stats["feeds_before"], stats["feeds_after"]), (2, 2))
        self.assertNotIn(receipt["revision"], json.dumps(stats))
        report = lab.disconnect(phase(False), phase(True))
        self.assertTrue(report["host_release_reported"])
        self.assertFalse(report["fault_radio_cleanup_confirmed"])
        self.assertNotIn("private", json.dumps(report))

    def test_marker_identity_slots_and_progress(self):
        for index, old, new in ((3, "CoreMwdt1", "ChipPowerOn"), (4, "a" * 40, "b" * 40),
                                (4, "selftest=true", "selftest=false"), (4, "mode=1", "mode=0"),
                                (4, "00000203", "00000000"), (6, "0303", "0103")):
            with self.subTest(old=old):
                receipt = trial()
                event = receipt["events"][index]
                event["line"] = event["line"].replace(old, new)
                with self.assertRaises(ValueError):
                    lab.watchdog(receipt)

    def test_inconsistent_feed_and_boot_sequences(self):
        for index, old, new in [
            (4, "feeder=00000303", "feeder=00000103"),
            (4, "feeder=00000303", "feeder=00000302"),
            (2, "00000303", "00000203"),
        ]:
            with self.subTest(new=new), self.assertRaises(ValueError):
                receipt = trial()
                event = receipt["events"][index]
                event["line"] = event["line"].replace(old, new)
                lab.watchdog(receipt)
        for index in (2, 3, 6):
            with self.subTest(index=index), self.assertRaises(ValueError):
                receipt = trial()
                events = receipt["events"]
                events[index]["received_after_seconds"] = events[index - 1]["received_after_seconds"]
                lab.watchdog(receipt)
        receipt = trial()
        receipt["events"].append(dict(received_after_seconds=181,
                                     line="INFO - AirHound v0.2.0 starting on m5stickc_plus2"))
        with self.assertRaises(ValueError):
            lab.watchdog(receipt)

    def test_missing_or_malformed(self):
        for changes in (dict(completed=1), dict(cleanup_ok=False), dict(errors=["failed"]),
                        dict(initial_host_reset_pulses=True), dict(observation_seconds=float("nan")),
                        dict(events=[None]), dict(events=trial()["events"][:-1])):
            with self.assertRaises(ValueError):
                lab.watchdog({**trial(), **changes})
        for fresh in (False, True):
            for key in phase(fresh):
                with self.subTest(fresh=fresh, key=key):
                    pair = [phase(False), phase(True)]
                    del pair[int(fresh)][key]
                    with self.assertRaises(ValueError):
                        lab.disconnect(*pair)

    def test_release_and_saved_observations(self):
        for fresh in (False, True):
            for key, value in (("active", True), ("run_id", "unrelated"), ("state", "running")):
                pair = [phase(False), phase(True)]
                pair[int(fresh)]["cleanup"]["terminal"][key] = value
                with self.assertRaises(ValueError):
                    lab.disconnect(*pair)
            for value in (0, True, -1, "2"):
                pair = [phase(False), phase(True)]
                pair[int(fresh)]["saved_sample_observations"] = value
                with self.assertRaises(ValueError):
                    lab.disconnect(*pair)

    def test_distinct_capture_and_usb_diagnostics(self):
        for changes in (dict(service_instance="other"), dict(reacquire_observations=1),
                        dict(baseline_cursors=[20]), dict(request_id=phase(False)["request_id"])):
            with self.assertRaises(ValueError):
                lab.disconnect(phase(False), {**phase(True), **changes})
        fault = phase(False)
        fault["fault_terminal"]["error"] = "reaped=true; reported_cleanup=Some(true)"
        with self.assertRaises(ValueError):
            lab.disconnect(fault, phase(True))
        fault = phase(False)
        receiver = fault["fault_terminal"]["receiver_summaries"]["alfa-mt7610u"]
        receiver["diagnostics_v1"]["last_failure"]["kind"] = "other"
        with self.assertRaises(ValueError):
            lab.disconnect(fault, phase(True))
