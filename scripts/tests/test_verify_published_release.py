import hashlib
import importlib.util
import io
import json
from pathlib import Path
import plistlib
import struct
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("published", Path(__file__).parents[1] / "verify-published-release.py")
published = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(published)
REVISION = "a" * 40


def image(chip):
    data = bytearray(48)
    data[0:2] = bytes([0xE9, 1])
    data[12] = chip
    data[23] = 1
    data[28] = 4
    data[32] = 1
    data[47] = 0xEF ^ 1
    return data + hashlib.sha256(data).digest()


def merged(chip, capacity=4096):
    data = bytearray(65536)
    start = 0 if chip else 4096
    data[start:start + 80] = image(chip)
    entry = struct.pack("<HBBII20x", 0x50AA, 0, 0, 65536, capacity)
    data[32768:32832] = entry + b"\xeb\xeb" + b"\xff" * 14 + hashlib.md5(entry, usedforsecurity=False).digest()
    return data + image(chip)


class PublishedRelease(unittest.TestCase):
    def test_esp_boards_and_corruption(self):
        for chip in (0, 9):
            published.firmware(merged(chip), chip)
            for offset in (32768, 65536 + 12, 65536 + 28, 65536 + 32, -1):
                data = merged(chip)
                data[offset] ^= 0xFF
                with self.subTest(chip=chip, offset=offset), self.assertRaises(ValueError):
                    published.firmware(data, chip)
            for data in (merged(chip, 79), merged(chip)[:-1], merged(chip) + b"x"):
                with self.assertRaises(ValueError):
                    published.firmware(data, chip)

    def test_source_archive_requires_git_revision(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "airhound-source.tar.gz"
            for headers in ({"comment": REVISION}, {"comment": "b" * 40}, {}):
                with tarfile.open(path, "w:gz", format=tarfile.PAX_FORMAT, pax_headers=headers) as archive:
                    archive.addfile(tarfile.TarInfo("airhound-source/LICENSE"))
                if headers.get("comment") == REVISION:
                    published.package(path, REVISION, "10", "1.0.0")
                else:
                    with self.assertRaisesRegex(ValueError, "source archive revision"):
                        published.package(path, REVISION, "10", "1.0.0")

    def test_manifest_has_tag_revision_version_and_platform(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "airhound-desktop-linux-x86_64.tar.gz"
            with tarfile.open(path, "w:gz") as archive:
                data = json.dumps(dict(git_commit=REVISION, release_version="1.0.0", platform="linux-x86_64")).encode()
                member = tarfile.TarInfo("airhound-desktop-linux-x86_64/manifest.json")
                member.size = len(data)
                archive.addfile(member, io.BytesIO(data))
            published.package(path, REVISION, "10", "1.0.0")
            with self.assertRaisesRegex(ValueError, "revision"):
                published.package(path, "b" * 40, "10", "1.0.0")
            with self.assertRaisesRegex(ValueError, "version"):
                published.package(path, REVISION, "10", "1.0.1")

    def test_all_signatures_and_build(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(published.subprocess, "run") as run:
            root = Path(tmp)
            for name in ("AirHound.app", "AirHound.app/Contents/MacOS/AirHound Service.app", "AirHoundCLI.app"):
                contents = root / name / "Contents"
                contents.mkdir(parents=True)
                info = dict(CFBundleShortVersionString="1.0.0", AirHoundSourceRevision=REVISION,
                            CFBundleVersion="1.0.0" if name == "AirHoundCLI.app" else "10")
                (contents / "Info.plist").write_bytes(plistlib.dumps(info))
            published.bundles(root, REVISION, "10", "1.0.0")
            self.assertEqual(run.call_count, 3)
            for call in run.call_args_list:
                self.assertEqual(call.args[0][:4], ["codesign", "--verify", "--deep", "--strict"])
                self.assertTrue(call.kwargs["check"])
            with self.assertRaisesRegex(ValueError, "build"):
                published.bundles(root, REVISION, "11", "1.0.0")
            run.side_effect = subprocess.CalledProcessError(1, "codesign")
            with self.assertRaises(subprocess.CalledProcessError):
                published.bundles(root, REVISION, "10", "1.0.0")

    def test_independent_checksums_and_unchanged_downloads(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(published.assets, "EXPECTED", {"airhound-xiao.bin"}):
            root = Path(tmp)
            binary = root / "airhound-xiao.bin"
            binary.write_bytes(merged(9))
            sums = root / "SHA256SUMS"
            sums.write_text(f"{published.assets.digest(binary)}  {binary.name}\n")

            def metadata():
                return {"assets": [{"name": p.name, "size": p.stat().st_size, "digest": "sha256:" + published.assets.digest(p)}
                                   for p in root.iterdir()]}

            def verify(info):
                published.verify(root, REVISION, "10", "1.0.0", info)

            initial = metadata()
            verify(initial)
            with self.assertRaisesRegex(ValueError, "GitHub asset set"):
                verify({"assets": initial["assets"] * 2})
            sums.write_bytes(b"incorrect")
            with self.assertRaisesRegex(ValueError, "digest mismatch"):
                verify(initial)
            with self.assertRaisesRegex(ValueError, "SHA256SUMS mismatch"):
                verify(metadata())
            self.assertEqual(sums.read_bytes(), b"incorrect")
            binary.unlink()
            binary.symlink_to(sums)
            with self.assertRaisesRegex(ValueError, "regular file"):
                verify(metadata())
