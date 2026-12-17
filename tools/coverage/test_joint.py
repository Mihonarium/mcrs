import json
import random
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from joint_summary import combine, score
from recovery import Recovery, phrase
from roof import seal
from survey import parse, probe
from tdma import Codec
from weak_sites import report


def node(i):
    return Recovery(
        Codec(bytes(32), bytes(16)),
        {"id": i, "seq": 0, "high": {}},
        0,
        random.Random(i),
        parity=True,
    )


def msg(i):
    return seal(bytes(16), "A", "OK", i)[2:]


class Trials(unittest.TestCase):
    def test_request(self):
        a, b = node(1), node(2)
        a.remember(msg(1), 0, True)
        a.next_offer = 1
        offer = a.tick(1)
        for i in range(len(offer)):
            corrupt = bytearray(offer)
            corrupt[i] ^= 1
            b.receive(bytes(corrupt), 2)
        self.assertFalse(b.wanted)
        b.receive(offer, 3)
        req = b.tick(5000)
        a.receive(req, 5001)
        reply = a.tick(5002)
        self.assertEqual(b.receive(reply, 5003), msg(1))
        self.assertIn(1, b.routes)
        b.receive(offer, 5004)
        self.assertFalse(b.wanted)
        b.prune(310000)
        self.assertFalse(b.routes)
        self.assertIsNone(node(3).receive(reply, 5004))

    def test_parity(self):
        a, b, c = node(1), node(2), node(3)
        for i in [1, 2]:
            a.remember(msg(i), 0)
        a.next_offer = 1
        parity = a.tick(1)
        b.remember(msg(2), 1)
        self.assertEqual(b.receive(parity, 2), msg(1))
        self.assertIsNone(c.receive(parity, 2))
        c.remember(msg(1), 3)
        self.assertEqual(list(c.recover_pending(4)), [msg(2)])
        self.assertFalse(list(c.recover_pending(5)))

    def test_limit(self):
        a = node(1)
        for i in range(7):
            a.remember(msg(i), 0)
            a.next_offer = 0
            self.assertEqual(a.tick(i) is None, i == 6)
        self.assertEqual(phrase("/code safe"), "/send SAFE")
        with self.assertRaises(ValueError):
            phrase("/code missing")

    def test_probe(self):
        key = bytes(16)
        frame = probe(key, 9, "a" * 16).hex()
        self.assertEqual(parse(key, "sample -90 -5 0 " + frame)["snr"], -1.25)
        self.assertIsNone(parse(key, "sample -90 -5 1 " + frame))

    def test_survey(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "log"
            rows = [{"kind": "queued", "site": 1, "time": 5, "tag": "a"}]
            rows.extend(
                {
                    "kind": "meter",
                    "site": 2,
                    "time": t,
                    "drops": 0,
                    "uptime": t,
                    "noise": -100,
                }
                for t in range(0, 21, 5)
            )

            def results():
                path.write_text("".join(json.dumps(r) + "\n" for r in rows))
                return list(report([path]))

            self.assertEqual(results()[0][4], 0)
            self.assertEqual(results()[1][4], "unknown")
            rows.append(
                {
                    "kind": "received",
                    "site": 2,
                    "src": 1,
                    "time": 6,
                    "tag": "a",
                    "rssi": -110,
                    "snr": -3,
                }
            )
            self.assertEqual(results()[0][4], 1)
            rows[3]["drops"] = 1
            self.assertEqual(results()[0][4], "unknown")

    def test_deadlines(self):
        r = {"n": 2, "case": "x", "seed": 1, "heard": [{"1": 100}, {}]}
        hits = combine(r, dict(r, heard=[{"1": 99}, {"0": 101}]))
        self.assertEqual(score(2, hits, 99), [0.5, 0.5, 0])

    def test_advice(self):
        from policy import advise

        row = {
            "n": 4,
            "case": "x",
            "seed": 1,
            "links": [],
            "threshold": -120,
            "heard": [{} for _ in range(4)],
        }
        self.assertEqual(
            advise(row, row), {"active": [0, 1, 2, 3], "power": [22] * 4, "sf": 7}
        )
        row["links"] = [[i, j, -90, 2] for i in range(4) for j in range(4) if i != j]
        slow = dict(row, heard=[{str(i): 100 for i in range(4)} for _ in range(4)])
        advice = advise(row, slow)
        self.assertEqual(advice["power"], [14] * 4)
        self.assertEqual(advice["sf"], 8)
        self.assertEqual(len(advice["active"]), 2)
