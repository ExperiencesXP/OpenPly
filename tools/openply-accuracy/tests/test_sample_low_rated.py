import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from sample_low_rated import OWNER, plies_from_pgn, rating_band, select_stratified


LONG_PGN = "1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Ba4 Nf6 5. O-O Be5 6. Re1 b5 7. Bb3 d6 8. c3 O-O 9. h3 Nb8 10. d4 Nbd7 *"


def record(game_id, white="a", black="b", white_rating=450, black_rating=550, plies=40):
    return {
        "game_id": str(game_id),
        "url": f"https://www.chess.com/game/live/{game_id}",
        "date": "2026-11-01",
        "time_control": "600",
        "time_class": "rapid",
        "rated": True,
        "white": {"username": white, "rating": white_rating, "result": "win"},
        "black": {"username": black, "rating": black_rating, "result": "resigned"},
        "result": "1-0",
        "accuracies": {"white": 80.0, "black": 75.0},
        "pgn": LONG_PGN,
        "plies": plies,
        "source_url": "https://api.chess.com/pub/player/a/games/2026/11",
        "fetched_at": "2026-11-26T00:00:00Z",
    }


class SamplingTests(unittest.TestCase):
    def test_rating_bands(self):
        self.assertEqual(rating_band(100), "100-499")
        self.assertEqual(rating_band(499), "100-499")
        self.assertEqual(rating_band(500), "500-799")
        self.assertEqual(rating_band(2299), "2000-2299")
        self.assertIsNone(rating_band(2300))

    def test_ply_count(self):
        self.assertEqual(plies_from_pgn(LONG_PGN), 20)
        self.assertEqual(plies_from_pgn("1. e4 {comment} e5 (1... c5) 2. Nf3 *"), 3)

    def test_sampling_is_deterministic_and_owner_excluded(self):
        rows = [record(index, white=f"w{index}", black=f"b{index}") for index in range(12)]
        rows.append(record(999, white=OWNER, black="other"))
        first = select_stratified(rows, target_per_band=1, per_player_cap=3, seed=7)
        second = select_stratified(list(reversed(rows)), target_per_band=1, per_player_cap=3, seed=7)
        self.assertEqual([row["game_id"] for row in first.selected], [row["game_id"] for row in second.selected])
        self.assertTrue(all(OWNER not in {row["white"]["username"].lower(), row["black"]["username"].lower()} for row in first.selected))
        self.assertEqual(first.excluded_owner_games, 1)

    def test_player_cap(self):
        rows = [record(index, white="same", black=f"b{index}") for index in range(10)]
        result = select_stratified(rows, target_per_band=5, per_player_cap=3, seed=7)
        self.assertLessEqual(sum(row["white"]["username"] == "same" for row in result.selected), 3)

    def test_band_summary_records_both_sides(self):
        result = select_stratified([record(1, white_rating=450, black_rating=450)], target_per_band=1)
        self.assertEqual(result.bands["100-499"]["games"], 1)
        self.assertEqual(result.bands["100-499"]["sides"]["total"], 2)

    def test_variants_are_ineligible(self):
        standard = record(1)
        variant = record(2)
        variant["rules"] = "chess960"
        result = select_stratified([standard, variant], target_per_band=1)
        self.assertEqual(result.eligible_games, 1)
        self.assertEqual([row["game_id"] for row in result.selected], ["1"])


if __name__ == "__main__":
    unittest.main()
