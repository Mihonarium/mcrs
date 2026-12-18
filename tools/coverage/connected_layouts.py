"""Historical connected-layout screening for the RF sensitivity study."""

import csv
import sys
from concurrent.futures import ThreadPoolExecutor
from itertools import product
from pathlib import Path

from display_site import masks, score
from fallback import decode
from houses import trial
from link_budget import network

root = Path(sys.argv[2])
exe = sys.argv[1]


def qualify(n, seed):
    edges = network(root, n, seed, "high_tx")
    adj = [set() for _ in range(2 * n)]
    for line in edges.splitlines():
        i, j, x, y = map(int, line.split())
        if min(x, y) >= -116:
            adj[i].add(j)
            adj[j].add(i)
    roofs = set(range(n, 2 * n))

    def connected(target):
        seen = {min(target)}
        while True:
            nxt = seen | set.union(*(adj[j] & target for j in seen))
            if nxt == seen:
                return seen == target
            seen = nxt

    return all(j + n in adj[j] for j in range(n)) and connected(roofs)


def run(job):
    n, seed, pace, arm = job
    opts = {
        "MCRS_RETRY": "" if arm == "stock" else "echo",
        "MCRS_LENGTHS": "32",
        "MCRS_RF": "-115 6 1 4 3 0 5",
    }
    raw = trial(
        (
            exe,
            n,
            "berkeley",
            seed + 200000,
            pace,
            "cpp" if arm.startswith("stock") else "off",
        ),
        network(root, n, seed, "high_tx"),
        opts,
        capture=True,
    )
    d = decode(raw, n)
    a, b = masks(d["seen"])
    full, worst, hits, none = score(a, b, set())
    roofed = score(a, b, set(range(n)))
    return [
        n,
        seed,
        pace,
        arm,
        full,
        worst,
        hits,
        none,
        d["ms"],
        d["retries"],
        d["errors"],
        roofed[0],
    ]


if __name__ == "__main__":
    jobs = []
    for n in [8, 24, 40]:
        seen = 0
        for s in range(33100, 34100):
            if qualify(n, s):
                jobs.extend(
                    product(
                        [n],
                        [s],
                        ["rush", "random", "quiet"],
                        ["stock", "stock_retry", "mcrs_retry"],
                    )
                )
                seen += 1
                if seen == 20:
                    print(n, "last seed", s, file=sys.stderr, flush=True)
                    break
        assert seen == 20
    w = csv.writer(sys.stdout)
    w.writerow(
        [
            "n",
            "seed",
            "pace",
            "arm",
            "full",
            "worst",
            "hits",
            "none",
            "ms",
            "retries",
            "errors",
            "full_roof",
        ]
    )
    with ThreadPoolExecutor(6) as pool:
        for row in pool.map(run, jobs):
            w.writerow(row)
            sys.stdout.flush()
