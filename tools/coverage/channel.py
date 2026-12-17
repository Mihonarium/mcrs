"""Paced channel broadcast through a stock MeshCore serial companion."""

import argparse
import asyncio
import secrets
import sys
import time

import pacing
from meshcore import EventType, MeshCore
from roof import seal


def forwarded(raw, expected):
    # Flood or transport flood. The latter inserts two transport codes.
    if len(raw) < 2 or raw[0] not in (0x14, 0x15):
        return False
    offset = 5 if raw[0] == 0x14 else 1
    if len(raw) <= offset:
        return False
    width = 1 + (raw[offset] >> 6)
    length = width * (raw[offset] & 63)
    return width <= 3 and 0 < length <= 64 and raw[offset + 1 + length :] in expected


async def broadcast(mc, index, text, opts, wait=None):
    info = await mc.commands.get_channel(index)
    if (
        info.type != EventType.CHANNEL_INFO
        or info.payload["channel_idx"] != index
        or not info.payload["channel_name"]
    ):
        raise RuntimeError("Channel not configured")
    key = info.payload["channel_secret"]
    name = mc.self_info["name"].rstrip("\0")
    expected = set()
    heard = asyncio.Event()

    def observe(event):
        try:
            raw = bytes.fromhex(event.payload.get("payload", ""))
        except (ValueError, TypeError):
            return
        if forwarded(raw, expected):
            heard.set()

    sub = mc.subscribe(EventType.RX_LOG_DATA, observe)
    try:
        for attempt in range(1 + int(opts.retry)):
            if not attempt or opts.turn:
                try:
                    await asyncio.wait_for(heard.wait(), pacing.delay(opts))
                except TimeoutError:
                    pass
            if heard.is_set():
                break
            stamp = int(time.time())
            encoded = seal(key, name, text, stamp)
            if opts.short and len(encoded) > 53:
                raise ValueError(
                    "Short mode allows 41 UTF-8 bytes total for name and message"
                )
            expected.add(encoded[2:])
            sent = await mc.commands.send_chan_msg(index, text, timestamp=stamp)
            if sent.type != EventType.OK:
                raise RuntimeError("Companion did not confirm queue admission")
            print(f"Queued attempt {attempt + 1}", flush=True)
            if not heard.is_set():
                try:
                    await asyncio.wait_for(
                        heard.wait(),
                        wait
                        if wait is not None
                        else 8 + secrets.randbelow(8001) / 1000,
                    )
                except TimeoutError:
                    pass
            if heard.is_set():
                break
        return heard.is_set()
    finally:
        sub.unsubscribe()


async def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("channel", type=int, choices=range(256), metavar="INDEX")
    p.add_argument("--send", metavar="SERIAL_DEVICE")
    p.add_argument(
        "--retry",
        action="store_true",
        help="Allow one fresh broadcast if no matching forward heard",
    )
    p.add_argument("--short", action="store_true", help="Limit ciphertext to 48 bytes")
    pacing.add_args(p, default=3)
    args = p.parse_args()
    text = sys.stdin.read().strip()
    if not text or "\0" in text or len(text.encode()) > 56:
        p.error("Supply a short message on stdin")
    pacing.delay(args)
    if not args.send:
        print(f"Dry run, channel {args.channel}, at most {1 + args.retry} sends")
        return 0
    mc = await MeshCore.create_serial(args.send)
    try:
        ok = await broadcast(mc, args.channel, text, args)
        print(
            "Forward heard. Audience unknown."
            if ok
            else "No forward heard. Delivery unknown."
        )
        return 0 if ok else 2
    finally:
        await mc.disconnect()


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
