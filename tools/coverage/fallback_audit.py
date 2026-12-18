"""Separate repeated weak destinations from isolated events and audit air costs."""

import csv
import json
import sys
from pathlib import Path

from display_site import advice, masks, sole


def audit(path):
    with (path / "audit.csv").open("w") as f, (path / "traces.jsonl").open() as log:
        w = csv.writer(f)
        w.writerow(
            [
                "n",
                "seed",
                "scenario",
                "sole",
                "repeated_at_same_site",
                "sole_at_prior_top",
                "prior_top",
                "no_evidence",
                "calibration_ms",
                "calibration_errors",
                "mcrs_errors",
            ]
        )
        for line in log:
            r = json.loads(line)
            for name, case in r["cases"].items():
                drill = case["calibration"]
                earlier = masks(drill["seen"])
                current = masks(case["best"]["seen"])
                a, b = sole(earlier), sole(current)
                top = max(range(r["n"]), key=lambda i: a[i]) if a else -1
                w.writerow(
                    [
                        r["n"],
                        r["seed"],
                        name,
                        b.total(),
                        sum(v for j, v in b.items() if a[j]),
                        b[top],
                        top,
                        int(advice(*earlier)["site"] is None),
                        drill["ms"],
                        drill["errors"],
                        case["best"]["errors"],
                    ]
                )


if __name__ == "__main__":
    audit(Path(sys.argv[1]))
