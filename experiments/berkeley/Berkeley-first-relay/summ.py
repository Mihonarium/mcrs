import csv, numpy as np

d = {
    (int(s), arm): np.array([int(f), int(w), 1560 - int(h), int(n), int(t), int(e)])
    for s, arm, f, w, h, n, t, e in csv.reader(open("scans.csv"))
}
for start, end in [(780100, 780120), (812000, 812080)]:
    seeds = [s for s in range(start, end) if (s, "cpp") in d]
    print(len(seeds))
    if not seeds:
        continue
    for k in ["cpp", "0", "5", "21"]:
        a = np.array([d[s, k] for s in seeds])
        print(k, a.sum(0), a[:, 0].mean() * 2.5)
        x = np.array([d[s, k][2] - d[s, "cpp"][2] for s in seeds])
        print(
            np.percentile(
                np.random.default_rng(7).choice(x, (10000, len(x))).sum(1), [2.5, 97.5]
            )
        )
