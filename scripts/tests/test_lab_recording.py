"""Synthetic pages only. No hardware, filesystem captures or wall clock."""

import importlib.util
import json
from pathlib import Path
import unittest

SPEC = importlib.util.spec_from_file_location(
    "lab_recording", Path(__file__).parents[1] / "lab_recording.py")
lab = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lab)

WIFI = "wifi_observation"
BLE = "ble_observation"
PACKET = "ble_packet_observation"
EXPECTED = {"dual": [WIFI, BLE], "packet": [PACKET]}
FIX = dict(latitude=42.123, longitude=-101.321, fix_age_ms=20,
           host_fix_age_ms=5000, max_age_ms=5000, schema_version=1,
           source="gpsd", position_of="receiver_rig", association="host_processing_time",
           horizontal_datum="WGS84", coordinate_units="degrees", capture_time_synchronized=False)


def row(cursor, kind=WIFI, source="dual", fix=FIX):
    return dict(cursor=cursor, kind=kind, source_id=source,
                payload=dict(type=kind, mac="private-radio", receiver_location=fix))


def page(*rows, more=False, after=0):
    return dict(records=list(rows), next_after=rows[-1]["cursor"] if rows else after,
                has_more=more)


def active(first):
    return [row(first), row(first + 1, BLE), row(first + 2, PACKET, "packet")]


class RecordingTests(unittest.TestCase):
    def test_stream_multiple_polls_and_per_source_acquisition(self):
        pages = (p for p in [
            page(row(1, fix=None), row(3), more=True),
            page(row(4, PACKET, "packet", None), row(5, BLE, fix=None)),
            page(after=5), page(row(7, PACKET, "packet")),
        ])
        result = lab.summarize(pages)
        self.assertEqual((result["first_cursor"], result["next_after"]), (1, 7))
        self.assertEqual((result["records"], result["observations"]), (5, 5))
        self.assertEqual(result["sources"]["dual"], dict(
            kinds={WIFI: 2, BLE: 1}, observations=3, fresh=1,
            missing_initial=1, missing_after=1, stale=0))
        self.assertEqual(result["sources"]["packet"]["missing_initial"], 1)
        for secret in ("private-radio", "latitude", "42.123", "-101.321"):
            self.assertNotIn(secret, json.dumps(result))

    def test_incomplete_or_inconsistent_pages(self):
        for pages in ([], [page(row(1), more=True)], [page(more=True)],
                      [page(row(1), more=True), page(after=1)],
                      [page(row(1) | {"payload": {}})],
                      [page(row(1), row(1))], [page(row(2)), page(row(1))],
                      [page(row(True))], [page(row(1)) | {"next_after": True}],
                      [page(row(1)) | {"next_after": 3}], [page(row(2)), page(after=1)],
                      [page() | {"has_more": 0}], [page() | {"records": [{}]}], [page(row(1, "bad kind"))]):
            with self.subTest(pages=pages), self.assertRaises(ValueError):
                lab.summarize(pages)
        with self.assertRaises(ValueError):
            lab.summarize([page(row(3))], start=3)

    def test_age_and_coordinate_bounds(self):
        for key, bad in (("source", "mock"), ("schema_version", True),
                         ("position_of", "target"), ("capture_time_synchronized", 0),
                         ("association", None), ("horizontal_datum", "other"),
                         ("coordinate_units", "radians"), ("max_age_ms", 5000.0),
                         ("fix_age_ms", 20.5), ("host_fix_age_ms", 30.0),
                         ("fix_age_ms", 5001), ("host_fix_age_ms", 5001), ("max_age_ms", 0),
                         ("max_age_ms", 5001), ("fix_age_ms", -1), ("host_fix_age_ms", None), ("latitude", True),
                         ("latitude", 91), ("longitude", -181), ("longitude", float("nan")),
                         ("max_age_ms", float("inf"))):
            with self.subTest(key=key, bad=bad):
                result = lab.summarize([page(row(1, fix=FIX | {key: bad}))])
                self.assertEqual(result["sources"]["dual"]["stale"], 1)

    def test_initial_acquisition_and_pause_diagnostics(self):
        before = lab.summarize([page(row(1, fix=None), *active(2))])
        resumed = lab.summarize([page(*active(10))])
        for p in (page(after=4), page(row(6, "scanner_health", "__airhound_session__")),
                  page(row(7, "airhound_device_detection"))):
            paused = lab.summarize([p], start=4)
            lab.verify_lifecycle(before, paused, resumed, EXPECTED)

    def test_legacy_reports_violate_pause(self):
        before = lab.summarize([page(*active(1))])
        resumed = lab.summarize([page(*active(10))])
        for kind in ("wifi", "ble", "drone"):
            paused = lab.summarize([page(row(5, kind))], start=3)
            with self.subTest(kind=kind), self.assertRaisesRegex(ValueError, "paused"):
                lab.verify_lifecycle(before, paused, resumed, EXPECTED)

    def test_reject_inconsistent_saved_summaries(self):
        before = lab.summarize([page(*active(1))])
        paused = lab.summarize([page(after=3)], start=3)
        resumed = lab.summarize([page(*active(10))])
        for patch in ({"records": 4}, {"observations": 0}, {"first_cursor": 0},
                      {"first_cursor": True}, {"next_after": 11}, {"next_after": 12.0}):
            with self.subTest(patch=patch), self.assertRaises(ValueError):
                lab.verify_lifecycle(before, paused, resumed | patch, EXPECTED)
        for patch in ({"fresh": 1}, {"fresh": 3, "missing_initial": -1},
                      {"stale": False}, {"observations": 3},
                      {"kinds": {WIFI: True, BLE: 1}}, {"kinds": {WIFI: 2, BLE: 1}}):
            altered = json.loads(json.dumps(before))
            altered["sources"]["dual"].update(patch)
            with self.subTest(patch=patch), self.assertRaises(ValueError):
                lab.verify_lifecycle(altered, paused, resumed, EXPECTED)
        hidden = lab.summarize([page(row(4))]) | {"observations": 0}
        with self.assertRaises(ValueError):
            lab.verify_lifecycle(before, hidden, resumed, EXPECTED)

    def test_reject_phase_violations(self):
        before, paused, resumed = page(*active(1)), page(after=3), page(*active(10))
        for first, middle, last, message in (
            (before, page(row(5)), resumed, "paused"),
            (before, page(after=4), resumed, "cursor"),
            (before, paused, page(*active(3)), "overlapping"),
            (page(row(1), row(3, PACKET, "packet")), paused, resumed, BLE),
            (before, paused, page(row(11, BLE), row(12, PACKET, "packet")), WIFI),
            (before, paused, page(row(10), row(11, BLE)), PACKET),
            (before, paused, page(*active(10), row(14, source="other")), "unexpected"),
            (before, paused, page(row(9, fix=None), *active(10)), "GNSS"),
            (before, paused, page(*active(10), row(14, fix=None)), "GNSS"),
            (before, paused, page(*active(10), row(14, fix={})), "GNSS"),
        ):
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                start = 3 if middle["records"] else middle["next_after"]
                lab.verify_lifecycle(lab.summarize([first]), lab.summarize([middle], start=start),
                                     lab.summarize([last]), EXPECTED)


if __name__ == "__main__":
    unittest.main()
