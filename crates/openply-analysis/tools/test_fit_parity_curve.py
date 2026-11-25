"""Unit tests for the reproducible monotone classification-curve fit."""

import unittest

from fit_parity_curve import MonotoneCurve, fnv


class MonotoneCurveTests(unittest.TestCase):
    def test_interpolation_symmetry_and_boundaries(self):
        curve = MonotoneCurve((0.0, 100.0, 7000.0), (0.5, 0.65, 1.0))

        self.assertEqual(curve.at(0.0), 0.5)
        self.assertAlmostEqual(curve.at(50.0), 0.575)
        self.assertAlmostEqual(curve.at(-50.0), 0.425)
        self.assertEqual(curve.at(100.0), 0.65)
        self.assertEqual(curve.at(-100.0), 0.35)
        self.assertEqual(curve.at(8000.0), 1.0)
        self.assertEqual(curve.at(-8000.0), 0.0)

    def test_values_must_be_monotone(self):
        with self.assertRaises(ValueError):
            MonotoneCurve((0.0, 100.0), (0.5, 0.4))


class SplitTests(unittest.TestCase):
    def test_fnv_matches_the_published_64_bit_test_vector(self):
        self.assertEqual(fnv("hello"), 0xA430D84680AABD0B)


if __name__ == "__main__":
    unittest.main()
