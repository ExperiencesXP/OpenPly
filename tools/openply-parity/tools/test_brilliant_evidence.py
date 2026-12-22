import unittest

import chess

import brilliant_evidence as evidence


class EvidenceTests(unittest.TestCase):
    def test_preferred_move_is_missing_when_the_move_is_best(self):
        rows = [dict(played_is_best="1", best_uci="", best_eval_cp_white="", best_mate_white="",
                     chesscom_class="brilliant"),
                dict(played_is_best="0", best_uci="e7e5", best_eval_cp_white="0", best_mate_white="",
                     chesscom_class="good")]
        summary = evidence.coverage({"game": dict(enumerate(rows, 1))})
        self.assertEqual(summary["preferred_move"], 1)
        self.assertEqual(summary["brilliant_by_played_is_best"], {"1": 1})
        rows[0]["best_uci"] = "e2e4"
        with self.assertRaises(ValueError):
            evidence.coverage({"game": {1: rows[0]}})

    def test_sign_and_legal_continuation(self):
        board = chess.Board()
        board.push_uci("e2e4")
        snapshot = dict(current=dict(depth=12, lines=[dict(cp=80, moves=["c7c5", "g1f3"]),
                                                      dict(mate=-4, moves=["e7e5"])]))
        result = evidence.position(board, snapshot)
        self.assertEqual([line["score"]["value"] for line in result["lines"]], [-80, 4])
        self.assertEqual(result["fen"], board.fen())
        snapshot["current"]["lines"][0]["moves"][1] = "g8f6"
        with self.assertRaises(ValueError):
            evidence.position(board, snapshot)

    def test_reject_identical_game_sequences(self):
        game = {1: {"uci": "e2e4"}}
        with self.assertRaisesRegex(ValueError, "duplicate game"):
            evidence.split_games({"one": game, "two": game})
