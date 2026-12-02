#!/usr/bin/env python3
"""Check the offline queue mirror and patch against reviewed source hashes."""
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent
LOCK = json.loads((ROOT / "source-lock.json").read_text())


def check_hash(data: bytes, expected: str, label: str) -> None:
    if hashlib.sha256(data).hexdigest() != expected:
        raise SystemExit(f"{label} differs from the reviewed source lock")


check_hash((ROOT / "esp-radio.patch").read_bytes(), LOCK["patch_sha256"], "Patch")
module = "esp-radio/src/ble/ingress_queue.rs"
entries = [entry for entry in LOCK["files"] if entry["path"] == module]
if len(entries) != 1:
    raise SystemExit("Expected exactly one reviewed ingress module hash")
mirror = (ROOT / "queue.rs").read_bytes()
wrapper = b"#![cfg_attr(not(test), no_std)]\n"
if not mirror.startswith(wrapper):
    raise SystemExit("Standalone queue mirror has an unexpected wrapper")
check_hash(mirror[len(wrapper):], entries[0]["after_sha256"], "Queue mirror")
print("Reviewed patch and queue mirror hashes match")
