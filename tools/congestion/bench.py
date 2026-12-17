"""Repeat the paired offline experiments. Write one CSV row per seed and policy."""

import argparse
import csv
import json
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
LAYOUTS = {
    "homes": (18, 18, 6),
    "homes-defer": (18, 18, 6),
    "dense": (22, 22, 6),
    "grid": (64, 8, 4),
    "ring": (6, 6, 3),
    "bridge": (6, 6, 5),
    "faults": (6, 6, 5),
    "outage": (6, 6, 5),
}
SECONDARY = {
    "dense": list(range(13, 22)),
    "grid": [i for i in range(64) if i % 8 != 3 and (i // 8) % 2],
}


def trial(layout, interval, schedule, mode, seed):
    n, width, target = LAYOUTS[layout]
    args = [
        "line",
        "--radio",
        "capture",
        "--nodes",
        n,
        "--width",
        width,
        "--target",
        target,
        "--burst",
        1 if target == 5 else 6,
        "--interval",
        interval,
        "--seconds",
        1800 if interval == 60 else 600,
        "--text-bytes",
        48,
        "--seed",
        seed,
        "--ppm",
        30,
        "--loss",
        20,
        "--drain-ms",
        30000,
        "--schedule",
        schedule,
        "--policy",
        "adaptive" if mode == "redundant" else mode,
    ]
    if layout.startswith("homes"):
        args += ["--edges", HERE / "homes.txt", "--relays", *range(12, 18)]
        if layout == "homes-defer":
            args += ["--defer", 16, 17]
    elif layout == "dense":
        args += ["--edges", HERE / "dense.txt", "--relays", *range(12, 22)]
    elif layout == "ring":
        args += ["--edges", HERE / "ring.txt"]
    elif layout == "faults":
        args += ["--damage", 100, "--duplicate", 200]
    elif layout == "outage":
        args += ["--partition", "--reset", 170]
    if mode == "redundant":
        args += ["--secondary", *SECONDARY[layout]]
    proc = subprocess.run(
        [sys.executable, str(HERE.parent / "sim.py"), *map(str, args)],
        env={**os.environ, "MCRS_PROFILE": str(HERE / "bay.conf")},
        stdout=subprocess.PIPE,
        check=True,
    )
    report = json.loads(proc.stdout)
    return [
        layout,
        interval,
        schedule,
        mode,
        seed,
        report["sent"],
        report["delivered"],
        report["tx"],
        sum(b["tx_ms"] for b in report["boards"]),
        report["p95_ms"],
        report["suppressed"],
        report["reserved"],
        report["errors"],
        report["source_drops"],
        report["after_heal_ms"],
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--layout", choices=LAYOUTS, nargs="+", default=list(LAYOUTS))
    parser.add_argument("--seeds", type=int, default=10)
    options = parser.parse_args()
    if options.seeds < 1:
        parser.error("seeds must be positive")
    writer = csv.writer(sys.stdout)
    writer.writerow(
        ["layout", "interval_s", "schedule", "mode", "seed", "sent", "delivered", "tx", "airtime_ms", "p95_ms", "suppressed", "reserved", "errors", "drops", "recovered_ms"]
    )
    for layout in options.layout:
        intervals = [60, 10, 2] if layout in ("homes", "grid", "dense") else [60]
        modes = ["off", "guard", "adaptive"]
        if layout in SECONDARY:
            modes.append("redundant")
        for interval in intervals:
            schedules = (
                ["random", "slots", "burst"]
                if layout in ("grid", "homes") and interval != 2
                else ["random"]
            )
            for schedule in schedules:
                for mode in modes:
                    for seed in range(10, 10 + options.seeds):
                        writer.writerow(trial(layout, interval, schedule, mode, seed))
                    sys.stdout.flush()


if __name__ == "__main__":
    main()
