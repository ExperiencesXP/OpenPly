"""Unit tests for the reproducible monotone classification-curve fit."""

import unittest

from fit_parity_curve import MonotoneCurve, fit_curve, fnv, grading6_at


class MonotoneCurveTests(unittest.TestCase):
    def test_interpolation_symmetry_and_boundaries(self) -> None:
        curve = MonotoneCurve((0.0, 100.0, 7000.0), (0.5, 0.65, 1.0))

        self.assertEqual(curve.at(0.0), 0.5)
        self.assertAlmostEqual(curve.at(50.0), 0.575)
        self.assertAlmostEqual(curve.at(-50.0), 0.425)
        self.assertEqual(curve.at(100.0), 0.65)
        self.assertEqual(curve.at(-100.0), 0.35)
        self.assertEqual(curve.at(8000.0), 1.0)
        self.assertEqual(curve.at(-8000.0), 0.0)

    def test_values_must_be_monotone(self) -> None:
        with self.assertRaises(ValueError):
            MonotoneCurve((0.0, 100.0), (0.5, 0.4))

    def test_fit_can_preserve_the_decided_position_tail(self) -> None:
        knots = (0.0, 100.0, 400.0, 800.0, 7000.0)
        curve, _ = fit_curve([], knots, fit_below=400.0)

        for knot, value in zip(knots[2:], curve.values[2:]):
            self.assertEqual(value, grading6_at(knot))


class SplitTests(unittest.TestCase):
    def test_fnv_matches_the_published_64_bit_test_vector(self) -> None:
        self.assertEqual(fnv("hello"), 0xA430D84680AABD0B)


if __name__ == "__main__":
    unittest.main()
