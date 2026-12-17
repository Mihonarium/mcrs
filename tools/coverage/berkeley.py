"""Housing-weighted Berkeley trials. See BERKELEY.md for model limits."""

import csv
import math
import random
import struct
import sys
import zipfile
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
from itertools import product
from pathlib import Path

import numpy as np
from PIL import Image

from houses import trial


@lru_cache
def load(root):
    with zipfile.ZipFile(root / "places.zip") as f:
        ids = {
            r[:15]
            for r in f.read("BlockAssign_ST06_CA_INCPLACE_CDP.txt").splitlines()
            if r.endswith(b"|06000")
        }
    with zipfile.ZipFile(root / "blocks.zip") as f:
        b = f.read("tl_2024_06_tabblock20.dbf")
    count, header, size = struct.unpack_from("<IHH", b, 4)
    assert size == 152
    sites = []
    for i in range(header, header + size * count, size):
        row = b[i : i + size]
        if row[16:31] in ids and int(row[-24:-12]) > 0:
            sites.append((float(row[-47:-36]), float(row[-36:-24]), int(row[-24:-12])))
    tiles = np.vstack(
        [
            np.hstack(
                [
                    np.asarray(
                        Image.open(root / f"{x}-{y}.png").convert("RGB"), dtype=float
                    )
                    for x in range(1312, 1315)
                ]
            )
            for y in range(3162, 3165)
        ]
    )
    dem = tiles @ np.array([256.0, 1.0, 1 / 256]) - 32768
    return np.array(sites), dem


def locations(root, seed, n):
    sites, dem = load(root)
    rng = random.Random(seed + 9001)
    idx = []
    while len(idx) < n:
        i = rng.choices(range(len(sites)), weights=sites[:, 2])[0]
        if i not in idx:
            idx.append(i)
    lat, lon, _ = sites[idx].T
    x = ((lon + 180) / 360 * 8192 - 1312) * 256
    y = ((1 - np.arcsinh(np.tan(np.radians(lat))) / np.pi) * 4096 - 3162) * 256
    assert min(x.min(), y.min()) >= 0 and max(x.max(), y.max()) < 768
    return x, y, dem


@lru_cache(maxsize=64)
def terrain(root, n, seed, planning=False):
    x, y, dem = locations(root, seed, n)
    z = dem[y.astype(int), x.astype(int)]
    a, b = np.triu_indices(2 * n, 1)
    i, j = a % n, b % n
    d = np.maximum(25, np.hypot(x[i] - x[j], y[i] - y[j]) * 15.08)
    t = np.arange(1, 129) / 129

    def path(c):
        return c[i, None] * (1 - t) + c[j, None] * t

    h = dem[path(y).astype(int), path(x).astype(int)] - path(z)
    h -= (
        np.where(a[:, None] < n, 1.5, 8) * (1 - t)
        + np.where(b[:, None] < n, 1.5, 8) * t
    )
    # Single dominant obstruction, excluding terrain within 30 m of endpoints.
    v = np.max(
        np.where(
            d[:, None] * np.minimum(t, 1 - t) > 30,
            h * np.sqrt(2 / (0.329 * d[:, None] * t * (1 - t))),
            -1,
        ),
        axis=1,
    )
    loss = np.where(v > -0.78, 6.9 + 20 * np.arcsinh(v - 0.1) / np.log(10), 0)
    r = np.random.default_rng(seed)
    site = r.normal(0, 3, n)
    pair = r.normal(0, math.sqrt(18), (n, n))
    mean = (
        -122.5
        - 32 * np.log10(d / 1000)
        - loss
        + site[i]
        + site[j]
        + pair[np.minimum(i, j), np.maximum(i, j)]
        - 10 * ((a < n).astype(int) + (b < n))
    )
    bias = r.normal(0, 2, len(a))
    if planning:
        mean = (
            -122.5
            - 32 * np.log10(d / 1000)
            - loss
            - 10 * ((a < n).astype(int) + (b < n))
        )
    return a, b, mean, bias


@lru_cache(maxsize=128)
def links(root, n, seed, reach):
    a, b, m, bias = terrain(root, n, seed)
    m = m + 32 * math.log10(reach)
    f, g = [np.maximum(-159, np.rint(m + s * bias).astype(int)) for s in (1, -1)]
    return [
        (int(i), int(j), int(x), int(y))
        for i, j, x, y in zip(a, b, f, g, strict=True)
        if max(x, y) >= -136
    ]


def select(n, edges, k):
    # Greedy k-cover of both directions at the clients. Preserve connector roofs.
    adj = [set() for _ in range(2 * n)]
    for a, b, x, y in edges:
        if min(x, y) >= -114:
            adj[a].add(b)
            adj[b].add(a)
    roofs = set(range(n, 2 * n))
    remaining = roofs.copy()
    need = [min(k, len(adj[i] & roofs)) for i in range(n)]
    while any(need):
        r = max(
            sorted(remaining),
            key=lambda r: (
                sum(need[i] > 0 for i in adj[r] if i < n),
                len(adj[r] & roofs),
            ),
        )
        remaining.remove(r)
        for i in adj[r]:
            if i < n:
                need[i] = max(0, need[i] - 1)
    chosen = roofs - remaining
    for r in sorted(remaining, key=lambda r: -len(adj[r] & roofs)):
        # Keep a bridge if its neighbors cannot reach one another in the chosen set.
        group = adj[r] & chosen
        if not group:
            continue
        reached = {min(group)}
        while True:
            more = reached.union(*(adj[i] & chosen for i in reached))
            if more == reached:
                break
            reached = more
        if not group <= reached:
            chosen.add(r)
    return sorted(chosen or roofs)


