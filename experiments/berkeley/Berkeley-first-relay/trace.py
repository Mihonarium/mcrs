import interference as i, os
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor


def trial(job, edges, opts, capture):
    opts["MCRS_TRACE"] = "1"
    raw = orig(job, edges, opts, capture=True)
    Path(f"{job[3] - 200000}-{job[-1]}").write_text(raw)
    return raw


orig = i.trial
i.trial = trial


def run(s):
    return i.run(
        (os.environ["MCRS_BRIDGE"], Path("/tmp/berk"), 40, s, "random", "local")
    )


with ThreadPoolExecutor(6) as pool:
    for a in pool.map(run, range(780100, 780120)):
        print(a)
