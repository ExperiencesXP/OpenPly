import gzip
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from fetch import (
    ArchiveClient,
    backoff_seconds,
    choose_archives,
    game_id_from_url,
    load_phase1_targets,
    normalise_api_game,
)


PAYLOAD = {
    "games": [
        {
            "url": "https://www.chess.com/game/live/145145101314",
            "time_control": "600",
            "time_class": "rapid",
            "rated": True,
            "end_time": 1795433161,
            "accuracies": {"white": 91.47, "black": 77.78},
            "white": {"username": "WhiteUser", "rating": 763, "result": "win"},
            "black": {"username": "BlackUser", "rating": 670, "result": "resigned"},
            "pgn": '[Event "Live Chess"]\n[UTCDate "2026.11.23"]\n\n1. e4 e5 1-0\n',
        }
    ]
}


class FakeResponse:
    def __init__(self, payload):
        self.body = json.dumps(payload).encode()

    def read(self):
        return self.body

    def __enter__(self):
        return self

    def __exit__(self, *args):
        return False


class FetchTests(unittest.TestCase):
    def test_game_id_matching_from_urls(self):
        self.assertEqual(game_id_from_url(PAYLOAD["games"][0]["url"]), "145145101314")
        self.assertEqual(game_id_from_url("chesscom:123456"), "123456")
        self.assertEqual(game_id_from_url("https://www.chess.com/game/daily/998877"), "998877")
        self.assertIsNone(game_id_from_url("https://www.chess.com/home"))
        self.assertIsNone(game_id_from_url("not-a-game-123"))

    def test_api_response_parsing(self):
        game = normalise_api_game(PAYLOAD["games"][0])
        self.assertEqual(game["game_id"], "145145101314")
        self.assertEqual(game["date"], "2026-11-23")
        self.assertEqual(game["accuracies"], {"white": 91.47, "black": 77.78})
        self.assertEqual(game["rules"], "chess")
        self.assertEqual(game["white"], {"username": "WhiteUser", "rating": 763, "result": "win"})
        self.assertEqual(game["plies"], 2)

    def test_cache_hit_skips_network(self):
        calls = []

        def opener(request, timeout):
            calls.append(request.full_url)
            return FakeResponse(PAYLOAD)

        with tempfile.TemporaryDirectory() as temporary:
            client = ArchiveClient(Path(temporary), opener=opener, sleeper=lambda _: None)
            first = client.archive("SomeUser", 2026, 11)
            second = client.archive("SomeUser", 2026, 11)
            self.assertEqual(first, second)
            self.assertEqual(len(calls), 1)
            self.assertEqual(client.requests_made, 1)
            self.assertEqual(client.cache_hits, 1)
            expected = Path(temporary) / "archives" / "someuser" / "2026" / "11.json.gz"
            self.assertTrue(expected.is_file())
            with gzip.open(expected, "rt", encoding="utf-8") as cached:
                envelope = json.load(cached)
            self.assertEqual(envelope["payload"], PAYLOAD)
            self.assertIn("api.chess.com/pub/player/someuser/games/2026/11", envelope["source_url"])

    def test_phase1_pgn_month_and_shared_archive_choice(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            csv_path = root / "moves.csv.gz"
            with gzip.open(csv_path, "wt", encoding="utf-8", newline="") as output:
                output.write("game_id,ply,chesscom_class,white,black\n")
                output.write("123456,1,best,Anchor,Opponent\n")
            pgn_path = root / "games.pgn"
            pgn_path.write_text(
                '[Event "Live Chess"]\n[UTCDate "2025.11.05"]\n'
                '[Link "https://www.chess.com/game/live/123456"]\n\n1. e4 *\n',
                encoding="utf-8",
            )
            targets, missing = load_phase1_targets(csv_path, pgn_path)
            self.assertEqual(missing, [])
            self.assertEqual(targets["123456"]["month"], "2025-11")
            self.assertEqual(choose_archives(targets)["123456"], ("opponent", "2025-11"))

    def test_backoff_schedule(self):
        self.assertEqual([backoff_seconds(attempt) for attempt in range(5)], [2, 4, 8, 16, 32])


if __name__ == "__main__":
    unittest.main()
