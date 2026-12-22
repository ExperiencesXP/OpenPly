import unittest

import dev_games
from obf_heldout import fnv


class DevGamesTests(unittest.TestCase):
    def test_the_sample_skips_held_out_and_used_games(self):
        rows = {str(n): [{"uci": f"a{n}b1"}] for n in range(1, 200)}
        taken = {dev_games.opening(["a7b1"])}
        chosen = dev_games.choose(rows, taken, count=500)
        self.assertNotIn("7", chosen)
        self.assertTrue(all(fnv(game_id) % 5 for game_id in chosen))
        self.assertEqual(len(chosen), sum(fnv(g) % 5 != 0 for g in rows if g != "7"))
        self.assertEqual(chosen, dev_games.choose(rows, taken, count=500))

    def test_only_complete_distinct_lines_are_kept(self):
        info = "info depth {} seldepth 9 multipv {} score {} nodes 5 nps 1 time 1 pv {}"
        lines = dev_games.parse_lines([
            info.format(4, 1, "cp 10", "e2e4 e7e5"),
            info.format(5, 1, "cp 20", "d2d4 d7d5"),
            info.format(5, 2, "mate -3", "e2e4"),
            info.format(5, 1, "cp 90 lowerbound", "g1f3"),
            info.format(4, 3, "cp 1", "e2e4 c7c5"),
            "bestmove d2d4",
        ])
        self.assertEqual([line["uci"] for line in lines], ["d2d4", "e2e4"])
        self.assertEqual(lines[0]["depth"], 5)
        self.assertEqual(lines[1]["score"], {"kind": "mate", "value": -3})


if __name__ == "__main__":
    unittest.main()
