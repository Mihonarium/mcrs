import unittest

try:
    from berkeley import select
except ModuleNotFoundError as error:
    if error.name not in ("PIL", "numpy"):
        raise
    raise unittest.SkipTest("Install the optional terrain dependencies") from error


class RelaySelection(unittest.TestCase):
    def test_single_links(self):
        self.assertEqual(
            select(4, [(i, i + 4, -85, -85) for i in range(4)], 2), [4, 5, 6, 7]
        )

    def test_cover(self):
        edges = [(i, j, -100, -100) for i in range(5) for j in range(5, 10)]
        self.assertEqual(len(select(5, edges, 2)), 2)
        self.assertEqual(len(select(5, edges, 3)), 3)

    def test_bridge(self):
        edges = [
            (i, j, -100, -100) for i, j in [(0, 3), (1, 3), (2, 5), (3, 4), (4, 5)]
        ]
        self.assertEqual(select(3, edges, 1), [3, 4, 5])


class BerkeleyModel(unittest.TestCase):
    def test_terrain_and_extra_sites(self):
        from unittest.mock import patch

        import numpy as np

        import berkeley

        def points(root, seed, n):
            return np.arange(n) * 4 + 1, np.ones(n), np.zeros((8, 160))

        with patch.object(berkeley, "locations", points):
            base = berkeley.links("test", 8, 1, 2.5)
            for mode in ("random2", "plan2"):
                extra = berkeley.augment("test", 8, 1, 2.5, base, mode)
                self.assertEqual(extra[: len(base)], base)
                self.assertTrue(
                    all(
                        0 <= min(a, b) and 16 <= max(a, b) < 18 and a != b
                        for a, b, _, _ in extra[len(base) :]
                    )
                )
                self.assertEqual(len(extra), 18 * 17 // 2)


class LinkBudget(unittest.TestCase):
    def test_power_only_changes_roof_outgoing(self):
        from unittest.mock import patch

        import numpy as np

        from link_budget import network

        a, b = np.triu_indices(4, 1)
        m = -122.5 - 10 * ((a < 2).astype(int) + (b < 2))

        def edge(case):
            return [
                tuple(map(int, line.split()))
                for line in network("fake", 2, 1, case).splitlines()
            ]

        with patch("link_budget.terrain", return_value=(a, b, m, np.zeros(6))):
            base = edge("default")
            for (i, j, x, y), (_, _, f, g) in zip(base, edge("high_tx"), strict=True):
                self.assertEqual(f - x, 8 * (i >= 2))
                self.assertEqual(g - y, 8 * (j >= 2))
            self.assertEqual(base, edge("quiet_rx"))
            self.assertEqual(base[-1], (2, 3, -116, -116))
            self.assertEqual(base[1], (0, 2, -127, -127))
