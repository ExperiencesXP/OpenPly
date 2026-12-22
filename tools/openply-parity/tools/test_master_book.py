import unittest

import chess

import grading_book
import master_book as master


def after(*sans):
    board = chess.Board()
    for san in sans:
        board.push_san(san)
    return grading_book.key(board)


class MasterBookTests(unittest.TestCase):
    def test_movetext_loses_clocks_numbers_and_marks(self):
        text = "1. e4 { [%clk 1:00:00] } 1... c5?! 2. Nf3 $1 d6 1-0"
        self.assertEqual(master.san_moves(text)[:3], ["e4", "c5", "Nf3"])
        self.assertEqual(master.san_moves(None), [])
        self.assertEqual(len(master.san_moves("a4 " * 100)), master.MAX_PLY)

    def test_transpositions_count_together(self):
        counts = master.count_prefixes([["Nf3", "Nf6", "g3"], ["g3", "Nf6", "Nf3"]])
        positions = master.count_positions(counts)
        self.assertEqual(positions[after("Nf3", "Nf6", "g3")], 2)
        self.assertEqual(positions[after("Nf3")], 1)

    def test_a_broken_record_keeps_its_legal_start(self):
        positions = master.count_positions(master.count_prefixes([["e4", "Ke4", "d5"]]))
        self.assertEqual(dict(positions), {after("e4"): 1})

    def test_only_frequent_positions_outside_the_lines_are_selected(self):
        counts = {"often": master.OFTEN, "rare": master.OFTEN - 1, "named": 10 * master.OFTEN}
        self.assertEqual(master.select(counts, {"named"}), ["often"])

    def test_the_shipped_file_adds_to_the_bundled_lines(self):
        text = master.OUTPUT.read_text(encoding="utf-8")
        self.assertTrue(text.startswith(master.HEADER))
        rows = text[len(master.HEADER):].splitlines()
        self.assertEqual(rows, sorted(set(rows)))
        self.assertFalse(set(rows) & grading_book.lines())
        for row in rows[::500]:
            self.assertEqual(chess.Board(f"{row} 0 1").epd(en_passant="legal"), row)


if __name__ == "__main__":
    unittest.main()
