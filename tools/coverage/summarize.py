"""Summarize one or more raw sweep CSVs next to their inputs."""

import csv
import statistics as st
import sys
from collections import defaultdict
from pathlib import Path

for path in map(Path, sys.argv[1:]):
    f = str(path.with_suffix(""))
    d = defaultdict(list)
    with path.open(newline="") as source:
        for r in csv.DictReader(source):
            k = tuple(r[x] for x in ("homes", "reach_km", "hops", "mode", "schedule"))
            n = int(k[0])
            t = int(r["sent"])
            d[k].append(
                [100 * int(r["hits"]) / (t * (n - 1)), 100 * int(r["all1"]) / t]
                + [
                    100 * int(r["all" + str(i)]) / (10 // i) if r["all2"] else None
                    for i in [2, 3, 5, 10]
                ]
                + [int(r["tx_ms"]) / t, int(r["p95_ms"]) if r["p95_ms"] else None]
            )
    if not d:
        raise ValueError(f"No results in {path}")
    with open(f + "-summary.csv", "w", newline="") as dest:
        w = csv.writer(dest)
        w.writerow(
            [
                "homes",
                "nominal_km",
                "hops",
                "policy",
                "schedule",
                "layouts",
                "mean_recipient_pct",
                "everyone_once_pct",
                "everyone_2_pct",
                "everyone_3_pct",
                "everyone_5_pct",
                "everyone_10_pct",
                "tx_ms_per_submission",
                "median_p95_ms",
            ]
        )
        for k, v in d.items():
            vals = [
                round(
                    (st.mean if j != 7 else st.median)([i for i in c if i is not None]),
                    2,
                )
                if any(i is not None for i in c)
                else ""
                for j, c in enumerate(zip(*v))
            ]
            w.writerow([*k, len(v), *vals])
