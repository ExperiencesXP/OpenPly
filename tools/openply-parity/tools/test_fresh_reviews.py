from io import StringIO
import json
import unittest

import chess.pgn

import fresh_reviews as fresh

PGN = '[Event "?"]\n[White "Alice"]\n[Black "Bob"]\n\n1. e4 $1 e5 $4 2. Nf3 *\n'


def nodes():
    return list(chess.pgn.read_game(StringIO(PGN)).mainline())


def badge(number, side, san, category):
    return dict(moveNo=number, side=side, san=san, category=category)


class FreshReviewTests(unittest.TestCase):
    def test_every_file_is_pinned_once(self):
        pins = [*fresh.PINS.values(), *(d for group in fresh.EXPORTS.values() for d in group)]
        self.assertEqual(len(pins), 11)
        self.assertEqual(len(set(pins)), len(pins))
        for pin in pins:
            self.assertRegex(pin, r"^[0-9a-f]{64}$")
        for source in fresh.EXPORTS:
            self.assertRegex(source, r"^[^/]+/[^/@]+@[0-9a-f]{40}$")

    def test_badges_must_fit_the_game(self):
        self.assertEqual(fresh.marks(nodes(), [badge(1, "black", "e5", "miss"), badge(2, "white", "Nf3+", "best")]),
                         {1: "other", 2: "miss", 3: "other"})
        with self.assertRaises(ValueError):
            fresh.marks(nodes(), [badge(1, "black", "c5", "miss")])
        with self.assertRaises(ValueError):
            fresh.marks(nodes(), [badge(1, "black", "e5", "superb")])

    def test_exports_are_found_inside_other_text(self):
        for text in (PGN, "# My game\n" + PGN, 'const pgn = "' + PGN.replace("\n", "\\n").replace('"', '\\"') + '"'):
            _, reference = fresh.exported(text)
            self.assertEqual(reference["covers"], list(fresh.MARKS))
            self.assertEqual(set(reference["labels"]), {1, 2, 3})
            self.assertEqual(reference["labels"][3], "other")
            self.assertEqual(reference["labels"][2], "blunder")
        text = json.dumps(dict(pgn=PGN, covers=["blunder"], labels={"2": "blunder"}))
        self.assertEqual(fresh.exported(text)[1], {"covers": ["blunder"], "labels": {1: "other", 2: "blunder", 3: "other"}})
        with self.assertRaises(ValueError):
            fresh.exported("no game here")

    def test_distance_adds_up_per_player_and_class(self):
        rows = [dict(case="a", ply=1, rating=1200, predicted="best"), dict(case="a", ply=2, rating=1600, predicted="miss"),
                dict(case="a", ply=3, rating=1200, predicted="great")]
        none = dict.fromkeys(fresh.COUNTED, 0)
        references = {"a": dict(white={**none, "best": 2}, black={**none, "miss": 1})}
        players, moved = fresh.distance(rows, references)
        self.assertEqual((players, sum(moved.values()), moved["best"], moved["great"]), (2, 2, 1, 1))
        players, moved = fresh.distance(rows, references, 1500)
        self.assertEqual((players, sum(moved.values())), (1, 2))


if __name__ == "__main__":
    unittest.main()
