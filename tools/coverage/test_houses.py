import unittest

from house_sync import network, trial
from houses import SIZES, edges


class Layouts(unittest.TestCase):
    def test_graphs(self):
        for n in SIZES:
            half = n // 2
            for g, count in {
                "chain": n - 1,
                "tree": n - 1,
                "star": n - 1,
                "ring": n,
                "clique": n * (n - 1) // 2,
                "twin": half * (half - 1) + 1,
                "double": half * (half - 1) + 2,
            }.items():
                links = network(g, n, 17)
                self.assertEqual(sum(map(len, links)), 2 * count)
                for i, adj in enumerate(links):
                    self.assertNotIn(i, adj)
                    self.assertTrue(all(i in links[k] for k in adj))
                self.assertEqual(len(edges(g, n, 17).splitlines()), count + n)

    def test_random(self):
        for g in ("flats", "hills"):
            self.assertEqual(edges(g, 24, 17), edges(g, 24, 17))
            self.assertNotEqual(edges(g, 24, 17), edges(g, 24, 111))

    def test_clock_metrics(self):
        row = trial((8, "grid", 17))
        self.assertTrue(row["connected"])
        for k in ["warmup", "steady"]:
            p = row[k]
            self.assertEqual(p["samples"], 480)
            self.assertEqual(p["checks"], 60)
            self.assertLessEqual(8 * p["everyone"], p["usable"])
            self.assertLessEqual(p["usable"], p["scheduled"])

    def test_retry_preserves_deadline_and_receiver_identity(self):
        from unittest.mock import patch

        from houses import trial

        data = """origin 1 0 0
arrival 1 1 1000
origin 2 1 12000
origin 3 2 13000
retry 4 1
origin 4 0 14000
arrival 4 1 15000
arrival 4 2 31000
MCRS_REPORT {"sent":4,"tx":4,"boards":[]}
"""
        with patch("houses.subprocess.check_output", return_value=data):
            r = trial(
                ("sim", 3, "fake", 0, "access", "off"), "edges", {"MCRS_RETRY": "echo"}
            )
        self.assertEqual(r[5:9], [2, 1, 0, 2])
        self.assertEqual(r[-1], 1)
