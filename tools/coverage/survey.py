"""Local USB measurement recorder. Only --send requests transmissions."""

import argparse
import csv
import itertools
import json
import re
import secrets
import sys
import time
from collections import defaultdict
from pathlib import Path

import serial

from roof import channel, command, seal, unseal


def probe(key, site, tag):
    return b"\x16\0" + seal(key, str(site), tag, int(time.time()))[2:]


def parse(key, line):
    if line == "empty":
        return None
    typ, rssi, snr, hops, raw = line.split()
    data = bytes.fromhex(raw)
    if typ != "sample" or int(hops) != 0 or data[:2] != b"\x16\0":
        return None
    decoded = unseal(key, data[2:])
    if not decoded:
        return None
    match = re.fullmatch(r"([0-9]{1,4}): ([0-9a-f]{16})", decoded[1])
    if not match:
        return None
    return {
        "src": int(match[1]),
        "tag": match[2],
        "rssi": int(rssi),
        "snr": int(snr) / 4,
    }


def collect(opts):
    key = bytes.fromhex(opts.key.read_text())
    tag = channel(key)
    with (
        opts.log.open("x") as log,
        serial.Serial(
            opts.device, 115200, timeout=0.25, write_timeout=2, exclusive=True
        ) as port,
    ):

        def emit(kind, **kw):
            print(
                json.dumps(
                    {"kind": kind, "site": opts.site, "time": time.time(), **kw}
                ),
                file=log,
                flush=True,
            )

        start = time.monotonic()
        meter = 0
        transmit = start + 10
        left = opts.send
        try:
            for cmd in ("open " + tag.hex(), "coord " + tag.hex()):
                if command(port, cmd) != "ok":
                    raise RuntimeError(cmd)
            while time.monotonic() - start < opts.seconds:
                now = time.monotonic()
                if now >= meter:
                    name, uptime, noise, tx, rx, drops = command(port, "meter").split()
                    if name != "meter":
                        raise RuntimeError(name)
                    emit(
                        "meter",
                        uptime=int(uptime),
                        noise=None if noise == "na" else int(noise),
                        tx=int(tx),
                        rx=int(rx),
                        drops=int(drops),
                    )
                    meter = now + 5
                if left and now >= transmit:
                    token = secrets.token_hex(8)
                    frame = probe(key, opts.site, token)
                    if command(port, "send " + frame.hex()) != "queued":
                        raise RuntimeError("Probe queue rejected")
                    emit("queued", tag=token)
                    transmit = now + opts.interval
                    left -= 1
                result = parse(key, command(port, "direct"))
                if result:
                    emit("received", **result)
                time.sleep(0.1)
            if left:
                raise RuntimeError("Incomplete survey")
        finally:
            command(port, "off")


def summarize(paths):
    meters = defaultdict(list)
    tx = {}
    rx = {}
    for path in paths:
        with path.open() as f:
            for line in f:
                e = json.loads(line)
                site = e["site"]
                if e["kind"] == "meter":
                    meters[site].append(e)
                elif e["kind"] == "queued":
                    k = (site, e["tag"])
                    if k in tx:
                        raise ValueError("Duplicate TX record")
                    tx[k] = e["time"]
                elif e["kind"] == "received":
                    rx.setdefault((e["src"], site, e["tag"]), e)
    for (src, tag), t in tx.items():
        for site, events in meters.items():
            if site == src:
                continue
            # Require synced wall clocks and coverage of the entire queue window.
            w = sorted(
                (m for m in events if t - 8 <= m["time"] <= t + 18),
                key=lambda e: e["time"],
            )
            if not w or w[0]["time"] > t or w[-1]["time"] < t + 10:
                continue
            if any(
                b["time"] - a["time"] > 7
                or b["drops"] != a["drops"]
                or b["uptime"] <= a["uptime"]
                for a, b in itertools.pairwise(w)
            ):
                continue
            hit = rx.get((src, site, tag), {})
            if hit and not t - 1 <= hit["time"] <= t + 10:
                continue
            yield [src, site, tag, hit.get("rssi", ""), hit.get("snr", "")]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="cmd", required=True)
    collect_p = sub.add_parser("record")
    collect_p.add_argument("device")
    collect_p.add_argument("--site", type=int, required=True)
    collect_p.add_argument("--key", type=Path, required=True)
    collect_p.add_argument("--log", type=Path, required=True)
    collect_p.add_argument("--seconds", type=int, default=600)
    collect_p.add_argument("--interval", type=int, default=30)
    collect_p.add_argument("--send", type=int, default=0)
    sub.add_parser("merge").add_argument("logs", nargs="+", type=Path)
    o = p.parse_args()
    if o.cmd == "merge":
        writer = csv.writer(sys.stdout)
        writer.writerow(["tx", "rx", "probe", "rssi", "snr"])
        writer.writerows(summarize(o.logs))
    else:
        if (
            not 0 <= o.site <= 9999
            or o.interval < 10
            or o.send < 0
            or o.seconds < 30 + max(0, o.send - 1) * o.interval
        ):
            p.error("Check site, count, duration and interval (minimum 10 s)")
        collect(o)


if __name__ == "__main__":
    main()
