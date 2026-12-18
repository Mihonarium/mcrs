"""Matched Berkeley host simulation of bounded path-evidence repairs."""

import csv
import random
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from itertools import product
from pathlib import Path

from display_site import masks, score
from fallback import decode
from houses import trial
from interference import trace
from link_budget import network

SIZES = (8, 16, 24, 32, 40)
ARMS = ("stock_echo", "stock_two", "best_two", "wire_two", "wire_three")
CASES = ("ordinary", "shielded", "outage", "joint")


def environment(root, n, seed, case):
    rng = random.Random(seed + 87421)
    weak, outage = rng.randrange(n), rng.randrange(n)
    loss = [0] * n
    if case in ("shielded", "joint"):
        loss = [rng.randrange(9) for _ in range(n)]
        loss[weak] += 18
    cut = (
        n + (weak if case == "joint" else outage) if case in ("outage", "joint") else -1
    )
    edges = []
    for row in network(root, n, seed, "high_tx").splitlines():
        i, j, x, y = map(int, row.split())
        if cut in (i, j):
            continue
        extra = (loss[i] if i < n else 0) + (loss[j] if j < n else 0)
        edges.append(f"{i} {j} {max(-159, x - extra)} {max(-159, y - extra)}\n")
    return "".join(edges), weak, cut, loss


def run(job):
    exe, root, n, seed, case, *arms = job
    edges, weak, cut, loss = environment(root, n, seed, case)
    # Trace generator models synthetic bursts, which are attenuated behind walls.
    with (
        tempfile.TemporaryFile(mode="w+") as tracefile,
        tempfile.NamedTemporaryFile("w") as f,
    ):
        trace(root, n, seed, 5 * n + 30, 4 if case == "joint" else 1, tracefile)
        tracefile.seek(0)
        for line in tracefile:
            t, i, p, cad = line.split()
            i, p = int(i), float(p)
            if i < n:
                p *= 10 ** (-loss[i] / 10)
                if p < 1e-12:
                    cad = "0"
            f.write(f"{t} {i} {p:.10g} {cad}\n")
        f.flush()
        opts = {
            "MCRS_SIM": f"{2 * n} {2 * n} {5 * n} {5 * n} 0 30 0 {seed + 200000} {n} 100 500 0 1 0 0 48 0 0",
            "MCRS_RF": "-115 6 1 4 3 0 5",
            "MCRS_CHANNEL": "3 3 0 1",
            "MCRS_EXTERNAL": f.name,
            "MCRS_LENGTHS": "32",
            "MCRS_SCAN": "21",
        }
        out = []
        for arm in arms or ARMS:
            options = dict(
                opts,
                MCRS_RETRY={
                    "wire_two": "path",
                    "wire_three": "path3",
                    "stock_three": "path3",
                }.get(arm, "echo"),
            )
            if arm.endswith("_two") and arm != "wire_two":
                options["WHY_TWO"] = "1"
            raw = trial(
                (
                    exe,
                    n,
                    "berkeley",
                    seed + 200000,
                    "random",
                    "cpp" if arm.startswith("stock") else "off",
                ),
                edges,
                options,
                capture=True,
            )
            result = decode(raw, n)
            indoor, roof = masks(result["seen"])
            weak_received = sum(weak in a for a in indoor)
            weak_sent = len(indoor[weak])
            out.append(
                [
                    n,
                    seed,
                    case,
                    arm,
                    weak,
                    cut,
                    *score(indoor, roof, set()),
                    result["ms"],
                    result["retries"],
                    result["errors"],
                    result["drops"],
                    weak_received,
                    weak_sent,
                ]
            )
    return out


if __name__ == "__main__":
    exe, root, start, count = sys.argv[1:5]
    w = csv.writer(sys.stdout)
    w.writerow(
        [
            "n",
            "seed",
            "case",
            "arm",
            "weak",
            "cut",
            "full",
            "worst",
            "hits",
            "none",
            "ms",
            "retries",
            "errors",
            "drops",
            "weak_received",
            "weak_sent",
        ]
    )
    jobs = [
        (exe, Path(root), n, s, c, *sys.argv[5:])
        for n, s, c in product(SIZES, range(int(start), int(start) + int(count)), CASES)
    ]
    with ThreadPoolExecutor(6) as pool:
        for rows in pool.map(run, jobs):
            w.writerows(rows)
            sys.stdout.flush()
