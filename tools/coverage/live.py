"""USB group chat on one or two separately configured MCRS radios."""

import argparse
import json
import queue
import secrets
import sys
import threading
import time
from collections import deque
from contextlib import ExitStack, suppress
from pathlib import Path

import serial
from radio_profile import profile
from recovery import phrase
from roof import channel, check_size, command, seal, size_options, unseal


def validate(profiles):
    if any(r["pending"] for r in profiles):
        raise ValueError("Reboot before starting")
    if len(profiles) == 2:
        a, b = profiles
        if a["id"] == b["id"] or 2 * abs(a["hz"] - b["hz"]) < a["bw"] + b["bw"]:
            raise ValueError("Use distinct radios with separate channels")


def targets(mode, site, count):
    return list(range(count)) if mode == "duplicate" else [site % count]


def lease(plan, site, key, radio):
    if plan["channel"] != channel(key).hex():
        raise ValueError("Survey channel mismatch")
    e = plan["sites"][str(site)]
    if e["before"] != radio:
        raise ValueError("Survey device or settings changed")
    return e["standby"] and 0 <= time.time() - plan["survey"] < 86400


def submit(ports, indices, frame):
    accepted = []
    for i in indices:
        try:
            if command(ports[i], "send " + frame.hex()) == "queued":
                accepted.append(i)
        except (TimeoutError, RuntimeError, OSError) as exc:
            print(f"Radio {i} submission uncertain: {exc}", file=sys.stderr)
    return accepted


def run(o, ports, lines):
    key = bytes.fromhex(o.key.read_text())
    profiles = [profile(p) for p in ports]
    validate(profiles)
    plan = json.loads(o.plan.read_text()) if o.plan else None
    if plan:
        lease(plan, o.site, key, profiles[0])
    for p in ports:
        if command(p, "open " + channel(key).hex()) != "ok":
            raise RuntimeError("open failed")
        if command(p, "active") != "ok":
            raise RuntimeError("active failed")
    seen = deque(maxlen=256)
    pending = {}
    last = 0
    refresh = 0
    active = set(range(len(ports)))
    while active:
        now = time.monotonic()
        if plan and now >= refresh and 0 in active:
            if (
                lease(plan, o.site, key, profile(ports[0]))
                and command(ports[0], "standby") != "ok"
            ):
                raise RuntimeError("standby failed")
            refresh = now + 10
        for i in sorted(active):
            try:
                rx = command(ports[i], "poll")
            except (TimeoutError, OSError, RuntimeError) as e:
                print(f"Radio {i} offline: {e}", file=sys.stderr)
                active.remove(i)
                continue
            if rx.startswith("rx "):
                data = bytes.fromhex(rx[3:])
                pending.pop(data, None)
                decoded = unseal(key, data)
                if decoded and data not in seen:
                    seen.append(data)
                    print(
                        json.dumps(
                            {"text": decoded[1], "timestamp": decoded[0], "radio": i}
                        ),
                        flush=True,
                    )
        if not active:
            break
        for data, (due, text) in list(pending.items()):
            if time.monotonic() >= due:
                del pending[data]
                last = max(last + 1, int(time.time()))
                retry = seal(
                    key, o.name, text, last, extended=getattr(o, "long_text", False)
                )
                seen.append(retry[2:])
                print(
                    "Retry queued on", submit(ports, sorted(active), retry), flush=True
                )
        try:
            line = lines.get(timeout=0.05)
        except queue.Empty:
            continue
        if line == "/quit":
            return
        try:
            line = phrase(line)
            if not line.startswith("/send "):
                raise ValueError("Use /send TEXT, /code WORD or /quit")
            text = line[6:].strip()
            stamp = max(last + 1, int(time.time()))
            frame = seal(
                key, o.name, text, stamp, extended=getattr(o, "long_text", False)
            )
            check_size(o, frame)
        except ValueError as exc:
            print(exc, file=sys.stderr)
            continue
        last = stamp
        seen.append(frame[2:])
        ix = [i for i in targets(o.mode, o.site, len(ports)) if i in active] or sorted(
            active
        )
        accepted = submit(ports, ix, frame)
        print("Queued on", accepted, flush=True)
        if accepted and o.retry:
            if len(pending) < 16:
                pending[frame[2:]] = (
                    time.monotonic() + 8 + secrets.randbelow(8001) / 1000,
                    text,
                )
            else:
                print("Retry buffer full", file=sys.stderr)
    raise RuntimeError("All radios offline")


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("devices", nargs="+")
    p.add_argument("--mode", choices=("split", "duplicate"), default="split")
    p.add_argument("--key", required=True, type=Path)
    p.add_argument("--name", required=True)
    p.add_argument("--site", required=True, type=int)
    p.add_argument("--plan", type=Path)
    p.add_argument("--retry", action="store_true")
    size_options(p)
    o = p.parse_args()
    if (
        len(o.devices) > 2
        or (len(o.devices) == 2 and (o.retry or o.plan))
        or (len(o.devices) == 1 and o.mode == "duplicate")
    ):
        p.error("Use one radio for retry/standby or two for split/duplicate")
    lines = queue.Queue(16)

    def read():
        for line in sys.stdin:
            lines.put(line.strip())
        lines.put("/quit")

    with ExitStack() as stack:
        ports = [
            stack.enter_context(
                serial.Serial(d, 115200, timeout=0.25, write_timeout=2, exclusive=True)
            )
            for d in o.devices
        ]
        threading.Thread(target=read, daemon=True).start()
        try:
            run(o, ports, lines)
        finally:
            for port in ports:
                with suppress(OSError, RuntimeError, TimeoutError):
                    command(port, "off")


if __name__ == "__main__":
    main()
