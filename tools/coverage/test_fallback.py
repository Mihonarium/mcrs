import tempfile
import unittest
from pathlib import Path

from display_site import advice, choose, masks, read_drill, score
from fallback import decode


class Display(unittest.TestCase):
    def test_drill(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "drill.csv"
            rows = ["source,receiver,indoor_ms,roof_ms"]
            for i in range(8):
                for j in range(8):
                    if i != j:
                        rows.append(
                            f"{i},{j}," + ("30001" if j == 2 else "30000") + ",29500"
                        )
            path.write_text("\n".join(rows))
            a, b = read_drill(path)
            self.assertEqual(choose(a, b), 2)
            self.assertEqual(score(a, b, {2}), (8, 7, 56, 0))
            self.assertEqual(advice(a, b)["extra_complete_in_drill"], 7)
            path.write_text("\n".join(rows[:-1]))
            with self.assertRaises(ValueError):
                read_drill(path)

    def test_late(self):
        a, b = masks([{"3": 29501, "0": 1}, {"0": 30000}])
        self.assertIsNone(advice(a, b)["site"])
        self.assertEqual(score(a, b, {0, 1}), (1, 0, 1, 1))

    def test_radio_gap(self):
        indoor = [{1}, {0}, {0, 1}]
        info = advice(indoor, indoor)
        self.assertIsNone(info["site"])
        self.assertEqual(info["investigate_roof_link"], 2)
        self.assertEqual(info["sole_misses_by_site"], {2: 2})

    def test_priority(self):
        a = [{1, 2}, set(), set(), set()]
        b = [{3}, {0}, {0}, {0}]
        self.assertEqual(choose(a, b), 3)

    def test_retry(self):
        raw = """origin 1 0 100
origin 2 1 200
retry 3 1
origin 3 0 12100
arrival 3 1 30101
arrival 2 2 1100
MCRS_RF {}
MCRS_REPORT {"sent":3,"errors":1,"boards":[{"tx_ms":44}],"source_drops":0,"tx":3}"""
        data = decode(raw, 2)
        self.assertEqual(data["errors"], 1)
        self.assertEqual(score(*masks(data["seen"]), {0, 1}), (1, 0, 1, 1))
