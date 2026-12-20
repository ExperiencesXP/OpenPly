from collections import Counter
import csv
from dataclasses import replace
from pathlib import Path
import tempfile
import unittest

import under1500 as data

PGN = """[Site "Chess.com"]
[Link "https://www.chess.com/analysis/game/live/1234/review"]
[White "Alice"]
[Black "Bob"]
[WhiteElo "1499"]
[BlackElo "450"]

1. e4 $6 (1. d4 $4) e5 {[%c_effect type;Miss;]} 2. Nf3 *
"""


def reference():
    return dict(role="development", annotations=[
        dict(ply=1, san="e4", category="Imprecisione"),
        dict(ply=2, san="e5", category="Mossa mancata"),
        dict(ply=3, san="Nf3", category="Ottima"),
    ])


class ReviewTests(unittest.TestCase):
    def test_pins(self):
        with data.MANIFEST.open() as file:
            rows = list(csv.DictReader(file))
        self.assertEqual(Counter((r["panel"], r["split"]) for r in rows), {
            ("complete", "dev"): 11, ("complete", "test"): 5,
            ("partial", "dev"): 12, ("partial", "test"): 6,
        })
        self.assertEqual(len({r["sha256"] for r in rows}), len(rows))
        for row in rows:
            self.assertRegex(row["source"], r"^[^/]+/[^/]+/[0-9a-f]{40}/")
            self.assertRegex(row["sha256"], r"^[0-9a-f]{64}$")
            if row["pgn_sha256"]:
                self.assertRegex(row["pgn_sha256"], r"^[0-9a-f]{64}$")

    def test_source_drift(self):
        with tempfile.TemporaryDirectory() as work:
            path = Path(work) / data.sha(b"original")
            path.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "corrupt"):
                data.fetch(path.parent, "owner/repo/" + "a" * 40 + "/sample", path.name)

    def test_transcript_requires_exact_alignment_and_reservation(self):
        complete = data.parse("complete", "dev", PGN, reference())
        self.assertEqual(complete.labels, {1: "inaccuracy", 2: "miss", 3: "excellent"})
        for change in (dict(ply=4), dict(san="Nc3"), dict(needsReview=True)):
            ref = reference()
            ref["annotations"][2].update(change)
            with self.assertRaises(ValueError):
                data.parse("complete", "dev", PGN, ref)
        ref = reference()
        ref["annotations"].pop()
        with self.assertRaises(ValueError):
            data.parse("complete", "dev", PGN, ref)
        with self.assertRaisesRegex(ValueError, "split"):
            data.parse("complete", "test", PGN, reference())

    def test_partial_ignores_variations_and_never_fills_gaps(self):
        partial = data.parse("partial", "dev", PGN)
        self.assertEqual(partial.labels, {1: "inaccuracy", 2: "miss"})
        self.assertEqual(partial.moves, ["e2e4", "e7e5", "g1f3"])
        for text in ("Alice", "Bob", "game/live", "c_effect", "$", "d4"):
            self.assertNotIn(text, partial.pgn)
        with self.assertRaisesRegex(ValueError, "conflicting"):
            data.parse("partial", "dev", PGN.replace("e5 {", "e5 $4 {"))

    def test_both_ratings_required_and_strictly_under_1500(self):
        for changed in (PGN.replace("1499", "1500"), PGN.replace("450", "1800"),
                        PGN.replace("450", "0"), PGN.replace("1499", "?")):
            with self.assertRaises(ValueError):
                data.parse("partial", "dev", changed)

    def test_duplicates_even_with_different_ids_and_splits(self):
        dev = data.parse("partial", "dev", PGN)
        for test in (replace(dev, game_id="5678"), replace(dev, moves=["d2d4"])):
            with self.assertRaisesRegex(ValueError, "duplicate"):
                data.validate([dev, replace(test, split="test")])
        with self.assertRaisesRegex(ValueError, "split changed"):
            data.validate([replace(dev, split="test")])
