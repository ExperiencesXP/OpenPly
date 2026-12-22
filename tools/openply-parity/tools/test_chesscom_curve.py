import unittest

import chesscom_curve as measured


def row(ply, label, after, best="", best_played="0"):
    return {"ply": str(ply), "uci": "e2e4", "chesscom_class": label, "eval_cp_white": str(after),
            "mate_white": "", "played_is_best": best_played, "best_eval_cp_white": str(best),
            "best_mate_white": ""}


class ChesscomCurveTests(unittest.TestCase):
    def test_evaluations_are_read_from_the_movers_side(self):
        white = measured.parse_row(row(1, "good", 10, 40))
        black = measured.parse_row(row(2, "good", 40, 10))
        self.assertEqual((white["best"], white["after"]), (40, 10))
        self.assertEqual((black["best"], black["after"]), (-10, -40))
        # The table has these two names exchanged.
        self.assertEqual(measured.parse_row(row(1, "miss", 0, 400))["class"], "blunder")

    def test_only_band_labels_bound_the_curve(self):
        rows = [row(1, "good", 10, 40), row(3, "miss", 10, 400), row(5, "blunder", 0, 400),
                row(7, "best", 40, best_played="1"), row(9, "good", -500, -470)]
        found = list(measured.bounds({"1": [measured.parse_row(r) for r in rows]}))
        self.assertEqual([(best, after, band) for best, after, band, _ in found],
                         [(40, 10, 1), (400, 10, 3)])

    def test_units_fold_both_sides_together(self):
        rows = [(sign * cp, sign * 2 * cp) for cp in range(1, 1500) for sign in (1, -1)]
        table = dict(measured.units(rows))
        self.assertEqual((table[0], table[100], table[1000]), (0, 200, 2000))


if __name__ == "__main__":
    unittest.main()
