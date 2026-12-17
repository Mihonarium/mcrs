import hmac
import json
import queue
import random
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import coordinate
import pacing
import roof
from tdma import ANSWER, ASK, HOLD, LEASE, NEED, NONE, Codec, Node, Window, phase


class TestCoord(unittest.TestCase):
    def setUp(self):
        self.c = Codec(bytes(32), bytes(16))
        self.a = self.node(1)
        self.b = self.node(33)

    def node(self, i):
        return Node(self.c, {"id": i, "seq": 0, "high": {}}, 0, random.Random(i))

    def test_auth(self):
        f = self.a.hello(40000)
        for i in range(len(f)):
            self.assertIsNone(self.c.unpack(f[:i]))
            self.assertIsNone(self.c.unpack(f[:i] + bytes([f[i] ^ 1]) + f[i + 1 :]))
        enc = f[5:-1] + bytes([f[-1] ^ 1])
        self.assertIsNone(
            self.c.unpack(f[:3] + hmac.digest(self.c.aes, enc, "sha256")[:2] + enc)
        )
        self.assertIsNone(Codec(bytes(range(32)), self.c.text).unpack(f))
        self.b.receive(f, 40000)
        restarted = Node(self.c, self.b.state, 0, random.Random())
        restarted.receive(f, 50000)
        self.assertFalse(restarted.peers)

    def test_clock(self):
        a, b = self.a, self.b
        b.receive(a.hello(40000), 87000)
        self.assertNotEqual(a.slot, b.slot)
        for t in (50000, 80000):
            b.challenge = (123, t + 47000)
            a.receive(b.make(ASK, t + 47000, a.id, 123), t + 260)
            reply = a.tick(t + 280)
            b.receive(reply, t + 47000 + 540)
        self.assertEqual(b.offset, -47000)
        self.assertEqual(phase(160000 + b.offset), -47000)
        self.assertIsNotNone(b.wait(130000))
        self.assertIsNone(b.wait(130000 + HOLD))
        b.tick(130000 + LEASE)
        self.assertIsNone(b.wait(130000 + LEASE))
        self.assertEqual(b.root, b.id)

    def test_slow_and_stale(self):
        a, b = self.a, self.b
        b.receive(a.hello(30000), 30000)
        b.challenge = (321, 40000)
        b.receive(a.make(ANSWER, 40200, b.id, 444), 40500)
        self.assertFalse(b.samples)
        b.receive(a.make(ANSWER, 40200, b.id, 321), 41500)
        self.assertEqual(b.stats["slow"], 1)
        self.assertFalse(b.samples)

    def test_hidden(self):
        a, b = self.a, self.b
        relay = self.node(2)
        for peer in (a, b):
            relay.receive(peer.hello(40000), 40000)
        b.receive(relay.hello(45000), 45000)
        self.assertNotIn(b.slot, (a.slot, relay.slot))

    def test_full(self):
        b = self.b
        for i in range(1, 33):
            b.receive(self.node(i).hello(40000), 40000)
        self.assertEqual(b.slot, NONE)
        self.assertIsNone(b.wait(50000))

    def test_repair(self):
        a, b = self.a, self.b
        data = roof.seal(self.c.text, "A", "hello", 5)[2:]
        self.assertTrue(a.remember(data, 40000, True))
        self.assertIsNone(b.receive(b"\x16\0" + data, 41000))
        b.receive(a.hello(50000), 50000)
        ref = self.c.digest(data)
        self.assertIn(ref, b.wanted)
        req = b.make(NEED, 53000, a.id, ref)
        a.receive(req, 53300)
        repair = a.tick(53310)
        self.assertEqual(repair, b"\x16\0" + data)
        self.assertEqual(b.receive(repair, 53600), data)
        self.assertIsNone(b.receive(repair, 53700))
        self.assertEqual(self.c.unpack(b.hello(55000)).ref, 0)
        a.prune(650000)
        self.assertFalse(a.cache)

    def test_limits(self):
        a = self.a
        for i in range(12):
            a.next_hello = 0
            a.tick(42000 + i)
        self.assertEqual(len(a.sent), 6)

    def test_width(self):
        w = Window()
        for i, want in enumerate([1000, 1000, 1250, 1250, 750]):
            w.sample((i * 30000, i * 200, i * 100, 5 if i >= 3 else 0), 2)
            self.assertEqual(w.width, want)
        w.sample((0, 0, 0, 0), 2)
        self.assertEqual(w.width, 1000)

    def test_usb(self):
        with tempfile.TemporaryDirectory() as d:
            opt = SimpleNamespace(
                schedule=Path(d) / "schedule",
                state=Path(d) / "state",
                echo_guard=False,
                name="A",
            )
            lines = queue.Queue()
            lines.put("/urgent check")
            lines.put("/quit")
            calls = []

            def cmd(port, s):
                calls.append(s)
                if s == "load":
                    return "load 30000 100 100 0"
                if s.startswith("send "):
                    return "queued"
                if s in ("local", "poll"):
                    return "empty"
                return "ok"

            with patch.object(coordinate, "command", cmd):
                coordinate.run(None, opt, self.a, lines)
            self.assertTrue(any(s.startswith("send 1500") for s in calls))
            self.assertIn("access off", calls)
            data = json.loads(opt.schedule.read_text())
            self.assertIsNone(pacing.scheduled(opt.schedule))
            data["slot"] = 1
            coordinate.save(opt.schedule, data)
            self.assertIsNotNone(pacing.scheduled(opt.schedule))
            data["sample_ms"] -= 50000
            coordinate.save(opt.schedule, data)
            self.assertIsNone(pacing.scheduled(opt.schedule))

    def test_cycle_boundary(self):
        a, b = self.a, self.b
        b.receive(a.hello(35000), 35000)
        for now, skew in ((40000, 79990), (60000, 80010)):
            b.challenge = (99, now - 520)
            b.receive(a.make(ANSWER, now - 260 + skew, b.id, 99), now)
        self.assertEqual(abs(b.offset), 80000)

    def test_replay_table_bound(self):
        for i in range(100, 230):
            self.b.receive(self.node(i).hello(30000), 30000)
        self.assertEqual(len(self.b.state["high"]), 128)
        self.assertEqual(len(self.b.peers), 128)

    def test_sync_refresh(self):
        b = self.b
        for i in range(1, 12):
            b.receive(self.node(i).hello(30000), 30000)
        for t in (40000, 60000):
            b.challenge = (99, t - 520)
            self.a.state["seq"] = t
            b.receive(self.a.make(ANSWER, t - 260, b.id, 99), t)
        self.assertGreaterEqual(b.next_sync, 270000)
        self.assertLessEqual(b.next_sync, 315000)

    def test_expired_sample(self):
        b = self.b
        for t in (40000, 41000 + HOLD):
            b.receive(self.a.hello(t - 1000), t - 1000)
            b.challenge = (99, t - 520)
            b.receive(self.a.make(ANSWER, t - 260, b.id, 99), t)
        self.assertIsNone(b.good)

    def test_backoff_only_after_bad_timing(self):
        a, b = self.a, self.b
        b.receive(a.hello(30000), 30000)
        b.next_hello = 300000
        for t in (42000, 82000, 122000, 162000):
            b.challenge = (1, t - 1250)
            b.receive(a.make(ANSWER, t - 300, b.id, 1), t)
            b.next_sync = t
            b.tick(t)
            if t < 162000:
                self.assertLess(b.next_sync - t, 40000)
        self.assertGreaterEqual(b.next_sync - 162000, 60000)
        for t in (190000, 220000):
            b.challenge = (1, t - 530)
            b.receive(a.make(ANSWER, t - 265, b.id, 1), t)
        self.assertEqual(b.slow_replies, 0)
        self.assertTrue(b.aligned(220000))
