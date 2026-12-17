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
