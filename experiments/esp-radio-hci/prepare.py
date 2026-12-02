#!/usr/bin/env python3
"""Reproduce historical pre-fork source/overlay; current builds use immutable fork pins."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

HERE = Path(__file__).resolve().parent
PACKAGES = "esp-alloc esp-backtrace esp-bootloader-esp-idf esp-config esp-hal esp-hal-procmacros esp-metadata-generated esp-phy esp-println esp-radio esp-radio-rtos-driver esp-riscv-rt esp-rom-sys esp-rtos esp-sync xtensa-lx xtensa-lx-rt xtensa-lx-rt-proc-macros".split()

def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("upstream_checkout", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    lock = json.loads((HERE / "source-lock.json").read_text())
    patch = HERE / "esp-radio.patch"
    if digest(patch) != lock["patch_sha256"]:
        raise SystemExit("Patch hash mismatch")
    source = args.upstream_checkout.resolve()
    destination = args.destination.resolve()
    # Never overwrite a cache, worktree, or an earlier prototype.
    destination.mkdir(parents=False, exist_ok=False)
    archive = subprocess.Popen(["git", "-C", str(source), "archive", lock["revision"]], stdout=subprocess.PIPE)
    try:
        subprocess.run(["tar", "-x", "-C", str(destination)], stdin=archive.stdout, check=True)
    finally:
        archive.stdout.close()
    if archive.wait() != 0:
        raise SystemExit("Pinned upstream archive failed")
    for item in lock["files"]:
        path = destination / item["path"]
        expected = item["before_sha256"]
        if (expected is None and path.exists()) or (expected is not None and digest(path) != expected):
            raise SystemExit("Upstream source mismatch: " + item["path"])
    subprocess.run(["git", "apply", "--check", str(patch)], cwd=destination, check=True)
    subprocess.run(["git", "apply", str(patch)], cwd=destination, check=True)
    for item in lock["files"]:
        if digest(destination / item["path"]) != item["after_sha256"]:
            raise SystemExit("Patched source mismatch: " + item["path"])
    config = destination / "airhound-patch.toml"
    lines = ['[patch."https://github.com/esp-rs/esp-hal.git"]']
    lines.extend(name + " = { path = " + json.dumps(str(destination / name)) + " }" for name in PACKAGES)
    config.write_text("\n".join(lines) + "\n")
    print(config)

if __name__ == "__main__":
    main()
