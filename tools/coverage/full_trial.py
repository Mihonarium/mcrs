import os, sys, random, tempfile, subprocess, csv
from pathlib import Path
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from itertools import product
from path_repair import environment
from interference import trace
from multipart import parts, join, seal
from selective import choose
from roof import channel, unseal
from link_budget import network

K = bytes(16)
TEXT = "Everyone is safe. We have drinking water for two days. Please check on our neighbors and meet at the park at noon."
assert len(TEXT) <= 117, len(TEXT)


def run(job):
    n, seed, case = job
    root = Path(sys.argv[2])
    edges, weak, cut, loss = environment(root, n, seed, case)
    rng = random.Random(seed + 215)
    start = [rng.randrange(n * 20) * 250 for i in range(n)]
    roofs = range(n, 2 * n)
    heard = {r: set() for r in range(2 * n)}
    for row in network(root, n, seed, "high_tx").splitlines():
        i, j, x, y = map(int, row.split())
        for a, b, v in [(i, j, x), (j, i, y)]:
            if v + rng.gauss(0, 3) >= -115:
                heard[a].add(b)
    standby = choose(heard, roofs)
    duration = n * 5 + 30
    result = []
    with tempfile.TemporaryDirectory() as td:
        p = Path(td)
        (p / "edges").write_text(edges)
        with (p / "raw").open("w") as f:
            trace(root, n, seed, duration, 4 if case == "joint" else 1, f)
        with (p / "trace").open("w") as f:
            for l in (p / "raw").read_text().splitlines():
                t, i, powr, cad = l.split()
                power = (
                    float(powr) * 10 ** (-loss[int(i)] / 10)
                    if int(i) < n
                    else float(powr)
                )
                print(t, i, f"{power:.10g}", 0 if power < 1e-12 else cad, file=f)
        from retune import schedule

        if any("hop" in a or "fixedB" in a for a in sys.argv[5:]):
            for dwell in [0, 10000, 30000]:
                schedule(p / "trace", p / str(dwell), duration * 1000, dwell, 17321)
        for arm in sys.argv[5:]:
            env = {
                k: v
                for k, v in os.environ.items()
                if not k.startswith("MCRS_")
                and k not in ("STOCK", "MIX", "WHY_SCAN", "WHY_TWO")
            }
            env.update(
                MCRS_INTERACTIVE="1",
                MCRS_SIM=f"{2*n} {2*n} {duration} {duration} 0 30 0 {seed+200000} {n} 100 500 0 1 0 0 48 0 0",
                MCRS_RELAYS=" ".join(map(str, roofs)),
                MCRS_POLICY="off",
                MCRS_RF="-115 6 1 4 3 0 5",
                MCRS_CHANNEL="3 3 0 1",
                MCRS_SIM_HOPS="16",
                MCRS_STOCK_HOPS="16",
                MCRS_RX_GUARD="1",
                MCRS_SCAN="21",
                MCRS_EDGES=str(p / "edges"),
                MCRS_EXTERNAL=str(p / "trace"),
            )
            if arm.startswith("stock"):
                env["STOCK"] = "1"
            if "select" in arm:
                env["MCRS_STANDBY"] = " ".join(
                    map(str, [channel(K)[0], *sorted(standby)])
                )
            if "hop" in arm or "fixedB" in arm:
                dwell = (
                    "0" if "fixedB" in arm else ("10000" if "hop10" in arm else "30000")
                )
                env.update(
                    MCRS_EXTERNAL=str(p / ("trace" if "sham" in arm else dwell)),
                    MCRS_DWELL=dwell,
                )
            if "quiet" in arm:
                env.pop("MCRS_EXTERNAL",None)
            if "wire" in arm:
                env["MCRS_PATH_LOG"] = "1"
            if "backup" in arm and case == "joint":
                (p / "backup").write_text(environment(root, n, seed, "shielded")[0])
                env["MCRS_EDGES"] = str(p / "backup")
            path = set()
            times = defaultdict(list)
            meta = {}
            rx = defaultdict(dict)
            seen = defaultdict(set)
            ms = 0
            retry = random.Random(seed + 4456)
            for i, t in enumerate(start):
                name = f"H{i:02}"
                chunks = (
                    [TEXT] if "native" in arm else parts(name, TEXT, f"{seed*50+i:08x}")
                )
                for k, chunk in enumerate(chunks):
                    first = t + 2000 * k
                    for attempt, at in enumerate(
                        [
                            first,
                            first + retry.randint(32, 64) * 250,
                            first + retry.randint(72, 88) * 250,
                        ]
                    ):
                        if at >= t + 30000:
                            continue
                        frame = seal(
                            K,
                            name,
                            chunk,
                            1700000000 + at // 1000,
                            extended="native" in arm,
                        )
                        meta[frame[2:]] = i, k
                        times[at].append((i, k, attempt, frame))
            with subprocess.Popen(
                [
                    sys.argv[1],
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
                ticks = sorted(set(times) | {duration * 1000, 0})
                for now, end in zip(ticks, ticks[1:]):
                    items = [
                        f"{i}={frame.hex()}"
                        for i, k, a, frame in times[now]
                        if not a or len(seen[i, k]) < 2
                    ]
                    print(end, *items, file=sim.stdin, flush=True)
                    for line in sim.stdout:
                        v = line.split()
                        if not v:
                            continue
                        if v[0] == "STEP":
                            assert int(v[1]) == end
                            break
                        if v[0] == "TX":
                            ms += int(v[3])
                        if v[0] == "PATH":
                            size = int(v[1]) * 2
                            path = {
                                v[2][b : b + size] for b in range(0, len(v[2]), size)
                            }
                            continue
                        if v[0] != "RX":
                            continue
                        evidence, path = path, set()
                        _, t, j, _, _, via, h = v
                        data = bytes.fromhex(h)[2:]
                        i, k = meta[data]
                        j = int(j)
                        if int(t) > start[i] + 30000:
                            continue
                        if i == j:
                            seen[i, k].update(evidence if "wire" in arm else {int(via)})
                        else:
                            rx[i, j].setdefault(k, data)
                    else:
                        raise RuntimeError("incomplete")
                assert sim.wait() == 0
            counts = [0] * n
            full = none = partial = roofmiss = 0
            for i in range(n):
                sent = 0
                for j in range(n):
                    if i == j:
                        continue
                    if (
                        (
                            len(rx[i, j]) == 1
                            and unseal(K, rx[i, j][0])[1] == f"H{i:02}: {TEXT}"
                        )
                        if "native" in arm
                        else join(K, rx[i, j].values()) == TEXT
                    ):
                        counts[j] += 1
                        sent += 1
                    else:
                        partial += bool(rx[i, j])
                        roofmiss += len(rx[i, j + n]) < len(chunks)
                full += sent == n - 1
                none += sent == 0
            result.append(
                [
                    n,
                    seed,
                    case,
                    arm,
                    full,
                    min(counts),
                    n * (n - 1) - sum(counts),
                    ms,
                    none,
                    partial,
                    roofmiss,
                    len(standby),
                    counts[weak],
                ]
            )
    return result


if __name__ == "__main__":
    writer = csv.writer(sys.stdout)
    writer.writerow(
        "n seed case arm full worst missed ms none partial roofmiss eligible weak".split()
    )
    with ThreadPoolExecutor(6) as pool:
        for rows in pool.map(
            run,
            product(
                [8, 16, 24, 32, 40],
                range(int(sys.argv[3]), int(sys.argv[3]) + int(sys.argv[4])),
                ["ordinary", "joint"],
            ),
        ):
            writer.writerows(rows)
            sys.stdout.flush()
