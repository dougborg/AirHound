#!/usr/bin/env python3
"""Read-only AirHound hardware acceptance checks, with offline receipt replay."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from collections import Counter

from lab_recording import summarize, verify_lifecycle
from lab_recovery import disconnect, watchdog

MAX_BYTES = 8 * 1024 * 1024
STATES = ("paused", "paused", "finished")


def require(condition):
    if not condition:
        raise ValueError("inconsistent evidence")


def load(path):
    with path.open("rb") as f:
        data = f.read(MAX_BYTES + 1)
    require(len(data) <= MAX_BYTES)
    value = json.loads(data)
    require(isinstance(value, dict))
    return value


def client(binary, socket):
    def call(command, *args):
        require(command in ("devices", "status", "capture-status", "records"))
        p = subprocess.run([binary, "client", "--socket", socket, command, *args],
                           capture_output=True, check=True, timeout=10)
        require(len(p.stdout) <= MAX_BYTES)
        value = json.loads(p.stdout)
        require(isinstance(value, dict))
        return value
    return call


def doctor(call):
    instance = call("status")["instance_id"]
    devices = call("devices")["devices"]
    status = call("capture-status")
    require(isinstance(devices, list) and instance and call("status")["instance_id"] == instance)
    counts = Counter(c["kind"] for d in devices for c in d["candidates"])
    return {"candidates": counts, "device_count": len(devices),
            "active": status["active"],
            "idle_and_recovery_clear": status.get("active") is False and
            status.get("storage_recovery") == {"pending": False, "error": None}}


def pages(call, run, after):
    remaining = 100000
    for _ in range(500):
        limit = min(250, remaining)
        require(limit > 0)
        page = call("records", "--run-id", run, "--after", str(after), "--limit", str(limit))
        size = len(page["records"])
        require(size <= limit)
        yield page
        if page["has_more"] is False:
            return
        require(size and page["next_after"] > after)
        remaining -= size
        after = page["next_after"]
    raise ValueError("page limit")


def phase(call, previous=None):
    if previous is not None:
        require(type(previous["phase"]) is int and previous["phase"] in (0, 1))
    index = 0 if previous is None else previous["phase"] + 1
    require(0 <= index < len(STATES))
    start = 0 if index == 0 else previous["summary"]["next_after"]

    def binding():
        instance = call("status")["instance_id"]
        status = call("capture-status")
        if index == 2:
            require(status["active"] is False and
                    status["storage_recovery"] == {"pending": False, "error": None})
            status = status["last"]
        else:
            require(status["active"] is True)
        run = status["run_id"]
        require(status["state"] == STATES[index] and
                all(isinstance(x, str) and x for x in (instance, run)))
        return instance, run

    instance, run = binding()
    if previous is not None:
        require((instance, run) == (previous["instance"], previous["run"]))
    summary = summarize(pages(call, run, start), start=start)
    require(binding() == (instance, run))
    return {"instance": instance, "run": run, "phase": index, "start": start,
            "summary": summary}


def lifecycle(receipts, expected):
    first, paused, end = receipts
    cursor = 0
    for idx, r in enumerate(receipts):
        require(type(r["phase"]) is int and type(r["start"]) is int and
                r["phase"] == idx and r["start"] == cursor and
                all(isinstance(r[k], str) and r[k] and r[k] == first[k]
                    for k in ("instance", "run")))
        cursor = r["summary"]["next_after"]
    verify_lifecycle(first["summary"], paused["summary"], end["summary"], expected)
    return {"coverage_verified": True, "sources": len(expected),
            "observations": sum(r["summary"]["observations"] for r in receipts)}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("doctor", "sample"):
        sub = commands.add_parser(name)
        sub.add_argument("--hostd", required=True)
        sub.add_argument("--socket", required=True)
        if name == "sample":
            sub.add_argument("--previous", type=Path)
            sub.add_argument("--out", type=Path, required=True)
    verify = commands.add_parser("lifecycle")
    verify.add_argument("--expected", type=Path, required=True)
    verify.add_argument("receipts", type=Path, nargs=3)
    commands.add_parser("watchdog").add_argument("receipt", type=Path)
    fault = commands.add_parser("disconnect")
    fault.add_argument("fault", type=Path)
    fault.add_argument("reacquire", type=Path)
    args = parser.parse_args(argv)
    if args.command == "doctor":
        result = doctor(client(args.hostd, args.socket))
    elif args.command == "sample":
        receipt = phase(client(args.hostd, args.socket),
                        load(args.previous) if args.previous else None)
        with os.fdopen(os.open(args.out, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as f:
            json.dump(receipt, f)
        result = {"phase": receipt["phase"], "records": receipt["summary"]["records"]}
    elif args.command == "lifecycle":
        result = lifecycle([load(p) for p in args.receipts], load(args.expected))
    elif args.command == "watchdog":
        result = watchdog(load(args.receipt))
    else:
        result = disconnect(load(args.fault), load(args.reacquire))
    print(json.dumps(result, allow_nan=False))


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.SubprocessError, ValueError, TypeError, KeyError,
            AttributeError, IndexError, OverflowError, RecursionError) as error:
        sys.exit(f"{type(error).__name__}: check service, phase, limits and receipt format")
