import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from fit_accuracy import CLASSES, FeatureSpec, cross_validate, fit_model, predict_side


def synthetic_game(game_id, white_class, black_class, white_accuracy, black_accuracy):
    return {
        "game_id": game_id,
        "accuracies": {"white": white_accuracy, "black": black_accuracy},
        "moves": {
            "white": [{"ply": 1, "chesscom_class": white_class}],
            "black": [{"ply": 2, "chesscom_class": black_class}],
        },
    }


class FitAccuracyTests(unittest.TestCase):
    def test_label_to_accuracy_model_on_synthetic_fixture(self):
        games = [
            synthetic_game("a", "best", "blunder", 100.0, 0.0),
            synthetic_game("b", "blunder", "best", 0.0, 100.0),
        ]
        fitted = fit_model(games, FeatureSpec())
        self.assertAlmostEqual(fitted.scores["best"], 100.0)
        self.assertAlmostEqual(fitted.scores["blunder"], 0.0)
        self.assertAlmostEqual(predict_side(games[0]["moves"]["white"], fitted, FeatureSpec()), 100.0)
        self.assertAlmostEqual(predict_side(games[0]["moves"]["black"], fitted, FeatureSpec()), 0.0)

    def test_forced_and_book_exclusion(self):
        spec = FeatureSpec(excluded_classes=frozenset({"book", "forced"}))
        games = [synthetic_game("a", "best", "blunder", 100.0, 0.0)]
        games[0]["moves"]["white"] = [
            {"ply": 1, "chesscom_class": "book"},
            {"ply": 3, "chesscom_class": "forced"},
            {"ply": 5, "chesscom_class": "best"},
        ]
        fitted = fit_model(games, FeatureSpec())
        self.assertAlmostEqual(predict_side(games[0]["moves"]["white"], fitted, spec), 100.0)

    def test_cross_validation_splits_whole_games(self):
        games = [synthetic_game(str(index), "best", "blunder", 100.0, 0.0) for index in range(10)]
        result = cross_validate(games, FeatureSpec(), folds=5)
        self.assertEqual(result["games"], 10)
        self.assertEqual(result["sides"], 20)
        self.assertAlmostEqual(result["mae"], 0.0)
        self.assertIn("best", CLASSES)


if __name__ == "__main__":
    unittest.main()
