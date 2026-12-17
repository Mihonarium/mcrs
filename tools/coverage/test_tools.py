import io
import unittest
from types import SimpleNamespace

import checkin
from calibrate import calibrate, fit
from meshcore import EventType
from meshcore.commands.messaging import MessagingCommands
from meshcore.events import Event


class Radio:
    def __init__(self, keys):
        self.contacts = {key: {"public_key": key} for key in keys}
        self.handlers = {}
        self.packets = []
        self.commands = MessagingCommands.__new__(MessagingCommands)
        self.commands.send = self.send
        self.answer = lambda *_: None

    def subscribe(self, event, func):
        self.handlers[event] = func
        return SimpleNamespace(unsubscribe=lambda: self.handlers.pop(event))

    async def start_auto_message_fetching(self):
        pass

    async def stop_auto_message_fetching(self):
        pass

    def ack(self, code):
        self.handlers[EventType.ACK](Event(EventType.ACK, {}, {"code": code.hex()}))

    async def send(self, body, events):
        assert body[:2] == b"\x02\x00"
        self.packets.append(body)
        code = len(self.packets).to_bytes(4, "little")
        self.answer(code, body)
        return Event(EventType.MSG_SENT, {"expected_ack": code, "suggested_timeout": 0})


class Tests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.roster = {"A": "01" * 32, "B": "02" * 32}
        self.items = checkin.plan(self.roster, "Checking in")
        self.radio = Radio(self.roster.values())

    async def test_selective_retry(self):
        r = self.radio
        r.answer = lambda code, pkt: r.ack(code) if len(r.packets) != 2 else None
        self.assertTrue(await checkin.deliver(r, self.items, spacing=0, wait=0))
        a, b, c = r.packets
        self.assertNotEqual(a[13:], b[13:])
        self.assertEqual(b[3:], c[3:])
        self.assertEqual(c[2], 1)
        self.assertEqual(b[7:13], bytes.fromhex("02" * 6))
        self.assertFalse(r.handlers)

    async def test_missing(self):
        self.assertFalse(
            await checkin.deliver(self.radio, self.items, spacing=0, wait=0)
        )
        self.assertEqual(len(self.radio.packets), 4)

    async def test_ambiguous(self):
        self.radio.contacts["also"] = {"public_key": "02" * 6 + "03" * 26}
        with self.assertRaises(ValueError):
            await checkin.deliver(self.radio, self.items)
        self.assertFalse(self.radio.packets)

    async def test_late_ack(self):
        def answer(code, packet):
            if len(self.radio.packets) == 2:
                self.radio.ack(bytes([1, 0, 0, 0]))
                self.radio.ack(code)

        self.radio.answer = answer
        self.assertTrue(
            await checkin.deliver(self.radio, self.items, spacing=0, wait=0)
        )
        self.assertEqual(len(self.radio.packets), 2)

    async def test_text_reply(self):
        r = self.radio
        items = checkin.plan(self.roster, "Check", True)

        def answer(code, pkt):
            key = pkt[7:13].hex()
            r.handlers[EventType.CONTACT_MSG_RECV](
                Event(
                    EventType.CONTACT_MSG_RECV,
                    {"pubkey_prefix": key, "text": "OK " + items[key]["tag"]},
                )
            )

        r.answer = answer
        log = io.StringIO()
        self.assertTrue(await checkin.deliver(r, items, spacing=0, wait=0, archive=log))
        self.assertEqual(len(log.getvalue().splitlines()), 2)
        self.assertTrue(all(v["reply"] and not v["radio"] for v in items.values()))

    def test_graph(self):
        coords = {i: (37.86, -122.26 + i * 0.001) for i in range(4)}
        logs = [
            {"tx": a, "rx": b, "probe": str(k), "rssi": "-97" if k < 19 else ""}
            for a, b in [(0, 2), (2, 3), (3, 1)]
            for k in range(20)
        ]
        report, edges = calibrate(coords, logs, 2)
        self.assertEqual(report["uncovered_pairs"], [(1, 0)])
        self.assertEqual(report["relay_outages"][2]["lost_pairs"], [(0, 1)])
        self.assertIn("2 3 -97 -160", edges)
        self.assertEqual(
            fit([(k, -100 - 30 * k) for k in range(5)])["loss_exponent"], 3
        )
        with self.assertRaises(ValueError):
            calibrate(coords, logs + logs, 2)

    def test_matched(self):
        logs = [
            {"tx": 0, "rx": b, "probe": str(k), "rssi": "-95" if k == b else ""}
            for b in [2, 3]
            for k in range(4)
        ]
        report, _ = calibrate({i: (37, -122) for i in range(4)}, logs, 2)
        self.assertEqual(
            report["relay_overlap"],
            [
                {
                    "left": 2,
                    "right": 3,
                    "matched": 4,
                    "neither": 2,
                    "only_left": 1,
                    "only_right": 1,
                    "both": 0,
                }
            ],
        )

    def test_duplicate_name(self):
        with self.assertRaises(ValueError):
            checkin.unique_names([("A", "1"), ("A", "2")])
