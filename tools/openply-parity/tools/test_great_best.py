import gzip
import json
import unittest

from great_best import SPEC, replay, summarize


class GreatBestTests(unittest.TestCase):
    def test_paired_changes_and_negative_controls(self):
        # Both fixes and counterexamples from the smaller development split.
        with gzip.open(SPEC / "obf-dev-subset-games.json.gz") as source:
            cases = {c["name"]: c for c in json.load(source)["cases"]}
        examples = {"obf-dev-267": 39, "obf-dev-168": 39,
                    "obf-dev-034": 13, "obf-dev-134": 43}
        rows = replay([cases[name] for name in examples])
        selected = [r for r in rows if int(r["ply"]) == examples[r["game"]]]
        self.assertEqual(len(selected), 4)
        for rule in ("save", "conversion"):
            result = summarize(selected, rule)
            self.assertEqual((result["changed"], result["fixed"], result["broken"]), (2, 1, 1))
        by_game = {r["game"]: r for r in selected}
        self.assertEqual(by_game["obf-dev-267"]["save"], "great")
        self.assertEqual(by_game["obf-dev-034"]["conversion"], "best")
        self.assertEqual(summarize(selected, "both")["matched"], 2)

    def test_king_alternative_preserves_a_block_but_rejects_the_only_escape(self):
        with gzip.open(SPEC / "obf-dev-subset-games.json.gz") as source:
            cases = {c["name"]: c for c in json.load(source)["cases"]}
        rows = replay([cases["obf-dev-267"], cases["obf-dev-303"]])
        by_ply = {(r["game"], int(r["ply"])): r for r in rows}
        block = by_ply["obf-dev-267", 39]
        escape = by_ply["obf-dev-303", 57]
        self.assertEqual((block["san"], escape["san"]), ("Qf4", "Kb2"))
        for row in (block, escape):
            self.assertEqual((row["baseline"], row["save"]), ("best", "great"))
            self.assertEqual(row["refined"], row["reference"])
        self.assertEqual((block["refined"], escape["refined"]), ("great", "best"))

    def test_only_king_move_is_never_great_but_a_real_choice_is(self):
        cases = {}
        for split in ("heldout", "dev-more"):
            with gzip.open(SPEC / f"obf-{split}-games.json.gz") as source:
                cases.update((c["name"], c) for c in json.load(source)["cases"])
        examples = {
            ("obf-heldout-048", 69): ("Kg2", "great", "best"),  # two replies
            ("obf-dev-more-049", 55): ("Kg1", "great", "best"),  # four replies, already won
            ("obf-heldout-022", 30): ("Bd7", "best", "great"),  # a block, and the king could move
            ("obf-heldout-166", 41): ("Kg2", "best", "great"),  # five king moves, gap just over 0.20
        }
        rows = replay([cases[name] for name, _ in examples])
        by_ply = {(r["game"], int(r["ply"])): r for r in rows}
        for key, expected in examples.items():
            row = by_ply[key]
            self.assertEqual((row["san"], row["baseline"], row["refined"]), expected)
            self.assertEqual(row["refined"], row["reference"])

    def test_delivered_mate_uses_the_board_even_without_a_san_suffix(self):
        with gzip.open(SPEC / "obf-dev-subset-games.json.gz") as source:
            case = next(c for c in json.load(source)["cases"] if c["name"] == "obf-dev-232")
        self.assertEqual(case["game"]["moves"][-1]["san"], "Qg2#")
        case["game"]["moves"][-1]["san"] = "Qg2"
        rows = replay([case])
        self.assertEqual([r["ply"] for r in rows if r["evasion"] != r["refined"]], ["48"])
        last = rows[-1]
        self.assertEqual((last["evasion"], last["refined"], last["reference"]),
                         ("great", "best", "best"))

    def test_confusions_exclude_moves_with_other_reference_classes(self):
        rows = [{"reference": label, "baseline": "best", "save": "great"}
                for label in ("great", "best", "excellent")]
        result = summarize(rows, "save")
        self.assertEqual((result["great_as_best"], result["best_as_great"]), (0, 1))
        self.assertEqual((result["fixed"], result["broken"], result["changed"]), (1, 1, 3))
