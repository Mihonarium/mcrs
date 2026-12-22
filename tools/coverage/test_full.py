import os, unittest
from multipart import parts, join
from roof import seal, command, channel, unseal
from test_live import bridge
from selective import choose


class Full(unittest.TestCase):
    def test_fragments(self):
        text = "🌲  water here. " * 12
        frames = [
            seal(bytes(16), "H01", x, 1)[2:] for x in parts("H01", text, "abcd1234")
        ]
        self.assertEqual(join(bytes(16), frames[::-1] + frames), text)
        self.assertIsNone(join(bytes(16), frames[1:]))
        with self.assertRaises(ValueError):
            join(
                bytes(16),
                frames + [seal(bytes(16), "H01", "[abcd1234 1/1] bad", 1)[2:]],
            )

    def test_unique(self):
        links = {i: set(range(8)) - {i} for i in range(4)}
        links[3].add(99)
        self.assertNotIn(3, choose(links, range(4)))
        self.assertTrue(choose(links, range(4)))

    def test_size(self):
        with self.assertRaises(ValueError):
            seal(bytes(16), "A", "x" * 121, 0, extended=True)
        with self.assertRaises(ValueError):
            seal(bytes(16), "A", "x" * 120, 0)

    @unittest.skipUnless(os.getenv("MCRS_BRIDGE"), "needs host")
    def test_max(self):
        key = bytes(16)
        with bridge(1) as port:
            self.assertEqual(command(port, "open " + channel(key).hex()), "ok")
            f = seal(key, "A", "x" * 120, 1, extended=True)
            self.assertEqual(len(f), 133)
            self.assertEqual(command(port, "send " + f.hex()), "queued")
            self.assertEqual(unseal(key, f[2:])[1], "A: " + "x" * 120)


class Reply(unittest.IsolatedAsyncioTestCase):
    async def test_strict(self):
        from test_tools import Radio, Event, EventType
        import io, checkin

        roster = {"A": "01" * 32, "B": "02" * 32}
        items = checkin.plan(roster, "Checking in", True)
        radio = Radio(roster.values())

        def answer(code, pkt):
            radio.ack(code)
            k = pkt[7:13].hex()
            tag = items[k]["tag"] if k.startswith("01") else "wrong"
            radio.handlers[EventType.CONTACT_MSG_RECV](
                Event(
                    EventType.CONTACT_MSG_RECV,
                    {"pubkey_prefix": k, "text": "OK " + tag},
                )
            )

        radio.answer = answer
        ok = await checkin.deliver(
            radio, items, spacing=0, wait=0, archive=io.StringIO(), require_reply=True
        )
        self.assertFalse(ok)
        self.assertEqual([v["attempts"] for v in items.values()], [1, 2])
        self.assertTrue(all(v["radio"] for v in items.values()))
