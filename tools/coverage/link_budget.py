"""Directional link budget sensitivity study on Berkeley housing draws."""

import csv
import sys
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
from itertools import product
from pathlib import Path

import numpy as np

from berkeley import load, terrain
from houses import trial

# Rooftop TX power, receiver noise, extra indoor loss per indoor endpoint.
CASES = {
    "default": (14, -115, 0),
    "quiet_rx": (14, -119, 0),
    "loud_rx": (14, -109, 0),
    "high_tx": (22, -115, 0),
    "indoor": (14, -115, 10),
    "high_quiet": (22, -119, 0),
    "high_loud": (22, -109, 0),
    "high_indoor": (22, -115, 10),
}


@lru_cache(maxsize=128)
def network(root, n, seed, case):
    tx, _, extra = CASES[case]
    a, b, m, bias = terrain(root, n, seed)
    # Remove the old -122.5 dBm at 1 km anchor and 10 dB endpoint penalties.
    # Keep exponent, terrain, correlated scatter and directional asymmetry.
    loss = 132.41 - (m + 122.5 + 10 * ((a < n).astype(int) + (b < n)))

    def net(i):
        # Roof 2 dBi less 1 dB feed/mismatch, handheld 0 dBi behind walls.
        return np.where(i < n, -10 - extra, 1)

    def power(i, sign):
        return np.maximum(
            -159,
            np.rint(
                np.where(i < n, 14, tx) + net(a) + net(b) - loss + sign * bias
            ).astype(int),
        )

    f, g = power(a, 1), power(b, -1)
    return "".join(
        f"{i} {j} {x} {y}\n"
        for i, j, x, y in zip(a, b, f, g, strict=True)
        if max(x, y) >= -140
    )


def run(job):
    exe, root, n, seed, case, pace, policy = job
    opts = {"MCRS_RETRY": ""}
    opts["MCRS_RF"] = f"{CASES[case][1]} 6 1 4 3 0 5"
    if policy in ("echo", "always"):
        opts["MCRS_RETRY"] = policy
    if policy == "compact_echo":
        opts["MCRS_RETRY"] = "echo"
    if policy in ("compact", "compact_echo"):
        opts["MCRS_LENGTHS"] = "32"
    row = trial(
        (exe, n, case, seed, pace, "cpp" if policy == "cpp" else "off"),
        network(root, n, seed, case),
        opts,
    )
    row[4] = policy
    return row


if __name__ == "__main__":
    exe, root, *args = sys.argv[1:]
    root = Path(root)
    load(root)
    w = csv.writer(sys.stdout)
    w.writerow(
        [
            "n",
            "case",
            "seed",
            "pace",
            "policy",
            "hits",
            "all",
            "all30",
            "none",
            "worst",
            "tx",
            "ms",
            "retries",
        ]
    )
    sizes, seeds, cases = (
        (8, 24, 40),
        range(820, 826),
        ["default", "quiet_rx", "loud_rx", "high_tx", "indoor"],
    )
    if args == ["--solar"]:
        sizes, seeds, cases = (
            (40,),
            range(901, 913),
            ["high_tx", "high_quiet", "high_loud", "high_indoor", "default"],
        )
    elif args:
        raise ValueError("expected --solar")
    with ThreadPoolExecutor(6) as pool:
        for row in pool.map(
            run,
            product(
                [exe],
                [root],
                sizes,
                seeds,
                cases,
                ("random", "access"),
                ("cpp", "off", "echo", "always", "compact")
                + (("compact_echo",) if args else ()),
            ),
        ):
            w.writerow(row)
            sys.stdout.flush()
