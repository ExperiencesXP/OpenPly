import unittest

import chess

import disjoint_replay


class SnapshotTests(unittest.TestCase):
    def test_white_scores_become_side_to_move_scores(self):
        board = chess.Board()
        board.push_uci("e2e4")
        snap = dict(fen=board.fen(), terminal=False, current=dict(depth=14, lines=[
            dict(cp=-80, moves=["e7e5"]), dict(mate=4, moves=["d7d5"])]))
        lines = disjoint_replay.position(snap, board)["lines"]
        self.assertEqual([line["score"] for line in lines],
                         [dict(kind="cp", value=80), dict(kind="mate", value=-4)])
        with self.assertRaises(ValueError):
            disjoint_replay.position(snap, chess.Board())

    def test_terminal_positions_have_no_playable_pv(self):
        board = chess.Board()
        for uci in ("f2f3", "e7e5", "g2g4", "d8h4"):
            board.push_uci(uci)
        snap = dict(fen=board.fen(), terminal=True, current=dict(depth=99, lines=[
            dict(mate=-1, moves=[])]))
        self.assertEqual(disjoint_replay.position(snap, board)["lines"], [])
