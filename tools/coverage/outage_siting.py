"""Optional extra roof selected against single-roof outages before evaluation."""

import csv
import random
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
from itertools import product
from pathlib import Path

import numpy as np
from berkeley import locations, terrain
from display_site import masks, score
from fallback import decode
from houses import trial
from interference import trace
from link_budget import network
from path_repair import SIZES, environment

ARMS = ("stock_echo", "best_two", "wire_three", "random_roof", "planned_roof")
CASES = ("ordinary", "outage", "joint")


def planning_matrix(root, n, seed):
    size = n + 20
    a, b, mean, _ = terrain(root, size, seed, True)
    # Already includes -10 per indoor endpoint; restore reference anchor only.
    net = mean + 122.5 - 132.41 + (a >= size).astype(int) + (b >= size).astype(int)
    power = net + np.where(a < size, 14, 22)
    m = np.full((2 * size, 2 * size), -180.0)
    m[a, b] = power
    m[b, a] = power
    np.fill_diagonal(m, 0)
    return m


def per_home_values(matrix, n):
    """Average bidirectional margin under every existing own-roof failure."""
    # first n endpoints clients; remaining n+1 roofs
    a = matrix[:n, n:]
    r = matrix[n:, n:]
    client = matrix[:n, :n]
    row_values = []
    for i in range(n):
        roofs = np.arange(n + 1) != i
        # Link bottlenecks over every path between the surviving roofs.
        rr = r[np.ix_(roofs, roofs)].copy()
        for k in range(n):
            rr = np.maximum(rr, np.minimum(rr[:, k, None], rr[k, None, :]))
        ar = a[:, roofs]
        # Stress one shielded client; no knowledge of which site is weak in evaluation.
        reach = np.max(np.minimum(ar[i, :, None] - 18, rr), axis=0)
        dest = np.max(np.minimum(reach[None, :], ar), axis=1)
        dest = np.maximum(dest, client[i] - 18)
        margins = np.delete(dest, i)
        # Saturate strong paths so a good link cannot compensate for a bad one.
        row_values.append(np.clip(margins + 128, 0, 18).mean())
    return np.array(row_values)


def value(matrix, n):
    rows = per_home_values(matrix, n)
    return np.mean(rows), np.min(rows)


@lru_cache(maxsize=64)
def candidate_values(root, n, seed):
    m = planning_matrix(root, n, seed)
    size = n + 20
    common = list(range(n)) + list(range(size, size + n))
    vals = []
    for k in range(20):
        ids = common + [size + n + k]
        vals.append(per_home_values(m[np.ix_(ids, ids)], n))
    return np.array(vals)


def select(root, n, seed, target=None):
    values = candidate_values(root, n, seed)
    vals = [(row.mean(), row.min()) for row in values]
    # Optimize the average weak-home outage margin across unknown weak sites.
    # Secondary tie break: worst of those sites.
    chosen = max(
        range(20),
        key=lambda k: vals[k] if target is None else (values[k, target], *vals[k]),
    )
    return chosen, vals[chosen]


def extra_links(root, n, seed, candidate, loss, cut):
    size = n + 20
    other = size + n + candidate
    remap = {
        **{j: j for j in range(n)},
        **{size + j: n + j for j in range(n)},
        other: 2 * n,
    }
    data = []
    for line in network(root, size, seed, "high_tx").splitlines():
        a, b, x, y = map(int, line.split())
        if other not in (a, b) or a not in remap or b not in remap:
            continue
        a, b = remap[a], remap[b]
        if cut in (a, b):
            continue
        ex = (loss[a] if a < n else 0) + (loss[b] if b < n else 0)
        data.append(f"{a} {b} {max(-159, x - ex)} {max(-159, y - ex)}\n")
    return "".join(data)


