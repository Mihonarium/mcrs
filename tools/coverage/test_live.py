import io
import json
import os
import pty
import queue
import subprocess
import tempfile
import threading
import time
import unittest
from contextlib import ExitStack, contextmanager
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import serial
from fleet import collect, plan
from live import lease, run, targets, validate
from radio_profile import apply, profile
from roof import command, seal
from survey import phase


@contextmanager
def bridge(i):
    master, slave = pty.openpty()
    with (
        serial.Serial(os.ttyname(slave), 115200, timeout=0.25, write_timeout=2) as port,
        subprocess.Popen(
            [
                os.environ["MCRS_BRIDGE"],
                "repeater::sim::board::serial_bridge",
                "--exact",
                "--ignored",
                "--nocapture",
            ],
            env=dict(os.environ, MCRS_BRIDGE_ID=str(i)),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        ) as child,
    ):

        def pump():
            data = b""
            while True:
                try:
                    b = os.read(master, 1)
                except OSError:
                    return
                if b != b"\r":
                    data += b
                    continue
                child.stdin.write(data + b"\n")
                child.stdin.flush()
                data = b""
                for response in child.stdout:
                    if response.startswith(b"ROOF "):
                        os.write(master, response)
                        break

        t = threading.Thread(target=pump, daemon=True)
        t.start()
        try:
            yield port
        finally:
            port.close()
            os.close(slave)
            t.join(1)
            os.close(master)
            child.stdin.close()
            child.wait(timeout=3)


class Deployment(unittest.TestCase):
    def test_slots(self):
        for n in (2, 8, 24, 40):
            for site in range(n):
                delay, period = phase(site, n, 1000.5)
                self.assertGreaterEqual(delay, 10)
                self.assertEqual((1000.5 + delay) % period, site * 5)
        with self.assertRaises(ValueError):
            phase(8, 8, 0)

    def test_receive_once_and_retry(self):
        with tempfile.TemporaryDirectory() as tmp:
            key = Path(tmp) / "key"
            key.write_text("00" * 16)
            opts = SimpleNamespace(
                key=key, site=1, name="A", mode="duplicate", retry=False, plan=None
            )
            msg = seal(bytes(16), "B", "OK", 12)[2:].hex()

            def fake(port, cmd):
                if cmd == "poll":
                    return "rx " + msg
                return "ok"

            q = queue.Queue()
            q.put("/quit")
            profiles = [
                {"id": i, "hz": 100 * i, "bw": 10, "pending": 0} for i in range(2)
            ]
            with (
                patch("live.profile", side_effect=profiles),
                patch("live.command", side_effect=fake),
                patch("sys.stdout", new_callable=io.StringIO) as out,
            ):
                run(opts, [0, 1], q)
                self.assertEqual(out.getvalue().count("B: OK"), 1)
            opts.retry = True
            opts.mode = "split"
            for echo in [True, False]:
                sent = []

                def reply(port, cmd, sent=sent, echo=echo):
                    if cmd.startswith("send "):
                        sent.append(cmd[5:])
                        return "queued"
                    if cmd == "poll":
                        return "rx " + sent[0][4:] if echo and sent else "empty"
                    return "ok"

                class Input:
                    def __init__(self):
                        self.lines = iter(["/code safe", "/quit"])

                    def get(self, timeout):
                        return next(self.lines)

                with (
                    patch("live.profile", return_value=profiles[0]),
                    patch("live.command", side_effect=reply),
                    patch("live.time.monotonic", side_effect=range(0, 200, 20)),
                ):
                    run(opts, [0], Input())
                    self.assertEqual(len(sent), 1 if echo else 2)
                    self.assertEqual(len(sent), len(set(sent)))

    def test_channels(self):
        self.assertEqual(targets("split", 3, 2), [1])
        self.assertEqual(targets("duplicate", 3, 2), [0, 1])
        item = {"id": 1, "hz": 100, "bw": 10, "pending": 0}
        with self.assertRaises(ValueError):
            validate([item, dict(item, id=2, hz=109)])
        with self.assertRaises(ValueError):
            validate([dict(item, pending=1)])

    def test_survey(self):
        with tempfile.TemporaryDirectory() as d:
            paths = []
            for i in range(4):
                p = Path(d) / str(i)
                paths.append(p)
                radio = {
                    "id": str(i),
                    "hz": 910525000,
                    "bw": 62500,
                    "cr": 5,
                    "sf": 7,
                    "tx": 22,
                    "saved_sf": 7,
                    "saved_tx": 22,
                    "pending": 0,
                    "repeat": 1,
                }
                rows = [{"kind": "profile", "radio": radio, "channel": "66", "time": 0}]
                rows.extend(
                    {"kind": "meter", "time": t, "uptime": t, "drops": 0}
                    for t in range(0, 235, 5)
                )
                for k in range(20):
                    rows.append({"kind": "queued", "time": k * 10 + 10, "tag": str(k)})
                    for j in range(4):
                        if j != i:
                            rows.append(
                                {
                                    "kind": "received",
                                    "src": j,
                                    "tag": str(k),
                                    "snr": 9,
                                    "rssi": -80,
                                    "time": k * 10 + 11,
                                }
                            )
                rows.append({"kind": "complete"})
                p.write_text(
                    "".join(json.dumps(dict(row, site=i)) + "\n" for row in rows)
                )
            a = collect(paths)
            self.assertEqual(plan(a)["sites"]["0"]["after"]["tx"], 18)
            a["protected"] = [False] * 4
            self.assertEqual(sum(e["standby"] for e in plan(a)["sites"].values()), 2)
            b = dict(
                a,
                start=-1,
                radios={s: dict(r, sf=8, saved_sf=8) for s, r in a["radios"].items()},
            )
            a["rates"] = [0.8] * 12
            self.assertEqual(plan(a, b)["sites"]["0"]["after"]["sf"], 8)
            with self.assertRaises(ValueError):
                collect(paths + paths)

    @unittest.skipUnless(os.getenv("MCRS_BRIDGE"), "needs Rust host executable")
    def test_two_firmware_instances(self):
        with ExitStack() as stack:
            ports = [stack.enter_context(bridge(i)) for i in [1, 2]]
            radio = profile(ports[0])
            key = Path(stack.enter_context(tempfile.TemporaryDirectory())) / "key"
            key.write_text("00" * 16)
            o = SimpleNamespace(
                key=key, site=2, name="A", mode="duplicate", retry=False, plan=None
            )
            q = queue.Queue()
            q.put("/code safe")
            q.put("/quit")
            run(o, ports, q)
            for port in ports:
                self.assertEqual(command(port, "load").split()[-1], "1")
            e = {
                "before": radio,
                "after": {"sf": 8, "saved_sf": 8, "tx": 18, "saved_tx": 18},
                "standby": True,
            }
            self.assertTrue(
                lease(
                    {"sites": {"2": e}, "channel": "37", "survey": time.time()},
                    2,
                    bytes(16),
                    radio,
                )
            )
            with self.assertRaises(ValueError):
                apply(ports[1], e, True)
            self.assertIn("preview", apply(ports[0], e))
            self.assertEqual(profile(ports[0]), radio)
            self.assertIn("staged", apply(ports[0], e, True))
            with self.assertRaises(ValueError):
                apply(ports[0], e, True)
