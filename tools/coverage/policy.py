"""Batch profile advice for a private group. No radio writes."""

from joint_summary import arrivals, score


def advise(base, slow):
    if any(base[k] != slow[k] for k in ("n", "case", "seed")):
        raise ValueError("mismatched calibration")
    n = base["n"]
    # Use only local RX logs from the earlier training window. Missing links
    # confer no credit. A high margin permits a modest power reduction.
    margin = [{} for _ in range(n)]
    for src, dest, weakest, count in base["links"]:
        if count >= 2:
            margin[src][dest] = weakest - base["threshold"]
    active = set(range(n))

    def coverage(i):
        return {j for j, v in margin[i].items() if v >= 5}

    # Retain two directed paths from each sender to each home when present.
    # Check the observed forwarding graph again after every removal.
    def reachable(relays, failed):
        pairs = set()
        for s in range(n):
            if s == failed:
                continue
            seen = {s}
            frontier = {s}
            for _ in range(16):
                new = set()
                for via in frontier:
                    new.update(coverage(via))
                new -= seen | {failed}
                if not new:
                    break
                seen.update(new)
                frontier = new & relays
            pairs.update((s, j) for j in seen if j != s)
        return pairs

    expected = reachable(active, None)
    if len(expected) == n * (n - 1):
        targets = {j: reachable(active, j) for j in active}
        for site in sorted(active, key=lambda i: (len(coverage(i)), i)):
            test = active - {site}
            if len(test) < 2 or reachable(test, None) != expected:
                continue
            if all(targets[j] <= reachable(test, j) for j in range(n)):
                active = test
    power = [22] * n
    # Protect the best three incoming paths per receiver and all scarce
    # inbound paths. Ignore weak redundant edges for the TX reduction test.
    protected = [[] for _ in range(n)]
    for j in range(n):
        incoming = sorted(
            ((m[j], i) for i, m in enumerate(margin) if j in m), reverse=True
        )
        for v, i in incoming[:3]:
            protected[i].append(v)
    for i, m in enumerate(margin):
        if len(m) < max(3, n // 2):
            continue
        worst = min(protected[i], default=10)
        power[i] = 22 if worst < 10 else 18 if worst < 15 else 14
    a, b = [score(n, arrivals(row), 30000) for row in (base, slow)]
    sf = 8 if b[1] - a[1] >= 0.05 and b[2] >= a[2] and b[0] >= a[0] - 0.02 else 7
    return {"active": sorted(active), "power": power, "sf": sf}
