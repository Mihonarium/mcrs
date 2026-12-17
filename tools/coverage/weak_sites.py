"""Report directed survey delivery and receiver noise from synchronized logs."""

import csv
import json
import sys
from collections import defaultdict
from pathlib import Path
from statistics import median

from survey import summarize


def report(paths):
    noise = defaultdict(list)
    sites = set()
    for path in paths:
        with path.open() as f:
            for line in f:
                event = json.loads(line)
                sites.add(event["site"])
                if event["kind"] == "meter" and event["noise"] is not None:
                    noise[event["site"]].append(event["noise"])
    pairs = defaultdict(list)
    for src, dst, _, rssi, snr in summarize(paths):
        pairs[src, dst].append((rssi, snr))
    for src in sorted(sites):
        for dst in sorted(sites - {src}):
            trials = pairs[src, dst]
            hits = [r for r, s in trials if r != ""]
            values = sorted(noise[dst])
            yield [
                src,
                dst,
                len(trials),
                len(hits),
                round(len(hits) / len(trials), 4) if trials else "unknown",
                min(hits, default=""),
                median(values) if values else "",
                values[(9 * len(values) - 1) // 10] if values else "",
            ]


if __name__ == "__main__":
    writer = csv.writer(sys.stdout)
    writer.writerow(
        [
            "src",
            "dst",
            "eligible",
            "received",
            "delivery",
            "weakest_rssi",
            "noise_median",
            "noise_p90",
        ]
    )
    writer.writerows(
        sorted(
            report(list(map(Path, sys.argv[1:]))),
            key=lambda x: float(x[4]) if x[2] else 2,
        )
    )
