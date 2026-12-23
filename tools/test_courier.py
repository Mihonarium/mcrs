import asyncio
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import AsyncMock

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from meshcore import EventType as E
from courier import Mail, ALL, parts
from courier_ble import transmit, incoming, route


class Trial(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.now = 1000
        self.keys = [Ed25519PrivateKey.generate() for _ in range(3)]
        self.roster = [k.public_key().public_bytes_raw() for k in self.keys]
        self.a, self.b, self.c = map(self.open, range(3))

    def open(self, i):
        box = Mail(self.root/str(i), self.keys[i], self.roster, bytes(32), lambda: self.now)
        self.addCleanup(box.db.close)
        return box

    def drain(self, box, dst):
        frames = []
        while job := box.next_job():
            self.assertEqual(job[1], dst)
            frames.append(job[2])
            box.finish(job[0], True)
        self.assertTrue(frames)
        return frames

    def test_offline_and_receipt_loss(self):
        self.a.send("☀"*170)
        frames = self.drain(self.a, ALL)
        self.now += 20
        self.b.receive(frames[-1], True)
        self.b.db.close()
        self.b = self.open(1)
        for frame in frames[-2::-1]:
            self.b.receive(frame, True)
        self.assertEqual(self.b.q("select claimed,seen from mail").fetchone(), (1000,1020))
        self.now += 10
        for frame in self.drain(self.b, 0):
            self.assertTrue(self.a.receive(frame, False))
        self.a.db.close()
        self.a = self.open(0)
        self.c.pull(0)
        poll, = self.drain(self.c, 0)
        self.assertTrue(self.a.receive(poll,False))
        self.assertFalse(self.a.receive(poll,False))
        for frame in self.drain(self.a, 2):
            self.c.receive(frame, False)
        self.now += 30
        self.drain(self.c, 0)  # lose receipt
        self.now += 600
        for frame in self.drain(self.a, 2):
            self.c.receive(frame,False)
        self.now += 10
        for frame in self.drain(self.c, 0):
            self.a.receive(frame, False)
        self.assertEqual(self.c.q("select text from mail").fetchall(), [("☀"*170,)])
        self.assertEqual(self.a.q("select count(*) from receipts").fetchone(), (2,))
        self.assertIsNone(self.a.next_job())

    def test_signature_and_binding(self):
        self.a.send("Hi")
        raw, = self.a.q("select signed from mail").fetchone()
        for blob in (raw[:11]+b"Ho"+raw[13:], raw[:8]+b"X"+raw[9:]):
            self.assertFalse(self.b.receive(next(parts(blob,True)), True))
        self.assertIsNone(self.b.next_job())
        with self.assertRaises(ValueError):
            Mail(self.root/"0", self.keys[0], self.roster[::-1], bytes(32))
        with self.assertRaises(ValueError):
            self.a.send("x"*513)

    def test_crash_before_ack(self):
        self.a.send("hello")
        job = self.a.next_job()
        self.a.db.close()
        self.assertEqual(self.open(0).next_job(), job)
        with unittest.mock.patch.object(self.b,"enqueue",side_effect=BufferError):
            with self.assertRaises(BufferError):
                self.b.receive(job[2],True)
        self.assertIsNone(self.b.q("select * from mail").fetchone())
        self.assertTrue(self.b.receive(job[2],True))

    def test_bridge(self):
        radio = "02"*32
        config = dict(channel=1,members=[dict(radios=[radio])])
        contacts = {radio:dict(type=1)}
        self.assertIsNone(route([radio], {**contacts,radio[:12]+"00"*26:{}}, 0))
        self.assertEqual(route(["03"*32,radio], contacts, 0),radio)
        commands = AsyncMock()
        device = SimpleNamespace(commands=commands)
        commands.send_channel_data.return_value.type = E.OK
        commands.send_msg.return_value.type = E.MSG_SENT
        commands.get_contacts.return_value = SimpleNamespace(type=E.CONTACTS,payload=contacts)
        self.a.send("x"*114)
        while job := self.a.next_job():
            self.assertTrue(asyncio.run(transmit(device,self.a,config,job)))
            chan, kind, payload = commands.send_channel_data.call_args.args
            self.assertLessEqual(len(payload),163)
            incoming(self.b, SimpleNamespace(type=E.CHANNEL_DATA_RECV,
                payload=dict(channel_idx=chan,data_type=kind,payload=payload.hex())),1)
        self.now += 10
        self.assertTrue(asyncio.run(transmit(device,self.b,config,self.b.next_job())))
        dst, text = commands.send_msg.call_args.args
        self.assertEqual(dst,radio)
        self.assertLessEqual(len(text),160)
        self.assertTrue(incoming(self.a, SimpleNamespace(type=E.CONTACT_MSG_RECV,
            payload=dict(text=text,txt_type=0)),1))

    def test_range(self):
        from ble_range import summary, measure
        from io import StringIO
        import json
        log = StringIO()
        device = AsyncMock()
        device.self_info = dict(public_key="test")
        device.commands.get_bat.side_effect = [ConnectionError(),SimpleNamespace(type=E.BATTERY,payload=dict(level=3910))]
        asyncio.run(measure("addr","test",3,log,AsyncMock(side_effect=[TimeoutError(),device,device]),0))
        stats = summary(list(map(json.loads, log.getvalue().splitlines())))
        self.assertEqual((stats["successes"],stats["max_consecutive_misses"],stats["connections"]), (1,2,3))
