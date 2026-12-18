"""Matched host-only interference sensitivity study. Powers and rates are scenarios."""

import csv
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from berkeley import locations
from display_site import masks, score
from fallback import decode
from houses import trial
from link_budget import network


def trace(root, n, seed, seconds, scale, f, extra=None):
    rng = np.random.default_rng(seed + 902100)
    x, y, _ = locations(root, seed, n)
    u, v, _ = locations(root, seed + 501000, 6)
    extra_rng = np.random.default_rng(seed + 780901)
    count = 2 * n + int(extra is not None)
    end = int(seconds * 1000)
    records = []
    sources = []
    for j in range(6):
        km = np.maximum(0.05, 0.01508 * np.hypot(x - u[j], y - v[j]))
        p = (
            [22, 20, 17, 14, 20, 17][j]
            - 132.41
            - 32 * np.log10(km)
            + rng.normal(0, 6, n)
        )
        power = np.concatenate([p - 10, p + 1])
        if extra is not None:
            # Independent scatter for the added roof; preserve the original
            # sites and common source timing exactly.
            distance = max(0.05, 0.01508 * np.hypot(extra[0] - u[j], extra[1] - v[j]))
            ext = (
                [22, 20, 17, 14, 20, 17][j]
                - 132.41
                - 32 * np.log10(distance)
                + extra_rng.normal(0, 6)
                + 1
            )
            power = np.append(power, ext)
        cad = (power >= -120) & (j < 3)
        mw = np.where(power >= -140, 10 ** (power / 10), 0)
        t = 0
        while True:
            t += max(1, int(rng.exponential(20000 / scale)))
            if t >= end:
                break
            start = t
            for _ in range(1 if j < 3 else int(min(20, rng.geometric(0.24)))):
                if start >= end:
                    break
                length = int(rng.integers(50, 401) if j < 3 else rng.integers(3, 41))
                records.extend([(start, j, 1), (min(end, start + length), j, -1)])
                start += length + int(rng.integers(2, 80))

        sources.append((mw, cad))
    active = np.zeros(6, int)
    prev = np.zeros(count)
    busy = np.zeros(count, bool)
    last = 0
    duty = np.zeros(count)
    from itertools import groupby

    for t, group in groupby(sorted(records), lambda x: x[0]):
        duty += (t - last) * (prev >= 1e-12)
        last = t
        for _, j, delta in group:
            active[j] += delta
        power = active @ np.array([s[0] for s in sources])
        flag = (active @ np.array([s[1] for s in sources])) > 0
        for i in np.flatnonzero((power != prev) | (flag != busy)):
            f.write(f"{t} {i} {power[i]:.10g} {int(flag[i])}\n")
        prev, busy = power, flag
    assert not active.any()
    return np.mean(duty[:n]) / end, np.mean(duty[n : 2 * n]) / end


