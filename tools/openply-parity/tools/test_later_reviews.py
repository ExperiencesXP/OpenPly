import csv
import json
import unittest

import later_reviews as later

PGN = """[Site "Chess.com"]
[Link "https://www.chess.com/analysis/game/live/1234/review"]
[White "Alice"]
[Black "Bob"]
[WhiteElo "475"]
[BlackElo "455"]

1. e4 $6 (1. d4 $4) e5 $9 2. Nf3 *
"""


def capture():
    rows = [("e2e4", "white", "good", 0.4), ("e7e5", "black", "greatFind", 0), ("g1f3", "white", "blunder", 6)]
    positions = [dict(ply=0, color=None, classificationName=None, playedMoveLan=None, difference=0)]
    positions += [dict(ply=i, color=c, classificationName=k, playedMoveLan=m, difference=d)
                  for i, (m, c, k, d) in enumerate(rows, 1)]
    return {"pgn": PGN, "book": {"score": 0.15}, "positions": positions}


class LaterReviewTests(unittest.TestCase):
    def test_pins(self):
        with later.MANIFEST.open(encoding="utf-8") as file:
            rows = list(csv.DictReader(file))
        self.assertEqual(len(rows), 27)
        self.assertEqual(len({r["sha256"] for r in rows}), 27)
        for row in rows:
            self.assertRegex(row["source"], r"^[^/]+/[^/]+/[0-9a-f]{40}/.+")

    def test_note_keeps_main_line_marks_and_drops_names(self):
        note = "- game\n\n  ```pgn\n" + "".join(f"  {x}\n" for x in PGN.splitlines()) + "  ```\n"
        review = later.parse("below1500", "a/b/c.md", note)
        self.assertEqual(review.labels, {1: "inaccuracy", 2: "miss"})
        self.assertEqual(review.ratings, (475, 455))
        self.assertNotIn("Alice", review.pgn)

    def test_capture_is_checked_against_its_game(self):
        review = later.parse("complete", "a/b/c.json", json.dumps(capture()))
        self.assertEqual(review.labels, {1: "good", 2: "great", 3: "blunder"})
        broken = capture()
        broken["positions"][1]["playedMoveLan"] = "d2d4"
        with self.assertRaises(ValueError):
            later.parse("complete", "a/b/c.json", json.dumps(broken))

    def test_losses_follow_the_score_from_the_movers_side(self):
        moves = later.losses(capture())
        self.assertEqual([m[0] for m in moves], ["good", "blunder"])
        self.assertAlmostEqual(moves[0][2], -25)
        self.assertAlmostEqual(moves[1][1], -25)
        self.assertAlmostEqual(moves[1][2], -625)

    def test_a_flatter_curve_turns_a_mistake_into_an_inaccuracy(self):
        review = capture()
        review["positions"] = review["positions"][:2]
        review["positions"][1].update(classificationName="inaccuracy", difference=1.2)
        self.assertEqual(later.slope_fit(review, [0, .05]), (1, {0: 0, .05: 1}))


if __name__ == "__main__":
    unittest.main()
