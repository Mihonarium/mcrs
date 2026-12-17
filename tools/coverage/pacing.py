"""Schedule a submission using host UTC. The modem may still defer it."""

import secrets
import time


def add_args(p, default=0):
    group = p.add_mutually_exclusive_group()
    group.add_argument(
        "--jitter", type=int, choices=range(61), metavar="SECONDS", default=default
    )
    group.add_argument(
        "--turn",
        metavar="INDEX/COUNT",
        help="Zero-based five-second slot in a shared UTC cycle",
    )


def delay(opts, now=None):
    if not opts.turn:
        return secrets.randbelow(opts.jitter * 1000 + 1) / 1000
    index, count = map(int, opts.turn.split("/"))
    if not 0 <= index < count <= 64:
        raise ValueError("Expected 0 <= INDEX < COUNT <= 64")
    if now is None:
        now = time.time()
    return (5 * index + 0.1 - now) % (5 * count)
