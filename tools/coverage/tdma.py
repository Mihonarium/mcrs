"""Optional local TDMA over MeshCore zero-hop group data. Times in milliseconds."""

import collections
import hmac
import secrets
import statistics
import struct
from typing import NamedTuple

from Crypto.Cipher import AES

from roof import channel, unseal

SLOT = 5000
COUNT = 32
CYCLE = SLOT * COUNT
LEASE = 540000
HOLD = 420000
HELLO, ASK, ANSWER, NEED = range(0x31, 0x35)
NONE = 255
# Little-endian MeshCore developer datagram, 45 bytes plus 16-byte tag.
BODY = struct.Struct("<BIQIBBIIQqH")
HEADER = b"\xff\xff\x3d"


class Record(NamedTuple):
    kind: int
    node: int
    serial: int
    root: int
    depth: int
    slot: int
    occupied: int
    target: int
    ref: int
    stamp: int
    aux: int


class Codec:
    def __init__(self, secret, text_key):
        if len(secret) != 32 or len(text_key) != 16:
            raise ValueError(
                "Use a separate 32-byte coordination secret and 16-byte channel key"
            )

        def derive(label):
            return hmac.digest(secret, b"mcrs-tdma-v1/" + label + text_key, "sha256")

        self.aes = derive(b"channel")[:16]
        self.mac = derive(b"authentication")
        self.tag = channel(self.aes)
        self.text = text_key

    def pack(self, r):
        plain = HEADER + BODY.pack(*r)
        plain += hmac.digest(self.mac, plain, "sha256")[:16]
        enc = AES.new(self.aes, AES.MODE_ECB).encrypt(plain)
        return b"\x1a\0" + self.tag + hmac.digest(self.aes, enc, "sha256")[:2] + enc

    def unpack(self, frame):
        if len(frame) != 69 or frame[:3] != b"\x1a\0" + self.tag:
            return None
        if not hmac.compare_digest(
            frame[3:5], hmac.digest(self.aes, frame[5:], "sha256")[:2]
        ):
            return None
        plain = AES.new(self.aes, AES.MODE_ECB).decrypt(frame[5:])
        if plain[:3] != HEADER or not hmac.compare_digest(
            plain[-16:], hmac.digest(self.mac, plain[:-16], "sha256")[:16]
        ):
            return None
        r = Record(*BODY.unpack(plain[3:-16]))
        if r.kind not in (HELLO, ASK, ANSWER, NEED) or not r.node or not r.serial:
            return None
        if r.slot != NONE and r.slot >= COUNT:
            return None
        if (
            not 0 < r.root <= r.node
            or r.depth > 8
            or (r.depth == 0) != (r.node == r.root)
        ):
            return None
        return r

    def digest(self, data):
        return int.from_bytes(
            hmac.digest(self.mac, b"text" + data, "sha256")[:8], "little"
        )


