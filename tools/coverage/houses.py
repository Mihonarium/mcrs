"""Paired, synthetic rooftop graphs. See HOUSES.md for assumptions."""

import csv
import json
import math
import os
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from itertools import product

from sweep import graph

SIZES = (8, 12, 16, 20, 24, 28, 32, 36, 40)
GRAPHS = [
    "chain",
    "ring",
    "star",
    "grid",
    "tree",
    "twin",
    "double",
    "clique",
    "flats",
    "hills",
]
MODES = ["cpp", "off", "wide", "mixed", "guarded"]
SEEDS = (17, 83, 111)


def edges(g, n, seed):
    if g in ("flats", "hills"):
        return graph(seed, n, 2.5 if g == "flats" else 1.3, True)
    r = random.Random(seed)
    ids = list(range(n))
    r.shuffle(ids)
    out = [f"{i} {i + n} -84 -84\n" for i in range(n)]
    width = round(math.sqrt(n))
    for a in range(n):
        for b in range(a + 1, n):
            gap = b - a
            if {
                "chain": gap == 1,
                "ring": gap in (1, n - 1),
                "star": a == 0,
                "grid": gap == width or (gap == 1 and b % width != 0),
                "tree": (b - 1) // 2 == a,
                "twin": (a < n // 2) == (b < n // 2) or gap == 1,
                "double": (a < n // 2) == (b < n // 2) or gap in (1, n - 1),
                "clique": True,
            }[g]:
                x, y = sorted([ids[a] + n, ids[b] + n])
                out.append(f"{x} {y} -104 -104\n")
    return "".join(out)


def trial(
    args,
    custom_edges=None,
    overrides=None,
    roof_origin=False,
    diversity=False,
    *,
    capture=False,
):
    exe, n, g, seed, pace, mode = args
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith("MCRS_") and k not in ("STOCK", "MIX")
    }
    with tempfile.NamedTemporaryFile("w") as f:
        f.write(edges(g, n, seed) if custom_edges is None else custom_edges)
        f.flush()
        env.update(
            MCRS_EDGES=f.name,
            MCRS_AUDIENCE="1",
            MCRS_RELAYS=" ".join(map(str, range(n, n * 2))),
            MCRS_DRAIN="30000",
            MCRS_SCHEDULE=pace,
            MCRS_SIM_HOPS="16",
            MCRS_STOCK_HOPS="16",
            MCRS_CHANNEL="3 3 20 1",
            MCRS_RX_GUARD="1",
            MCRS_SCAN="5",
            MCRS_RF="-115 6 1 4 3 0 5",
            MCRS_LENGTHS="48",
            MCRS_SIM=f"{2 * n} {2 * n} {5 * n} {5 * n} 20 30 0 {seed} {n} 100 500 0 1 0 0 48 0 0",
            MCRS_POLICY="off" if mode in ("off", "cpp") else "wide",
        )
        if pace == "rush":
            env.update(MCRS_SCHEDULE="random", MCRS_WINDOW="10000")
        if pace == "quiet":
            env.update(
                MCRS_SCHEDULE="access",
                MCRS_SIM=f"{2 * n} {2 * n} {30 * n} {30 * n} 20 30 0 {seed} {n} 100 500 0 1 0 0 48 0 0",
            )
        if mode == "long":
            env.update(MCRS_SIM_HOPS="48", MCRS_STOCK_HOPS="48")
        if mode == "cpp":
            env["STOCK"] = "1"
        if mode == "mixed":
            env["MCRS_ALT_STOCK"] = "1"
        if mode == "guarded":
            env.update(MCRS_ECHO_GUARD="1", MCRS_ACCESS_PHASE="0")
        env.update(overrides or {})
        if roof_origin:
            params = env["MCRS_SIM"].split()
            params[11] = str(n)
            env["MCRS_SIM"] = " ".join(params)
        raw = subprocess.check_output(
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
    if capture:
        return raw
    retries = {}
    origins = {}
    seen = {}
    for line in raw.splitlines():
        if line.startswith("retry "):
            _, copy, original = line.split()
            retries[int(copy)] = int(original)
        elif line.startswith(("origin ", "arrival ")):
            typ, k, i, t = line.split()
            k, i, t = int(k), int(i), int(t)
            if typ == "origin":
                if k in retries:
                    assert origins[retries[k]][0] == i
                    continue
                origins[k] = (i, t)
                seen[k] = {}
            else:
                k = retries.get(k, k)
                if (diversity or i < n) and i % n != origins[k][0] % n:
                    seen[k].setdefault(i % n, t - origins[k][1])
    report = json.loads(raw.split("MCRS_REPORT ")[1].splitlines()[0])
    assert report["sent"] - len(retries) == len(origins) == n
    result = [
        n,
        g,
        seed,
        pace,
        mode,
        sum(map(len, seen.values())),
        sum(len(x) == n - 1 for x in seen.values()),
        sum(len(x) == n - 1 and max(x.values()) <= 30000 for x in seen.values()),
        sum(not x for x in seen.values()),
        min(sum(i in x for x in seen.values()) for i in range(n)),
        report["tx"],
        sum(b["tx_ms"] for b in report["boards"]),
    ]
    if "MCRS_RETRY" in env:
        result.append(len(retries))
    return result


if __name__ == "__main__":
    w = csv.writer(sys.stdout)
    w.writerow(
        [
            "n",
            "graph",
            "seed",
            "pace",
            "mode",
            "hits",
            "all",
            "all30",
            "none",
            "worst",
            "tx",
            "ms",
        ]
    )
    jobs = product([sys.argv[1]], SIZES, GRAPHS, SEEDS, ["random", "access"], MODES)
    if sys.argv[2:] == ["--stress"]:
        jobs = product(
            [sys.argv[1]], (8, 16, 24, 32, 40), GRAPHS, SEEDS, ["rush", "quiet"], MODES
        )
    elif sys.argv[2:] == ["--spatial"]:
        jobs = product(
            [sys.argv[1]],
            (8, 16, 24, 32, 40),
            ("flats", "hills"),
            range(401, 413),
            ["access", "random"],
            ("cpp", "off", "wide"),
        )
    elif sys.argv[2:] == ["--hops"]:
        jobs = product(
            [sys.argv[1]],
            SIZES,
            ("chain", "ring", "tree", "grid"),
            SEEDS,
            ["random", "access"],
            ["long"],
        )
    elif sys.argv[2:]:
        raise ValueError("Expected --stress, --spatial or --hops")
    with ThreadPoolExecutor(6) as pool:
        for row in pool.map(trial, jobs):
            w.writerow(row)
            sys.stdout.flush()
