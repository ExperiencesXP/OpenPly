import unittest

import chess

import grading_book as book


def rows(moves, labels):
    return {i: {"uci": m, "chesscom_class": c} for i, (m, c) in enumerate(zip(moves, labels), 1)}


def after(*moves):
    board = chess.Board()
    for move in moves:
        board.push_uci(move)
    return book.key(board)


class GradingBookTests(unittest.TestCase):
    def test_only_disagreements_are_listed(self):
        ours = {after("e2e4"), after("e2e4", "a7a6")}
        game = book.opening(rows(["e2e4", "a7a6", "b2b3"], ["book", "good", "book"]))
        added, removed = book.corrections([game], ours)
        self.assertEqual(added, {after("e2e4", "a7a6", "b2b3")})
        self.assertEqual(removed, set(), "a Book move starts from it")
        plain = book.opening(rows(["e2e4", "a7a6"], ["book", "good"]))
        self.assertEqual(book.corrections([plain], ours), (set(), {after("e2e4", "a7a6")}))

    def test_a_label_after_leaving_book_is_only_weak_evidence(self):
        moves = ["g1f3", "a7a6", "g2g3"]
        left = book.opening(rows(moves, ["book", "good", "best"]))
        self.assertEqual(book.evidence_votes([left])[after(*moves)], -1)
        # One game that reaches the same position from book outweighs any number of those.
        direct = book.opening(rows(["g2g3", "a7a6", "g1f3"], ["book"] * 3))
        self.assertEqual(book.evidence_votes([left, left, direct])[after(*moves)], 1)

    def test_book_needs_the_position_before_too(self):
        game = book.opening(rows(["e2e4", "a7a6", "b2b3"], ["book", "good", "best"]))
        everything = {position for position, _ in game}
        self.assertEqual(book.score([game], everything), (1 / 3, 1))
        self.assertEqual(book.score([game], everything - {after("e2e4", "a7a6")}), (1, 1))

    def test_a_tie_keeps_the_bundled_book(self):
        games = [book.opening(rows(["e2e4"], [label])) for label in ("book", "best")]
        self.assertEqual(book.corrections(games, set()), (set(), set()))
        self.assertEqual(book.corrections(games, {after("e2e4")}), (set(), set()))

    def test_positions_are_shared_by_transposition(self):
        one = book.opening(rows(["g1f3", "g8f6", "g2g3"], ["best"] * 3))
        two = book.opening(rows(["g2g3", "g8f6", "g1f3"], ["best"] * 3))
        self.assertEqual(one[-1][0], two[-1][0])
        self.assertEqual(one[0], (book.key(chess.Board()), None))

    def test_bundled_positions_exclude_the_start_and_finished_games(self):
        ours = book.bundled()
        self.assertIn(after("e2e4"), ours)
        self.assertNotIn(book.key(chess.Board()), ours)
        self.assertNotIn(after("f2f3", "e7e5", "g2g4", "d8h4"), ours)

    def test_the_shipped_list_only_corrects_the_bundled_book(self):
        ours = book.bundled()
        lines = [l for l in book.OUTPUT.read_text(encoding="utf-8").splitlines() if l[0] != "#"]
        added = {l[1:] for l in lines if l[0] == "+"}
        removed = {l[1:] for l in lines if l[0] == "-"}
        self.assertEqual(len(lines), len(added) + len(removed))
        self.assertFalse(added & ours)
        self.assertTrue(removed <= ours)
        self.assertEqual(book.render(added, removed), book.OUTPUT.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
