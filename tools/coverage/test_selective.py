import unittest
from selective import roof_plan


class RoofTest(unittest.TestCase):
    def test_complete_and_missing(self):
        rows = [dict(tx=a, rx=b, probe=str(p), rssi="-80")
                for a in range(8) for b in range(8) if a != b for p in range(20)]
        self.assertTrue(roof_plan(range(8), rows)["standby"])
        with self.assertRaises(ValueError):
            roof_plan(range(8), rows[1:])
        for row in rows:
            if row["rx"] == 0:
                row["rssi"] = ""
        self.assertEqual(roof_plan(range(8), rows)["standby"], [])
