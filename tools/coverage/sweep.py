import collections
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


def graph(seed, n, reach, correlated=False):
    r = random.Random(7654821 + seed)
    points = [(r.random() * 5.45, r.random() * 5) for _ in range(n)]
    # Preserve marginal 6 dB scatter but give every radio at the same
    # home a common obstruction and share the remaining shadow per site pair.
    rng = random.Random(seed + 1234321)
    site = [rng.gauss(0, 3) for _ in range(n)]
    pair = {(a, b): rng.gauss(0, math.sqrt(18)) for a in range(n) for b in range(a, n)}
    edges = []
    for a in range(n * 2):
        for b in range(a + 1, n * 2):
            d = max(0.025, math.dist(points[a % n], points[b % n]))
            mean = (
                -122.5
                - 32 * math.log10(d / reach)
                - 10 * ((a < n) + (b < n))
                + r.gauss(0, 6)
            )
            if correlated:
                # Cancel the independent Gaussian draw while keeping the same bias stream.
                u, v = sorted((a % n, b % n))
                mean = (
                    -122.5
                    - 32 * math.log10(d / reach)
                    - 10 * ((a < n) + (b < n))
                    + site[u]
                    + site[v]
                    + pair[u, v]
                )
            bias = r.gauss(0, 2)
            f, g = [max(-159, round(mean + sign * bias)) for sign in [1, -1]]
            if max(f, g) >= -136:
                edges.append(f"{a} {b} {f} {g}\n")
    return "".join(edges)


def trial(job):
    n, r, seed, hops, mode, exe, schedule, measured = job
    active = n if schedule != "alert" else 1
    with tempfile.NamedTemporaryFile(mode="w") as file:
        file.write(measured if measured else graph(seed, n, r))
        file.flush()
        env = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith("MCRS_") and k not in ("STOCK", "MIX")
        }
        env.update(
            MCRS_AUDIENCE="1",
            MCRS_POLICY="off" if mode == "cpp" else mode,
            MCRS_RELAYS=" ".join(map(str, range(n, n * 2))),
            MCRS_DRAIN="20000",
            MCRS_SCHEDULE="burst" if schedule == "alert" else schedule,
            MCRS_EDGES=file.name,
            MCRS_SIM_HOPS=str(hops),
            MCRS_CHANNEL="3 3 20 1",
            MCRS_RX_GUARD="1",
            MCRS_SCAN="5",
            MCRS_RF="-115 6 1 4 3 0 5",
            MCRS_LENGTHS="48" if active == 1 else "16 32 48 64 96 128",
        )
        if mode == "cpp":
            env["STOCK"] = "1"
        interval = 15 if active == 1 else 60
        env["MCRS_SIM"] = (
            f"{2 * n} {2 * n} {10 * interval} {interval} 20 30 0 {seed} {active} 100 500 0 1 0 0 48 0 0"
        )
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
    origins = {}
    rec = collections.defaultdict(set)
    delays = []
    for line in out.splitlines():
        if line.startswith(("origin ", "arrival ")):
            typ, k, i, t = line.split()
            k, i, t = int(k), int(i), int(t)
            if typ == "origin":
                origins[k] = (i, t)
            elif i not in rec[k]:
                rec[k].add(i)
                if i < n and i != origins[k][0]:
                    delays.append(t - origins[k][1])
    a = json.loads(out.split("MCRS_REPORT ")[1].splitlines()[0])
    assert len(origins) == a["sent"] == 10 * active
    assert sum(i + 1 in rec[k] for k, (i, _) in origins.items()) == a["delivered"]
    sets = [rec[k] & (set(range(n)) - {i}) for k, (i, _) in origins.items()]
    assert sum(map(len, sets)) == len(delays)

    def success(count):
        if count > 1 and active > 1:
            return ""
        return sum(
            len(set.union(*sets[i : i + count])) == n - 1
            for i in range(0, len(sets) - count + 1, count)
        )

    delays.sort()
    return [
        n,
        r,
        seed,
        hops,
        mode,
        schedule,
        a["sent"],
        len(delays),
        *[success(i) for i in (1, 2, 3, 5, 10)],
        sum(x["tx_ms"] for x in a["boards"]),
        delays[math.ceil(0.95 * len(delays)) - 1] if delays else "",
    ]


if __name__ == "__main__":
    import argparse

    p = argparse.ArgumentParser()
    p.add_argument("exe")
    p.add_argument(
        "suite",
        choices=[
            "size",
            "confirm",
            "extend",
            "large",
            "dense",
            "correlated",
            "load",
            "measured",
        ],
    )
    p.add_argument("--edges", type=Path)
    p.add_argument("--homes", type=int, choices=range(2, 65))
    p.add_argument("--workers", type=int, default=6)
    args = p.parse_args()
    measured = None
    if args.suite == "measured":
        if not args.homes or not args.edges:
            p.error("specify --homes and --edges")
        measured = args.edges.read_text().strip()
        if not measured:
            p.error("empty graph")

    def jobs():
        if args.suite == "size":
            return (
                (n, r, s, h, "stock", args.exe, "alert", None)
                for n in [4, 8, 12, 16, 24, 32]
                for r in [1, 2.5, 5]
                for s in range(201, 281)
                for h in (5, 8)
            )
        if args.suite == "large":
            return (
                (64, 2.5, s, 5, "stock", args.exe, "alert", None)
                for s in range(2001, 2401)
            )
        if args.suite == "dense":
            return (
                (n, 2.5, s, 5, "stock", args.exe, "alert", None)
                for n in [40, 48]
                for s in range(2001, 2401)
            )
        if args.suite == "correlated":
            return (
                (n, r, s, 5, "stock", args.exe, "alert", graph(s, n, r, True))
                for n, r in [(8, 2.5), (12, 2.5), (16, 2.5), (24, 2.5), (16, 5)]
                for s in range(501, 701)
            )
        if args.suite == "extend":
            return (
                (n, r, s, 5, "stock", args.exe, "alert", None)
                for n, r, trials in [(16, 5, 500), (48, 2.5, 80), (64, 2.5, 80)]
                for s in range(1201, 1201 + trials)
            )
        if args.suite == "confirm":
            return (
                (n, 2.5, s, 5, "stock", args.exe, "alert", None)
                for n in [8, 12, 16, 24]
                for s in range(501, 1001)
            )
        return (
            (n, r, s, h, m, args.exe, t, measured)
            for n in ([args.homes] if measured else [8, 16])
            for r in (["measured"] if measured else [2.5, 5])
            for s in range(1101, 1141)
            for h in ([5, 8] if measured else [5])
            for m in ["stock", "wide", "surge", "learn"]
            for t in (
                ["alert", "slots", "random", "burst"]
                if measured
                else ["slots", "random", "burst"]
            )
        )

    w = csv.writer(sys.stdout)
    w.writerow(
        [
            "homes",
            "reach_km",
            "seed",
            "hops",
            "mode",
            "schedule",
            "sent",
            "hits",
            "all1",
            "all2",
            "all3",
            "all5",
            "all10",
            "tx_ms",
            "p95_ms",
        ]
    )
    with ThreadPoolExecutor(args.workers) as pool:
        for row in pool.map(trial, jobs()):
            w.writerow(row)
            sys.stdout.flush()
