"""Run paired group traffic with separate simulated endpoints and repeaters."""

import argparse
import csv
import json
import math
import os
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def neighborhood(n, seed):
    """Stylized irregular ring. Distance is in units of nominal site spacing."""
    rng = random.Random(0x6C6F7261 + seed)
    radius = 1 / (2 * math.sin(math.pi / n))
    sites = []
    for i in range(n):
        angle = 2 * math.pi * i / n
        sites.append(
            (
                radius * math.cos(angle) + rng.uniform(-0.23, 0.23),
                radius * math.sin(angle) + rng.uniform(-0.23, 0.23),
            )
        )
    points = []
    for offset in [0, n // 2]:
        for i in range(n):
            x, y = sites[(i + offset) % n]
            points.append((x + rng.uniform(-0.12, 0.12), y + rng.uniform(-0.12, 0.12)))
    points += sites
    rows = []
    for a, pa in enumerate(points):
        for b in range(a + 1, len(points)):
            # Shared path obstruction plus directional imbalance. Include weak cross-links.
            mean = (
                -111
                - 32 * math.log10(max(0.1, math.dist(pa, points[b])))
                - 10 * ((a < 2 * n) + (b < 2 * n))
                + rng.gauss(0, 5)
            )
            bias = rng.gauss(0, 2)
            fwd, rev = round(mean + bias), round(mean - bias)
            if max(fwd, rev) >= -133:
                rows.append(f"{a} {b} {fwd} {rev}\n")
    return "".join(rows)


def graph(n, layout):
    # Source i, destination n+i and relay 2n+i. All links are bidirectional.
    edges = set()

    def add(a, b):
        edges.add(tuple(sorted((a, b))))

    def relay(i):
        return 2 * n + i % n

    for i in range(n):
        add(i, relay(i))
        add(n + i, relay(i + (1 if layout == "near" else n // 2)))
        if layout != "gap" or i != n - 1:
            add(relay(i), relay(i + 1))
        if layout == "wide":
            add(relay(i), relay(i + 2))
        if layout == "dual":
            add(i, relay(i + 1))
            add(n + i, relay(i + n // 2 + 1))
    if layout == "chord":
        add(relay(0), relay(n // 2))
    if layout in ("weak", "asymmetric", "combined", "fringe"):
        rows = []
        for a, b in sorted(edges):
            if a < 2 * n:
                fwd, rev = -83, -85
            elif layout == "fringe":
                fwd, rev = -111, -111
            elif layout == "weak":
                fwd, rev = -119, -119
            else:
                fwd, rev = -117, -110
            rows.append(f"{a} {b} {fwd} {rev}\n")
        if layout in ("fringe", "combined"):
            for i in range(n):
                rows.append(f"{relay(i)} {relay(i + 2)} -126 -125\n")
        return "".join(rows)
    return "".join(f"{a} {b}\n" for a, b in sorted(edges))


def cases(suite):
    if suite == "size":
        for n in (4, 5, 6, 7, 8, 10, 12, 16):
            for schedule in ("random", "burst", "slots"):
                yield n, "ring", 60, schedule
    elif suite == "shape":
        for n in (6, 10):
            for layout in ("near", "chord", "gap", "wide", "dual"):
                for schedule in ("random", "burst"):
                    yield n, layout, 60, schedule
    elif suite == "load":
        for n in (6, 10):
            for schedule in ("random", "slots", "burst"):
                yield n, "ring", 10, schedule
    elif suite == "real":
        for n in (6, 10):
            for layout in (
                "ring",
                "short",
                "long",
                "mixed",
                "weak",
                "fringe",
                "asymmetric",
                "sense",
                "background",
                "fade",
                "offset",
                "capture",
                "fec",
                "loss",
                "combined",
                "jitter",
            ):
                for schedule in ("random", "burst"):
                    yield n, layout, 60, schedule
    elif suite == "field":
        for n in (5, 6, 7, 8, 10, 12):
            for layout in ("irregular", "regular"):
                for schedule in ("burst", "w3000", "w15000", "random", "slots"):
                    yield n, layout, 60, schedule
    elif suite == "cause":
        for schedule in ("random", "burst", "slots"):
            yield 6, "ring", 60, schedule


def run(job):
    exe, folder, case, mode, seed, rounds, hops, guard, scan = job
    n, layout, interval, schedule = case
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith("MCRS_") and k not in ("MIX", "STOCK")
    }

    def ids(indices):
        return " ".join(str(i + 2 * n) for i in indices)

    args = [
        3 * n,
        3 * n,
        interval * rounds,
        interval,
        20,
        30,
        0,
        seed,
        n,
        100,
        500,
        0,
        n,
        0,
        0,
        48,
        0,
        0,
    ]
    env.update(
        MCRS_RF="-115 6 1 4 2 0 0",
        MCRS_RX_GUARD=str(int(guard)),
        MCRS_SCAN=str(scan),
        MCRS_DRAIN="30000",
        MCRS_SCHEDULE=schedule,
        MCRS_EDGES=str(folder / f"{layout}{n}"),
        MCRS_RELAYS=ids(range(n)),
        MCRS_SIM=" ".join(map(str, args)),
        MCRS_POLICY=mode,
    )
    if layout in ("irregular", "regular"):
        if layout == "irregular":
            env["MCRS_EDGES"] = str(folder / f"sites-{n}-{seed}")
        env.update(
            MCRS_CHANNEL="3 3 20 1",
            MCRS_RF="-115 6 1 4 3 0 5",
            MCRS_LENGTHS="16 32 48 64 96 128",
        )
        if schedule.startswith("w"):
            env.update(MCRS_WINDOW=schedule[1:], MCRS_SCHEDULE="random")
    if hops is not None:
        env["MCRS_SIM_HOPS"] = str(hops)
    if layout in ("mixed", "combined"):
        env["MCRS_LENGTHS"] = "16 32 48 64 96 128"
    if layout == "short":
        args[15] = 16
    if layout == "long":
        args[15] = 128
    if layout == "loss":
        args[4] = 100
    if layout == "jitter" and schedule == "burst":
        args[14] = 3000
    if layout == "sense":
        env["MCRS_CHANNEL"] = "4 0 0 1"
    if layout == "background":
        env["MCRS_CHANNEL"] = "0 0 50 0"
    if layout == "fade":
        env["MCRS_CHANNEL"] = "0 6 0 0"
    if layout == "offset":
        env["MCRS_RF"] = "-115 6 1 4 2 0 12"
    if layout == "capture":
        env["MCRS_RF"] = "-115 9 4 4 2 0 0"
    if layout == "fec":
        env["MCRS_RF"] = "-115 6 1 4 2 1 0"
    if layout == "combined":
        env.update(MCRS_CHANNEL="3 4 20 1", MCRS_RF="-115 6 1 4 3 0 5")
    env["MCRS_SIM"] = " ".join(map(str, args))
    if mode == "cpp":
        env.update(STOCK="1", MCRS_POLICY="off")
    if mode in ("pair", "alternating", "stockpair", "secondary"):
        env["MCRS_POLICY"] = "stock" if mode in ("stockpair", "secondary") else "guard"
        key = "MCRS_SECONDARY" if mode == "secondary" else "MCRS_DEFER"
        env[key] = ids(
            range(1, n, 2) if mode in ("alternating", "secondary") else [n - 2, n - 1]
        )
    if mode in ("mixedpair", "rotate"):
        if mode == "mixedpair":
            env["MIX"] = "1"
        env.update(MCRS_POLICY="guard", MCRS_DEFER=ids([seed % n, (seed + 1) % n]))
    if mode.startswith("ab-"):
        env.update(MCRS_POLICY="stock", MCRS_AB=mode[3:])
    out = subprocess.check_output(
        [
            exe,
            "repeater::sim::scenarios::report",
            "--ignored",
            "--exact",
            "--nocapture",
        ],
        env=env,
        text=True,
    )
    a = json.loads(out.split("MCRS_REPORT ")[1].splitlines()[0])
    assert a["sent"] == rounds * n and not a["power_cuts"]
    counts = a["received"][n : 2 * n]
    assert sum(counts) == a["delivered"]
    return [
        *case,
        mode,
        seed,
        a["sent"],
        a["delivered"],
        sum(b["tx_ms"] for b in a["boards"]),
        *[
            a[k]
            for k in (
                "p95_ms",
                "tx",
                "collided_rx",
                "suppressed",
                "errors",
                "source_drops",
                "peak_queue",
            )
        ],
        " ".join(map(str, counts)),
    ]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("exe")
    p.add_argument("suite", choices=["size", "shape", "load", "cause", "real", "field"])
    p.add_argument("modes", nargs="+")
    p.add_argument("--seeds", type=int, default=6)
    p.add_argument("--start", type=int, default=20)
    p.add_argument("--rounds", type=int, default=12)
    p.add_argument("--workers", type=int, default=4)
    p.add_argument("--hops", type=int, choices=range(64))
    p.add_argument("--rx-guard", action="store_true")
    p.add_argument("--scan-ms", type=int, choices=range(101), default=0)
    o = p.parse_args()
    if min(o.rounds, o.workers, o.seeds) < 1 or o.start < 0:
        p.error("positive trial sizes and nonnegative seeds required")
    writer = csv.writer(sys.stdout)
    writer.writerow(
        [
            "n",
            "graph",
            "interval_s",
            "schedule",
            "policy",
            "seed",
            "sent",
            "delivered",
            "airtime_ms",
            "p95_ms",
            "tx",
            "collided_rx",
            "suppressed",
            "errors",
            "drops",
            "peak_queue",
            "per_house",
        ]
    )
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(o.workers) as pool:
        folder = Path(tmp)
        jobs = []
        for case in cases(o.suite):
            n, layout, *_ = case
            (folder / f"{layout}{n}").write_text(graph(n, layout))
            if layout == "irregular":
                for seed in range(o.start, o.start + o.seeds):
                    (folder / f"sites-{n}-{seed}").write_text(neighborhood(n, seed))
            for mode in o.modes:
                for seed in range(o.start, o.start + o.seeds):
                    jobs.append(
                        (
                            o.exe,
                            folder,
                            case,
                            mode,
                            seed,
                            o.rounds,
                            o.hops,
                            o.rx_guard,
                            o.scan_ms,
                        )
                    )
        for row in pool.map(run, jobs):
            writer.writerow(row)
            sys.stdout.flush()


if __name__ == "__main__":
    main()
