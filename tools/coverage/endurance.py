"""Paired logical delivery experiment and independent Rust power scenarios."""

import heapq
import json
import os
import random
import subprocess
import sys
from collections import Counter

from roof import seal
from tdma import Codec, Node, phase

H = 3600000


def run(n, bridge, seed, hours=72, latency=35, links=None):
    rng = random.Random(seed)
    codec = Codec(bytes(32), bytes(16))
    ids = list(range(n))
    base = [rng.randrange(H, 100 * H) for _ in ids]
    ppm = [rng.randint(-40, 40) for _ in ids]

    def clock(i, t):
        return base[i] + t + t * ppm[i] // 1000000

    states = [{"id": 1 + i * 33, "seq": 0, "high": {}} for i in ids]

    if links is not None:
        # Stable random site identities. Distinct IDs may select the same turn.
        for state, ident in zip(
            states, random.Random(seed + 300).sample(range(1, 2**32), n), strict=True
        ):
            state["id"] = ident
        nearby = [
            (adj.union(*(links[k] for k in adj)) - {i}) for i, adj in enumerate(links)
        ]

    def boot(i, t):
        rand = random.Random(seed * 100000 + t + i)
        return Node(codec, states[i], clock(i, t), rand, rand.getrandbits)

    nodes = [boot(i, 0) for i in ids]
    cut = hours * H // 3 if links is None else hours * H + 1
    heal = cut * 2
    stop = heal + cut // 3
    start = stop + cut // 3

    def online(i, t):
        return i != 0 or not stop <= t < start

    def link(i, j, t):
        if links is not None:
            return j in links[i]
        return (
            i != j
            and online(i, t)
            and online(j, t)
            and (
                (i < n // 2) == (j < n // 2)
                or (
                    not cut <= t < heal
                    and (not bridge or {i, j} == {n // 2 - 1, n // 2})
                )
            )
        )

    events = []
    busy = [0] * n
    pending = [None] * n
    traffic = random.Random(seed)
    metrics = Counter()
    periods = [Counter() for _ in range(5)]
    data = {}

    def schedule(t, i, frame=None):
        heapq.heappush(events, (t, i, frame or b""))

    for i in ids:
        schedule(rng.randrange(2000), i)
    for t in range(0, hours * H, 30000):
        schedule(t, n)
    for t in range(60000, hours * H, 300000):
        schedule(t, n + 1)
    while events:
        t, i, frame = heapq.heappop(events)
        if t >= hours * H:
            break
        if i == n:
            if t == start:
                base[0] += 52123
                nodes[0] = boot(0, t)
            p = periods[sum(t >= k for k in (cut, heal, stop, start))]
            active = [j for j in ids if online(j, t)]
            if links is not None:
                p = periods[int(t >= H // 2)]
                p["checks"] += 1
                all_ok = True
            for j in active:
                a = nodes[j]
                root = min(
                    k
                    for k in active
                    if not cut <= t < heal or (k < n // 2) == (j < n // 2)
                )
                if links is not None:
                    root = min(ids, key=lambda k: nodes[k].id)
                ok = a.wait(clock(j, t)) is not None
                correct = (
                    a.root == nodes[root].id
                    and abs(
                        phase(
                            clock(j, t) + a.offset - clock(root, t) - nodes[root].offset
                        )
                    )
                    <= 100
                )
                conflict = any(
                    nodes[k].slot == a.slot and link(k, j, t) for k in active
                )
                if links is not None:
                    conflict = any(nodes[k].slot == a.slot for k in nearby[j])
                    all_ok = all_ok and ok and correct and not conflict
                    p["no_slot"] += a.slot == 255
                p["samples"] += 1
                p["scheduled"] += ok
                p["wrong"] += ok and not correct
                p["conflict"] += ok and conflict
                p["usable"] += ok and correct and not conflict
            if links is not None:
                p["everyone"] += all_ok
            continue
        if i == n + 1:
            # Conditional on an ordinary flood reaching the component.
            src = traffic.choice([j for j in ids if online(j, t)])
            d = seal(codec.text, "A", str(t), t // 1000)[2:]
            eligible = {
                j
                for j in ids
                if online(j, t)
                and (not cut <= t < heal or (src < n // 2) == (j < n // 2))
            }
            missed = {j for j in sorted(eligible - {src}) if traffic.random() < 0.15}
            metrics["recipients"] += len(eligible) - 1
            metrics["misses"] += len(missed)
            metrics["incomplete"] += bool(missed)
            metrics["messages"] += 1
            data[d] = missed
            for j in eligible - missed:
                nodes[j].remember(d, clock(j, t), j == src)
            continue
        a = nodes[i]
        now = clock(i, t)
        if not frame:
            schedule(t + 2000, i)
        if not online(i, t):
            continue
        if frame:
            if pending[i] != (t, frame):
                continue
            pending[i] = None
            fixed = a.receive(frame, now)
            if fixed and i in data[fixed]:
                metrics["fixed"] += 1
                data[fixed].remove(i)
        if busy[i] > t:
            continue
        if (
            not frame
            and t % 30000 >= 2000
            and now < min(a.next_hello, a.next_sync if a.parent else 10**15)
            and not a.responses
            and not a.wanted
        ):
            continue
        out = a.tick(now)
        if not out:
            continue
        metrics["frames"] += 1
        metrics["repair_tx"] += out[0] == 22
        busy[i] = t + 260
        pending[i] = None
        for j in ids:
            if not link(i, j, t):
                continue
            clash = busy[j] > t
            busy[j] = t + 260
            pending[j] = None
            if clash or rng.random() < 0.1:
                continue
            end = t + 260 + rng.randint(5, latency)
            pending[j] = (end, out)
            schedule(end, j, out)
    metrics["still_incomplete"] = sum(bool(x) for x in data.values())
    return {
        "nodes": n,
        "bridge": bridge,
        "seed": seed,
        "hours": hours,
        "latency": latency,
        "counts": metrics,
        "periods": periods,
    }


def power(exe):
    for name, initial, solar, partition, reset in [
        ("full", 100, 0, 0, 0),
        ("cut", 100, 0, 1, 0),
        ("reset", 100, 0, 0, 21600),
        ("dark", 1, 0, 0, 0),
        ("solar", 1, 1800, 0, 0),
    ]:
        env = dict(
            os.environ,
            MCRS_RF="-115 6 1 4 3 0 5",
            MCRS_CHANNEL="3 3 0 1",
            MCRS_SIM=f"6 1 259200 1800 20 40 {reset} 111 1 {initial} {solar} 0 5 {partition} 0 48 0 0",
            MCRS_POLICY="wide",
        )
        result = subprocess.check_output(
            [
                exe,
                "repeater::sim::scenarios::report",
                "--ignored",
                "--exact",
                "--nocapture",
            ],
            env=env,
            text=True,
        )
        print(
            json.dumps(
                {
                    "power": name,
                    "report": json.loads(
                        result.split("MCRS_REPORT ")[1].splitlines()[0]
                    ),
                }
            ),
            flush=True,
        )


def trial(args):
    return run(*args)


if __name__ == "__main__":
    stress = sys.argv[1:] == ["--stress"]
    if len(sys.argv) > 1 and not stress:
        power(sys.argv[1])
    from multiprocessing import Pool

    with Pool(4) as pool:
        for result in pool.imap(
            trial,
            [(8, True, s, 6, l) for s in (17, 83, 111) for l in (35, 200, 500)]
            if stress
            else [
                (n, b, s)
                for s in (17, 83, 111)
                for n, b in [(8, False), (8, True), (16, False)]
            ],
        ):
            print(json.dumps(result), flush=True)
