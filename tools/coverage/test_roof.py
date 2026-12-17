import tempfile
import time
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import AsyncMock

from meshcore import EventType
from meshcore.commands.contact import ContactCommands
from meshcore.events import Event

import checkin
import pacing
import paths
import roof
from calibrate import backbone
from test_tools import Radio


class TestRoof(unittest.IsolatedAsyncioTestCase):
    def test_reference(self):
        key = bytes(range(16))
        frame = roof.seal(key, "Alice", "Checking in", 1234)
        self.assertEqual(
            frame.hex(),
            "1500be3621840546ae5d478cc7190a5b3709105e4088e9beee0b55bae2bc1a20d320917b05",
        )
        self.assertEqual(roof.unseal(key, frame[2:]), (1234, "Alice: Checking in"))
        self.assertIsNone(roof.unseal(key, frame[2:-1] + b"a"))
        self.assertIsNone(roof.unseal(key, frame[2:-1]))
        with self.assertRaises(ValueError):
            roof.seal(key, "x", "🌲" * 16, 0)

    def test_scheduled(self):
        args = SimpleNamespace(turn="2/4", jitter=0)
        self.assertAlmostEqual(pacing.delay(args, 9), 1.1)
        self.assertAlmostEqual(pacing.delay(args, 12), 18.1)
        args.turn = "4/4"
        with self.assertRaises(ValueError):
            pacing.delay(args, 0)

    def test_backbone(self):
        full = {i: ({3, 4, 5} if i < 3 else {0, 1, 2}) for i in range(6)}
        self.assertEqual(len(backbone(3, full)), 1)
        full[0] = {3}
        self.assertNotIn(3, backbone(3, full))
        full[0] = set()
        self.assertFalse(backbone(3, full))

    def test_disjoint(self):
        r = paths.Routes(Path("unused-test-route-file"))
        for p in ("1:01", "2:0103", "2:0405"):
            r.learn("a", p)
        r.used["a"] = ["1:01"]
        self.assertEqual(r.choose("a", time.time()), "2:0405")
        self.assertIsNone(r.choose("a", time.time() + paths.TTL + 1))
        for p in ("0:ab", "2:ab", "3:ff", "1:xx", "1:" + "12" * 64):
            with self.assertRaises(ValueError):
                paths.split(p)

    async def test_switch_and_flood(self):
        key = "ab" * 32
        radio = Radio([key])
        c = radio.contacts[key]
        c.update(
            out_path_len=1,
            out_path_hash_mode=0,
            out_path="01",
            flags=0,
            type=1,
            adv_name="A",
            last_advert=10,
            adv_lat=0,
            adv_lon=0,
        )
        cmd = ContactCommands.__new__(ContactCommands)
        cmd._get_contact_by_prefix = lambda k: c
        cmd.send = AsyncMock(return_value=Event(EventType.OK, {}))
        radio.commands.change_contact_path = cmd.change_contact_path
        radio.commands.reset_path = cmd.reset_path
        radio.commands.get_contacts = AsyncMock(
            return_value=Event(EventType.CONTACTS, {})
        )
        with tempfile.TemporaryDirectory() as d:
            file = Path(d) / "routes.json"
            r = paths.Routes(file)
            r.learn(key, "2:abcd1234")
            radio.answer = lambda code, pkt: (
                radio.ack(code) if len(radio.packets) == 3 else None
            )
            ok = await checkin.deliver(
                radio, checkin.plan({"A": key}, "Hello"), 3, 0, 0, routes=r
            )
            self.assertTrue(ok)
            self.assertEqual(r.used[key], ["1:01", "2:abcd1234", None])
            frames = [call.args[0] for call in cmd.send.await_args_list]
            self.assertEqual(frames[0][35:40], bytes.fromhex("42abcd1234"))
            self.assertEqual(frames[1], b"\x0d" + bytes.fromhex(key))
            self.assertEqual(paths.Routes(file).data[key]["2:abcd1234"]["miss"], 1)
            self.assertEqual(file.stat().st_mode & 0o777, 0o600)

    async def test_early_ack(self):
        key = "01" * 32
        radio = Radio([key])
        radio.contacts[key].update(out_path_len=0, out_path_hash_mode=0, out_path="")
        radio.commands.get_contacts = AsyncMock(
            return_value=Event(EventType.CONTACTS, {})
        )
        radio.answer = lambda code, pkt: radio.ack(code)
        with tempfile.TemporaryDirectory() as d:
            r = paths.Routes(Path(d) / "paths.json")
            self.assertTrue(
                await checkin.deliver(
                    radio, checkin.plan({"one": key}, "Hello"), 2, 0, 0, routes=r
                )
            )
            self.assertEqual(r.data[key]["1:"]["ok"], 1)
            self.assertFalse(r.pending)

    async def test_channel_echo(self):
        import channel

        key = bytes(range(16))
        opts = SimpleNamespace(jitter=0, turn=None, retry=True, short=True)
        r = Radio([])
        r.self_info = {"name": "Alice"}
        r.commands.get_channel = AsyncMock(
            return_value=Event(
                EventType.CHANNEL_INFO,
                {"channel_idx": 1, "channel_name": "Test", "channel_secret": key},
            )
        )

        async def send(index, text, timestamp):
            frame = roof.seal(key, "Alice", text, timestamp)[2:]
            for raw in (b"", b"\x15\0" + frame, b"\x14\0", b"\x15\x41xx" + frame):
                r.handlers[EventType.RX_LOG_DATA](
                    Event(EventType.RX_LOG_DATA, {"payload": raw.hex()})
                )
            return Event(EventType.OK, {})

        r.commands.send_chan_msg = AsyncMock(side_effect=send)
        self.assertTrue(await channel.broadcast(r, 1, "Checking in", opts, 0))
        self.assertEqual(r.commands.send_chan_msg.await_count, 1)
        self.assertFalse(r.handlers)
        r.commands.send_chan_msg = AsyncMock(return_value=Event(EventType.OK, {}))
        self.assertFalse(await channel.broadcast(r, 1, "Checking in", opts, 0))
        self.assertEqual(r.commands.send_chan_msg.await_count, 2)

    def test_protect_existing_file(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "roster.json"
            p.write_text('{"friend":"abc"}')
            with self.assertRaises(ValueError):
                paths.Routes(p)

    def test_serial(self):
        port = SimpleNamespace(
            write=lambda data: self.assertEqual(data, b"roof poll\r")
        )
        lines = iter([b"roof poll\r\n", b"unrelated log\r\n", b"ROOF empty\r\n"])
        port.read_until = lambda *args, **kwargs: next(lines)
        self.assertEqual(roof.command(port, "poll"), "empty")

    async def test_sample(self):
        key = "ab" * 32
        radio = Radio([key])
        result = {
            "pubkey_pre": "123456abcdef",
            "out_path_len": 2,
            "out_path_hash_len": 2,
            "out_path": "11220300",
        }
        radio.commands.send_path_discovery_sync = AsyncMock(
            return_value=Event(EventType.PATH_RESPONSE, result)
        )
        with tempfile.TemporaryDirectory() as d:
            r = paths.Routes(Path(d) / "routes.json")
            self.assertFalse(await paths.sample(radio, r, key))
            self.assertFalse(r.path.exists())
            result["pubkey_pre"] = key[:12]
            self.assertTrue(await paths.sample(radio, r, key))
            self.assertEqual(
                paths.Routes(r.path).choose(key, time.time()), "2:11220300"
            )


class TestCompact(unittest.TestCase):
    def test_boundaries(self):
        for n in (16, 32, 48):
            opts = SimpleNamespace(compact=n if n < 48 else None, short=n == 48)
            text = "🔋" + "x" * (n - 12)
            frame = roof.seal(bytes(16), "A", text, 1)
            self.assertEqual(len(frame), n + 5)
            roof.check_size(opts, frame)
            with self.assertRaises(ValueError):
                roof.check_size(opts, roof.seal(bytes(16), "A", text + "x", 1))
