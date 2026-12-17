"""One row per receiver. Site numbers are local to one simulated layout."""

import csv
import json
import sys

from joint_summary import arrivals, combine


def report(rows):
    for (case, n, seed, mode), row in sorted(rows.items()):
        if mode == "band_b":
            continue
        hits = arrivals(row)
        if mode == "secondary":
            hits = combine(row, rows[case, n, seed, "base"])
            mode = "dual"
        if mode == "band_a":
            hits = combine(row, rows[case, n, seed, "band_b"])
            mode = "split"
        for i in range(n):
            missing = [
                j + 1
                for j in range(n)
                if j != i and hits.get((j, i), float("inf")) > 30000
            ]
            yield [
                case,
                n,
                seed,
                mode,
                i + 1,
                n - 1 - len(missing),
                n - 1,
                " ".join(map(str, missing)),
            ]


if __name__ == "__main__":
    records = {}
    with open(sys.argv[1]) as f:
        for line in f:
            r = json.loads(line)
            key = (r["case"], r["n"], r["seed"], r["mode"])
            if key in records or r["stats"]["errors"]:
                raise ValueError(key)
            records[key] = r
    writer = csv.writer(sys.stdout)
    writer.writerow(
        [
            "case",
            "n",
            "seed",
            "mode",
            "roof",
            "received30",
            "expected",
            "missing_sources30",
        ]
    )
    writer.writerows(report(records))
