"""Report equal-weight size/layout means and paired seed-block bootstrap."""

import csv
import sys
from collections import defaultdict

import numpy as np


def read(path):
    with open(path) as f:
        return list(csv.DictReader(f))


def metrics(r):
    n = int(r["n"])
    f = int(r["full"])
    w = int(r["worst"])
    h = int(r["hits"])
    return np.array(
        [
            100 * f / n,
            100 * w / (n - 1),
            int(r["ms"]) / 1000,
            n - f,
            n * (n - 1) - h,
            int(r["none"]),
            100 * int(r["weak_received"]) / (n - 1),
            100 * int(r["weak_sent"]) / (n - 1),
            int(r["retries"]),
        ]
    )


def compare(rows, reference, treatment, case, rng):
    group = {
        a: {
            (int(r["seed"]), int(r["n"])): metrics(r)
            for r in rows
            if r["case"] == case and r["arm"] == a
        }
        for a in (reference, treatment)
    }
    a, b = group.values()
    assert a.keys() == b.keys()
    seeds = sorted({s for s, n in a})
    sizes = sorted({n for s, n in a})
    # Cluster on seed: related layouts at different sizes stay together.
    va = np.array([[a[s, n] for n in sizes] for s in seeds])
    vb = np.array([[b[s, n] for n in sizes] for s in seeds])
    diff = (vb - va).mean(1)
    boots = diff[rng.integers(len(seeds), size=(20000, len(seeds)))].mean(1)
    stats = np.stack([diff.mean(0), *np.percentile(boots, [2.5, 97.5], axis=0)])
    print(case, reference, "->", treatment)
    for k in [0, 1, 4, 6, 7]:
        print(
            (
                "full_pct",
                "worst_pct",
                "tx_s",
                "incomplete",
                "missed",
                "none",
                "weak_rx_pct",
                "weak_tx_pct",
                "retries",
            )[k],
            np.round(stats[:, k], 3),
        )
    print("tx change %", round(100 * (vb[:, :, 2].sum() / va[:, :, 2].sum() - 1), 3))


if __name__ == "__main__":
    rows = read(sys.argv[1])
    keys = {(r["case"], r["arm"], r["seed"], r["n"]) for r in rows}
    assert len(keys) == len(rows)
    groups = defaultdict(list)
    for r in rows:
        assert 0 <= int(r["retries"]) <= 2 * int(r["n"])
        groups[r["case"], r["arm"]].append(r)
    print(
        "case arm runs avg_full% avg_worst% total_tx_s incomplete missed_pairs total_no_recipient weak_received% weak_sent% retries"
    )
    for (case, arm), group in sorted(groups.items()):
        a = np.array([metrics(r) for r in group])
        print(
            case,
            arm,
            len(group),
            *np.round(a.mean(0)[:2], 3),
            *np.round(a.sum(0)[2:6], 3),
            *np.round(a.mean(0)[6:8], 3),
            int(a.sum(0)[8]),
        )
    cases = sorted({r["case"] for r in rows})
    rng = np.random.default_rng(76501)
    if "targeted_roof" in {r["arm"] for r in rows}:
        pairs = [
            ("planned_roof", "targeted_roof"),
            ("random_roof", "targeted_roof"),
            ("wire_three", "targeted_roof"),
            ("stock_targeted", "targeted_roof"),
            ("stock_three", "stock_targeted"),
        ]
    elif "planned_roof" in {r["arm"] for r in rows}:
        pairs = [
            ("wire_three", "planned_roof"),
            ("random_roof", "planned_roof"),
            ("best_two", "planned_roof"),
            ("stock_echo", "planned_roof"),
            ("stock_planned", "planned_roof"),
            ("stock_three", "stock_planned"),
        ]
    else:
        pairs = [
            ("best_two", "wire_two"),
            ("best_two", "wire_three"),
            ("stock_two", "wire_three"),
            ("stock_three", "wire_three"),
        ]
    for case in cases:
        for ref, treat in pairs:
            compare(rows, ref, treat, case, rng)
