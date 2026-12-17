import json
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[2] / ".github/scripts/catalog-preview.mjs"
URL = "https://github.com/dougborg/AirHound/releases"
TAG = "airhound-v1.2.3"


class CatalogTests(unittest.TestCase):
    def test_verified_preview_only_and_retry(self):
        names = ["SHA256SUMS", "airhound-source.tar.gz"]
        for board in ("xiao", "m5stickc"):
            names.extend([f"airhound-{board}.bin", f"airhound-{board}-std.bin"])
        for platform in ("linux-x86_64", "macos-arm64"):
            names.extend([f"airhound-desktop-{platform}.tar.gz", f"mt7610u-lab-{platform}.tar.gz",
                          f"mt7610u-lab-{platform}-source.tar.gz"])
        assets = [dict(name=n, size=10, browser_download_url=f"{URL}/download/{TAG}/{n}") for n in names]
        info = dict(tag_name=TAG, prerelease=True, published_at="2026-02-02T00:00:00Z",
                    html_url=f"{URL}/tag/{TAG}", assets=assets)
        with tempfile.TemporaryDirectory() as tmp:
            metadata = Path(tmp) / "metadata.json"
            output = Path(tmp) / "catalog.json"
            output.write_text(json.dumps(dict(checkedAt="2026-01-01T00:00:00Z", releases=[])))

            def update(**changes):
                metadata.write_text(json.dumps({**info, **changes}))
                return subprocess.run(["node", SCRIPT, metadata, TAG, output], capture_output=True).returncode

            self.assertEqual(update(), 0)
            previous = output.read_bytes()
            self.assertEqual(json.loads(previous)["releases"][0]["tag"], TAG)
            self.assertEqual(update(), 0)
            for change in (dict(draft=True), dict(assets=assets[:-1]), dict(prerelease=False)):
                self.assertNotEqual(update(**change), 0)
            self.assertEqual(output.read_bytes(), previous)
