"""Aggregate paired application results, preserving each site's denominator."""

import csv
import json
import sys
from collections import defaultdict


def arrivals(row, field="heard"):
    return {
        (int(src), dst): t
        for dst, counts in enumerate(row[field])
        for src, t in counts.items()
        if int(src) != dst
    }


def score(n, hits, deadline):
    pairs = [(a, b) for (a, b), t in hits.items() if t <= deadline]
    count = [0] * n
    heard = [0] * n
    for a, b in pairs:
        count[a] += 1
        heard[b] += 1
    return [len(pairs) / (n * (n - 1)), count.count(n - 1) / n, min(heard) / (n - 1)]


def combine(x, y):
    assert all(x[k] == y[k] for k in ("n", "seed", "case"))
    h = arrivals(x)
    for k, t in arrivals(y).items():
        h[k] = min(t, h.get(k, t))
    return h


def summarize(rows):
    groups = defaultdict(list)
    for (n, case, seed, mode), row in rows.items():
        hits = arrivals(row)
        ms = row["stats"]["ms"]
        if mode == "secondary":
            other = rows[n, case, seed, "base"]
            hits = combine(other, row)
            ms += other["stats"]["ms"]
            mode = "dual"
        if mode == "band_a":
            other = rows[n, case, seed, "band_b"]
            hits = combine(other, row)
            ms += other["stats"]["ms"]
            mode = "split"
        if mode == "band_b":
            continue
        groups[n, case, mode].append(
            [*score(n, hits, 30000), *score(n, hits, 90000), ms / n / 1000]
        )
    for key, samples in sorted(groups.items()):
        yield [
            *key,
            len(samples),
            *[
                round(sum(col) / len(col) * (100 if i < 6 else 1), 3)
                for i, col in enumerate(zip(*samples, strict=True))
            ],
        ]


if __name__ == "__main__":
    data = {}
    for path in sys.argv[1:]:
        with open(path) as f:
            for line in f:
                r = json.loads(line)
                k = (r["n"], r["case"], r["seed"], r["mode"])
                assert k not in data and not r["stats"]["errors"]
                data[k] = r
    writer = csv.writer(sys.stdout)
    writer.writerow(
        [
            "houses",
            "case",
            "mode",
            "runs",
            "reach30",
            "all30",
            "worst30",
            "reach90",
            "all90",
            "worst90",
            "seconds",
        ]
    )
    writer.writerows(summarize(data))
