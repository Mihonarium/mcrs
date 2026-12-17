"""Offline survey planner and USB profile staging for private groups."""

import argparse
import json
import time
from collections import defaultdict
from pathlib import Path

import serial
from policy import advise
from radio_profile import apply, profile
from survey import summarize


def collect(paths):
    radios = {}
    channels = set()
    dates = []
    for path in paths:
        with path.open() as f:
            events = [json.loads(line) for line in f]
        first = events[0]
        site = first["site"]
        if (
            first["kind"] != "profile"
            or events[-1]["kind"] != "complete"
            or site in radios
            or any(e["site"] != site for e in events)
        ):
            raise ValueError("Need one complete log per unique site")
        radios[site] = first["radio"]
        channels.add(first["channel"])
        dates.append(first["time"])
    sites = sorted(radios)
    n = len(sites)
    if (
        not 2 <= n <= 40
        or len({r["id"] for r in radios.values()}) != n
        or len(channels) != 1
    ):
        raise ValueError("Use 2–40 distinct radios on one group")
    if len({(r["hz"], r["bw"], r["cr"], r["sf"]) for r in radios.values()}) != 1 or any(
        r["pending"]
        or not r["repeat"]
        or r["sf"] not in (7, 8)
        or r["tx"] not in (14, 18, 22)
        for r in radios.values()
    ):
        raise ValueError("Need matched, rebooted SF7/8 repeaters at 14/18/22 dBm")
    samples = defaultdict(list)
    for src, dst, _, _, snr in summarize(paths):
        samples[src, dst].append(snr)
    links = []
    rates = []
    protected = [True] * n
    for i, s in enumerate(sites):
        for j, d in enumerate(sites):
            if i == j:
                continue
            trials = samples[s, d]
            if len(trials) < 20:
                raise ValueError(f"Need 20 eligible probes from {s} to {d}")
            values = [v for v in trials if v != ""]
            rate = len(values) / len(trials)
            rates.append(rate)
            # Only strong reliable edges count. Preserve power at any marginal transmitter.
            if rate >= 0.95 and min(values) >= 0:
                links.append([i, j, min(values), len(values)])
            if rate < 0.95 or min(values) < 7:
                protected[i] = False
    return {
        "sites": sites,
        "radios": radios,
        "channel": channels.pop(),
        "rates": rates,
        "links": links,
        "protected": protected,
        "start": min(dates),
    }


def plan(a, b=None):
    sites = a["sites"]
    n = len(sites)
    sf = a["radios"][sites[0]]["sf"]
    if b:
        if (
            sites != b["sites"]
            or a["channel"] != b["channel"]
            or any(
                {**r, "sf": 15 - sf, "saved_sf": 15 - sf} != b["radios"][s]
                for s, r in a["radios"].items()
            )
        ):
            raise ValueError("Alternate survey must differ only in SF")
        # Run the alternate survey first, then return to the current profile.
        if b["start"] >= a["start"]:
            raise ValueError("Current survey must be latest")
        if sum(b["rates"]) - sum(a["rates"]) >= 0.05 * n * (n - 1) and min(
            b["rates"]
        ) >= min(a["rates"]):
            sf = 15 - sf
    graph = {
        "n": n,
        "seed": 0,
        "case": "survey",
        "links": a["links"],
        "threshold": -7.5,
        "heard": [{} for _ in sites],
    }
    advice = advise(graph, graph)
    entries = {}
    for i, s in enumerate(sites):
        r = a["radios"][s]
        tx = r["tx"]
        # Change a single dimension per survey. No power increase.
        if sf == r["sf"] and a["protected"][i] and tx == 22:
            tx = max(18, advice["power"][i])
        entries[str(s)] = {
            "before": r,
            "after": {"sf": sf, "saved_sf": sf, "tx": tx, "saved_tx": tx},
            "standby": i not in advice["active"],
        }
    if any(
        e["before"]["tx"] != e["after"]["tx"] or e["before"]["sf"] != sf
        for e in entries.values()
    ):
        for e in entries.values():
            e["standby"] = False
    return {
        "channel": a["channel"],
        "survey": a["start"],
        "sites": entries,
        "edges": a["links"],
        "order": sites,
    }


def entry(path, site, rollback=False):
    data = json.loads(path.read_text())
    if not rollback and not 0 <= time.time() - data["survey"] <= 86400:
        raise ValueError("Refresh survey within 24 h")
    return data["sites"][str(site)]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="action", required=True)
    a = sub.add_parser("plan")
    a.add_argument("logs", type=Path, nargs="+")
    a.add_argument("--alternate", type=Path, nargs="+")
    a = sub.add_parser("stage")
    a.add_argument("plan", type=Path)
    a.add_argument("site", type=int)
    a.add_argument("device")
    a.add_argument("--write", action="store_true")
    a.add_argument("--rollback", action="store_true")
    a = sub.add_parser("inspect")
    a.add_argument("device")
    o = p.parse_args()
    if o.action == "plan":
        print(
            json.dumps(
                plan(collect(o.logs), collect(o.alternate) if o.alternate else None),
                indent=2,
            )
        )
        return
    with serial.Serial(
        o.device, 115200, timeout=0.25, write_timeout=2, exclusive=True
    ) as port:
        if o.action == "inspect":
            print(json.dumps(profile(port)))
        else:
            print(apply(port, entry(o.plan, o.site, o.rollback), o.write, o.rollback))


if __name__ == "__main__":
    main()
