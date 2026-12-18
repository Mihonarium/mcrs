"""Paired per-seed summaries. Cluster resampling retains nested sizes."""

import csv
import json
import sys
from collections import defaultdict
from pathlib import Path

import numpy as np
from display_site import masks
from fallback import analyze


def summarize(path):
    groups = defaultdict(dict)
    extra = defaultdict(list)
    with (path / "traces.jsonl").open() as f:
        for line in f:
            x = json.loads(line)
            for (
                n,
                seed,
                case,
                arm,
                target,
                weak,
                outage,
                full,
                worst,
                hits,
                none,
                ms,
                retries,
                drops,
            ) in analyze(x):
                for size in (n, 0):
                    groups[case, size, arm][seed, n] = np.array(
                        [
                            100 * full / n,
                            100 * worst / (n - 1),
                            100 * hits / n / (n - 1),
                            ms / n / 1000,
                            n - full,
                            none,
                            ms / 1000,
                            retries,
                            drops,
                        ]
                    )
                if arm == "one":
                    a, b = masks(x["cases"][case]["best"]["seen"])
                    # Even perfect local access at all homes cannot fix these.
                    for i, (indoor, roof) in enumerate(zip(a, b, strict=True)):
                        missing = set(range(n)) - {i} - indoor
                        if not missing:
                            continue
                        if not (indoor | roof):
                            kind = "no_other_home"
                        elif len(missing - roof) == 1:
                            kind = "single_miss_both"
                        elif missing - roof:
                            kind = "multi_miss_both"
                        elif len(missing) > 1:
                            kind = "multiple_local"
                        elif target in missing:
                            kind = "rescued"
                        else:
                            kind = "other_local"
                        extra[case].append(kind)
    with (path / "summary.csv").open("w") as f:
        w = csv.writer(f)
        w.writerow(
            [
                "scenario",
                "n",
                "arm",
                "full_pct",
                "worst_pct",
                "reach_pct",
                "sec_per_original",
                "incomplete",
                "no_recipient",
                "seconds",
                "retries",
                "drops",
                "paired_delta",
                "lo",
                "hi",
                "wins",
                "losses",
            ]
        )
        for (case, size, arm), rows in sorted(groups.items()):
            vals = np.array(list(rows.values()))
            ref = groups[case, size, "best"]
            delta = np.array([row[0] - ref[key][0] for key, row in rows.items()])
            clusters = defaultdict(list)
            for (s, n), v in zip(rows, delta, strict=True):
                clusters[s].append(v)
            assert set(clusters) == set(range(27100, 27124)) and all(
                len(c) == (1 if size else 5) for c in clusters.values()
            )
            means = [np.mean(x) for x in clusters.values()]
            ci = np.percentile(
                np.random.default_rng(377)
                .choice(means, (10000, len(means)))
                .mean(axis=1),
                [2.5, 97.5],
            )
            w.writerow(
                [
                    case,
                    size,
                    arm,
                    *np.round(vals[:, :4].mean(axis=0), 4),
                    *np.round(vals[:, 4:].sum(axis=0), 4),
                    *np.round([delta.mean(), *ci], 4),
                    sum(delta > 0),
                    sum(delta < 0),
                ]
            )
    with (path / "failures.csv").open("w") as f:
        w = csv.writer(f)
        names = [
            "no_other_home",
            "single_miss_both",
            "multi_miss_both",
            "multiple_local",
            "rescued",
            "other_local",
        ]
        w.writerow(["scenario", *names])
        for k, v in extra.items():
            w.writerow([k, *[v.count(name) for name in names]])


if __name__ == "__main__":
    summarize(Path(sys.argv[1]))
