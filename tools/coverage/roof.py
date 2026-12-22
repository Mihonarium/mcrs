"""Local USB channel terminal for an MCRS rooftop relay. No network listener."""

import argparse
import collections
import hashlib
import hmac
import json
import queue
import sys
import threading
import time
from pathlib import Path

import serial
from Crypto.Cipher import AES

import pacing


def channel(key):
    if len(key) != 16:
        raise ValueError("Expected a 128-bit stock channel key")
    return hashlib.sha256(key).digest()[:1]


def size_options(parser):
    group = parser.add_mutually_exclusive_group()
    group.add_argument(
        "--long-text",
        action="store_true",
        help="Allow 121 UTF-8 bytes including name. Requires extended USB firmware",
    )
    group.add_argument(
        "--short", action="store_true", help="At most 41 UTF-8 bytes of name plus text"
    )
    group.add_argument(
        "--compact",
        type=int,
        choices=(16, 32),
        help="Maximum ciphertext bytes including padding",
    )


def check_size(opts, frame):
    limit = getattr(opts, "compact", None) or (
        128
        if getattr(opts, "long_text", False)
        else 48 if getattr(opts, "short", False) else 64
    )
    if len(frame) > limit + 5:
        raise ValueError(
            f"Use at most {limit - 7} UTF-8 bytes total for name and message"
        )


def seal(key, name, message, stamp, *, extended=False):
    body = stamp.to_bytes(4, "little") + b"\0" + f"{name}: {message}".encode()
    if (
        not name.strip()
        or ":" in name
        or not message.strip()
        or len(body) > (128 if extended else 64)
        or b"\0" in body[5:]
    ):
        raise ValueError(
            f"Use a name without colons and {121 if extended else 57} bytes total for name and message"
        )
    enc = AES.new(key, AES.MODE_ECB).encrypt(
        body.ljust((len(body) + 15) // 16 * 16, b"\0")
    )
    return b"\x15\0" + channel(key) + hmac.digest(key, enc, "sha256")[:2] + enc


def unseal(key, data):
    if len(data) < 19 or data[:1] != channel(key) or (len(data) - 3) % 16:
        return None
    if not hmac.compare_digest(data[1:3], hmac.digest(key, data[3:], "sha256")[:2]):
        return None
    plain = AES.new(key, AES.MODE_ECB).decrypt(data[3:])
    if plain[4] != 0:
        return None
    return int.from_bytes(plain[:4], "little"), plain[5:].rstrip(b"\0").decode(
        errors="replace"
    )


def command(port, cmd):
    port.write(("roof " + cmd + "\r").encode("ascii"))
    end = time.monotonic() + 3
    while time.monotonic() < end:
        line = port.read_until(b"\n", size=600).strip()
        if line.startswith(b"ROOF "):
            result = line[5:].decode("ascii")
            if result in ("invalid", "full"):
                raise RuntimeError(result)
            return result
    raise TimeoutError("Missing serial response. Check the radio before retrying.")


def sync(port):
    start = time.monotonic()
    if command(port, f"access {int(time.time() * 1000) % 5000}") != "ok":
        raise RuntimeError("Clock update failed")
    if time.monotonic() - start > 0.08:
        command(port, "access off")
        raise RuntimeError("USB too slow for coordinated access")


def session(port, opts, key):
    if opts.echo_guard and command(port, "guard on") != "ok":
        raise RuntimeError("Unable to activate group echo guard")
    pending = queue.Queue(maxsize=8)
    seen = collections.deque(maxlen=128)

    def keyboard():
        for line in sys.stdin:
            if line.startswith("/send "):
                pending.put(line[6:].strip())
            elif line.strip() == "/quit":
                break
            else:
                print("Use /send TEXT or /quit", flush=True)
        pending.put(None)

    if key is not None:
        if command(port, "open " + channel(key).hex()) != "ok":
            raise RuntimeError("Channel unavailable")
        threading.Thread(target=keyboard, daemon=True).start()
        print("Listening. Type /send TEXT or /quit", flush=True)
    refresh = 0
    next_send = 0
    message = None
    last_stamp = 0
    while True:
        now = time.monotonic()
        if opts.access and now >= refresh:
            sync(port)
            refresh = now + 30
        if key is None:
            time.sleep(1)
            continue
        if message is None and not pending.empty():
            message = pending.get_nowait()
            if message is None:
                break
            next_send = now + pacing.delay(opts)
        if message is not None and now >= next_send:
            stamp = max(int(time.time()), last_stamp + 1)
            try:
                frame = seal(key, opts.name, message, stamp, extended=opts.long_text)
                check_size(opts, frame)
            except ValueError as e:
                print(e, flush=True)
            else:
                if command(port, "send " + frame.hex()) != "queued":
                    raise RuntimeError("Queue admission unknown")
                last_stamp = stamp
                print("Queued locally. Delivery unconfirmed.", flush=True)
            message = None
        response = command(port, "poll")
        if response.startswith("rx "):
            frame = bytes.fromhex(response[3:])
            if frame not in seen:
                decoded = unseal(key, frame)
                if decoded:
                    seen.append(frame)
                    print(
                        json.dumps({"timestamp": decoded[0], "text": decoded[1]}),
                        flush=True,
                    )
        elif response != "empty":
            raise RuntimeError("Unexpected poll response")
        else:
            time.sleep(0.04)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("device")
    parser.add_argument(
        "--key", type=Path, help="Local file containing a hex channel key"
    )
    parser.add_argument("--name")
    size_options(parser)
    parser.add_argument(
        "--access", action="store_true", help="Refresh synchronized listening windows"
    )
    parser.add_argument(
        "--echo-guard",
        action="store_true",
        help="Remember recent forwarded group texts for ten minutes",
    )
    pacing.add_args(parser, default=3, schedule=False)
    opts = parser.parse_args()
    if not opts.key and not opts.access and not opts.echo_guard:
        parser.error("Specify --key and --name or --access or --echo-guard")
    if opts.key and not opts.name:
        parser.error("Provide --name for the terminal")
    pacing.delay(opts)
    key = bytes.fromhex(opts.key.read_text().strip()) if opts.key else None
    if key is not None:
        channel(key)
    with serial.Serial(opts.device, 115200, timeout=0.25, write_timeout=2) as port:
        try:
            session(port, opts, key)
        except KeyboardInterrupt:
            pass
        finally:
            command(port, "off")


if __name__ == "__main__":
    main()
