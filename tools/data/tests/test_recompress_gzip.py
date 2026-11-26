"""Tests for deterministic historical-gzip compatibility."""

from __future__ import annotations

import csv
import gzip
import importlib.util
import io
import tempfile
import unittest
from pathlib import Path


MODULE_PATH = Path(__file__).resolve().parents[1] / "recompress_gzip.py"
SPEC = importlib.util.spec_from_file_location("recompress_gzip", MODULE_PATH)
recompress_gzip = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(recompress_gzip)


class RecompressTests(unittest.TestCase):
    def test_recompression_preserves_rows_and_pins_header(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = root / "source.csv.gz"
            with gzip.open(source, "wt", encoding="utf-8", newline="") as output:
                output.write("game_id,ply\r\n123,1\r\n")
            destination = root / "joined.csv.gz"
            metadata = recompress_gzip.recompress(
                source,
                destination,
                "moves-with-context.csv.gz.tmp",
                1795619543,
            )
            self.assertEqual(destination.read_bytes()[4:8], (1795619543).to_bytes(4, "little"))
            self.assertIn(b"moves-with-context.csv.gz.tmp\x00", destination.read_bytes()[:80])
            with gzip.open(destination, "rt", encoding="utf-8", newline="") as handle:
                self.assertEqual(list(csv.DictReader(handle)), [{"game_id": "123", "ply": "1"}])
            self.assertEqual(metadata["gzip_mtime"], 1795619543)
            self.assertEqual(metadata["rows"], 1)
            self.assertEqual(metadata["output_sha256"], recompress_gzip.sha256(destination))
            second = root / "second.csv.gz"
            recompress_gzip.recompress(
                source, second, "moves-with-context.csv.gz.tmp", 1795619543
            )
            self.assertEqual(destination.read_bytes(), second.read_bytes())


if __name__ == "__main__":
    unittest.main()
