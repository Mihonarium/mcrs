import collections
import csv
import sys
from pathlib import Path

root = Path(sys.argv[1])
with (root / "summary.csv").open("w") as f:
    w = csv.writer(f)
    w.writerow(
        [
            "stage",
            "reach",
            "pace",
            "n",
            "mode",
            "runs",
            "messages",
            "recipient_pct",
            "everyone30_pct",
            "worst_pct",
            "tx_per_msg",
            "seconds_per_msg",
        ]
    )
    for stage, expected in zip(
        ["screen", "refine", "validate", "compact", "spacing", "siting"],
        [480, 560, 1200, 800, 300, 400],
    ):
        rows = list(csv.DictReader((root / (stage + ".csv")).open()))
        assert len(rows) == expected
        by = collections.defaultdict(list)
        for r in rows:
            assert 0 <= int(r["all30"]) <= int(r["all"]) <= int(r["n"]) - int(r["none"])
            for n in (r["n"], "all"):
                by[r["reach"], r["pace"], n, r["mode"]].append(r)
        for key, l in by.items():

            def total(k, group=l):
                return sum(int(x[k]) for x in group)

            n = total("n")
            w.writerow(
                [
                    stage,
                    *key,
                    len(l),
                    n,
                    *[
                        round(x, 3)
                        for x in [
                            100
                            * total("hits")
                            / sum(int(x["n"]) * (int(x["n"]) - 1) for x in l),
                            100 * total("all30") / n,
                            100 * total("worst") / (n - len(l)),
                            total("tx") / n,
                            total("ms") / n / 1000,
                        ]
                    ],
                ]
            )
