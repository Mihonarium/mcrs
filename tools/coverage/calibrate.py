"""Calibrate a private directed RF graph from one-hop measurements and coordinates."""

import argparse
import csv
import json
import math
import statistics
from collections import defaultdict, deque
from pathlib import Path


def distance(a, b):
    p, q = map(math.radians, a)
    x, y = map(math.radians, b)
    h = (
        math.sin((x - p) / 2) ** 2
        + math.cos(p) * math.cos(x) * math.sin((y - q) / 2) ** 2
    )
    return 12742 * math.asin(math.sqrt(min(1, h)))


def fit(points):
    # Estimate median RSSI solely from successful samples. Loss is reported separately.
    if len(points) < 4:
        return None
    x, y = zip(*points)
    if max(x) - min(x) < 0.3:
        return None
    slope, intercept = statistics.linear_regression(x, y)
    if slope >= 0:
        return None
    rmse = math.sqrt(
        statistics.mean((a * slope + intercept - b) ** 2 for a, b in points)
    )
    return {
        "dbm_at_1km": round(intercept, 2),
        "loss_exponent": round(-slope / 10, 3),
        "rmse_db": round(rmse, 2),
    }


def routes(n, good, remove=None):
    # Endpoints never forward. A direct link has zero repeater hops.
    result = {}
    for src in range(n):
        work = deque([(src, 0)])
        visited = {src}
        while work:
            node, hops = work.popleft()
            for dst in good.get(node, ()):
                if dst == remove or dst in visited:
                    continue
                visited.add(dst)
                if dst < n:
                    result[src, dst] = hops
                else:
                    work.append((dst, hops + 1))
    return result


def backbone(n, good, limit=5):
    """Greedy pruning preserving directed reachability under any one roof outage."""
    roofs = set(range(n, 2 * n))

    def reachable(disabled):
        graph = {i: vs - disabled for i, vs in good.items() if i not in disabled}
        return {pair for pair, h in routes(n, graph).items() if h <= limit}

    initial = reachable(set())
    # Do not reduce coverage if the installation is already partitioned.
    if len(initial) != n * (n - 1):
        return []
    required = {i: reachable({i}) for i in roofs}
    backup = set()
    for site in sorted(roofs, key=lambda i: (len(good.get(i, ())), i)):
        skip = backup | {site}
        if reachable(skip) != initial:
            continue
        if all(required[j] <= reachable(skip | {j}) for j in roofs - skip):
            backup = skip
    return sorted(backup)


def calibrate(coords, rows, n, minimum=20, threshold=0.8):
    ids = set(range(2 * n))
    if set(coords) != ids:
        raise ValueError("Expected consecutive endpoint IDs then repeater IDs")
    if not all(-90 <= lat <= 90 and -180 <= lon <= 180 for lat, lon in coords.values()):
        raise ValueError("Bad coordinates")
    samples = defaultdict(dict)
    for row in rows:
        a, b = int(row["tx"]), int(row["rx"])
        tag = row["probe"].strip()
        if a == b or a not in ids or b not in ids or not tag or tag in samples[a, b]:
            raise ValueError("Bad or duplicate probe")
        dbm = float(row["rssi"]) if row["rssi"].strip() else None
        if dbm is not None and not -160 <= dbm <= 0:
            raise ValueError("Invalid RSSI")
        samples[a, b][tag] = dbm
    good = defaultdict(set)
    median = {}
    links = []
    points = []
    for (a, b), obs in sorted(samples.items()):
        received = [v for v in obs.values() if v is not None]
        p = len(received) / len(obs)
        km = distance(coords[a], coords[b])
        if received:
            median[a, b] = round(statistics.median(received))
            if min(a, b) >= n and km > 0.01 and len(received) >= 3:
                points.append((math.log10(km), median[a, b]))
        if len(obs) >= minimum and p >= threshold:
            good[a].add(b)
        links.append(
            {
                "tx": a,
                "rx": b,
                "km": round(km, 3),
                "sent": len(obs),
                "received": len(received),
                "median_dbm": median.get((a, b)),
            }
        )
    # Comparisons require the same transmitted frame and explicit listening records.
    heard = defaultdict(dict)
    for (a, b), obs in samples.items():
        if b >= n:
            heard[b].update({(a, k): v is not None for k, v in obs.items()})
    overlap = []
    for a in sorted(heard):
        for b in sorted(heard):
            if b <= a:
                continue
            common = heard[a].keys() & heard[b].keys()
            if not common:
                continue
            counts = [0] * 4
            for k in common:
                counts[heard[a][k] + 2 * heard[b][k]] += 1
            overlap.append(
                {
                    "left": a,
                    "right": b,
                    "matched": len(common),
                    "neither": counts[0],
                    "only_left": counts[1],
                    "only_right": counts[2],
                    "both": counts[3],
                }
            )
    base = routes(n, good)
    universe = {(a, b) for a in range(n) for b in range(n) if a != b}
    impact = {}
    for i in range(n, 2 * n):
        remaining = routes(n, good, i)
        impact[i] = {
            "lost_pairs": sorted(base.keys() - remaining.keys()),
            "still_reachable_over_five": sum(k > 5 for k in remaining.values()),
        }
    lines = []
    for a in range(2 * n):
        for b in range(a + 1, 2 * n):
            if (a, b) in median or (b, a) in median:
                lines.append(
                    f"{a} {b} {median.get((a, b), -160)} {median.get((b, a), -160)}"
                )
    result = {
        "backup_candidates": backbone(n, good),
        "relay_overlap": overlap,
        "links": links,
        "unmeasured_directions": 2 * n * (2 * n - 1) - len(samples),
        "fit": fit(points),
        "uncovered_pairs": sorted(universe - base.keys()),
        "beyond_five": sorted(k for k, v in base.items() if v > 5),
        "beyond_eight": sorted(k for k, v in base.items() if v > 8),
        "relay_outages": impact,
    }
    return result, "\n".join(lines) + "\n"


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("sites", type=Path)
    p.add_argument("probes", type=Path)
    p.add_argument("output", type=Path)
    args = p.parse_args()
    with args.sites.open() as f:
        rows = list(csv.DictReader(f))
    coords = {int(r["id"]): (float(r["lat"]), float(r["lon"])) for r in rows}
    if len(rows) != len(coords) or len(rows) % 2 or not 4 <= len(rows) <= 128:
        raise ValueError("Expected 2..64 sites with two nodes each")
    with args.probes.open() as f:
        report, edges = calibrate(coords, csv.DictReader(f), len(coords) // 2)
    args.output.mkdir(mode=0o700)
    (args.output / "edges.txt").write_text(edges)
    (args.output / "links.json").write_text(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
