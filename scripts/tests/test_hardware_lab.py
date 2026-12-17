import contextlib
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("hardware_lab", ROOT / "hardware-lab.py")
lab = importlib.util.module_from_spec(SPEC)
with patch.object(sys, "path", [str(ROOT), *sys.path]):
    SPEC.loader.exec_module(lab)


class Service:
    instance = "test-service"
    run = "test-run"
    state = "paused"
    cursor = 1

    def __call__(self, command, *args):
        if command == "status":
            return dict(instance_id=self.instance)
        if command == "capture-status":
            status = dict(state=self.state, run_id=self.run, active=self.state == "paused")
            if status["active"]:
                return status
            return dict(active=False, last=status, storage_recovery=dict(pending=False, error=None))
        if command == "devices":
            return dict(devices=[dict(path="private", candidates=[dict(kind="serial")])])
        if command != "records" or args[:2] != ("--run-id", self.run):
            raise AssertionError(command)
        fix = dict(schema_version=1, source="gpsd", position_of="receiver_rig",
                   association="host_processing_time", horizontal_datum="WGS84",
                   coordinate_units="degrees", capture_time_synchronized=False,
                   latitude=1, longitude=2, max_age_ms=5000, host_fix_age_ms=5, fix_age_ms=4)
        row = dict(cursor=self.cursor, source_id="a", kind="wifi_observation",
                   payload=dict(type="wifi_observation", receiver_location=fix, ssid="private"))
        return dict(records=[row] if self.cursor > int(args[3]) else [],
                    next_after=self.cursor, has_more=False)


class HardwareLabTests(unittest.TestCase):
    def test_phases_and_binding(self):
        service = Service()
        a = lab.phase(service)
        b = lab.phase(service, a)
        service.state = "finished"
        service.cursor = 7
        c = lab.phase(service, b)
        expected = dict(a=["wifi_observation"])
        self.assertEqual(lab.lifecycle([a, b, c], expected)["observations"], 2)
        for key in ("run", "instance", "phase", "start"):
            with self.subTest(key=key), self.assertRaises(ValueError):
                lab.lifecycle([a, b, {**c, key: "other"}], expected)
        service.instance = "changed"
        with self.assertRaises(ValueError):
            lab.phase(service, b)

    def test_reject_wrong_state_and_restarted_service(self):
        service = Service()
        service.state = "running"
        with self.assertRaises(ValueError):
            lab.phase(service)
        service.state = "paused"

        def restart(command, *args):
            if command == "records":
                service.instance = "changed"
            return service(command, *args)

        with self.assertRaises(ValueError):
            lab.phase(restart)

    def test_private_exclusive_receipt(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(lab, "client", return_value=Service()):
            path = Path(tmp) / "sample.json"
            args = ["--socket", "example", "--hostd", "example"]
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                lab.main(["doctor", *args])
                command = ["sample", *args, "--out", str(path)]
                lab.main(command)
                with self.assertRaises(FileExistsError):
                    lab.main(command)
            self.assertEqual(path.stat().st_mode & 0o077, 0)
            self.assertNotIn("private", out.getvalue() + path.read_text())
            self.assertNotIn("latitude", json.dumps(lab.load(path)))

    def test_forbid_mutation(self):
        with self.assertRaises(ValueError):
            lab.client("unused", "unused")("start")
