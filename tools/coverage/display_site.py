"""Choose an optional local display from one completed check-in drill."""

import csv
import json
import sys
from collections import Counter
from pathlib import Path

DEADLINE = 30000
USB = 500


def masks(seen, delay=USB):
    n = len(seen)
    indoor = []
    roof = []
    for i, row in enumerate(seen):
        indoor.append(
            {
                int(j)
                for j, t in row.items()
                if int(j) < n and int(j) != i and t <= DEADLINE
            }
        )
        roof.append(
            {
                int(j) - n
                for j, t in row.items()
                if int(j) >= n and int(j) - n != i and t + delay <= DEADLINE
            }
        )
    return indoor, roof


def choose(indoor, roof):
    # First maximize the count of messages completed by one extra display.
    # Break ties by additional deliveries, then lower prior reception.
    n = len(indoor)

    def value(j):
        saved = [len(a) for a, b in zip(indoor, roof, strict=True) if j in b - a]
        return saved.count(n - 2), len(saved), -sum(j in a for a in indoor)

    return max(range(n), key=value)


def score(indoor, roof, sites):
    n = len(indoor)
    counts = [0] * n
    full = none = hits = 0
    for a, b in zip(indoor, roof, strict=True):
        got = a | (b & sites)
        hits += len(got)
        full += len(got) == n - 1
        none += not got
        for j in got:
            counts[j] += 1
    return full, min(counts), hits, none


def read_drill(path):
    # One row per ordered source/receiver pair. A blank means confirmed miss.
    with path.open() as f:
        reader = csv.DictReader(f)
        if reader.fieldnames != ["source", "receiver", "indoor_ms", "roof_ms"]:
            raise ValueError("Unexpected drill columns")
        pairs = {}
        for row in reader:
            i, j = int(row["source"]), int(row["receiver"])
            if i == j or (i, j) in pairs or not 0 <= i < 40 or not 0 <= j < 40:
                raise ValueError("Invalid site pair")
            pairs[i, j] = row
    n = 1 + max(max(k) for k in pairs)
    if n < 8 or len(pairs) != n * (n - 1):
        raise ValueError("Incomplete drill")
    seen = [{} for _ in range(n)]
    for (i, j), row in pairs.items():
        for key, idx in (("indoor_ms", j), ("roof_ms", j + n)):
            if row[key] != "":
                delay = int(row[key])
                if delay < 0:
                    raise ValueError("Negative receipt delay")
                seen[i][idx] = delay
    return masks(seen)


def sole(sets):
    a, b = sets
    lost = Counter()
    for i, (x, y) in enumerate(zip(a, b, strict=True)):
        missing = set(range(len(a))) - {i} - x - y
        if len(missing) == 1:
            lost.update(missing)
    return lost


def advice(a, b):
    site = choose(a, b)
    isolated = sole((a, b))
    before = score(a, b, set())
    after = score(a, b, {site})
    return {
        "site": site if after[2] > before[2] else None,
        "if_one_required": site,
        "investigate_roof_link": max(range(len(a)), key=lambda i: isolated[i])
        if isolated
        else None,
        "sole_misses_by_site": dict(isolated),
        "extra_complete_in_drill": after[0] - before[0],
        "extra_receipts_in_drill": after[2] - before[2],
    }


if __name__ == "__main__":
    print(json.dumps(advice(*read_drill(Path(sys.argv[1])))))
