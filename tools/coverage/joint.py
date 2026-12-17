"""Closed-loop host and repeater simulation. No serial or RF device access."""

import json
import os
import random
import subprocess
import sys
import tempfile
from collections import Counter
from itertools import product
from multiprocessing import Pool
from pathlib import Path

from berkeley import load
from link_budget import CASES, network
from policy import advise
from recovery import Recovery
from roof import seal
from tdma import Codec

TICK = 250


def run(job):
    exe, root, n, seed, case, mode, *feedback = job
    advice = feedback[0] if feedback else {}
    link_log = {}
    echoes = set()
    sf = 8 if mode == "sf8" else 7
    side = mode in ("secondary", "band_b")
    rand = random.Random(seed + (90000 if feedback else 0))
    codec = Codec(bytes(32), bytes(16))
    nodes = [
        Recovery(
            codec,
            {"id": i + 1, "seq": 0, "high": {}},
            0,
            random.Random(5000 * seed + i),
            parity=mode in ("fec", "sparse"),
            paths=mode != "first",
        )
        for i in range(n)
    ]
    # All houses send an ordinary encrypted group check-in once. Same offered
    # traffic for both bands. Independent receiver fades on the second band.
    slots = {}
    originals = {}
    retry_at = {}
    jitter = random.Random(seed + 2200)
    for i in range(n):
        t = rand.randrange(20 * n) * TICK + 1000
        if mode in ("band_a", "band_b") and (i % 2) != int(side):
            continue
        data = seal(
            codec.text,
            f"H{i + 1}",
            "OK" if mode != "long" else "Everyone here is safe",
            1700000000 + t // 1000,
        )
        originals[data[2:]] = (i, t)
        slots.setdefault(t, []).append((n + i, data))
        if mode == "retry":
            at = t + TICK * jitter.randint(32, 64)
            copy = seal(codec.text, f"H{i + 1}", "OK", 1700000000 + at // 1000)
            originals[copy[2:]] = (i, t)
            retry_at.setdefault(at, []).append((i, copy))
    airseed = seed + (100000 if side else 0) + (70000 if feedback else 0)
    duration = 5 * n + 95
    env = {
        k: v
        for k, v in os.environ.items()
        if not k.startswith("MCRS_") and k not in ("STOCK", "MIX")
    }
    env.update(
        MCRS_INTERACTIVE="1",
        MCRS_TEST_SF=str(sf),
        MCRS_RELAYS=" ".join(map(str, range(n, 2 * n))),
        MCRS_POLICY="off",
        MCRS_RF=f"{CASES[case][1]} 6 1 4 3 0 5",
        MCRS_CHANNEL="3 3 20 1",
        MCRS_SIM_HOPS="16",
        MCRS_RX_GUARD="1",
        MCRS_SCAN="5",
        MCRS_SIM=f"{2 * n} {2 * n} {duration} {duration} 20 30 0 {airseed} {n} 100 500 0 1 0 0 48 0 0",
    )
    if mode == "routes":
        env["MCRS_RELAYS"] = " ".join(str(n + i) for i in advice["active"])
    heard = [{} for _ in range(n)]
    indoor = [{} for _ in range(n)]
    stats = Counter()

    def record(i, data, now, table):
        if data not in originals:
            raise ValueError("unknown recovered packet")
        src, t = originals[data]
        if src != i:
            table[i].setdefault(src, now - t)

    with tempfile.NamedTemporaryFile(mode="w") as edges:
        edges.write(network(root, n, seed, case))
        edges.flush()
        env["MCRS_EDGES"] = edges.name
        with subprocess.Popen(
            [
                exe,
                "repeater::sim::scenarios::report",
                "--exact",
                "--ignored",
                "--nocapture",
            ],
            env=env,
            text=True,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        ) as sim:
            for now in range(0, duration * 1000, TICK):
                items = []
                if now == 0 and mode == "power":
                    items.extend(
                        f"{n + i}=p{v - 22}" for i, v in enumerate(advice["power"])
                    )
                for i, copy in retry_at.get(now, []):
                    if i not in echoes:
                        items.append(f"{n + i}={copy.hex()}")
                        stats["retries"] += 1
                for j, frame in slots.get(now, []):
                    nodes[j - n].remember(frame[2:], now, True)
                    nodes[j - n].last_data = now
                    items.append(f"{j}={frame.hex()}")
                if mode in ("repair", "first", "fec", "idle", "sparse"):
                    for i, node in enumerate(nodes):
                        if (
                            mode == "idle"
                            and now - getattr(node, "last_data", 0) < 9000
                        ):
                            continue
                        if mode == "sparse" and node.id % 8 != 1:
                            # Receive parity and answer requests. Only designated
                            # sites send summaries or parity.
                            node.next_offer = now + 60000
                        out = node.tick(now)
                        if out:
                            items.append(f"{n + i}={out.hex()}")
                print(now + TICK, *items, file=sim.stdin, flush=True)
                for line in sim.stdout:
                    fields = line.split()
                    if not fields:
                        continue
                    if fields[0] == "STEP":
                        assert int(fields[1]) == now + TICK
                        stats["errors"] = int(fields[3])
                        break
                    if fields[0] == "TX":
                        t, j, span, delta = map(int, fields[1:])
                        stats["ms"] += span
                        stats["tx"] += 1
                        stats["rf_mj"] += span * 10 ** ((22 + delta) / 10) / 1000
                    if fields[0] != "RX":
                        continue
                    _, t, j, rssi, _snr, via, raw = fields
                    t, j = int(t), int(j)
                    frame = bytes.fromhex(raw)
                    if j < n:
                        if frame[0] == 21:
                            record(j, frame[2:], t, indoor)
                        continue
                    i = j - n
                    node = nodes[i]
                    if frame[0] == 21:
                        data = frame[2:]
                        source = int(via) - n
                        if source >= 0:
                            record_link = link_log.setdefault((source, i), [0, 0])
                            record_link[0] = min(record_link[0], int(rssi))
                            record_link[1] += 1
                        if originals[data][0] == i:
                            echoes.add(i)
                        node.last_data = t
                        if not node.remember(data, t):
                            continue
                    else:
                        data = node.receive(frame, t)
                    if data:
                        record(i, data, t, heard)
                        for extra in node.recover_pending(t):
                            record(i, extra, t, heard)
                else:
                    raise RuntimeError("no simulation step")
            if sim.wait(timeout=10):
                raise RuntimeError("simulator failed")
    for node in nodes:
        stats.update(node.stats)
    return {
        "n": n,
        "seed": seed,
        "case": case,
        "mode": mode,
        "stats": stats,
        "heard": heard,
        "indoor": indoor,
        "threshold": CASES[case][1] - 7.5,
        "links": [[s, d, *x] for (s, d), x in link_log.items()]
        if mode in ("base", "sf8") and not feedback
        else [],
        "echoes": len(echoes),
    }


def evaluate(job):
    base = run((*job, "base"))
    slow = run((*job, "sf8"))
    advice = advise(base, slow)
    results = [
        run((*job, m, advice))
        for m in ("base", "power", "routes", "sf8", "band_a", "band_b", "idle")
    ]
    chosen = dict(
        results[3 if advice["sf"] == 8 else 0], mode="adapt_sf", advice=advice
    )
    return results + [chosen]


if __name__ == "__main__":
    exe, root, *options = sys.argv[1:]
    root = Path(root)
    load(root)
    with Pool(5) as pool:
        if options == ["--adaptive"]:
            for batch in pool.imap_unordered(
                evaluate,
                product(
                    [exe],
                    [root],
                    [8, 24, 40],
                    range(1110, 1114),
                    ["high_tx", "high_loud"],
                ),
            ):
                for row in batch:
                    print(json.dumps(row), flush=True)
            sys.exit()
        if options == ["--holdout"]:
            for row in pool.imap_unordered(
                run,
                product(
                    [exe],
                    [root],
                    [40],
                    range(1300, 1312),
                    ["high_tx", "high_loud"],
                    [
                        "base",
                        "repair",
                        "fec",
                        "sparse",
                        "retry",
                        "band_a",
                        "band_b",
                        "secondary",
                    ],
                ),
            ):
                print(json.dumps(row), flush=True)
            sys.exit()
        if options:
            raise ValueError(options)
        for row in pool.imap_unordered(
            run,
            product(
                [exe],
                [root],
                [8, 24, 40],
                range(1110, 1114),
                ["high_tx", "high_loud"],
                ["long", "base", "repair", "first", "fec", "secondary", "sf8"],
            ),
        ):
            print(json.dumps(row), flush=True)
