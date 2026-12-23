"""Offline tests. No Bluetooth connections or transport."""
from types import SimpleNamespace
from unittest import IsolatedAsyncioTestCase
from ble_admin import local_command


class AdminClient(IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.key = "b" * 64
        self.self_info = {"public_key": self.key}
        self.commands = self
        self.calls = []
        self.replies = iter([])

    async def run_cli_command(self, text):
        self.calls.append(text)
        return SimpleNamespace(payload={"text": next(self.replies)})

    async def test_pages_and_relock(self):
        self.replies = iter(["Locked", "OK 120s", "abc\n[more]", "def", "Locked"])
        result = await local_command(self, self.key, "status", lambda: "c" * 64)
        self.assertEqual(result, "abcdef")
        self.assertEqual(self.calls, ["lock", "unlock " + "c" * 64, "status", "more", "lock"])

    async def test_wrong_device(self):
        with self.assertRaises(ValueError):
            await local_command(self, "d" * 64, "status", self.fail)
        self.assertFalse(self.calls)

    async def test_failure_relocks(self):
        self.replies = iter(["Locked", "OK 120s", None, "Locked"])
        with self.assertRaises(RuntimeError):
            await local_command(self, self.key, "status", lambda: "c" * 64)
        self.assertEqual(self.calls[-1], "lock")

    async def test_unsupported_never_prompts(self):
        self.replies = iter(["Unknown command"])
        with self.assertRaises(RuntimeError):
            await local_command(self, self.key, "status", self.fail)
        self.assertEqual(self.calls, ["lock"])


class StockFrames(IsolatedAsyncioTestCase):
    async def test_reader(self):
        # Optional independent decoder. The same vectors are asserted in Rust.
        try:
            from meshcore.reader import MessageReader
        except ImportError:
            self.skipTest("Install meshcore 2.3.25 for independent frame decoding")
        reader = MessageReader(self)
        await reader.handle_rx(bytearray([0x89, 0, 4, 1, 1, 2, 3, 4, 5, 6, 7, 8,
                                          42, 43, 44, 45, 252, 12, 8]))
        self.assertEqual(self.payload["path"], [{"hash": "2a2b", "snr": -1.0},
                                               {"hash": "2c2d", "snr": 3.0},
                                               {"snr": 2.0}])
        await reader.handle_rx(bytearray(b"\x1dOK 120s"))
        self.assertEqual(self.payload, {"text": "OK 120s"})

    async def dispatch(self, event):
        self.payload = event.payload
