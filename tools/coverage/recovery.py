"""Opt-in, one-hop group recovery. No global clock or public relay changes."""

import collections
import hmac
import struct

from Crypto.Cipher import AES

from roof import channel
from tdma import HEADER, Node

# 48 bytes of authenticated application data including the 3 byte header.
META = struct.Struct("<BIQ")
OFFER, REQUEST, PARITY = 0x51, 0x52, 0x53
IDS = struct.Struct("<4Q")
PAIR = struct.Struct("<QQ16s")
ASK = struct.Struct("<IQ20x")
WORDS = {
    "ok": "OK",
    "help": "HELP",
    "water": "WATER?",
    "food": "FOOD?",
    "medic": "MEDIC",
    "fire": "FIRE",
    "leave": "LEAVE",
    "safe": "SAFE",
    "power": "POWER?",
    "here": "HERE",
}


def phrase(line):
    if not line.startswith("/code "):
        return line
    key = line[6:].strip().lower()
    if key not in WORDS:
        raise ValueError("Codes are " + ", ".join(WORDS))
    return "/send " + WORDS[key]


def xor(a, b):
    return bytes(x ^ y for x, y in zip(a, b, strict=True))


class Recovery(Node):
    def __init__(self, *args, parity=False, paths=True, **kwargs):
        super().__init__(*args, **kwargs)
        self.parity = parity
        self.paths = paths
        self.next_offer = self.boot + self.rng.randrange(3000, 12000)
        self.announced = {}
        self.routes = {}
        self.offers = {}
        self.last_request = {}
        self.pending_parity = collections.deque(maxlen=16)
        self.paired = set()
        self.stats = collections.Counter()

    def wait(self, now):
        return None

    def pack(self, kind, payload):
        self.state["seq"] += 1
        data = HEADER + META.pack(kind, self.id, self.state["seq"]) + payload
        assert len(data) == 48
        data += hmac.digest(self.codec.mac, data, "sha256")[:16]
        enc = AES.new(self.codec.aes, AES.MODE_ECB).encrypt(data)
        return (
            b"\x1a\0"
            + self.codec.tag
            + hmac.digest(self.codec.aes, enc, "sha256")[:2]
            + enc
        )

    def unpack(self, frame):
        if len(frame) != 69 or frame[:3] != b"\x1a\0" + self.codec.tag:
            return
        if not hmac.compare_digest(
            hmac.digest(self.codec.aes, frame[5:], "sha256")[:2], frame[3:5]
        ):
            return
        data = AES.new(self.codec.aes, AES.MODE_ECB).decrypt(frame[5:])
        if data[:3] != HEADER or not hmac.compare_digest(
            hmac.digest(self.codec.mac, data[:48], "sha256")[:16], data[48:]
        ):
            return
        kind, peer, seq = META.unpack(data[3:16])
        if kind not in (OFFER, REQUEST, PARITY) or peer in (0, self.id):
            return
        high = self.state["high"]
        key = str(peer)
        if seq <= high.get(key, 0) or (key not in high and len(high) >= 128):
            return
        high[key] = seq
        return kind, peer, data[16:48]

    def prune(self, now):
        super().prune(now)
        self.routes = {i: v for i, v in self.routes.items() if v[0] > now}
        self.announced = {r: t for r, t in self.announced.items() if t > now}
        self.offers = {r: v for r, v in self.offers.items() if r in self.wanted}
        self.last_request = {
            r: v for r, v in self.last_request.items() if r in self.wanted
        }
        self.paired.intersection_update(self.cache)
        while self.pending_parity and self.pending_parity[0][0] <= now:
            self.pending_parity.popleft()

    def decode_pair(self, payload, now):
        a, b, block = PAIR.unpack(payload)
        if a == b or (a in self.cache) == (b in self.cache):
            return
        if b in self.cache:
            a, b = b, a
        if len(self.cache[a][1]) != 19:
            return
        enc = xor(self.cache[a][1][3:], block)
        key = self.codec.text
        data = channel(key) + hmac.digest(key, enc, "sha256")[:2] + enc
        if self.codec.digest(data) == b and self.remember(data, now, None):
            self.stats["fec"] += 1
            return data

    def recover_pending(self, now):
        self.prune(now)
        for item in list(self.pending_parity):
            data = self.decode_pair(item[1], now)
            if data:
                self.pending_parity.remove(item)
                yield data

    def receive(self, frame, now):
        self.prune(now)
        if frame[:2] == b"\x16\0":
            data = frame[2:]
            ref = self.codec.digest(data)
            if ref in self.wanted and self.remember(data, now, None):
                self.stats["repaired"] += 1
                if ref in self.last_request:
                    # A useful request path, not authenticated proof of the transmitter.
                    peer = self.last_request[ref]
                    self.routes[peer] = (
                        now + 300000,
                        min(5, self.routes.get(peer, (0, 0))[1] + 1),
                    )
                return data
            return
        record = self.unpack(frame)
        if not record:
            return
        kind, peer, body = record
        if kind == PARITY and self.parity:
            a, b, _ = PAIR.unpack(body)
            if a not in self.cache and b not in self.cache:
                self.pending_parity.append((now + 60000, body))
            return self.decode_pair(body, now)
        if kind == OFFER:
            for ref in IDS.unpack(body):
                if not ref:
                    continue
                if ref in self.cache:
                    self.announced[ref] = now + 90000
                    continue
                if ref not in self.wanted and len(self.wanted) < 16:
                    self.wanted[ref] = (
                        now + 60000,
                        peer,
                        now + self.rng.randrange(800, 4400),
                        0,
                    )
                    self.stats["missing"] += 1
                if ref in self.wanted:
                    self.offers.setdefault(ref, set()).add(peer)
        if kind == REQUEST:
            target, ref = ASK.unpack(body)
            if target == self.id and ref in self.cache and ref not in self.replied:
                self.responses.append((ref, now))
                self.replied[ref] = (now + 8000,)
            if ref in self.wanted:
                exp, p, due, c = self.wanted[ref]
                self.wanted[ref] = (exp, p, max(due, now + 3500), c)

    def tick(self, now):
        self.prune(now)
        if len(self.sent) >= 6:
            return
        while self.responses:
            ref, t = self.responses.popleft()
            if ref in self.cache and now - t < 4000:
                self.sent.append(now)
                self.stats["answers"] += 1
                return b"\x16\0" + self.cache[ref][1]
        for ref, (expiry, peer, due, count) in self.wanted.items():
            if now < due or count >= 2:
                continue
            choices = sorted(self.offers[ref])
            if self.paths:
                if count and len(choices) > 1:
                    choices.remove(self.last_request[ref])
                peer = max(choices, key=lambda p: self.routes.get(p, (0, 0))[1])
            self.wanted[ref] = (
                expiry,
                peer,
                now + self.rng.randrange(9000, 16000),
                count + 1,
            )
            self.last_request[ref] = peer
            self.sent.append(now)
            self.stats["requests"] += 1
            return self.pack(REQUEST, ASK.pack(peer, ref))
        if now < self.next_offer:
            return
        self.next_offer = now + self.rng.randrange(13000, 24000)
        eligible = [
            r
            for r, (t, d, origin) in self.cache.items()
            if origin is not None and now - t < 60000 and r not in self.announced
        ]
        if not eligible:
            return
        if self.parity:
            pair = [
                r
                for r in eligible
                if r not in self.paired and len(self.cache[r][1]) == 19
            ]
            if len(pair) >= 2:
                a, b = pair[:2]
                self.paired.update((a, b))
                self.sent.append(now)
                self.stats["parity"] += 1
                return self.pack(
                    PARITY,
                    PAIR.pack(a, b, xor(self.cache[a][1][3:], self.cache[b][1][3:])),
                )
        refs = eligible[:4]
        for r in refs:
            self.announced[r] = now + 90000
        self.sent.append(now)
        self.stats["offers"] += 1
        return self.pack(OFFER, IDS.pack(*(refs + [0] * (4 - len(refs)))))
