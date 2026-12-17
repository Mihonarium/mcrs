import collections
import csv
import sys

with open(sys.argv[1]) as f:
    d = list(csv.DictReader(f))
groups = collections.defaultdict(list)
for r in d:
    assert 0 <= int(r["all30"]) <= int(r["all"]) <= int(r["n"])
    if r["policy"] == "always":
        assert r["retries"] == r["n"]
    for n in [r["n"], "all"]:
        groups[n, r["case"], r["pace"], r["policy"]].append(r)
w = csv.writer(sys.stdout)
w.writerow(
    [
        "size",
        "case",
        "pace",
        "policy",
        "layouts",
        "messages",
        "recipient_pct",
        "all30_pct",
        "worst_pct",
        "none_pct",
        "tx_per_msg",
        "seconds_per_msg",
        "retry_pct",
    ]
)
for key, l in groups.items():

    def s(k, group=l):
        return sum(int(r[k]) for r in group)

    n = s("n")
    w.writerow(
        [
            *key,
            len(l),
            n,
            *[
                round(x, 2)
                for x in [
                    100 * s("hits") / sum(int(r["n"]) * (int(r["n"]) - 1) for r in l),
                    100 * s("all30") / n,
                    100 * s("worst") / (n - len(l)),
                    100 * s("none") / n,
                    s("tx") / n,
                    s("ms") / 1000 / n,
                    100 * s("retries") / n,
                ]
            ],
        ]
    )
