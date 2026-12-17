"""Opt-in contact path history for one dedicated MeshCore companion."""

import json
import os
import tempfile
import time
from pathlib import Path

from meshcore import EventType

TTL = 7 * 86400


def split(path):
    width, raw = path.split(":")
    w = int(width)
    if (
        w not in (1, 2, 3)
        or len(raw) > 128
        or len(raw) % (2 * w)
        or len(raw) // (2 * w) > 63
        or bytes.fromhex(raw).hex() != raw
    ):
        raise ValueError("Invalid MeshCore route")
    return [raw[i : i + 2 * w] for i in range(0, len(raw), 2 * w)]


def current(c):
    if c.get("out_path_len", -1) < 0:
        return None
    route = f"{1 + c['out_path_hash_mode']}:{c['out_path'].lower()}"
    if len(split(route)) != c["out_path_len"]:
        raise ValueError("Inconsistent contact path")
    return route


def save(path, data):
    with tempfile.NamedTemporaryFile("w", dir=path.parent, delete=False) as f:
        try:
            json.dump(
                {"format": "mcrs-routes-v1", "contacts": data},
                f,
                indent=2,
                allow_nan=False,
            )
            f.flush()
            os.fsync(f.fileno())
            os.replace(f.name, path)
        finally:
            Path(f.name).unlink(missing_ok=True)


class Routes:
    def __init__(self, path):
        self.path = path
        self.data = {}
        if path.is_symlink():
            raise ValueError("Use a dedicated route file")
        if path.exists():
            state = json.loads(path.read_text())
            if not isinstance(state, dict) or state.get("format") != "mcrs-routes-v1":
                raise ValueError("Refusing to overwrite unrelated route file")
            self.data = state["contacts"]
            for entries in self.data.values():
                if len(entries) > 8:
                    raise ValueError("Too many routes")
                for route, stats in entries.items():
                    split(route)
                    if not all(
                        type(stats[k]) is int and stats[k] >= 0
                        for k in ("last", "ok", "miss", "ms")
                    ):
                        raise ValueError("Invalid route statistics")
        self.used = {}
        self.pending = {}
        self.active = {}

    def learn(self, key, path):
        if path is None:
            return
        split(path)
        entries = self.data.setdefault(key, {})
        if path in entries:
            return
        entries[path] = {"last": int(time.time()), "ok": 0, "miss": 0, "ms": 0}
        while len(entries) > 8:
            del entries[min(entries, key=lambda p: entries[p]["last"])]

    def choose(self, key, now):
        used = self.used.get(key, [])
        taken = [v for p in used if p is not None for v in split(p)]

        def cost(p):
            e = self.data[key][p]
            hops = split(p)
            overlap = sum(
                any(a.startswith(b) or b.startswith(a) for b in taken) for a in hops
            )
            return (
                (e["miss"] + 1) / (e["ok"] + e["miss"] + 2)
                + 0.045 * len(hops)
                + min(0.25, e["ms"] / 60000)
                + 0.20 * max(0, now - e["last"]) / TTL
                + 0.6 * overlap
            )

        candidates = [
            p
            for p, e in self.data.get(key, {}).items()
            if p not in used and 0 <= now - e["last"] <= TTL
        ]
        return min(candidates, key=cost, default=None)

    async def select(self, mc, key, final):
        c = next(c for c in mc.contacts.values() if c["public_key"].lower() == key)
        if key not in self.active:
            self.active[key] = current(c)
            self.learn(key, self.active[key])
        path = None if final else self.choose(key, time.time())
        if path != self.active[key]:
            if path is None:
                ev = await mc.commands.reset_path(key)
            else:
                width, raw = path.split(":")
                ev = await mc.commands.change_contact_path(
                    c.copy(), raw, int(width) - 1
                )
            if ev.type != EventType.OK:
                raise RuntimeError("Companion refused path update")
        self.active[key] = path
        self.used.setdefault(key, []).append(path)
        return path

    def sent(self, code, key, route):
        if route is not None:
            self.pending[code] = (key, route, time.monotonic())

    def confirmed(self, code):
        item = self.pending.pop(code, None)
        if not item:
            return
        key, route, start = item
        e = self.data[key][route]
        delay = round(1000 * (time.monotonic() - start))
        e["ms"] = (3 * e["ms"] + delay) // 4 if e["ok"] else delay
        e["ok"] += 1
        e["last"] = int(time.time())

    async def finish(self, mc, items):
        for key, path, _ in self.pending.values():
            if not items[key[:12]]["reply"]:
                self.data[key][path]["miss"] += 1
        save(self.path, self.data)
        # A path response after a flood may have replaced the device path.
        if (await mc.commands.get_contacts()).is_error():
            raise RuntimeError("Could not refresh paths")
        for c in mc.contacts.values():
            key = c["public_key"].lower()
            if key in self.active:
                self.learn(key, current(c))
        save(self.path, self.data)


async def sample(mc, routes, key):
    """One explicitly requested stock path discovery, separate from urgent sends."""
    matches = [
        c for c in mc.contacts.values() if c["public_key"].lower().startswith(key[:12])
    ]
    if len(matches) != 1 or matches[0]["public_key"].lower() != key:
        raise ValueError("Unknown or ambiguous contact")
    routes.learn(key, current(matches[0]))
    response = await mc.commands.send_path_discovery_sync(key, timeout=45)
    if response is None or response.type != EventType.PATH_RESPONSE:
        return False
    p = response.payload
    if p.get("pubkey_pre") != key[:12] or p["out_path_len"] < 0:
        return False
    path = f"{p['out_path_hash_len']}:{p['out_path']}"
    if len(split(path)) != p["out_path_len"]:
        raise ValueError("Malformed path response")
    routes.learn(key, path)
    save(routes.path, routes.data)
    return True


async def main():
    import argparse
    import re

    from meshcore import MeshCore

    parser = argparse.ArgumentParser(
        description="Sample one stock route for a dedicated companion"
    )
    parser.add_argument("cache", type=Path)
    parser.add_argument("public_key")
    parser.add_argument(
        "--probe", metavar="SERIAL_DEVICE", help="Transmit one path discovery request"
    )
    opts = parser.parse_args()
    key = opts.public_key.lower()
    if not re.fullmatch("[0-9a-f]{64}", key):
        parser.error("Expected full contact public key")
    routes = Routes(opts.cache)
    if opts.probe:
        mc = await MeshCore.create_serial(opts.probe)
        try:
            if (await mc.commands.get_contacts()).is_error():
                raise RuntimeError("Cannot load contacts")
            if not await sample(mc, routes, key):
                print("No matching path response")
                return 2
        finally:
            await mc.disconnect()
    print(json.dumps(routes.data.get(key, {}), indent=2))
    return 0


if __name__ == "__main__":
    import asyncio
    import sys

    sys.exit(asyncio.run(main()))
