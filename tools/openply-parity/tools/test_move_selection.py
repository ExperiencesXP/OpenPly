import unittest
from unittest.mock import Mock, call

from move_selection import candidate, close_search, measure, recheck


def line(uci, value, kind="cp"):
    return {"uci": uci, "score": {"kind": kind, "value": value}}


class SelectionTests(unittest.TestCase):
    def test_promotion_and_mate(self):
        lines = [line("a7a8q", 3, "mate"), line("b7b8q", 800)]
        self.assertEqual(candidate(lines, "a7a8"), ("first", None))
        self.assertEqual(candidate(lines, "b7b8"), ("second", None))
        self.assertEqual(candidate(lines, "c7c8"), ("absent", None))

    def test_retry_uses_only_local_scores(self):
        top = line("e2e4", -40)
        self.assertTrue(close_search([top, line("d2d4", -50)]))
        self.assertFalse(close_search([top, line("d2d4", -51)]))
        self.assertFalse(close_search([top, line("d2d4", -41, "mate")]))
        self.assertFalse(close_search([top]))

    def test_selective_search_counts_regressions_and_skips_clear_positions(self):
        engine = Mock()
        engine.search.return_value.bestmove = "d2d4"
        close = {"fen": "position", "lines": [line("e2e4", 30), line("d2d4", 25)]}
        clear = {"lines": [line("e2e4", 100), line("d2d4", 25)]}
        result = recheck(engine, [(close, "d2d4"), (close, "e2e4"), (clear, "e2e4")])
        self.assertEqual(engine.prepare.call_args_list, [call("position", [], multipv=1)] * 2)
        self.assertEqual(engine.search.call_args_list, [call(14)] * 2)
        self.assertEqual(result, dict(plies=3, searches=2, fixed=1, broken=1, before=2, after=2))

    def test_explicit_and_inferred(self):
        case = {"name": "sample", "labels": {"1": "good", "2": "best"},
                "game": {"moves": [{"uci": "e2e4"}, {"uci": "e7e5"}]},
                "evals": {"positions": [
                    {"lines": [line("e2e4", 40), line("d2d4", 30)]},
                    {"lines": [line("c7c5", -10), line("e7e6", -20), line("e7e5", -30)]}]}}
        rows = [{"ply": "1", "uci": "e2e4", "played_is_best": "0",
                 "best_uci": "d2d4", "chesscom_class": "good"},
                {"ply": "2", "uci": "e7e5", "played_is_best": "1", "chesscom_class": "best"}]
        key = ("e2e4", "e7e5")
        result = measure([case], {key: rows})
        self.assertEqual(result["explicit"]["second"], 1)
        self.assertEqual(result["inferred"]["third"], 1)
        self.assertEqual(result["all"]["within_10cp"], 1)
        self.assertEqual(result["all"]["within_20cp"], 2)
        self.assertEqual(result["all"]["retry_plies"], 2)
        self.assertEqual(result["all"]["retry_rerankable"], 2)
        with self.assertRaisesRegex(ValueError, "duplicate"):
            measure([case, case], {key: rows})
        rows[0]["chesscom_class"] = "best"
        with self.assertRaisesRegex(ValueError, "label mismatch"):
            measure([case], {key: rows})
