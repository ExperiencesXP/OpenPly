from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import reference


def ply(cls, before, after):
    return {"class": cls, "before": {"kind": "cp", "value": before}, "after": {"kind": "cp", "value": after}}


class ReferenceTests(unittest.TestCase):
    def test_formula_matches_the_rust_constants_and_values(self):
        table = reference.units()
        self.assertEqual(tuple(table[4]), (100.0, 104.0))
        # The values openply-analysis/accuracy.rs checks.
        self.assertAlmostEqual(reference.predict([ply("mistake", 0, -100)], table), 100 - 64.1637, 3)
        self.assertAlmostEqual(reference.predict([ply("good", 0, -25)], table), 100 - 13.7506, 3)
        source = (reference.ROOT / "crates/openply-analysis/src/accuracy.rs").read_text(encoding="utf-8")
        for name, value in (("WIN_K", reference.K), ("PENALTY_DECAY", reference.DECAY),
                            ("MAX_PENALTY", reference.MAX_PENALTY)):
            self.assertIn(f"CHESSCOM_{name}: f64 = {value};", source)

    def test_free_and_forced_moves(self):
        table = reference.units()
        self.assertEqual(reference.predict([ply("book", 0, -300), ply("best", 0, -300)], table), 100.0)
        self.assertIsNone(reference.predict([ply("forced", 0, -300)], table))
        self.assertEqual(reference.predict([ply("blunder", 900, -900)], table), 0.0)

    def test_fit_recovers_the_constants(self):
        table, sides = reference.units(), []
        for i in range(30):
            plies = [ply("good", 20 * i, 20 * i - 15 * i), ply("mistake", 400 - 30 * i, -9 * i), ply("best", 0, 0)]
            sides.append({"plies": plies, "reference": reference.predict(plies, table)})
        self.assertEqual(reference.fit(sides, table), (0.003, 5.0, 200.0))


if __name__ == "__main__":
    unittest.main()
