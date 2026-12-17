#!/usr/bin/env python3
"""Run the offline repeater simulator and print a single JSON report."""

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

PRESETS = {
    "faults": {
        "nodes": 5,
        "width": 5,
        "seconds": 900,
        "interval": 10,
        "loss": 0,
        "ppm": 30,
        "damage": 100,
        "duplicate": 200,
    },
    "line": {
        "nodes": 5,
        "width": 5,
        "seconds": 600,
        "interval": 20,
        "loss": 0,
        "ppm": 0,
    },
    "grid": {
        "nodes": 256,
        "width": 16,
        "seconds": 600,
        "interval": 10,
        "loss": 20,
        "ppm": 30,
    },
    "peak": {
        "nodes": 64,
        "width": 8,
        "seconds": 600,
        "interval": 2,
        "loss": 20,
        "ppm": 30,
        "burst": 6,
    },
    "outage": {
        "nodes": 6,
        "width": 6,
        "seconds": 900,
        "interval": 15,
        "loss": 0,
        "ppm": 25,
        "partition": True,
        "reset": 170,
    },
    "solar": {
        "nodes": 4,
        "width": 4,
        "seconds": 3 * 86400,
        "interval": 600,
        "loss": 0,
        "ppm": 25,
        "initial": 1,
        "solar": 1600,
    },
    "year": {
        "nodes": 4,
        "width": 4,
        "seconds": 365 * 86400,
        "interval": 3600,
        "loss": 10,
        "ppm": 30,
        "reset": 7 * 86400,
    },
}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("scenario", choices=PRESETS)
    p.add_argument(
        "--edges",
        type=Path,
        help="text file of undirected pairs of node IDs, one per line",
    )
    p.add_argument(
        "--partition",
        action="store_true",
        default=None,
        help="cut links crossing the midpoint of the ID range during the middle third",
    )
    for name, help_text in [
        ("nodes", "number of virtual boards"),
        ("width", "grid columns, defaults to preset"),
        ("seconds", "simulation duration"),
        ("interval", "seconds between probe batches"),
        (
            "damage",
            "truncate this many per 1000 received frames inside the virtual board",
        ),
        ("duplicate", "repeat this many per 1000 undamaged receptions locally"),
        ("loss", "independent loss per 1000 receptions"),
        ("ppm", "maximum absolute clock drift"),
        ("reset", "seconds between random resets, or 0"),
        ("seed", "random seed"),
        ("burst", "simultaneous probes in each batch"),
        ("initial", "initial battery percent"),
        ("solar", "net solar input in mW during 10:00-14:00"),
        ("spread-ms", "spread each batch evenly over this window in milliseconds"),
        ("text-bytes", "opaque group text body length in bytes, or 0 for an ACK"),
        ("source", "probe source ID"),
        ("target", "probe destination ID"),
    ]:
        p.add_argument("--" + name, type=int, help=help_text)
    p.add_argument(
        "--defer", nargs="+", type=int, default=[], help="IDs of secondary flood relays"
    )
    p.add_argument(
        "--trace", action="store_true", help="include probe transmission times in JSON"
    )
    p.add_argument(
        "--relays",
        nargs="+",
        type=int,
        help="only these IDs repeat traffic (default all)",
    )
    p.add_argument(
        "--radio",
        choices=["strict", "capture"],
        default="strict",
        help="overlap rule or experimental receiver",
    )
    rf_args = {
        "noise_dbm": (-115, -160, -40, "receiver noise floor in dBm"),
        "acquire_db": (6, 1, 30, "SIR required for preamble acquisition"),
        "hold_db": (1, -12, 30, "SIR required after synchronization"),
        "shadow_db": (4, 0, 30, "standard deviation of static link level"),
        "fade_db": (2, 0, 30, "standard deviation of packet fading"),
        "fec_symbols": (0, 0, 1, "damaged payload symbols tolerated per block"),
        "osc_ppm": (0, 0, 100, "maximum absolute RF oscillator error in ppm"),
    }
    for name, (_, _, _, desc) in rf_args.items():
        p.add_argument("--" + name.replace("_", "-"), type=int, help=desc)
    p.add_argument(
        "--policy",
        choices=["off", "guard", "stock", "wide", "surge", "learn", "adaptive"],
        default="off",
        help="baseline mode for all boards",
    )
    p.add_argument(
        "--secondary",
        type=int,
        nargs="+",
        default=[],
        help="specific IDs allowed to suppress redundant floods",
    )
    p.add_argument(
        "--schedule",
        choices=["burst", "random", "slots"],
        default="burst",
        help="application submission timing within each interval",
    )
    p.add_argument(
        "--drain-ms", type=int, default=0, help="extra time for pending traffic"
    )
    p.add_argument(
        "--sense-symbols",
        type=int,
        choices=range(17),
        help="delay detection by this many LoRa symbols",
    )
    p.add_argument(
        "--late-lock",
        action="store_true",
        help="allow acquisition when returning to RX during preamble",
    )
    p.add_argument(
        "--slow-db", type=int, help="SD in dB of shared link fade in 30-second blocks"
    )
    p.add_argument(
        "--background",
        type=int,
        help="per mille of 250ms slots with external interference at -95 dBm",
    )
    p.add_argument(
        "--sim-hops", type=int, help="override simulated unscoped flood limit (0..63)"
    )
    p.add_argument(
        "--lengths",
        type=int,
        nargs="+",
        help="sample group body sizes in bytes, independently per submission",
    )
    p.add_argument(
        "--window-ms", type=int, help="random submission window within each interval"
    )
    p.add_argument(
        "--rx-guard",
        action="store_true",
        help="wait for locked receptions before checking for a busy channel",
    )
    p.add_argument(
        "--scan-ms",
        type=int,
        default=0,
        help="simulated MCRS carrier scan duration (0..100 ms)",
    )
    a = vars(p.parse_args())
    if not 0 <= a["scan_ms"] <= 100 or (
        a["radio"] == "strict" and (a["rx_guard"] or a["scan_ms"])
    ):
        p.error("receiver guards and 0..100 ms scan durations require capture mode")
    if a["radio"] == "strict" and (
        a["late_lock"]
        or any(a[k] is not None for k in ("sense_symbols", "slow_db", "background"))
    ):
        p.error("channel options require --radio capture")
    if a["lengths"] and (
        a["text_bytes"] is not None
        or any(i < 16 or i > 160 or i % 16 for i in a["lengths"])
    ):
        p.error("use --lengths alone with multiples of 16 from 16 to 160")
    for name, hi in (("sim_hops", 63), ("slow_db", 30), ("background", 1000)):
        if a[name] is not None and not 0 <= a[name] <= hi:
            p.error(f"{name} must be in [0, {hi}]")
    if a["radio"] == "strict" and any(a[k] is not None for k in rf_args):
        p.error("RF parameters require --radio capture")
    preset = a.pop("scenario")
    edges = a.pop("edges")
    opts = {
        "damage": 0,
        "duplicate": 0,
        "spread_ms": 0,
        "text_bytes": 0,
        "seed": 42,
        "reset": 0,
        "partition": False,
        "burst": 1,
        "solar": 500,
        "initial": 100,
    }
    opts.update(PRESETS[preset])
    opts.update({k: v for k, v in a.items() if v is not None})
    n = opts["nodes"]
    opts.setdefault("source", 0)
    opts.setdefault(
        "target",
        min(4, opts["width"] - 1, n - 1) if preset in ("grid", "peak") else n - 1,
    )
    limits = {
        "drain_ms": (0, 120000),
        "spread_ms": (0, (opts["interval"] * 1000) - 1),
        "text_bytes": (0, 160),
        "nodes": (2, 512),
        "width": (1, 512),
        "seconds": (1, 366 * 86400),
        "interval": (1, 366 * 86400),
        "damage": (0, 1000),
        "duplicate": (0, 1000),
        "loss": (0, 1000),
        "ppm": (0, 5000),
        "reset": (0, 366 * 86400),
        "seed": (0, 2**64 - 1),
        "burst": (1, n),
        "initial": (1, 100),
        "solar": (0, 5000),
        "source": (0, n - 1),
        "target": (0, n - 1),
    }
    for k, (lo, hi) in limits.items():
        if not lo <= opts[k] <= hi:
            p.error(f"{k} must be in [{lo}, {hi}]")
    if opts["text_bytes"] % 16:
        p.error("text length must be a multiple of 16")
    if opts["target"] == opts["source"]:
        p.error("choose distinct --source and --target")
    if opts["reset"] and opts["seconds"] // opts["reset"] > 100_000:
        p.error("limit the run to 100000 resets")
    if ((opts["seconds"] - 1) // opts["interval"] + 1) * opts["burst"] > 500_000:
        p.error("limit the run to 500000 probes")
    if any(i < 0 or i >= n for i in opts["defer"]):
        p.error("deferred relay IDs must be in range")
    if opts["spread_ms"] and opts["schedule"] != "burst":
        p.error("spread-ms only applies to burst scheduling")
    if any(
        i < 0 or i >= n or i not in (opts.get("relays") or range(n))
        for i in opts["secondary"]
    ):
        p.error("secondary IDs must be relays in range")
    env = os.environ.copy()
    env["MCRS_RX_GUARD"] = str(int(opts["rx_guard"]))
    env["MCRS_SCAN"] = str(opts["scan_ms"])
    env.pop("MCRS_WINDOW", None)
    if "window_ms" in opts:
        if (
            opts["schedule"] != "random"
            or not 1 <= opts["window_ms"] <= opts["interval"] * 1000
        ):
            p.error(
                "window-ms requires random scheduling and must fit within one interval"
            )
        env["MCRS_WINDOW"] = str(opts["window_ms"])
    env.pop("MCRS_SIM_HOPS", None)
    if "sim_hops" in opts:
        env["MCRS_SIM_HOPS"] = str(opts["sim_hops"])
    env["MCRS_LENGTHS"] = " ".join(map(str, opts.get("lengths", [])))
    env["MCRS_CHANNEL"] = " ".join(
        str(int(opts.get(k, 0)))
        for k in ("sense_symbols", "slow_db", "background", "late_lock")
    )
    env["MCRS_POLICY"] = opts["policy"]
    env["MCRS_SECONDARY"] = " ".join(map(str, opts["secondary"]))
    env["MCRS_SCHEDULE"] = opts["schedule"]
    env["MCRS_DRAIN"] = str(opts["drain_ms"])
    env.pop("MCRS_RF", None)
    if opts["radio"] == "capture":
        for name, (default, lo, hi, _) in rf_args.items():
            opts.setdefault(name, default)
            if not lo <= opts[name] <= hi:
                p.error(f"{name} must be in [{lo}, {hi}]")
        if opts["hold_db"] > opts["acquire_db"]:
            p.error("hold-db cannot exceed acquire-db")
        env["MCRS_RF"] = " ".join(str(opts[k]) for k in rf_args)
    env.pop("MCRS_RELAYS", None)
    if opts.get("relays") is not None:
        if any(i < 0 or i >= n for i in opts["relays"]):
            p.error("relay IDs must be in range")
        if not set(opts["defer"]).issubset(opts["relays"]):
            p.error("only relays can defer")
        env["MCRS_RELAYS"] = " ".join(map(str, opts["relays"]))
    env["MCRS_DEFER"] = " ".join(map(str, opts["defer"]))
    env["MCRS_TRACE"] = str(int(opts["trace"]))
    env["MCRS_SIM"] = " ".join(
        str(int(opts[k]))
        for k in [
            "nodes",
            "width",
            "seconds",
            "interval",
            "loss",
            "ppm",
            "reset",
            "seed",
            "burst",
            "initial",
            "solar",
            "source",
            "target",
            "partition",
            "spread_ms",
            "text_bytes",
            "damage",
            "duplicate",
        ]
    )
    env.pop("MCRS_EDGES", None)
    if edges:
        env["MCRS_EDGES"] = str(edges.resolve(strict=True))
    proc = subprocess.run(
        [
            "cargo",
            "test",
            "--locked",
            "--release",
            "-p",
            "mcrs-repeater",
            "--lib",
            "repeater::sim::scenarios::report",
            "--",
            "--ignored",
            "--exact",
            "--nocapture",
        ],
        check=False,
        cwd=Path(__file__).resolve().parents[1],
        env=env,
        stdout=subprocess.PIPE,
        text=True,
    )
    if proc.returncode:
        sys.stderr.write(proc.stdout)
        return proc.returncode
    (line,) = [l for l in proc.stdout.splitlines() if l.startswith("MCRS_REPORT ")]
    report = json.loads(line.removeprefix("MCRS_REPORT "))
    if opts["trace"]:
        report["trace"] = [
            {"probe": seq, "sender": sender, "start_ms": start, "end_ms": end}
            for row in proc.stdout.splitlines()
            if row.startswith("MCRS_TX ")
            for seq, sender, start, end in [map(int, row.split()[1:])]
        ]
    if opts["radio"] == "capture":
        (rf,) = [row for row in proc.stdout.splitlines() if row.startswith("MCRS_RF ")]
        report["rf"] = json.loads(rf.removeprefix("MCRS_RF "))
        if opts["trace"]:
            report["receptions"] = []
            for row in proc.stdout.splitlines():
                if row.startswith("MCRS_RX "):
                    _, tx, rx, t, dbm, outcome = row.split()
                    report["receptions"].append(
                        {
                            "sender": int(tx),
                            "receiver": int(rx),
                            "end_ms": int(t),
                            "dbm": float(dbm),
                            "outcome": outcome,
                        }
                    )
    report.update(scenario=preset, settings=opts)
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