def phase(delta):
    return (delta + CYCLE // 2) % CYCLE - CYCLE // 2


class Window:
    def __init__(self):
        self.width = 1000
        self.previous = None
        self.votes = 0
        self.candidate = None

    def sample(self, reading, demand):
        old, self.previous = self.previous, reading
        if old is None:
            return
        uptime, tx, rx, q = reading
        dt = uptime - old[0]
        if not 10000 <= dt <= 60000 or tx < old[1] or rx < old[2]:
            self.width = 1000
            self.votes = 0
            return
        busy = (tx - old[1] + rx - old[2]) / dt
        # Preserve forwarding capacity if relays are saturated. Respond to
        # missed check-ins or local demand only with headroom.
        want = 750 if q >= 4 or busy > 0.65 else 1250 if demand >= 2 else 1000
        self.votes = self.votes + 1 if want == self.candidate else 1
        self.candidate = want
        if self.votes >= 2:
            self.width = want


class Node:
    def __init__(self, codec, state, now, rng, nonce=secrets.randbits):
        self.codec = codec
        self.state = state
        self.id = state["id"]
        self.rng = rng
        self.nonce = nonce
        self.peers = {}
        self.root = self.id
        self.depth = 0
        self.offset = 0
        self.parent = None
        self.last_sample = None
        self.samples = collections.deque(maxlen=3)
        self.good = None
        self.slot = self.id % COUNT
        self.last_hello = now - 45000
        self.next_hello = now + rng.randrange(1000, 30001)
        self.next_sync = now
        self.slow_replies = 0
        self.challenge = None
        self.responses = collections.deque(maxlen=8)
        self.sent = collections.deque()
        self.cache = collections.OrderedDict()
        self.wanted = {}
        self.replied = {}
        self.hot = collections.deque(maxlen=32)
        self.width = Window()
        self.stats = collections.Counter()
        self.boot = now
        self.last_change = now

    def prune(self, now):
        self.peers = {k: v for k, v in self.peers.items() if now - v[0] < LEASE}
        for d in (self.replied, self.wanted):
            for k in list(d):
                if now >= d[k][0]:
                    del d[k]
        while self.cache and now - next(iter(self.cache.values()))[0] > 600000:
            self.cache.popitem(last=False)
        while self.sent and now - self.sent[0] >= 60000:
            self.sent.popleft()
        while self.hot and now - self.hot[0] > 60000:
            self.hot.popleft()

    def remember(self, data, now, origin=False):
        if not 19 <= len(data) <= 67 or unseal(self.codec.text, data) is None:
            return False
        ref = self.codec.digest(data)
        if ref in self.cache:
            return False
        self.cache[ref] = (now, data, origin)
        if origin:
            self.next_hello = min(
                self.next_hello,
                max(self.last_hello + 45000, now + self.rng.randrange(8000, 15000)),
            )
        if len(self.cache) > 96:
            self.cache.popitem(last=False)
        self.wanted.pop(ref, None)
        return True

    def aligned(self, now):
        if not self.peers or now - self.boot < 30000:
            return False
        if self.parent is None:
            return self.root == self.id
        return (
            self.good is not None
            and now - self.good < HOLD
            and self.parent in self.peers
        )

    def choose(self, now, conflict=False):
        taken = {r.slot for _, r in self.peers.values() if r.slot != NONE}
        if (
            not conflict
            and self.slot != NONE
            and not any(
                r.slot == self.slot and r.node < self.id for _, r in self.peers.values()
            )
        ):
            return
        mask = 0
        for _, r in self.peers.values():
            mask |= r.occupied
        free = [s for s in range(COUNT) if s not in taken and not (mask >> s) & 1]
        slot = self.rng.choice(free) if free else NONE
        if slot != self.slot:
            self.last_change = now
            self.next_hello = min(
                self.next_hello, now + self.rng.randrange(2000, 20000)
            )
            self.stats["changes"] += 1
        self.slot = slot

    def elect(self, now):
        # Advertise a root only after measuring its path. Equal root and
        # depth break ties by stable identity to avoid oscillation.
        options = [(self.id, 0, self.id)]
        for t, r in self.peers.values():
            if (
                r.root < self.id
                and r.depth < 8
                and (r.root != self.root or r.depth < self.depth or self.parent is None)
            ):
                options.append((r.root, r.depth + 1, r.node))
        root, depth, parent = min(options)
        if parent == self.id:
            parent = None
        if (root, depth, parent) != (self.root, self.depth, self.parent):
            self.root, self.depth, self.parent = root, depth, parent
            self.good = None
            self.samples.clear()
            self.challenge = None
            self.next_sync = now + self.rng.randrange(2000, 25000)
            self.slow_replies = 0
            self.last_change = now

    def clock(self, r, now):
        if not self.challenge:
            return
        token, start = self.challenge
        if (
            r.node != self.parent
            or r.ref != token
            or r.target != self.id
            or r.root != self.root
        ):
            return
        self.challenge = None
        rtt = now - start - r.aux
        if not 100 <= rtt <= 850 or r.aux > 1000 or now - start > 1800:
            self.stats["slow"] += 1
            self.slow_replies += 1
            return
        # Four timestamps. Sender and receiver use equal-sized frames.
        estimate = phase(r.stamp + rtt // 2 - now)
        if self.samples and abs(phase(estimate - self.samples[-1])) > 90:
            self.samples.clear()
        if self.last_sample is None or now - self.last_sample > HOLD:
            self.samples.clear()
        self.last_sample = now
        self.samples.append(estimate)
        if len(self.samples) < 2:
            return
        shift = phase(
            estimate
            + round(statistics.median(phase(s - estimate) for s in self.samples))
            - self.offset
        )
        if self.good is not None and now - self.good < HOLD and abs(shift) > 150:
            self.stats["jump"] += 1
            return
        self.offset = phase(self.offset + shift)
        self.good = now
        self.slow_replies = 0
        self.stats["sync"] += 1
        # Reduce contention for time replies at a busy root.
        interval = (210000, 255001) if len(self.peers) >= 10 else (120000, 165001)
        self.next_sync = now + self.rng.randrange(*interval)

    def receive(self, frame, now):
        self.prune(now)
        if frame[:2] == b"\x16\0":
            data = frame[2:]
            key = self.codec.digest(data)
            if key in self.wanted and self.remember(data, now, None):
                self.stats["repaired"] += 1
                return data
            return None
        r = self.codec.unpack(frame)
        if not r or r.node == self.id:
            return None
        key = str(r.node)
        high = self.state["high"]
        if r.serial <= high.get(key, 0) or (key not in high and len(high) >= 128):
            return None
        high[key] = r.serial
        self.peers[r.node] = (now, r)
        self.choose(now, r.kind == HELLO and r.target == self.id and r.aux == self.slot)
        self.elect(now)
        if (
            r.kind == HELLO
            and r.ref
            and r.ref not in self.cache
            and r.ref not in self.wanted
            and len(self.wanted) < 16
        ):
            self.wanted[r.ref] = (
                now + 90000,
                r.node,
                now + self.rng.randrange(1500, 7501),
                0,
            )
            self.hot.append(now)
        if r.kind == ANSWER:
            self.clock(r, now)
        if r.kind == ASK and r.target == self.id and self.aligned(now):
            self.responses.append((ANSWER, r.node, r.ref, now))
        if r.kind == NEED:
            if (
                r.target == self.id
                and r.ref in self.cache
                and r.ref not in self.replied
            ):
                self.replied[r.ref] = (now + 30000,)
                self.responses.append((NEED, r.node, r.ref, now))
            if r.ref in self.wanted:
                until, peer, due, count = self.wanted[r.ref]
                self.wanted[r.ref] = (until, peer, max(due, now + 8000), count)
        return None

    def make(self, kind, now, target=0, ref=0, aux=0):
        self.state["seq"] += 1
        mask = 0
        for _, r in self.peers.values():
            if r.slot != NONE:
                mask |= 1 << r.slot
        root, depth = (self.root, self.depth) if self.aligned(now) else (self.id, 0)
        return self.codec.pack(
            Record(
                kind,
                self.id,
                self.state["seq"],
                root,
                depth,
                self.slot,
                mask,
                target,
                ref,
                now + self.offset,
                aux,
            )
        )

    def hello(self, now):
        self.last_hello = now
        self.next_hello = now + self.rng.randrange(130000, 170001)
        owners = {}
        conflicts = []
        for _, r in self.peers.values():
            if r.slot == NONE:
                continue
            if r.slot in owners:
                conflicts.append((max(r.node, owners[r.slot]), r.slot))
            owners[r.slot] = min(r.node, owners.get(r.slot, r.node))
        target, slot = self.rng.choice(conflicts) if conflicts else (0, 0)
        # Advertise recent local messages first. Never advertise plaintext.
        options = [k for k, (_, _, local) in self.cache.items() if local][-4:] or [
            k for k, (_, _, local) in self.cache.items() if local is False
        ][-4:]
        ref = (
            options[-1]
            if options and now - self.cache[options[-1]][0] < 45000
            else self.rng.choice(options)
            if options
            else 0
        )
        return self.make(HELLO, now, target, ref, slot)

    def tick(self, now):
        self.prune(now)
        self.elect(now)
        self.choose(now)
        if len(self.sent) >= 6:
            return None
        while self.responses:
            kind, target, ref, then = self.responses.popleft()
            if kind == ANSWER and now - then <= 1000 and self.aligned(now):
                self.sent.append(now)
                return self.make(ANSWER, now, target, ref, now - then)
            if kind == NEED and ref in self.cache and now - then <= 6000:
                self.sent.append(now)
                return b"\x16\0" + self.cache[ref][1]
        # Keep routine control traffic outside the reserved access period.
        if (now + self.offset) % SLOT < 1300 or (now + self.offset) % SLOT > 4500:
            return None
        if now >= self.next_hello:
            self.sent.append(now)
            return self.hello(now)
        if self.parent is not None and now >= self.next_sync:
            token = self.nonce(64)
            self.challenge = (token, now)
            # Back off if repeated replies exceed the timing bound.
            interval = (60000, 105001) if self.slow_replies >= 4 else (18000, 40000)
            self.next_sync = now + self.rng.randrange(*interval)
            self.sent.append(now)
            return self.make(ASK, now, self.parent, token)
        for ref, (until, peer, due, count) in self.wanted.items():
            if count < 2 and now >= due:
                self.wanted[ref] = (
                    until,
                    peer,
                    now + self.rng.randrange(15000, 30000),
                    count + 1,
                )
                self.sent.append(now)
                return self.make(NEED, now, peer, ref)
        return None

    def wait(self, now):
        if not self.aligned(now) or self.slot == NONE or now - self.last_change < 10000:
            return None
        return (self.slot * SLOT + 150 - now - self.offset) % CYCLE