def run(job):
    exe, root, n, seed, case, *arms = job
    edges, weak, cut, loss = environment(root, n, seed, case)
    selected, val = select(root, n, seed)
    # Optional pre-outage estimate of wall loss, with independent 6 dB error.
    # Neither the evaluation outage nor any receipt is used by selection.
    inferred = int(
        np.argmax(np.array(loss) + np.random.default_rng(seed + 92021).normal(0, 6, n))
    )
    target, _ = (
        select(root, n, seed, inferred)
        if any("targeted" in a for a in arms)
        else (-1, None)
    )
    random_roof = random.Random(seed + 38501).randrange(20)
    x, y, _ = locations(root, seed, n + 20)
    out = []
    for arm in arms or ARMS:
        cand = (
            target
            if arm in ("targeted_roof", "stock_targeted")
            else selected
            if arm in ("planned_roof", "stock_planned")
            else random_roof
            if arm == "random_roof"
            else None
        )
        extra = (x[n + cand], y[n + cand]) if cand is not None else None
        count = 2 * n + int(extra is not None)
        with (
            tempfile.TemporaryFile(mode="w+") as tracefile,
            tempfile.NamedTemporaryFile("w") as f,
        ):
            trace(
                root, n, seed, 5 * n + 30, 4 if case == "joint" else 1, tracefile, extra
            )
            tracefile.seek(0)
            for line in tracefile:
                t, i, p, cad = line.split()
                i, p = int(i), float(p)
                if i < n:
                    p *= 10 ** (-loss[i] / 10)
                    if p < 1e-12:
                        cad = "0"
                f.write(f"{t} {i} {p:.10g} {cad}\n")
            f.flush()
            opts = {
                "MCRS_SIM": f"{count} {count} {5 * n} {5 * n} 0 30 0 {seed + 200000} {n} 100 500 0 1 0 0 48 0 0",
                "MCRS_RELAYS": " ".join(map(str, range(n, count))),
                "MCRS_RF": "-115 6 1 4 3 0 5",
                "MCRS_CHANNEL": "3 3 0 1",
                "MCRS_EXTERNAL": f.name,
                "MCRS_LENGTHS": "32",
                "MCRS_SCAN": "21",
                "MCRS_RETRY": "echo" if arm in ("stock_echo", "best_two") else "path3",
            }
            if arm == "best_two":
                opts["WHY_TWO"] = "1"
            data = (
                edges + extra_links(root, n, seed, cand, loss, cut)
                if cand is not None
                else edges
            )
            raw = trial(
                (
                    exe,
                    n,
                    "berkeley",
                    seed + 200000,
                    "random",
                    "cpp" if arm.startswith("stock") else "off",
                ),
                data,
                opts,
                capture=True,
            )
        d = decode(raw, n)
        indoor, roof = masks(d["seen"])
        out.append(
            [
                n,
                seed,
                case,
                arm,
                weak,
                cut,
                *score(indoor, roof, set()),
                d["ms"],
                d["retries"],
                d["errors"],
                d["drops"],
                sum(weak in a for a in indoor),
                len(indoor[weak]),
                cand if cand is not None else -1,
                *val,
                *([inferred] if any("targeted" in a for a in arms) else []),
            ]
        )
    return out


if __name__ == "__main__":
    exe, root, start, count = sys.argv[1:5]
    w = csv.writer(sys.stdout)
    w.writerow(
        [
            "n",
            "seed",
            "case",
            "arm",
            "weak",
            "cut",
            "full",
            "worst",
            "hits",
            "none",
            "ms",
            "retries",
            "errors",
            "drops",
            "weak_received",
            "weak_sent",
            "candidate",
            "plan_mean",
            "plan_min",
            *(["inferred"] if any("targeted" in a for a in sys.argv[5:]) else []),
        ]
    )
    cases = ("shielded", "joint") if "--survey" in sys.argv[5:] else CASES
    arms = [a for a in sys.argv[5:] if a != "--survey"]
    jobs = [
        (exe, Path(root), n, s, c, *arms)
        for n, s, c in product(SIZES, range(int(start), int(start) + int(count)), cases)
    ]
    with ThreadPoolExecutor(4) as pool:
        for rows in pool.map(run, jobs):
            w.writerows(rows)
            sys.stdout.flush()
