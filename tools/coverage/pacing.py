"""Schedule a submission using host UTC. The modem may still defer it."""

import asyncio
import json
import secrets
import time
from pathlib import Path


def add_args(p, default=0, schedule=True):
    group = p.add_mutually_exclusive_group()
    if schedule:
        group.add_argument(
            "--schedule", type=Path, help="Same-host coordinate.py schedule"
        )
    group.add_argument(
        "--jitter", type=int, choices=range(61), metavar="SECONDS", default=default
    )
    group.add_argument(
        "--turn",
        metavar="INDEX/COUNT",
        help="Zero-based five-second slot in a shared UTC cycle",
    )


def delay(opts, now=None):
    if getattr(opts, "schedule", None):
        wait = scheduled(opts.schedule)
        return wait if wait is not None else secrets.randbelow(3001) / 1000
    if not opts.turn:
        return secrets.randbelow(opts.jitter * 1000 + 1) / 1000
    index, count = map(int, opts.turn.split("/"))
    if not 0 <= index < count <= 64:
        raise ValueError("Expected 0 <= INDEX < COUNT <= 64")
    if now is None:
        now = time.time()
    return (5 * index + 0.1 - now) % (5 * count)


def boot_id():
    return Path("/proc/sys/kernel/random/boot_id").read_text().strip()


def scheduled(path):
    try:
        data = json.loads(Path(path).read_text())
        now = time.monotonic_ns() // 1000000
        slot = data["slot"]
        if (
            data["boot"] == boot_id()
            and 0 <= now - data["sample_ms"] <= 45000
            and type(slot) is int
            and 0 <= slot < 32
            and type(data["offset"]) is int
        ):
            return (slot * 5000 + 150 - now - data["offset"]) % 160000 / 1000
    except (OSError, ValueError, TypeError, KeyError):
        pass
    return None


async def pause(opts, cancel=None):
    """Refresh long waits and honor an overheard relay while waiting."""
    wait = delay(opts)
    until = time.monotonic() + wait
    if getattr(opts, "schedule", None):
        while wait > 10:
            if await sleep_or_cancel(10, cancel):
                return
            wait = scheduled(opts.schedule)
            if wait is None:
                wait = secrets.randbelow(3001) / 1000
                break
            wait = min(wait, max(0, until - time.monotonic() + 0.15))
    await sleep_or_cancel(wait, cancel)


async def sleep_or_cancel(wait, cancel):
    if cancel is None:
        await asyncio.sleep(wait)
        return False
    try:
        await asyncio.wait_for(cancel.wait(), wait)
        return True
    except TimeoutError:
        return False