def run(job):
    exe, root, n, seed, pace, mode = job
    sec = n * (30 if pace == "quiet" else 5)
    loss = 20 if mode == "legacy" else 0
    bg = 20 if mode in ["legacy", "zero"] else 0
    scan = 5 if mode in ["legacy", "zero", "clean", "local5"] else 21
    case = {"walls": "high_indoor", "lower": "default", "noise": "high_loud"}.get(
        mode, "high_tx"
    )
    opts = {
        "MCRS_SIM": f"{2 * n} {2 * n} {sec} {sec} {loss} 30 0 {seed + 200000} {n} 100 500 0 1 0 0 48 0 0",
        "MCRS_RF": f"{'-109' if mode == 'noise' else '-115'} 6 1 4 3 0 5",
        "MCRS_RETRY": "echo",
        "MCRS_LENGTHS": "32",
        "MCRS_CHANNEL": f"3 3 {bg} 1",
        "MCRS_SCAN": str(scan),
    }
    if mode == "sense8":
        opts["MCRS_CHANNEL"] = "8 3 0 1"
    if mode == "hold3":
        opts["MCRS_RF"] = "-115 6 3 4 3 0 5"
    if mode == "hold0":
        opts["MCRS_RF"] = "-115 6 0 4 3 0 5"
    if mode == "acq3":
        opts["MCRS_RF"] = "-115 3 1 4 3 0 5"
    if mode == "static":
        opts["MCRS_CHANNEL"] = "3 0 0 1"
        opts["MCRS_RF"] = "-115 6 1 4 0 0 5"
    edges = network(root, n, seed, case)
    if mode == "slope":
        from berkeley import terrain

        x, y, _ = locations(root, seed, n)
        a, b, m, bias = terrain(root, n, seed)
        i, j = a % n, b % n
        km = np.maximum(0.025, 0.01508 * np.hypot(x[i] - x[j], y[i] - y[j]))
        mean = (
            m
            + 122.5
            - 132.41
            + 16.2 * np.log10(km)
            + np.where(a < n, 0, 1)
            + np.where(b < n, 0, 1)
        )
        f = np.maximum(-159, np.rint(mean + np.where(a < n, 14, 22) + bias)).astype(int)
        g = np.maximum(-159, np.rint(mean + np.where(b < n, 14, 22) - bias)).astype(int)
        edges = "".join(
            f"{i} {j} {u} {v}\n"
            for i, j, u, v in zip(a, b, f, g, strict=True)
            if max(u, v) >= -140
        )
    with tempfile.NamedTemporaryFile("w") as f:
        duty = [0, 0]
        if mode not in ["legacy", "zero", "clean", "scan"]:
            duty = trace(root, n, seed, sec + 30, 4 if mode == "heavy" else 1, f)
            f.flush()
            opts["MCRS_EXTERNAL"] = f.name
        rows = []
        for arm in ["off", "cpp"]:
            raw = trial(
                (exe, n, "berkeley", seed + 200000, pace, arm),
                edges,
                opts,
                capture=True,
            )
            d = decode(raw, n)
            a, b = masks(d["seen"])
            yieldrow = [
                n,
                seed,
                pace,
                arm,
                mode,
                *score(a, b, set()),
                d["ms"],
                d["retries"],
                d["errors"],
                *duty,
            ]
            rows.append(yieldrow)
        return rows


if __name__ == "__main__":
    exe, root, path = sys.argv[1:4]
    root = Path(root)
    with open(path) as f:
        seeds = [
            int(r["seed"])
            for r in csv.DictReader(f)
            if r["n"] == "40" and r["pace"] == "quiet" and r["arm"] == "mcrs_retry"
        ]
    assert len(set(seeds)) == len(seeds) == 20
    jobs = [
        (exe, root, 40, s, "quiet", m)
        for s in seeds
        for m in [
            "legacy",
            "zero",
            "clean",
            "scan",
            "local5",
            "local",
            "heavy",
            "walls",
            "lower",
            "noise",
        ]
    ]
    jobs.extend(
        (exe, root, n, s, "random", m)
        for n in [8, 24, 40]
        for s in range(780100, 780120)
        for m in ["legacy", "scan", "local", "heavy"]
    )
    if sys.argv[4:] == ["sensitivity"]:
        jobs = [
            (exe, root, 40, s, pace, m)
            for pace, ss in [("quiet", seeds), ("random", range(780100, 780120))]
            for s in ss
            for m in ["sense8", "hold3", "hold0", "acq3", "static", "slope"]
        ]
    if sys.argv[4:] == ["fresh"]:
        jobs = [
            (exe, root, n, s, "random", m)
            for n in [8, 24, 40]
            for s in range(780100, 780120)
            for m in ["lower", "noise", "walls", "local5"]
        ]
    with ThreadPoolExecutor(6) as pool:
        w = csv.writer(sys.stdout)
        w.writerow(
            [
                "n",
                "seed",
                "pace",
                "arm",
                "mode",
                "full",
                "worst",
                "hits",
                "none",
                "ms",
                "retries",
                "errors",
                "indoor120",
                "roof120",
            ]
        )
        for rows in pool.map(run, jobs):
            w.writerows(rows)
            sys.stdout.flush()
