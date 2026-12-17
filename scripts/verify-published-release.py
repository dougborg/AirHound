#!/usr/bin/env python3
"""Verify a downloaded release against GitHub metadata and an independent tag checkout."""

import argparse
import functools
import hashlib
import importlib.util
import json
import operator
from pathlib import Path
import plistlib
import re
import shutil
import struct
import subprocess
import tarfile
import tempfile

SPEC = importlib.util.spec_from_file_location("release_assets", Path(__file__).with_name("check-release-assets.py"))
assets = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(assets)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def image_end(data, start, chip):
    require(start + 24 <= len(data) and data[start] == 0xE9, "missing ESP header")
    require(struct.unpack_from("<H", data, start + 12)[0] == chip, "wrong ESP chip")
    require(data[start + 23] == 1 and 1 <= data[start + 1] <= 16, "invalid ESP header")
    pos = start + 24
    checksum = 0xEF
    for _ in range(data[start + 1]):
        require(pos + 8 <= len(data), "truncated ESP segment header")
        size = struct.unpack_from("<I", data, pos + 4)[0]
        pos += 8
        require(pos + size <= len(data), "truncated ESP segment")
        checksum = functools.reduce(operator.xor, data[pos:pos + size], checksum)
        pos += size
    end = (pos // 16 + 1) * 16
    require(end + 32 <= len(data) and data[end - 1] == checksum, "invalid ESP checksum")
    require(data[end:end + 32] == hashlib.sha256(data[start:end]).digest(), "invalid ESP hash")
    return end + 32


def firmware(data, chip):
    require(image_end(data, 0 if chip else 0x1000, chip) <= 0x8000, "bootloader overlaps partitions")
    table = data[0x8000:0x8C00]
    require(len(table) == 0xC00, "truncated partition table")
    apps = []
    for i in range(0, len(table), 32):
        magic, kind, _, offset, capacity = struct.unpack_from("<HBBII", table, i)
        if magic == 0xEBEB:
            # ESP partition tables use MD5 as a format checksum.
            require(hashlib.md5(table[:i], usedforsecurity=False).digest() == table[i + 16:i + 32],
                    "invalid partition checksum")
            break
        require(magic == 0x50AA, "invalid partition entry")
        if kind == 0:
            apps.append((offset, capacity))
    else:
        raise ValueError("missing partition checksum")
    require(len(apps) == 1, "expected one app partition")
    offset, capacity = apps[0]
    require(offset >= 0x10000 and offset % 0x10000 == 0, "invalid app offset")
    end = image_end(data, offset, chip)
    require(end == len(data) and end <= offset + capacity, "unexpected app size or partition overflow")


def bundles(root, revision, build, version):
    for name in ("AirHound.app", "AirHound.app/Contents/MacOS/AirHound Service.app", "AirHoundCLI.app"):
        app = root / name
        info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
        require(info.get("CFBundleShortVersionString") == version, "incorrect macOS version")
        if name == "AirHoundCLI.app":
            require(info.get("CFBundleVersion") == version, "incorrect CLI version")
        else:
            require(info.get("AirHoundSourceRevision") == revision and info.get("CFBundleVersion") == build,
                    "incorrect macOS revision or build")
        subprocess.run(["codesign", "--verify", "--deep", "--strict", str(app)], check=True)


def package(path, revision, build, version):
    prefix = path.name.removesuffix(".tar.gz")
    with tarfile.open(path, "r:gz") as archive:
        if prefix == "airhound-source":
            require(archive.pax_headers.get("comment") == revision, "incorrect source archive revision")
            return
        names = archive.getnames()
        require(len(names) == len(set(names)), "duplicate package member")
        manifest = json.load(archive.extractfile(prefix + "/manifest.json"))
        require(manifest.get("git_commit") == revision, "incorrect manifest revision")
        if prefix.startswith("mt7610u-lab-"):
            system, arch = prefix.removeprefix("mt7610u-lab-").split("-")
            require(manifest.get("platform") == system and manifest.get("architecture") == arch
                    and manifest.get("source_built_offline") is True, "incorrect receiver target or build")
            require(manifest.get("source_archive") == prefix + "-source.tar.gz", "wrong source target")
            return
        require(manifest.get("release_version") == version and
                manifest.get("platform") == prefix.removeprefix("airhound-desktop-"),
                "incorrect desktop version or target")
        if prefix == "airhound-desktop-macos-arm64":
            with tempfile.TemporaryDirectory() as temp:
                archive.extractall(temp, filter="data")
                bundles(Path(temp) / prefix, revision, build, version)


def verify(directory, revision, build, version, metadata):
    require(re.fullmatch(r"[a-f0-9]{40}", revision) and re.fullmatch(r"[1-9][0-9]*", build),
            "expected full Git revision and positive build number")
    expected = assets.EXPECTED | {"SHA256SUMS"}
    require({p.name for p in directory.iterdir()} == expected, "unexpected download set")
    entries = metadata["assets"]
    sizes = {item["name"]: item["size"] for item in entries}
    digests = {item["name"]: item["digest"] for item in entries}
    require(len(entries) == len(expected) and set(digests) == expected, "unexpected GitHub asset set")
    # The packaging checker writes SHA256SUMS. Never run it in the download directory.
    with tempfile.TemporaryDirectory() as temp:
        stage = Path(temp)
        for name in sorted(expected):
            path = directory / name
            require(not path.is_symlink() and path.is_file(), "expected regular file")
            require(path.stat().st_size == sizes[name], f"GitHub digest mismatch (size) for {name}")
            copy = stage / name
            shutil.copyfile(path, copy)
            require(digests[name] == "sha256:" + assets.digest(copy), f"GitHub digest mismatch for {name}")
        checksums = stage / "SHA256SUMS"
        published = checksums.read_bytes()
        assets.check(stage)
        require(checksums.read_bytes() == published, "published SHA256SUMS mismatch")
        for name in sorted(assets.EXPECTED):
            if name.endswith(".bin"):
                firmware((stage / name).read_bytes(), 9 if "xiao" in name else 0)
            elif name == "airhound-source.tar.gz" or not name.endswith("-source.tar.gz"):
                package(stage / name, revision, build, version)
    print(f"Verified {len(expected)} downloads for {version} build {build} at {revision}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("revision")
    parser.add_argument("build")
    parser.add_argument("version")
    parser.add_argument("--metadata", type=Path, required=True, help="gh release view --json assets output")
    args = parser.parse_args()
    verify(args.directory, args.revision, args.build, args.version, json.loads(args.metadata.read_bytes()))
