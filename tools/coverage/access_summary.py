"""Summarize access trials by household count, range, schedule and policy."""

import csv
import statistics
import sys
from collections import defaultdict


def summarize(files, out):
    groups = defaultdict(list)
    for f in files:
        with open(f, newline="") as src:
            for r in csv.DictReader(src):
                n = int(r["homes"])
                k = (n, float(r["reach_km"]), r["schedule"], r["mode"])
                sent = int(r["sent"])
                groups[k].append(
                    (
                        int(r["seed"]),
                        100 * int(r["everyone"]) / sent,
                        100 * int(r["nobody"]) / sent,
                        100 * int(r["hits"]) / sent / (n - 1),
                        int(r["tx"]) / sent,
                        int(r["tx_ms"]) / sent,
                        int(r["suppressed"]),
                    )
                )
    writer = csv.writer(out)
    writer.writerow(
        [
            "homes",
            "reach_km",
            "schedule",
            "mode",
            "layouts",
            "everyone_pct",
            "nobody_pct",
            "individual_pct",
            "tx_per_message",
            "tx_ms_per_message",
            "suppressed_per_layout",
        ]
    )
    for k, rows in sorted(groups.items()):
        if len({r[0] for r in rows}) != len(rows):
            raise ValueError("Duplicate seed in group")
        writer.writerow(
            [
                *k,
                len(rows),
                *[round(statistics.mean(c), 3) for c in list(zip(*rows))[1:]],
            ]
        )


if __name__ == "__main__":
    summarize(sys.argv[1:], sys.stdout)
