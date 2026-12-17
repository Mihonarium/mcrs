"""Linux USB coordinator for a single MCRS roof. Never adjusts system time."""

import argparse
import fcntl
import json
import os
import queue
import secrets
import sys
import tempfile
import threading
import time
from pathlib import Path

import serial

from pacing import boot_id
from recovery import Recovery, phrase
from roof import channel, check_size, command, seal, size_options, unseal
from tdma import SLOT, Codec, Node


def ms():
    return time.monotonic_ns() // 1000000


def save(path, state):
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as f:
        json.dump(state, f)
        f.flush()
        os.fsync(f.fileno())
    os.replace(f.name, path)
    fd = os.open(path.parent, os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def submit(port, frame):
    try:
        if command(port, "send " + frame.hex()) == "queued":
            return True
    except RuntimeError as e:
        if str(e) != "full":
            raise
    print("Radio rejected submission", file=sys.stderr)
    return False


def snapshot(node, now):
    return {
        "boot": boot_id(),
        "sample_ms": now,
        "offset": node.offset,
        "slot": node.slot if node.wait(now) is not None else None,
    }


def run(port, opt, node, lines):
    def enable(cmd):
        if command(port, cmd) != "ok":
            raise RuntimeError(cmd)

    def attach():
        enable("open " + channel(node.codec.text).hex())
        enable("coord " + node.codec.tag.hex())
        enable("guard on" if opt.echo_guard else "guard off")

    attach()
    refresh = 0
    measure = 0
    previous = None
    pending = None
    urgent = None
    while True:
        for query in ("poll", "local"):
            reply = command(port, query)
            if not reply.startswith("rx "):
                continue
            data = bytes.fromhex(reply[3:])
            now = ms()
            if query == "local":
                before = node.state["high"].copy()
                data = node.receive(data, now)
                if node.state["high"] != before:
                    save(opt.state, node.state)
                if data is None:
                    continue
            elif not node.remember(data, now):
                continue
            elif isinstance(node, Recovery):
                node.last_data = now
            if isinstance(node, Recovery):
                for extra in node.recover_pending(now):
                    print(
                        json.dumps(
                            {"message": unseal(node.codec.text, extra), "repair": True}
                        ),
                        flush=True,
                    )
            print(
                json.dumps(
                    {
                        "message": unseal(node.codec.text, data),
                        "repair": query == "local",
                    }
                ),
                flush=True,
            )
        now = ms()
        if now >= measure:
            reading = command(port, "load").split()
            if len(reading) != 5 or reading[0] != "load":
                raise RuntimeError("Unexpected load response")
            values = tuple(map(int, reading[1:]))
            if node.width.previous and values[0] < node.width.previous[0]:
                attach()
                previous = None
            node.width.sample(values, len(node.hot))
            measure = now + 30000
        active = node.wait(now) is not None
        current = (active, node.offset, node.width.width, node.slot)
        if now >= refresh or previous != current:
            applied = ms()
            enable(
                f"access {(applied + node.offset) % SLOT} {node.width.width}"
                if active
                else "access off"
            )
            if active and ms() - applied > 80:
                enable("access off")
                raise TimeoutError("USB timing uncertainty exceeds 80 ms")
            if opt.schedule:
                save(opt.schedule, snapshot(node, ms()))
            refresh = now + 20000
            previous = current
        try:
            line = lines.get_nowait()
        except queue.Empty:
            line = ""
        try:
            line = phrase(line)
        except ValueError as exc:
            print(exc, file=sys.stderr)
            continue
        if line == "/quit":
            return
        if line == "/status" and isinstance(node, Recovery):
            node.prune(now)
            print(
                json.dumps(
                    {
                        "mode": opt.recovery,
                        "cache": len(node.cache),
                        "missing": len(node.wanted),
                        "routes": len(node.routes),
                        "stats": node.stats,
                    }
                ),
                flush=True,
            )
        elif line == "/status":
            print(
                json.dumps(
                    dict(
                        snapshot(node, now),
                        root=node.root,
                        peers=len(node.peers),
                        width=node.width.width,
                        stats=node.stats,
                    )
                ),
                flush=True,
            )
        elif line.startswith(("/send ", "/urgent ")):
            msg = line.split(" ", 1)[1]
            try:
                check_size(opt, seal(node.codec.text, opt.name, msg, 0))
            except ValueError as e:
                print(e, file=sys.stderr)
                continue
            node.hot.append(now)
            if line.startswith("/urgent "):
                urgent = msg
            elif pending:
                print("Already waiting for a turn. Message rejected.", file=sys.stderr)
            else:
                pending = (msg, None, None)
        elif line:
            print(
                "Use /send TEXT, /urgent TEXT, /code WORD, /status or /quit",
                file=sys.stderr,
            )
        now = ms()
        if pending:
            msg, plan, due = pending
            timing = (active, node.slot)
            if timing != plan:
                delay = node.wait(now)
                due = now + (secrets.randbelow(3001) if delay is None else delay)
                pending = msg, timing, due
        if urgent or (pending and now >= pending[2]):
            frame = seal(
                node.codec.text, opt.name, urgent or pending[0], int(time.time())
            )
            if submit(port, frame):
                node.remember(frame[2:], ms(), True)
                if isinstance(node, Recovery):
                    node.last_data = ms()
                print("queued", flush=True)
            if urgent:
                urgent = None
            else:
                pending = None
        else:
            frame = (
                None
                if getattr(opt, "recovery", None) == "idle"
                and now - getattr(node, "last_data", 0) < 9000
                else node.tick(now)
            )
            if frame:
                if frame[0] == 0x1A:
                    save(opt.state, node.state)
                submit(port, frame)
        time.sleep(0.03)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("device")
    for arg in ("key", "coord-key", "state", "schedule"):
        parser.add_argument("--" + arg, type=Path, required=arg != "schedule")
    parser.add_argument("--name", required=True)
    size_options(parser)
    parser.add_argument("--echo-guard", action="store_true")
    parser.add_argument(
        "--recovery",
        choices=("requests", "idle", "parity"),
        help="Experimental asynchronous recovery instead of TDMA",
    )
    opt = parser.parse_args()
    if opt.recovery and opt.schedule:
        parser.error("Recovery uses asynchronous sending and cannot export turns")
    paths = [
        opt.key,
        opt.coord_key,
        opt.state,
        opt.state.with_name(opt.state.name + ".lock"),
    ]
    if opt.schedule:
        paths.append(opt.schedule)
    if len({p.resolve() for p in paths}) != len(paths):
        parser.error("Use distinct paths")
    if opt.schedule and opt.schedule.exists():
        old = json.loads(opt.schedule.read_text())
        if not isinstance(old, dict) or set(old) != {
            "boot",
            "sample_ms",
            "offset",
            "slot",
        }:
            parser.error("Schedule output path already in use")
    codec = Codec(
        bytes.fromhex(opt.coord_key.read_text()), bytes.fromhex(opt.key.read_text())
    )
    lines = queue.Queue(16)

    def read():
        for line in sys.stdin:
            lines.put(line.strip())

    with paths[3].open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if not opt.state.exists():
            save(
                opt.state,
                {"id": secrets.randbelow(2**32 - 1) + 1, "seq": 0, "high": {}},
            )
        state = json.loads(opt.state.read_text())
        if opt.recovery:
            node = Recovery(
                codec,
                state,
                ms(),
                secrets.SystemRandom(),
                parity=opt.recovery == "parity",
            )
        else:
            node = Node(codec, state, ms(), secrets.SystemRandom())
        threading.Thread(target=read, daemon=True).start()
        with serial.Serial(
            opt.device, 115200, timeout=0.25, write_timeout=2, exclusive=True
        ) as port:
            try:
                run(port, opt, node, lines)
            finally:
                if opt.schedule:
                    opt.schedule.unlink(missing_ok=True)
                command(port, "off")


if __name__ == "__main__":
    main()
