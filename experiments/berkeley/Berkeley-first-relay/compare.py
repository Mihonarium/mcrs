import numpy as np, csv

for start, end in [(780100, 780120), (812000, 812080)]:
    for arm in ("21", "cpp"):

        def read(file):
            return {
                int(s): np.array(
                    [int(f), int(w), 1560 - int(h), int(n), int(t), int(e)]
                )
                for s, k, f, w, h, n, t, e in csv.reader(open(file))
                if k == arm and start <= int(s) < end
            }

        a, b = map(read, ["scans.csv", "two.csv"])
        assert len(a) == len(b) == end - start
        print(start, arm)
        for data in (a, b):
            v = np.array(list(data.values())).sum(0)
            print(v, v[0] * 2.5 / len(a), v[1] * 100 / 39 / len(a))
        delta = np.array([b[i] - a[i] for i in sorted(a)])
        print(
            "paired 95% CI",
            np.percentile(
                delta[
                    np.random.default_rng(7).integers(0, len(a), (10000, len(a)))
                ].sum(1),
                [2.5, 97.5],
                axis=0,
            ),
        )
