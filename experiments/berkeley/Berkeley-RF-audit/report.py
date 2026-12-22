import csv, collections, sys

g = collections.defaultdict(list)
with open(sys.argv[1]) as f:
    for row in csv.DictReader(f):
        g[row["pace"], int(row["n"]), row["arm"], row["mode"]].append(row)
w = csv.writer(sys.stdout)
w.writerow(
    "pace n arm mode layouts full total worst_pct missed_pairs zero_delivery total_s indoor_pct roof_pct".split()
)
for key, rows in sorted(g.items()):

    def s(k, rows=rows):
        return sum(float(r[k]) for r in rows)

    n = key[1]
    m = len(rows)
    w.writerow(
        [
            *key,
            m,
            int(s("full")),
            m * n,
            round(100 * s("worst") / m / (n - 1), 3),
            int(n * (n - 1) * m - s("hits")),
            int(s("none")),
            round(s("ms") / 1000, 3),
            *[round(s(k) * 100 / m, 3) for k in ["indoor120", "roof120"]],
        ]
    )
