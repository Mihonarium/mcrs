"""Bootstrap complete-message fraction deltas over matched layouts."""

import csv
import numpy as np

data = {}
for path in ("results.csv", "sensitivity.csv", "fresh.csv"):
    with open(path) as f:
        for r in csv.DictReader(f):
            if r["n"] == "40":
                data.setdefault((r["pace"], r["arm"], r["mode"]), {})[r["seed"]] = int(
                    r["full"]
                )
rng = np.random.default_rng(33877)
for pace in ["quiet", "random"]:
    for arm, mode, other, baseline in [
        ("off", "zero", "off", "legacy"),
        ("off", "local", "off", "scan"),
        ("off", "heavy", "off", "local"),
        ("off", "local", "cpp", "local"),
        ("off", "lower", "off", "local"),
        ("off", "slope", "off", "local"),
        ("off", "noise", "off", "local"),
        ("off", "hold0", "off", "local"),
        ("off", "local5", "off", "local"),
        ("off", "hold3", "off", "local"),
    ]:
        if (pace, arm, mode) not in data:
            continue
        a, b = data[pace, arm, mode], data[pace, other, baseline]
        assert a.keys() == b.keys() and len(a) == 20
        diff = np.array([a[s] - b[s] for s in sorted(a)]) * 2.5
        lo, hi = np.percentile(rng.choice(diff, (20000, 20)).mean(1), [2.5, 97.5])
        print(pace, arm, mode, "minus", other, baseline, diff.mean(), lo, hi)
