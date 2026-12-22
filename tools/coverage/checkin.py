"""Paced MeshCore direct messages. Only --send opens a serial companion."""

import argparse
import asyncio
import json
import re
import secrets
import sys
import time
from pathlib import Path

import pacing


def unique_names(pairs):
    data = dict(pairs)
    if len(data) != len(pairs):
        raise ValueError("Duplicate roster names")
    return data


def plan(roster, message, replies=False):
    if not isinstance(roster, dict) or not 1 <= len(roster) <= 40:
        raise ValueError("Supply a JSON object of 1–40 names and full public keys")
    if not message.strip() or "\0" in message:
        raise ValueError("Supply nonempty message text on stdin")
    items = {}
    nonce = secrets.token_hex(4)
    for i, (label, key) in enumerate(roster.items()):
        if not isinstance(key, str) or not re.fullmatch("[0-9a-fA-F]{64}", key):
            raise ValueError(f"Invalid key for {label!r}")
        key = key.lower()
        prefix = key[:12]
        if prefix in items:
            raise ValueError("Duplicate or ambiguous six-byte contact prefix")
        tag = f"{nonce}{i:02x}"
        text = f"{message} Reply OK {tag}" if replies else f"{message} [{tag}]"
        if len(text.encode()) > 130:
            raise ValueError("Keep tagged messages within 130 UTF-8 bytes")
        items[prefix] = {
            "name": label,
            "key": key,
            "tag": tag,
            "text": text,
            "radio": False,
            "reply": False,
            "attempts": 0,
        }
    return items


async def deliver(
    mc,
    items,
    rounds=2,
    spacing=5,
    wait=30,
    archive=None,
    routes=None,
    pace=None,
    *,
    require_reply=False,
):
    from meshcore import EventType

    if require_reply and archive is None:
        raise ValueError("Reply matching requires an inbox archive")
    contacts = [c["public_key"].lower() for c in mc.contacts.values()]
    for prefix, item in items.items():
        if [k for k in contacts if k.startswith(prefix)] != [item["key"]]:
            raise ValueError(f"Missing or ambiguous radio contact {item['name']!r}")
    codes = {}
    early = set()
    changed = asyncio.Event()

    def ack(event):
        code = event.attributes.get("code")
        if code in codes:
            if routes:
                routes.confirmed(code)
            items[codes[code]]["radio"] = True
            changed.set()
        elif len(early) < 128:
            early.add(code)

    def reply(event):
        data = event.payload
        if archive is not None:
            print(json.dumps(data, default=str), file=archive, flush=True)
        if event.type != EventType.CONTACT_MSG_RECV:
            return
        item = items.get(data.get("pubkey_prefix", "").lower())
        if (
            item
            and item["attempts"]
            and data.get("text", "").strip().lower() == "ok " + item["tag"]
        ):
            item["reply"] = True
            changed.set()

    def confirmed(item):
        return item["reply"] or (not require_reply and item["radio"])

    def report():
        print(
            json.dumps(
                [
                    {
                        k: v
                        for k, v in i.items()
                        if k in ("name", "radio", "reply", "attempts")
                    }
                    for i in items.values()
                ]
            ),
            flush=True,
        )

    subscriptions = [mc.subscribe(EventType.ACK, ack)]
    try:
        if archive is not None:
            subscriptions.append(mc.subscribe(EventType.CONTACT_MSG_RECV, reply))
            subscriptions.append(mc.subscribe(EventType.CHANNEL_MSG_RECV, reply))
            await mc.start_auto_message_fetching()
        for attempt in range(rounds):
            grace = wait
            for prefix, item in items.items():
                if confirmed(item):
                    continue
                if pace:
                    await pacing.pause(pace)
                    if confirmed(item):
                        continue
                route = None
                if routes:
                    route = await routes.select(
                        mc, item["key"], attempt > 0 and attempt == rounds - 1
                    )
                    if confirmed(item):
                        continue
                item.setdefault("timestamp", int(time.time()))
                item["attempts"] += 1
                event = await mc.commands.send_msg(
                    item["key"],
                    item["text"],
                    timestamp=item["timestamp"],
                    attempt=attempt,
                )
                if event.type == EventType.MSG_SENT:
                    code = event.payload["expected_ack"].hex()
                    if code in codes and codes[code] != prefix:
                        items[codes[code]]["radio"] = False
                        raise RuntimeError(
                            "Ambiguous receipt code, results inconclusive"
                        )
                    codes[code] = prefix
                    if routes:
                        routes.sent(code, item["key"], route)
                    if code in early:
                        if routes:
                            routes.confirmed(code)
                        item["radio"] = True
                    grace = max(
                        grace,
                        min(120, event.payload.get("suggested_timeout", 0) * 0.0012),
                    )
                await asyncio.sleep(spacing)
            deadline = asyncio.get_running_loop().time() + grace
            while not all(confirmed(i) for i in items.values()):
                changed.clear()
                try:
                    await asyncio.wait_for(
                        changed.wait(), deadline - asyncio.get_running_loop().time()
                    )
                except TimeoutError:
                    break
            if all(confirmed(i) for i in items.values()):
                break
        if (
            archive is not None
            and not require_reply
            and not all(i["reply"] for i in items.values())
        ):
            await asyncio.sleep(wait)
        if routes:
            await routes.finish(mc, items)
        return all(confirmed(i) for i in items.values())
    finally:
        report()
        for sub in subscriptions:
            sub.unsubscribe()
        if archive is not None:
            await mc.stop_auto_message_fetching()


async def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("roster", type=Path)
    parser.add_argument("--send", metavar="SERIAL_DEVICE")
    parser.add_argument("--rounds", type=int, choices=[1, 2, 3], default=2)
    parser.add_argument(
        "--replies",
        type=Path,
        help="Fetch the radio inbox and archive incoming text in a new private JSONL file",
    )
    parser.add_argument(
        "--require-reply",
        action="store_true",
        help="Retry recipients missing a matching text reply even after a radio ACK",
    )
    pacing.add_args(parser)
    parser.add_argument(
        "--routes",
        type=Path,
        help="Store local path history and allow changing contact routes on this companion",
    )
    opts = parser.parse_args()
    if opts.require_reply and not opts.replies:
        parser.error("--require-reply requires --replies")
    pacing.delay(opts)
    routes = None
    if opts.routes:
        from paths import Routes

        routes = Routes(opts.routes)
    items = plan(
        json.loads(opts.roster.read_text(), object_pairs_hook=unique_names),
        sys.stdin.read().strip(),
        opts.replies is not None,
    )
    if not opts.send:
        print(
            json.dumps(
                {
                    "dry_run": True,
                    "names": [x["name"] for x in items.values()],
                    "max_sends": len(items) * opts.rounds,
                }
            )
        )
        return 0
    import os
    from contextlib import ExitStack

    from meshcore import MeshCore

    with ExitStack() as stack:
        archive = None
        if opts.replies:
            archive = stack.enter_context(
                os.fdopen(
                    os.open(opts.replies, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600),
                    "w",
                )
            )
        mc = await MeshCore.create_serial(opts.send)
        try:
            if (await mc.commands.get_contacts()).is_error():
                raise RuntimeError("Cannot load contacts")
            ok = await deliver(
                mc,
                items,
                opts.rounds,
                archive=archive,
                routes=routes,
                pace=opts,
                require_reply=opts.require_reply,
            )
            if not ok:
                return 2
            return 3 if archive and not all(i["reply"] for i in items.values()) else 0
        finally:
            await mc.disconnect()


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
