"""Validate a full comparison run and emit per-cell and equal-layout means."""

import csv
import statistics as stats
import sys
from collections import defaultdict
from pathlib import Path


def summarize(folder):
    counts = {
        "default": 720,
        "size": 1296,
        "shape": 1080,
        "load": 324,
        "real": 2560,
        "cause": 1200,
        "rx0": 600,
        "rx5": 600,
        "rx12": 600,
        "field": 2880,
        "guarded": 2880,
        "extra": 2880,
    }
    cells = defaultdict(list)
    for label, count in counts.items():
        with (folder / (label + ".csv")).open() as f:
            rows = list(csv.DictReader(f))
        if len(rows) != count:
            raise ValueError(f"{label}: expected {count}, got {len(rows)}")
        for r in rows:
            key = (
                "guarded" if label == "extra" else label,
                int(r["n"]),
                r["graph"],
                int(r["interval_s"]),
                r["schedule"],
                r["policy"],
            )
            if sum(map(int, r["per_house"].split())) != int(r["delivered"]) or int(
                r["delivered"]
            ) > int(r["sent"]):
                raise ValueError(r)
            cells[key].append(r)
    with (folder / "summary.csv").open("w") as f:
        w = csv.writer(f)
        w.writerow(
            [
                "suite",
                "n",
                "graph",
                "interval_s",
                "schedule",
                "policy",
                "seeds",
                "submitted",
                "delivered",
                "delivery_pct",
                "median_seed_p95_ms",
                "tx_ms_per_submit",
                "mean_worst_house_pct",
                "mean_delta_pp",
                "paired_se_pp",
            ]
        )
        for key, rows in cells.items():
            other = cells[(*key[:-1], "cpp")]
            assert [r["seed"] for r in rows] == [r["seed"] for r in other]
            assert len({r["seed"] for r in rows}) == len(rows)

            def rate(r):
                return 100 * int(r["delivered"]) / int(r["sent"])

            delta = [rate(a) - rate(b) for a, b in zip(rows, other)]
            latency = [int(r["p95_ms"]) for r in rows if r["p95_ms"]]
            sent = sum(int(r["sent"]) for r in rows)
            delivered = sum(int(r["delivered"]) for r in rows)
            worst = stats.mean(
                min(map(int, r["per_house"].split())) * key[1] * 100 / int(r["sent"])
                for r in rows
            )
            w.writerow(
                [
                    *key,
                    len(rows),
                    sent,
                    delivered,
                    round(100 * delivered / sent, 3),
                    stats.median(latency) if latency else "",
                    round(sum(int(r["airtime_ms"]) for r in rows) / sent, 2),
                    round(worst, 2),
                    round(stats.mean(delta), 3),
                    round(stats.stdev(delta) / len(delta) ** 0.5, 3),
                ]
            )
    print(
        sum(counts.values()),
        "trials",
        sum(int(r["sent"]) for rows in cells.values() for r in rows),
        "submissions",
    )


if __name__ == "__main__":
    summarize(Path(sys.argv[1]))
