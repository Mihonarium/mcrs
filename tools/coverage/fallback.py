"""Matched indoor and wired roof delivery on Berkeley housing draws."""

import csv
import json
import random
import sys
from concurrent.futures import ThreadPoolExecutor
from itertools import product
from pathlib import Path

from berkeley import load
from display_site import choose, masks, score
from houses import trial
from link_budget import network


def decode(raw, n):
    retry = {}
    seen = [{} for _ in range(n)]
    orig = {}
    for line in raw.splitlines():
        fields = line.split()
        if not fields:
            continue
        if fields[0] == "retry":
            retry[int(fields[1])] = int(fields[2])
        elif fields[0] == "origin":
            k, i, t = map(int, fields[1:])
            if k not in retry:
                orig[k] = (i, t)
            else:
                assert orig[retry[k]][0] == i
        elif fields[0] == "arrival":
            k, i, t = map(int, fields[1:])
            src, start = orig[retry.get(k, k)]
            if i % n != src:
                seen[src].setdefault(i, t - start)
    stats = json.loads(raw.split("MCRS_REPORT ")[1].splitlines()[0])
    assert sorted(i for i, t in orig.values()) == list(range(n))
    assert stats["sent"] == n + len(retry)
    return {
        "seen": seen,
        "errors": stats["errors"],
        "ms": sum(x["tx_ms"] for x in stats["boards"]),
        "retries": len(retry),
        "drops": stats["source_drops"],
        "tx": stats["tx"],
        "rf": json.loads(raw.split("MCRS_RF ")[1].splitlines()[0]),
    }


def evaluate(job):
    exe, root, n, seed = job
    rng = random.Random(seed + 133337)
    weak = rng.randrange(n)
    outage = rng.randrange(n)
    edges = network(root, n, seed, "high_tx")

    def radio(data, air, mode, noise):
        options = {
            "MCRS_RETRY": "" if mode == "stock" else "echo",
            "MCRS_RF": f"{noise} 6 1 4 3 0 5",
            "MCRS_LENGTHS": "32",
        }
        return decode(
            trial(
                (
                    exe,
                    n,
                    "berkeley",
                    air,
                    "random",
                    "cpp" if mode.startswith("stock") else "off",
                ),
                data,
                options,
                capture=True,
            ),
            n,
        )

    cases = {}
    for name in ["ordinary", "shielded", "outage", "noisy"]:
        extra = 18 if name == "shielded" else 0
        noise = -109 if name == "noisy" else -115
        data = []
        for row in edges.splitlines():
            i, j, x, y = map(int, row.split())
            if name == "outage" and n + outage in (i, j):
                continue
            loss = extra if weak in (i, j) else 0
            data.append(f"{i} {j} {max(-159, x - loss)} {max(-159, y - loss)}\n")
        data = "".join(data)
        train = (
            cases["ordinary"]["calibration"]
            if name == "outage"
            else radio(data, seed + 100000, "best", noise)
        )
        cases[name] = dict(
            calibration=train,
            **{
                m: radio(data, seed + 200000, m, noise)
                for m in ("stock", "stock_retry", "best")
            },
        )
    return {"n": n, "seed": seed, "weak": weak, "outage": outage, "cases": cases}


def analyze(item):
    n = item["n"]
    for name, r in item["cases"].items():
        target = choose(*masks(r["calibration"]["seen"]))
        for key, arm, sites in (
            ("stock", "stock", set()),
            ("stock_retry", "stock_retry", set()),
            ("best", "best", set()),
            ("best", "one", {target}),
            ("best", "all", set(range(n))),
            ("best", "random", None),
        ):
            window = r[key]
            a, b = masks(window["seen"])
            if sites is None:
                metrics = [
                    sum(col) / n
                    for col in zip(*(score(a, b, {i}) for i in range(n)), strict=True)
                ]
            else:
                metrics = score(a, b, sites)
            yield [
                n,
                item["seed"],
                name,
                arm,
                target,
                item["weak"],
                item["outage"],
                *metrics,
                window["ms"],
                window["retries"],
                window["drops"],
            ]


if __name__ == "__main__":
    exe, root, folder = sys.argv[1:]
    root = Path(root)
    out = Path(folder)
    out.mkdir(exist_ok=True)
    sites, _ = load(root)
    assert len(sites) == 1219 and sites[:, 2].sum() == 52331
    with (
        (out / "traces.jsonl").open("x") as log,
        (out / "runs.csv").open("x") as results,
        ThreadPoolExecutor(6) as pool,
    ):
        w = csv.writer(results)
        w.writerow(
            [
                "n",
                "seed",
                "scenario",
                "arm",
                "target",
                "weak",
                "outage",
                "full",
                "worst",
                "hits",
                "none",
                "ms",
                "retries",
                "drops",
            ]
        )
        for item in pool.map(
            evaluate, product([exe], [root], [8, 16, 24, 32, 40], range(27100, 27124))
        ):
            print(json.dumps(item, separators=(",", ":")), file=log, flush=True)
            w.writerows(analyze(item))
            results.flush()
