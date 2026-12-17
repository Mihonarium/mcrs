"""Exercise the distributed coordinator independently from flood propagation."""

import json
from itertools import product
from multiprocessing import Pool

from endurance import run
from houses import GRAPHS, SEEDS, SIZES, edges


def network(g, n, seed):
    links = [set() for _ in range(n)]
    for line in edges(g, n, seed).splitlines():
        a, b, x, y = map(int, line.split())
        if a >= n and b >= n and min(x, y) >= -122:
            links[a - n].add(b - n)
            links[b - n].add(a - n)
    return links


def trial(job):
    n, g, seed = job
    links = network(g, n, seed)
    reached = {0}
    for _ in range(n):
        reached = reached.union(*(links[i] for i in reached))
    d = run(n, False, seed, hours=1, links=links)
    return {
        "graph": g,
        "n": n,
        "seed": seed,
        "connected": len(reached) == n,
        "warmup": d["periods"][0],
        "steady": d["periods"][1],
        "counts": d["counts"],
    }


if __name__ == "__main__":
    with Pool(6) as pool:
        for r in pool.imap_unordered(trial, product(SIZES, GRAPHS, SEEDS)):
            print(json.dumps(r), flush=True)
