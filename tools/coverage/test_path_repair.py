import unittest
from io import StringIO
from unittest.mock import patch

import numpy as np
from interference import trace
from outage_siting import value


class PlacementTests(unittest.TestCase):
    def test_backup_bridges_own_roof_cut(self):
        matrix = np.full((5, 5), -180.0)
        np.fill_diagonal(matrix, 0)
        for i, j, power in [(0, 2, -90), (1, 3, -90), (2, 3, -90)]:
            matrix[i, j] = matrix[j, i] = power
        self.assertEqual(value(matrix, 2), (0, 0))
        for i, j, power in [(0, 4, -92), (1, 4, -95), (2, 4, -95), (3, 4, -95)]:
            matrix[i, j] = matrix[j, i] = power
        self.assertEqual(value(matrix, 2), (16.5, 15))

    def test_extra_roof_keeps_original_interference(self):
        def fake_locations(root, seed, n):
            return np.arange(n) * 3.2, np.arange(n) * 5.1, None

        with patch("interference.locations", side_effect=fake_locations):
            for n in (8, 24, 40):
                a, b = StringIO(), StringIO()
                da = trace(None, n, 1348, 120, 4, a)
                db = trace(None, n, 1348, 120, 4, b, (33, 27))
                old = b.getvalue().splitlines()
                self.assertEqual(
                    a.getvalue().splitlines(),
                    [r for r in old if int(r.split()[1]) < 2 * n],
                )
                self.assertEqual(da, db)


if __name__ == "__main__":
    unittest.main()