def augment(root, n, seed, reach, rows, policy):
    # Keep every original edge unchanged. The extra candidates never originate
    # traffic. Estimate their utility from terrain and distance, before fading.
    size = n + 20
    a, b, estimate, _ = terrain(root, size, seed, True)
    # Rebuild a planning estimate independently of the random link scatter.

    score = estimate + 32 * math.log10(reach)
    first = size + n
    quality = np.full((n, 20), -170.0)
    existing = np.full((n, n), -170.0)
    for u, v, p in zip(a, b, score, strict=True):
        if size <= u < first:
            if v >= first:
                quality[u - size, v - first] = p
            else:
                existing[u - size, v - size] = existing[v - size, u - size] = p
    chosen = []
    best = existing.max(axis=1)
    for k in range(2):
        if policy == "random2":
            j = k
        else:
            gain = np.maximum(
                0, np.minimum(quality, -109) - np.minimum(best[:, None], -109)
            )
            # Break ties in favor of more supporting paths.
            value = gain.sum(axis=0) + 0.1 * np.clip(quality + 118, 0, 12).sum(axis=0)
            value[chosen] = -1
            j = int(value.argmax())
        chosen.append(j)
        best = np.maximum(best, quality[:, j])
    remap = {
        **{i: i for i in range(n)},
        **{size + i: n + i for i in range(n)},
        **{first + j: 2 * n + k for k, j in enumerate(chosen)},
    }
    result = list(rows)
    for u, v, p, q in links(root, size, seed, reach):
        if v >= first and u in remap and v in remap:
            result.append((remap[u], remap[v], p, q))
    return result


def run(job):
    exe, root, n, seed, reach, pace, mode = job
    rows = links(root, n, seed, reach)
    relays = list(range(n, 2 * n))
    opts = {}
    if mode in ("random2", "plan2"):
        rows = augment(root, n, seed, reach, rows, mode)
        relays.extend([2 * n, 2 * n + 1])
        opts.update(
            MCRS_RELAYS=" ".join(map(str, relays)),
            MCRS_SIM=f"{2 * n + 2} {2 * n + 2} {5 * n} {5 * n} 20 30 0 {seed} {n} 100 500 0 1 0 0 48 0 0",
        )
    if mode.startswith("cover"):
        relays = select(n, rows, int(mode[-1]))
        opts["MCRS_RELAYS"] = " ".join(map(str, relays))
    if mode.startswith(("short", "mini")):
        opts["MCRS_LENGTHS"] = "32"
    if mode.startswith("mini"):
        opts["MCRS_LENGTHS"] = "16"
    data = "".join(f"{a} {b} {x} {y}\n" for a, b, x, y in rows)
    row = trial(
        (
            exe,
            n,
            "berkeley",
            seed,
            pace,
            "off"
            if mode.startswith(
                ("cover", "short", "mini", "roof", "dual", "random2", "plan2")
            )
            else mode,
        ),
        data,
        opts,
        roof_origin="roof" in mode,
        diversity="dual" in mode,
    )
    row[1] = reach
    row[4] = mode
    return row + [len(relays)]


if __name__ == "__main__":
    exe, root, stage = sys.argv[1:]
    root = Path(root)
    load(root)
    modes = ["cpp", "off", "wide", "cover2", "cover3", "short"]
    seeds = range(610, 614)
    if stage == "refine":
        modes = [
            "mini",
            "shortroof",
            "shortdual",
            "shortroofdual",
            "roof",
            "dual",
            "roofdual",
        ]
    elif stage == "validate":
        modes = ["cpp", "off", "short", "roof", "roofdual", "shortroofdual"]
        seeds = range(710, 720)
    elif stage == "compact":
        modes = ["mini", "shortdual", "minidual", "miniroofdual"]
        seeds = range(710, 720)
    elif stage == "spacing":
        modes = ["cpp", "off", "mini"]
        seeds = range(710, 720)
    elif stage == "siting":
        modes = ["plan2", "random2"]
        seeds = range(710, 720)
    elif stage != "screen":
        raise ValueError(stage)
    w = csv.writer(sys.stdout)
    w.writerow(
        [
            "n",
            "reach",
            "seed",
            "pace",
            "mode",
            "hits",
            "all",
            "all30",
            "none",
            "worst",
            "tx",
            "ms",
            "relays",
        ]
    )
    with ThreadPoolExecutor(6) as pool:
        for row in pool.map(
            run,
            product(
                [exe],
                [root],
                (8, 16, 24, 32, 40),
                seeds,
                (1.3, 2.5),
                ("quiet",) if stage == "spacing" else ("access", "random"),
                modes,
            ),
        ):
            w.writerow(row)
            sys.stdout.flush()
