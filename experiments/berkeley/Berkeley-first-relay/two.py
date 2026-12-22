import interference as i, os, csv, sys
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor

orig = i.trial


def trial(job, edges, opts, capture):
    if job[-1] == "cpp":
        return orig(job, edges, dict(opts, WHY_TWO="1"), capture=True)
    for ms in [21]:
        raw = orig(job, edges, dict(opts, WHY_SCAN=str(ms), WHY_TWO="1"), capture=True)
        d = i.decode(raw, 40)
        a, b = i.masks(d["seen"])
        w.writerow([job[3] - 200000, ms, *i.score(a, b, set()), d["ms"], d["errors"]])
    return raw


i.trial = trial
w = csv.writer(sys.stdout)


def run(s):
    return i.run(
        (os.environ["MCRS_BRIDGE"], Path("/tmp/berk"), 40, s, "random", "local")
    )


with ThreadPoolExecutor(6) as pool:
    for a, b in pool.map(run, [*range(780100, 780120), *range(812000, 812080)]):
        w.writerow([b[1], "cpp", *b[5:10], b[11]])
        sys.stdout.flush()
