"""Measure local BLE availability using battery reads only. No LoRa commands."""
import argparse
import asyncio
import json
import math
import time
from pathlib import Path

from meshcore import MeshCore, EventType


def summary(rows):
    if not rows:
        raise ValueError("no samples")
    good = sorted(r["ms"] for r in rows if r["ok"])
    streak = worst = 0
    for r in rows:
        streak = 0 if r["ok"] else streak+1
        worst = max(streak, worst)
    return dict(samples=len(rows), successes=len(good), max_consecutive_misses=worst,
                p95_success_ms=good[math.ceil(.95*len(good))-1] if good else None,
                connections=sum(r["connect"] for r in rows))


async def measure(address, expected, count, log, connect=MeshCore.create_ble, interval=20):
    device = None
    try:
        for i in range(count):
            start = time.monotonic()
            row = dict(unix=int(time.time()), connect=device is None, ok=False)
            try:
                async with asyncio.timeout(15):
                    if device is None:
                        device = await connect(address=address,auto_reconnect=False)
                        if device.self_info["public_key"] != expected:
                            raise PermissionError("unexpected companion")
                    event = await device.commands.get_bat()
                    if event.type != EventType.BATTERY:
                        raise ConnectionError("battery read failed")
                    row.update(ok=True,mv=event.payload["level"])
            except PermissionError:
                raise
            except Exception as error:
                row["error"] = type(error).__name__
                if device:
                    await close(device)
                device = None
            row["ms"] = round((time.monotonic()-start)*1000)
            print(json.dumps(row),file=log,flush=True)
            if i+1 < count:
                await asyncio.sleep(max(0, start+interval-time.monotonic()))
    finally:
        if device:
            await close(device)


async def close(device):
    try:
        await asyncio.wait_for(device.disconnect(), 3)
    except Exception:
        pass


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("log",type=Path)
    p.add_argument("--live", nargs=2, metavar=("ADDRESS","RADIO_PUBLIC_KEY"))
    p.add_argument("--samples",type=int,default=30)
    args = p.parse_args()
    if args.live:
        if args.samples < 1 or len(bytes.fromhex(args.live[1])) != 32 or not args.live[0]:
            p.error("invalid sample count, address or radio key")
        with args.log.open("x") as log:
            asyncio.run(measure(*args.live,args.samples,log))
    print(json.dumps(summary(list(map(json.loads,args.log.read_text().splitlines())))))
